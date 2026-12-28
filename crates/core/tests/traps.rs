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
    // Both ran as long as each other, but one of them would have stepped aside. The app may only use the first processor;
    // if it had been allowed on the other one, it would have pushed the indexer aside at once, so something else held it back.
    for (linux, tied) in [(false, true), (true, true), (false, false), (true, false)] {
        let (normal, high, low) = if linux { (120, 100, 139) } else { (8, 15, 1) };
        let mut d = Draw::new(2);
        let (app, hog, idle) = (d.program("app"), d.program("hog"), d.program("indexer"));
        d.prio = normal;
        for i in 0..8 {
            d.run(if tied { 0 } else { i % 2 }, app, 10.0 * i as f64, 10.0 * i as f64 + 1.0, SLEEP);
        }
        d.interrupt(100.0, app).run(0, app, 100.0, 101.0, READY).run(0, app, 301.0, 302.0, WAIT);
        d.prio = high;
        d.run(0, hog, 101.0, 301.0, READY);
        d.prio = low;
        d.run(1, idle, 80.0, 310.0, READY);
        let v = d.ask(app, 100.0, 302.0);
        if tied {
            expect(&v, "hog", How::TookProcessor, Certain);
        } else {
            assert_eq!(v.sure, Unsure, "{linux} {v:#?}");
        }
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

// ---- a guess in the deciding part must end in "not sure" -----------------------------------

#[test]
fn a_helper_with_other_customers_is_not_named_when_we_cannot_tell_whose_work_it_was() {
    // service.exe was busy before we asked, and three programs got one answer each meanwhile
    let mut d = Draw::new(4);
    let (app, svc) = (d.program("app.exe"), d.program("service.exe"));
    let others: Vec<Tid> = ["a.exe", "b.exe", "c.exe"].iter().map(|n| d.program(n)).collect();
    for (i, o) in others.iter().enumerate() {
        let t = i as f64 * 0.2;
        d.run(1, *o, t, t + 0.1, WAIT).wake(t + 0.05, svc, *o);
    }
    d.run(0, svc, 0.1, 400.0, WAIT);
    d.run(2, app, 9.0, 10.0, WAIT).wake(9.5, svc, app);
    for (i, o) in others.iter().enumerate() {
        let t = 100.0 * (i + 1) as f64;
        d.wake(t, *o, svc).run(1, *o, t, t + 0.1, WAIT);
    }
    d.wake(399.0, app, svc).run(2, app, 399.0, 400.0, WAIT);
    let v = d.ask(app, 10.0, 399.0);
    assert_eq!(v.sure, Unsure, "{v:#?}");
}

/// The app asks an idle helper at 9.5 ms; the helper either computes or sleeps until 399 ms and answers.
fn one_question(asleep: bool) -> Verdict {
    let mut d = Draw::new(2);
    let (app, svc) = (d.program("app.exe"), d.program("service.exe"));
    d.interrupt(0.0, svc).run(0, svc, 0.0, 0.1, WAIT);
    d.run(1, app, 9.0, 10.0, WAIT).wake(9.5, svc, app);
    if asleep {
        d.run(0, svc, 9.6, 10.0, SLEEP).woken_by(399.0, svc, Waker::Timer).run(0, svc, 399.0, 399.2, WAIT);
    } else {
        d.run(0, svc, 9.6, 399.2, WAIT);
    }
    d.wake(399.1, app, svc).run(1, app, 399.2, 400.0, WAIT);
    d.ask(app, 10.0, 399.1)
}

#[test]
fn slow_helper_or_a_huge_order_cannot_be_told_apart() {
    // who is to blame if a helper computes for long after our own question? Perhaps we asked for a lot.
    let v = one_question(false);
    assert_eq!(v.sure, Unsure, "{v:#?}");
    // but nobody orders a helper to sleep
    expect(&one_question(true), "service.exe", How::SlowAnswer, Likely);
}

#[test]
fn a_helper_that_was_busy_on_its_own_account_is_named() {
    let mut d = Draw::new(2);
    let (app, svc) = (d.program("app.exe"), d.program("service.exe"));
    d.run(0, svc, 0.0, 0.1, WAIT).woken_by(5.0, svc, Waker::Timer).run(0, svc, 5.0, 400.0, WAIT);
    d.run(1, app, 9.0, 10.0, WAIT).wake(399.0, app, svc).run(1, app, 399.0, 400.0, WAIT);
    expect(&d.ask(app, 10.0, 399.0), "service.exe", How::HeldLock, Certain);
}

#[test]
fn many_small_questions_are_our_own_doing() {
    let mut d = Draw::new(2);
    let (app, svc) = (d.program("app.exe"), d.program("service.exe"));
    d.run(1, svc, 0.0, 0.1, WAIT);
    for i in 0..300 {
        let t = 1.0 + i as f64;
        d.run(0, app, t, t + 0.05, WAIT).wake(t + 0.04, svc, app).run(1, svc, t + 0.05, t + 1.0, WAIT).wake(t + 0.99, app, svc);
    }
    expect(&d.ask(app, 10.0, 290.0), "itself", How::KeptHelperBusy, Likely);
}

#[test]
fn an_old_customer_with_small_wishes_is_not_named_for_hidden_work() {
    // notes.exe always got its answer within 1 ms; now three answers took 100 ms each, so the work was somebody else's
    let mut d = Draw::new(3);
    let (app, svc, notes) = (d.program("app.exe"), d.program("service.exe"), d.program("notes.exe"));
    for i in 0..10 {
        let t = 10.0 * i as f64;
        d.run(1, notes, t, t + 0.1, WAIT).wake(t + 0.05, svc, notes).run(0, svc, t + 0.1, t + 1.0, WAIT).wake(t + 0.95, notes, svc);
    }
    d.run(1, notes, 199.0, 199.1, WAIT).wake(199.05, svc, notes).run(0, svc, 199.1, 510.0, WAIT).run(2, app, 200.0, 201.0, WAIT);
    for t in [299.0, 399.0, 499.0] {
        d.wake(t, notes, svc).run(1, notes, t, t + 0.1, WAIT);
    }
    d.wake(509.0, app, svc).run(2, app, 509.0, 510.0, WAIT);
    let v = d.ask(app, 201.0, 509.0);
    assert_eq!(v.sure, Unsure, "{v:#?}");
}

#[test]
fn a_kernel_worker_that_writes_for_somebody_unknown() {
    // 0 = nobody seen, 1 = one program set it to work, 2 = several did
    for (n, want) in [(0, "unsure"), (1, "a.exe"), (2, "unsure")] {
        let mut d = Draw::new(3);
        let (app, k) = (d.program("app.exe"), d.kernel("kworker/u8:1"));
        for i in 0..n {
            let x = d.program(["a.exe", "b.exe"][i]);
            let t = 0.2 * i as f64;
            d.run(2, x, t, t + 0.1, WAIT).wake(t + 0.05, k, x);
        }
        d.run(1, k, 0.5, 1.0, IO).run(0, app, 1.5, 2.0, IO).disk(app, 1.9, 300.0, 4);
        for i in 1..=80 {
            d.disk(k, 0.9, 5.0 * i as f64, 4096);
        }
        d.interrupt(300.0, app).run(0, app, 300.0, 301.0, WAIT);
        let v = d.ask(app, 2.0, 300.0);
        if want == "unsure" {
            assert_eq!(v.sure, Unsure, "{n}: {v:#?}");
        } else {
            expect(&v, want, How::FloodedDisk, Likely);
        }
    }
}

#[test]
fn going_on_without_having_been_woken_is_a_hole_and_no_sleep() {
    let mut d = Draw::new(1);
    let app = d.program("app.exe");
    d.run(0, app, 0.0, 1.0, SLEEP).run(0, app, 300.0, 301.0, WAIT);
    let v = d.ask(app, 1.0, 300.0);
    assert_eq!(v.sure, Unsure, "{v:#?}");
    // woken twice: it ran in between, and that is missing
    d.woken_by(10.0, app, Waker::Timer).woken_by(299.0, app, Waker::Timer);
    let v = d.ask(app, 1.0, 300.0);
    assert_eq!(v.sure, Unsure, "{v:#?}");
}

#[test]
fn a_stall_that_the_recording_does_not_cover() {
    let mut d = Draw::new(1);
    let app = d.program("app.exe");
    d.run(0, app, 100.0, 500.0, READY);
    expect(&d.ask(app, 100.0, 499.0), "itself", How::OwnWork, Certain);
    for (from, to) in [(20.0, 400.0), (200.0, 580.0)] {
        let v = d.ask(app, from, to);
        assert_eq!(v.sure, Unsure, "{v:#?}");
    }
}

#[test]
fn one_page_from_disk_without_a_file_name_proves_nothing() {
    let mut d = Draw::new(1);
    let app = d.program("app");
    d.run(0, app, 0.0, 1.0, PAGE).fault(app, 1.0, 300.0, None).interrupt(300.0, app).run(0, app, 300.0, 301.0, WAIT);
    let v = d.ask(app, 1.0, 300.0);
    assert_eq!(v.sure, Unsure, "{v:#?}");
}

#[test]
fn trying_again_and_again_is_not_its_own_fault_for_sure() {
    // it looks every 10 ms whether something is there at last; what that is leaves no trace
    let mut d = Draw::new(1);
    let app = d.program("app.exe");
    for i in 0..40 {
        let t = i as f64 * 10.0;
        d.woken_by(t, app, Waker::Timer).run(0, app, t, t + 0.1, WAIT);
    }
    let v = d.ask(app, 50.0, 350.0);
    assert_eq!(v.sure, Unsure, "{v:#?}");
}

#[test]
fn a_question_that_was_never_answered_is_not_a_sleep() {
    // it asked other.exe, and gave up when its time limit had passed
    let mut d = Draw::new(2);
    let (app, other) = (d.program("app.exe"), d.program("other.exe"));
    d.run(0, app, 0.0, 1.0, WAIT).wake(0.95, other, app).run(1, other, 1.0, 1.2, WAIT);
    d.woken_by(501.0, app, Waker::Timer).run(0, app, 501.0, 502.0, WAIT);
    let v = d.ask(app, 1.0, 501.0);
    assert_eq!(v.sure, Unsure, "{v:#?}");
}

#[test]
fn flood_or_slow_disk_is_left_open_if_the_speed_of_the_disk_is_unknown() {
    // 40 small requests: a lot for an old hard disk, nothing for a modern one
    let mut d = Draw::new(2);
    let (app, sync) = (d.program("app.exe"), d.program("sync.exe"));
    for _ in 0..40 {
        d.disk(sync, 0.5, 199.0, 4);
    }
    d.run(1, sync, 0.0, 1.0, IO).run(0, app, 0.0, 2.0, IO).disk(app, 1.9, 200.0, 4);
    d.interrupt(200.0, app).run(0, app, 200.0, 201.0, WAIT);
    let v = d.ask(app, 2.0, 200.0);
    assert_eq!(v.sure, Unsure, "{v:#?}");
}

#[test]
fn a_server_on_the_same_computer_is_not_the_network() {
    // the news comes through the network driver, but it was sent by a program next door
    let mut d = Draw::new(2);
    let (app, server) = (d.program("app.exe"), d.program("server.exe"));
    let net = Waker::Network;
    d.run(0, app, 0.0, 1.0, WAIT).woken_by(0.9, server, net).run(1, server, 1.0, 300.0, WAIT);
    d.woken_by(299.9, app, net).run(0, app, 300.0, 301.0, WAIT);
    let v = d.ask(app, 1.0, 300.0);
    assert!(v.sure == Unsure || name(&v.culprit) == "server.exe", "{v:#?}");
}

#[test]
fn linux_device_names_are_understood() {
    // a disk driver without a request to show for it, or a network card: no strange driver to blame, and not the program either
    for irq in ["virtio9-input.0", "virtio9-output.0", "enp3s0-rx-1", "wlp2s0", "virtio4-req.0"] {
        let mut d = Draw::new(1);
        let app = d.program("app");
        let by = Waker::Driver(d.text(irq));
        d.run(0, app, 0.0, 1.0, WAIT).woken_by(300.0, app, by).run(0, app, 300.0, 301.0, WAIT);
        let v = d.ask(app, 1.0, 300.0);
        assert!(v.sure == Unsure && name(&v.culprit) == "unknown", "{irq}: {v:#?}");
    }
}

// ---- Windows helpers that only pass something on -------------------------------------------

/// A window waits for its own timer: csrss.exe is woken by the clock and tells the window.
fn window_timer(passer: &str) -> (Draw, Tid, Tid) {
    let mut d = Draw::new(2);
    let (app, sys) = (d.program("app.exe"), d.program(passer));
    d.run(1, sys, 0.0, 0.5, WAIT).run(0, app, 0.0, 1.0, WAIT);
    d.woken_by(400.0, sys, Waker::Timer).run(1, sys, 400.0, 400.1, WAIT).wake(400.05, app, sys);
    d.run(0, app, 400.1, 401.0, WAIT);
    (d, app, sys)
}

#[test]
fn csrss_that_passes_the_clock_on_is_innocent() {
    for p in ["csrss.exe", "CSRSS.EXE", "dwm.exe"] {
        let (d, app, _) = window_timer(p);
        expect(&d.ask(app, 1.0, 400.0), "itself", How::OwnWait, Likely);
    }
    // the same picture with an ordinary program is somebody who slept on something we need
    let (d, app, _) = window_timer("holder.exe");
    expect(&d.ask(app, 1.0, 400.0), "holder.exe", How::HeldLock, Likely);
}

#[test]
fn whoever_poked_csrss_is_not_accused() {
    let mut d = Draw::new(2);
    let (app, sys, other) = (d.program("app.exe"), d.program("csrss.exe"), d.program("other.exe"));
    d.run(1, sys, 0.0, 0.5, WAIT).run(0, app, 0.0, 1.0, WAIT).run(1, other, 2.0, 400.0, WAIT).wake(399.9, sys, other);
    d.run(1, sys, 400.0, 400.1, WAIT).wake(400.05, app, sys).run(0, app, 400.1, 401.0, WAIT);
    let v = d.ask(app, 1.0, 400.0);
    assert_eq!(v.sure, Unsure, "{v:#?}");
}

#[test]
fn a_hog_that_keeps_csrss_waiting_is_found() {
    let mut d = Draw::new(1);
    let (app, sys, hog) = (d.program("app.exe"), d.program("csrss.exe"), d.program("hog.exe"));
    d.run(0, sys, 0.0, 0.5, WAIT).run(0, app, 0.5, 1.0, WAIT).run(0, hog, 1.0, 400.0, READY).woken_by(5.0, sys, Waker::Timer);
    d.run(0, sys, 400.0, 400.1, WAIT).wake(400.05, app, sys).run(0, app, 400.1, 401.0, WAIT);
    expect(&d.ask(app, 1.0, 400.0), "hog.exe", How::TookProcessor, Likely);
}

#[test]
fn a_driver_routine_on_top_of_a_thread_did_the_waking() {
    // a driver interrupted a thread, so the wake-up seems to come from that thread; which driver that was tells who did it,
    // but the routine of a network card is no proof of the network
    for (host, kernel) in [("System", true), ("innocent.exe", false)] {
        for (routine, who) in [("oddware.sys", "oddware.sys"), ("mana_bus.sys", "unknown"), ("vmbus.sys", "unknown")] {
            let mut d = Draw::new(2);
            let app = d.program("app.exe");
            let sys = if kernel { d.kernel(host) } else { d.program(host) };
            d.run(0, app, 0.0, 1.0, WAIT).run(1, sys, 100.0, 320.0, WAIT);
            d.driver(1, 299.8, 300.1, routine).wake(300.0, app, sys).run(0, app, 300.1, 301.0, WAIT);
            let v = d.ask(app, 1.0, 300.0);
            assert!(if who == "unknown" { v.sure == Unsure && v.culprit == Culprit::Unknown } else { v.culprit == Culprit::Driver { module: who.into() } }, "{host} {routine} {v:#?}");
        }
    }
}

#[test]
fn a_timer_next_to_network_traffic_proves_nothing() {
    let mut d = Draw::new(2);
    let app = d.program("app.exe");
    d.run(0, app, 0.0, 1.0, WAIT).driver(1, 299.8, 299.95, "mana_bus.sys").woken_by(300.0, app, Waker::Timer).run(0, app, 300.0, 301.0, WAIT);
    let v = d.ask(app, 1.0, 300.0);
    assert_eq!(v.sure, Unsure, "{v:#?}");
}

#[test]
fn a_time_limit_proves_nothing_but_a_plain_sleep_does() {
    // the recording cannot tell "sleep" from "waited in vain for something, with a time limit"
    for (off, sure) in [(WAIT, Unsure), (SLEEP, Likely)] {
        let mut d = Draw::new(1);
        let app = d.program("app.exe");
        d.run(0, app, 0.0, 1.0, off).woken_by(300.0, app, Waker::Timer).run(0, app, 300.0, 301.0, WAIT);
        let v = d.ask(app, 1.0, 300.0);
        assert_eq!((name(&v.culprit).as_str(), v.how, v.sure), ("itself", How::OwnWait, sure), "{v:#?}");
    }
}

#[test]
fn whoever_only_pokes_is_not_named() {
    // the app waits for an answer; meanwhile another program sends it a message every 15 ms, which ends no wait
    let mut d = Draw::new(2);
    let (app, poker) = (d.program("app.exe"), d.program("poker.exe"));
    for i in 0..30 {
        let t = 15.0 * i as f64;
        d.woken_by(t, poker, Waker::Timer).run(1, poker, t, t + 0.1, SLEEP).wake(t + 0.05, app, poker).run(0, app, t + 0.1, t + 0.15, WAIT);
    }
    let v = d.ask(app, 20.0, 400.0);
    assert_eq!(v.sure, Unsure, "{v:#?}");
}

#[test]
fn a_disk_wait_without_an_own_request() {
    // our request was not recorded. One request of a stranger that ended just then says nothing ...
    let mut d = Draw::new(2);
    let (app, other) = (d.program("app.exe"), d.program("other.exe"));
    d.run(1, other, 0.0, 1.0, IO).disk(other, 0.9, 300.0, 8192).run(0, app, 0.0, 2.0, IO).interrupt(300.0, app).run(0, app, 300.0, 301.0, WAIT);
    let v = d.ask(app, 2.0, 300.0);
    assert_eq!(v.sure, Unsure, "{v:#?}");
    // ... but a long queue that was worked off all the time does
    let mut d = Draw::new(2);
    let (app, other) = (d.program("app.exe"), d.program("other.exe"));
    d.run(1, other, 0.0, 1.0, IO).run(0, app, 0.0, 2.0, IO).interrupt(300.0, app).run(0, app, 300.0, 301.0, WAIT);
    for i in 1..=80 {
        d.disk(other, 0.9, 5.0 * i as f64, 4096);
    }
    expect(&d.ask(app, 2.0, 300.0), "other.exe", How::FloodedDisk, Likely);
}

#[test]
fn nobody_runs_in_two_places_at_once() {
    // the switch that took the app off processor 0 is missing, so it seems to run there and on processor 1 as well
    let mut d = Draw::new(2);
    let (app, other) = (d.program("app.exe"), d.program("other.exe"));
    d.run(0, app, 0.0, 300.0, WAIT).run(1, other, 0.0, 100.0, WAIT).run(1, app, 100.0, 200.0, SLEEP);
    d.woken_by(250.0, app, Waker::Timer).run(1, app, 350.0, 400.0, WAIT);
    let v = d.ask(app, 50.0, 350.0);
    assert_eq!(v.sure, Unsure, "{v:#?}");
}

#[test]
fn whoever_ends_a_hanging_program_is_not_the_reason_that_it_hung() {
    // the app hangs, somebody ends it: the wait is over, but only so that the thread can go
    for (off, itself) in [(SLEEP, true), (WAIT, false)] {
        let mut d = Draw::new(2);
        let (app, killer) = (d.program("app.exe"), d.program("taskmgr.exe"));
        d.run(0, app, 0.0, 1.0, off).run(1, killer, 599.0, 601.0, WAIT).wake(600.0, app, killer);
        d.run(0, app, 600.1, 600.3, READY).run(0, app, 600.4, 600.6, Off::Wait(Why::Exited));
        let v = d.ask(app, 1.0, 600.0);
        if itself {
            expect(&v, "itself", How::OwnWait, Likely);
        } else {
            assert_eq!(v.sure, Unsure, "{v:#?}");
        }
        expect_not(&v, "taskmgr.exe");
    }
}

#[test]
fn a_dying_thread_may_take_many_short_steps() {
    // as seen on Windows: 90 short runs in 8 ms, woken by the window system and others, then it is gone
    for gone in [true, false] {
        let mut d = Draw::new(3);
        let (app, killer, shell) = (d.program("app.exe"), d.program("taskmgr.exe"), d.program("explorer.exe"));
        d.run(0, app, 0.0, 1.0, WAIT).run(1, killer, 0.5, 601.0, WAIT).wake(600.0, app, killer);
        for i in 0..90 {
            let t = 600.01 + i as f64 * 0.09;
            d.run(0, app, t, t + 0.04, if i == 89 && gone { Off::Wait(Why::Exited) } else { WAIT });
            if i < 89 {
                d.wake(t + 0.08, app, shell);
            }
        }
        d.run(2, shell, 599.0, 900.0, WAIT);
        let v = d.ask(app, 1.0, 600.0);
        // the counter-test: whoever goes on was held up by whoever let it go
        assert_eq!(v.sure == Unsure, gone, "{v:#?}");
    }
    // the recording ends before the end is seen
    let mut d = Draw::new(2);
    let (app, killer) = (d.program("app.exe"), d.program("taskmgr.exe"));
    d.run(0, app, 0.0, 1.0, WAIT).run(1, killer, 0.5, 603.0, WAIT).wake(600.0, app, killer).run(0, app, 600.1, 600.2, WAIT);
    assert_eq!(d.ask_cut(app, 1.0, 600.0).sure, Unsure);
    assert_ne!(d.ask(app, 1.0, 600.0).sure, Unsure);
}

#[test]
fn a_helper_is_not_held_up_by_its_next_customer() {
    // Both programs keep asking the helper. Our last question is missing in the recording, so the helper seems to
    // idle until music.exe asks again. That does not make music.exe the reason.
    let mut d = Draw::new(3);
    let (app, svc, music) = (d.program("app.exe"), d.program("service.exe"), d.program("music.exe"));
    for i in 0..10 {
        for (k, who) in [app, music].into_iter().enumerate() {
            let t = 20.0 * i as f64 + 10.0 * k as f64;
            d.run(k as u16, who, t, t + 0.1, WAIT).wake(t + 0.05, svc, who).run(2, svc, t + 0.1, t + 1.0, WAIT).wake(t + 0.95, who, svc);
        }
    }
    d.run(0, app, 200.0, 200.1, WAIT).woken_by(399.0, music, Waker::Timer).run(1, music, 399.0, 400.0, WAIT).wake(399.9, svc, music);
    d.run(2, svc, 400.0, 401.0, WAIT).wake(400.9, app, svc).run(0, app, 401.0, 402.0, WAIT);
    let v = d.ask(app, 200.1, 401.0);
    assert_eq!(v.sure, Unsure, "{v:#?}");
}

#[test]
fn windows_without_a_single_driver_routine_is_blind_for_drivers() {
    // every Windows recording is full of small driver routines; without them a driver may have taken the time
    for seen in [true, false] {
        let mut d = Draw::new(1);
        let app = d.program("app.exe");
        d.run(0, app, 0.0, 1500.0, WAIT);
        if seen {
            d.driver(0, 100.0, 100.01, "USBXHCI.SYS");
        }
        let v = d.ask(app, 200.0, 1400.0);
        assert_eq!((name(&v.culprit).as_str(), v.sure), ("itself", if seen { Certain } else { Unsure }), "{v:#?}");
    }
}

#[test]
fn we_are_never_the_answer() {
    use lagcam_core::explain_for;
    // our question to the window wakes it: it looks as if the window had waited for us
    let play = |ours: &str, victim: &str, us: Pid| {
        let mut d = Draw::new(2);
        let (app, we) = (d.program(victim), d.program(ours));
        d.run(0, app, 0.0, 1.0, WAIT).run(1, we, 0.5, 401.0, WAIT).wake(400.0, app, we).run(0, app, 400.1, 403.0, WAIT);
        let us = if us == 1 { d.trace.threads[&we].pid } else { us };
        let mut t = d.trace();
        t.events.push(Event { t: ms(500.0), kind: Kind::Wake { target: 1, by: Waker::Interrupt } });
        check(&explain_for(&t, &Stall { victim: app, from: ms(1.0), to: ms(401.0) }, us))
    };
    // somebody else with the same story is named
    expect(&play("other.exe", "app.exe", 0), "other.exe", How::HeldLock, Likely);
    expect(&play("lagcamera.exe", "app.exe", 0), "lagcamera.exe", How::HeldLock, Likely);
    for (name, us) in [("lagcam.exe", 0), ("Hitchhound.exe", 0), ("hitchhound (1).exe", 0), ("lagcam-linux", 0), ("renamed.exe", 1)] {
        let v = play(name, "app.exe", us);
        assert!(v.sure == Unsure && v.culprit == Culprit::Unknown && v.chain.is_empty(), "{name}: {v:#?}");
    }
    // our own thread stood still because it was busy itself: that is no freeze of anybody else
    let mut d = Draw::new(2);
    let we = d.program("lagcam.exe");
    d.run(0, we, 0.0, 500.0, WAIT);
    let v = d.ask(we, 1.0, 499.0);
    assert!(v.sure == Unsure && v.culprit == Culprit::Unknown, "{v:#?}");
    // but whoever keeps our own thread off the processors is named
    let mut d = Draw::new(2);
    let (we, hog) = (d.program("lagcam.exe"), d.program("hog.exe"));
    let hog2 = d.thread(hog);
    d.run(0, we, 0.0, 5.0, READY).run(0, hog, 5.0, 405.0, READY).run(1, hog2, 4.0, 420.0, READY).run(0, we, 405.0, 410.0, WAIT);
    expect(&d.ask(we, 5.0, 405.0), "hog.exe", How::TookProcessor, Certain);
}

#[test]
fn a_program_that_ends_later_was_not_ended() {
    // as on Windows: the lock comes free, the program goes on for a moment, waits a little and ends in peace
    let mut d = Draw::new(2);
    let (app, holder) = (d.program("app.exe"), d.program("holder.exe"));
    d.run(1, holder, 0.0, 1.0, SLEEP).run(0, app, 1.0, 2.0, WAIT);
    d.woken_by(900.0, holder, Waker::Timer).run(1, holder, 900.0, 900.3, WAIT).wake(900.2, app, holder).run(0, app, 900.3, 901.5, SLEEP);
    d.woken_by(1400.0, app, Waker::Timer).run(0, app, 1400.1, 1400.5, Off::Wait(Why::Exited));
    expect(&d.ask(app, 2.0, 901.0), "holder.exe", How::HeldLock, Likely);
}

#[test]
fn a_hog_that_told_csrss_of_its_new_thread_is_no_servant() {
    // seen on Windows: every new thread wakes csrss once, and the rest of the time looked like somebody's order
    let mut d = Draw::new(2);
    let (app, hog, csrss, host) = (d.program("app.exe"), d.program("burst.exe"), d.program("csrss.exe"), d.program("conhost.exe"));
    let hog2 = d.thread(hog);
    d.run(0, app, 0.0, 1.0, SLEEP).run(0, hog, 1.0, 505.0, READY).run(1, hog2, 1.0, 510.0, READY);
    d.wake(1.1, csrss, hog).wake(1.2, csrss, hog2).wake(1.3, host, hog).wake(1.4, host, hog2);
    d.woken_by(100.0, app, Waker::Timer).run(0, app, 505.0, 507.0, WAIT).run(0, csrss, 507.0, 507.1, WAIT).run(0, host, 507.2, 507.3, WAIT);
    expect(&d.ask(app, 100.0, 505.0), "burst.exe", How::TookProcessor, Certain);
}

#[test]
fn a_disk_that_got_a_lot_to_do_is_not_called_slow_by_itself() {
    // Known as a fast disk. Then copy.exe hands it 64 MB at once and our small request takes 600 ms:
    // a disk with a full cache is many times slower than before, and that is not "the disk was slow by itself".
    for (piles, certain) in [(16, false), (0, true)] {
        let mut d = Draw::new(2);
        let (app, copy) = (d.program("app.exe"), d.program("copy.exe"));
        for i in 0..10 {
            d.disk(app, 10.0 * i as f64, 10.0 * i as f64 + 0.2, 64);
            d.disk(app, 10.0 * i as f64 + 1.0, 10.0 * i as f64 + 5.0, 4096);
        }
        let by = Waker::Driver(d.text("stornvme.sys"));
        d.run(1, copy, 200.0, 201.0, WAIT);
        for i in 0..piles {
            d.disk(copy, 200.5, 750.0 + i as f64, 4096);
        }
        d.run(0, app, 201.0, 202.0, IO).disk(app, 201.9, 800.0, 64).woken_by(800.0, app, by).run(0, app, 800.1, 802.0, WAIT);
        let v = d.ask(app, 201.0, 801.0);
        assert!(matches!(v.culprit, Culprit::SlowDisk { .. }) && v.sure > Unsure || !certain, "{v:#?}");
        assert!(certain || !matches!(v.culprit, Culprit::SlowDisk { .. }) || v.sure == Unsure, "{v:#?}");
    }
}

/// A window waits for `boss.exe` (or not) and is poked meanwhile. Times in ms.
struct Pokes {
    d: Draw,
    app: Tid,
    t: f64,
}
impl Pokes {
    fn new(asks: Option<Tid>, mut d: Draw, app: Tid) -> Pokes {
        d.run(0, app, 0.0, 1.0, WAIT);
        if let Some(x) = asks {
            d.wake(0.95, x, app);
        }
        Pokes { d, app, t: 1.0 }
    }
    /// Woken at `t`, runs for a moment, perhaps answers, goes back to waiting.
    fn poke(&mut self, t: f64, by: Waker, answers: Option<Tid>) {
        self.d.woken_by(t, self.app, by).run(0, self.app, t + 0.02, t + 0.12, WAIT);
        if let Some(x) = answers {
            self.d.wake(t + 0.08, x, self.app);
        }
        self.t = t;
    }
    fn end(mut self, t: f64, by: Tid) -> Verdict {
        self.d.wake(t, self.app, by).run(0, self.app, t + 0.05, t + 6.0, WAIT);
        self.d.ask(self.app, 1.0, t + 3.0)
    }
}

#[test]
fn a_waiting_window_that_is_poked_still_waits_for_the_same() {
    let scene = || {
        let mut d = Draw::new(5);
        let (app, boss, shell, us) = (d.program("app.exe"), d.program("boss.exe"), d.program("explorer.exe"), d.program("other.exe"));
        // they all live on processors of their own; the boss sleeps with the window's message unanswered
        d.run(2, shell, 0.0, 900.0, WAIT).run(3, us, 0.0, 900.0, WAIT);
        (d, app, boss, shell, us)
    };
    // asked before the wait began: whatever comes in between, the wait is for the boss
    let (mut d, app, boss, shell, us) = scene();
    d.run(1, boss, 1.0, 1.5, SLEEP).woken_by(600.0, boss, Waker::Timer).run(1, boss, 600.0, 600.5, WAIT);
    let mouse = Waker::Driver(d.text("mouclass.sys"));
    let mut p = Pokes::new(Some(boss), d, app);
    for i in 0..40 {
        p.poke(10.0 + 14.0 * i as f64, [Waker::Thread(us), mouse, Waker::Thread(shell)][i % 3], [Some(us), None, Some(shell)][i % 3]);
    }
    expect(&p.end(600.2, boss), "boss.exe", How::SlowAnswer, Likely);
    // the boss was busy, so our question left no trace; but everybody in between got an answer: they wanted something from us
    let (mut d, app, boss, shell, us) = scene();
    d.run(1, boss, 0.0, 0.5, SLEEP).woken_by(600.0, boss, Waker::Timer).run(1, boss, 600.0, 600.5, WAIT);
    let mut p = Pokes::new(None, d, app);
    for i in 0..40 {
        p.poke(10.0 + 14.0 * i as f64, Waker::Thread([us, shell][i % 2]), Some([us, shell][i % 2]));
    }
    expect(&p.end(600.2, boss), "boss.exe", How::HeldLock, Likely);
    // the same with pokes that nobody answers: explorer.exe had the last long stretch, and that proves nothing
    let (mut d, app, boss, shell, _) = scene();
    d.run(1, boss, 0.0, 0.5, SLEEP).woken_by(600.0, boss, Waker::Timer).run(1, boss, 600.0, 600.5, WAIT);
    let mut p = Pokes::new(None, d, app);
    p.poke(540.0, Waker::Thread(shell), None);
    let v = p.end(600.2, boss);
    assert_eq!(v.sure, Unsure, "{v:#?}");
}

#[test]
fn two_waits_one_after_the_other_are_not_one() {
    // first a lock that a.exe has for 500 ms, then one that b.exe has for 100 ms; nobody is woken in between
    let mut d = Draw::new(3);
    let (app, a, b) = (d.program("app.exe"), d.program("a.exe"), d.program("b.exe"));
    d.run(1, a, 0.0, 0.5, SLEEP).woken_by(500.0, a, Waker::Timer).run(1, a, 500.0, 500.5, WAIT);
    d.run(2, b, 0.0, 0.5, SLEEP).woken_by(600.0, b, Waker::Timer).run(2, b, 600.0, 600.5, WAIT);
    let mut p = Pokes::new(None, d, app);
    p.poke(500.2, Waker::Thread(a), None);
    let v = p.end(600.2, b);
    assert!(v.sure == Unsure || name(&v.culprit) == "a.exe", "{v:#?}");
    // two questions one after the other: the first answer took long, the second did not
    let mut d = Draw::new(3);
    let (app, a, b) = (d.program("app.exe"), d.program("a.exe"), d.program("b.exe"));
    d.run(1, a, 1.0, 1.5, SLEEP).woken_by(500.0, a, Waker::Timer).run(1, a, 500.0, 500.5, WAIT);
    d.run(2, b, 500.4, 500.6, SLEEP).woken_by(600.0, b, Waker::Timer).run(2, b, 600.0, 600.5, WAIT);
    let mut p = Pokes::new(Some(a), d, app);
    p.poke(500.2, Waker::Thread(a), Some(b));
    expect(&p.end(600.2, b), "a.exe", How::SlowAnswer, Likely);
}

#[test]
fn a_middleman_that_ends_after_its_answer_was_not_dying() {
    // app waits for mid, mid for the lock of boss; mid answers and ends 50 ms later
    let mut d = Draw::new(3);
    let (app, mid, boss) = (d.program("app.exe"), d.program("mid.exe"), d.program("boss.exe"));
    d.run(1, boss, 0.0, 0.5, SLEEP).run(0, app, 0.0, 1.0, WAIT).wake(0.9, mid, app).run(2, mid, 1.0, 1.5, WAIT);
    d.woken_by(500.0, boss, Waker::Timer).run(1, boss, 500.0, 500.5, WAIT).wake(500.2, mid, boss).run(2, mid, 500.3, 500.8, WAIT);
    d.wake(500.6, app, mid).run(0, app, 500.7, 503.0, WAIT).wake(550.0, mid, boss).run(2, mid, 550.1, 550.3, Off::Wait(Why::Exited));
    expect(&d.ask(app, 1.0, 502.0), "boss.exe", How::HeldLock, Likely);
}

// ---- pages from the disk: short memory, or just loading? ----

const DLL: &str = "C:\\Program Files\\App\\big.dll";
const OTHER: &str = "C:\\Program Files\\Other\\other.dll";

/// app.exe waits 300 ms for pages of its own library; `free`: MB free of 16384.
fn loading(free: Option<u64>, prepare: impl Fn(&mut Draw, Tid)) -> Verdict {
    let mut d = Draw::new(4);
    let app = d.program("app.exe");
    let old = d.program("old.exe");
    // the recording began long before
    d.run(3, old, 0.0, 1.0, SLEEP);
    let pid = d.trace.threads[&app].pid;
    d.trace.started.insert(pid, ms(995.0));
    prepare(&mut d, app);
    d.loads(0, app, 1000.0, 50, 5.0, DLL).run(0, app, 1300.0, 1301.0, WAIT);
    if let Some(f) = free {
        d.free(f, 16384);
    }
    d.ask(app, 1000.0, 1301.0)
}
fn memory(v: &Verdict) -> bool {
    matches!(v.culprit, Culprit::Memory { .. }) && v.sure != Unsure
}

#[test]
fn a_program_that_starts_reads_its_own_files() {
    // nobody looked how much memory was free; its first moment is in the recording
    expect(&loading(None, |_, _| ()), "itself", How::OwnWait, Likely);
    expect(&loading(Some(9000), |_, _| ()), "itself", How::OwnWait, Certain);
    // even with hardly any memory free: what was never there cannot have been thrown out
    let v = loading(Some(20), |_, _| ());
    assert!(!memory(&v), "{v:#?}");
}

#[test]
fn two_programs_that_start_together_are_no_short_memory() {
    let two = |d: &mut Draw, _: Tid| {
        let other = d.program("second.exe");
        let pid = d.trace.threads[&other].pid;
        d.trace.started.insert(pid, ms(985.0));
        d.loads(1, other, 990.0, 60, 4.0, OTHER);
    };
    for free in [None, Some(9000), Some(1000), Some(20)] {
        let v = loading(free, two);
        assert!(!memory(&v), "{free:?}: {v:#?}");
        expect_not(&v, "second.exe");
    }
    // three that have been there for long, and nobody looked how much was free: that may be short memory, or not
    let v = loading(None, |d, app| {
        for (c, n) in [(1, "second.exe"), (2, "third.exe")] {
            let t = d.program(n);
            d.run(c, t, 1.0 + c as f64, 2.0 + c as f64, SLEEP).loads(c, t, 990.0, 60, 4.0, OTHER);
        }
        d.trace.started.clear();
        d.run(0, app, 1.0, 2.0, WAIT);
    });
    assert_eq!(v.sure, Unsure, "{v:#?}");
}

#[test]
fn a_start_while_the_virus_scanner_reads() {
    let scan = |d: &mut Draw, _: Tid| {
        let av = d.program("MsMpEng.exe");
        d.run(2, av, 989.0, 990.0, IO);
        for i in 0..80 {
            d.disk(av, 990.0 + 4.0 * i as f64, 998.0 + 4.0 * i as f64, 2048);
        }
    };
    for free in [None, Some(9000)] {
        let v = loading(free, scan);
        assert!(!memory(&v), "{free:?}: {v:#?}");
    }
    // The scanner looks at every page before the program gets it: no page wait, and the scanner ends it.
    let mut d = Draw::new(4);
    let (app, av) = (d.program("app.exe"), d.program("MsMpEng.exe"));
    d.run(0, app, 0.0, 1.0, WAIT).wake(0.9, av, app).run(1, av, 0.95, 900.0, WAIT).wake(899.9, app, av).run(0, app, 900.0, 901.0, WAIT);
    d.fault(app, 1.0, 900.0, Some(DLL)).disk(app, 898.0, 899.8, 4);
    let v = d.ask(app, 0.0, 901.0);
    assert!(name(&v.culprit) == "MsMpEng.exe", "{v:#?}");
}

#[test]
fn short_memory_without_a_swap_file() {
    // a program that had long been there has to fetch its own code again and again, and so do others
    let old = |d: &mut Draw, app: Tid| {
        let other = d.program("big.exe");
        d.trace.started.clear();
        d.run(0, app, 1.0, 2.0, SLEEP).run(1, other, 1.0, 2.0, SLEEP).loads(1, other, 990.0, 60, 4.0, OTHER);
    };
    expect(&loading(Some(60), old), "memory", How::AteMemory, Likely);
    for free in [None, Some(1000), Some(9000)] {
        let v = loading(free, old);
        assert!(!memory(&v), "{free:?}: {v:#?}");
    }
}

#[test]
fn a_file_on_a_computer_that_does_not_answer() {
    // the only page that came during the freeze came from a share that is gone; before, some ordinary pages
    let mut d = Draw::new(4);
    let (app, other) = (d.program("notepad.exe"), d.program("other.exe"));
    d.loads(0, app, 0.0, 5, 5.0, DLL).loads(1, other, 0.0, 40, 10.0, OTHER);
    d.run(0, app, 40.0, 41.0, WAIT).fault(app, 41.0, 1600.0, Some("\\Device\\Mup\\gone\\share\\notes.txt")).interrupt(1600.0, app).run(0, app, 1600.1, 1602.0, WAIT);
    let v = d.ask(app, 0.0, 1601.0);
    assert!(v.culprit == Culprit::Network || v.sure == Unsure, "{v:#?}");
    // the same without a name, and the disk had nothing to do for most of the time: whatever it was, no memory
    let mut d = Draw::new(4);
    let (app, other) = (d.program("notepad.exe"), d.program("other.exe"));
    d.loads(1, other, 0.0, 40, 10.0, OTHER).run(0, app, 40.0, 41.0, WAIT).fault(app, 41.0, 1600.0, Some(DLL)).disk(app, 1595.0, 1599.9, 4);
    d.interrupt(1600.0, app).run(0, app, 1600.1, 1602.0, WAIT);
    let v = d.ask(app, 40.0, 1601.0);
    assert_eq!(v.sure, Unsure, "{v:#?}");
}

#[test]
fn the_disk_under_the_disk() {
    // app.exe reads from a disk that is a file on another disk; flood.exe keeps the real one busy
    let mut d = Draw::new(3);
    let (app, flood) = (d.program("app.exe"), d.program("flood.exe"));
    for i in 0..20 {
        // so quick is it otherwise
        let t = 10.0 * i as f64;
        d.run(0, app, t, t + 0.5, IO).disk_on(7, app, t + 0.4, t + 1.0, 16, None).interrupt(t + 1.0, app);
    }
    d.run(1, flood, 290.0, 291.0, IO);
    for i in 0..60 {
        d.disk(flood, 291.0 + 10.0 * i as f64, 391.0 + 10.0 * i as f64, 4096);
    }
    d.run(0, app, 300.0, 301.0, IO).disk_on(7, app, 300.9, 900.0, 16, None).interrupt(900.0, app).run(0, app, 900.1, 902.0, WAIT);
    let v = d.ask(app, 300.0, 901.0);
    assert!(v.sure == Unsure || name(&v.culprit) == "flood.exe", "{v:#?}");
}

#[test]
fn a_program_that_ends_soon_after_the_freeze_was_not_ended() {
    let play = |killed: bool| {
        let mut d = Draw::new(4);
        let (app, holder) = (d.program("app.exe"), d.program("holder.exe"));
        let (one, two) = (d.thread(app), d.thread(app));
        d.run(2, one, 0.0, 1.0, WAIT).run(3, two, 0.0, 1.0, WAIT);
        d.run(1, holder, 0.0, 0.5, SLEEP).run(0, app, 0.0, 1.0, WAIT).woken_by(500.0, holder, Waker::Timer).run(1, holder, 500.0, 500.8, SLEEP).wake(500.2, app, holder);
        d.run(0, app, 500.3, 502.0, WAIT).wake(530.0, app, one).run(0, app, 530.1, 531.0, Off::Wait(Why::Exited));
        // the last thing the program does is to end its own threads; whoever kills it wakes them all at the same moment
        for (c, t) in [(2, one), (3, two)] {
            let at = if killed { 500.3 } else { 530.5 };
            d.wake(at, t, if killed { holder } else { app }).run(c, t, at + 0.1, at + 29.0, Off::Wait(Why::Exited));
        }
        d.ask(app, 0.5, 501.0)
    };
    expect(&play(false), "holder.exe", How::HeldLock, Certain);
    assert_eq!(play(true).sure, Unsure);
}

/// stage.exe starts holder.exe, which says that it is ready and then computes with the lock in its hand. To start a
/// program is no order that it would work for: what it does is its own doing.
#[test]
fn a_program_that_was_just_started_works_for_itself() {
    for (answers, hold) in [(1, 600.0), (3, 600.0), (1, 250.0)] {
        let mut d = Draw::new(4);
        let (app, stage) = (d.program("app.exe"), d.program("stage.exe"));
        let holder = d.child(stage, "holder.exe");
        d.run(2, stage, 98.0, 100.5, WAIT).wake(100.0, holder, stage).run(1, holder, 100.1, 180.0 + hold + 0.4, SLEEP);
        for i in 0..answers {
            // the last of its words is "I have the lock"
            let t = 180.0 - 0.3 * i as f64;
            d.wake(t, stage, holder).run(2, stage, t + 0.05, t + 0.2, WAIT);
        }
        d.wake(180.15, app, stage).run(0, app, 180.2, 180.5, WAIT);
        d.wake(180.0 + hold, app, holder).run(0, app, 180.1 + hold, 185.0 + hold, WAIT);
        d.wake(180.2 + hold, stage, holder).run(2, stage, 180.3 + hold, 180.5 + hold, WAIT);
        expect(&d.ask(app, 180.2, 180.1 + hold), "holder.exe", How::HeldLock, Certain);
    }
}

#[test]
fn a_hog_that_was_just_started_works_for_itself() {
    let mut d = Draw::new(4);
    let (app, stage) = (d.program("app.exe"), d.program("stage.exe"));
    let hog = d.child(stage, "hog.exe");
    d.run(2, stage, 98.0, 100.5, WAIT).wake(100.0, hog, stage).run(1, hog, 100.1, 180.3, WAIT);
    let all: Vec<Tid> = (0..4).map(|_| d.thread(hog)).collect();
    d.prio = 13;
    for (c, t) in all.iter().enumerate() {
        d.wake(170.0 + c as f64, *t, hog).run(c as u16, *t, if c == 1 { 180.35 } else { 181.0 + c as f64 * 0.1 }, 781.0, WAIT);
    }
    d.prio = 8;
    d.wake(180.0, stage, hog).run(2, stage, 180.1, 180.3, WAIT).wake(180.2, app, stage).run(0, app, 180.3, 181.0, READY);
    d.run(0, app, 781.0, 785.0, WAIT);
    expect(&d.ask(app, 180.3, 781.0), "hog.exe", How::TookProcessor, Certain);
}

#[test]
fn the_notes_say_why_it_is_not_sure() {
    let mut d = Draw::new(4);
    let (app, holder) = (d.program("app.exe"), d.program("holder.exe"));
    d.run(1, holder, 0.0, 0.5, SLEEP).run(0, app, 0.0, 1.0, WAIT).woken_by(500.0, holder, Waker::Timer).run(1, holder, 500.0, 500.8, SLEEP).wake(500.2, app, holder);
    d.run(0, app, 500.3, 502.0, WAIT);
    let stall = stall_of(app, 0.5, 501.0);
    let mut t = d.trace();
    t.events.push(Event { t: ms(600.0), kind: Kind::Wake { target: 1, by: Waker::Interrupt } });
    let (v, notes) = lagcam_core::explain_with_notes(&t, &stall, 0);
    assert_eq!(v, lagcam_core::explain(&t, &stall));
    assert!(v.sure == Certain && notes.contains("holder.exe HeldLock") && !notes.contains("lost"), "{notes}");
    t.lost = 1000;
    let (v, notes) = lagcam_core::explain_with_notes(&t, &stall, 0);
    assert!(v.sure == Unsure && notes.contains("lost 1000"), "{notes}");
    // nobody woke it as far as we know
    let doubt = |notes: &str| notes.split("; ").any(|x| x.starts_with("doubt "));
    let mut d = Draw::new(4);
    let app = d.program("app.exe");
    d.run(0, app, 0.0, 1.0, WAIT).run(0, app, 500.3, 502.0, WAIT);
    let t = d.trace();
    let (v, notes) = lagcam_core::explain_with_notes(&t, &stall_of(app, 0.5, 501.0), 0);
    assert!(v.sure == Unsure && (doubt(&notes) || notes.contains("unknown")), "{notes}");
}

fn stall_of(victim: Tid, from: f64, to: f64) -> Stall {
    Stall { victim, from: ms(from), to: ms(to) }
}

/// Two programs start at the same time and read their own files, page by page. The disk serves several at once, so the
/// other one costs little or nothing, however much it reads. Only what a read takes longer than usual is its fault.
#[test]
fn a_program_that_starts_beside_another_waits_for_its_own_files() {
    let play = |longer: f64| {
        let mut d = Draw::new(4);
        let (app, other) = (d.program("app.exe"), d.program("other.exe"));
        d.free(13_700, 16_384);
        for x in [app, other] {
            let pid = d.trace.threads[&x].pid;
            d.trace.started.insert(pid, 1);
        }
        for i in 0..8 {
            // before the other one comes, a read takes 1 ms
            d.loads(0, app, 10.0 + 4.0 * i as f64, 1, 1.0, "C:\\App\\app.dll");
        }
        // the other one reads far more, and has a request at the disk all the time
        d.loads(1, other, 60.0, 900, 3.0, "C:\\Other\\other.dll");
        for i in 0..900 {
            d.disk(other, 60.0 + 4.0 * i as f64, 64.5 + 4.0 * i as f64, 512);
        }
        d.loads(0, app, 100.0, 250, longer, "C:\\App\\app.dll");
        d.run(0, app, 100.0 + 250.0 * (1.0 + longer), 110.0 + 250.0 * (1.0 + longer), WAIT);
        d.ask(app, 100.0, 100.0 + 250.0 * (1.0 + longer))
    };
    let v = play(1.1);
    assert!(v.culprit == Culprit::Itself && v.sure >= Likely, "{v:#?}");
    // now each read takes twelve times as long: that is the other one's doing
    let v = play(12.0);
    assert!(name(&v.culprit) == "other.exe" || v.sure == Unsure, "{v:#?}");
}

/// A virus scanner with several threads: one takes the question, others compute, one of them answers. Whether it was slow
/// or our order was huge cannot be told, exactly as with a helper of a single thread.
#[test]
fn a_helper_with_many_threads_that_computes_for_our_question_is_not_accused() {
    for (known, passes) in [(false, 0.1), (true, 0.1), (true, 3.0)] {
        let mut d = Draw::new(4);
        d.driver(3, 1.0, 1.05, "storport.sys");
        let (app, scan) = (d.program("notepad.exe"), d.program("scanner.exe"));
        let pool = [d.thread(scan), d.thread(scan), d.thread(scan)];
        if known {
            for i in 0..6 {
                // questions of before, answered at once
                let t = 10.0 + 40.0 * i as f64;
                d.woken_by(t - 0.02, app, Waker::Timer).run(0, app, t, t + 0.5, WAIT).wake(t + 0.4, scan, app).run(1, scan, t + 0.45, t + 0.7, WAIT);
                d.wake(t + 0.6, pool[0], scan).run(2, pool[0], t + 0.65, t + 1.5, WAIT).wake(t + 1.4, app, pool[0]).run(0, app, t + 1.45, t + 1.8, SLEEP);
            }
        }
        let t = 300.0;
        d.woken_by(t - 0.02, app, Waker::Timer).run(0, app, t, t + 0.5, WAIT).wake(t + 0.4, scan, app).run(1, scan, t + 0.45, t + 0.45 + passes + 0.1, WAIT);
        for (i, p) in pool.iter().enumerate() {
            d.wake(t + 0.45 + passes, *p, scan).run([2, 3, 1][i], *p, t + 0.6 + passes, t + 380.0 + i as f64, WAIT);
        }
        d.wake(t + 379.9, app, pool[0]).run(0, app, t + 380.0, t + 395.0, WAIT);
        let v = d.ask(app, t, t + 381.0);
        assert!(v.sure == Unsure, "{v:#?}");
    }
}

const QUEUE: Off = Off::Wait(Why::Queue);
const REPLY: Off = Off::Wait(Why::Reply);

/// app.exe waits from 1000.2 to 9000 for a job of Windows; the thread that ends the wait had its last job from the network.
/// Its threads work for agent.exe as well meanwhile. `more` draws what else happens; it gets app, three threads of Windows, agent.
fn odd_jobs(rest: Off, more: impl Fn(&mut Draw, Tid, [Tid; 3], Tid)) -> Verdict {
    let mut d = Draw::new(4);
    let (app, w0, agent) = (d.program("app.exe"), d.kernel("System"), d.program("agent.exe"));
    let w = [w0, d.thread(w0), d.thread(w0)];
    let net = Waker::Network;
    d.driver(3, 900.0, 900.1, "storport.sys");
    for x in w {
        d.run(1, x, 900.0 + x as f64 / 1000.0, 900.0 + x as f64 / 1000.0 + 0.0005, rest);
    }
    d.run(0, app, 1000.0, 1000.2, WAIT).wake(1000.1, w[0], app).run(1, w[0], 1000.15, 1000.3, rest);
    for i in 0..15 {
        let t = 1300.0 + 500.0 * i as f64;
        // agent.exe gets a packet and has something written by the same threads
        d.woken_by(t, agent, net).run(2, agent, t + 0.01, t + 0.5, WAIT).wake(t + 0.4, w[i % 3], agent).run(1, w[i % 3], t + 0.45, t + 0.6, rest);
    }
    more(&mut d, app, w, agent);
    d.woken_by(9000.0, w[0], net).run(1, w[0], 9000.05, 9000.3, rest).wake(9000.2, app, w[0]).run(0, app, 9000.25, 9005.0, WAIT);
    d.ask(app, 1000.0, 9001.0)
}

#[test]
fn what_the_odd_job_threads_did_before_does_not_matter() {
    let v = odd_jobs(QUEUE, |_, _, _, _| ());
    assert!(v.culprit == Culprit::Network && v.sure >= Likely, "{v:#?}");
    // the thread that got the news passed it on to another one
    let mut d = Draw::new(4);
    let (app, w) = (d.program("app.exe"), d.kernel("System"));
    let (w2, net) = (d.thread(w), Waker::Network);
    d.driver(3, 900.0, 900.1, "storport.sys").run(1, w, 900.0, 900.1, QUEUE).run(1, w2, 900.2, 900.3, QUEUE);
    d.run(0, app, 1000.0, 1000.2, WAIT).wake(1000.1, w, app).run(1, w, 1000.15, 1000.3, QUEUE);
    d.wake(2000.0, w, w2).woken_by(1999.0, w2, net).run(2, w2, 1999.9, 2000.05, QUEUE).run(1, w, 2000.1, 2000.3, QUEUE).wake(2000.2, app, w).run(0, app, 2000.25, 2005.0, WAIT);
    let v = d.ask(app, 1000.0, 2001.0);
    assert!(v.culprit == Culprit::Network && v.sure >= Likely, "{v:#?}");
}

#[test]
fn a_program_that_had_the_job_meanwhile_is_not_overlooked() {
    // Windows asks a scanner first: it computes, or thinks about it, and only then something goes through the network
    for who in 0..3 {
        for works in [true, false] {
            let v = odd_jobs(QUEUE, |d, app, w, _| {
                let scanner = d.program("scanner.exe");
                let second = d.thread(scanner);
                // asked by a thread of Windows or by app.exe itself, answered by the same thread or another one
                d.wake(if who == 1 { 1000.15 } else { 1000.25 }, scanner, if who == 1 { app } else { w[0] });
                if works {
                    d.run(3, scanner, 1000.4, 8900.0, WAIT);
                } else {
                    d.run(3, scanner, 1000.4, 1000.5, SLEEP).woken_by(8899.0, scanner, Waker::Timer).run(3, scanner, 8899.1, 8900.0, WAIT);
                }
                let by = if who == 2 { second } else { scanner };
                if who == 2 {
                    d.wake(8899.9, second, scanner).run(3, second, 8900.1, 8900.5, WAIT);
                }
                d.wake(8899.95 + if who == 2 { 0.3 } else { 0.0 }, w[1], by).run(1, w[1], 8900.6, 8900.7, QUEUE);
            });
            assert!(v.sure == Unsure || name(&v.culprit) == "scanner.exe", "{who} {works} {v:#?}");
        }
    }
}

#[test]
fn a_thread_of_windows_in_the_middle_of_a_job_was_not_at_rest() {
    // it waits for holder.exe with the job of app.exe in its hands, and asks the network only at the end
    for first in [WAIT, QUEUE] {
        let mut d = Draw::new(4);
        let (app, w, holder) = (d.program("app.exe"), d.kernel("System"), d.program("holder.exe"));
        let net = Waker::Network;
        d.driver(3, 900.0, 900.1, "storport.sys").run(1, w, 900.0, 900.1, QUEUE).run(2, holder, 900.0, 8000.1, WAIT);
        d.run(0, app, 1000.0, 1000.2, WAIT).wake(1000.1, w, app).run(1, w, 1000.15, 1000.3, first);
        d.wake(8000.0, w, holder).run(1, w, 8000.05, 8000.3, first).woken_by(9000.0, w, net).run(1, w, 9000.05, 9000.3, QUEUE);
        d.wake(9000.2, app, w).run(0, app, 9000.25, 9005.0, WAIT);
        let v = d.ask(app, 1000.0, 9001.0);
        assert!(if first == QUEUE { v.sure == Unsure || v.culprit == Culprit::Network } else { v.sure == Unsure || name(&v.culprit) == "holder.exe" }, "{v:#?}");
    }
    // the news came long before, and the job of app.exe may have come after it, from anybody
    let mut d = Draw::new(4);
    let (app, w, agent) = (d.program("app.exe"), d.kernel("System"), d.program("agent.exe"));
    let net = Waker::Network;
    d.driver(3, 900.0, 900.1, "storport.sys").run(1, w, 900.0, 900.1, QUEUE).run(2, agent, 900.0, 900.1, SLEEP);
    d.run(0, app, 1000.0, 1000.2, WAIT).wake(1000.1, w, app).run(1, w, 1000.15, 1000.3, QUEUE);
    d.woken_by(7000.0, agent, Waker::Timer).run(2, agent, 7000.1, 8990.0, WAIT).wake(7000.2, w, agent).run(1, w, 7000.3, 7000.4, QUEUE);
    d.woken_by(8980.0, w, net).run(1, w, 8980.1, 9000.3, QUEUE).wake(9000.2, app, w).run(0, app, 9000.25, 9005.0, WAIT);
    let v = d.ask(app, 1000.0, 9001.0);
    assert!(v.sure == Unsure || v.culprit != Culprit::Network, "{v:#?}");
}

#[test]
fn news_from_a_program_next_door_is_no_network() {
    // proxy.exe on the same computer computes, then sends: the thread of Windows gets it like a packet from outside
    let v = odd_jobs(QUEUE, |d, _, _, _| {
        let proxy = d.program("proxy.exe");
        let net = Waker::Network;
        d.woken_by(1000.3, proxy, net).run(3, proxy, 1000.4, 9000.02, WAIT);
    });
    assert!(v.sure == Unsure || name(&v.culprit) == "proxy.exe", "{v:#?}");
}

#[test]
fn a_server_in_its_queue_need_not_be_at_rest() {
    let mut said = vec![];
    for (rest, ask) in [(WAIT, WAIT), (QUEUE, WAIT), (QUEUE, REPLY)] {
        for two in [false, true] {
            // server.exe takes the question of app.exe and asks slow.exe or the network; the answer comes through its queue,
            // to the same thread or to another one
            for net in [false, true] {
                let mut d = Draw::new(4);
                let (app, server, slow) = (d.program("app.exe"), d.program("server.exe"), d.program("slow.exe"));
                let (second, tcp) = (d.thread(server), Waker::Network);
                d.driver(3, 900.0, 900.1, "storport.sys").run(1, server, 900.0, 900.1, rest).run(1, second, 900.2, 900.3, rest).run(2, slow, 900.0, 900.1, rest);
                d.run(0, app, 1000.0, 1000.2, ask).wake(1000.1, server, app).run(1, server, 1000.15, 1000.4, rest);
                let last = if two { second } else { server };
                if net {
                    d.woken_by(1900.0, last, tcp);
                } else {
                    d.wake(1000.3, slow, server).run(2, slow, 1000.35, 1900.1, rest).wake(1900.0, last, slow);
                }
                d.run(1, last, 1900.05, 1900.3, rest).wake(1900.2, app, last).run(0, app, 1900.25, 1905.0, WAIT);
                let v = d.ask(app, 1000.0, 1901.0);
                assert!(v.sure == Unsure || if net { v.culprit == Culprit::Network } else { name(&v.culprit) == "slow.exe" }, "{rest:?} {two} {net} {v:#?}");
                said.push(v.sure);
            }
        }
    }
    println!("{said:?}");
}

#[test]
fn processors_that_sleep_until_the_freeze_hide_nothing() {
    // 16 processors, most of them unused for the first second, as Windows does it to save power
    let mut d = Draw::new(16);
    let (app, holder) = (d.program("app.exe"), d.program("holder.exe"));
    d.driver(0, 1.0, 1.1, "storport.sys").run(0, app, 0.0, 0.1, WAIT).run(0, app, 1000.0, 1000.2, WAIT).run(1, holder, 900.0, 1800.0, WAIT);
    for c in 2..16 {
        let t = d.program("other.exe");
        d.run(c, t, 1000.0 + 40.0 * c as f64, 1001.0 + 40.0 * c as f64, WAIT);
    }
    d.wake(1799.9, app, holder).run(0, app, 1800.0, 1805.0, WAIT);
    expect(&d.ask(app, 1000.0, 1801.0), "holder.exe", How::HeldLock, Certain);
    // but if each of them was in the middle of something, their story begins too late
    let mut t = d.trace();
    t.events.retain(|e| !matches!(e.kind, Kind::Switch { next, cpu, .. } if next != 0 && cpu > 1));
    assert_eq!(explain(&t, &Stall { victim: app, from: ms(1000.0), to: ms(1801.0) }).sure, Unsure);
}

/// Times from a real recording on ARM: killer.exe ends app.exe, whose window thread slept. It takes 7 ms to die.
fn killed(recorded_until: f64, sisters: bool, slow: f64) -> Verdict {
    let mut d = Draw::new(4);
    let (app, killer) = (d.program("app.exe"), d.program("killer.exe"));
    let (b, c) = (d.thread(app), d.thread(app));
    d.driver(3, 1.0, 1.1, "storport.sys").run(0, app, 0.0, 0.3, WAIT).run(3, killer, 0.0, 0.2, SLEEP);
    if sisters {
        d.run(1, b, 0.4, 0.5, WAIT).run(1, c, 0.6, 0.7, WAIT);
        d.wake(700.2, b, killer).wake(700.21, c, killer).wake(700.354, app, b).run(3, b, 700.3, 700.356, WAIT);
        d.run(0, c, 700.3, 700.424, Off::Wait(Why::Exited)).wake(700.417, app, c);
    }
    d.woken_by(700.0, killer, Waker::Timer).run(3, killer, 700.1, 700.27, WAIT).wake(700.259, app, killer);
    d.run(2, app, 700.339, 700.355, READY).run(1, app, 700.36, 700.362, WAIT).run(0, app, 700.424, 707.146, if slow > 0.0 { WAIT } else { READY });
    if slow > 0.0 {
        let csrss = d.program("csrss.exe");
        d.run(3, csrss, 707.0 + slow, 707.2 + slow, WAIT).wake(707.1 + slow, app, csrss);
    }
    d.run(0, app, 707.158 + slow, 707.165 + slow, READY).run(2, app, 707.211 + slow, 707.215 + slow, Off::Wait(Why::Exited));
    let mut t = d.trace();
    t.events.retain(|e| e.t < ms(recorded_until));
    t.events.push(Event { t: ms(recorded_until), kind: Kind::Wake { target: 1, by: Waker::Interrupt } });
    explain(&t, &Stall { victim: app, from: 0, to: ms(recorded_until.min(712.0 + slow)) })
}

#[test]
fn the_killer_is_not_named_wherever_the_recording_stops() {
    for sisters in [true, false] {
        for until in [700.34, 700.4, 700.43, 701.0, 702.0, 705.0, 707.0, 707.16, 707.3, 712.0, 900.0] {
            let v = killed(until, sisters, 0.0);
            assert!(v.sure == Unsure || name(&v.culprit) != "killer.exe", "{sisters} {until} {v:#?}");
        }
        // it waits for something of Windows on its way out: 40 ms (with a single thread nothing would show that it is dying)
        for until in [708.0, 720.0].into_iter().chain(if sisters { [721.0, 740.0, 747.16] } else { [747.3, 760.0, 900.0] }) {
            let v = killed(until, sisters, 40.0);
            assert!(v.sure == Unsure || name(&v.culprit) != "killer.exe", "slow, {sisters} {until} {v:#?}");
        }
    }
}

/// app.exe sends a message to the window of hung.exe, which sleeps from before that until 700. mover.exe moves the mouse:
/// it wakes the window every 60 ms before that, and at 360. How is the wait called, and was mover.exe ever asked for anything?
fn moved(wait: Off, asked_before: bool, stuck: bool) -> Verdict {
    let mut d = Draw::new(4);
    let (app, hung, mover) = (d.program("app.exe"), d.program("hung.exe"), d.program("mover.exe"));
    d.driver(3, 1.0, 1.1, "storport.sys").run(1, hung, 0.0, 0.5, SLEEP);
    for i in 0..10 {
        let t = 10.0 + 60.0 * i as f64;
        d.woken_by(t, mover, Waker::Timer).run(2, mover, t + 0.05, t + 0.3, SLEEP);
        // the app looks what there is; sometimes it is asked whether it still answers
        d.wake(t + 0.2, app, mover).run(0, app, t + 0.25, t + 0.4, wait);
        if asked_before && i % 3 == 0 {
            // a question of the app out of the blue, and an answer
            d.interrupt(t + 20.0, app).run(0, app, t + 20.05, t + 20.3, wait).wake(t + 20.2, mover, app).run(2, mover, t + 20.25, t + 20.6, SLEEP);
            d.wake(t + 20.5, app, mover).run(0, app, t + 20.55, t + 20.7, wait);
        }
    }
    d.interrupt(1000.0, app).run(0, app, 1000.05, 1000.5, wait);
    for i in 0..6 {
        // it goes on; the window has not looked at the first move yet, so the next ones wake nobody
        let t = 1010.0 + 60.0 * i as f64;
        if !stuck {
            d.woken_by(t, mover, Waker::Timer).run(2, mover, t + 0.05, t + 0.3, SLEEP);
        }
    }
    d.woken_by(1360.0, mover, Waker::Timer).run(2, mover, 1360.05, 1360.3, SLEEP).wake(1360.2, app, mover).run(0, app, 1360.25, 1360.3, wait);
    d.woken_by(1700.0, hung, Waker::Timer).run(1, hung, 1700.1, 1700.5, SLEEP).wake(1700.3, app, hung).run(0, app, 1700.35, 1706.0, WAIT);
    d.ask(app, 1000.5, 1701.0)
}

#[test]
fn whoever_moves_the_mouse_ends_no_wait_for_a_window() {
    let v = moved(Off::Wait(Why::Window), false, false);
    assert!(name(&v.culprit) == "hung.exe" && v.sure >= Likely, "{v:#?}");
    // it may have held a lock, have been asked itself before, or have been stuck as well when it was asked for the first time
    for (wait, asked, stuck) in [(WAIT, false, false), (WAIT, true, false), (Off::Wait(Why::Window), true, false), (Off::Wait(Why::Window), false, true)] {
        let v = moved(wait, asked, stuck);
        assert!(v.sure == Unsure, "{wait:?} {asked} {stuck} {v:#?}");
    }
}

/// app.exe waits from 1000.5 to 1700 for hung.exe, which sleeps. A program called `us` asks both every 100 ms whether they still
/// answer; app.exe does, even while it waits, and works for `work` ms then. From 1300 on it is asked no more.
fn asked_by_us(us: &str, wait: Off, work: f64) -> Verdict {
    let mut d = Draw::new(4);
    let (app, hung, we) = (d.program("app.exe"), d.program("hung.exe"), d.program(us));
    d.driver(3, 1.0, 1.1, "storport.sys");
    let ask = |d: &mut Draw, cpu: u16, whom: Tid, t: f64, off: Off| {
        d.woken_by(t, we, Waker::Timer).run(2, we, t + 0.05, t + 0.25, WAIT).wake(t + 0.2, whom, we).run(cpu, whom, t + 0.25, t + 0.25 + work, off);
        d.wake(t + 0.28, we, whom).run(2, we, t + 0.32, t + 0.4, SLEEP);
    };
    for i in 0..9 {
        ask(&mut d, 0, app, 100.0 * i as f64, wait);
        ask(&mut d, 1, hung, 100.0 * i as f64 + 50.0, WAIT);
    }
    d.interrupt(950.0, hung).run(1, hung, 950.1, 950.5, SLEEP).interrupt(1000.0, app).run(0, app, 1000.05, 1000.5, wait);
    for t in [1100.0, 1200.0, 1300.0] {
        ask(&mut d, 0, app, t, wait);
    }
    d.woken_by(1700.0, hung, Waker::Timer).run(1, hung, 1700.1, 1700.5, SLEEP).wake(1700.3, app, hung).run(0, app, 1700.35, 1706.0, WAIT);
    d.ask(app, 1000.5, 1701.0)
}

#[test]
fn whatever_we_waited_for_did_not_freeze_the_window_we_asked() {
    // app.exe waits for a window from 1000 on. At 1900 we ask it something, and its answer from elsewhere comes in the same moment, so
    // that the recording shows only us. back.exe had woken us; it may be all that woke us since 1000, or we slept.
    for by_back in [true, false] {
        let mut d = Draw::new(4);
        let (app, back, we) = (d.program("app.exe"), d.program("back.exe"), d.program("lagcam.exe"));
        d.driver(3, 1.0, 1.1, "storport.sys").run(2, we, 900.0, 900.5, if by_back { WAIT } else { SLEEP }).run(3, back, 901.0, 902.0, SLEEP);
        d.interrupt(999.9, app).run(0, app, 1000.0, 1000.5, Off::Wait(Why::Window));
        if by_back {
            d.woken_by(1899.6, back, Waker::Timer).run(3, back, 1899.7, 1899.9, SLEEP).wake(1899.8, we, back);
        } else {
            d.woken_by(1899.8, we, Waker::Timer);
        }
        d.run(2, we, 1899.9, 1900.2, WAIT).wake(1900.1, app, we).run(0, app, 1900.2, 1905.0, WAIT);
        let v = d.ask(app, 1000.5, 1901.0);
        assert!(v.sure == Unsure && !matches!(v.culprit, Culprit::Program { .. }), "{by_back} {v:#?}");
    }
}

#[test]
fn our_own_question_ends_no_wait() {
    for wait in [WAIT, REPLY, Off::Wait(Why::Window)] {
        let v = asked_by_us("lagcam.exe", wait, 0.06);
        assert!(name(&v.culprit) == "hung.exe" && v.sure == Certain, "{wait:?} {v:#?}");
    }
    let v = asked_by_us("other.exe", WAIT, 0.06);
    assert!(v.sure == Unsure || name(&v.culprit) == "hung.exe", "{v:#?}");
}

#[test]
fn a_question_to_a_thread_without_a_name_is_no_lock() {
    // app.exe asks a pool: one thread takes the questions, another answers. Whose the first one is, is not in the recording.
    // For the last one it needs 700 ms.
    for known in [true, false] {
        let mut d = Draw::new(4);
        let (app, pool) = (d.program("app.exe"), d.program("pool.exe"));
        let front = d.thread(pool);
        d.driver(3, 1.0, 1.1, "storport.sys").run(1, front, 0.0, 0.5, WAIT).run(2, pool, 0.0, 0.5, WAIT);
        for (t, takes) in [(100.0, 5.0), (300.0, 4.0), (500.0, 6.0), (700.0, 5.0), (1000.0, 700.0)] {
            d.interrupt(t - 1.0, app).run(0, app, t - 0.9, t, WAIT).wake(t - 0.1, front, app).run(1, front, t - 0.05, t + 0.3, WAIT);
            d.wake(t + 0.2, pool, front).run(2, pool, t + 0.25, t + takes, WAIT).wake(t + takes - 0.1, app, pool);
            d.run(0, app, t + takes + 0.05, t + takes + 3.0, WAIT);
        }
        if !known {
            d.trace.threads.remove(&front);
        }
        let v = d.ask(app, 1000.0, 1701.0);
        assert!(if known { name(&v.culprit) == "pool.exe" && v.how == How::SlowAnswer } else { v.sure == Unsure || v.how != How::HeldLock }, "{known} {v:#?}");
    }
}

#[test]
fn an_own_worker_that_ends_after_its_work_kills_nobody() {
    // app.exe waits for a thread of its own, which computes and then ends; the recording stops soon after
    for after in [30.0, 100.0, 190.0, 500.0] {
        for tells in [true, false] {
            let mut d = Draw::new(4);
            let app = d.program("app.exe");
            let worker = d.thread(app);
            let ends = Off::Wait(Why::Exited);
            d.driver(3, 1.0, 1.1, "storport.sys").run(0, app, 0.0, 1.0, WAIT).wake(0.9, worker, app).run(1, worker, 1.1, 900.0, if tells { WAIT } else { ends });
            d.wake(899.8, app, worker).run(0, app, 900.1, 903.0, WAIT);
            if tells {
                d.interrupt(901.0, worker).run(1, worker, 901.1, 901.5, ends);
            }
            let mut t = d.trace();
            t.events.push(Event { t: ms(900.0 + after), kind: Kind::Wake { target: 1, by: Waker::Interrupt } });
            expect(&explain(&t, &Stall { victim: app, from: ms(1.0), to: ms(901.0) }), "itself", How::OwnWork, Certain);
        }
    }
}

/// app.exe waits from 1 to 500; then `by` ends its wait. Data for its program arrives every 40 ms and wakes `reader`.
fn chatty(by: Waker, reader: bool) -> Verdict {
    let mut d = Draw::new(3);
    let (app, holder) = (d.program("app.exe"), d.program("holder.exe"));
    let other = d.thread(app);
    d.driver(2, 0.1, 0.2, "storport.sys").run(0, app, 0.0, 1.0, WAIT).run(1, holder, 0.0, 499.8, SLEEP);
    if reader {
        for i in 1..12 {
            let t = 40.0 * i as f64 + 19.6;
            d.driver(2, t - 0.1, t + 0.1, "tcpip.sys").woken_by(t, other, Waker::Network).run(2, other, t + 0.12, t + 0.5, WAIT);
        }
    }
    if by == Waker::Thread(0) { d.wake(499.7, app, holder) } else { d.woken_by(499.7, app, by) };
    d.run(0, app, 499.9, 505.0, WAIT);
    d.ask(app, 1.0, 501.0)
}

#[test]
fn data_for_another_thread_is_not_what_the_window_waited_for() {
    // a chat in the background gets news all the time, one of them just before the window goes on
    for reader in [true, false] {
        expect(&chatty(Waker::Thread(0), reader), "holder.exe", How::HeldLock, Likely);
        for by in [Waker::Interrupt, Waker::Timer, Waker::Unknown] {
            assert!(chatty(by, reader).culprit != Culprit::Network, "{by:?} {reader}");
        }
        expect(&chatty(Waker::Network, false), "network", How::SlowAnswer, Likely);
    }
}

#[test]
fn a_wait_for_a_free_page_proves_that_memory_is_short() {
    // however much was free when we looked later
    for free in [Some((8 << 30, 16 << 30)), Some((100 << 20, 16 << 30)), None] {
        for by in [Waker::Interrupt, Waker::Timer, Waker::Unknown, Waker::Thread(0)] {
            let mut d = Draw::new(2);
            let (app, other) = (d.program("app.exe"), d.program("other.exe"));
            d.trace.free = free;
            d.driver(1, 0.1, 0.2, "storport.sys").run(0, app, 0.0, 1.0, Off::Wait(Why::NoMemory)).run(1, other, 0.3, 499.8, WAIT);
            if by == Waker::Thread(0) { d.wake(499.7, app, other) } else { d.woken_by(499.7, app, by) };
            d.run(0, app, 499.9, 505.0, WAIT);
            expect(&d.ask(app, 1.0, 501.0), "memory", How::AteMemory, Likely);
        }
    }
}

#[test]
fn a_ration_is_nobodys_fault_and_a_system_lock_needs_a_holder() {
    for (why, by) in [(Why::Quota, Waker::Interrupt), (Why::Quota, Waker::Timer), (Why::Quota, Waker::Thread(0)), (Why::Lock, Waker::Timer), (Why::Lock, Waker::Interrupt), (Why::Lock, Waker::Network)] {
        let mut d = Draw::new(2);
        let (app, busy) = (d.program("app.exe"), d.program("busy.exe"));
        d.driver(1, 0.1, 0.2, "storport.sys").run(0, app, 0.0, 1.0, Off::Wait(why)).run(1, busy, 0.3, 499.8, WAIT);
        if by == Waker::Thread(0) { d.wake(499.7, app, busy) } else { d.woken_by(499.7, app, by) };
        d.run(0, app, 499.9, 505.0, WAIT);
        let v = d.ask(app, 1.0, 501.0);
        assert!(v.sure == Unsure && name(&v.culprit) != "busy.exe" && v.culprit != Culprit::Network, "{why:?} {by:?} {v:#?}");
    }
    let mut d = Draw::new(2);
    let (app, holder) = (d.program("app.exe"), d.program("holder.exe"));
    d.driver(1, 0.1, 0.2, "storport.sys").run(0, app, 0.0, 1.0, Off::Wait(Why::Lock)).run(1, holder, 0.3, 499.8, WAIT).wake(499.7, app, holder).run(0, app, 499.9, 505.0, WAIT);
    expect(&d.ask(app, 1.0, 501.0), "holder.exe", How::HeldLock, Likely);
}

/// Edge starts up while big.exe takes the memory: a service has its own pages read back at the same time, and the disk is busy
/// with that. A lot is still free when we look.
fn eaten(grows: bool, starts: bool, free: u64) -> Verdict {
    let mut d = Draw::new(4);
    let (app, svc, big) = (d.program("app.exe"), d.program("svchost.exe"), d.program("big.exe"));
    d.trace.free = Some((free << 20, 16 << 30));
    if starts {
        let pid = d.trace.threads[&svc].pid;
        d.trace.started.insert(pid, 1);
    }
    let gb = 1u64 << 30;
    let before = if grows { gb } else { 12 * gb };
    d.trace.memory = vec![
        MemoryUse { pid: d.trace.threads[&big].pid, name: "big.exe".into(), now: 12 * gb, before: Some(before) },
        MemoryUse { pid: d.trace.threads[&app].pid, name: "app.exe".into(), now: gb / 2, before: Some(gb / 2) },
        MemoryUse { pid: d.trace.threads[&svc].pid, name: "svchost.exe".into(), now: gb / 10, before: Some(gb / 10) },
    ];
    d.driver(3, 0.1, 0.2, "storport.sys").run(0, app, 0.0, 1.0, WAIT).run(1, svc, 0.0, 0.5, Off::Wait(Why::PageIn)).run(2, big, 0.0, 400.0, WAIT);
    // the pages of the service keep the disk busy; the one request of app.exe has to wait behind them
    for i in 0..60 {
        d.disk(svc, 0.4 + 5.0 * i as f64, 5.0 * (i + 1) as f64, 65536);
        d.fault(svc, 0.4 + 5.0 * i as f64, 5.0 * (i + 1) as f64, Some("C:\\Windows\\System32\\thing.dll"));
    }
    d.disk(app, 0.9, 302.0, 4096).woken_by(302.0, app, Waker::Interrupt).run(0, app, 302.1, 306.0, WAIT);
    d.ask(app, 1.0, 303.0)
}

#[test]
fn whose_pages_come_back_while_memory_is_eaten_is_no_culprit() {
    for free in [2608, 4000, 1000, 100] {
        for starts in [true, false] {
            let v = eaten(true, starts, free);
            assert!(v.sure == Unsure || matches!(v.culprit, Culprit::Memory { .. }), "{free} MB {starts}: {v:#?}");
        }
    }
    // Nobody grows and a lot is free. The shortage may have been a minute ago; only a service that starts reads for itself.
    assert_eq!(eaten(false, false, 6000).sure, Unsure);
    expect(&eaten(false, true, 6000), "svchost.exe", How::FloodedDisk, Likely);
}

#[test]
fn somebody_who_waits_for_a_free_page_proves_it_for_all() {
    // app.exe has to fetch its code again; another program waits until a page is free, or it does not
    // (a thread of Windows itself rests that way all day long)
    for (no_page, system) in [(true, false), (false, false), (true, true)] {
        let mut d = Draw::new(2);
        let app = d.program("app.exe");
        let other = if system { d.kernel("System") } else { d.program("other.exe") };
        d.free(8000, 16000).driver(1, 0.1, 0.2, "storport.sys");
        d.run(0, app, 0.0, 1.0, Off::Wait(Why::PageIn)).disk(app, 0.9, 400.0, 64).fault(app, 1.0, 400.0, Some("C:\\app\\app.exe")).interrupt(400.0, app);
        d.run(1, other, 0.3, 50.0, if no_page { Off::Wait(Why::NoMemory) } else { WAIT }).interrupt(200.0, other).run(1, other, 200.1, 200.5, WAIT);
        d.run(0, app, 400.1, 405.0, WAIT);
        let v = d.ask(app, 1.0, 401.0);
        let no_page = no_page && !system;
        assert!(!no_page || matches!(v.culprit, Culprit::Memory { .. }) && v.sure == Likely, "{no_page} {v:#?}");
        assert!(no_page || !matches!(v.culprit, Culprit::Memory { .. }), "{no_page} {v:#?}");
    }
}

/// app.exe is ready from 101 to 600 and does not run. What do the two processors do meanwhile? Each: who has it (importance; 0 = nobody).
fn kept_waiting(before: i16, after: i16, home: i16, next: i16) -> Verdict {
    let mut d = Draw::new(2);
    let (app, busy, other) = (d.program("app.exe"), d.program("busy.exe"), d.program("other.exe"));
    d.prio = before;
    for i in 0..8 {
        d.run(i % 2, app, 10.0 * i as f64, 10.0 * i as f64 + 1.0, SLEEP);
    }
    d.interrupt(100.0, app).run(0, app, 100.0, 101.0, READY);
    // (12 and 12: the same program has both)
    let third = d.thread(busy);
    for (cpu, th, prio) in [(0, busy, home), (1, if (home, next) == (12, 12) { third } else { other }, next)] {
        d.prio = prio;
        if prio > 0 {
            // in turns with a second thread of the same program, as Windows does
            let second = d.thread(th);
            for i in 0..25 {
                let t = 101.0 + 20.0 * i as f64;
                d.run(cpu, if i % 2 == 0 { th } else { second }, t, if i == 24 { 600.0 } else { t + 20.0 }, READY);
            }
        }
    }
    d.prio = after;
    d.run(0, app, 600.0, 605.0, WAIT);
    d.ask(app, 100.0, 602.0)
}

#[test]
fn a_ration_of_processor_time_is_not_blamed_on_the_neighbour() {
    // a processor was idle, or worked for somebody less important: app.exe was held back by the system itself
    for (home, next) in [(8, 0), (0, 8), (0, 0), (8, 4), (4, 8), (4, 4), (13, 4), (4, 0)] {
        let v = kept_waiting(8, 8, home, next);
        assert!(v.sure == Unsure, "{home} {next} {v:#?}");
    }
    // every processor worked for somebody as important as app.exe, or more so: these did it
    for (home, next) in [(8, 8), (13, 13), (13, 8)] {
        let v = kept_waiting(8, 8, home, next);
        assert!(["busy.exe", "other.exe", "unknown"].contains(&name(&v.culprit).as_str()) && !matches!(v.culprit, Culprit::System), "{home} {next} {v:#?}");
    }
    // Windows lets those go first in the end that have waited for very long: that does not make the others less important
    for after in [8, 15] {
        expect(&kept_waiting(8, after, 12, 12), "busy.exe", How::TookProcessor, Certain);
    }
}

/// Two processors, `n` threads of busy.exe on each, all as important as app.exe, which is ready from 101 on. They take turns of
/// `slice` ms, and app.exe comes after `turns` turns. `interrupted`: something more important takes the processor for a moment, twice
/// in every turn.
fn takes_turns(n: usize, slice: f64, turns: usize, interrupted: bool) -> Verdict {
    let mut d = Draw::new(2);
    let (app, busy, urgent) = (d.program("app.exe"), d.program("busy.exe"), d.program("urgent.exe"));
    d.driver(1, 1.0, 1.1, "storport.sys");
    for i in 0..8 {
        d.run(i % 2, app, 10.0 * i as f64, 10.0 * i as f64 + 1.0, SLEEP);
    }
    d.interrupt(100.0, app).run(0, app, 100.0, 101.0, READY);
    let end = 101.0 + slice * turns as f64;
    for cpu in 0..2 {
        let threads: Vec<Tid> = (0..n).map(|_| d.thread(busy)).collect();
        for th in &threads {
            d.interrupt(100.5, *th);
        }
        for i in 0..turns + 1 {
            let (t, th) = (101.0 + slice * i as f64 + if cpu == 0 && i == turns { 5.0 } else { 0.0 }, threads[i % n]);
            if interrupted {
                let part = slice / 3.0;
                for k in 0..3 {
                    let x = t + part * k as f64;
                    d.run(cpu, th, if k == 0 { x } else { x + 0.2 }, x + part, READY);
                    if k < 2 {
                        d.interrupt(x + part - 0.05, urgent);
                        d.prio = 15;
                        d.run(cpu, urgent, x + part, x + part + 0.2, SLEEP);
                        d.prio = 8;
                    }
                }
            } else {
                d.run(cpu, th, t, t + slice, READY);
            }
        }
    }
    d.run(0, app, end, end + 5.0, WAIT);
    d.ask(app, 100.0, end + 2.0)
}

#[test]
fn whoever_is_overtaken_by_equals_was_held_back_by_the_system() {
    // The computer is full, and the system does not let app.exe run although its turn has come: a ration that is used up. (Seven
    // wrong answers of the fourth exam: a compiler that happened to run at the same time was named.)
    for (n, slice, turns) in [(2, 4.0, 25), (2, 20.0, 9), (3, 10.0, 10), (1, 30.0, 6), (5, 3.0, 33)] {
        for interrupted in [false, true] {
            let v = takes_turns(n, slice, turns, interrupted);
            // (a single thread that goes on and on: nobody can tell that from one very long turn)
            assert!(v.sure == Unsure || n == 1, "{n} {slice} {turns} {interrupted} {v:#?}");
        }
    }
    // everybody had one turn, then came app.exe: they did it, all together
    for (n, slice, turns) in [(6, 30.0, 6), (10, 15.0, 10), (4, 100.0, 4)] {
        for interrupted in [false, true] {
            expect(&takes_turns(n, slice, turns, interrupted), "busy.exe", How::TookProcessor, Certain);
        }
    }
}

#[test]
fn an_old_program_that_fetches_its_pages_again_is_never_itself_to_blame() {
    // It sat idle since before the recording, or was started 20 s ago; now somebody uses it, and its pages are gone. Memory was
    // short a minute ago; by now nearly all is free again, or nobody looked, or it is still tight.
    for file in [DLL, "C:\\app\\app.exe", "C:\\app\\data.bin", "C:\\Windows\\System32\\shell32.dll"] {
        for free in [None, Some(12_000), Some(1000)] {
            for (started, lone) in [(None, true), (Some(0.0), true), (Some(1000.0), true), (Some(0.0), false)] {
                let mut d = Draw::new(4);
                let (app, old) = (d.program("app.exe"), d.program("old.exe"));
                let pid = d.trace.threads[&app].pid;
                if let Some(t) = started {
                    d.trace.started.insert(pid, ms(t));
                }
                d.run(3, old, 0.0, 1.0, SLEEP).loads(0, app, 21_000.0, 50, 5.0, file).run(0, app, 21_300.0, 21_301.0, WAIT);
                if !lone {
                    d.loads(1, old, 20_990.0, 60, 4.0, OTHER);
                }
                if let Some(f) = free {
                    d.free(f, 16_384);
                }
                let v = d.ask(app, 21_000.0, 21_301.0);
                assert!(v.sure == Unsure || memory(&v), "{file} {free:?} {started:?}: {v:#?}");
                expect_not(&v, "old.exe");
            }
        }
    }
}

#[test]
fn what_comes_out_of_the_swap_space_was_lost_even_if_the_shortage_is_over() {
    for free in [None, Some(12_000), Some(1000), Some(100)] {
        let mut d = Draw::new(4);
        let (app, old) = (d.program("app.exe"), d.program("old.exe"));
        d.run(3, old, 0.0, 1.0, SLEEP);
        // two thirds from the swap space, the rest from its own files
        for i in 0..15 {
            d.loads(0, app, 1000.0 + 18.0 * i as f64, 2, 5.0, "C:\\pagefile.sys").loads(0, app, 1012.0 + 18.0 * i as f64, 1, 5.0, DLL);
        }
        d.run(0, app, 1270.0, 1271.0, WAIT);
        if let Some(f) = free {
            d.free(f, 16_384);
        }
        expect(&d.ask(app, 1000.0, 1271.0), "memory", How::AteMemory, Likely);
    }
}

#[test]
fn a_start_is_no_excuse_when_memory_is_proven_short() {
    // started 200 ms before the freeze, and hardly any memory is free: the files that all programs share had been thrown out
    let start = |file: &str, free: u64| {
        let mut d = Draw::new(4);
        let (app, old) = (d.program("app.exe"), d.program("old.exe"));
        let pid = d.trace.threads[&app].pid;
        d.trace.started.insert(pid, ms(800.0));
        d.run(3, old, 0.0, 1.0, SLEEP).loads(0, app, 1000.0, 50, 5.0, file).run(0, app, 1300.0, 1301.0, WAIT).free(free, 16_384);
        d.ask(app, 1000.0, 1301.0)
    };
    expect(&start("C:\\Windows\\System32\\shell32.dll", 60), "memory", How::AteMemory, Likely);
    // what is its own was never there: neither the memory nor the program is proven
    assert_eq!(start("C:\\app\\app.exe", 60).sure, Unsure);
    // with plenty of memory a start is a start
    expect(&start("C:\\Windows\\System32\\shell32.dll", 9000), "itself", How::OwnWait, Likely);
}

#[test]
fn a_start_reads_without_a_break() {
    // started at 1000, read its files for a while, then nothing for `quiet` ms; then its pages come from the disk (again?)
    let start = |quiet: f64, free: Option<u64>| {
        let mut d = Draw::new(4);
        let (app, old) = (d.program("app.exe"), d.program("old.exe"));
        let pid = d.trace.threads[&app].pid;
        d.trace.started.insert(pid, ms(1000.0));
        d.driver(3, 1.0, 1.1, "storport.sys").run(3, old, 0.0, 1.0, SLEEP).loads(0, app, 1001.0, 100, 5.0, "C:\\app\\app.exe").run(0, app, 1601.0, 1602.0, SLEEP);
        let t = 1602.0 + quiet;
        d.interrupt(t - 0.1, app).loads(0, app, t, 30, 5.0, "C:\\app\\app.exe").run(0, app, t + 180.0, t + 181.0, WAIT);
        if let Some(f) = free {
            d.free(f, 16_384);
        }
        d.ask(app, t, t + 181.0)
    };
    for free in [None, Some(9000)] {
        for quiet in [2.0, 300.0] {
            expect(&start(quiet, free), "itself", How::OwnWait, Likely);
        }
        // it had been running well for a while: somebody may have taken its pages (six wrong answers of the fourth exam)
        for quiet in [1500.0, 3000.0] {
            assert_eq!(start(quiet, free).sure, Unsure, "{quiet} {free:?}");
        }
    }
}

/// helper.exe has a doorman for each customer and a single worker with a queue. It needs 4 ms for each job. app.exe asks six
/// times, one after the other; twelve threads of `crowd` ask again as soon as they have their answer. If `asks` is false, the
/// crowd never asks: helper.exe only tells it something each time.
fn queue_inside(crowd: &str, asks: bool) -> Verdict {
    let mut d = Draw::new(8);
    let app = d.program("app.exe");
    let helper = d.program("helper.exe"); // the worker
    let doors: Vec<Tid> = (0..13).map(|_| d.thread(helper)).collect();
    let first = if crowd == "app.exe" { app } else { d.program(crowd) };
    let callers: Vec<Tid> = (0..12).map(|_| d.thread(first)).collect();
    let chat = |i: usize| if i < 12 { callers[i] } else { app };
    d.driver(7, 1.0, 1.1, "storport.sys");
    // everybody asks alone for the first time, long before
    let mut t = 10.0;
    for i in 0..13 {
        let (c, w) = (chat(i), doors[i]);
        if i == 12 || asks {
            d.interrupt(t, c).run(1, c, t + 0.05, t + 0.15, WAIT).wake(t + 0.1, w, c);
        } else {
            d.interrupt(t + 0.1, w);
        }
        d.run(2, w, t + 0.15, t + 0.3, WAIT).wake(t + 0.25, helper, w).run(0, helper, t + 0.3, t + 4.3, WAIT).wake(t + 4.2, w, helper);
        d.run(2, w, t + 4.25, t + 4.4, WAIT).wake(t + 4.35, c, w).run(1, c, t + 4.4, t + 4.5, WAIT);
        t += 10.0;
    }
    // then all at once: the worker never rests; each round has 12 jobs of the crowd and one of app.exe
    let t0 = 1000.0;
    for i in 0..13 {
        let (c, w, at) = (chat(i), doors[i], t0 + 0.02 * i as f64);
        if i == 12 || asks {
            d.interrupt(at, c).run(1, c, at + 0.002, at + 0.01, WAIT).wake(at + 0.005, w, c);
        } else {
            d.interrupt(at + 0.005, w);
        }
        d.run(3, w, at + 0.01, at + 0.018, WAIT);
        if i == 0 {
            d.wake(at + 0.015, helper, w);
        }
    }
    for k in 0..78 {
        let (c, w, end) = (chat(k % 13), doors[k % 13], t0 + 0.05 + 4.0 * (k + 1) as f64);
        d.run(0, helper, end - 4.0, end, if k == 77 { WAIT } else { READY }).wake(end - 0.05, w, helper);
        d.run(2, w, end, end + 0.1, WAIT).wake(end + 0.05, c, w);
        let last = k >= 65;
        d.run(4, c, end + 0.1, end + if last && c == app { 5.0 } else { 0.2 }, WAIT);
        if !last && (c == app || asks) {
            d.wake(end + 0.15, w, c).run(2, w, end + 0.2, end + 0.3, WAIT);
        }
    }
    d.ask(app, t0 + 0.25, t0 + 0.05 + 4.0 * 78.0 + 0.1)
}

#[test]
fn a_queue_inside_the_helper_hides_nobody() {
    expect(&queue_inside("crowd.exe", true), "crowd.exe", How::KeptHelperBusy, Likely);
    // it is ourselves who ask with twelve more threads
    let v = queue_inside("app.exe", true);
    assert!(v.sure == Unsure || v.culprit == Culprit::Itself, "{v:#?}");
    // it is only told something, again and again, and asked for nothing
    let v = queue_inside("crowd.exe", false);
    expect_not(&v, "crowd.exe");
}

/// app.exe waits from 1000.5 to 2160 for the window of hung.exe, which hangs all the time. At 1945 explorer.exe sends app.exe a
/// message, as it did once before. `rest`: how explorer.exe waits meanwhile, `other`: it had asked other.exe, which answers it.
fn a_message_meanwhile(rest: Off, other: bool, answers: bool) -> Verdict {
    let window = Off::Wait(Why::Window);
    let mut d = Draw::new(4);
    let (app, hung, shell, third) = (d.program("app.exe"), d.program("hung.exe"), d.program("explorer.exe"), d.program("other.exe"));
    d.driver(3, 1.0, 1.1, "storport.sys").run(1, hung, 0.0, 0.5, SLEEP).run(3, third, 2.0, 2.5, WAIT);
    // a message of explorer.exe shortly before, and the answer to it
    d.interrupt(990.0, shell).run(2, shell, 990.1, 990.5, window).wake(990.4, app, shell).run(0, app, 990.5, 990.8, window).wake(990.7, shell, app).run(2, shell, 990.8, 990.9, rest);
    if other {
        d.wake(990.85, third, shell).run(3, third, 990.87, 990.95, WAIT);
    }
    d.interrupt(1000.0, app).run(0, app, 1000.1, 1000.5, window);
    // explorer.exe goes on with its own things
    for t in [1200.0, 1500.0, 1800.0] {
        if other {
            d.interrupt(t, third).run(3, third, t + 0.1, t + 0.4, WAIT).wake(t + 0.3, shell, third);
        } else {
            d.interrupt(t + 0.3, shell);
        }
        d.run(2, shell, t + 0.4, t + 0.8, rest);
        if other {
            d.wake(t + 0.7, third, shell).run(3, third, t + 0.75, t + 0.8, WAIT);
        }
    }
    if other { d.interrupt(1945.0, third).run(3, third, 1945.1, 1945.4, WAIT).wake(1945.3, shell, third) } else { d.interrupt(1945.3, shell) };
    d.run(2, shell, 1945.4, 1945.8, window).wake(1945.6, app, shell).run(0, app, 1945.7, 1945.9, window);
    if answers {
        d.wake(1945.8, shell, app).run(2, shell, 1945.9, 1946.0, window);
    }
    d.woken_by(2160.0, hung, Waker::Timer).run(1, hung, 2160.1, 2160.5, SLEEP).wake(2160.3, app, hung).run(0, app, 2160.4, 2166.0, WAIT);
    d.ask(app, 1000.5, 2161.0)
}

#[test]
fn a_message_of_somebody_who_was_idle_is_no_answer() {
    for answers in [true, false] {
        expect(&a_message_meanwhile(Off::Wait(Why::Window), false, answers), "hung.exe", How::SlowAnswer, Likely);
        // it may have worked on a question of ours all the time, step by step or with the help of another one
        for (rest, other) in [(SLEEP, false), (WAIT, false), (Off::Wait(Why::Window), true)] {
            let v = a_message_meanwhile(rest, other, answers);
            assert!(v.sure == Unsure || !["hung.exe", "other.exe"].contains(&name(&v.culprit).as_str()), "{rest:?} {other} {answers} {v:#?}");
        }
    }
}

#[test]
fn a_slow_disk_is_no_answer_for_pages_that_were_lost() {
    // An old program, or one that was started just now, fetches its pages one by one from a disk that needs 60 ms for each.
    // Memory was eaten a while ago, and nearly all is free again.
    for (started, old) in [(None, true), (Some(0.0), true), (Some(20_000.0), true), (Some(29_800.0), false)] {
        for faults in [true, false] {
            let mut d = Draw::new(4);
            let app = d.program("app.exe");
            let pid = d.trace.threads[&app].pid;
            if let Some(t) = started {
                d.trace.started.insert(pid, ms(t));
            }
            d.driver(3, 1.0, 1.1, "storport.sys").loads(0, app, 30_000.0, 10, 5.0, "C:\\app\\app.exe");
            for i in 0..12 {
                let t = 30_060.0 + 61.0 * i as f64;
                // (a page that came with another one shows only as a request)
                if faults {
                    d.loads(0, app, t, 1, 60.0, "C:\\app\\app.exe");
                } else {
                    d.run(0, app, t, t + 0.9, Off::Wait(Why::Io)).disk(app, t + 0.9, t + 60.9, 64).interrupt(t + 60.9, app);
                }
            }
            d.run(0, app, 30_792.0, 30_793.0, WAIT).free(15_000, 16_384);
            let v = d.ask(app, 30_000.0, 30_793.0);
            assert!(!old || v.sure == Unsure || memory(&v), "{started:?} {faults} {v:#?}");
        }
    }
}

/// app.exe waits from 1000 for the window of hung.exe, which hangs until 2100. busy.exe sends app.exe something at 1860, and that
/// takes app.exe `work` ms (so it is no mere poke). Before that busy.exe slept, or computed. `asked`: app.exe had turned to
/// busy.exe first, and asks hung.exe only then.
fn something_sent_meanwhile(work: f64, computes: bool, asked: bool, replies: bool) -> Verdict {
    let window = Off::Wait(Why::Window);
    let mut d = Draw::new(4);
    let (app, hung, busy) = (d.program("app.exe"), d.program("hung.exe"), d.program("busy.exe"));
    d.driver(3, 1.0, 1.1, "storport.sys").run(1, hung, 0.0, if asked { 0.5 } else { 990.0 }, if asked { WAIT } else { SLEEP });
    d.run(2, busy, 900.0, 900.5, if asked { WAIT } else { SLEEP });
    d.interrupt(999.9, app).run(0, app, 1000.0, 1000.5, window);
    if asked {
        d.wake(1000.4, busy, app);
    }
    if asked {
        d.run(2, busy, 1000.6, 1001.0, SLEEP).woken_by(1859.9, busy, Waker::Timer).run(2, busy, 1860.0, 1860.5, WAIT);
    } else if computes {
        d.interrupt(1000.45, busy).run(2, busy, 1000.6, 1860.5, SLEEP);
    } else {
        d.woken_by(1859.9, busy, Waker::Timer).run(2, busy, 1860.0, 1860.5, SLEEP);
    }
    d.wake(1860.3, app, busy).run(0, app, 1860.5, 1860.5 + work, window);
    if asked {
        d.wake(1860.4 + work, hung, app).run(1, hung, 1860.6 + work, 2100.5, WAIT);
    } else {
        if replies {
            d.wake(1860.4 + work, busy, app);
        }
        d.woken_by(2100.0, hung, Waker::Timer).run(1, hung, 2100.1, 2100.5, SLEEP);
    }
    d.wake(2100.3, app, hung).run(0, app, 2100.6, 2106.0, WAIT);
    d.ask(app, 1000.5, 2101.0)
}

#[test]
fn whoever_only_sends_a_window_something_did_not_hold_it_up() {
    for work in [0.2, 1.5, 3.0, 12.0] {
        for (computes, replies) in [(false, false), (true, false), (false, true), (true, true)] {
            let v = something_sent_meanwhile(work, computes, false, replies);
            assert!(v.sure == Unsure || name(&v.culprit) == "hung.exe", "{work} {computes} {replies} {v:#?}");
        }
        // it had been asked, and only after its answer comes the next question
        expect(&something_sent_meanwhile(work, false, true, false), "busy.exe", How::SlowAnswer, Likely);
    }
}

#[test]
fn our_own_question_ends_no_wait_even_if_the_window_has_more_to_do_then() {
    for work in [1.9, 2.1, 5.0, 20.0] {
        let v = asked_by_us("lagcam.exe", Off::Wait(Why::Window), work);
        assert!(name(&v.culprit) == "hung.exe" && v.sure >= Likely, "{work} {v:#?}");
    }
}

/// app.exe waits from 1000 for the window of hung.exe, which hangs until 2100. From `first` on the mouse moves every `every` ms, and
/// each move that wakes app.exe costs it `work` ms. A real mouse arrives through Windows (csrss.exe or a driver); a program for
/// remote control sends it itself.
fn the_mouse_moves(from: Option<&str>, first: f64, every: f64, work: f64) -> Verdict {
    let window = Off::Wait(Why::Window);
    let mut d = Draw::new(4);
    let (app, hung) = (d.program("app.exe"), d.program("hung.exe"));
    let mouse = from.map(|n| d.program(n));
    d.driver(3, 1.0, 1.1, "storport.sys").run(1, hung, 0.0, 990.0, SLEEP);
    d.interrupt(999.9, app).run(0, app, 1000.0, 1000.5, window);
    let mut t = first;
    while t < 2090.0 {
        match mouse {
            Some(m) => drop(d.woken_by(t, m, Waker::Timer).run(2, m, t + 0.05, t + 0.2, SLEEP).wake(t + 0.1, app, m)),
            None => {
                let by = Waker::Driver(d.text("mouclass.sys"));
                d.woken_by(t + 0.1, app, by);
            }
        }
        d.run(0, app, t + 0.25, t + 0.25 + work, window);
        t += every;
    }
    d.woken_by(2100.0, hung, Waker::Timer).run(1, hung, 2100.1, 2100.5, SLEEP).wake(2100.3, app, hung).run(0, app, 2100.6, 2106.0, WAIT);
    d.ask(app, 1000.5, 2101.0)
}

#[test]
fn the_mouse_answers_no_question_wherever_it_comes_from() {
    let mut named = 0;
    for from in [Some("csrss.exe"), None, Some("remote.exe")] {
        for first in [1005.0, 1300.0, 1860.0, 2050.0] {
            for every in [8.0, 90.0, 5000.0] {
                // (4 ms of work in every 8 would be its own doing)
                for work in [0.1, if every < 10.0 { 0.5 } else { 1.5 }, if every < 10.0 { 1.0 } else { 4.0 }] {
                    let v = the_mouse_moves(from, first, every, work);
                    assert!(v.sure == Unsure || name(&v.culprit) == "hung.exe" && v.sure == Likely, "{from:?} {first} {every} {work} {v:#?}");
                    named += (v.sure > Unsure) as u32;
                }
            }
        }
    }
    println!("hung.exe named in {named} of 108");
    // (the rest is "not sure": it may have waited for its own timer first and for hung.exe only then)
    assert!(named >= 24, "{named} of 108");
}

/// app.exe waits from 1000 for the window of hung.exe, which hangs until 2100. Another program comes at `first` and sends app.exe
/// something every 40 to 120 ms, the last time `rest` ms before the end. What it sends costs app.exe `work` ms now and then.
/// `extra`: 1: dwm.exe wakes it once as well, and app.exe had told it something; 2: the recording misses one of the wake-ups;
/// 3: app.exe loses its processor once; 4: the answer comes a moment after the last visit, when app.exe is already woken. (Three wrong answers of the first gate run looked like this.)
fn somebody_comes_back(seed: u64, first: f64, rest: f64, work: f64, extra: u32) -> Verdict {
    let window = Off::Wait(Why::Window);
    let mut d = Draw::new(4);
    let (app, hung, back, dwm) = (d.program("app.exe"), d.program("hung.exe"), d.program("back.exe"), d.program("dwm.exe"));
    d.driver(3, 1.0, 1.1, "storport.sys").run(1, hung, 0.0, 990.0, SLEEP);
    d.interrupt(999.9, app).run(0, app, 1000.0, 1000.5, window);
    let mut x = seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1;
    let mut random = move || {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        (x >> 32) as f64 / 4_294_967_296.0
    };
    let mut times = vec![first];
    let last = 2100.0 - rest;
    while times[times.len() - 1] + 120.0 < last {
        times.push(times[times.len() - 1] + 40.0 + 80.0 * random());
    }
    if last > first + 5.0 {
        times.push(last);
    }
    let odd = (random() * times.len() as f64) as usize;
    for (n, t) in times.iter().copied().enumerate() {
        d.woken_by(t, back, Waker::Timer).run(2, back, t + 0.05, t + 0.2, SLEEP);
        if !(n == odd && extra == 2) {
            d.wake(t + 0.1, app, back);
        }
        let busy = if random() < 0.4 { work } else { 0.1 };
        if n == odd && extra == 3 {
            d.run(0, app, t + 0.25, t + 0.3, Off::Runnable).run(0, dwm, t + 0.3, t + 0.4, SLEEP).run(0, app, t + 0.4, t + 0.5 + busy.min(rest / 4.0), window);
        } else {
            d.run(0, app, t + 0.25, t + 0.25 + busy.min(rest / 4.0), window);
        }
        if n == odd && extra == 1 && rest > 8.0 {
            d.wake(t + 0.3, dwm, app).run(3, dwm, t + 0.4, t + 5.5, WAIT).wake(t + 5.4, app, dwm).run(0, app, t + 5.6, t + 5.8, window);
        }
    }
    d.woken_by(2100.0, hung, Waker::Timer).run(1, hung, 2100.1, 2100.5, SLEEP);
    if extra == 4 {
        d.woken_by(2100.05, back, Waker::Timer).run(2, back, 2100.1, 2100.35, SLEEP).wake(2100.25, app, back);
    } else {
        d.wake(2100.3, app, hung);
    }
    d.run(0, app, 2100.6, 2106.0, WAIT);
    d.ask(app, 1000.5, 2101.0)
}

#[test]
fn whoever_comes_back_in_the_middle_is_not_to_blame() {
    let (mut wrong, mut named, mut all) = (vec![], 0, 0);
    for seed in 0..12 {
        for first in [1070.0, 1300.0, 1750.0, 1940.0, 2075.0] {
            for rest in [0.6, 5.0, 13.0, 18.0, 78.0, 1015.0] {
                for work in [0.1, 2.5, 4.0] {
                    for extra in 0..5 {
                        let v = somebody_comes_back(seed, first, rest, work, extra);
                        all += 1;
                        named += (v.sure > Unsure) as u32;
                        if v.sure > Unsure && name(&v.culprit) != "hung.exe" || v.sure == Certain {
                            wrong.push(format!("{seed} {first} {rest} {work} {extra} {:?} {:?}", v.culprit, v.sure));
                        }
                    }
                }
            }
        }
    }
    println!("hung.exe named in {} of {all}, wrong {}", named - wrong.len() as u32, wrong.len());
    assert!(wrong.is_empty(), "{} of {all} wrong, such as {:#?}", wrong.len(), &wrong[..wrong.len().min(8)]);
}

#[test]
fn the_next_windows_it_asks_do_not_excuse_the_one_that_hung() {
    // app.exe tells every window something, one after the other. hung.exe was at work, so the question left no trace; the others
    // answer at once.
    let window = Off::Wait(Why::Window);
    for others in [0, 1, 6] {
        let mut d = Draw::new(4);
        let (app, hung) = (d.program("app.exe"), d.program("hung.exe"));
        let more: Vec<Tid> = (0..others).map(|i| d.program(&format!("window{i}.exe"))).collect();
        d.driver(3, 1.0, 1.1, "storport.sys").run(1, hung, 0.0, 1700.0, SLEEP).interrupt(999.9, app).run(0, app, 1000.0, 1000.5, window).wake(1699.9, app, hung);
        let mut t = 1700.0;
        for w in more {
            d.run(0, app, t, t + 0.3, window).wake(t + 0.2, w, app).run(2, w, t + 0.4, t + 6.4, WAIT).wake(t + 6.3, app, w);
            t += 6.5;
        }
        d.run(0, app, t, t + 5.0, WAIT);
        expect(&d.ask(app, 1000.5, t + 1.0), "hung.exe", How::SlowAnswer, Certain);
    }
}

/// An old program is used again and fetches `pages` pages; each costs `disk` ms of waiting and `work` ms of computing. After that it
/// computes `alone` ms for itself. `started`: when it was started.
fn fetches_and_computes(pages: usize, disk: f64, work: f64, alone: f64, started: Option<f64>) -> Verdict {
    let mut d = Draw::new(4);
    let (app, old) = (d.program("app.exe"), d.program("old.exe"));
    let pid = d.trace.threads[&app].pid;
    if let Some(t) = started {
        d.trace.started.insert(pid, ms(t));
    }
    d.driver(3, 1.0, 1.1, "storport.sys").run(3, old, 0.0, 1.0, SLEEP).interrupt(20_999.9, app);
    let mut t = 21_000.0;
    for _ in 0..pages {
        d.run(0, app, t, t + work, Off::Wait(Why::PageIn)).disk(app, t + work, t + work + disk, 4);
        d.fault(app, t + work, t + work + disk, None).interrupt(t + work + disk, app);
        t += work + disk;
    }
    d.run(0, app, t, t + 1.0 + alone, WAIT).run(3, old, t + 5.0 + alone, t + 6.0 + alone, SLEEP).free(14_212, 16_374);
    d.ask(app, 21_000.0, t + 1.0 + alone)
}

#[test]
fn computing_with_pages_that_had_to_be_fetched_back_is_not_its_own_doing() {
    // (two wrong answers of the first gate run: more than half of the time went into computing, the rest into waiting for 1,949 pages)
    for (disk, work) in [(0.2, 0.23), (0.19, 0.17), (0.1, 0.3), (0.05, 0.3), (0.3, 0.1)] {
        for alone in [0.0, 100.0, 400.0] {
            for started in [None, Some(0.0)] {
                let v = fetches_and_computes(1949, disk, work, alone, started);
                assert!(v.sure == Unsure || memory(&v), "{disk} {work} {alone} {started:?} {v:#?}");
            }
        }
    }
    // a few pages explain nothing, and a program that has just started reads its own for the first time
    for (pages, started) in [(0, None), (35, None), (150, None), (1949, Some(20_900.0))] {
        let v = fetches_and_computes(pages, 0.2, 0.2, 900.0, started);
        assert!(v.culprit == Culprit::Itself && v.sure >= Likely, "{pages} {v:#?}");
    }
}

/// For 300 ms app.exe reads `mine` KB in every request, and other.exe `theirs`; `n` and `m` requests of them are open all the time.
/// The disk manages 200 MB/s and works them off in turn. Every wait of app.exe is for one of its own requests.
fn both_read(n: usize, mine: u32, m: usize, theirs: u32) -> Verdict {
    let mut d = Draw::new(4);
    let (app, other) = (d.program("app.exe"), d.program("other.exe"));
    let more = d.thread(app);
    d.driver(3, 1.0, 1.1, "storport.sys").run(1, other, 90.0, 90.5, WAIT).run(2, more, 90.0, 90.5, WAIT);
    let took = |kb: u32| 0.1 + f64::from(kb) / 200.0;
    // the queue: whose, and since when
    let mut queue: std::collections::VecDeque<(bool, f64)> = (0..n.max(m)).flat_map(|i| [(i < m).then_some((false, 100.0)), (i < n).then_some((true, 100.0))]).flatten().collect();
    let (mut t, mut last) = (100.0, 100.0);
    d.run(0, app, 99.0, 100.1, Off::Wait(Why::Io));
    while t < 400.0 {
        let (ours, since) = queue.pop_front().unwrap();
        t += took(if ours { mine } else { theirs });
        d.disk(if ours { app } else { other }, since, t, if ours { mine } else { theirs });
        if ours && t < 400.0 && t > last + 0.3 {
            d.interrupt(t + 0.01, app).run(0, app, t + 0.05, t + 0.15, Off::Wait(Why::Io));
            last = t + 0.15;
        }
        queue.push_back((ours, t));
    }
    d.interrupt(t + 0.01, app).run(0, app, t + 0.05, t + 5.0, WAIT);
    d.ask(app, 100.1, t + 1.0)
}

#[test]
fn whoever_filled_the_queue_himself_was_not_held_up_by_the_other() {
    // most of the bytes are its own, however many small requests the other one has
    for (n, mine, m, theirs) in [(8, 1024, 8, 64), (4, 512, 32, 4), (8, 256, 8, 256), (16, 64, 4, 256), (2, 1024, 32, 16), (32, 4, 1, 256), (32, 4, 2, 192)] {
        let v = both_read(n, mine, m, theirs);
        assert!(v.sure == Unsure || v.culprit == Culprit::Itself, "{n} {mine} {m} {theirs} {v:#?}");
    }
    // the other one wants far more
    for (n, mine, m, theirs) in [(1, 64, 16, 1024), (1, 256, 32, 256), (2, 64, 16, 512)] {
        expect(&both_read(n, mine, m, theirs), "other.exe", How::FloodedDisk, Likely);
    }
}

/// culprit.exe filled the disk's queue just before the recording begins; app.exe waits for a small request behind it.
fn queue_from_before(told: bool) -> Verdict {
    let mut d = Draw::new(4);
    let app = d.program("app.exe");
    d.driver(3, 1.0, 1.1, "storport.sys").run(0, app, 99.0, 100.0, Off::Wait(Why::Io)).disk(app, 100.0, 700.0, 16);
    if told {
        for i in 0..40 {
            d.stray(110.0 + 14.5 * i as f64);
        }
    }
    d.interrupt(700.0, app).run(0, app, 700.1, 705.0, WAIT);
    d.ask(app, 100.0, 701.0)
}

#[test]
fn a_disk_with_requests_from_before_the_recording_is_not_called_slow() {
    assert_eq!(queue_from_before(true).sure, Unsure);
    let v = queue_from_before(false);
    assert!(matches!(v.culprit, Culprit::SlowDisk { .. }) || v.sure == Unsure, "{v:#?}");
}

/// asker.exe asks the window of app.exe something every 125 ms, and gets its answer within a millisecond. From 1000 on app.exe
/// waits for the window of hung.exe, which hangs until 2100: it had just answered asker.exe when it began to (`just`), or not.
/// `slow`: the opposite. app.exe waits for asker.exe itself, which is asked in return and sleeps until 2100.
/// `rounds`: how often asker.exe came before that. `own`: once app.exe asked asker.exe something of its own accord.
fn somebody_keeps_asking(who: &str, just: bool, slow: bool, rounds: usize, own: bool) -> Verdict {
    let window = Off::Wait(Why::Window);
    let mut d = Draw::new(4);
    let (app, hung, asker) = (d.program("app.exe"), d.program("hung.exe"), d.program(who));
    d.driver(3, 1.0, 1.1, "storport.sys").run(1, hung, 0.0, 990.0, SLEEP);
    let ask = |d: &mut Draw, t: f64| {
        d.woken_by(t, asker, Waker::Timer).run(2, asker, t + 0.05, t + 0.2, window).wake(t + 0.15, app, asker);
        d.run(0, app, t + 0.2, t + 0.5, window).wake(t + 0.4, asker, app).run(2, asker, t + 0.45, t + 0.6, SLEEP);
    };
    for i in 8 - rounds..8 {
        ask(&mut d, 125.0 * i as f64);
    }
    if own {
        d.interrupt(940.0, app).run(0, app, 940.1, 940.4, window).wake(940.3, asker, app).run(2, asker, 940.4, 940.8, SLEEP).wake(940.6, app, asker).run(0, app, 940.7, 940.9, window);
    }
    if just || slow {
        ask(&mut d, 1000.0);
    } else {
        d.interrupt(1000.0, app).run(0, app, 1000.1, 1000.5, window);
    }
    if slow {
        d.woken_by(2100.0, asker, Waker::Timer).run(2, asker, 2100.1, 2100.5, SLEEP).wake(2100.3, app, asker);
    } else {
        for i in 1..9 {
            ask(&mut d, 1000.0 + 125.0 * i as f64);
        }
        d.woken_by(2100.0, hung, Waker::Timer).run(1, hung, 2100.1, 2100.5, SLEEP).wake(2100.3, app, hung);
    }
    d.run(0, app, 2100.6, 2106.0, WAIT);
    d.ask(app, 1000.6, 2101.0)
}

#[test]
fn whoever_keeps_asking_a_window_did_not_hold_it_up() {
    // (a real mouse is told by a part of Windows)
    for (who, just) in [("asker.exe", true), ("asker.exe", false), ("csrss.exe", true), ("csrss.exe", false)] {
        let v = somebody_keeps_asking(who, just, false, 8, false);
        assert!(name(&v.culprit) == "hung.exe" && v.sure >= Likely, "{who} {just} {v:#?}");
    }
    // perhaps it was asked for something itself, and works on that step by step
    for (rounds, own) in [(1, false), (3, false), (8, true)] {
        let v = somebody_keeps_asking("asker.exe", false, false, rounds, own);
        assert!(v.sure == Unsure, "{rounds} {own} {v:#?}");
    }
    let v = somebody_keeps_asking("asker.exe", true, true, 8, false);
    assert!(v.sure == Unsure || name(&v.culprit) == "asker.exe", "{v:#?}");
}

/// app.exe waits from 1000 for the window of hung.exe, which hangs until 2100. asker.exe sends it something every 125 ms, before that
/// and all the time (`regular`), or only once in the middle. passer.exe, who slept all the time, sends it something once, `at`.
/// If `tail`, app.exe waits for 30 ms more after 2100, until an interrupt ends it; otherwise the freeze ends with the last wake-up.
/// `chained`: what asker.exe sent at 1500 made app.exe ask hung.exe; before that app.exe waited for slow.exe.
fn a_passer_by(regular: bool, at: f64, chained: bool, tail: bool) -> Verdict {
    let window = Off::Wait(Why::Window);
    let mut d = Draw::new(4);
    let (app, hung, asker, passer, slow) = (d.program("app.exe"), d.program("hung.exe"), d.program("asker.exe"), d.program("passer.exe"), d.program("slow.exe"));
    d.driver(3, 1.0, 1.1, "storport.sys").run(1, hung, 0.0, 990.0, SLEEP).run(3, passer, 2.0, 3.0, SLEEP).run(3, slow, 4.0, 990.0, SLEEP);
    let mut wakes: Vec<(f64, usize)> = (0..17).map(|i| 125.0 * i as f64).filter(|t| regular || *t == 1500.0).map(|t| (t, 0)).collect();
    wakes.retain(|w| w.0 < 2100.0);
    wakes.extend([(at, 1), (1000.0, 2), (2100.0, 3)]);
    if tail {
        wakes.push((2130.0, 4));
    }
    if chained {
        wakes.push((1505.0, 5));
    }
    wakes.sort_by(|x, y| x.0.total_cmp(&y.0));
    let end = wakes[wakes.len() - 1].0;
    for (t, who) in wakes {
        let (cpu, by) = match who {
            0 => (2, asker),
            1 => (3, passer),
            3 => (1, hung),
            5 => (3, slow),
            _ => {
                d.interrupt(t + 1.0, app).run(0, app, t + 1.1, t + 1.5, if who == 4 { WAIT } else { window });
                continue;
            }
        };
        d.woken_by(t, by, Waker::Timer).run(cpu, by, t + 0.05, t + 0.2, if who == 0 { window } else { SLEEP }).wake(t + 0.15, app, by).run(0, app, t + 0.2, if t == end { t + 5.0 } else { t + 0.5 }, window);
        if who == 0 {
            d.wake(t + 0.4, asker, app).run(2, asker, t + 0.45, t + 0.6, SLEEP);
        }
    }
    d.ask(app, 1001.5, end + 1.2)
}

#[test]
fn the_last_one_to_wake_a_window_may_be_a_passer_by() {
    for regular in [true, false] {
        for at in [1300.0, 1800.0, 2060.0, 2090.0, 2101.0, 2110.0, 2128.0, 2200.0, 2600.0] {
            for (chained, tail) in [(false, false), (false, true), (true, false), (true, true)] {
                let v = a_passer_by(regular, at, chained, tail);
                assert!(v.sure == Unsure || name(&v.culprit) == "hung.exe" || chained && name(&v.culprit) == "slow.exe", "{regular} {at} {chained} {tail} {v:#?}");
            }
        }
    }
}

#[test]
fn a_handful_of_pages_from_the_page_file_is_no_shortage() {
    // Healthy computers fetch one now and then: 24 were counted on a server with 13 of 16 GB free. Here a slow disk makes that a freeze.
    for (pages, free, named) in [(1, 13_000, false), (24, 13_000, false), (60, 13_000, true), (24, 60, true)] {
        let mut d = Draw::new(4);
        let (app, old) = (d.program("app.exe"), d.program("old.exe"));
        let took = 480.0 / pages as f64 - 1.0;
        d.driver(3, 1.0, 1.1, "storport.sys").run(3, old, 0.0, 1.0, SLEEP).loads(0, app, 1000.0, pages, took, "\\Device\\HarddiskVolume3\\pagefile.sys");
        d.run(0, app, 1480.0, 1481.0, WAIT).free(free, 16_384);
        let v = d.ask(app, 1000.0, 1481.0);
        assert!(if named { memory(&v) && v.sure > Unsure } else { v.sure == Unsure }, "{pages} {free} {v:#?}");
    }
}

/// An old program is used again. Its pages come from `file`, some of them from where the reader does not know (`unknown` of ten).
fn comes_back(file: &str, unknown: usize, started: Option<f64>, free: u64) -> Verdict {
    let mut d = Draw::new(4);
    let (app, other) = (d.program("app.exe"), d.program("other.exe"));
    let pid = d.trace.threads[&app].pid;
    if let Some(t) = started {
        d.trace.started.insert(pid, ms(t));
    }
    d.run(3, other, 0.0, 1.0, SLEEP);
    for i in 0..50 {
        d.loads(0, app, 30_000.0 + 6.0 * i as f64, 1, 5.0, if i % 10 < unknown { "" } else { file });
    }
    d.run(0, app, 30_300.0, 30_305.0, WAIT).free(free, 16_384);
    d.ask(app, 30_000.0, 30_301.0)
}

#[test]
fn only_the_page_file_proves_that_memory_was_short() {
    // it is over by now, and up to three of ten pages have no name
    for (unknown, started) in [(0, Some(0.0)), (3, Some(0.0)), (0, None), (3, None)] {
        let v = comes_back("C:\\pagefile.sys", unknown, started, 14_000);
        assert!(memory(&v) && v.sure == Likely, "never certain without little free memory: {v:#?}");
    }
    // Windows puts the apps of its store to sleep in this file, however much memory is free
    // and pages of nobody knows where, or of its own files, prove nothing for an old program
    for file in ["C:\\swapfile.sys", "", "C:\\app\\app.exe"] {
        for started in [None, Some(0.0)] {
            let v = comes_back(file, 3, started, 14_000);
            assert!(v.sure == Unsure, "{file} {started:?} {v:#?}");
        }
    }
    // a big program starts on a healthy computer: many pages, none from the page file
    for file in ["", "C:\\app\\app.exe", "C:\\app\\big.dll"] {
        let v = comes_back(file, 3, Some(29_900.0), 14_000);
        assert!(v.sure == Unsure || v.culprit == Culprit::Itself, "{file} {v:#?}");
    }
}
