//! etlinfo <file.etl> [--all]     what is in a recording, and what the reader makes of it
//! etlinfo <file.etl> --check     is it consistent? Ends with 3 if not. Prints no names of
//!                                programs or files, only of drivers.
//! etlinfo <file.etl> --waits=12,34   how the waits of these threads began and ended
//! etlinfo <file.etl> --rounds=list.txt  the same for the known waits of `examples/waits.rs`
//! etlinfo <file.etl> --near=list.txt    what the kernel recorded right around those wake-ups
//! Names that `lagcam record` saved as <file.etl>.names are used if they are there.
#[path = "../tests/sanity/mod.rs"]
mod sanity;

use lagcam_core::model::*;
use lagcam_etl::{read_with, Driver, Known, Recording};
use std::collections::BTreeMap;
use std::time::Instant;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (options, paths): (Vec<_>, Vec<_>) = args.iter().partition(|a| a.starts_with("--"));
    let has = |o: &str| options.iter().any(|a| *a == o);
    let tids = options.iter().find_map(|a| a.strip_prefix("--waits=")).map(|l| l.split(',').filter_map(|t| t.parse().ok()).collect::<Vec<Tid>>());
    let list = options.iter().find_map(|a| a.strip_prefix("--rounds="));
    let near = options.iter().find_map(|a| a.strip_prefix("--near="));
    if paths.is_empty() || options.iter().any(|a| !["--all", "--check"].contains(&a.as_str()) && !a.starts_with("--waits=") && !a.starts_with("--rounds=") && !a.starts_with("--near=")) {
        eprintln!("etlinfo <file.etl> [--all | --check | --waits=<thread>,<thread>... | --rounds=<list> | --near=<list>]");
        std::process::exit(2);
    }
    let mut end = 0;
    for p in paths {
        let result = match (&tids, list) {
            (Some(t), _) => waits(p, t).map(|_| true),
            (_, Some(l)) => rounds(p, l).map(|_| true),
            _ if near.is_some() => around(p, near.unwrap()).map(|_| true),
            _ if has("--check") => check(p),
            _ => show(p, has("--all")).map(|_| true),
        };
        match result {
            Ok(true) => {}
            Ok(false) => end = 3,
            Err(e) => {
                eprintln!("{p}: {e}");
                end = 1;
            }
        }
    }
    std::process::exit(end);
}

/// Lines of "p pid parent name path", "b pid born", "t tid pid" and "d base size name", separated by tabs.
fn names(path: &str) -> Known {
    let mut k = Known::default();
    for l in std::fs::read_to_string(format!("{path}.names")).unwrap_or_default().lines() {
        let f: Vec<&str> = l.split('\t').collect();
        let n = |i: usize| f.get(i).and_then(|s| s.parse::<u64>().ok());
        match (f[0], n(1), n(2)) {
            ("p", Some(pid), Some(parent)) if f.len() > 3 => k.processes.push((pid as u32, Process { name: f[3].into(), path: None, parent: parent as u32 })),
            ("b", Some(pid), Some(born)) => k.born.push((pid as u32, born)),
            ("t", Some(tid), Some(pid)) => k.threads.push((tid as u32, pid as u32)),
            ("d", Some(base), Some(size)) if f.len() > 3 => k.drivers.push(Driver { base, size, name: f[3].into() }),
            _ => {}
        }
    }
    k
}

fn open(path: &str, bytes: &[u8]) -> Result<Recording, lagcam_etl::Error> {
    read_with(bytes, &names(path))
}

fn who(t: &Trace, by: Waker) -> String {
    match by {
        Waker::Thread(w) => {
            let program = t.threads.get(&w).and_then(|th| t.processes.get(&th.pid));
            format!("thread of {}", program.map_or("?", |p| &p.name))
        }
        Waker::Driver(m) => format!("Driver {}", t.strings[m as usize]),
        by => format!("{by:?}"),
    }
}

/// A finished wait: when, and in words what the reader says about it.
struct Wait {
    tid: Tid,
    from: Ns,
    to: Ns,
    what: String,
}

