//! etlinfo <file.etl> [--all]: what is in a recording, and what the reader makes of it.
use lagcam_core::model::*;
use std::collections::BTreeMap;
use std::time::Instant;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (all, paths): (Vec<_>, Vec<_>) = args.iter().partition(|a| *a == "--all");
    if paths.is_empty() {
        eprintln!("etlinfo <file.etl> [--all]");
        std::process::exit(2);
    }
    for p in paths {
        if let Err(e) = show(p, !all.is_empty()) {
            eprintln!("{p}: {e}");
            std::process::exit(1);
        }
    }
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
    let r = lagcam_etl::read_with(&bytes, &Default::default())?;
    let took = start.elapsed();
    let t = &r.trace;
    let mut kinds: BTreeMap<String, u64> = BTreeMap::new();
    for e in &t.events {
        let k = match e.kind {
            Kind::Switch { off, .. } => format!("Switch {off:?}"),
            Kind::Wake { by: Waker::Thread(_), .. } => "Wake by thread".into(),
            Kind::Wake { by, .. } => format!("Wake by {by:?}"),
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
