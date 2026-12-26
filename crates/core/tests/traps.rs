//! Recordings made to mislead: the obvious suspect is innocent, or nothing can be proven.
mod common;
use common::*;
use lagcam_core::{explain, model::*};
use Sure::*;

#[test]
fn busiest_program_is_innocent() {
    let mut d = Draw::new(4);
    let (app, busy, holder) = (d.program("app.exe"), d.program("render.exe"), d.program("backup.exe"));
    for c in 1..4 {
        let t = d.thread(busy);
        d.run(c, t, 0.0, 600.0, READY);
    }
    d.run(0, holder, 0.0, 1.0, SLEEP).run(0, app, 2.0, 3.0, WAIT);
    d.interrupt(400.0, holder).run(0, holder, 400.0, 400.2, WAIT).wake(400.1, app, holder);
    d.run(0, app, 400.2, 401.0, WAIT);
    expect(&d.ask(app, 2.0, 401.0), "backup.exe", How::HeldLock, Certain);
}

#[test]
fn waker_was_itself_starved() {
    // calm.exe holds the lock for a moment, but a hog keeps it off the processor
    let mut d = Draw::new(2);
    let (app, calm, hog) = (d.program("app.exe"), d.program("calm.exe"), d.program("hog.exe"));
    let hog2 = d.thread(hog);
    d.run(0, calm, 0.0, 1.0, READY).run(0, hog, 1.0, 300.0, READY).run(1, hog2, 3.0, 310.0, READY);
    d.run(1, app, 2.0, 3.0, WAIT);
    d.run(0, calm, 300.0, 300.5, WAIT).wake(300.4, app, calm).run(0, app, 300.5, 301.0, WAIT);
    let v = d.ask(app, 2.0, 301.0);
    expect(&v, "hog.exe", How::TookProcessor, Certain);
    assert_eq!(v.chain[0].on, "calm.exe");
}

#[test]
fn waker_was_itself_waiting_for_the_disk() {
    let mut d = Draw::new(2);
    let (app, calm, flood) = (d.program("app.exe"), d.program("calm.exe"), d.program("copy.exe"));
    for i in 0..60 {
        d.disk(flood, 0.5, 5.0 * (i + 1) as f64, 4096);
    }
    d.run(1, flood, 0.0, 1.0, IO);
    d.run(0, calm, 1.0, 2.0, IO).disk(calm, 1.9, 280.0, 16);
    d.run(0, app, 2.0, 3.0, WAIT);
    d.interrupt(280.0, calm).run(1, calm, 280.1, 280.5, WAIT).wake(280.4, app, calm).run(0, app, 280.5, 281.0, WAIT);
    let v = d.ask(app, 2.0, 281.0);
    expect(&v, "copy.exe", How::FloodedDisk, Certain);
}

#[test]
fn unimportant_background_work_is_not_the_hog() {
    // both ran as long as each other, but one of them would have stepped aside
    for linux in [false, true] {
        let (normal, high, low) = if linux { (120, 100, 139) } else { (8, 15, 1) };
        let mut d = Draw::new(2);
        let (app, hog, idle) = (d.program("app"), d.program("hog"), d.program("indexer"));
        d.prio = normal;
        d.run(0, app, 0.0, 1.0, READY).run(0, app, 201.0, 202.0, WAIT);
        d.prio = high;
        d.run(0, hog, 1.0, 201.0, READY);
        d.prio = low;
        d.run(1, idle, 0.0, 210.0, READY);
        let v = d.ask(app, 0.0, 202.0);
        expect(&v, "hog", How::TookProcessor, Certain);
    }
}

#[test]
fn lock_holder_that_talks_to_an_innocent_helper() {
    // holder computes for 300 ms with the lock and keeps writing to a log service meanwhile
    let mut d = Draw::new(4);
    let (app, holder, log) = (d.program("app.exe"), d.program("holder.exe"), d.program("log.exe"));
    d.run(1, holder, 0.0, 301.0, SLEEP);
    for i in 0..10 {
        let t = 5.0 + 29.0 * i as f64;
        d.wake(t, log, holder).run(2, log, t + 0.1, t + 1.0, WAIT);
    }
    d.run(0, app, 1.0, 2.0, WAIT).wake(300.9, app, holder).run(0, app, 301.0, 302.0, WAIT);
    let v = d.ask(app, 1.0, 302.0);
    expect(&v, "holder.exe", How::HeldLock, Likely);
}

#[test]
fn slow_helper_that_an_innocent_asked_first() {
    // calm.exe asked one harmless question, the helper itself got stuck, app.exe queued behind
    let mut d = Draw::new(4);
    let (app, svc, calm) = (d.program("app.exe"), d.program("service.exe"), d.program("calm.exe"));
    d.run(2, calm, 0.0, 1.0, WAIT).wake(0.9, svc, calm);
    d.run(1, svc, 1.0, 400.0, WAIT);
    d.run(0, app, 5.0, 6.0, WAIT);
    d.wake(398.0, calm, svc).run(2, calm, 398.1, 398.3, WAIT);
    d.wake(399.9, app, svc).run(0, app, 400.0, 401.0, WAIT);
    expect_not(&d.ask(app, 5.0, 401.0), "calm.exe");
}

