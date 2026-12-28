//! Invented worlds with a known culprit: played with holes in them, and written as Windows recordings to be damaged.
#![allow(dead_code, unused)]
include!(concat!(env!("OUT_DIR"), "/worlds.rs"));
#[path = "../../../crates/etl/tests/builder/mod.rs"]
mod builder;
use crate::holes::{self, Tally};
use builder::Etl;
use lagcam_etl::{read_with, Driver, Known, Recording};
use std::collections::HashMap;

const DRIVERS: u64 = 0xffff_f800_1000_0000;
const CORE: u64 = 0xffff_f800_0010_0000;
const TICK: u64 = 100; // ns

/// The world as Windows would have recorded it: every processor fills buffers of its own.
/// Also gives what the program asks Windows for afterwards.
pub fn to_etl(t: &Trace, buffer: usize, extra: &dyn Fn(&mut builder::Buf)) -> (Vec<u8>, Known) {
    let n = t.cpus.max(1) as usize;
    let mut e = Etl { size: buffer, cpus: n as u32, ..Default::default() };
    // (time, processor, writer); a Vec per processor keeps the order
    type Put = Box<dyn Fn(&mut builder::Buf)>;
    let mut all: Vec<Vec<Put>> = (0..n).map(|_| vec![]).collect();
    let mut at: HashMap<Tid, usize> = HashMap::new();
    let mut begun: HashMap<u64, (u64, Tid, u32, bool, u64)> = HashMap::new();
    let mut files: HashMap<Str, u64> = HashMap::new();
    let ts = |ns: Ns| 10_000 + ns / TICK;
    let net = t.strings.iter().position(|s| s == "tcpip.sys").unwrap_or(0) as u64;
    // the list at the beginning of a recording, and every start during it
    let mut starts: Vec<(Ns, Pid)> = t.started.iter().map(|(p, at)| (*at, *p)).collect();
    starts.sort();
    for (at, pid) in starts {
        let name = t.processes.get(&pid).map_or(String::new(), |p| p.name.clone());
        let (now, opcode) = if at == 0 { (10_000, 3) } else { (ts(at), 1) };
        all[0].push(Box::new(move |b| b.process(now, opcode, pid, 4, &name, &name)));
    }
    for ev in &t.events {
        let now = ts(ev.t);
        match ev.kind {
            Kind::Switch { cpu, prev, next, off, .. } => {
                at.remove(&prev);
                at.insert(next, cpu as usize);
                let (state, reason) = match off {
                    Off::Runnable => (1, 32),
                    Off::Wait(Why::Sleep) => (5, 4),
                    Off::Wait(Why::Io) => (5, 0),
                    Off::Wait(Why::PageIn) => (5, 2),
                    Off::Wait(Why::Object) => (5, 6),
                    Off::Wait(Why::Queue) => (5, 15),
                    Off::Wait(Why::Reply) => (5, 17),
                    Off::Wait(Why::Window) => (5, 13),
                    Off::Wait(Why::Exited) => (4, 22),
                    Off::Wait(Why::NoMemory) => (5, 8),
                    Off::Wait(Why::Quota) => (5, 24),
                    Off::Wait(Why::Lock) => (5, 28),
                    Off::Wait(Why::Unknown) => (5, 60),
                };
                all[cpu as usize % n].push(Box::new(move |b| b.switch(now, prev, next, state, reason)));
            }
            Kind::Wake { target, by } => {
                let cpu = match by {
                    Waker::Thread(w) => at.get(&w).copied(),
                    _ => None,
                };
                let c = cpu.unwrap_or(target as usize) % n;
                // Windows notes data that has arrived and for which program, then wakes who waited for it.
                if by == Waker::Network {
                    let pid = t.threads.get(&target).map_or(0, |x| x.pid);
                    all[c].push(Box::new(move |b| b.received(now, false, pid)));
                }
                // Windows raises whoever gets data from the network by two
                all[c].push(Box::new(move |b| match by {
                    Waker::Network => b.raised(now, target, 1, 2),
                    _ => b.ready(now, target, cpu.is_none() as u8),
                }));
                let routine = match by {
                    _ if cpu.is_some() => None,
                    Waker::Timer => Some((69, CORE + 0x1000)),
                    Waker::Driver(m) => Some((68, DRIVERS + m as u64 * 0x10_0000 + 0x100)),
                    Waker::Network => Some((68, DRIVERS + net * 0x10_0000 + 0x100)),
                    _ => Some((68, CORE + 0x1000)),
                };
                if let Some((kind, address)) = routine {
                    all[c].push(Box::new(move |b| b.routine(now + 1, kind, now - 1, address)));
                }
            }
            Kind::IoStart { id, tid, bytes, write, file, .. } => {
                let key = file.map_or(0, |f| {
                    let k = files.len() as u64 + 1;
                    *files.entry(f).or_insert(0xffff_c000_0000_0000 + k * 0x100)
                });
                begun.insert(id, (now, tid, bytes, write, key));
                let c = at.get(&tid).copied().unwrap_or(0) % n;
                all[c].push(Box::new(move |b| b.io_init(now, write as u16, 0xffff_a000_0000_0000 + id * 16, tid)));
            }
            Kind::IoDone { id, dev } => {
                if let Some((from, tid, bytes, write, key)) = begun.remove(&id) {
                    all[id as usize % n].push(Box::new(move |b| b.io_done(now, write as u16, dev, bytes, key, 0xffff_a000_0000_0000 + id * 16, now - from, tid)));
                }
            }
            Kind::HardFault { tid, took, file } => {
                let c = at.get(&tid).copied().unwrap_or(0) % n;
                let key = file.map_or(0, |f| {
                    let k = files.len() as u64 + 1;
                    *files.entry(f).or_insert(0xffff_c000_0000_0000 + k * 0x100)
                });
                all[c].push(Box::new(move |b| b.hard_fault(now, now - took / TICK, key, tid)));
            }
            Kind::Driver { cpu, took, module } => {
                let address = DRIVERS + module as u64 * 0x10_0000 + 0x100;
                all[cpu as usize % n].push(Box::new(move |b| b.routine(now, 68, now - took / TICK, address)));
            }
        }
    }
    let names = files.iter().map(|(f, key)| (*key, t.strings.get(*f as usize).cloned().unwrap_or_default())).collect::<Vec<_>>();
    for (key, name) in names {
        all[0].insert(0, Box::new(move |b| b.file(10_000, 0, key, &name)));
    }
    for (c, puts) in all.into_iter().enumerate() {
        let mut puts = puts.into_iter().peekable();
        while puts.peek().is_some() {
            e.buf(c as u16, |b| {
                while b.events.len() + 72 + 128 < buffer {
                    let Some(p) = puts.next() else { break };
                    p(b);
                }
            });
        }
    }
    e.buf(0, extra);
    // Windows numbers a buffer when it begins it, so the numbers follow the time
    let begun = |b: &builder::Buf| -> u64 {
        let at = if matches!(b.events.get(2), Some(16 | 17)) { 8 } else { 16 };
        b.events.get(at..at + 8).map_or(u64::MAX, |x| u64::from_le_bytes(x.try_into().unwrap()))
    };
    let mut order: Vec<usize> = (0..e.bufs.len()).collect();
    order.sort_by_key(|i| begun(&e.bufs[*i]));
    for (n, i) in order.into_iter().enumerate() {
        e.bufs[i].seq = n as u64 + 1;
    }
    let known = Known {
        processes: t.processes.iter().map(|(p, x)| (*p, x.clone())).collect(),
        threads: t.threads.iter().map(|(t, x)| (*t, x.pid)).collect(),
        drivers: t
            .strings
            .iter()
            .enumerate()
            .map(|(i, s)| Driver { base: DRIVERS + i as u64 * 0x10_0000, size: 0x10_0000, name: s.clone() })
            .chain([Driver { base: CORE, size: 0x10_0000, name: "ntoskrnl.exe".into() }])
            .collect(),
        ..Default::default()
    };
    (e.bytes(), known)
}

