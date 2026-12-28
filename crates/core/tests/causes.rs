//! One small hand-drawn recording per cause.
mod common;
use common::*;
use lagcam_core::model::*;
use Sure::*;

#[test]
fn hog_takes_all_processors() {
    let mut d = Draw::new(2);
    let app = d.program("app.exe");
    let hog = d.program("hog.exe");
    let hog2 = d.thread(hog);
    d.run(0, app, 0.0, 5.0, READY).run(0, hog, 5.0, 205.0, READY).run(0, app, 205.0, 207.0, WAIT);
    d.run(1, hog2, 4.0, 220.0, READY);
    let v = d.ask(app, 0.0, 207.0);
    expect(&v, "hog.exe", How::TookProcessor, Certain);
    assert_eq!((v.chain.len(), v.chain[0].who.as_str(), v.chain[0].on.as_str()), (1, "app.exe", "hog.exe"));
    assert_eq!(v.took, ms(207.0));
}

#[test]
fn many_processes_of_one_program_count_together() {
    let mut d = Draw::new(4);
    let app = d.program("app.exe");
    let other = d.program("music.exe");
    d.run(0, app, 0.0, 1.0, READY);
    d.run(3, other, 1.0, 101.0, READY);
    for c in 0..3 {
        for i in 0..10 {
            let p = d.program("cl.exe");
            d.run(c, p, 1.0 + 10.0 * i as f64, 11.0 + 10.0 * i as f64, WAIT);
        }
    }
    d.run(0, app, 101.0, 102.0, WAIT);
    expect(&d.ask(app, 0.0, 102.0), "cl.exe", How::TookProcessor, Likely);
}

#[test]
fn lock_held_by_a_sleeper() {
    let mut d = Draw::new(2);
    let app = d.program("app.exe");
    let holder = d.program("backup.exe");
    d.run(1, holder, 0.0, 1.0, SLEEP);
    d.run(0, app, 2.0, 3.0, WAIT);
    d.interrupt(400.0, holder).run(1, holder, 400.0, 400.2, WAIT);
    d.wake(400.1, app, holder).run(0, app, 400.15, 402.0, WAIT);
    let v = d.ask(app, 2.0, 401.0);
    expect(&v, "backup.exe", How::HeldLock, Certain);
}

#[test]
fn four_programs_in_a_row() {
    let mut d = Draw::new(2);
    let app = d.program("app.exe");
    let (b, c, e) = (d.program("b.exe"), d.program("c.exe"), d.program("d.exe"));
    d.run(1, e, 0.0, 0.1, SLEEP).run(1, c, 0.1, 0.2, WAIT).run(1, b, 0.2, 0.3, WAIT);
    d.run(0, app, 1.0, 2.0, WAIT);
    d.interrupt(300.0, e).run(1, e, 300.0, 300.2, WAIT);
    d.wake(300.1, c, e).run(1, c, 300.2, 300.4, WAIT);
    d.wake(300.3, b, c).run(1, b, 300.4, 300.6, WAIT);
    d.wake(300.5, app, b).run(0, app, 300.55, 302.0, WAIT);
    let v = d.ask(app, 1.0, 301.0);
    expect(&v, "d.exe", How::HeldLock, Certain);
    let names: Vec<&str> = v.chain.iter().map(|l| l.on.as_str()).collect();
    assert_eq!(names, ["b.exe", "c.exe", "d.exe"]);
}

#[test]
fn slow_answer_from_a_helper() {
    let mut d = Draw::new(2);
    let app = d.program("app.exe");
    let svc = d.program("spooler.exe");
    d.run(0, app, 0.0, 1.0, WAIT).wake(0.9, svc, app);
    d.run(1, svc, 1.0, 1.1, SLEEP).woken_by(299.0, svc, Waker::Timer).run(1, svc, 299.0, 300.0, WAIT).wake(299.9, app, svc);
    d.run(0, app, 300.0, 301.0, WAIT);
    expect(&d.ask(app, 0.0, 301.0), "spooler.exe", How::SlowAnswer, Certain);
}

