//! One pass over the recording that makes every later question cheap: who ran where and when,
//! who woke whom, which disk requests were open, which driver routines sat on which processor.
use crate::model::*;
use std::collections::HashMap;
use std::hash::{BuildHasherDefault, Hasher};

/// Thread and program ids are small numbers we count ourselves; the standard hasher is needlessly slow for them.
#[derive(Default)]
pub struct Quick(u64);
impl Hasher for Quick {
    fn write(&mut self, b: &[u8]) {
        for x in b {
            self.write_u64(*x as u64);
        }
    }
    fn write_u32(&mut self, x: u32) {
        self.write_u64(x as u64);
    }
    fn write_u64(&mut self, x: u64) {
        self.0 = (self.0.rotate_left(5) ^ x).wrapping_mul(0x517c_c1b7_2722_0a95);
    }
    fn finish(&self) -> u64 {
        self.0 ^ (self.0 >> 29)
    }
}
pub type Map<K, V> = HashMap<K, V, BuildHasherDefault<Quick>>;

/// Position in `Index::threads`.
pub type Th = u32;
/// Position in `Index::programs`.
pub type Prog = u32;
/// Everything from here on is not a thread but another kind of waker.
pub const SPECIAL: Th = 1 << 31;
/// The recording does not say who.
pub const NOBODY: Th = u32::MAX;
/// An interrupt, but the recording does not say which.
pub const INTERRUPT: Th = u32::MAX - 1;
pub const TIMER: Th = u32::MAX - 2;
/// Data from the network arrived for the program of the woken thread. The only proof of a wait for the network.
pub const NETWORK: Th = u32::MAX - 3;
pub const NO_PRIO: i16 = i16::MIN;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum End {
    Ready,
    Wait(Why),
    /// The recording ends, or events are missing: we did not see why it stopped.
    Unseen,
}

#[derive(Clone, Copy, Debug)]
pub struct Run {
    pub a: Ns,
    pub b: Ns,
    pub th: Th,
    pub cpu: u16,
    pub prio: i16,
    pub end: End,
}

#[derive(Clone, Copy, Debug)]
pub struct Wake {
    /// The thread that is said to have done it was not on a processor: events are missing here.
    pub odd: bool,
    pub t: Ns,
    pub target: Th,
    /// A thread, `NOBODY`, `INTERRUPT`, `TIMER`, `NETWORK`, or `SPECIAL` plus the name of a driver.
    pub by: Th,
}

#[derive(Clone, Copy, Debug)]
pub struct Io {
    pub a: Ns,
    pub b: Ns,
    pub th: Th,
    pub dev: u32,
    pub bytes: u32,
    pub write: bool,
    pub done: bool,
    pub paging: bool,
    pub file: Option<Str>,
}

#[derive(Default)]
pub struct Thr {
    /// Times at which it seems to run on two processors.
    pub odd: Vec<(Ns, Ns)>,
    pub prog: Prog,
    pub pid: Pid,
    pub runs: Vec<u32>,
    pub woken: Vec<u32>,
    pub wakes: Vec<u32>,
    pub ios: Vec<u32>,
    /// Start, end and file of pages fetched back from disk.
    pub faults: Vec<(Ns, Ns, Option<Str>)>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Sort {
    User,
    /// Part of the operating system: works for others or for itself.
    Kernel,
    /// Only passes on what an interrupt reported (`ksoftirqd`, `irq/..`).
    Relay,
    Idle,
    /// Seen, but the recording does not say who it is.
    Stranger,
}

pub struct Program {
    pub name: String,
    pub sort: Sort,
    pub threads: Vec<Th>,
}

#[derive(Default)]
pub struct Dev {
    /// Requests by start time.
    pub ios: Vec<u32>,
    /// Latest end among all requests up to this one; lets a search stop early.
    pub reach: Vec<Ns>,
}

pub struct Index<'a> {
    pub trace: &'a Trace,
    pub start: Ns,
    pub end: Ns,
    pub threads: Vec<Thr>,
    pub by_tid: Map<Tid, Th>,
    /// Programs that have a file open which the frozen one wants: one thread of each, by process number.
    pub holders: Map<Pid, Th>,
    pub programs: Vec<Program>,
    pub runs: Vec<Run>,
    pub cpus: Vec<Vec<u32>>,
    pub wakes: Vec<Wake>,
    pub ios: Vec<Io>,
    pub devs: Map<u32, Dev>,
    /// Per processor: driver routines, not overlapping.
    pub drivers: Vec<Vec<(Ns, Ns, Str)>>,
    /// All driver routines by end time.
    pub routines: Vec<(Ns, Ns, Str)>,
    /// When a disk request ended whose beginning nobody saw.
    pub strays: Vec<Ns>,
    /// Per processor: stretches where its story does not fit together, because a switch is missing.
    pub holes: Vec<Vec<(Ns, Ns)>>,
    pub faults: usize,
    /// Windows counts important threads up, Linux counts them down.
    small_is_important: bool,
    knows_sleep: bool,
}

