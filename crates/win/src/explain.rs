//! From a saved recording to verdicts. Needs no Windows, so a recording from any machine can be examined anywhere.
use crate::logic::{known_read, option, qpc_ms, read_stalls, ring_kb, verdict_json, Asked, MIN_MS};
use lagcam_core::model::{Culprit, How, Kind, Ns, Off, Pid, Stall, Sure, Tid, Trace, Verdict, Waker, Why};
use lagcam_etl::{read_with, Known, Recording};
use lagcam_face::TOO_LATE;
use std::collections::{HashMap, HashSet};

pub struct Answer {
    pub verdict: Verdict,
    /// The recording covers the whole freeze and nothing was lost.
    pub complete: bool,
    /// The engine's reasons in one line, for the log only.
    pub notes: String,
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
    let whole = whole_from(&r.trace, file.len() >= ring / 10 * 9).max(r.whole_from); // two proofs, the later one counts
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

/// We asked the window and it was silent. When did it really answer? The one who answers wakes the one who asked, and the
/// recording shows that. `None`: it answered in time, only we got the answer late.
pub fn answered(l: &Look, a: &Asked, asker: u32) -> Option<u64> {
    let (from, to) = (l.r.ns(a.from), l.r.ns(a.to));
    let (victim, me) = (l.r.thread_at(a.tid, to), l.r.thread_at(asker, to));
    let events = l.r.trace.events.iter().rev().skip_while(|e| e.t > to).take_while(|e| e.t >= from);
    let end = events.filter(|e| e.kind == Kind::Wake { target: me, by: Waker::Thread(victim) }).map(|e| e.t).next();
    let end = end.map_or(a.to, |t| a.from + ((t - from) as u128 * l.r.qpc_freq as u128 / 1_000_000_000) as u64);
    (qpc_ms(end - a.from, l.r.qpc_freq) >= MIN_MS).then_some(end)
}

/// Takes our own questions out of the recording. A window that waits for the answer of another program wakes up for our
/// empty message, answers and goes on waiting. Without this the wait would seem to end with us, and we would be the one
/// it waited for (seen on real Windows). The processor counts as idle for that moment, which takes some 50 millionths.
/// `us`: see `our_threads`.
pub fn without_us(t: &mut Trace, us: &HashSet<Tid>) -> Questions {
    const SHORT: Ns = 2_000_000;
    /// A thread that we woke and that has not gone back to wait: which events are ours, and where it was on a processor.
    #[derive(Default)]
    struct Visit {
        since: Ns,
        ours: Vec<usize>,
        runs: Vec<(usize, usize)>,
        on: Option<usize>,
    }
    let mut visits: HashMap<Tid, Visit> = HashMap::new();
    let mut gone = HashSet::new();
    let mut q = Questions::default();
    for i in 0..t.events.len() {
        let now = t.events[i].t;
        match t.events[i].kind {
            Kind::Wake { target, by: Waker::Thread(by) } if us.contains(&by) && !us.contains(&target) => {
                // An old one that never ran does not belong to this question.
                visits.retain(|tid, v| *tid != target || v.on.is_some() || now - v.since < SHORT);
                visits.entry(target).or_insert_with(|| Visit { since: now, ..Default::default() }).ours.push(i);
            }
            Kind::Wake { target, by } => {
                // Somebody else woke it as well, and that counts.
                q.shared += visits.remove(&target).is_some() as usize;
                if let Waker::Thread(by) = by {
                    match visits.get_mut(&by) {
                        Some(v) if us.contains(&target) => v.ours.push(i),
                        Some(_) => (visits.remove(&by), q.busy += 1).1, // it did more than answer us
                        None => {}
                    }
                }
            }
            Kind::Switch { prev, next, off, .. } => {
                if let Some(on) = visits.get_mut(&prev).and_then(|v| v.on.take()) {
                    visits.get_mut(&prev).into_iter().for_each(|v| v.runs.push((on, i)));
                    if let Some(v) = matches!(off, Off::Wait(_)).then(|| visits.remove(&prev)).flatten() {
                        // If it got no processor for long, that is no trace of ours but the freeze itself.
                        if now - v.since < SHORT {
                            v.runs.iter().for_each(|(on, off)| idle_instead(t, *on, *off, &mut gone));
                            gone.extend(v.ours);
                            q.removed += 1;
                        } else {
                            q.long += 1;
                        }
                    }
                }
                if let Some(v) = visits.get_mut(&next) {
                    v.on = Some(i);
                }
            }
            Kind::IoStart { tid, .. } | Kind::HardFault { tid, .. } => q.busy += visits.remove(&tid).is_some() as usize,
            _ => {}
        }
    }
    let mut i = 0;
    t.events.retain(|_| (!gone.contains(&i), i += 1).0);
    q
}

/// The thread that ran between these two switches did not: the processor was idle.
fn idle_instead(t: &mut Trace, on: usize, off: usize, gone: &mut HashSet<usize>) {
    if let Kind::Switch { prev, next, .. } = &mut t.events[on].kind {
        *next = 0;
        gone.extend((*prev == 0).then_some(on));
    }
    if let Kind::Switch { prev, next, off: why, .. } = &mut t.events[off].kind {
        (*prev, *why) = (0, Off::Runnable);
        gone.extend((*next == 0).then_some(off));
    }
}

/// What became of our questions in a recording. Those that stay may hide what a program waited for.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Questions {
    pub removed: usize,
    /// Somebody else woke the window at the same time.
    pub shared: usize,
    /// It did more than answer us.
    pub busy: usize,
    /// It took more than 2 ms until it waited again.
    pub long: usize,
}