/// A helper everybody asks: `rounds` small questions from others long before the trouble starts.
fn helper_with_history(d: &mut Draw, svc: Tid, askers: &[Tid], from: f64) {
    for i in 0..12 {
        let t = from + i as f64 * 5.0;
        let a = askers[i % askers.len()];
        d.run(0, a, t, t + 0.2, WAIT).wake(t + 0.1, svc, a);
        d.run(1, svc, t + 0.15, t + 1.0, WAIT).wake(t + 0.9, a, svc);
        d.run(0, a, t + 1.0, t + 1.2, SLEEP).interrupt(t + 24.0, a);
    }
}

#[test]
fn helper_flooded_by_somebody_else() {
    let mut d = Draw::new(4);
    let (app, svc, flood, calm) = (d.program("app.exe"), d.program("service.exe"), d.program("flood.exe"), d.program("calm.exe"));
    helper_with_history(&mut d, svc, &[app, calm], 0.0);
    d.run(2, flood, 99.0, 100.0, WAIT).wake(99.5, svc, flood);
    for i in 0..15 {
        let t = 100.0 + 20.0 * i as f64;
        d.wake(t + 20.0, flood, svc).run(2, flood, t + 20.1, t + 20.3, WAIT);
    }
    d.run(1, svc, 100.0, 401.0, WAIT);
    d.run(0, app, 110.0, 111.0, WAIT);
    d.wake(400.9, app, svc).run(0, app, 401.0, 402.0, WAIT);
    let v = d.ask(app, 110.0, 402.0);
    expect(&v, "flood.exe", How::KeptHelperBusy, Likely);
    assert_eq!(v.chain[0].on, "service.exe");
}

#[test]
fn disk_flooded_by_somebody_else() {
    let mut d = Draw::new(2);
    let (app, flood) = (d.program("app.exe"), d.program("copy.exe"));
    d.run(1, flood, 0.0, 1.0, IO);
    for i in 0..60 {
        d.disk(flood, 0.5, 5.0 * (i + 1) as f64, 4096);
    }
    d.run(0, app, 2.0, 3.0, IO).disk(app, 2.9, 250.0, 64);
    d.interrupt(250.0, app).run(0, app, 250.1, 251.0, WAIT);
    let v = d.ask(app, 2.0, 251.0);
    expect(&v, "copy.exe", How::FloodedDisk, Certain);
}

#[test]
fn flood_seen_through_a_waiting_kernel_worker() {
    let mut d = Draw::new(2);
    let (app, flood) = (d.program("app"), d.program("copy"));
    let k = d.kernel("jbd2/sda1-8");
    d.run(1, flood, 0.0, 1.0, IO);
    for i in 0..60 {
        d.disk(flood, 0.5, 5.0 * (i + 1) as f64, 4096);
    }
    d.run(0, app, 2.0, 3.0, IO).wake(2.9, k, app);
    d.run(1, k, 3.0, 3.2, IO).disk(k, 3.1, 250.0, 16);
    d.interrupt(250.0, k).run(1, k, 250.1, 250.3, WAIT);
    d.wake(250.2, app, k).run(0, app, 250.3, 251.0, WAIT);
    expect(&d.ask(app, 2.0, 251.0), "copy", How::FloodedDisk, Certain);
}

#[test]
fn own_computing() {
    let mut d = Draw::new(2);
    let (app, busy) = (d.program("app.exe"), d.program("busy.exe"));
    d.run(0, app, 0.0, 500.0, WAIT).run(1, busy, 0.0, 600.0, READY);
    expect(&d.ask(app, 0.0, 500.0), "itself", How::OwnWork, Certain);
}

#[test]
fn own_sleep() {
    let mut d = Draw::new(2);
    let (app, busy) = (d.program("app.exe"), d.program("busy.exe"));
    d.run(0, app, 0.0, 1.0, SLEEP).run(1, busy, 0.0, 600.0, READY);
    d.interrupt(500.0, app).run(0, app, 500.0, 501.0, WAIT);
    // nobody looked whose code called for it: an add-on inside may have (closer.rs has the rest)
    expect(&d.ask(app, 0.0, 501.0), "itself", How::OwnWait, Likely);
}

