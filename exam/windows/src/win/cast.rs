//! The programs in the play. Each one runs as its own process under an invented name, is told once
//! at the start what to do when, and then acts on its own: nobody is prompted during a stall, so
//! the runner never appears in the chain of who woke whom.

use super::sys::*;
use crate::json::Json;
use crate::plan::*;
use crate::rng::Rng;
use std::io::{Read, Write};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::Receiver;
use std::sync::{Arc, Condvar, Mutex};
use windows_sys::Win32::System::Threading::{ABOVE_NORMAL_PRIORITY_CLASS, BELOW_NORMAL_PRIORITY_CLASS, HIGH_PRIORITY_CLASS};

/// What every member of the cast is told on its first input line.
#[derive(Clone)]
pub struct Orders {
    pub plan: Plan,
    pub role: Role,
    /// The culprit takes part but does nothing: the run that shows it really is the cause.
    pub silent: bool,
    pub dir: String,
    /// The most memory the eater may take, in MB. For trying things out on a small machine.
    pub memory_cap_mb: u64,
}

impl Orders {
    pub fn to_json(&self) -> Json {
        Json::obj([
            ("seed", self.plan.seed.into()),
            ("cause", self.plan.cause.key().into()),
            ("stalls", self.plan.stalls.len().into()),
            ("role", self.role.key().into()),
            ("silent", self.silent.into()),
            ("dir", self.dir.clone().into()),
            ("memory_cap_mb", self.memory_cap_mb.into()),
        ])
    }
    pub fn from_json(j: &Json) -> Option<Orders> {
        let cause = Cause::parse(j.get("cause").str())?;
        Some(Orders {
            plan: Plan::new(j.get("seed").int() as u64, cause, j.get("stalls").int() as usize),
            role: Role::parse(j.get("role").str())?,
            silent: j.get("silent").bool(),
            dir: j.get("dir").str().into(),
            memory_cap_mb: j.get("memory_cap_mb").int() as u64,
        })
    }

    pub fn file(&self, name: &str) -> String {
        format!("{}\\{name}.dat", self.dir)
    }

    /// Runs `act` at every planned moment, `late` milliseconds after the culprit's own start, and
    /// tells it the moment the stall should be over.
    fn at_each_stall(&self, start: i64, late: u32, mut act: impl FnMut(i64)) {
        for s in &self.plan.stalls {
            sleep_until(start + ticks(f64::from(s.at_ms + late)));
            act(start + ticks(f64::from(s.at_ms + 2 * LEAD_MS + s.hold_ms)));
        }
    }

    /// Holds the others up until `end`: by working or by sleeping, as the plan says.
    pub fn hold_until(&self, end: i64) {
        if self.plan.busy {
            spin_until(end)
        } else {
            sleep_until(end)
        }
    }
}

/// Size of the files that are read and written past the cache.
pub const BIG_FILE: u64 = 192 << 20;
const FLOOD_LEAD_MS: f64 = 500.0;
/// Quick questions before a slow one: from when, until when, how often.
pub const CHAT_MS: f64 = 6_000.0;
pub const CHAT_END_MS: f64 = 800.0;
pub const CHAT_EVERY_MS: u32 = 600;

/// What a program does from "ready" on. The common start arrives through the receiver.
pub type Play = Box<dyn FnOnce(Receiver<i64>)>;

/// Waits for the common start, then acts.
pub fn from_start(act: impl FnOnce(i64) + 'static) -> Play {
    Box::new(move |start| {
        if let Ok(t) = start.recv() {
            act(t);
        }
    })
}

/// Entry point for a program of the cast. Returns only on failure.
pub fn run() -> String {
    let mut first = String::new();
    let _ = std::io::stdin().read_line(&mut first);
    let Some(orders) = Json::parse(&first).ok().as_ref().and_then(Orders::from_json) else {
        return "this program is part of the arena and is started by it".into();
    };
    let play = match prepare(orders) {
        Ok(p) => p,
        Err(e) => return e,
    };
    println!("ready");
    let (send, start) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut lines = std::io::stdin().lines();
        if let Some(t) = lines.next().and_then(|l| l.ok()).and_then(|l| l.trim().parse::<i64>().ok()) {
            let _ = send.send(t);
            // When the runner closes our input, or dies, the play is over.
            while lines.next().is_some() {}
        }
        std::process::exit(0);
    });
    play(start);
    loop {
        sleep_ms(60_000);
    }
}

