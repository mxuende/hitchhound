//! Files made by `builder`: every event kind, unusual layouts, damage.
mod builder;
use builder::*;
use lagcam_core::model::*;
use lagcam_etl::{read, read_with, summary, Driver, Error, Known, Recording, DEV_UNKNOWN};

const NTFS: u64 = 0xffff_f800_1000_0000;
/// Both pointer sizes.
const SIZES: [bool; 2] = [true, false];

fn etl(wide: bool) -> Etl {
    Etl { wide, ..Default::default() }
}
fn open(e: &Etl) -> Recording {
    read_with(&e.bytes(), &Known::default()).unwrap()
}
fn kinds(e: &Etl) -> Vec<Kind> {
    open(e).trace.events.iter().map(|e| e.kind).collect()
}
fn offs(e: &Etl) -> Vec<Off> {
    kinds(e).iter().filter_map(|k| if let Kind::Switch { off, .. } = k { Some(*off) } else { None }).collect()
}

#[test]
fn switches_and_their_reasons() {
    use Why::*;
    let cases = [
        (1, 30, Off::Runnable), // quantum end
        (1, 32, Off::Runnable), // preempted
        (3, 31, Off::Runnable), // dispatch interrupt, standby
        (2, 0, Off::Runnable),  // the idle thread
        (7, 6, Off::Runnable),  // woken before it was off
        (5, 33, Off::Runnable), // yielded
        (5, 4, Off::Wait(Sleep)),
        (5, 11, Off::Wait(Sleep)),
        (5, 2, Off::Wait(PageIn)),
        (5, 9, Off::Wait(PageIn)),
        (5, 6, Off::Wait(Object)),
        (5, 15, Off::Wait(Object)),
        (5, 17, Off::Wait(Object)),
        (5, 37, Off::Wait(Object)),
        (5, 0, Off::Wait(Object)), // executive, no disk request in sight
        (4, 22, Off::Wait(Exited)),
        (5, 24, Off::Wait(Unknown)), // processor cap
        (5, 200, Off::Wait(Unknown)),
    ];
    for wide in SIZES {
        let mut e = etl(wide);
        e.buf(3, |b| {
            for (i, c) in cases.iter().enumerate() {
                b.switch(2000 + i as u64 * 10, 100 + i as u32, 101 + i as u32, c.0, c.1);
            }
        });
        let r = open(&e);
        assert_eq!(offs(&e), cases.map(|c| c.2));
        assert_eq!(r.trace.events[1], Event { t: 101_000, kind: Kind::Switch { cpu: 3, prev: 101, next: 102, off: Off::Runnable, next_prio: 9 } });
        assert_eq!((r.trace.cpus, r.trace.lost), (4, 0));
    }
}

#[test]
fn who_woke_whom() {
    let mut e = etl(true);
    e.buf(0, |b| {
        b.ready(2000, 50, 0); // before the first switch: whoever that switch takes off
        b.ready(2001, 51, 1); // from a deferred routine
        b.switch(2010, 7, 8, 5, 6);
        b.ready(2011, 52, 0);
    });
    e.buf(1, |b| {
        b.switch(2005, 0, 20, 2, 0);
        b.ready(2012, 53, 0);
        b.ready(2013, 54, 3);
    });
    e.buf(2, |b| b.ready(2014, 55, 0)); // nothing is known about this processor
    let wakes: Vec<_> = kinds(&e).into_iter().filter_map(|k| if let Kind::Wake { target, by } = k { Some((target, by)) } else { None }).collect();
    let t = Waker::Thread;
    assert_eq!(wakes, [(50, t(7)), (51, Waker::Interrupt), (52, t(8)), (53, t(20)), (54, Waker::Interrupt), (55, Waker::Unknown)]);
}