#[test]
fn own_helper_thread_is_still_itself() {
    let mut d = Draw::new(2);
    let app = d.program("app.exe");
    let worker = d.thread(app);
    d.run(0, app, 0.0, 1.0, WAIT).wake(0.9, worker, app);
    d.run(1, worker, 1.0, 300.0, WAIT).wake(299.9, app, worker);
    d.run(0, app, 300.0, 301.0, WAIT);
    expect(&d.ask(app, 0.0, 301.0), "itself", How::OwnWork, Certain);
}

#[test]
fn own_file_reading_in_many_small_steps() {
    let mut d = Draw::new(2);
    let (app, other) = (d.program("app.exe"), d.program("calm.exe"));
    for i in 0..200 {
        let t = 2.0 * i as f64;
        d.run(0, app, t, t + 0.3, IO).disk(app, t + 0.2, t + 2.0, 256).interrupt(t + 2.0, app);
        if i % 20 == 0 {
            d.disk(other, t, t + 1.0, 64);
        }
    }
    d.run(0, app, 400.0, 401.0, WAIT);
    expect(&d.ask(app, 0.0, 401.0), "itself", How::OwnWait, Likely);
}

#[test]
fn network() {
    let mut d = Draw::new(2);
    let (app, busy) = (d.program("app.exe"), d.program("busy.exe"));
    let net = Waker::Network;
    d.run(1, busy, 0.0, 600.0, READY);
    d.run(0, app, 0.0, 1.0, WAIT).driver(0, 499.9, 500.02, "tcpip.sys").woken_by(500.0, app, net);
    d.run(0, app, 500.05, 501.0, WAIT);
    expect(&d.ask(app, 0.0, 501.0), "network", How::SlowAnswer, Likely);
    // all processors full: whoever should have answered may live on this computer and have had none
    let third = d.program("more.exe");
    d.run(0, third, 1.0, 499.8, READY);
    assert_eq!(d.ask(app, 0.0, 501.0).sure, Unsure);
    // some interrupt or other, and the network just happened to be at work
    let mut d = Draw::new(2);
    let app = d.program("app.exe");
    d.run(0, app, 0.0, 1.0, WAIT).driver(0, 499.9, 500.02, "tcpip.sys").interrupt(500.0, app).run(0, app, 500.05, 501.0, WAIT);
    assert_eq!(d.ask(app, 0.0, 501.0).sure, Unsure);
}

#[test]
fn network_behind_a_helper() {
    let mut d = Draw::new(2);
    let (app, dns) = (d.program("app.exe"), d.program("dnscache.exe"));
    let net = Waker::Network;
    d.run(0, app, 0.0, 1.0, WAIT).wake(0.9, dns, app);
    d.run(1, dns, 1.0, 1.5, WAIT).driver(1, 499.9, 500.02, "tcpip.sys").woken_by(500.0, dns, net);
    d.run(1, dns, 500.05, 500.5, WAIT).wake(500.4, app, dns);
    d.run(0, app, 500.5, 502.0, WAIT);
    let v = d.ask(app, 0.0, 501.0);
    expect(&v, "network", How::SlowAnswer, Likely);
    assert_eq!(v.chain[0].on, "dnscache.exe");
}

#[test]
fn slow_disk_with_innocent_requests_around() {
    let mut d = Draw::new(2);
    let (app, a, b) = (d.program("app.exe"), d.program("a.exe"), d.program("b.exe"));
    d.run(0, app, 0.0, 1.0, IO).disk(app, 0.9, 600.0, 64);
    d.disk(a, 0.5, 599.0, 64).disk(b, 200.0, 599.5, 64);
    d.interrupt(600.0, app).run(0, app, 600.1, 601.0, WAIT);
    expect(&d.ask(app, 0.0, 601.0), "slow disk", How::SlowAnswer, Certain);
}

