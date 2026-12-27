//! Needs root and the kernel's tracing: `cargo test -p lagcam-linux -- --ignored --test-threads=1`
use lagcam_core::model::*;
use lagcam_linux::{rec, sys, text};
use std::process::Command;

fn setup(name: &str, kb: u32) -> rec::Setup<'_> {
    let mut s = rec::Setup { name, total_kb: kb, ..Default::default() };
    s.events.extend(rec::DRIVERS);
    s
}

/// The same frozen recording, once as the kernel prints it and once from the raw pages.
#[test]
#[ignore]
fn binary_and_text_tell_the_same_story() {
    let mut r = rec::Rec::start(&setup("lagcam_test", 8000)).unwrap();
    assert!(r.missing.is_empty(), "{:?}", r.missing);
    Command::new("sh").args(["-c", "for i in 1 2 3 4 5 6 7 8 9 10; do ls / | cat >/dev/null; dd if=/dev/zero of=/var/tmp/lagcam_t bs=64k count=4 conv=fsync 2>/dev/null; sleep 0.01; done; rm /var/tmp/lagcam_t"]).status().unwrap();
    r.on(false);
    let txt = text::read(&std::fs::read(r.path("trace")).unwrap());
    let bin = r.freeze().decode();
    assert_eq!(txt.bad, 0);
    assert_eq!(bin.lost, 0);
    assert!(txt.raw.len() > 1000, "only {} events", txt.raw.len());
    for cpu in 0..r.cpus as u16 {
        let a: Vec<_> = txt.raw.iter().filter(|e| e.cpu == cpu).collect();
        let b: Vec<_> = bin.raw.iter().filter(|e| e.cpu == cpu).collect();
        assert_eq!(a.len(), b.len(), "cpu {cpu}");
        for (x, y) in a.iter().zip(&b) {
            assert_eq!((x.tid, x.ctx, &x.ev), (y.tid, y.ctx, &y.ev), "at {} / {}", x.t, y.t);
            assert!(x.t.abs_diff(y.t) <= 1000, "{} {}", x.t, y.t);
        }
    }
}

/// A recording that has gone round many times still parses, and says from when it is whole.
#[test]
#[ignore]
fn overwritten_recording_is_consistent() {
    let mut r = rec::Rec::start(&setup("lagcam_test2", 600)).unwrap();
    let t0 = sys::now();
    let h = std::thread::spawn(|| {
        for _ in 0..200_000 {
            std::thread::yield_now();
        }
    });
    let me = std::thread::spawn(|| {
        for _ in 0..3000 {
            std::thread::sleep(std::time::Duration::from_micros(50));
        }
        sys::tid()
    });
    h.join().unwrap();
    let tid = me.join().unwrap();
    let t1 = sys::now();
    let s = r.freeze();
    assert!(s.cut.iter().any(|c| *c), "nothing was overwritten: the test tests nothing");
    let d = s.decode();
    assert!(d.complete_from > t0 && d.complete_from < t1);
    // after a freeze the recording goes on, empty
    std::thread::sleep(std::time::Duration::from_millis(20));
    assert!(!r.freeze().decode().raw.is_empty());
    let from = d.complete_from;
    let t = lagcam_linux::build::build(d.raw, d.names, d.lost);
    // on every processor each switch must start with the thread the last one ended with
    let mut cur = std::collections::HashMap::new();
    let mut n = 0;
    for e in &t.events {
        if let Kind::Switch { cpu, prev, next, .. } = e.kind {
            if let Some(c) = cur.insert(cpu, next) {
                assert_eq!(c, prev, "cpu {cpu} at {}", e.t);
                n += 1;
            }
        }
    }
    assert!(n > 100);
    assert!(t.events.iter().any(|e| e.t > from && matches!(e.kind, Kind::Wake { target, by: Waker::Interrupt } if target == tid)));
}

#[test]
#[ignore]
fn only_one_recorder_and_nothing_left_behind() {
    let r = rec::Rec::start(&setup("lagcam_test3", 600)).unwrap();
    assert!(r.memory_kb() <= 600, "{}", r.memory_kb());
    assert!(rec::Rec::start(&setup("lagcam_test3", 600)).is_err());
    let p = r.path("");
    assert!(p.is_dir());
    drop(r);
    assert!(!p.exists());
}

/// We switch off a costly list of thread names for ourselves only. Somebody else's recording must
/// still get its names, while we run and afterwards. (An earlier version broke this.)
#[test]
#[ignore]
fn recordings_of_others_keep_their_thread_names() {
    let other = std::path::PathBuf::from(rec::ROOT).join("instances/lagcam_test_other");
    let _ = std::fs::remove_dir(&other);
    std::fs::create_dir(&other).unwrap();
    let put = |f: &str, v: &str| std::fs::write(other.join(f), v).unwrap();
    let named = || {
        put("trace", "");
        put("tracing_on", "1");
        std::thread::Builder::new().name("lc_namecheck".into()).spawn(|| std::thread::sleep(std::time::Duration::from_millis(5))).unwrap().join().unwrap();
        put("tracing_on", "0"); // reading makes calls, which would be recorded, for ever
        std::fs::read_to_string(other.join("trace")).unwrap().contains("lc_namecheck-")
    };
    // one single event: the most fragile case
    put("events/raw_syscalls/sys_enter/enable", "1");
    let before = named();
    let r = rec::Rec::start(&setup("lagcam_test4", 600)).unwrap();
    let own = std::fs::read_to_string(r.path("trace_options")).unwrap();
    let during = named();
    drop(r);
    let after = named();
    put("events/enable", "0");
    let again = {
        put("events/raw_syscalls/sys_enter/enable", "1");
        named()
    };
    put("events/enable", "0");
    std::fs::remove_dir(&other).unwrap();
    assert!(own.contains("norecord-cmd"), "{own}");
    assert!(std::fs::read_to_string(std::path::Path::new(rec::ROOT).join("trace_options")).unwrap().contains("\nrecord-cmd"));
    assert_eq!((before, during, after, again), (true, true, true, true));
}