fn together(threads: Vec<std::thread::JoinHandle<()>>) {
    threads.into_iter().for_each(|t| drop(t.join()));
}

/// Something the log should show.
pub fn note(words: &str) {
    println!("{}", Json::obj([("note", words.into())]));
}

/// Everything slow or failure-prone happens here, before "ready".
fn prepare(o: Orders) -> Result<Play, String> {
    Ok(match o.role {
        Role::Victim => return super::victim::prepare(o),
        Role::Noise(n) => from_start(move |_| noise(&o, n)),
        Role::Decoy | Role::DecoyFriend => return decoy(o),
        Role::Beside => return super::start::beside(o),
        Role::Scanner => return super::start::scanner(o),
        Role::Asker => super::victim::asker(o),
        Role::Culprit => return culprit(o),
        Role::MidA if o.plan.cause == Cause::HelperFlood => {
            serve(o.plan.object(0), one_worker_service(4.0))?;
            Box::new(|_| ())
        }
        // First program of a chain: takes the lock the victim wants, then asks the next one.
        Role::MidA => {
            let m = mutex(o.plan.object(1))?;
            let next = Caller::connect(o.plan.object(0))?;
            from_start(move |start| {
                let ask = |n: u64| {
                    lock(&m);
                    next.ask(n);
                    unlock(&m);
                };
                if o.plan.cause.known() {
                    // The same question before, with quick answers. The last one long enough before
                    // the slow one that they do not get in each other's way.
                    for s in &o.plan.stalls {
                        let begin = start + ticks(f64::from(s.at_ms + LEAD_MS));
                        sleep_until(begin - ticks(CHAT_MS));
                        while qpc() < begin - ticks(CHAT_END_MS) {
                            ask(0);
                            sleep_ms(CHAT_EVERY_MS);
                        }
                        sleep_until(begin);
                        let end = start + ticks(f64::from(s.at_ms + 2 * LEAD_MS + s.hold_ms));
                        ask(if o.silent { 0 } else { end as u64 });
                    }
                    return;
                }
                o.at_each_stall(start, LEAD_MS, |end| ask(if o.silent { 0 } else { end as u64 }))
            })
        }
        // Second program of the long chain: to answer, it needs a lock the culprit has.
        Role::MidB => {
            let m = mutex(o.plan.object(2))?;
            serve(o.plan.object(0), move |_| {
                lock(&m);
                work(0.5);
                unlock(&m);
            })?;
            Box::new(|_| ())
        }
        Role::Child => return Err("a child is started by the culprit, not by the runner".into()),
    })
}

/// A service with many callers and a single worker, as many real ones are built: every request
/// costs `each_ms` of processor time and waits for those before it.
fn one_worker_service(each_ms: f64) -> impl Fn(u64) + Send + Sync + 'static {
    // Tickets handed out and tickets finished.
    let shared = Arc::new((Mutex::new((0u64, 0u64)), Condvar::new()));
    let worker = shared.clone();
    std::thread::spawn(move || loop {
        let mut n = worker.0.lock().unwrap();
        while n.0 == n.1 {
            n = worker.1.wait(n).unwrap();
        }
        drop(n);
        work(each_ms);
        worker.0.lock().unwrap().1 += 1;
        worker.1.notify_all();
    });
    move |_| {
        let mut n = shared.0.lock().unwrap();
        n.0 += 1;
        let mine = n.0;
        shared.1.notify_all();
        while n.1 < mine {
            n = shared.1.wait(n).unwrap();
        }
    }
}

/// The lowest priority that holds up the window in front. Windows for people lifts what the program
/// in front does after a wait from 8 up to 12, so 10 and 12 are too little there.
fn just_above() -> u32 {
    if for_people() {
        HIGH_PRIORITY_CLASS
    } else {
        ABOVE_NORMAL_PRIORITY_CLASS
    }
}