#[test]
fn memory_shortage() {
    let mut d = Draw::new(2);
    let (app, other) = (d.program("app.exe"), d.program("big.exe"));
    for i in 0..30 {
        let t = 10.0 * i as f64;
        d.run(0, app, t, t + 0.2, PAGE).disk(app, t + 0.1, t + 10.0, 4).fault(app, t + 0.1, t + 10.0, Some("C:\\pagefile.sys"));
        d.interrupt(t + 10.0, app);
        d.run(1, other, t, t + 5.0, PAGE).disk(other, t + 5.0, t + 9.0, 4).fault(other, t + 5.0, t + 9.0, None).interrupt(t + 9.0, other);
    }
    d.run(0, app, 300.0, 301.0, WAIT);
    let v = d.ask(app, 0.0, 301.0);
    assert!(name(&v.culprit) == "memory" && v.sure == Likely, "nobody says how much was free: {v:#?}");
    d.free(60, 16_384);
    expect(&d.ask(app, 0.0, 301.0), "memory", How::AteMemory, Certain);
}

#[test]
fn long_driver_routine() {
    let mut d = Draw::new(2);
    let (app, busy) = (d.program("app.exe"), d.program("busy.exe"));
    d.run(1, busy, 0.0, 600.0, READY);
    d.run(0, app, 0.0, 300.0, WAIT).driver(0, 5.0, 295.0, "nvlddmkm.sys");
    let v = d.ask(app, 0.0, 300.0);
    expect(&v, "driver nvlddmkm.sys", How::DriverHeldCpu, Certain);
    assert_eq!(v.chain.last().unwrap().on, "nvlddmkm.sys");
}

#[test]
fn driver_on_the_processor_the_program_waits_for() {
    let mut d = Draw::new(2);
    let (app, idle) = (d.program("app.exe"), d.program("music.exe"));
    // music.exe is on the processor on paper, but a driver routine sits on top of it
    d.run(0, app, 0.0, 1.0, READY).run(0, idle, 1.0, 300.0, WAIT).run(0, app, 300.0, 301.0, WAIT);
    d.driver(0, 1.5, 299.5, "storport.sys");
    expect(&d.ask(app, 0.0, 301.0), "driver storport.sys", How::DriverHeldCpu, Certain);
}

#[test]
fn kernel_worker_traced_to_the_program_behind_it() {
    let mut d = Draw::new(1);
    let (app, sync) = (d.program("app"), d.program("sync"));
    let k = d.kernel("kworker/0:1");
    d.run(0, sync, 0.0, 1.0, WAIT).wake(0.9, k, sync);
    d.run(0, app, 1.0, 2.0, READY).run(0, k, 2.0, 302.0, WAIT).run(0, app, 302.0, 303.0, WAIT);
    let v = d.ask(app, 1.0, 303.0);
    expect(&v, "sync", How::TookProcessor, Likely);
}

#[test]
fn kernel_worker_with_nobody_behind_it() {
    let mut d = Draw::new(1);
    let app = d.program("app");
    let k = d.kernel("kworker/0:1");
    d.interrupt(1.9, k);
    d.run(0, app, 1.0, 2.0, READY).run(0, k, 2.0, 302.0, WAIT).run(0, app, 302.0, 303.0, WAIT);
    expect(&d.ask(app, 1.0, 303.0), "system", How::TookProcessor, Likely);
}

// ---- waits ended by an interrupt: the clock, the network, the disk, or nobody knows ----

/// app.exe waits from 1 to 500 ms for "some object"; the recording says `by` ended it.
fn timed_wait(by: impl Fn(&mut Draw) -> Waker) -> Verdict {
    let mut d = Draw::new(2);
    let (app, busy) = (d.program("app.exe"), d.program("busy.exe"));
    let by = by(&mut d);
    d.run(1, busy, 0.0, 600.0, READY);
    d.run(0, app, 0.0, 1.0, WAIT).woken_by(500.0, app, by).run(0, app, 500.05, 501.0, WAIT);
    d.ask(app, 0.0, 501.0)
}

#[test]
fn a_wait_that_ran_into_its_time_limit_is_its_own() {
    let v = timed_wait(|_| Waker::Timer);
    assert_eq!((name(&v.culprit).as_str(), v.how), ("itself", How::OwnWait), "{v:#?}");
}

