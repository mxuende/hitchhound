//! From a saved recording to verdicts. Needs no Windows, so a recording from any machine can be examined anywhere.
use crate::logic::{known_read, option, read_stalls, ring_kb, verdict_json, Asked, MIN_MS};
use lagcam_core::model::{Kind, Ns, Off, Stall, Sure, Trace, Verdict, Waker, Why};
use lagcam_etl::{read_with, Known, Recording};
use std::collections::HashSet;

pub struct Answer {
    pub verdict: Verdict,
    /// The recording covers the whole freeze and nothing was lost.
    pub complete: bool,
}

pub struct Look {
    pub r: Recording,
    /// From here on the events of every processor are there.
    pub whole: Ns,
}

/// `lost`: what Windows had lost at the previous look and has lost now. It counts from the start of the recording,
/// which may be weeks ago; one bad moment must not make us unsure for ever.
/// `ring_kb`: its size, None = what we would use on that computer.
pub fn open(file: &[u8], known: &Known, lost: [u64; 2], ring: Option<u32>) -> Result<Look, String> {
    let mut r = read_with(file, known).map_err(|e| e.to_string())?;
    r.trace.lost = recent(r.trace.lost, r.info.events_lost as u64 + r.info.buffers_lost as u64, lost);
    let ring = ring.unwrap_or(ring_kb(r.trace.cpus as u32)) as usize * 1024;
    let whole = whole_from(&r.trace, file.len() >= ring / 10 * 9);
    Ok(Look { r, whole })
}

/// `all` holds the file's own count `told` and whatever the reader found damaged.
fn recent(all: u64, told: u64, [before, now]: [u64; 2]) -> u64 {
    all.saturating_sub(told) + told.max(now).saturating_sub(before)
}

/// Every processor fills buffers of its own. When the ring has gone round, a busy one has lost its beginning while
/// a quiet one still has it, so the recording is whole only from the latest beginning on.
fn whole_from(t: &Trace, full: bool) -> Ns {
    let start = t.events.first().map_or(Ns::MAX, |e| e.t);
    if !full {
        return start;
    }
    let mut seen = HashSet::new();
    let mut last = start;
    for e in &t.events {
        if let Kind::Switch { cpu, .. } | Kind::Driver { cpu, .. } = e.kind {
            if seen.insert(cpu) {
                last = e.t;
            }
        }
    }
    last
}

pub fn answer(l: &Look, a: &Asked) -> Answer {
    let to = l.r.ns(a.to);
    let stall = Stall { victim: l.r.thread_at(a.tid, to), from: l.r.ns(a.from), to };
    let covered = a.from >= l.r.qpc_zero && stall.from >= l.whole && l.r.trace.events.last().is_some_and(|e| e.t >= stall.to);
    let mut verdict = lagcam_core::explain(&l.r.trace, &stall);
    if !covered {
        verdict.sure = Sure::Unsure; // the cause may lie in the part we do not have
        verdict.took = (a.to.saturating_sub(a.from) as u128 * 1_000_000_000 / l.r.qpc_freq.max(1) as u128) as Ns; // but we know how long it was
    }
    Answer { verdict, complete: covered && l.r.trace.lost == 0 }
}

