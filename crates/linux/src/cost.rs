//! What does recording cost? Many short blocks of exactly the same work, recording switched on and
//! off between them in random order, compared pair by pair. See docs/COST.md for the reasoning.
use crate::raw::{self, Formats, K};
use crate::rec::{self, Rec, Setup};
use crate::sys::{self, clock, now};
use lagcam_core::model::Tid;
use std::collections::{HashMap, VecDeque};
use std::hint::black_box;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::*};
use std::sync::Arc;
use std::time::Duration;

// ---------- small helpers ----------

pub struct Rng(pub u64);
impl Rng {
    pub fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }
    fn below(&mut self, n: u64) -> u64 {
        (self.next() >> 16) % n.max(1)
    }
}

fn futex(a: &AtomicU32, op: i32, v: u32) {
    // SAFETY: the address belongs to a live atomic; no timeout.
    unsafe { libc::syscall(libc::SYS_futex, a.as_ptr(), op | libc::FUTEX_PRIVATE_FLAG, v, std::ptr::null::<u8>()) };
}
fn wait_while(a: &AtomicU32, v: u32) {
    while a.load(Acquire) == v {
        futex(a, libc::FUTEX_WAIT, v);
    }
}
fn wake(a: &AtomicU32) {
    futex(a, libc::FUTEX_WAKE, i32::MAX as u32);
}

/// A fixed amount of arithmetic; the processor cannot skip it.
#[inline(never)]
fn work(n: u64) {
    let mut x = 1u64;
    for i in 0..n {
        x = black_box(x.wrapping_mul(6364136223846793005).wrapping_add(i));
    }
    black_box(x);
}
/// Nanoseconds per unit of `work`, best of many tries.
fn work_ns() -> f64 {
    (0..200).map(|_| { let t = now(); work(20_000); (now() - t) as f64 / 20_000.0 }).fold(f64::MAX, f64::min)
}

/// 20% trimmed mean and its 95% interval by resampling the pairs.
pub fn summary(v: &[f64]) -> (f64, f64, f64) {
    fn trimmed(v: &mut [f64]) -> f64 {
        v.sort_by(f64::total_cmp);
        let c = v.len() / 5;
        let m = &v[c..v.len() - c];
        m.iter().sum::<f64>() / m.len().max(1) as f64
    }
    if v.is_empty() {
        return (f64::NAN, f64::NAN, f64::NAN);
    }
    let mid = trimmed(&mut v.to_vec());
    let mut r = Rng(0x9E37_79B9_7F4A_7C15);
    let mut b: Vec<f64> = (0..4000).map(|_| trimmed(&mut (0..v.len()).map(|_| v[r.below(v.len() as u64) as usize]).collect::<Vec<_>>())).collect();
    b.sort_by(f64::total_cmp);
    (mid, b[100], b[3899])
}

// ---------- what is switched on during an "on" block ----------

pub struct Mode {
    rec: Option<Rec>,
    events: Vec<&'static str>,
    live: Option<Live>,
}