const KERNEL: [&str; 24] = [
    "kworker/", "jbd2/", "migration/", "rcu_", "rcuo", "rcub/", "cpuhp/", "kswapd", "kcompactd", "khugepaged", "ksmd", "kthreadd", "kblockd", "writeback",
    "oom_reaper", "kdevtmpfs", "kauditd", "khungtaskd", "watchdogd", "scsi_eh_", "btrfs-", "xfsaild/", "xfs-", "dmcrypt",
];
const RELAY: [&str; 3] = ["ksoftirqd/", "irq/", "napi/"];
const WINDOWS_KERNEL: [&str; 4] = ["System", "Registry", "Memory Compression", "Secure System"];

fn sort_of(tid: Tid, pid: Pid, p: Option<&Process>, name: &str) -> Sort {
    if tid == 0 || (pid == 0 && p.map_or(true, |p| p.parent == 0)) {
        return Sort::Idle;
    }
    let Some(p) = p else { return Sort::Stranger };
    if RELAY.iter().any(|k| name.starts_with(k)) && p.path.is_none() {
        return Sort::Relay;
    }
    let worker = |k: &&str| name.starts_with(*k) && (k.ends_with(['/', '_', '-']) || name.len() == k.len() || name[k.len()..].starts_with(|c: char| c.is_ascii_digit()));
    if pid == 4 && name == "System" || p.parent == 2 || pid == 2 || p.path.is_none() && (KERNEL.iter().any(|k| worker(&k)) || WINDOWS_KERNEL.contains(&name)) {
        return Sort::Kernel;
    }
    if name.is_empty() { Sort::Stranger } else { Sort::User }
}

impl<'a> Index<'a> {
    fn add_thread(&mut self, tid: Tid, names: &mut HashMap<String, Prog>) -> Th {
        if let Some(t) = self.by_tid.get(&tid) {
            return *t;
        }
        let known = self.trace.threads.get(&tid);
        let pid = known.map_or(tid, |t| t.pid);
        let p = known.and_then(|t| self.trace.processes.get(&t.pid));
        let file = |s: &str| s.rsplit(['\\', '/']).next().unwrap_or("").to_string();
        let name = p.map_or(String::new(), |p| if p.name.is_empty() { p.path.as_deref().map(file).unwrap_or_default() } else { p.name.clone() });
        let sort = sort_of(tid, pid, p, &name);
        let key = match sort {
            Sort::Stranger => format!("\0{pid}"),
            Sort::Idle => "\0idle".into(),
            _ => name.to_lowercase(),
        };
        let prog = *names.entry(key).or_insert_with(|| {
            self.programs.push(Program { name, sort, threads: vec![] });
            self.programs.len() as Prog - 1
        });
        let th = self.threads.len() as Th;
        self.programs[prog as usize].threads.push(th);
        self.threads.push(Thr { prog, pid, ..Default::default() });
        self.by_tid.insert(tid, th);
        th
    }