/// Our own thread woke up late. Does that mean that everybody was stopped? Only if it wanted to run and did not get a
/// processor, or if the clock itself came late. If it waited for a disk, for memory or for a file of its own, that says
/// nothing about others (seen on real Windows while a packer flooded the disk).
pub fn everybody_stopped(l: &Look, a: &Asked) -> bool {
    let (from, to) = (l.r.ns(a.from), l.r.ns(a.to));
    let me = l.r.thread_at(a.tid, to);
    let part = |a: Ns, b: Ns| b.min(to).saturating_sub(a.max(from));
    // Since when it is off the processor, why, and since when and by whom it is awake again.
    let (mut off, mut awake): (Option<(Ns, Off)>, Option<(Ns, Waker)>) = (None, None);
    let mut proof = 0;
    let mut add = |off: &mut Option<(Ns, Off)>, awake: &mut Option<(Ns, Waker)>, now: Ns| {
        let Some((since, why)) = off.take() else { return };
        proof += match (why, awake.take()) {
            (Off::Runnable, _) => part(since, now),
            (Off::Wait(Why::Sleep | Why::Object), Some((_, Waker::Timer | Waker::Interrupt))) => part(since, now),
            (_, Some((t, _))) => part(t, now),
            _ => 0,
        };
    };
    for e in l.r.trace.events.iter().take_while(|e| e.t <= to) {
        match e.kind {
            Kind::Switch { prev, off: why, .. } if prev == me => (off, awake) = (Some((e.t, why)), None),
            Kind::Switch { next, .. } if next == me => add(&mut off, &mut awake, e.t),
            Kind::Wake { target, by } if target == me && off.is_some() && awake.is_none() => awake = Some((e.t, by)),
            _ => {}
        }
    }
    add(&mut off, &mut awake, to);
    let whole = to.saturating_sub(from);
    from >= l.whole && proof >= MIN_MS * 1_000_000 && proof >= whole / 4 * 3
}

/// What is in a recording, for `check` and for people.
pub fn summary(l: &Look) -> String {
    let r = &l.r;
    let (mut switches, mut wakes, mut io, mut faults, mut drivers, mut waits) = (0u64, 0u64, 0u64, 0u64, 0u64, 0u64);
    for e in &r.trace.events {
        match e.kind {
            Kind::Switch { off, .. } => {
                switches += 1;
                waits += matches!(off, Off::Wait(w) if w != Why::Unknown) as u64;
            }
            Kind::Wake { .. } => wakes += 1,
            Kind::IoStart { .. } => io += 1,
            Kind::HardFault { .. } => faults += 1,
            Kind::Driver { .. } => drivers += 1,
            Kind::IoDone { .. } => {}
        }
    }
    let end = r.trace.events.last().map_or(0, |e| e.t);
    let span = end - r.trace.events.first().map_or(0, |e| e.t);
    format!(
        "\"seconds\":{:.2},\"whole_seconds\":{:.2},\"switches\":{switches},\"waits\":{waits},\"wakes\":{wakes},\"disk\":{io},\"hard_faults\":{faults},\"driver_routines\":{drivers},\"processes\":{},\"threads\":{},\"cpus\":{},\"lost\":{},\"skipped_bytes\":{}",
        span as f64 / 1e9,
        end.saturating_sub(l.whole) as f64 / 1e9,
        r.trace.processes.len(),
        r.trace.threads.len(),
        r.trace.cpus,
        r.trace.lost,
        r.skipped_bytes
    )
}