impl Mode {
    /// `rec`, or a comma list: off two switch waking names tgid drivers calls clock=x mb=n live live=ms
    pub fn new(name: &str) -> Result<Mode, String> {
        let mut s = Setup { name: "lagcam_cost", ..Default::default() };
        let mut events = rec::EVENTS.to_vec();
        let mut live = None;
        for w in name.split(',') {
            match w.split_once('=') {
                Some(("clock", c)) => s.clock = c,
                Some(("mb", n)) => s.total_kb = n.parse::<u32>().map_err(|_| "mb=number")? * 1024,
                Some(("live", ms)) => live = Some(ms.parse::<i32>().map_err(|_| "live=milliseconds")?),
                None => match w {
                    "off" => return Ok(Mode { rec: None, events: vec![], live: None }),
                    "rec" => {}
                    "two" => events.truncate(2),
                    "switch" => events = vec!["sched/sched_switch"],
                    "waking" => events = vec!["sched/sched_waking"],
                    "drivers" => events.extend(rec::DRIVERS),
                    "calls" => events.extend(["raw_syscalls/sys_enter", "raw_syscalls/sys_exit"]),
                    "names" => s.record_cmd = true,
                    "tgid" => s.record_tgid = true,
                    "live" => live = Some(1000),
                    _ => return Err(format!("unknown word: {w}")),
                },
                _ => return Err(format!("unknown word: {w}")),
            }
        }
        s.events = events.clone();
        if s.events.len() == 1 {
            s.events.push(if s.events[0] == "sched/sched_switch" { "sched/sched_waking" } else { "sched/sched_switch" });
        }
        let r = Rec::start(&s)?;
        r.events(false, &s.events);
        let live = live.map(|ms| Live::start(&r, ms));
        Ok(Mode { rec: Some(r), events, live })
    }
    fn on(&self, yes: bool) {
        if let Some(r) = &self.rec {
            r.events(yes, &self.events);
        }
    }
    fn reader(&self) -> String {
        self.live.as_ref().map(|l| format!("; live reader itself {:.0} ns/event", l.cpu_ns.load(Relaxed) as f64 / l.events.load(Relaxed).max(1) as f64)).unwrap_or_default()
    }
    /// Events written so far.
    pub fn count(&self) -> u64 {
        self.rec.as_ref().map_or(0, |r| (0..r.cpus).map(|c| { let s = r.stats(c); s.0 + s.1 + self.live.as_ref().map_or(0, |_| read_events(r, c)) }).sum())
    }
}

fn read_events(r: &Rec, cpu: usize) -> u64 {
    std::fs::read_to_string(r.path(&format!("per_cpu/cpu{cpu}/stats"))).unwrap_or_default().lines().find_map(|l| l.strip_prefix("read events:")).and_then(|v| v.trim().parse().ok()).unwrap_or(0)
}

// ---------- the other way: read every event while it happens ----------

/// Does the least that a live reader must do: fetch, decode, keep per-thread state, keep the last six seconds.
struct Live {
    stop: Arc<AtomicBool>,
    pub events: Arc<AtomicU64>,
    pub cpu_ns: Arc<AtomicU64>,
    thread: Option<std::thread::JoinHandle<()>>,
}

#[derive(Default, Clone, Copy)]
struct Seen { off_at: u64, state: u32, woken_at: u64, by: Tid, ran: u64, on_at: u64 }

fn consume(p: &[u8], fm: &Formats, cpu: usize, seen: &mut HashMap<Tid, Seen>, ring: &mut VecDeque<[u64; 3]>) -> u64 {
    let mut n = 0;
    raw::page(p, fm, |r| {
        n += 1;
        match r.kind() {
            K::Switch => {
                let (prev, next) = (r.num(0) as Tid, r.num(2) as Tid);
                let s = seen.entry(prev).or_default();
                s.off_at = r.t;
                s.state = r.num(1) as u32;
                s.ran += r.t.saturating_sub(s.on_at);
                seen.entry(next).or_default().on_at = r.t;
                ring.push_back([r.t, u64::from(prev) << 32 | u64::from(next), r.num(1) << 8 | cpu as u64]);
            }
            K::Waking => {
                let s = seen.entry(r.num(0) as Tid).or_default();
                s.woken_at = r.t;
                s.by = r.tid;
                ring.push_back([r.t, r.num(0) << 32 | u64::from(r.tid), 1 << 40 | cpu as u64]);
            }
            _ => ring.push_back([r.t, u64::from(r.tid), 2 << 40]),
        }
        while ring.front().is_some_and(|f| f[0] + 6_000_000_000 < r.t) {
            ring.pop_front();
        }
    });
    n
}