/// All threads of ours: those of the program that records (`us`) and of the helpers it started for earlier looks. Known by
/// process number, not by name, because anybody may rename the file. The helper that reads this recording is not in it: it
/// was started afterwards, and its number may have belonged to somebody else before.
pub fn our_threads(t: &Trace, us: Pid) -> HashSet<Tid> {
    let Some(me) = t.processes.get(&us) else { return HashSet::new() };
    let ours = |pid: Pid| pid == us || t.processes.get(&pid).is_some_and(|p| p.parent == us && p.name.eq_ignore_ascii_case(&me.name));
    t.threads.iter().filter(|(_, x)| ours(x.pid)).map(|(id, _)| *id).collect()
}

/// Whoever wants to run at the beginning of a freeze has wanted it since a little earlier: since then it stands still.
fn since(l: &Look, victim: Tid, from: Ns) -> Ns {
    let mut ready = None;
    for e in l.r.trace.events.iter().take_while(|e| e.t <= from) {
        match e.kind {
            Kind::Switch { prev, off, .. } if prev == victim => ready = (off == Off::Runnable).then_some(e.t),
            Kind::Switch { next, .. } if next == victim => ready = None,
            Kind::Wake { target, .. } if target == victim => ready = ready.or(Some(e.t)),
            _ => {}
        }
    }
    ready.filter(|t| *t >= l.whole).unwrap_or(from)
}

/// `us`: the process that recorded. It is never the answer.
pub fn answer(l: &Look, a: &Asked, us: Pid) -> Answer {
    let to = l.r.ns(a.to);
    let victim = l.r.thread_at(a.tid, to);
    let stall = Stall { victim, from: since(l, victim, l.r.ns(a.from)), to };
    let covered = a.from >= l.r.qpc_zero && stall.from >= l.whole && l.r.trace.events.last().is_some_and(|e| e.t >= stall.to);
    let (mut verdict, mut notes) = lagcam_core::explain_with_notes(&l.r.trace, &stall, us);
    if l.r.ns(a.to) <= l.whole || a.to <= l.r.qpc_zero {
        // Whatever the engine makes of it, it has not seen this freeze.
        verdict = Verdict { culprit: Culprit::Unknown, how: How::Unknown, sure: Sure::Unsure, chain: vec![], shares: vec![], took: 0 };
        notes = if l.whole == Ns::MAX { "the recording is empty" } else { TOO_LATE }.into();
    } else if !covered && notes.is_empty() {
        notes = "a part of this freeze is missing in the recording".into();
    }
    if !covered {
        verdict.sure = Sure::Unsure; // the cause may lie in the part we do not have
        verdict.took = (a.to.saturating_sub(a.from) as u128 * 1_000_000_000 / l.r.qpc_freq.max(1) as u128) as Ns; // but we know how long it was
    }
    Answer { verdict, complete: covered && l.r.trace.lost == 0, notes }
}

/// One freeze and what we say about it.
pub struct Told {
    pub n: usize,
    pub desktop: bool,
    pub name: String,
    pub a: Asked,
    pub x: Answer,
    /// Free memory and page reads, for the log.
    pub free: String,
    pub ms: u128,
}