#[test]
fn split_blame_is_not_sure() {
    let mut d = Draw::new(2);
    let (app, a, b) = (d.program("app.exe"), d.program("a.exe"), d.program("b.exe"));
    d.run(0, app, 0.0, 1.0, READY).run(0, a, 1.0, 101.0, READY).run(0, b, 101.0, 201.0, READY).run(0, app, 201.0, 202.0, WAIT);
    d.run(1, b, 0.0, 101.0, READY).run(1, a, 101.0, 210.0, READY);
    assert_eq!(d.ask(app, 0.0, 202.0).sure, Unsure);
}

#[test]
fn nobody_seen_waking_it() {
    let mut d = Draw::new(2);
    let (app, busy) = (d.program("app.exe"), d.program("busy.exe"));
    d.run(1, busy, 0.0, 400.0, READY);
    d.run(0, app, 0.0, 1.0, WAIT).run(0, app, 300.0, 301.0, WAIT);
    assert_eq!(d.ask(app, 0.0, 301.0).sure, Unsure);
}

#[test]
fn lost_events_lower_the_certainty() {
    let mut d = Draw::new(2);
    let (app, holder) = (d.program("app.exe"), d.program("backup.exe"));
    d.run(1, holder, 0.0, 1.0, SLEEP).run(0, app, 2.0, 3.0, WAIT);
    d.interrupt(400.0, holder).run(1, holder, 400.0, 400.2, WAIT).wake(400.1, app, holder).run(0, app, 400.2, 401.0, WAIT);
    assert_eq!(d.ask(app, 2.0, 401.0).sure, Certain);
    d.trace.lost = 1;
    let v = d.ask(app, 2.0, 401.0);
    assert!(v.sure < Certain, "{v:?}");
}

#[test]
fn stall_older_than_the_recording() {
    let mut d = Draw::new(2);
    let (app, holder) = (d.program("app.exe"), d.program("backup.exe"));
    d.run(1, holder, 5000.0, 5001.0, SLEEP);
    d.interrupt(5100.0, holder).run(1, holder, 5100.0, 5100.2, WAIT).wake(5100.1, app, holder).run(0, app, 5100.2, 5101.0, WAIT);
    assert_eq!(d.ask(app, 4000.0, 5101.0).sure, Unsure);
}

#[test]
fn unknown_thread() {
    let mut d = Draw::new(1);
    let app = d.program("app.exe");
    d.run(0, app, 0.0, 10.0, WAIT);
    let v = d.ask(4242, 0.0, 10.0);
    assert_eq!((v.sure, v.culprit), (Unsure, Culprit::Unknown));
}

#[test]
fn stranger_without_a_name_is_never_a_program() {
    let mut d = Draw::new(1);
    let app = d.program("app.exe");
    d.run(0, app, 0.0, 1.0, READY).run(0, 9999, 1.0, 301.0, READY).run(0, app, 301.0, 302.0, WAIT);
    let v = d.ask(app, 0.0, 302.0);
    assert!(!matches!(v.culprit, Culprit::Program { .. }), "{v:?}");
}

#[test]
fn circles_end() {
    // everybody woke everybody at the same moment
    let mut d = Draw::new(3);
    let t: Vec<Tid> = ["app.exe", "b.exe", "c.exe"].iter().map(|n| d.program(n)).collect();
    for i in 0..3 {
        d.run(i as u16, t[i], 0.0, 1.0, WAIT).run(i as u16, t[i], 300.0, 301.0, WAIT);
        d.wake(300.0, t[i], t[(i + 1) % 3]);
    }
    d.ask(t[0], 0.0, 301.0);
}

#[test]
fn nonsense_input_never_panics() {
    let mut x = 88172645463325252u64;
    let mut r = move |n: u64| {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        x % n
    };
    for round in 0..300 {
        let mut t = Trace { cpus: r(3) as u16, lost: r(2), strings: vec!["x.sys".into()], ..Default::default() };
        for p in 0..r(8) as u32 {
            t.threads.insert(p, Thread { pid: r(5) as u32, name: String::new() });
            t.processes.insert(p, Process { name: if r(3) == 0 { String::new() } else { format!("p{p}") }, path: None, parent: r(6) as u32 });
        }
        for _ in 0..r(400) {
            let w = [Off::Runnable, WAIT, SLEEP, IO, PAGE, Off::Wait(Why::Exited), Off::Wait(Why::Unknown)][r(7) as usize];
            let (a, b, c) = (r(9) as u32, r(9) as u32, r(4) as u16);
            let kind = match r(7) {
                0..=2 => Kind::Switch { cpu: c, prev: a, next: b, off: w, next_prio: r(200) as i16 - 5 },
                3 => Kind::Wake { target: a, by: [Waker::Thread(b), Waker::Interrupt, Waker::Unknown][r(3) as usize] },
                4 => Kind::IoStart { id: r(6), tid: a, dev: r(2) as u32, bytes: r(1 << 32) as u32, write: r(2) == 0, file: Some(r(3) as u32) },
                5 => Kind::IoDone { id: r(6), dev: r(2) as u32 },
                _ if r(2) == 0 => Kind::HardFault { tid: a, took: r(u64::MAX), file: Some(r(3) as u32) },
                _ => Kind::Driver { cpu: c, took: r(1 << 40), module: r(3) as u32 },
            };
            t.events.push(Event { t: r(1_000_000_000), kind });
        }
        if round % 4 != 0 {
            t.events.sort_by_key(|e| e.t);
        }
        let (a, b) = (r(1_100_000_000), if r(20) == 0 { u64::MAX } else { r(1_100_000_000) });
        check(&explain(&t, &Stall { victim: r(10) as u32, from: a, to: b }));
    }
}
