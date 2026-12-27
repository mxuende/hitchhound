//! etlinfo <file.etl> [--all]     what is in a recording, and what the reader makes of it
//! etlinfo <file.etl> --check     is it consistent? Ends with 3 if not. Prints no names of
//!                                programs or files, only of drivers.
//! etlinfo <file.etl> --waits=12,34   how the waits of these threads began and ended
//! etlinfo <file.etl> --rounds=list.txt  the same for the known waits of `examples/waits.rs`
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
    if paths.is_empty() || options.iter().any(|a| !["--all", "--check"].contains(&a.as_str()) && !a.starts_with("--waits=") && !a.starts_with("--rounds=")) {
        eprintln!("etlinfo <file.etl> [--all | --check | --waits=<thread>,<thread>... | --rounds=<list>]");
        std::process::exit(2);
    }
    let mut end = 0;
    for p in paths {
        let result = match (&tids, list) {
            (Some(t), _) => waits(p, t).map(|_| true),
            (_, Some(l)) => rounds(p, l).map(|_| true),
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

/// Lines of "p pid parent name path", "t tid pid" and "d base size name", separated by tabs.
fn names(path: &str) -> Known {
    let mut k = Known::default();
    for l in std::fs::read_to_string(format!("{path}.names")).unwrap_or_default().lines() {
        let f: Vec<&str> = l.split('\t').collect();
        let n = |i: usize| f.get(i).and_then(|s| s.parse::<u64>().ok());
        match (f[0], n(1), n(2)) {
            ("p", Some(pid), Some(parent)) if f.len() > 3 => k.processes.push((pid as u32, Process { name: f[3].into(), path: None, parent: parent as u32 })),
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

/// The list has lines of "from to thread kind", times as clock values. What counts in a round
/// is its longest wait.
fn rounds(path: &str, list: &str) -> Result<(), Box<dyn std::error::Error>> {
    let r = open(path, &std::fs::read(path)?)?;
    let list = std::fs::read_to_string(list)?;
    let mut planted: Vec<(Ns, Ns, Tid, &str)> = vec![];
    for l in list.lines() {
        let mut f = l.splitn(4, ' ');
        let (Some(a), Some(b), Some(tid), Some(kind)) = (f.next(), f.next(), f.next(), f.next()) else { continue };
        planted.push((r.ns(a.parse()?), r.ns(b.parse()?), tid.parse()?, kind));
    }
    let mut tids: Vec<Tid> = planted.iter().map(|p| p.2).collect();
    tids.dedup();
    let all = waits_of(&r.trace, &tids);
    let mut kinds: Vec<&str> = planted.iter().map(|p| p.3).collect();
    kinds.dedup();
    println!("planted waits in {path}, lost {}", r.trace.lost);
    for kind in kinds {
        let of: Vec<_> = planted.iter().filter(|p| p.3 == kind).collect();
        println!("{kind}: {} rounds", of.len());
        let what = of.iter().map(|p| {
            let inside = all.iter().filter(|w| w.tid == p.2 && w.from >= p.0 && w.to <= p.1);
            inside.max_by_key(|w| w.to - w.from).map_or_else(|| if p.0 == 0 { "before the recording".into() } else { "did not wait".to_string() }, |w| w.what.clone())
        });
        for (n, w) in count(what) {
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