/// A stall of the world on the clock of the recording made from it.
pub fn stall_in(r: &Recording, victim: Tid, s: &(Ns, Ns)) -> Stall {
    let to = r.ns(10_000 + s.1 / TICK);
    Stall { victim: r.thread_at(victim, to), from: r.ns(10_000 + s.0 / TICK), to }
}

fn say(kind: &str, x: &Tally) {
    println!("  {kind:34} right {:6}  unsure {:6}  WRONG {:4}  wrong already before {:4}", x.right, x.unsure, x.wrong, x.wrong_before);
}

const FILES: [&str; 5] = ["untouched", "without some buffers", "with overwritten bytes", "the culprit has ended", "its numbers belong to somebody else"];

/// The culprit ends 20 ms after the stall, before we ask Windows who is who. `reused`: 5 ms later a new program
/// gets the same process and thread numbers.
fn gone(c: &Case, end: Ns, reused: bool) -> Option<(Vec<u8>, Known)> {
    let pid = c.trace.processes.iter().filter(|p| p.1.name == c.truth).map(|p| *p.0).max()?;
    let tids: Vec<Tid> = c.trace.threads.iter().filter(|t| t.1.pid == pid).map(|t| *t.0).collect();
    let mut t = c.trace.clone();
    let last = end + 20 * MS;
    let of = |k: &Kind| match k {
        Kind::Switch { prev, next, .. } => tids.contains(prev) || tids.contains(next),
        Kind::Wake { target, by } => tids.contains(target) || matches!(by, Waker::Thread(w) if tids.contains(w)),
        _ => false,
    };
    t.events.retain(|e| e.t < last || !of(&e.kind));
    let (at, name) = (10_000 + last / TICK, c.truth.clone());
    let (file, mut known) = to_etl(&t, 65536, &|b| {
        for t in &tids {
            b.thread(at, 2, pid, *t, "");
        }
        b.process(at + 1, 2, pid, 4, &name, &format!("\"C:\\Apps\\{name}\""));
        if reused {
            b.process(at + 50_000, 1, pid, 4, "innocent.exe", "innocent.exe");
            for t in &tids {
                b.thread(at + 50_001, 1, pid, *t, "");
            }
        }
    });
    known.processes.retain(|p| p.0 != pid);
    known.threads.retain(|t| !tids.contains(&t.0));
    if reused {
        known.processes.push((pid, Process { name: "innocent.exe".into(), path: None, parent: 4 }));
        known.threads.extend(tids.iter().map(|t| (*t, pid)));
    }
    Some((file, known))
}