fn waits_of(t: &Trace, tids: &[Tid]) -> Vec<Wait> {
    let mut off: BTreeMap<Tid, (Ns, Why)> = BTreeMap::new();
    let mut out = vec![];
    for (i, e) in t.events.iter().enumerate() {
        match e.kind {
            Kind::Switch { prev, off: Off::Wait(w), .. } if tids.contains(&prev) => drop(off.insert(prev, (e.t, w))),
            Kind::Wake { target, by } => {
                let Some((from, why)) = off.remove(&target) else { continue };
                // Routines on any processor at that moment: a hint when the verdict looks odd.
                let mut routines: Vec<&str> = t.events[i..]
                    .iter()
                    .take_while(|l| l.t < e.t + 5_000_000)
                    .filter_map(|l| match l.kind {
                        Kind::Driver { took, module, .. } if l.t - took <= e.t => Some(t.strings[module as usize].as_str()),
                        _ => None,
                    })
                    .collect();
                routines.sort_unstable();
                routines.dedup();
                let own = match by {
                    Waker::Thread(w) if t.threads.get(&w).map(|x| x.pid) == t.threads.get(&target).map(|x| x.pid) => " (same process)",
                    Waker::Thread(_) => " (another process)",
                    _ => "",
                };
                out.push(Wait { tid: target, from, to: e.t, what: format!("{why:?} ended by {}{own}, during {routines:?}", who(t, by)) });
            }
            _ => {}
        }
    }
    out
}

fn count(waits: impl Iterator<Item = String>) -> Vec<(usize, String)> {
    let mut n: BTreeMap<String, usize> = BTreeMap::new();
    waits.for_each(|w| *n.entry(w).or_default() += 1);
    let mut v: Vec<_> = n.into_iter().map(|(w, n)| (n, w)).collect();
    v.sort_by(|a, b| b.cmp(a));
    v
}

fn waits(path: &str, tids: &[Tid]) -> Result<(), Box<dyn std::error::Error>> {
    let r = open(path, &std::fs::read(path)?)?;
    let all = waits_of(&r.trace, tids);
    println!("waits in {path}, lost {}", r.trace.lost);
    for tid in tids {
        for (n, what) in count(all.iter().filter(|w| w.tid == *tid).map(|w| w.what.clone())) {
            println!("thread {tid}: {n} x {what}");
        }
    }
    Ok(())
}

/// A wait that somebody planted, and what the recording has of it.
struct Planted {
    kind: String,
    what: String,
    tid: Tid,
    from: Ns,
    to: Ns,
    /// The end of the wait, if there was one.
    woken: Option<Ns>,
}

/// The list has lines of "from to thread kind", times as clock values. What counts in a round
/// is its longest wait.
fn planted(r: &Recording, list: &str) -> Result<Vec<Planted>, Box<dyn std::error::Error>> {
    let list = std::fs::read_to_string(list)?;
    let mut lines: Vec<(Ns, Ns, Tid, &str)> = vec![];
    for l in list.lines() {
        let mut f = l.splitn(4, ' ');
        let (Some(a), Some(b), Some(tid), Some(kind)) = (f.next(), f.next(), f.next(), f.next()) else { continue };
        lines.push((r.ns(a.parse()?), r.ns(b.parse()?), tid.parse()?, kind));
    }
    let mut tids: Vec<Tid> = lines.iter().map(|p| p.2).collect();
    tids.dedup();
    let all = waits_of(&r.trace, &tids);
    let one = |&(from, to, tid, kind): &(Ns, Ns, Tid, &str)| {
        let w = all.iter().filter(|w| w.tid == tid && w.from >= from && w.to <= to).max_by_key(|w| w.to - w.from);
        let none = if from == 0 { "before the recording" } else { "did not wait" };
        Planted { kind: kind.into(), what: w.map_or(none.into(), |w| w.what.clone()), tid, from, to, woken: w.map(|w| w.to) }
    };
    Ok(lines.iter().map(one).collect())
}