/// What woke a thread from interrupt context: a routine is recorded when it ends.
#[test]
fn what_in_interrupt_context_woke_a_thread() {
    let woken = |e: &Etl, known: &Known| -> Vec<(Tid, String)> {
        let t = read_with(&e.bytes(), known).unwrap().trace;
        let name = |by| match by {
            Waker::Driver(m) => t.strings[m as usize].clone(),
            by => format!("{by:?}"),
        };
        t.events.iter().filter_map(|e| if let Kind::Wake { target, by } = e.kind { Some((target, name(by))) } else { None }).collect()
    };
    let driver = |base, name: &str| Driver { base, size: 0x1000, name: name.into() };
    let known = Known { drivers: vec![driver(NTFS, "storport.sys"), driver(NTFS + 0x1000, "ntoskrnl.exe")], ..Default::default() };
    let mut e = etl(true);
    e.buf(0, |b| {
        b.switch(1990, 7, 8, 5, 6);
        b.ready(2000, 50, 1);
        b.ready(2001, 60, 0); // by the thread itself
        b.ready(2010, 51, 1);
        b.routine(2012, 67, 2011, NTFS + 0x1001); // an interrupt in between changes nothing
        b.ready(2015, 52, 1);
        b.routine(2020, 68, 2005, NTFS + 1); // covers 51 and 52, not 50
        b.ready(2030, 53, 1);
        b.routine(2040, 69, 2025, NTFS + 1); // the timer of a driver
        b.ready(2050, 54, 1);
        b.routine(2060, 68, 2045, NTFS + 0x1001); // the kernel's own: no idea
        b.ready(2070, 55, 1);
        b.routine(2080, 68, 2065, 0x5000); // nobody knows this address
        b.ready(2090, 56, 1);
        b.switch(2091, 8, 56, 1, 30);
        b.ready(2100, 57, 1); // the recording ends before its cause could be recorded
    });
    // At the same time on another processor.
    e.buf(1, |b| {
        b.ready(2016, 58, 1);
        b.switch(2017, 0, 58, 2, 0);
    });
    let right = [(50, "Timer"), (60, "Thread(8)"), (51, "storport.sys"), (52, "storport.sys"), (58, "Timer"), (53, "Timer"), (54, "Interrupt"), (55, "Interrupt"), (56, "Timer"), (57, "Interrupt")];
    assert_eq!(woken(&e, &known), right.map(|r| (r.0, r.1.to_string())));
    // Something was lost: it may have been the routine.
    e.events_lost = 1;
    let got = woken(&e, &known);
    assert_eq!((got[0].1.as_str(), got[2].1.as_str(), got[8].1.as_str()), ("Interrupt", "storport.sys", "Interrupt"));
    // Routines are not recorded at all.
    let mut e = etl(true);
    e.buf(0, |b| {
        b.ready(2000, 50, 1);
        b.switch(2001, 8, 50, 1, 30);
    });
    assert_eq!(woken(&e, &known), [(50, "Interrupt".to_string())]);
}

#[test]
fn disk_requests() {
    for wide in SIZES {
        let mut e = etl(wide);
        e.buf(0, |b| {
            b.io_init(2000, 0, 0xa0, 11);
            b.io_init(2010, 1, 0xb0, 12);
            b.io_done(2100, 0, 1, 65536, 0, 0xa0, 100, 11);
            b.io_init(2200, 0, 0xa0, 13); // the same address for another request
            b.io_done(2210, 1, 0, 512, 0, 0xb0, 200, 12);
            b.io_init(2220, 5, 0xc0, 14);
            b.io_done(2300, 5, 0, 0, 0, 0xc0, 80, 14);
            b.io_done(2400, 0, 2, 4096, 0, 0xd0, 350, 15); // its start was not recorded
        });
        let t = open(&e).trace;
        let start = |id, tid, dev, bytes, write| Kind::IoStart { id, tid, dev, bytes, write, file: None };
        let got: Vec<_> = t.events.iter().map(|e| (e.t / 100 + 1000, e.kind)).collect();
        assert_eq!(
            got,
            [
                (2000, start(1, 11, 1, 65536, false)),
                (2010, start(2, 12, 0, 512, true)),
                (2050, start(5, 15, 2, 4096, false)),
                (2100, Kind::IoDone { id: 1, dev: 1 }),
                (2200, start(3, 13, DEV_UNKNOWN, 0, false)), // never finished
                (2210, Kind::IoDone { id: 2, dev: 0 }),
                (2220, start(4, 14, 0, 0, true)),
                (2300, Kind::IoDone { id: 4, dev: 0 }),
                (2400, Kind::IoDone { id: 5, dev: 2 }),
            ]
        );
    }
}