/// Windows counts what it could not write, but says nothing about what a full ring overwrote, or about programs
/// it no longer knows. The other holes cannot happen silently; the engine should still notice them.
fn silent(k: usize) -> bool {
    matches!(k, 3 | 4 | 5 | 12)
}

/// The rule about holes, on worlds. True = kept everywhere.
pub fn holes(worlds: u64, seed: u64, only: Option<&str>) -> bool {
    let mut tally = vec![[Tally::default(); 2]; holes::KINDS.len()];
    let mut etl = [Tally::default(); 5];
    let mut full_wrong = 0;
    let mut answers = 0;
    let mut empty = vec![];
    let mut shown: HashMap<String, u32> = HashMap::new();
    // one example of each sort is enough to repeat it
    let mut tell = |sort: String, text: String| {
        let n = shown.entry(sort).or_default();
        *n += 1;
        if *n <= 1 {
            println!("{text}");
        }
    };
    for cause in CAUSES.iter().filter(|c| only.is_none_or(|o| **c == o)) {
        let before = answers;
        for w in 0..worlds {
            let id = seed + w * 7919;
            let c = world(id, cause);
            let truth = |n: &str| n == c.truth || *cause == "swarm of children" && n == "child.exe"; // as in the test of the engine
            let mut r = crate::rng::Rng::new(id);
            let (file, known) = to_etl(&c.trace, *r.pick(&[4096usize, 16384, 65536]), &|_| ());
            for s in c.stalls.iter().take(3) {
                let stall = Stall { victim: c.victim, from: s.0, to: s.1 };
                let full = safe(&c.trace, &stall);
                answers += 1;
                if full.sure > Sure::Unsure && !truth(&holes::name(&full.culprit)) {
                    full_wrong += 1;
                    tell(format!("full {cause}"), format!("wrong without any hole: {cause}, seed {id}, stall {} ms: wanted {}, got {} {:?}", (s.1 - s.0) / MS, c.truth, holes::name(&full.culprit), full.sure));
                }
                for k in 0..holes::KINDS.len() {
                    for honest in [true, false] {
                        for round in 0..3u64 {
                            let own = id ^ (k as u64) << 32 ^ (honest as u64) << 40 ^ round << 48 ^ s.0;
                            let t = holes::cut(&c.trace, &stall, k, honest, &mut crate::rng::Rng::new(own));
                            let mut v = safe(&t, &stall);
                            if silent(k) && !reaches(&t, &stall) {
                                v.sure = Sure::Unsure; // so does the program itself, see `answer` in crates/win/src/explain.rs
                            }
                            if tally[k][honest as usize].add(&truth, &full, &v) {
                                tell(format!("{k} {honest}"), format!(
                                    "WRONG after a hole: {cause}, seed {id}, stall {}..{} ms, hole \"{}\", {}, round {round}, {} of {} events left: wanted {}, got {} {:?} {:?} (full: {:?})",
                                    s.0 / MS, s.1 / MS, holes::KINDS[k], if honest { "told" } else { "not told" }, t.events.len(), c.trace.events.len(), c.truth, holes::name(&v.culprit), v.how, v.sure, full.sure
                                ));
                            }
                        }
                    }
                }
                // The same world as a file: untouched, with whole buffers gone, with bytes overwritten.
                for (i, how) in FILES.iter().enumerate() {
                    let (mut f, mut known) = (file.clone(), known.clone());
                    if i > 2 {
                        match gone(&c, s.1, i == 4) {
                            Some(x) => (f, known) = x,
                            None => continue,
                        }
                    }
                    let size = u32::from_le_bytes([f[0], f[1], f[2], f[3]]) as usize;
                    let mut gone = String::new();
                    if i == 1 {
                        let share = *r.pick(&[2.0, 10.0, 40.0]);
                        let keep: Vec<bool> = (0..file.len().div_ceil(size)).map(|n| n == 0 || !r.percent(share)).collect();
                        let missing: Vec<usize> = (0..keep.len()).filter(|n| !keep[*n]).collect();
                        gone = format!(", missing {} of {} buffers of {size}: {:?}", missing.len(), keep.len(), &missing[..missing.len().min(12)]);
                        f = file.chunks(size).zip(&keep).filter(|(_, k)| **k).flat_map(|(c, _)| c.to_vec()).collect();
                    } else if i == 2 {
                        for _ in 0..*r.pick(&[1, 20, 400]) {
                            let at = size + r.below(f.len() - size);
                            f[at] = r.next() as u8;
                        }
                    }
                    let Ok(mut rec) = read_with(&f, &known) else { continue };
                    rec.trace.free = c.trace.free; // the program asks Windows for this itself
                    let stall = stall_in(&rec, c.victim, s);
                    let mut v = safe(&rec.trace, &stall);
                    if stall.from < rec.whole_from {
                        v.sure = Sure::Unsure; // the reader says that something may be missing there
                    }
                    if etl[i].add(&truth, &full, &v) {
                        tell(how.to_string(), format!("WRONG {how}: {cause}, seed {id}, stall {}..{} ms: wanted {}, got {} {:?} {:?} (full: {:?}), lost {}{gone}", s.0 / MS, s.1 / MS, c.truth, holes::name(&v.culprit), v.how, v.sure, full.sure, rec.trace.lost));
                    }
                }
            }
        }
        if answers == before {
            empty.push(*cause);
        }
    }
    // a cause nobody ever waited for has not been tested, and an engine that only says "not sure" is no engine
    let right: u64 = tally.iter().flatten().map(|x| x.right as u64).sum();
    println!("{answers} stalls in {worlds} worlds for each of {} causes; {full_wrong} wrong without any hole", if only.is_some() { 1 } else { CAUSES.len() });
    let (mut bad, mut unlikely) = (0, 0);
    for honest in [1, 0] {
        println!("{}", if honest == 1 { "the recorder says how much is missing:" } else { "nobody knows that something is missing:" });
        for (k, x) in tally.iter().enumerate() {
            say(holes::KINDS[k], &x[honest]);
            if honest == 1 || silent(k) {
                bad += x[honest].wrong;
            } else {
                unlikely += x[honest].wrong;
            }
        }
    }
    println!("written as a Windows recording and read back:");
    for (x, how) in etl.iter().zip(FILES) {
        say(how, x);
        bad += x.wrong;
    }
    let good = bad == 0 && full_wrong == 0 && right > 0 && empty.is_empty();
    println!("CHECK holes-never-make-it-wrong {} wrong={bad} right={right} stalls={answers} wrong_without_hole={full_wrong} causes_without_a_stall={empty:?}", if good { "PASS" } else { "FAIL" });
    println!("CHECK holes-that-cannot-happen {} wrong={unlikely}", if unlikely == 0 { "PASS" } else { "FAIL" });
    good
}