    /// Events after `until` cannot matter and are skipped.
    pub fn new(trace: &'a Trace, until: Ns) -> Index<'a> {
        let ev = &trace.events[..];
        let first = ev.first().map_or(0, |e| e.t);
        let n = ev.partition_point(|e| e.t <= until);
        let ev = &ev[..n];
        let mut ix = Index {
            trace,
            start: first,
            end: ev.last().map_or(first, |e| e.t).max(first),
            threads: vec![],
            by_tid: Map::default(),
            holders: Map::default(),
            programs: vec![],
            runs: vec![],
            cpus: vec![],
            wakes: vec![],
            ios: vec![],
            devs: Map::default(),
            drivers: vec![],
            routines: vec![],
            strays: vec![],
            holes: vec![],
            faults: 0,
            small_is_important: false,
            knows_sleep: false,
        };
        let mut names = HashMap::new();
        // what every processor is doing right now
        let mut now: Vec<Option<(Th, Ns, i16)>> = vec![];
        let mut open: Map<(u32, u64), u32> = Map::default();
        // first sign of life of a thread since we saw it leave its processor
        let mut acted: Vec<Ns> = vec![];
        for e in ev {
            let t = e.t.max(first);
            match e.kind {
                Kind::Switch { cpu, prev, next, off, next_prio } => {
                    let c = cpu as usize;
                    if c >= now.len() {
                        now.resize(c + 1, None);
                        ix.cpus.resize_with(c + 1, Vec::new);
                        ix.holes.resize_with(c + 1, Vec::new);
                    }
                    let end = match off {
                        Off::Runnable => End::Ready,
                        Off::Wait(w) => End::Wait(w),
                    };
                    ix.knows_sleep |= off == Off::Wait(Why::Sleep);
                    ix.small_is_important |= next_prio > 31;
                    let prev = ix.add_thread(prev, &mut names);
                    let next = ix.add_thread(next, &mut names);
                    match now[c] {
                        Some((th, a, prio)) if th == prev => ix.add_run(Run { a, b: t.max(a), th, cpu, prio, end }),
                        None => {
                            // Before its first switch a processor tells nothing: it was idle, or its story begins later.
                            if t > first.saturating_add(1_000_000) {
                                ix.holes[c].push((first, t));
                            }
                            ix.add_run(Run { a: first, b: t, th: prev, cpu, prio: NO_PRIO, end })
                        }
                        Some((th, a, prio)) => {
                            // A switch in between is missing. Whoever leaves now was here before;
                            // since when? At the latest since it did something only a running thread can do.
                            let since = acted.get(prev as usize).copied().unwrap_or(Ns::MAX).clamp(a, t);
                            ix.holes[c].push((a, since));
                            ix.add_run(Run { a, b: a, th, cpu, prio, end: End::Unseen });
                            ix.add_run(Run { a: since, b: t, th: prev, cpu, prio: NO_PRIO, end });
                        }
                    }
                    now[c] = Some((next, t, next_prio));
                    acted.resize(ix.threads.len().max(acted.len()), Ns::MAX);
                    acted[prev as usize] = Ns::MAX;
                }
                Kind::Wake { target, by } => {
                    let target = ix.add_thread(target, &mut names);
                    let by = match by {
                        Waker::Thread(0) | Waker::Interrupt => INTERRUPT,
                        Waker::Timer => TIMER,
                        Waker::Driver(m) if (m as usize) < trace.strings.len().min(NETWORK as usize - SPECIAL as usize) => SPECIAL + m,
                        Waker::Driver(_) => INTERRUPT,
                        Waker::Network => NETWORK,
                        Waker::Thread(q) => ix.add_thread(q, &mut names),
                        Waker::Unknown => NOBODY,
                    };
                    let n = ix.wakes.len() as u32;
                    ix.wakes.push(Wake { t, target, by, odd: false });
                    ix.threads[target as usize].woken.push(n);
                    if by < SPECIAL && by != target {
                        if let Some(x) = acted.get_mut(by as usize) {
                            *x = t.min(*x);
                        }
                        ix.threads[by as usize].wakes.push(n);
                    }
                }
                Kind::IoStart { id, tid, dev, bytes, write, file } => {
                    let th = ix.add_thread(tid, &mut names);
                    if let Some(x) = acted.get_mut(th as usize) {
                        *x = t.min(*x);
                    }
                    let n = ix.ios.len() as u32;
                    ix.ios.push(Io { a: t, b: Ns::MAX, th, dev, bytes, write, done: false, paging: false, file });
                    ix.threads[th as usize].ios.push(n);
                    ix.devs.entry(dev).or_default().ios.push(n);
                    open.insert((dev, id), n);
                }
                Kind::IoDone { id, dev } => {
                    if let Some(n) = open.remove(&(dev, id)) {
                        let io = &mut ix.ios[n as usize];
                        (io.b, io.done) = (t.max(io.a), true);
                    } else {
                        ix.strays.push(t);
                    }
                }
                Kind::HardFault { tid, took, file } => {
                    let th = ix.add_thread(tid, &mut names);
                    ix.faults += 1;
                    ix.threads[th as usize].faults.push((t.saturating_sub(took).max(first), t, file));
                }
                Kind::Driver { cpu, took, module } => {
                    let c = cpu as usize;
                    if c >= ix.drivers.len() {
                        ix.drivers.resize_with(c + 1, Vec::new);
                    }
                    let mut a = t.saturating_sub(took).max(first);
                    ix.routines.push((a, t, module));
                    // an interrupt inside a longer routine ends first; the longer one swallows it
                    while ix.drivers[c].last().is_some_and(|d| d.0 >= a) {
                        ix.drivers[c].pop();
                    }
                    if let Some(d) = ix.drivers[c].last() {
                        a = a.max(d.1);
                    }
                    if a < t {
                        ix.drivers[c].push((a, t, module));
                    }
                }
            }
        }
        for (c, x) in now.iter().enumerate() {
            if let Some((th, a, prio)) = *x {
                let b = ix.end.max(a);
                ix.add_run(Run { a, b, th, cpu: c as u16, prio, end: End::Unseen });
            }
        }
        ix.wakes_by_drivers();
        ix.finish_io();
        for pid in trace.refused.iter().map(|r| r.holder).filter(|p| *p != 0) {
            // it may have done nothing at all during the recording but keep the file open
            let known = ix.threads.iter().position(|t| t.pid == pid).map(|t| t as Th);
            let th = known.unwrap_or_else(|| ix.add_thread(pid, &mut names));
            ix.holders.insert(pid, th);
        }
        ix
    }

    /// While a driver routine sits on a processor, the thread below it stands still.
    /// So a wake-up that seems to come from that thread was the driver's.
    fn wakes_by_drivers(&mut self) {
        let mut changed = false;
        for i in 0..self.wakes.len() {
            let w = self.wakes[i];
            let Some(th) = self.threads.get(w.by as usize) else { continue };
            let k = th.runs.partition_point(|r| self.runs[*r as usize].b < w.t);
            let Some(run) = th.runs.get(k).map(|r| self.runs[*r as usize]).filter(|r| r.a <= w.t) else {
                self.wakes[i].odd = true;
                continue;
            };
            let found = self.driver_on(run.cpu as usize, w.t.saturating_sub(1), w.t.saturating_add(1)).find(|d| d.0 < w.t && w.t < d.1).map(|d| d.2);
            if let Some(m) = found.filter(|m| (*m as usize) < self.trace.strings.len().min((NETWORK - SPECIAL) as usize)) {
                self.wakes[i].by = SPECIAL + m;
                changed = true;
            }
        }
        if changed {
            let wakes = &self.wakes;
            for t in &mut self.threads {
                t.wakes.retain(|w| wakes[*w as usize].by < SPECIAL);
            }
        }
    }

    fn add_run(&mut self, mut r: Run) {
        let n = self.runs.len() as u32;
        // Nobody runs in two places at once. If it looks like that, a switch is missing: we do not know which part is wrong.
        let th = &mut self.threads[r.th as usize];
        if let Some(last) = th.runs.last().map(|r| self.runs[*r as usize]).filter(|l| l.b > r.a) {
            th.odd.push((r.a.min(last.a), r.b.max(last.b)));
            r.a = last.b;
            r.b = r.b.max(r.a);
        }
        self.runs.push(r);
        self.threads[r.th as usize].runs.push(n);
        self.cpus[r.cpu as usize].push(n);
    }

    fn finish_io(&mut self) {
        for i in 0..self.ios.len() {
            let io = self.ios[i];
            if !io.done {
                // the end was not recorded: it is over at the latest when the asker goes on
                let th = &self.threads[io.th as usize];
                let k = th.woken.partition_point(|w| self.wakes[*w as usize].t <= io.a);
                let next = th.woken[k..].iter().map(|w| self.wakes[*w as usize]).find(|w| w.by >= SPECIAL && w.by != TIMER && w.by != NOBODY).map_or(Ns::MAX, |w| w.t);
                self.ios[i].b = next.min(io.a.saturating_add(1_000_000_000)).min(self.end.max(io.a));
            }
            let f = io.file.and_then(|f| self.trace.strings.get(f as usize));
            let kswapd = self.programs[self.threads[io.th as usize].prog as usize].name.starts_with("kswapd");
            self.ios[i].paging = kswapd || f.is_some_and(|f| is_swap(f));
        }
        let ios = &mut self.ios;
        for th in &self.threads {
            for (a, b, _) in &th.faults {
                let k = th.ios.partition_point(|i| ios[*i as usize].a < *a);
                for i in th.ios[k..].iter().take(64) {
                    let io = &mut ios[*i as usize];
                    if io.a > *b {
                        break;
                    }
                    io.paging = true;
                }
            }
        }
        for d in self.devs.values_mut() {
            let mut m = 0;
            d.reach = d.ios.iter().map(|i| { m = m.max(self.ios[*i as usize].b); m }).collect();
        }
    }

    pub fn prog(&self, th: Th) -> Prog {
        self.threads.get(th as usize).map_or(Prog::MAX, |t| t.prog)
    }
    pub fn sort(&self, th: Th) -> Sort {
        self.threads.get(th as usize).map_or(Sort::Stranger, |t| self.programs[t.prog as usize].sort)
    }
    /// Would `a` have to step aside for `b`?
    pub fn less_important(&self, a: i16, b: i16) -> bool {
        a != NO_PRIO && b != NO_PRIO && if self.small_is_important { a > b } else { a < b }
    }
    /// Does this recorder tell sleeping from every other wait? Linux does; Windows says "object" for many timed waits.
    pub fn marks_every_sleep(&self) -> bool {
        self.small_is_important && self.knows_sleep
    }
    pub fn text(&self, s: Str) -> &str {
        self.trace.strings.get(s as usize).map_or("", |s| s)
    }
    /// The last time before (or at) `t` that somebody woke `th`.
    pub fn last_woken(&self, th: Th, t: Ns) -> Option<Wake> {
        let w = &self.threads.get(th as usize)?.woken;
        let k = w.partition_point(|w| self.wakes[*w as usize].t <= t);
        k.checked_sub(1).map(|k| self.wakes[w[k] as usize])
    }
    /// Runs on `cpu` that touch `a..b`.
    pub fn on_cpu(&self, cpu: usize, a: Ns, b: Ns) -> impl Iterator<Item = &Run> {
        let l = self.cpus.get(cpu).map_or(&[][..], |l| l);
        let k = l.partition_point(|r| self.runs[*r as usize].b <= a);
        l[k..].iter().map(|r| &self.runs[*r as usize]).take_while(move |r| r.a < b)
    }
    /// Part of `a..b` for which we do not know who had `cpu`.
    pub fn hole_on(&self, cpu: usize, a: Ns, b: Ns) -> Ns {
        let l = self.holes.get(cpu).map_or(&[][..], |l| l);
        let k = l.partition_point(|h| h.1 <= a);
        l[k..].iter().take_while(|h| h.0 < b).map(|h| h.1.min(b).saturating_sub(h.0.max(a))).sum()
    }
    /// Windows runs driver routines all the time. A recording of a second or more without any does not show them.
    pub fn blind_for_drivers(&self) -> bool {
        !self.small_is_important && self.routines.is_empty() && self.end - self.start >= 1_000_000_000
    }
    /// Was a processor already busy with something when its story begins, and is that after `t`?
    pub fn begins_late(&self, t: Ns) -> bool {
        self.cpus.iter().filter_map(|c| c.first()).map(|r| self.runs[*r as usize]).any(|r| r.prio == NO_PRIO && r.b > t && self.sort(r.th) != Sort::Idle)
    }
    /// How many pieces of the story are missing at the same moment, at most, between `a` and `b`? One processor that lost
    /// a switch happens. Several processors at once mean that everything was lost for a while.
    pub fn torn(&self, a: Ns, b: Ns) -> usize {
        let mut edges: Vec<(Ns, i32)> = vec![];
        for (l, runs) in self.holes.iter().zip(&self.cpus) {
            // A processor that has been idle until its first switch had nothing to tell; Windows leaves some unused for seconds.
            let idle = runs.first().map(|r| self.runs[*r as usize]).is_some_and(|r| r.prio == NO_PRIO && self.sort(r.th) == Sort::Idle);
            for h in l[l.partition_point(|h| h.1 <= a)..].iter().take_while(|h| h.0 < b).filter(|h| !idle || h.0 > self.start) {
                edges.extend([(h.0, 1), (h.1.max(h.0 + 1), -1)]);
            }
        }
        edges.sort_unstable();
        let (mut now, mut most) = (0, 0);
        for e in edges {
            now += e.1;
            most = most.max(now);
        }
        most.max(0) as usize
    }
    /// Did a disk request end just before `t` whose beginning is not in the recording? Then the one who asked for it is not known.
    pub fn stray_at(&self, t: Ns) -> bool {
        self.strays[self.strays.partition_point(|x| x.saturating_add(200_000) < t)..].first().is_some_and(|x| *x <= t)
    }
    /// Driver routines on `cpu` that touch `a..b`, cut to it.
    pub fn driver_on(&self, cpu: usize, a: Ns, b: Ns) -> impl Iterator<Item = (Ns, Ns, Str)> + '_ {
        let l = self.drivers.get(cpu).map_or(&[][..], |l| l);
        let k = l.partition_point(|d| d.1 <= a);
        l[k..].iter().take_while(move |d| d.0 < b).map(move |d| (d.0.max(a), d.1.min(b), d.2))
    }
}

/// Space the system uses to put memory aside when there is too little. (Not `swapfile.sys` on Windows: suspended apps of the
/// store are put there however much memory is free.)
pub fn is_swap(file: &str) -> bool {
    let f = file.to_lowercase();
    ["pagefile.sys", "swapfile", "swap.img", "[swap]", "swap"].iter().any(|s| f.rsplit(['\\', '/']).next() == Some(s))
}