/// Server 2022 needs more for the few busy threads of hog: at 10 the window in front got its turn after
/// a time slice of 188 ms or so (24 of 24 void in hog-back and hog-alone).
fn above_for_hog() -> u32 {
    if for_people() || build() < 26_100 {
        HIGH_PRIORITY_CLASS
    } else {
        ABOVE_NORMAL_PRIORITY_CLASS
    }
}

fn culprit(o: Orders) -> Result<Play, String> {
    let n = processors();
    Ok(match o.plan.cause.plain() {
        Cause::Chain2Known | Cause::SlowNetKnown | Cause::OwnWorkBack | Cause::HogBack | Cause::Chain3Back | Cause::HungWindowBack | Cause::HogAlone | Cause::Chain3Alone | Cause::MemoryStart | Cause::MemoryOld | Cause::MemorySwap | Cause::HungWindowAsked | Cause::Broadcast => {
            return Err("not a plain cause".into())
        }
        Cause::Hog | Cause::HighBurst => {
            let high = o.plan.cause == Cause::HighBurst;
            // At normal priority Windows lets the window in front pass, and nothing freezes.
            process_class(if high { HIGH_PRIORITY_CLASS } else { above_for_hog() });
            from_start(move |start| {
                o.at_each_stall(start, 0, |end| {
                    if !o.silent {
                        let count = if high { n } else { 4 * n };
                        together((0..count).map(|_| std::thread::spawn(move || spin_until(end))).collect());
                    }
                })
            })
        }
        Cause::ChildSwarm => {
            let exe = format!("{}\\{}.exe", o.dir, o.plan.exe(Role::Child));
            process_class(just_above());
            from_start(move |start| {
                o.at_each_stall(start, 0, |end| {
                    let starter = |_| {
                        let exe = exe.clone();
                        std::thread::spawn(move || {
                            let mut pids = Vec::new();
                            while qpc() < end {
                                match run_program(&exe, "150", just_above(), 10_000) {
                                    Some(pid) => pids.push(Json::from(i64::from(pid))),
                                    None => sleep_ms(5),
                                }
                            }
                            pids
                        })
                    };
                    if !o.silent {
                        let all: Vec<_> = (0..4 * n).map(starter).collect();
                        let pids = all.into_iter().filter_map(|t| t.join().ok()).flatten().collect();
                        // For the scorer: a name can no longer be looked up once the child is gone.
                        println!("{}", Json::obj([("children", Json::Arr(pids))]));
                    }
                })
            })
        }
        Cause::DiskFlood => {
            // Many large orders at once, or the disk still finds time for the victim. Files and memory
            // are ready before: making them would take longer than an undisturbed victim needs.
            const PIECE: u64 = 4 << 20;
            let path = o.file(o.plan.object(3));
            make_big_file(&path)?;
            let hands = (0..64)
                .map(|i| {
                    let (f, mut b) = (open(&path, Open::Direct)?, Block::new(PIECE as usize).ok_or("no memory")?);
                    b.bytes().fill(i);
                    Ok((f, b, Rng::new(u64::from(i) + 1)))
                })
                .collect::<Result<Vec<_>, String>>()?;
            let (hands, silent, plan) = (Arc::new(std::sync::Mutex::new(hands)), o.silent, o.plan.clone());
            from_start(move |start| {
                for s in &plan.stalls {
                    // The flood is there before the victim needs the disk, as with a real copy job.
                    sleep_until(start + ticks(f64::from(s.at_ms) - FLOOD_LEAD_MS));
                    let end = start + ticks(f64::from(s.at_ms + 2 * LEAD_MS + s.hold_ms));
                    if silent {
                        continue;
                    }
                    let mut hands = hands.lock().unwrap_or_else(|e| e.into_inner());
                    let done: u64 = std::thread::scope(|all| {
                        let flood = |(i, (f, b, r)): (usize, &mut (Handle, Block, Rng))| {
                            let mut n = 0;
                            while qpc() < end {
                                let at = u64::from(r.range(0, (BIG_FILE / PIECE) as u32 - 1)) * PIECE;
                                n += u64::from(if i % 2 == 0 { write_at(f, at, b.bytes()) } else { read_at(f, at, b.bytes()) });
                            }
                            n
                        };
                        let threads: Vec<_> = hands.iter_mut().enumerate().map(|h| all.spawn(move || flood(h))).collect();
                        threads.into_iter().map(|t| t.join().unwrap_or(0)).sum()
                    });
                    let took = FLOOD_LEAD_MS + f64::from(2 * LEAD_MS + s.hold_ms);
                    note(&format!("flood {:.0} MB/s", (done * PIECE >> 20) as f64 / took * 1000.0));
                }
            })
        }
        Cause::Mutex | Cause::Chain3 => {
            // In the long chain this is the lock the second program needs.
            let m = mutex(o.plan.object(if o.plan.cause == Cause::Mutex { 1 } else { 2 }))?;
            from_start(move |start| {
                o.at_each_stall(start, 0, |end| {
                    if !o.silent {
                        lock(&m);
                        o.hold_until(end);
                        unlock(&m);
                    }
                })
            })
        }
        Cause::FileLock => {
            let f = open(&o.file(o.plan.object(3)), Open::Shared)?;
            write_at(&f, 0, &[1; 2048]);
            from_start(move |start| {
                o.at_each_stall(start, 0, |end| {
                    if !o.silent && lock_file(&f) {
                        o.hold_until(end);
                        unlock_file(&f);
                    }
                })
            })
        }
        Cause::FileOpen => {
            let path = o.file(o.plan.object(3));
            write_at(&open(&path, Open::Shared)?, 0, &[1; 2048]);
            from_start(move |start| {
                o.at_each_stall(start, 0, |end| {
                    if !o.silent {
                        let f = open(&path, Open::Alone);
                        o.hold_until(end);
                        drop(f);
                    }
                })
            })
        }
        Cause::HelperFlood => {
            // Connected in advance, silent or not, so that both runs look alike.
            let callers: Result<Vec<Caller>, String> = (0..40).map(|_| Caller::connect(o.plan.object(0))).collect();
            let callers: Vec<Arc<Caller>> = callers?.into_iter().map(Arc::new).collect();
            from_start(move |start| {
                o.at_each_stall(start, 0, |end| {
                    if !o.silent {
                        let caller = |c: Arc<Caller>| std::thread::spawn(move || while qpc() < end && c.ask(0) {});
                        together(callers.iter().cloned().map(caller).collect());
                    }
                })
            })
        }
        Cause::HungWindow => {
            let start = super::victim::sluggish_window(o)?;
            from_start(move |t| drop(start.send(t)))
        }
        Cause::Paste => {
            let start = super::victim::copied_from(o)?;
            from_start(move |t| drop(start.send(t)))
        }
        Cause::Chain2 => {
            let name = o.plan.object(0).to_string();
            serve(&name, move |end| if end == 0 { work(0.5) } else { o.hold_until(end as i64) })?;
            Box::new(|_| ())
        }
        Cause::SlowNet => {
            let listener = std::net::TcpListener::bind("127.0.0.1:0").map_err(|e| e.to_string())?;
            let port = listener.local_addr().map_err(|e| e.to_string())?.port();
            // The victim is started later and finds the number of the door here.
            std::fs::write(o.file(o.plan.object(4)), port.to_string()).map_err(|e| e.to_string())?;
            std::thread::spawn(move || {
                for mut s in listener.incoming().flatten() {
                    let o = o.clone();
                    std::thread::spawn(move || {
                        let mut b = [0u8; 8];
                        while s.read_exact(&mut b).is_ok() {
                            if !o.silent {
                                o.hold_until(i64::from_le_bytes(b));
                            }
                            if s.write_all(&b).is_err() {
                                return;
                            }
                        }
                    });
                }
            });
            Box::new(|_| ())
        }
        Cause::Memory if o.plan.cause.after_shortage() => {
            let exe = format!("{}\\{}.exe", o.dir, o.plan.exe(Role::Child));
            from_start(move |start| {
                for (i, s) in o.plan.stalls.iter().enumerate().filter(|_| !o.silent) {
                    let used = start + ticks(f64::from(s.at_ms + 2 * LEAD_MS));
                    let [from, more, to] = eaten_ms(i).map(|t| used - ticks(f64::from(t)));
                    sleep_until(from);
                    let (exe, words) = (exe.clone(), format!("eat {} {more} {to}", o.memory_cap_mb));
                    let eater = std::thread::spawn(move || run_program(&exe, &words, 0, 40_000));
                    let (mut least, mut promised, mut short, mut last) = (u64::MAX, u64::MAX, 0, qpc());
                    while !eater.is_finished() {
                        let left = memory_mb().1;
                        least = least.min(left);
                        promised = promised.min(promised_mb());
                        sleep_ms(50);
                        let now = qpc();
                        short += if left < 100 { now - last } else { 0 };
                        last = now;
                    }
                    let gone = ms(used - qpc());
                    let pid = eater.join().ok().flatten();
                    println!("{}", Json::obj([("children", Json::Arr(pid.iter().map(|p| i64::from(*p).into()).collect()))]));
                    let (all, free) = memory_mb();
                    note(&format!("eater {} left {least} of {all} MB free ({promised} MB with the swap file), under 100 MB for {:.0} ms, and was gone {gone:.0} ms before the freeze, then {free} MB free", i + 1, ms(short)));
                }
            })
        }
        Cause::Memory => from_start(move |start| {
            if !o.silent {
                let greedy = |s: &Planned| (start + ticks(f64::from(s.at_ms)) - ticks(f64::from(PRESSURE_MS)), start + ticks(f64::from(s.at_ms + s.hold_ms)));
                eat_memory(o.memory_cap_mb, o.plan.stalls.iter().map(greedy).collect());
            }
        }),
        Cause::OwnWork | Cause::OwnWait | Cause::OwnTimer | Cause::ColdStart | Cause::ColdStartScan | Cause::DeadFolder => return Err("the victim has nobody else to blame here".into()),
    })
}