fn rounds(path: &str, list: &str) -> Result<(), Box<dyn std::error::Error>> {
    let r = open(path, &std::fs::read(path)?)?;
    println!("planted waits in {path}, lost {}", r.trace.lost);
    for p in planted(&r, list)?.chunk_by(|a, b| a.kind == b.kind) {
        println!("{}: {} rounds", p[0].kind, p.len());
        for (n, w) in count(p.iter().map(|p| p.what.clone())) {
            println!("  {n:>3} x {w}");
        }
    }
    Ok(())
}

/// For each kind: what was recorded on the same processor just before and after the wake-up.
/// For each different result one round in full: all that happened to the thread, and the
/// neighbourhood of the wake-up on its processor.
fn around(path: &str, list: &str) -> Result<(), Box<dyn std::error::Error>> {
    let bytes = std::fs::read(path)?;
    let r = open(path, &bytes)?;
    let u = |d: &[u8], at: usize| d.get(at..at + 8).map_or(0, |b| u64::from_le_bytes(b.try_into().unwrap()));
    let mut drivers: BTreeMap<u64, (u64, String)> = names(path).drivers.into_iter().map(|d| (d.base, (d.size, d.name))).collect();
    let mut events: Vec<(u64, u16, u16, u64, u64)> = vec![];
    lagcam_etl::raw(&bytes, |e| {
        if matches!(e.hook, 0x030a | 0x1403 | 0x1404) && u(e.data, 0) >> 47 != 0 {
            let name: Vec<u16> = e.data[56.min(e.data.len())..].chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).take_while(|&c| c != 0).collect();
            let name = String::from_utf16_lossy(&name);
            drivers.insert(u(e.data, 0), (u(e.data, 8), name.rsplit('\\').next().unwrap_or("").into()));
        } else {
            events.push((e.ts, e.cpu, e.hook, u(e.data, 0), u(e.data, 8)));
        }
    })?;
    let module = |a: u64| drivers.range(..=a).next_back().filter(|(b, d)| d.0 == 0 || a < *b + d.0).map_or("?", |(_, d)| &d.1);
    // A thread sets the timer that ends its own wait.
    let mut owner: BTreeMap<u64, u32> = BTreeMap::new();
    let mut running: BTreeMap<u16, u32> = BTreeMap::new();
    for &(_, cpu, hook, a, b) in &events {
        match hook {
            0x0524 => drop(running.insert(cpu, a as u32)),
            0x0f54 => drop(owner.insert(b, running.get(&cpu).copied().unwrap_or(0))),
            _ => {}
        }
    }
    let label = |&(ts, _, hook, a, b): &(u64, u16, u16, u64, u64)| match hook {
        0x0524 => format!("switch({}<-{} state {} reason {})", a as u32, a >> 32, b >> 48 & 255, b >> 32 & 255),
        0x0532 => format!("ready({}{})", a as u32, if a >> 48 & 1 == 1 { ",dpc" } else { "" }),
        0x0f44 | 0x0f45 | 0x0f42 => format!("{}({},{:.1}us)", ["", "threaded", "", "dpc", "timerdpc"][hook as usize - 0x0f41], module(b), (r.ns(ts) - r.ns(a)) as f64 / 1e3),
        0x0f43 | 0x0f32 => format!("isr({},{:.1}us)", module(b), (r.ns(ts) - r.ns(a)) as f64 / 1e3),
        0x0f4f => "clock".into(),
        0x0f50 => "timers".into(),
        0x0f51 => format!("expired({})", owner.get(&b).map_or(format!("{:05x}", b & 0xfffff), |t| format!("wait of {t}"))),
        0x0f52..=0x0f54 => format!("{}({:05x})", ["set-periodic", "set", "set-thread"][hook as usize - 0x0f52], b & 0xfffff),
        0x0f55 => format!("cancel({:05x})", a & 0xfffff),
        0x0f68 => "set2".into(),
        0x0f69 => "expired2".into(),
        0x060b | 0x061b => format!("tcp-receive(pid {})", a as u32),
        0x080b | 0x081b => format!("udp-receive(pid {})", a as u32),
        0x0600..=0x06ff => format!("tcp-{:02x}(pid {})", hook & 255, a as u32),
        h => format!("{h:04x}"),
    };
    // Without its numbers, for counting.
    let kind_of = |l: &str| match l.split_once('(') {
        Some((k, rest)) if k.contains("dpc") || k == "isr" || k == "threaded" => format!("{k} {}", rest.split(',').next().unwrap()),
        Some((k, _)) => k.to_string(),
        None => l.to_string(),
    };
    println!("around the wake-ups in {path}");
    for p in planted(&r, list)?.chunk_by(|a, b| a.kind == b.kind) {
        println!("{}:", p[0].kind);
        let mut shown: Vec<&str> = vec![];
        let patterns = p.iter().filter_map(|p| {
            let (tid, t) = (p.tid, p.woken?);
            let i = events.iter().position(|e| e.2 == 0x0532 && e.3 as u32 == tid && r.ns(e.0) == t)?;
            let same = |e: &&(u64, u16, u16, u64, u64)| e.1 == events[i].1;
            let at = |e: &(u64, u16, u16, u64, u64)| (r.ns(e.0) as f64 - t as f64) / 1e3;
            let before: Vec<_> = events[..i].iter().rev().filter(same).take(9).collect();
            let after: Vec<_> = events[i + 1..].iter().filter(same).take(3).collect();
            if !shown.contains(&p.what.as_str()) {
                shown.push(&p.what);
                let own = events.iter().filter(|e| (p.from..=p.to).contains(&r.ns(e.0)) && matches!(e.2, 0x0524 | 0x0532) && (e.3 as u32 == tid || (e.2 == 0x0524 && e.3 >> 32 == tid as u64)));
                let own: Vec<String> = own.take(12).map(|e| format!("{:.2}ms cpu{} {}", (r.ns(e.0) - p.from) as f64 / 1e6, e.1, label(e))).collect();
                println!("  thread {tid}, {}: {}", p.what.split(", during").next().unwrap(), own.join(" | "));
                let all: Vec<String> = before.iter().rev().chain([&&events[i]]).chain(&after).map(|e| format!("{:.1} {}", at(e), label(e))).collect();
                println!("  there: {}", all.join(" | "));
            }
            let bucket = |d: f64| [1.0, 3.0, 10.0, 30.0, 100.0].iter().find(|b| d.abs() < **b).map_or("far".into(), |b| format!("<{b}us"));
            let last = before.iter().find(|e| e.2 != 0x0532);
            let next = after.iter().find(|e| e.2 != 0x0532);
            let near = |e: Option<&&(u64, u16, u16, u64, u64)>| e.map_or("nothing".into(), |e| format!("{} {}", kind_of(&label(e)), bucket(at(e))));
            Some(format!("{} | before: {} | after: {}", p.what.split(", during").next().unwrap(), near(last), near(next)))
        });
        for (n, w) in count(patterns).into_iter().take(6) {
            println!("  {n:>3} x {w}");
        }
    }
    Ok(())
}