/// The same worlds with less said, or with an older story: what must the engine not conclude from them?
/// * Only the name of a network driver is there, no word of data that arrived: that never proves the network.
/// * The shortage of memory is over, much is free again, and a program that was there before (or of which nobody knows
///   since when) fetches its pages back: never its own fault. Shown: with one that has just started it may be.
/// Every one also with every kind of hole.
pub fn told_less(worlds: u64, seed: u64) -> bool {
    let kinds: [(&str, &[&str]); 3] = [
        ("network, only a driver's name", &["network", "network behind helper"]),
        ("pages come back, old program", &["memory", "memory without a swap file"]),
        ("pages come back, start unknown", &["memory", "memory without a swap file"]),
    ];
    let mut good = true;
    for (i, (what, causes)) in kinds.iter().enumerate() {
        let (mut stalls, mut bad, mut unlikely, mut unsure, mut right) = (0, 0, 0, 0, 0);
        let mut told: std::collections::BTreeMap<String, u32> = Default::default();
        for cause in causes.iter() {
            for w in 0..worlds {
                let id = seed + w * 7919;
                let mut c = world(id, cause);
                if i == 0 {
                    let Some(net) = c.trace.strings.iter().position(|s| s == "tcpip.sys") else { continue };
                    for e in &mut c.trace.events {
                        match &mut e.kind {
                            Kind::Wake { by, .. } if *by == Waker::Network => *by = Waker::Driver(net as Str),
                            _ => {}
                        }
                    }
                } else {
                    let app = c.trace.threads[&c.victim].pid;
                    c.trace.free = Some((3 << 30, 8 << 30));
                    c.trace.started.remove(&app);
                    if i == 1 {
                        c.trace.started.insert(app, 0);
                    }
                }
                for s in c.stalls.iter().take(3) {
                    let stall = Stall { victim: c.victim, from: s.0, to: s.1 };
                    let mut r = crate::rng::Rng::new(id ^ s.0);
                    let holes = (0..holes::KINDS.len() * 2).map(|k| holes::cut(&c.trace, &stall, k / 2, k % 2 == 0, &mut r));
                    let all: Vec<Trace> = std::iter::once(c.trace.clone()).chain(holes).collect();
                    stalls += 1;
                    for (k, t) in all.iter().enumerate() {
                        let v = safe(t, &stall);
                        let named = holes::name(&v.culprit);
                        if v.sure == Sure::Unsure {
                            unsure += 1;
                        } else if i > 0 && named == c.truth {
                            right += 1;
                        } else {
                            let (hole, honest) = (k.wrapping_sub(1) / 2, k % 2 == 1);
                            if k == 0 || honest || silent(hole) {
                                bad += 1;
                            } else {
                                unlikely += 1;
                            }
                            let hole = if k == 0 { "no hole".into() } else { format!("hole \"{}\", {}", holes::KINDS[hole], if honest { "told" } else { "not told" }) };
                            let n = told.entry(hole.clone()).or_default();
                            *n += 1;
                            if *n == 1 && told.len() <= 4 {
                                println!("WRONG {what}: {cause}, seed {id}, stall {}..{} ms, {hole}: got {named} {:?} {:?}", s.0 / MS, s.1 / MS, v.how, v.sure);
                            }
                        }
                    }
                }
            }
        }
        good &= bad == 0 && stalls > 0;
        println!("CHECK told-less-{} {} {what}: stalls={stalls} right={right} unsure={unsure} WRONG={bad} wrong_after_holes_that_cannot_happen={unlikely}", i + 1, if bad == 0 && stalls > 0 { "PASS" } else { "FAIL" });
    }
    good & odd_births(worlds, seed)
}