/// `eat CAP FROM TO`: takes nearly all memory, from FROM on more than there is, and ends at TO.
pub fn eater(args: &[String]) {
    let number = |n: usize| args.get(n).and_then(|a| a.parse::<i64>().ok()).unwrap_or(0);
    let (from, to) = (number(1), number(2));
    eat_memory(number(0).max(0) as u64, vec![(from, to)]);
    sleep_until(to);
}

/// Free memory the culprit leaves at first, and what it takes on top of that during a stall.
const LEFT_MB: u64 = 600;
const BURST_MB: u64 = 3_072;

/// Takes nearly all free memory and keeps using it. In the given times it takes more than there is,
/// so that Windows has to send what others have not used for a while to the disk; afterwards it
/// gives that part back. Without the giving back the whole computer stood still for minutes.
fn eat_memory(cap_mb: u64, bursts: Vec<(i64, i64)>) {
    let (eaten, more) = (Arc::new(AtomicU64::new(0)), Arc::new(AtomicU64::new(0)));
    let burst_mb = BURST_MB.min(cap_mb);
    for _ in 0..processors() {
        let (eaten, more, bursts) = (eaten.clone(), more.clone(), bursts.clone());
        let new = |mb: usize| {
            // Different contents, so that Windows can neither share nor squeeze them well.
            let mut b = Block::new(mb << 20)?;
            let mut r = Rng::new(qpc() as u64);
            b.bytes().chunks_mut(8).for_each(|c| c.copy_from_slice(&r.next().to_le_bytes()));
            Some(b)
        };
        std::thread::spawn(move || {
            let in_burst = || bursts.iter().any(|(from, to)| (*from..*to).contains(&qpc()));
            let (mut mine, mut extra): (Vec<Block>, Vec<Block>) = (Vec::new(), Vec::new());
            let mut full = false;
            loop {
                let burst = in_burst();
                if !burst && !extra.is_empty() {
                    extra.clear();
                    more.store(0, Ordering::Relaxed);
                }
                if burst && more.load(Ordering::Relaxed) + 16 <= burst_mb {
                    more.fetch_add(16, Ordering::Relaxed);
                    extra.extend(new(16));
                    continue;
                }
                full |= memory_mb().1 <= LEFT_MB || eaten.load(Ordering::Relaxed) + 64 > cap_mb;
                if !full && !burst {
                    eaten.fetch_add(64, Ordering::Relaxed);
                    mine.extend(new(64));
                    continue;
                }
                // Uses every page again. Stops at once when the time is over: a page that has gone
                // to the disk costs a thousand times as much.
                'all: for b in mine.iter_mut().chain(&mut extra) {
                    for piece in b.bytes().chunks_mut(1 << 20) {
                        piece.iter_mut().step_by(4096).for_each(|x| *x = x.wrapping_add(1));
                        if burst && !in_burst() {
                            break 'all;
                        }
                    }
                }
                sleep_ms(if burst { 5 } else { 300 });
            }
        });
    }
}