/// "Executive" is how drivers and file systems wait, for the disk or for anything else.
#[test]
fn executive_waits_are_disk_waits_only_with_a_request() {
    let mut e = etl(true);
    e.buf(0, |b| {
        b.io_init(2000, 0, 0xa0, 5);
        b.switch(2001, 5, 0, 5, 0); // waits for its own request
        b.io_done(2500, 0, 0, 4096, 0, 0xa0, 500, 5);
        b.ready(2501, 5, 1);
        b.switch(2510, 0, 5, 2, 0);
        b.switch(2600, 5, 0, 5, 0); // no request: some other wait
        b.ready(2700, 5, 0);
        b.switch(2710, 0, 5, 2, 0);
        b.io_init(2720, 1, 0xb0, 5);
        b.switch(2721, 5, 0, 5, 0); // still waiting when the recording ends
    });
    let (io, idle, other) = (Off::Wait(Why::Io), Off::Runnable, Off::Wait(Why::Object));
    assert_eq!(offs(&e), [io, idle, other, idle, io]);
}

#[test]
fn file_names() {
    for wide in SIZES {
        let mut e = etl(wide);
        e.buf(0, |b| {
            b.io_init(2000, 0, 1, 5);
            b.io_done(2001, 0, 0, 1, 0xf1, 1, 1, 5); // named by the list at the end
            b.io_init(2002, 0, 2, 5);
            b.io_done(2003, 0, 0, 2, 0xf2, 2, 1, 5); // named when that file goes away
            b.file(2004, 35, 0xf2, r"\old.txt");
            b.file(2005, 32, 0xf2, r"\new.txt"); // the same key for another file
            b.io_init(2006, 1, 3, 5);
            b.io_done(2007, 1, 0, 3, 0xf2, 3, 1, 5);
            b.hard_fault(2500, 2010, 0xf1, 6);
            b.io_init(2600, 0, 4, 5);
            b.io_done(2601, 0, 0, 4, 0xf3, 4, 1, 5); // nobody ever says
            b.io_init(2602, 0, 5, 5);
            b.io_done(2603, 0, 0, 5, 0xf4, 5, 1, 5);
            b.file(2604, 32, 0xf4, r"\later.txt"); // a later file with that key is not it
            // The path a program opened, keyed by the opened object.
            let d = b.p().ptr(0xee).ptr(0xf5).u32(9).u32(0).u32(0).u32(0).text(r"\opened.txt");
            b.perf(2605, 0x0440, 3, d);
            b.hard_fault(2700, 2650, 0xf5, 6);
        });
        e.buf(0, |b| b.file(3000, 36, 0xf1, r"\Device\Disk\größe.dll"));
        let t = open(&e).trace;
        let name = |f: Option<Str>| f.map(|f| t.strings[f as usize].as_str());
        let mut io = vec![];
        let mut faults = vec![];
        for e in &t.events {
            match e.kind {
                Kind::IoStart { bytes, file, .. } => io.push((bytes, name(file))),
                Kind::HardFault { tid, took, file } => faults.push((tid, took, name(file))),
                _ => {}
            }
        }
        assert_eq!(io, [(1, Some(r"\Device\Disk\größe.dll")), (2, Some(r"\old.txt")), (3, Some(r"\new.txt")), (4, None), (5, None)]);
        assert_eq!(faults, [(6, 49_000, Some(r"\Device\Disk\größe.dll")), (6, 5_000, Some(r"\opened.txt"))]);
    }
}