fn check(path: &str) -> Result<bool, Box<dyn std::error::Error>> {
    let bytes = std::fs::read(path)?;
    let r = open(path, &bytes)?;
    let t = &r.trace;
    println!("check {path}: Windows build {}, {} processors, {} events, lost {}, bytes left out {}", r.info.windows_build, t.cpus, t.events.len(), t.lost, r.skipped_bytes);
    // Stretches of buffers whose running numbers follow each other: "from-to at second".
    let mut numbers = lagcam_etl::summary(&bytes)?.numbers;
    numbers.sort_unstable();
    let runs: Vec<String> = numbers.chunk_by(|a, b| b.0 - a.0 <= 1).map(|c| format!("{}-{} at {:.2}s", c[0].0, c[c.len() - 1].0, r.ns(c.iter().map(|b| b.2).min().unwrap_or(0)) as f64 / 1e9)).collect();
    println!("{} buffers, numbers {}", numbers.len(), runs[..runs.len().min(12)].join(", "));
    let mut good = t.lost == 0;
    for c in sanity::check(t) {
        let ok = c.good == c.of;
        good &= ok || !c.must;
        let share = if c.of == 0 { "none seen".into() } else { format!("{:.2}%", c.good as f64 / c.of as f64 * 100.0) };
        println!("{} {:>8} of {:>8} {share:>9}  {}", if ok { "ok  " } else if c.must { "BAD " } else { "    " }, c.good, c.of, c.name);
    }
    let mut drivers: BTreeMap<&str, (u64, Ns, Ns)> = BTreeMap::new();
    let mut hardware: BTreeMap<String, u64> = BTreeMap::new();
    for e in &t.events {
        if let Kind::Wake { by: by @ (Waker::Interrupt | Waker::Timer | Waker::Driver(_)), .. } = e.kind {
            *hardware.entry(who(t, by)).or_default() += 1;
        }
        if let Kind::Driver { took, module, .. } = e.kind {
            let d = drivers.entry(&t.strings[module as usize]).or_default();
            *d = (d.0 + 1, d.1 + took, d.2.max(took));
        }
    }
    for (name, (n, sum, longest)) in drivers {
        println!("driver {name:?}: {n} routines, {} us together, longest {} us", sum / 1000, longest / 1000);
    }
    for (by, n) in hardware {
        println!("{n} threads woken by {by}");
    }
    Ok(good)
}