pub fn make_big_file(path: &str) -> Result<(), String> {
    make_file(path, BIG_FILE >> 20)
}

pub fn make_file(path: &str, size_mb: u64) -> Result<(), String> {
    let f = open(path, Open::Direct)?;
    let mut b = Block::new(1 << 20).ok_or("no memory")?;
    let mut r = Rng::new(3);
    b.bytes().chunks_mut(8).for_each(|c| c.copy_from_slice(&r.next().to_le_bytes()));
    for mb in 0..size_mb {
        if !write_at(&f, mb << 20, b.bytes()) {
            return Err(last_error("the test file could not be written"));
        }
    }
    Ok(())
}

/// An everyday background program: wakes often, does a little, hands work between its threads.
fn noise(o: &Orders, n: u32) {
    let seed = o.plan.seed.wrapping_mul(31) ^ u64::from(n);
    let (tx, rx) = std::sync::mpsc::channel::<f64>();
    std::thread::spawn(move || rx.into_iter().for_each(work));
    let path = o.file(&format!("n{n}"));
    for part in 0..2u64 {
        let (tx, path) = (tx.clone(), path.clone());
        std::thread::spawn(move || {
            let mut r = Rng::new(seed ^ (part << 32));
            loop {
                sleep_ms(r.range(3, 60));
                match r.range(0, 9) {
                    0 => drop(std::fs::write(&path, vec![part as u8; r.range(1, 64) as usize * 1024])),
                    1 => drop(std::fs::read(&path)),
                    2..=4 => drop(tx.send(f64::from(r.range(1, 20)) / 10.0)),
                    _ => work(f64::from(r.range(1, 15)) / 10.0),
                }
            }
        });
    }
    // All of them share one lock of their own, as programs with a common library do.
    let own = mutex(o.plan.object(5));
    let mut r = Rng::new(seed ^ 77);
    loop {
        sleep_ms(r.range(20, 200));
        if let Ok(m) = &own {
            lock(m);
            work(0.3);
            unlock(m);
        }
    }
}