/// Windows is asked when every living program was started. A nonsense answer must not change the story of anybody else,
/// and nobody can have been started after the end of the recording.
fn odd_births(worlds: u64, seed: u64) -> bool {
    let (mut tries, mut others, mut later, mut taken) = (0, 0, 0, 0);
    for w in 0..worlds {
        let id = seed + w * 7919;
        let c = world(id, "hog");
        let mut pids: Vec<Pid> = c.trace.processes.keys().copied().collect();
        pids.sort();
        let end = 10_000 + c.trace.events.last().map_or(0, |e| e.t) / TICK;
        let files = [Some(to_etl(&c.trace, 4096, &|_| ())), gone(&c, c.stalls.first().map_or(0, |s| s.1), false), gone(&c, c.stalls.first().map_or(0, |s| s.1), true)];
        for (f, known) in files.into_iter().flatten() {
            // only a recording with gaps needs an answer from outside
            let size = u32::from_le_bytes([f[0], f[1], f[2], f[3]]) as usize;
            let f: Vec<u8> = f.chunks(size).enumerate().filter(|(n, _)| n % 7 != 3).flat_map(|(_, c)| c.to_vec()).collect();
            let Ok(plain) = read_with(&f, &known) else { continue };
            for pid in pids.iter().copied().chain([4_000_000]) {
                for born in [u64::MAX, u64::MAX / 2, end + 10_000_000, end + 1, 0, 1, end / 2] {
                    let mut k = known.clone();
                    k.born = vec![(pid, born)];
                    let Ok(r) = read_with(&f, &k) else { continue };
                    tries += 1;
                    let rest = |t: &Trace| -> std::collections::BTreeMap<Pid, Ns> { t.started.iter().filter(|x| *x.0 != pid).map(|x| (*x.0, *x.1)).collect() };
                    others += (rest(&r.trace) != rest(&plain.trace)) as u32;
                    later += r.trace.started.values().any(|t| *t > r.trace.events.last().map_or(0, |e| e.t)) as u32;
                    taken += (r.trace.started.get(&pid) != plain.trace.started.get(&pid)) as u32; // or the test tests nothing
                }
            }
        }
    }
    let good = taken > 0 && others == 0 && later == 0;
    println!("CHECK odd-start-times {} tries={tries} changed_somebody_else={others} started_after_the_end={later} believed={taken}", if good { "PASS" } else { "FAIL" });
    good
}