/// When everything stood still, both our heartbeat and the window in front tell of it. That is one freeze and gets one
/// answer: the one about the window, unless only the other one knows the cause.
pub fn twice(t: &Told, all: &[Told]) -> Option<&'static str> {
    let same = |o: &&Told| o.desktop != t.desktop && o.a.to.min(t.a.to).saturating_sub(o.a.from.max(t.a.from)) >= (t.a.to - t.a.from) / 2;
    let sure = |x: &Told| x.x.verdict.sure > Sure::Unsure;
    let other = all.iter().filter(same).max_by_key(|o| o.x.verdict.sure)?;
    match t.desktop {
        true if sure(other) || !sure(t) => Some("the same freeze as the one of the window in front"),
        false if sure(other) && !sure(t) => Some("the whole computer stood still, see there"),
        _ => None,
    }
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
/// Pages that had to come from the disk during a freeze: from Windows' page file, from other files, from we do not know where, and
/// from swapfile.sys, where Windows keeps its own apps that are asleep: that alone is no sign of too little memory.
pub fn page_reads(t: &Trace, from: Ns, to: Ns) -> [u64; 4] {
    let mut n = [0; 4];
    for e in t.events.iter().filter(|e| (from..=to).contains(&e.t)) {
        if let Kind::HardFault { file, .. } = e.kind {
            let name = file.and_then(|f| t.strings.get(f as usize)).map(|f| f.rsplit('\\').next().unwrap_or(f).to_lowercase());
            n[match name.as_deref() {
                Some("pagefile.sys") => 0,
                Some("swapfile.sys") => 3,
                Some(_) => 1,
                None => 2,
            }] += 1;
        }
    }
    n
}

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
            let x = answer(&r, a, 0); // a file from anywhere: we are only known by name
            format!("{{\"stall\":{i},{},\"complete\":{}}}", verdict_json(&x.verdict), x.complete)
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use lagcam_core::model::{Culprit, Event, How};

    fn at(ms: u64, cpu: u16) -> Event {
        Event { t: ms * 1_000_000, kind: Kind::Switch { cpu, prev: 1, next: 2, off: Off::Wait(Why::Unknown), next_prio: 8 } }
    }
    fn trace(events: Vec<Event>) -> Trace {
        Trace { events, cpus: 2, ..Default::default() }
    }
    #[test]
    fn page_reads_are_sorted_by_where_they_came_from() {
        let read = |ms: u64, file| Event { t: ms * 1_000_000, kind: Kind::HardFault { tid: 1, took: 5, file } };
        let mut t = trace(vec![read(1, Some(0)), read(5, Some(0)), read(6, Some(1)), read(7, None), read(8, Some(9)), read(9, Some(2)), read(30, Some(1))]);
        t.strings = vec!["C:\\PageFile.sys".into(), "C:\\a\\pagefile.sys.dll".into(), "C:\\swapfile.sys".into()];
        assert_eq!(page_reads(&t, 4_000_000, 10_000_000), [1, 1, 2, 1]);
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
    fn a_silent_window_must_be_late_itself() {
        const MS: u64 = 1_000_000;
        // Thread 5 owns the window: it waits, is woken at 100 ms and gets no processor until `runs`. Thread 7 asked at 200 ms.
        let world = |runs: u64, answers: Option<u64>, to: u64| {
            let mut e = vec![at(0, 0), Event { t: 50 * MS, kind: Kind::Switch { cpu: 0, prev: 5, next: 2, off: Off::Wait(Why::Object), next_prio: 8 } }];
            e.push(Event { t: 100 * MS, kind: Kind::Wake { target: 5, by: Waker::Timer } });
            e.push(Event { t: runs * MS, kind: Kind::Switch { cpu: 0, prev: 2, next: 5, off: Off::Runnable, next_prio: 8 } });
            e.extend(answers.map(|ms| Event { t: ms * MS, kind: Kind::Wake { target: 7, by: Waker::Thread(5) } }));
            e.push(at(2_000, 0));
            let mut r = Recording::default();
            (r.trace, r.qpc_freq, r.qpc_zero) = (trace(e), 1_000_000_000, 0);
            let l = Look { r, whole: 0 };
            let a = Asked { pid: 1, tid: 5, from: 200 * MS, to: to * MS };
            (answered(&l, &a, 7).map(|t| t / MS), since(&l, 5, 200 * MS) / MS)
        };
        assert_eq!(world(900, Some(901), 902), (Some(901), 100), "stood still since it wanted to run");
        assert_eq!(world(900, Some(901), 1_700), (Some(901), 100), "we came later still: that does not count");
        assert_eq!(world(210, Some(211), 1_700), (None, 100), "answered at once, only we were held up");
        assert_eq!(world(150, Some(211), 1_700), (None, 200), "it was at work when we asked");
        assert_eq!(world(900, None, 1_000), (Some(1_000), 100), "nothing to be seen: believe the clock");
    }

    #[test]
    fn our_questions_leave_no_trace() {
        let e = |t: u64, kind: Kind| Event { t, kind };
        let to = |prev: Tid, next: Tid, off: Off| Kind::Switch { cpu: 0, prev, next, off, next_prio: 8 };
        let wake = |target: Tid, by: Tid| Kind::Wake { target, by: Waker::Thread(by) };
        let wait = Off::Wait(Why::Object);
        let clean = |events: Vec<Event>| {
            let mut t = trace(events);
            without_us(&mut t, &HashSet::from([7, 77]));
            t.events
        };
        // Thread 5 waits for 9. We (7) ask, it answers us and waits on, first on an idle processor, then instead of thread 3.
        let begin = e(100, to(5, 0, wait));
        let end = [e(9_000, wake(5, 9)), e(9_010, to(0, 5, Off::Runnable))];
        let poke = [e(200, wake(5, 7)), e(210, to(0, 5, Off::Runnable)), e(220, wake(7, 5)), e(260, to(5, 0, wait))];
        let mut all = vec![begin];
        all.extend(poke);
        all.extend(end);
        assert_eq!(clean(all.clone()), [begin, end[0], end[1]]);
        let busy = [e(200, wake(5, 7)), e(210, to(3, 5, wait)), e(260, to(5, 3, wait))];
        assert_eq!(clean([&[begin], &busy[..], &end].concat()), [begin, e(210, to(3, 0, wait)), e(260, to(0, 3, Off::Runnable)), end[0], end[1]]);
        // What must stay: it was woken by the other one as well, it did more than answer, it worked for long, it was thrown off.
        for (at, extra) in [(1, e(205, wake(5, 9))), (3, e(250, wake(11, 5)))] {
            let mut real = all.clone();
            real.insert(at + 1, extra);
            real.sort_by_key(|e| e.t);
            assert_eq!(clean(real.clone()), real);
        }
        let long = [begin, poke[0], poke[1], e(3_000_000, to(5, 0, wait))];
        assert_eq!(clean(long.to_vec()), long);
        let starved = [begin, poke[0], e(700_000_000, to(3, 5, Off::Runnable)), e(700_000_050, to(5, 0, wait))];
        assert_eq!(clean(starved.to_vec()), starved);
        let thrown = [begin, poke[0], poke[1], e(260, to(5, 3, Off::Runnable))];
        assert_eq!(clean(thrown.to_vec()), thrown);
        // Our thread is more important: when the window answers, we push it off the processor for a moment.
        let pushed = [poke[0], poke[1], poke[2], e(230, to(5, 7, Off::Runnable)), e(240, to(7, 5, wait)), e(260, to(5, 0, wait))];
        let left = [begin, e(230, to(0, 7, Off::Runnable)), e(240, to(7, 0, wait)), end[0], end[1]];
        assert_eq!(clean([&[begin], &pushed[..], &end].concat()), left);
        // The same, but then it got no processor for 0.7 s: that is the freeze itself.
        let mut hog = pushed;
        (hog[4].t, hog[5].t) = (700_000_000, 700_000_020);
        let hog = [&[begin], &hog[..]].concat();
        assert_eq!(clean(hog.clone()), hog);
        // Woken twice by us before it ran: no wake-up may stay behind, or it would seem to want to run since then.
        let twice = [&[begin, e(190, wake(5, 77))], &poke[..], &end].concat();
        assert_eq!(clean(twice), [begin, end[0], end[1]]);
        // A wake-up that led to nothing, and a question much later: only the later one goes.
        let mut late = all.clone();
        late.iter_mut().skip(1).for_each(|e| e.t += 50_000_000);
        late.insert(1, e(190, wake(5, 7)));
        assert_eq!(clean(late.clone()), [begin, late[1], late[6], late[7]]);
        // The numbers in the log say why questions stay.
        let count = |events: Vec<Event>| without_us(&mut trace(events), &HashSet::from([7, 77]));
        assert_eq!(count(all), Questions { removed: 1, ..Default::default() });
        assert_eq!(count(hog), Questions { long: 1, ..Default::default() });
    }

    /// The file was renamed to holiday.exe, and one of our questions was not taken out of the recording.
    #[test]
    fn a_renamed_copy_of_ours_is_never_the_answer() {
        use lagcam_core::model::{Process, Thread};
        const MS: u64 = 1_000_000;
        let program = |name: &str, parent: u32| Process { name: name.into(), path: None, parent };
        let to = |ms: u64, prev: Tid, next: Tid, off: Off| Event { t: ms * MS, kind: Kind::Switch { cpu: 0, prev, next, off, next_prio: 8 } };
        let mut t = trace(vec![
            to(0, 0, 0, Off::Runnable),
            to(100, 50, 0, Off::Wait(Why::Object)),
            to(699, 0, 700, Off::Runnable),
            Event { t: 700 * MS, kind: Kind::Wake { target: 50, by: Waker::Thread(700) } },
            to(701, 700, 50, Off::Wait(Why::Object)),
            to(900, 50, 0, Off::Wait(Why::Object)),
        ]);
        // 71 is the helper of an earlier look. 72 has our name only, 73 is a child of ours that is another program.
        for (pid, p) in [(5, program("victim.exe", 1)), (70, program("holiday.exe", 1)), (71, program("Holiday.exe", 70)), (72, program("holiday.exe", 1)), (73, program("other.exe", 70))] {
            t.processes.insert(pid, p);
            t.threads.insert(pid * 10, Thread { pid, name: String::new() });
        }
        assert_eq!(our_threads(&t, 70), HashSet::from([700, 710]));
        assert_eq!(our_threads(&t, 99), HashSet::new(), "a process that is not in the recording");
        let mut r = Recording::default();
        (r.trace, r.qpc_freq) = (t, 1_000_000_000);
        let l = Look { r, whole: 0 };
        let a = Asked { pid: 5, tid: 50, from: 100 * MS, to: 701 * MS };
        let named = |us: u32| matches!(answer(&l, &a, us).verdict.culprit, Culprit::Program { ref name, .. } if name == "holiday.exe");
        assert!(named(0), "otherwise this test shows nothing");
        assert!(!named(70));
        assert_eq!(answer(&l, &a, 70).verdict.sure, Sure::Unsure);
    }

    #[test]
    fn one_freeze_gets_one_answer() {
        let told = |n: usize, desktop: bool, from: u64, to: u64, sure: Sure| Told {
            n,
            desktop,
            name: String::new(),
            a: Asked { pid: 1, tid: n as u32, from, to },
            x: Answer { verdict: Verdict { culprit: Culprit::Unknown, how: How::Unknown, sure, chain: vec![], shares: vec![], took: 0 }, complete: true, notes: String::new() },
            free: String::new(), ms: 0,
        };
        let left = |all: &[Told]| all.iter().filter(|t| twice(t, all).is_none()).map(|t| t.n).collect::<Vec<_>>();
        let (whole, front) = (|s| told(0, true, 100, 560, s), |s| told(1, false, 0, 550, s));
        assert_eq!(left(&[whole(Sure::Certain), front(Sure::Unsure)]), [0]);
        assert_eq!(left(&[whole(Sure::Certain), front(Sure::Likely)]), [1]);
        assert_eq!(left(&[whole(Sure::Unsure), front(Sure::Unsure)]), [1]);
        assert_eq!(left(&[whole(Sure::Unsure), told(1, false, 540, 900, Sure::Certain)]), [0, 1], "two freezes");
        assert_eq!(left(&[front(Sure::Unsure), told(2, false, 0, 550, Sure::Certain)]), [1, 2], "two windows");
        assert_eq!(left(&[whole(Sure::Unsure)]), [0]);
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
        let ask = |from_ms: u64, to_ms: u64| answer(&l, &Asked { pid: 1, tid: 2, from: 100 + from_ms * 1_000_000, to: 100 + to_ms * 1_000_000 }, 0);
        assert!(ask(6_000, 8_000).complete);
        let early = ask(4_000, 8_000);
        assert!(!early.complete && early.verdict.sure == Sure::Unsure);
        assert!(!ask(6_000, 9_500).complete, "ends after the recording");
        assert!(!ask(6_000, 9_500).notes.is_empty() && !early.notes.is_empty(), "never without a reason");
        let late = ask(1_000, 3_000);
        assert_eq!((late.notes.as_str(), late.complete, late.verdict.sure, late.verdict.shares.len(), late.verdict.took), (TOO_LATE, false, Sure::Unsure, 0, 2_000_000_000));
        let before = answer(&l, &Asked { pid: 1, tid: 2, from: 50, to: 100 + 8_000_000_000 }, 0);
        assert!(!before.complete);
        assert_eq!(before.verdict.took, 8_000_000_050, "the length is known all the same");
    }
}