#[test]
fn drivers() {
    let mut e = etl(true);
    e.buf(1, |b| {
        b.routine(2100, 68, 2000, NTFS + 0x500);
        b.routine(2200, 67, 2190, NTFS + 0x1000); // just past the end of ntfs.sys
        b.routine(2300, 50, 2290, NTFS + 0x10_0000);
        b.routine(2400, 66, 2390, NTFS + 0x20_0000);
        b.routine(2500, 69, 2490, 0x1000);
        b.image(9000, 0x1404, 0, NTFS, 0x1000, r"\SystemRoot\System32\drivers\ntfs.sys");
        b.image(9000, 0x1404, 4000, 0x1000, 0x1000, r"\Windows\user.dll"); // not a driver
    });
    // The rest is known from elsewhere; the last one without its size.
    let driver = |base, size, name: &str| Driver { base, size, name: name.into() };
    let known = Known { drivers: vec![driver(NTFS + 0x20_0000, 0, "last.sys"), driver(NTFS + 0x10_0000, 0x10, "net.sys"), driver(NTFS, 0x9999, "wrong.sys")], ..Default::default() };
    let t = read_with(&e.bytes(), &known).unwrap().trace;
    let got: Vec<_> = t.events.iter().map(|e| if let Kind::Driver { cpu, took, module } = e.kind { (cpu, took, t.strings[module as usize].as_str()) } else { panic!() }).collect();
    assert_eq!(got, [(1, 10_000, "ntfs.sys"), (1, 1000, ""), (1, 1000, "net.sys"), (1, 1000, "last.sys"), (1, 1000, "")]);
}

