//! Checks against real Windows recordings. They are too large for the repository:
//! set LAGCAM_ETL_SAMPLES to a folder (docs/ETL.md says which files to put there).
use lagcam_core::model::*;
use lagcam_etl::{read_with, summary, Known, DEV_UNKNOWN};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

fn files(dir: &Path, out: &mut Vec<PathBuf>) {
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let p = e.path();
        if p.is_dir() {
            files(&p, out);
        } else if p.extension().is_some_and(|x| x == "etl") {
            out.push(p);
        }
    }
}

/// Every sample. Empty (and says so) without the variable.
fn samples(test: &str) -> Vec<PathBuf> {
    let Some(dir) = std::env::var_os("LAGCAM_ETL_SAMPLES") else {
        eprintln!("SKIPPED {test}: LAGCAM_ETL_SAMPLES is not set, nothing was checked");
        return vec![];
    };
    let mut v = vec![];
    files(Path::new(&dir), &mut v);
    assert!(!v.is_empty(), "no .etl files in {dir:?}");
    v.sort();
    v
}

/// Microsoft's own reader counted these files; its lists lie next to them as baseline.txt.
/// "COUNT Windows Kernel/DiskIO/Read:1208"
#[test]
fn counts_agree_with_microsofts_reader() {
    let mut compared = 0;
    for p in samples("counts_agree_with_microsofts_reader") {
        let Ok(base) = std::fs::read_to_string(p.with_file_name("baseline.txt")) else { continue };
        let theirs: HashMap<&str, u64> = base
            .lines()
            .filter_map(|l| l.strip_prefix("COUNT Windows Kernel/")?.trim().rsplit_once(':'))
            .filter_map(|(k, n)| Some((k, n.replace(',', "").parse().ok()?)))
            .collect();
        let s = summary(&std::fs::read(&p).unwrap()).unwrap();
        let mut ours: HashMap<&str, u64> = HashMap::new();
        for c in s.counts.iter().filter(|c| c.provider == "Windows Kernel") {
            *ours.entry(c.event.as_str()).or_default() += c.count;
        }
        for (k, n) in &theirs {
            let group = k.split('/').next().unwrap();
            // The groups this reader uses.
            if !["DiskIO", "Memory", "Process", "Thread", "Image", "FileIO"].contains(&group) || k.contains("Opcode(") || k.contains("PerfCtr") || k.contains("Defunct") {
                continue;
            }
            assert_eq!(ours.get(k).copied().unwrap_or(0), *n, "{k} in {p:?}");
            compared += 1;
        }
        eprintln!("{p:?}: {} kinds in Microsoft's list", theirs.len());
    }
    eprintln!("{compared} counts compared");
}

/// What must be true of any recording, whatever happened in it.
#[test]
fn recordings_make_sense() {
    for p in samples("recordings_make_sense") {
        let r = read_with(&std::fs::read(&p).unwrap(), &Known::default()).unwrap();
        let t = &r.trace;
        assert!(t.events.windows(2).all(|w| w[0].t <= w[1].t), "out of order: {p:?}");

        let mut running: HashMap<u16, Tid> = HashMap::new();
        let mut on: HashMap<Tid, u16> = HashMap::new();
        let (mut switches, mut broken, mut twice, mut wakes, mut woke_running, mut ran_after) = (0u64, 0u64, 0u64, 0u64, 0u64, 0u64);
        let mut woken: HashSet<Tid> = HashSet::new();
        let (mut by_thread, mut waker_known) = (0u64, 0u64);
        let mut open: HashSet<u64> = HashSet::new();
        for e in &t.events {
            match e.kind {
                Kind::Switch { cpu, prev, next, .. } => {
                    switches += 1;
                    assert!(cpu < t.cpus);
                    if let Some(&r) = running.get(&cpu) {
                        broken += (r != prev) as u64;
                    }
                    if prev != 0 {
                        on.remove(&prev);
                    }
                    if next != 0 {
                        twice += on.insert(next, cpu).is_some_and(|c| c != cpu) as u64;
                    }
                    ran_after += woken.remove(&next) as u64;
                    running.insert(cpu, next);
                }
                Kind::Wake { target, by } => {
                    wakes += 1;
                    woke_running += on.contains_key(&target) as u64;
                    woken.insert(target);
                    if let Waker::Thread(w) = by {
                        by_thread += 1;
                        waker_known += t.threads.contains_key(&w) as u64;
                    }
                }
                Kind::IoStart { id, .. } => assert!(open.insert(id)),
                Kind::IoDone { id, .. } => assert!(open.remove(&id), "finished but never started: {p:?}"),
                Kind::HardFault { took, .. } | Kind::Driver { took, .. } => assert!(took <= e.t, "{p:?}"),
            }
        }
        let never = t.events.iter().filter(|e| matches!(e.kind, Kind::IoStart { dev: DEV_UNKNOWN, .. })).count();
        assert_eq!(never, open.len());
        eprintln!(
            "{p:?}: {switches} switches, {broken} where the old thread was not the one running, {twice} threads on two processors; \
             {wakes} wakes, {woke_running} of running threads, {ran_after} followed by running; by thread {by_thread}, thread known {waker_known}; \
             disk requests never finished {never}; lost {}", t.lost
        );
    }
}

/// The disk times of one recording as Microsoft's TraceProcessor library gives them; the
/// numbers are from the tests of github.com/Siemens-Healthineers/ETWAnalyzer (MIT).
#[test]
fn disk_times_agree_with_microsofts_trace_processor() {
    for p in samples("disk_times_agree_with_microsofts_trace_processor") {
        if !p.to_string_lossy().ends_with("DEFOR09T121SRV.20200717-124447.etl") {
            continue;
        }
        let r = read_with(&std::fs::read(&p).unwrap(), &Known::default()).unwrap();
        // The disk works on one request at a time: a request is served from its start or from
        // the end of the one before it.
        let mut started: HashMap<u64, (Ns, u32, bool, Tid, Option<Str>)> = HashMap::new();
        let mut last: HashMap<u32, Ns> = HashMap::new();
        let (mut read, mut write, mut flush) = (0, 0, 0);
        let mut tids: HashSet<Tid> = HashSet::new();
        let mut pids: HashSet<Pid> = HashSet::new();
        for e in &r.trace.events {
            match e.kind {
                Kind::IoStart { id, tid, bytes, write, file, .. } => drop(started.insert(id, (e.t, bytes, write, tid, file))),
                Kind::IoDone { id, dev } => {
                    let (from, bytes, w, tid, file) = started[&id];
                    let served = e.t - from.max(last.insert(dev, e.t).unwrap_or(0));
                    *if bytes == 0 { &mut flush } else if w { &mut write } else { &mut read } += served / 1000;
                    if file.is_some_and(|f| r.trace.strings[f as usize].ends_with(r"\WMIWatcher\bin\Release\netcoreapp3.1\win-x64\coreclr.dll")) {
                        assert!(!w);
                        tids.insert(tid);
                        pids.insert(r.trace.threads[&tid].pid);
                    }
                }
                _ => {}
            }
        }
        eprintln!("read {read} us, write {write} us, flush {flush} us; coreclr.dll: threads {tids:?}, processes {pids:?}");
        for (ours, theirs) in [(read, 643_237u64), (write, 386_783), (flush, 103_425)] {
            assert!(ours.abs_diff(theirs) * 200 < theirs, "{ours} us, Microsoft has {theirs} us");
        }
        assert_eq!((tids.len(), tids.contains(&7104)), (6, true));
        assert_eq!(pids, HashSet::from([5616]));
    }
}