#[test]
fn only_data_that_arrived_proves_the_network() {
    expect(&timed_wait(|_| Waker::Network), "network", How::SlowAnswer, Likely);
    // that some routine ran just then does not: on a virtual machine the disk comes the same way as the network
    for m in ["ndis.sys", "tcpip.sys", "afd.sys", "NETIO.SYS", "e1i68x64.sys", "rt640x64.sys", "netvsc.sys", "vmbus.sys", "Netwtw10.sys", "enp3s0-rx-1", "softirq NET_RX"] {
        let v = timed_wait(|d| Waker::Driver(d.text(m)));
        assert!(v.sure == Unsure && v.culprit != Culprit::Network, "{m}: {v:#?}");
    }
}

#[test]
fn an_interrupt_nobody_explains_is_not_blamed_on_the_network() {
    // seen on real Windows: thread::sleep shows up as "object" wait ended by "some interrupt"
    assert_eq!(timed_wait(|_| Waker::Interrupt).sure, Unsure);
}

#[test]
fn a_wait_ended_by_a_disk_driver_is_the_disk() {
    let mut d = Draw::new(2);
    let (app, flood) = (d.program("app.exe"), d.program("copy.exe"));
    let by = Waker::Driver(d.text("stornvme.sys"));
    d.run(1, flood, 0.0, 1.0, WAIT);
    for i in 0..60 {
        d.disk(flood, 0.5, 5.0 * (i + 1) as f64, 4096);
    }
    d.run(0, app, 2.0, 3.0, WAIT).disk(app, 2.9, 250.0, 64).woken_by(250.0, app, by).run(0, app, 250.1, 251.0, WAIT);
    expect(&d.ask(app, 2.0, 251.0), "copy.exe", How::FloodedDisk, Likely);
}

#[test]
fn whoever_only_slept_while_others_waited_is_the_culprit() {
    let mut d = Draw::new(2);
    let (app, b) = (d.program("app.exe"), d.program("b.exe"));
    d.run(1, b, 0.0, 1.0, WAIT).run(0, app, 1.0, 2.0, WAIT);
    d.woken_by(400.0, b, Waker::Timer).run(1, b, 400.0, 400.3, WAIT).wake(400.2, app, b).run(0, app, 400.3, 402.0, WAIT);
    expect(&d.ask(app, 1.0, 401.0), "b.exe", How::HeldLock, Likely);
}

#[test]
fn crumbs_are_not_listed() {
    let mut d = Draw::new(1);
    let (app, tiny) = (d.program("app.exe"), d.program("lagcam.exe"));
    d.run(0, app, 0.0, 1.0, READY).run(0, tiny, 1.0, 1.05, WAIT).run(0, app, 1.05, 400.0, WAIT);
    let v = d.ask(app, 0.0, 400.0);
    assert_eq!(v.shares.len(), 1, "{v:?}");
}

/// As on a real Windows: 40 threads of flood.exe talk to a helper with a single worker. The helper never gets idle,
/// so only the very first question leaves a trace, and then the answers. The app is one of many in the queue.
fn flood_of_callers(first_seen: bool) -> Verdict {
    let mut d = Draw::new(4);
    let (app, svc, flood) = (d.program("app.exe"), d.program("service.exe"), d.program("flood.exe"));
    let callers: Vec<Tid> = (0..40).map(|_| d.thread(flood)).collect();
    d.run(0, svc, 0.0, 0.1, WAIT).run(1, app, 1.5, 2.0, WAIT);
    d.driver(3, 0.2, 0.21, "USBXHCI.SYS");
    if first_seen {
        d.run(2, callers[0], 1.0, 1.1, WAIT).wake(1.05, svc, callers[0]);
    } else {
        d.interrupt(1.05, svc);
    }
    d.run(0, svc, 1.1, 1000.0, WAIT);
    for i in 0..240 {
        let t = 4.0 * (i + 1) as f64;
        let to = if i % 40 == 39 { app } else { callers[i % 40] };
        d.wake(t, to, svc).run(if to == app { 1 } else { 2 }, to, t, t + 0.1, WAIT);
    }
    d.ask(app, 2.0, 900.0)
}