/// `explain x.etl [--stalls s.json] [--names x.etl.names]`: JSON lines, or a summary when no stalls are given.
pub fn command(args: &[String]) -> Result<Vec<String>, String> {
    let file = args.first().filter(|a| !a.starts_with("--")).ok_or("which recording? lagcam explain x.etl --stalls stalls.json")?;
    let bytes = std::fs::read(file).map_err(|e| format!("{file}: {e}"))?;
    let names = option(args, "--names").map_or(format!("{file}.names"), str::to_string);
    let known = std::fs::read_to_string(names).map(|t| known_read(&t)).unwrap_or_default();
    let r = open(&bytes, &known, [0, 0], option(args, "--ring-kb").and_then(|s| s.parse().ok()))?;
    drop(bytes);
    let Some(s) = option(args, "--stalls") else { return Ok(vec![format!("{{{}}}", summary(&r))]) };
    let stalls = read_stalls(&std::fs::read_to_string(s).map_err(|e| format!("{s}: {e}"))?)?;
    Ok(stalls
        .iter()
        .enumerate()
        .map(|(i, a)| {
            let x = answer(&r, a);
            format!("{{\"stall\":{i},{},\"complete\":{}}}", verdict_json(&x.verdict), x.complete)
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use lagcam_core::model::Event;

    fn at(ms: u64, cpu: u16) -> Event {
        Event { t: ms * 1_000_000, kind: Kind::Switch { cpu, prev: 1, next: 2, off: Off::Wait(Why::Unknown), next_prio: 8 } }
    }
    fn trace(events: Vec<Event>) -> Trace {
        Trace { events, cpus: 2, ..Default::default() }
    }
    /// Processor 1 is quiet and still has its old events, processor 0 lost everything before 5 s.
    fn wrapped() -> Trace {
        trace(vec![at(0, 1), at(900, 1), at(5_000, 0), at(5_001, 1), at(9_000, 0)])
    }

    #[test]
    fn a_full_ring_is_whole_only_where_every_processor_is() {
        assert_eq!(whole_from(&wrapped(), true), 5_000_000_000);
        assert_eq!(whole_from(&wrapped(), false), 0, "nothing was overwritten yet: processor 0 simply slept");
        assert_eq!(whole_from(&trace(vec![]), true), Ns::MAX);
    }

    #[test]
    fn a_late_heartbeat_needs_proof() {
        const MS: u64 = 1_000_000;
        // Our thread 7 goes to sleep at 100 ms, should be awake at 200 ms and runs at 1000 ms.
        let world = |why, wake: Option<(u64, Waker)>| {
            let mut e = vec![at(0, 0), Event { t: 100 * MS, kind: Kind::Switch { cpu: 0, prev: 7, next: 2, off: why, next_prio: 8 } }];
            e.extend(wake.map(|(ms, by)| Event { t: ms * MS, kind: Kind::Wake { target: 7, by } }));
            e.push(Event { t: 1_000 * MS, kind: Kind::Switch { cpu: 0, prev: 2, next: 7, off: Off::Runnable, next_prio: 15 } });
            let mut r = Recording::default();
            (r.trace, r.qpc_freq) = (trace(e), 1_000_000_000);
            everybody_stopped(&Look { r, whole: 0 }, &Asked { pid: 1, tid: 7, from: 200 * MS, to: 1_000 * MS })
        };
        let wait = Off::Wait(Why::Object);
        assert!(world(wait, Some((200, Waker::Timer))), "awake in time, but nobody let it run");
        assert!(world(wait, Some((990, Waker::Timer))), "the clock itself came late");
        assert!(world(Off::Runnable, None), "thrown off the processor");
        assert!(!world(Off::Wait(Why::PageIn), Some((980, Waker::Interrupt))), "its own memory came from the disk");
        assert!(!world(Off::Wait(Why::Io), Some((980, Waker::Interrupt))), "its own file");
        assert!(!world(wait, Some((980, Waker::Thread(9)))), "waited for another thread");
        assert!(!world(wait, None), "no idea");
        assert!(world(Off::Wait(Why::PageIn), Some((300, Waker::Interrupt))), "a short read, then nobody let it run");
    }

    #[test]
    fn old_losses_do_not_count_again() {
        assert_eq!(recent(7, 7, [0, 7]), 7, "the first look after a loss knows about it");
        assert_eq!(recent(7, 7, [7, 7]), 0, "the next one does not");
        assert_eq!(recent(9, 7, [7, 7]), 2, "damage in the file always counts");
        assert_eq!(recent(0, 0, [2, 5]), 3, "Windows told us, the file did not");
        assert_eq!(recent(4, 4, [0, 0]), 4, "a file from elsewhere");
    }

    #[test]
    fn a_freeze_that_begins_before_the_recording_is_never_certain() {
        let mut r = Recording::default();
        (r.trace, r.qpc_freq, r.qpc_zero) = (wrapped(), 1_000_000_000, 100);
        let l = Look { whole: whole_from(&r.trace, true), r };
        let ask = |from_ms: u64, to_ms: u64| answer(&l, &Asked { pid: 1, tid: 2, from: 100 + from_ms * 1_000_000, to: 100 + to_ms * 1_000_000 });
        assert!(ask(6_000, 8_000).complete);
        let early = ask(4_000, 8_000);
        assert!(!early.complete && early.verdict.sure == Sure::Unsure);
        assert!(!ask(6_000, 9_500).complete, "ends after the recording");
        let before = answer(&l, &Asked { pid: 1, tid: 2, from: 50, to: 100 + 8_000_000_000 });
        assert!(!before.complete);
        assert_eq!(before.verdict.took, 8_000_000_050, "the length is known all the same");
    }
}
