//! What must be true of any recording, whatever happened in it. Used by the sample tests and
//! by `etlinfo --check`, so that the same rules can run on a real Windows machine.
use lagcam_core::model::*;
use lagcam_etl::DEV_UNKNOWN;
use std::collections::{HashMap, HashSet};

pub struct Rule {
    pub name: &'static str,
    pub good: u64,
    pub of: u64,
    /// Anything but all of them is a mistake of the reader (or lost events).
    pub must: bool,
}

pub fn check(t: &Trace) -> Vec<Rule> {
    let mut rules: Vec<Rule> = vec![];
    let mut add = |must, name, good, of| rules.push(Rule { name, good, of, must });
    let known = |tid: Tid| t.threads.get(&tid).is_some_and(|th| t.processes.contains_key(&th.pid));

    let mut running: HashMap<u16, Tid> = HashMap::new();
    let mut on: HashMap<Tid, u16> = HashMap::new();
    // Waiting threads, and whether something woke them since.
    let mut waiting: HashMap<Tid, bool> = HashMap::new();
    let mut open: HashSet<u64> = HashSet::new();
    let (mut switches, mut same, mut once) = (0, 0, 0);
    let (mut waits, mut woken) = (0, 0);
    let (mut wakes, mut wakes_known, mut by_thread, mut by_program) = (0, 0, 0, 0);
    let (mut interrupts, mut interrupts_known) = (0, 0);
    let (mut io, mut io_done, mut io_paired, mut io_program, mut io_named) = (0, 0, 0, 0, 0);
    let (mut faults, mut faults_program, mut faults_named) = (0, 0, 0);
    let (mut routines, mut routines_named, mut routine_ns, mut routine_ns_named, mut fits) = (0, 0, 0, 0, 0);
    for e in &t.events {
        match e.kind {
            Kind::Switch { cpu, prev, next, off, .. } => {
                switches += 1;
                same += running.insert(cpu, next).is_none_or(|r| r == prev) as u64;
                on.remove(&prev);
                once += (next == 0 || on.insert(next, cpu).is_none()) as u64;
                if matches!(off, Off::Wait(w) if w != Why::Exited) && prev != 0 {
                    waiting.insert(prev, false);
                }
                if let Some(w) = waiting.remove(&next) {
                    waits += 1;
                    woken += w as u64;
                }
            }
            Kind::Wake { target, by } => {
                wakes += 1;
                wakes_known += (by != Waker::Unknown) as u64;
                if let Some(w) = waiting.get_mut(&target) {
                    *w = true;
                }
                match by {
                    Waker::Thread(w) => {
                        by_thread += 1;
                        by_program += known(w) as u64;
                    }
                    Waker::Unknown => {}
                    _ => {
                        interrupts += 1;
                        interrupts_known += (by != Waker::Interrupt) as u64;
                    }
                }
            }
            Kind::IoStart { id, tid, file, .. } => {
                io += open.insert(id) as u64;
                io_program += known(tid) as u64;
                io_named += file.is_some() as u64;
            }
            Kind::IoDone { id, .. } => {
                io_done += 1;
                io_paired += open.remove(&id) as u64;
            }
            Kind::HardFault { tid, took, file } => {
                faults += 1;
                faults_program += known(tid) as u64;
                faults_named += file.is_some() as u64;
                fits += (took <= e.t) as u64;
            }
            Kind::Driver { took, module, .. } => {
                let named = !t.strings[module as usize].is_empty();
                routines += 1;
                routines_named += named as u64;
                routine_ns += took;
                routine_ns_named += if named { took } else { 0 };
                fits += (took <= e.t) as u64;
            }
        }
    }
    let unfinished = t.events.iter().filter(|e| matches!(e.kind, Kind::IoStart { dev: DEV_UNKNOWN, .. })).count() as u64;
    let pairs = t.events.len().saturating_sub(1) as u64;
    let ordered = t.events.windows(2).filter(|w| w[0].t <= w[1].t).count() as u64;
    add(true, "events in order of time", ordered, pairs);
    add(true, "switches where the old thread is the one that was running", same, switches);
    add(true, "switches where the new thread runs on no other processor", once, switches);
    add(true, "ends of disk requests that have a start", io_paired, io_done);
    add(true, "open disk requests marked as unfinished", open.len() as u64, unfinished);
    add(true, "durations that begin inside the recording", fits, faults + routines);
    add(false, "waits that ended with a wake-up before", woken, waits);
    add(false, "wake-ups where the waker is known", wakes_known, wakes);
    add(false, "wake-ups by a thread whose program is known", by_program, by_thread);
    add(false, "wake-ups by hardware where the timer or driver is known", interrupts_known, interrupts);
    add(false, "disk requests that finished", io - open.len() as u64, io);
    add(false, "disk requests whose program is known", io_program, io);
    add(false, "disk requests with a file name", io_named, io);
    add(false, "hard faults whose program is known", faults_program, faults);
    add(false, "hard faults with a file name", faults_named, faults);
    add(false, "driver routines with a known driver", routines_named, routines);
    add(false, "driver microseconds with a known driver", routine_ns_named / 1000, routine_ns / 1000);
    rules
}