/// Conspicuous at exactly the wrong moment, and innocent.
fn decoy(o: Orders) -> Result<Play, String> {
    let early = |s: &Planned, start: i64| start + ticks(f64::from(s.at_ms) - 150.0);
    let late = |s: &Planned, start: i64| start + ticks(f64::from(s.at_ms + s.hold_ms + 2 * LEAD_MS + 250));
    Ok(match (o.plan.decoy, o.role) {
        (Decoy::Sleeper, role) => {
            let m = mutex(o.plan.object(6))?;
            let friend = role == Role::DecoyFriend;
            from_start(move |start| {
                for s in &o.plan.stalls {
                    sleep_until(early(s, start) + if friend { ticks(30.0) } else { 0 });
                    lock(&m);
                    if !friend {
                        sleep_until(late(s, start));
                    }
                    unlock(&m);
                }
            })
        }
        (Decoy::Processor, _) => from_start(move |start| {
            process_class(BELOW_NORMAL_PRIORITY_CLASS);
            for s in &o.plan.stalls {
                sleep_until(early(s, start));
                spin_until(late(s, start));
            }
        }),
        (Decoy::Disk, _) => from_start(move |start| {
            let path = o.file(o.plan.object(7));
            for s in &o.plan.stalls {
                sleep_until(early(s, start));
                while qpc() < late(s, start) {
                    let _ = std::fs::write(&path, vec![7u8; 256 << 10]);
                    sleep_ms(50);
                }
            }
        }),
        (Decoy::None, _) => return Err("no decoy in this round".into()),
    })
}