fn show(path: &str, all: bool) -> Result<(), Box<dyn std::error::Error>> {
    let bytes = std::fs::read(path)?;
    let s = lagcam_etl::summary(&bytes)?;
    println!("== {path}, {} bytes", bytes.len());
    println!("{:?}", s.info);
    println!("buffers {}, compressed {}, damaged places {}, bytes left out {}", s.buffers, s.packed_buffers, s.damaged, s.skipped_bytes);
    println!("event headers by type {:?}", s.headers);
    for c in s.counts.iter().filter(|c| all || c.provider == "Windows Kernel") {
        println!("{:>9} {:>11} bytes  {}/{}", c.count, c.bytes, c.provider, c.event);
    }

    let start = Instant::now();
    let r = open(path, &bytes)?;
    let took = start.elapsed();
    let t = &r.trace;
    let mut kinds: BTreeMap<String, u64> = BTreeMap::new();
    for e in &t.events {
        let k = match e.kind {
            Kind::Switch { off, .. } => format!("Switch {off:?}"),
            Kind::Wake { by: Waker::Thread(_), .. } => "Wake by thread".into(),
            Kind::Wake { by, .. } => format!("Wake by {}", who(t, by)),
            Kind::IoStart { file, write, dev, .. } => {
                let open = if dev == lagcam_etl::DEV_UNKNOWN { ", never finished" } else { "" };
                format!("IoStart {}, {}{open}", if write { "write" } else { "read" }, if file.is_some() { "named" } else { "no name" })
            }
            Kind::IoDone { .. } => "IoDone".into(),
            Kind::HardFault { file, .. } => format!("HardFault, {}", if file.is_some() { "named" } else { "no name" }),
            Kind::Driver { module, .. } => format!("Driver {:?}", t.strings[module as usize]),
        };
        *kinds.entry(k).or_default() += 1;
    }
    println!("read in {took:?}: {} events, {} threads, {} processes, {} processors, lost {}", t.events.len(), t.threads.len(), t.processes.len(), t.cpus, t.lost);
    if let (Some(a), Some(b)) = (t.events.first(), t.events.last()) {
        println!("from {:.3} s to {:.3} s", a.t as f64 / 1e9, b.t as f64 / 1e9);
    }
    for (k, n) in kinds {
        println!("{n:>9} {k}");
    }
    if all {
        for (pid, p) in &t.processes {
            println!("process {pid} {:?} parent {} path {:?}", p.name, p.parent, p.path);
        }
    }
    Ok(())
}