#[test]
fn programs_and_threads() {
    for wide in SIZES {
        let mut e = etl(wide);
        e.buf(0, |b| {
            b.process(2000, 3, 40, 4, "editor.exe", r#""C:\Program Files\Ed\editor.exe" /x"#);
            b.process(2001, 3, 41, 40, "a_very_long_pr", r"C:\x\a_very_long_program_name.exe -q");
            b.process(2002, 3, 42, 40, "other.exe", "cmd line that names no program");
            b.image(2003, 0x030a, 42, 0x40_0000, 0x1000, r"\Device\HarddiskVolume3\x\Other.exe");
            b.thread(2004, 3, 40, 400, "render");
            b.thread(2005, 1, 41, 401, "");
            b.thread(2006, 2, 41, 402, ""); // known only from its end
            let d = b.p().u32(41).u32(401).text("audio");
            b.system(2007, 0x0548, 2, 1, true, d);
            b.process(2008, 2, 41, 40, "a_very_long_pr", ""); // ends, and its number is used again
            b.process(2009, 1, 41, 1, "fresh.exe", "fresh.exe");
            b.thread(2010, 1, 41, 402, "");
        });
        let known = Known {
            processes: vec![
                (40, Process { name: "WRONG.exe".into(), path: Some("wrong".into()), parent: 9 }),
                (41, Process { name: "fresh.exe".into(), path: Some(r"C:\fresh.exe".into()), parent: 1 }),
                (99, Process { name: "known.exe".into(), path: None, parent: 1 }),
            ],
            threads: vec![(400, 99), (990, 99)],
            drivers: vec![],
        };
        let t = read_with(&e.bytes(), &known).unwrap().trace;
        let p = |pid: Pid| {
            let p = &t.processes[&pid];
            (p.name.as_str(), p.path.as_deref(), p.parent)
        };
        assert_eq!(p(40), ("editor.exe", Some(r"C:\Program Files\Ed\editor.exe"), 4));
        assert_eq!(p(41), ("fresh.exe", Some(r"C:\fresh.exe"), 1));
        assert_eq!(p(42), ("Other.exe", Some(r"\Device\HarddiskVolume3\x\Other.exe"), 40));
        assert_eq!(p(99), ("known.exe", None, 1));
        let th = |tid: Tid| (t.threads[&tid].pid, t.threads[&tid].name.as_str());
        assert_eq!([th(400), th(401), th(402), th(990)], [(40, "render"), (41, "audio"), (41, ""), (99, "")]);
        assert_eq!(t.lost, 0);
    }
}

#[test]
fn long_name_from_the_command_line() {
    let mut e = etl(true);
    e.buf(0, |b| b.process(2001, 3, 41, 40, "a_very_long_pr", r"C:\x\a_very_long_program_name.exe -q"));
    let p = &open(&e).trace.processes[&41];
    assert_eq!((p.name.as_str(), p.path.as_deref()), ("a_very_long_program_name.exe", Some(r"C:\x\a_very_long_program_name.exe")));
}

/// Buffers lie in the file in any order, overlap, repeat, and are partly filled.
#[test]
fn buffers_in_any_order() {
    let mut e = etl(true);
    e.buf(0, |b| b.switch(5000, 3, 4, 5, 6));
    e.buf(1, |b| {
        b.switch(1500, 0, 11, 2, 0);
        b.switch(5100, 11, 12, 5, 6);
    });
    e.buf(0, |b| {
        b.switch(2000, 1, 2, 5, 6);
        b.switch(3000, 2, 3, 5, 6);
    });
    e.buf(5, |_| {}); // never used
    let order = |e: &Etl| -> Vec<(Ns, u16, Tid)> { open(e).trace.events.iter().map(|e| if let Kind::Switch { cpu, next, .. } = e.kind { (e.t / 100 + 1000, cpu, next) } else { panic!() }).collect() };
    let right = [(1500, 1, 11), (2000, 0, 2), (3000, 0, 3), (5000, 0, 4), (5100, 1, 12)];
    assert_eq!(order(&e), right);
    // An earlier copy of the last buffer, written before its second event.
    let mut copy = Buf { cpu: 0, seq: 3, wide: true, flags: 0x20, used: None, events: vec![] };
    copy.switch(2000, 1, 2, 5, 6);
    e.bufs.insert(0, copy);
    assert_eq!(order(&e), right);
    assert_eq!(open(&e).trace.lost, 0);
}

/// What a buffer that was still in use can look like when the ring is written out.
#[test]
fn leftovers_of_earlier_use() {
    let mut e = etl(true);
    e.buf(0, |b| {
        b.switch(50_000_000, 1, 2, 5, 6);
        b.switch(3_000, 8, 9, 5, 6); // space was taken, the old content is still there
        b.switch(50_000_100, 2, 3, 5, 6);
    });
    // Behind the end lies an old event: the end must be respected.
    let b = e.buf(1, |b| {
        b.switch(50_000_050, 5, 6, 5, 6);
        b.switch(50_000_060, 77, 78, 5, 6);
    });
    b.used = Some(72 + 40);
    // No end given at all: read as far as there are events.
    e.buf(2, |b| b.switch(50_000_070, 5, 6, 5, 6)).used = Some(0);
    let t = open(&e).trace;
    let nexts: Vec<_> = t.events.iter().map(|e| if let Kind::Switch { next, .. } = e.kind { next } else { 0 }).collect();
    assert_eq!(nexts, [2, 6, 6, 3]);
    assert_eq!(t.lost, 1);
}

#[test]
fn every_kind_of_header() {
    // CSwitch belongs to the thread group {3d6fa8d1-fe05-11d0-9dda-00c04fd7ba7c}, opcode 36.
    let thread = [0xd1, 0xa8, 0x6f, 0x3d, 0x05, 0xfe, 0xd0, 0x11, 0x9d, 0xda, 0, 0xc0, 0x4f, 0xd7, 0xba, 0x7c];
    let other = [7; 16];
    for wide in SIZES {
        let mut e = etl(wide);
        e.buf(0, |b| {
            let d = |b: &Buf, next: u32| b.p().u32(next).u32(next - 1).raw(&[9, 8, 0, 0, 6, 1, 5, 0]).u32(3).u32(0);
            b.message(13);
            b.perf(2000, 0x0524, 4, d(b, 2));
            b.system(2010, 0x0524, 4, 0, false, d(b, 3));
            b.system(2020, 0x0524, 4, 0, true, d(b, 4));
            b.full(2030, thread, 36, 2, 0, false, d(b, 5));
            b.full(2031, other, 36, 2, 0, false, d(b, 50));
            b.full(2032, thread, 36, 2, 0, true, d(b, 51)); // instance: no name in it
            b.new_style(2040, thread, 0, 36, 2, true, d(b, 6));
            b.new_style(2041, thread, 36, 0, 2, false, d(b, 52)); // number 36 of something else
            b.new_style(2042, other, 9, 0, 2, false, b.p().raw(&[1; 5]));
        });
        let nexts: Vec<_> = kinds(&e).iter().map(|k| if let Kind::Switch { next, .. } = k { *next } else { 0 }).collect();
        assert_eq!(nexts, [2, 3, 4, 5, 6]);
        let s = summary(&e.bytes()).unwrap();
        assert_eq!(s.counts.iter().map(|c| c.count).sum::<u64>(), 11);
        let c = s.counts.iter().find(|c| c.event == "Thread/CSwitch").unwrap();
        assert_eq!((c.count, c.bytes, c.provider.as_str()), (5, 120, "Windows Kernel"));
        assert!(s.counts.iter().any(|c| c.provider == "07070707-0707-0707-0707-070707070707" && c.event == "9"));
        assert_eq!(s.damaged, 0);
    }
}

#[test]
fn packed_buffers() {
    let mut e = etl(true);
    e.buf(1, |b| (0..60).for_each(|i| b.switch(3000 + i, i as u32, i as u32 + 1, 5, 6))).flags = 0x60;
    e.buf(0, |b| (0..60).for_each(|i| b.switch(2000 + i, i as u32, i as u32 + 1, 5, 6))).flags = 0x60;
    let r = open(&e);
    assert_eq!((r.trace.events.len(), r.trace.lost), (120, 0));
    assert_eq!(r.trace.events[0].t, 100_000);
    assert_eq!(summary(&e.bytes()).unwrap().packed_buffers, 2);
}

#[test]
fn clocks() {
    for (clock, freq, second) in [(1, 10_000_000, 10_000_000), (1, 2_337_949, 2_337_949), (2, 5, 10_000_000), (3, 5, 3_000_000_000u64)] {
        let mut e = Etl { clock, freq, header_time: 1 << 40, ..Default::default() };
        e.buf(0, |b| b.switch((1 << 40) + 5 * second + second / 2, 1, 2, 5, 6));
        let r = open(&e);
        assert!(r.trace.events[0].t.abs_diff(5_500_000_000) < 1000, "{}", r.trace.events[0].t);
        assert_eq!((r.qpc_freq, r.qpc_zero), (second, 1 << 40));
        assert_eq!((r.ns(5), r.ns((1 << 40) + second)), (0, 1_000_000_000));
        r.ns(u64::MAX);
    }
    // The header may carry the time of saving instead of the start: nothing may become negative.
    let mut e = Etl { header_time: 9000, ..Default::default() };
    e.buf(0, |b| b.switch(4000, 1, 2, 5, 6));
    e.buf(0, |b| b.switch(8000, 2, 3, 5, 6));
    let r = open(&e);
    assert_eq!((r.qpc_zero, r.trace.events[0].t, r.trace.events[1].t), (4000, 0, 400_000));
}

#[test]
fn lost_events() {
    let mut e = Etl { events_lost: 7, buffers_lost: 2, ..Default::default() };
    e.buf(0, |b| b.switch(2000, 1, 2, 5, 6));
    assert_eq!(open(&e).trace.lost, 9);
    // The header says nothing, a buffer does.
    (e.events_lost, e.buffers_lost) = (0, 0);
    e.bufs[0].flags |= 2;
    assert_eq!(open(&e).trace.lost, 1);
}

fn big(packed: bool) -> Vec<u8> {
    let mut e = etl(true);
    for n in 0..12u64 {
        let b = e.buf((n % 4) as u16, |b| {
            let t = 2000 + n * 1000;
            b.process(t, 3, 40, 4, "editor.exe", r"C:\editor.exe");
            b.thread(t + 1, 3, 40, 400, "render");
            b.image(t + 2, 0x1403, 0, NTFS, 0x1000, r"\ntfs.sys");
            for i in 0..20 {
                b.switch(t + i * 10, i as u32, i as u32 + 1, 5, 0);
                b.ready(t + i * 10 + 1, i as u32, 0);
                b.io_init(t + i * 10 + 2, 0, i, i as u32);
                b.io_done(t + i * 10 + 3, 0, 0, 4096, 0xf0 + i, i, 1, i as u32);
                b.file(t + i * 10 + 4, 36, 0xf0 + i, r"\file.txt");
                b.routine(t + i * 10 + 5, 68, t, NTFS + i);
            }
        });
        b.flags |= if packed { 0x40 } else { 0 };
        b.used = None;
    }
    e.size = 8192;
    e.bytes()
}

#[test]
fn damage_in_the_middle_costs_only_the_damaged_part() {
    for packed in [false, true] {
        let whole = big(packed);
        let all = read(&whole).unwrap();
        assert_eq!((all.events.len(), all.lost), (12 * 100, 0));
        // Find the header of the seventh buffer and break it.
        let mut at = 0;
        for _ in 0..7 {
            at += u32::from_le_bytes(whole[at..at + 4].try_into().unwrap()) as usize;
        }
        let mut bad = whole.clone();
        bad[at..at + 4].fill(0xee);
        let t = read(&bad).unwrap();
        assert_eq!(t.events.len(), 11 * 100, "packed {packed}");
        assert!(t.lost > 0);
        if !packed {
            // The first event of the same buffer, or later ones: only what was hit is gone.
            // Zeros are also what taken but not yet filled space looks like.
            for (from, fill) in [(at + 72, 0), (at + 72, 0x55), (at + 1000, 0), (at + 1000, 0x55)] {
                let mut bad = whole.clone();
                bad[from..from + 48].fill(fill);
                let t = read(&bad).unwrap();
                assert!((12 * 100 - 5..=12 * 100).contains(&t.events.len()) && t.lost > 0, "{} events, {} lost", t.events.len(), t.lost);
            }
        }
    }
}

#[test]
fn cut_off_anywhere() {
    for packed in [false, true] {
        let whole = big(packed);
        let mut last = 0;
        for len in (0..whole.len()).step_by(37) {
            let n = read(&whole[..len]).map_or(0, |t| t.events.len());
            assert!(n >= last, "{n} events in {len} bytes, {last} before");
            last = n;
        }
        assert!(last >= 1190);
    }
}

#[test]
fn not_a_recording() {
    for b in [&b""[..], b"MZ", &[0; 5000], &[0xff; 5000], b"This is plain text and certainly no recording, however long it may be, it goes on and on."] {
        assert_eq!(read(b).err(), Some(Error::NotEtl));
        assert!(summary(b).is_err());
    }
}

/// Flip, overwrite, cut and repeat bytes at random: no panic, and never more out than the
/// input can hold.
#[test]
fn random_damage() {
    let mut x = 0x9e37_79b9_7f4a_7c15u64;
    let mut rnd = move |n: usize| {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        (x >> 11) as usize % n
    };
    let rounds: usize = std::env::var("LAGCAM_ETL_ROUNDS").ok().and_then(|r| r.parse().ok()).unwrap_or(1000);
    let files = [big(false), big(true)];
    let mut readable = 0;
    for round in 0..rounds {
        let mut b = files[round % 2].clone();
        for _ in 0..1 + rnd(12) {
            let at = rnd(b.len());
            match rnd(6) {
                0 => b[at] ^= 1 << rnd(8),
                1 => b[at] = [0, 0xff, 0x7f, 0x80][rnd(4)],
                2 => {
                    let v = [0u32, u32::MAX, 0x7fff_ffff, 72, 71, 0x0100_0000, 0xc011_0002][rnd(7)].to_le_bytes();
                    let at = at & !3;
                    b[at..].iter_mut().zip(v).for_each(|(b, v)| *b = v);
                }
                3 => b.truncate(at.max(100)),
                4 => {
                    let (from, n) = (rnd(b.len()), rnd(300));
                    let part: Vec<u8> = b[from..].iter().take(n).copied().collect();
                    b[at..].iter_mut().zip(part).for_each(|(b, v)| *b = v);
                }
                // Headers are where damage hurts most.
                _ => b[at % 8192 / 100] = rnd(256) as u8,
            }
        }
        let _ = summary(&b);
        if let Ok(t) = read(&b) {
            readable += 1;
            // The smallest event takes 16 bytes and becomes at most two; packed data can be 32 times larger.
            let most = b.len() * 32 / 8;
            assert!(t.events.len() < most && t.strings.len() <= most && t.threads.len() <= most);
            assert!(t.events.windows(2).all(|w| w[0].t <= w[1].t));
        }
    }
    eprintln!("{rounds} damaged files, {readable} still readable");
    assert!(readable > rounds / 2);
}

/// A full ring of 32 MB that holds nothing but switches, wake-ups and driver routines, the
/// densest case there is. Run alone, with nothing else going on:
/// cargo test --release -p lagcam-etl --test synthetic -- --ignored --nocapture full_ring
#[test]
#[ignore = "a measurement"]
fn full_ring() {
    let mut e = Etl { size: 128 << 10, cpus: 8, ..Default::default() };
    for n in 0..256u64 {
        // Eight processors at a time, stored in reverse.
        let start = 2000 + (255 - n) / 8 * 100_000;
        e.buf((n % 8) as u16, |b| {
            for i in 0..1360 {
                let (t, tid) = (start + i * 70, (n % 8 * 1000 + i % 100) as u32);
                b.ready(t, tid + 1, (i % 4 == 0) as u8);
                if i % 4 == 0 {
                    b.routine(t + 5, 68, t - 1, NTFS + i);
                }
                b.switch(t + 10, tid, tid + 1, 5, 6);
                b.ready(t + 20, tid, 0);
            }
        });
    }
    let bytes = e.bytes();
    drop(e);
    let peak = || std::fs::read_to_string("/proc/self/status").ok().and_then(|s| s.lines().find_map(|l| l.strip_prefix("VmHWM:")?.trim().strip_suffix(" kB")?.trim().parse::<f64>().ok())).unwrap_or(0.0) / 1024.0;
    let _ = std::fs::write("/proc/self/clear_refs", "5"); // forget the peak of making the file
    let before = peak();
    let start = std::time::Instant::now();
    let t = read(&bytes).unwrap();
    let took = start.elapsed();
    println!("{:.1} MB, {} events, read in {took:?}; memory before {before:.0} MB, at most {:.0} MB", bytes.len() as f64 / 1048576.0, t.events.len(), peak());
    assert_eq!(t.lost, 0);
    assert!(took.as_millis() < 500);
}