impl Live {
    fn start(r: &Rec, every_ms: i32) -> Live {
        let mut fm = Formats::default();
        for f in r.format_texts() {
            fm.add(f);
        }
        let mut files: Vec<_> = (0..r.cpus).filter_map(|c| r.open_raw(c).ok()).collect();
        let page = r.page_size;
        let mut l = Live { stop: Arc::default(), events: Arc::default(), cpu_ns: Arc::default(), thread: None };
        let (stop, ev, ns) = (l.stop.clone(), l.events.clone(), l.cpu_ns.clone());
        let thread = std::thread::spawn(move || {
            let (mut seen, mut ring, mut buf) = (HashMap::new(), vec![VecDeque::new(); files.len()], vec![]);
            while !stop.load(Relaxed) {
                sys::sleep_ms(every_ms);
                for (c, f) in files.iter_mut().enumerate() {
                    buf.clear();
                    Rec::drain(f, page, &mut buf);
                    for p in buf.chunks_exact(page) {
                        ev.fetch_add(consume(p, &fm, c, &mut seen, &mut ring[c]), Relaxed);
                    }
                }
                ns.store(clock(libc::CLOCK_THREAD_CPUTIME_ID), Relaxed);
            }
            black_box(&seen);
        });
        l.thread = Some(thread);
        l
    }
}
impl Drop for Live {
    fn drop(&mut self) {
        self.stop.store(true, Relaxed);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

// ---------- job 1: two threads per processor hand work to each other ----------

struct Shared {
    /// Raised to start a block; u32::MAX ends the threads.
    go: AtomicU32,
    left: AtomicU32,
    turn: Vec<AtomicU32>,
    turns: u32,
    units: u64,
    cpu_ns: AtomicU64,
    wall_ns: AtomicU64,
}

pub struct Dial {
    s: Arc<Shared>,
    threads: Vec<std::thread::JoinHandle<()>>,
}

impl Dial {
    /// `rate` events per second on the whole machine (0: as fast as it goes), blocks of about `ms`.
    fn new(rate: u64, ms: u64) -> Dial {
        let cpus = rec::cpu_count();
        // about two events per turn: one wake-up, one switch
        let turn_ns = if rate == 0 { 0.0 } else { 2e9 * cpus as f64 / rate as f64 };
        let mut units = (((turn_ns - 1500.0) / work_ns()).max(0.0)) as u64;
        let mut turns = ((ms as f64 * 1e6 / turn_ns.max(1500.0) / 2.0) as u32).max(1);
        // the first guess is off because hand-overs cost time too: try, correct, twice
        for _ in 0..2 {
            let d = Dial::with(units, turns);
            let per_turn = (0..7).map(|_| d.block().1).fold(f64::MAX, f64::min) / f64::from(turns) / 2.0;
            if rate > 0 {
                units = (units as f64 * turn_ns / per_turn) as u64;
            }
            turns = ((ms as f64 * 1e6 / if rate > 0 { turn_ns } else { per_turn } / 2.0) as u32).max(1);
        }
        Dial::with(units, turns)
    }
    fn with(units: u64, turns: u32) -> Dial {
        let cpus = rec::cpu_count();
        let s = Arc::new(Shared {
            go: AtomicU32::new(0),
            left: AtomicU32::new(0),
            turn: (0..cpus).map(|_| AtomicU32::new(0)).collect(),
            turns,
            units,
            cpu_ns: AtomicU64::new(0),
            wall_ns: AtomicU64::new(0),
        });
        let threads = (0..cpus * 2).map(|i| { let s = s.clone(); std::thread::spawn(move || Dial::thread(&s, i / 2, (i % 2) as u32)) }).collect();
        Dial { s, threads }
    }
    fn thread(s: &Shared, cpu: usize, me: u32) {
        sys::pin(cpu);
        let mut seen = 0;
        loop {
            wait_while(&s.go, seen);
            seen = s.go.load(Acquire);
            if seen == u32::MAX {
                return;
            }
            let (w, c) = (now(), clock(libc::CLOCK_THREAD_CPUTIME_ID));
            let turn = &s.turn[cpu];
            for _ in 0..s.turns {
                wait_while(turn, 1 - me);
                work(s.units);
                turn.store(1 - me, Release);
                futex(turn, libc::FUTEX_WAKE, 1);
            }
            s.cpu_ns.fetch_add(clock(libc::CLOCK_THREAD_CPUTIME_ID) - c, Relaxed);
            s.wall_ns.fetch_add(now() - w, Relaxed);
            if s.left.fetch_sub(1, AcqRel) == 1 {
                wake(&s.left);
            }
        }
    }
    /// Runs the fixed job once: (processor time, wall time per processor).
    fn block(&self) -> (f64, f64) {
        let s = &self.s;
        s.cpu_ns.store(0, Relaxed);
        s.wall_ns.store(0, Relaxed);
        s.left.store(self.threads.len() as u32, Release);
        s.go.fetch_add(1, AcqRel);
        wake(&s.go);
        loop {
            let l = s.left.load(Acquire);
            if l == 0 {
                break;
            }
            wait_while(&s.left, l);
        }
        (s.cpu_ns.load(Relaxed) as f64, s.wall_ns.load(Relaxed) as f64 / self.threads.len() as f64)
    }
}
impl Drop for Dial {
    fn drop(&mut self) {
        self.s.go.store(u32::MAX, Release);
        wake(&self.s.go);
        for t in self.threads.drain(..) {
            let _ = t.join();
        }
    }
}

// ---------- job 2: whatever processor time is left over is soaked up and counted ----------

pub struct Soak {
    stop: Arc<AtomicBool>,
    n: Arc<Vec<AtomicU64>>,
    go: Arc<(AtomicU32, AtomicU64)>,
    threads: Vec<std::thread::JoinHandle<()>>,
}

impl Soak {
    /// `wakes` wake-ups per second on the whole machine, each followed by `us` microseconds of work.
    fn new(wakes: u64, us: f64, ms: u64) -> Soak {
        let cpus = rec::cpu_count();
        let mut s = Soak { stop: Arc::default(), n: Arc::new((0..cpus).map(|_| AtomicU64::new(0)).collect()), go: Arc::default(), threads: vec![] };
        let per_us = 1000.0 / work_ns();
        let mut threads: Vec<_> = (0..cpus)
            .map(|c| {
                let (stop, n) = (s.stop.clone(), s.n.clone());
                std::thread::spawn(move || {
                    sys::pin(c);
                    sys::only_when_idle();
                    while !stop.load(Relaxed) {
                        work(200);
                        n[c].fetch_add(1, Relaxed);
                    }
                })
            })
            .collect();
        // Every block replays the same timetable: 40 sleepers, irregular but identical each time.
        let sleepers = if wakes == 0 { 0 } else { 40u64 };
        for i in 0..sleepers {
            let mut r = Rng(0xABCD_EF01 + i * 7919);
            let gap = 1e9 * sleepers as f64 / wakes as f64;
            let mut at = 0.0;
            let mut plan = vec![];
            loop {
                at += gap * (0.3 + 1.4 * (r.below(1000) as f64 / 1000.0));
                if at > (ms - 5) as f64 * 1e6 {
                    break;
                }
                plan.push((at as u64, (us * per_us * (0.2 + 1.6 * (r.below(1000) as f64 / 1000.0))) as u64));
            }
            let go = s.go.clone();
            threads.push(std::thread::spawn(move || {
                sys::pin(i as usize % cpus);
                sys::sharp_timers();
                let mut seen = 0;
                loop {
                    wait_while(&go.0, seen);
                    seen = go.0.load(Acquire);
                    if seen == u32::MAX {
                        return;
                    }
                    let base = go.1.load(Acquire);
                    for (at, units) in &plan {
                        sys::sleep_until(base + at);
                        work(*units);
                    }
                }
            }));
        }
        s.threads = threads;
        s
    }
    /// Left-over work done per second during one block of `ms`.
    fn block(&self, ms: u64) -> f64 {
        let sum = || self.n.iter().map(|n| n.load(Relaxed)).sum::<u64>();
        let base = now() + 1_000_000;
        self.go.1.store(base, Release);
        self.go.0.fetch_add(1, AcqRel);
        wake(&self.go.0);
        sys::sleep_until(base);
        let (t, a) = (now(), sum());
        sys::sleep_until(base + ms * 1_000_000);
        let (t2, b) = (now(), sum());
        (b - a) as f64 / (t2 - t) as f64 * 1e9
    }
}
impl Drop for Soak {
    fn drop(&mut self) {
        self.stop.store(true, Relaxed);
        self.go.0.store(u32::MAX, Release);
        wake(&self.go.0);
        for t in self.threads.drain(..) {
            let _ = t.join();
        }
    }
}

// ---------- is anybody else using the machine right now? ----------

/// Processor time used by everybody except this program and its children, in ns. The kernel books both
/// numbers at the same moments, so their difference is exact enough for blocks of a few milliseconds.
fn others() -> Option<u64> {
    let all: u64 = std::fs::read_to_string("/sys/fs/cgroup/cpuacct/cpuacct.usage").ok()?.trim().parse().ok()?;
    Some(all.saturating_sub(clock(libc::CLOCK_PROCESS_CPUTIME_ID) + sys::children_ns()))
}

/// A round counts only if in each of its four blocks others used at most this share of the machine.
/// Fixed before any on/off comparison was made with it; see docs/COST.md.
const OTHERS_MAX: f64 = 0.02;

// ---------- pairs ----------

#[derive(Default, Clone)]
struct Round {
    off: f64,
    on: f64,
    /// Events written during the two "on" blocks and how long those lasted together.
    events: f64,
    secs: f64,
    /// Largest share of the machine used by others in one block, and the averages per side.
    worst: f64,
    others_off: f64,
    others_on: f64,
}

struct Rounds {
    kept: Vec<Round>,
    thrown: usize,
}

impl Rounds {
    fn of(&self, f: impl Fn(&Round) -> f64) -> Vec<f64> {
        self.kept.iter().map(f).collect()
    }
    fn per_event(&self, f: impl Fn(&Round) -> f64) -> (f64, f64, f64) {
        summary(&self.kept.iter().filter(|r| r.events > 0.0).map(|r| f(r) / r.events).collect::<Vec<_>>())
    }
    fn rate(&self) -> f64 {
        summary(&self.of(|r| r.events / r.secs)).0
    }
    fn about(&self) -> String {
        let n = self.kept.len() + self.thrown;
        let bad = if self.kept.len() * 2 < n || self.kept.len() < 20 { " INVALID: machine too busy, repeat" } else { "" };
        format!("{} rounds kept, {} thrown away; others used {:.2}% off, {:.2}% on{bad}", self.kept.len(), self.thrown, summary(&self.of(|r| r.others_off)).0 * 100.0, summary(&self.of(|r| r.others_on)).0 * 100.0)
    }
}

/// Rounds of four blocks, off-on-on-off or the other way round (random), so that a machine that is
/// slowly getting faster or slower cancels out. Gives per round (off, on, events during on, seconds of on).
fn rounds(m: &Mode, secs: f64, raw: Option<&str>, what: &str, mut block: impl FnMut() -> f64) -> Rounds {
    let mut r = Rng(now() | 1);
    let mut v = vec![];
    let cpus = rec::cpu_count() as f64;
    block();
    let end = now() + (secs * 1e9) as u64;
    while now() < end && !sys::stopped() {
        let first = r.below(2) == 1;
        let mut o = Round::default();
        for k in [first, !first, !first, first] {
            m.on(k);
            // let the kernel finish patching itself before the clock starts
            std::thread::sleep(Duration::from_millis(2));
            let c = if k { m.count() } else { 0 };
            let (t, other) = (now(), others());
            let x = block() / 2.0;
            let other = others().zip(other).map_or(0, |(b, a)| b.saturating_sub(a));
            let took = (now() - t) as f64;
            let share = other as f64 / took / cpus;
            o.worst = o.worst.max(share);
            if k {
                o.on += x;
                o.secs += took / 1e9;
                o.events += (m.count() - c) as f64;
                o.others_on += share / 2.0;
            } else {
                o.off += x;
                o.others_off += share / 2.0;
            }
        }
        m.on(false);
        v.push(o);
    }
    if let Some(mut f) = raw.and_then(|p| std::fs::OpenOptions::new().create(true).append(true).open(p).ok()) {
        use std::io::Write;
        for r in &v {
            let _ = writeln!(f, "{what}\t{:.0}\t{:.0}\t{:.0}\t{:.4}\t{:.4}\t{:.4}\t{:.4}", r.off, r.on, r.events, r.secs, r.worst, r.others_off, r.others_on);
        }
    }
    let n = v.len();
    v.retain(|r| r.worst <= OTHERS_MAX);
    Rounds { thrown: n - v.len(), kept: v }
}

fn pct(v: &[f64]) -> String {
    let (m, a, b) = summary(v);
    format!("{:+.3}% [{:+.3} .. {:+.3}]", m * 100.0, a * 100.0, b * 100.0)
}

/// `cost dial <events per second> <mode> [seconds]`
pub fn dial(rate: u64, mode: &str, secs: f64, ms: u64, raw: Option<&str>) -> Result<String, String> {
    let m = Mode::new(mode)?;
    let d = Dial::new(rate, ms);
    let v = rounds(&m, secs, raw, &format!("dial {rate} {mode}"), || d.block().0);
    let (n, a, b) = v.per_event(|r| (r.on - r.off) * 2.0);
    Ok(format!("dial {rate} {mode}: {:.0} events/s, slower by {}, per event {n:.0} ns [{a:.0} .. {b:.0}]{}; {}\n", v.rate(), pct(&v.of(|r| r.on / r.off - 1.0)), m.reader(), v.about()))
}

/// `cost soak <idle|office|busy|heavy> <mode>`: share of the whole machine that recording takes away.
pub fn soak(load: &str, mode: &str, secs: f64, ms: u64, raw: Option<&str>) -> Result<String, String> {
    let (wakes, us) = match load { "idle" => (0, 0.0), "office" => (1700, 100.0), "busy" => (7000, 100.0), "heavy" => (20_000, 80.0), _ => return Err("load: idle, office, busy or heavy".into()) };
    let cpus = rec::cpu_count() as f64;
    // by the timetable: the work itself plus about 5 microseconds around every wake-up
    let free = 1.0 - wakes as f64 * (us + 5.0) / 1e6 / cpus;
    let m = Mode::new(mode)?;
    let s = Soak::new(wakes, us, ms);
    let v = rounds(&m, secs, raw, &format!("soak {load} {mode}"), || s.block(ms));
    let (n, a, b) = v.per_event(|r| (1.0 - r.on / r.off) * free * r.secs * 1e9 * cpus);
    Ok(format!("soak {load} {mode}: {:.0} events/s, takes {} of the whole machine, per event {n:.0} ns [{a:.0} .. {b:.0}]{}; {}\n", v.rate(), pct(&v.of(|r| (1.0 - r.on / r.off) * free)), m.reader(), v.about()))
}

/// `cost job <mode> <shell command>`: any real job, wall time.
pub fn job(mode: &str, secs: f64, cmd: &str, raw: Option<&str>) -> Result<String, String> {
    let m = Mode::new(mode)?;
    let mut bad = false;
    let v = rounds(&m, secs, raw, &format!("job {mode}"), || {
        let t = now();
        bad |= !std::process::Command::new("sh").args(["-c", cmd]).status().is_ok_and(|s| s.success());
        (now() - t) as f64
    });
    if bad {
        return Err("the job failed".into());
    }
    Ok(format!("job {mode}: {:.0} ms each, {:.0} events/s, slower by {}{}; {}\n", summary(&v.of(|r| r.off / 1e6)).0, v.rate(), pct(&v.of(|r| r.on / r.off - 1.0)), m.reader(), v.about()))
}