#[test]
fn a_helper_flooded_by_many_callers_that_all_wait_for_answers() {
    expect(&flood_of_callers(true), "flood.exe", How::KeptHelperBusy, Likely);
    let v = flood_of_callers(false);
    assert!(v.sure == Unsure || name(&v.culprit) == "flood.exe", "{v:#?}");
}

/// The app shows a picture and waits for the graphics driver. The driver can only answer once dwm.exe has run,
/// and dwm.exe gets no processor.
#[test]
fn a_driver_that_waits_for_a_starved_helper() {
    // the helper is a part of Windows, or a drawing thread of the app itself
    for own in [false, true] {
        let mut d = Draw::new(2);
        let (app, dwm, hog) = (d.program("app.exe"), d.program("dwm.exe"), d.program("hog.exe"));
        let helper = if own { d.thread(app) } else { dwm };
        let hog2 = d.thread(hog);
        let gpu = Waker::Driver(d.text("dxgkrnl.sys"));
        d.run(0, helper, 0.0, 0.5, WAIT).run(1, app, 0.0, 1.0, WAIT).run(0, hog, 0.5, 500.0, READY).run(1, hog2, 1.0, 600.0, READY);
        d.woken_by(5.0, helper, gpu).run(0, helper, 500.0, 500.4, WAIT).woken_by(500.6, app, gpu).run(0, app, 500.6, 501.0, WAIT);
        expect(&d.ask(app, 1.0, 500.6), "hog.exe", How::TookProcessor, Likely);
    }
    // without the starved helper nobody knows what the driver was waiting for
    let mut d = Draw::new(2);
    let (app, busy) = (d.program("app.exe"), d.program("busy.exe"));
    let gpu = Waker::Driver(d.text("dxgkrnl.sys"));
    d.run(1, app, 0.0, 1.0, WAIT).run(0, busy, 0.0, 600.0, READY).woken_by(500.6, app, gpu).run(1, app, 500.6, 501.0, WAIT);
    let v = d.ask(app, 1.0, 500.6);
    assert_eq!(v.sure, Unsure, "{v:#?}");
}

#[test]
fn many_answers_are_many_questions() {
    // app asks a pool of two threads through a third one, again and again; perhaps it did so before, now and then
    let play = |answers: usize, before: usize| {
        let mut d = Draw::new(4);
        let (app, post) = (d.program("app.exe"), d.program("answers.exe"));
        let pool = [d.thread(post), d.thread(post)];
        let each = 400.0 / answers as f64;
        let start = 1.0 + before as f64 * 100.0;
        let single = (0..before).map(|i| 1.0 + i as f64 * 100.0);
        for (i, t) in single.chain((0..answers).map(|i| start + i as f64 * each)).enumerate() {
            let w = pool[i % 2];
            d.run(0, app, t - 0.1, t, WAIT).wake(t - 0.05, post, app).run(1, post, t - 0.04, t, WAIT);
            d.wake(t - 0.02, w, post).run(2, w, t, t + each - 0.1, WAIT).wake(t + each - 0.15, app, w);
        }
        for i in 0..before {
            // it takes the answer and sleeps until the next one
            let t = i as f64 * 100.0 + 1.0;
            d.run(0, app, t + each, t + each + 0.1, SLEEP).woken_by(t + 99.85, app, Waker::Timer);
        }
        d.run(0, app, start + 399.9, start + 419.0, WAIT);
        d.ask(app, start - 0.1, start + 400.0)
    };
    expect(&play(80, 0), "itself", How::KeptHelperBusy, Sure::Likely);
    // 10 ms is long for an answer. Were the questions that dear, or was the helper slow today? Earlier ones tell.
    let unknown = play(40, 0);
    assert_eq!(unknown.sure, Unsure, "{unknown:#?}");
    expect(&play(40, 5), "itself", How::KeptHelperBusy, Sure::Likely);
    // one late answer is the helper's; but it worked on our own order, which may have been huge
    let one = play(1, 0);
    assert!(name(&one.culprit) == "answers.exe", "{one:#?}");
}