/// A small recording of an invented world, and its buffer size.
pub fn some_file(r: &mut crate::rng::Rng) -> (Vec<u8>, usize) {
    thread_local!(static MADE: std::cell::RefCell<Vec<(Vec<u8>, usize)>> = const { std::cell::RefCell::new(vec![]) });
    MADE.with(|m| {
        let mut m = m.borrow_mut();
        if m.len() < 40 {
            // always the same forty, so that a case can be played again alone
            for i in 0..40u64 {
                let size = [4096, 16384, 65536][i as usize % 3];
                let w = world(i * 7919 + 3, CAUSES[i as usize % CAUSES.len()]);
                let (file, _) = to_etl(&w.trace, size, &|_| ());
                let keep = file.len().min(400_000) / size * size;
                m.push((file[..keep].to_vec(), size));
            }
        }
        m[r.below(40)].clone()
    })
}

/// Every processor has events from before the stall on, and the recording goes on until its end.
fn reaches(t: &Trace, s: &Stall) -> bool {
    let mut first: HashMap<u16, Ns> = HashMap::new();
    for e in &t.events {
        if let Kind::Switch { cpu, .. } | Kind::Driver { cpu, .. } = e.kind {
            first.entry(cpu).or_insert(e.t);
        }
    }
    first.values().all(|t| *t <= s.from) && t.events.last().is_some_and(|e| e.t >= s.to)
}

/// A crash is counted elsewhere (`fuzz`); here it is only no answer.
fn safe(t: &Trace, s: &Stall) -> Verdict {
    let none = Verdict { culprit: Culprit::Unknown, how: How::Unknown, sure: Sure::Unsure, chain: vec![], shares: vec![], took: 0 };
    std::panic::catch_unwind(|| lagcam_core::explain(t, s)).unwrap_or(none)
}
