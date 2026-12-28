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
        (5, 13, Off::Wait(Window)),
        (5, 14, Off::Wait(Object)),
        (5, 15, Off::Wait(Queue)),
        (5, 16, Off::Wait(Queue)),
        (5, 17, Off::Wait(Reply)),
        (5, 37, Off::Wait(Object)),
        (5, 0, Off::Wait(Object)), // executive, no disk request in sight
        (4, 22, Off::Wait(Exited)),
        (5, 27, Off::Wait(Lock)),
        (5, 28, Off::Wait(Lock)),
        (5, 34, Off::Wait(Lock)),
        (5, 29, Off::Wait(Object)), // the next three were never seen on real Windows
        (5, 24, Off::Wait(Unknown)),
        (5, 1, Off::Wait(Unknown)),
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

/// Every wait of a thread and what ended it, in words.
fn waits(e: &Etl, known: &Known) -> Vec<(Tid, String)> {
    let t = read_with(&e.bytes(), known).unwrap().trace;
    let mut off = std::collections::HashMap::new();
    let mut out = vec![];
    for e in &t.events {
        match e.kind {
            Kind::Switch { prev, off: Off::Wait(w), .. } => drop(off.insert(prev, w)),
            Kind::Wake { target, by } => {
                let by = match by {
                    Waker::Driver(m) => t.strings[m as usize].clone(),
                    by => format!("{by:?}"),
                };
                out.push((target, off.remove(&target).map_or(by.clone(), |w| format!("{w:?} {by}"))));
            }
            _ => {}
        }
    }
    out
}
fn check(got: Vec<(Tid, String)>, right: &[(Tid, &str)]) {
    let got: Vec<_> = got.iter().map(|g| (g.0, g.1.as_str())).collect();
    assert_eq!(got, right);
}
fn machine() -> Known {
    let driver = |base, name: &str| Driver { base, size: 0x1000, name: name.into() };
    Known {
        drivers: vec![driver(NTFS, "storport.sys"), driver(NTFS + 0x1000, "ntoskrnl.exe"), driver(NTFS + 0x2000, "vmbus.sys")],
        // Threads 50 to 69 belong to program 5, 70 to 79 to program 7, 80 and up to the system.
        threads: (50..70).map(|t| (t, 5)).chain((70..80).map(|t| (t, 7))).chain((80..90).map(|t| (t, 4))).collect(),
        ..Default::default()
    }
}

/// A routine is recorded when it ends, so after the threads it has woken.
#[test]
fn woken_by_a_routine() {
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
        b.routine(2040, 69, 2025, NTFS + 1); // by the timer of a driver
        b.ready(2050, 54, 1);
        b.routine(2060, 68, 2045, NTFS + 0x1001); // the kernel's own: could be anything
        b.ready(2062, 59, 1);
        b.routine(2063, 69, 2061, NTFS + 0x1001); // the kernel's own, by a timer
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
    let (disk, dunno) = ("storport.sys", "Interrupt");
    // Where nothing shows the cause, nothing is claimed.
    check(waits(&e, &machine()), &[(50, dunno), (60, "Thread(8)"), (51, disk), (52, disk), (58, dunno), (53, disk), (54, dunno), (59, "Timer"), (55, dunno), (56, dunno), (57, dunno)]);
}

/// The clock is named only when the timer that ran out was recorded.
#[test]
fn woken_by_the_clock() {
    let mut e = etl(true);
    e.buf(0, |b| {
        b.switch(1990, 0, 50, 2, 0);
        b.limit(1991, 0xaaa0);
        b.switch(1992, 50, 51, 5, 6); // waits with a time limit
        b.limit(1993, 0xbbb0);
        b.switch(1994, 51, 52, 5, 4); // sleeps
        b.switch(1995, 52, 53, 5, 6); // waits for a timer object
        b.switch(1996, 53, 54, 5, 6); // waits for whatever
        b.limit(1997, 0xddd0);
        b.switch(1997, 54, 55, 5, 15); // a worker who goes home if there is no job for a while
        b.limit(1998, 0xeee0);
        b.switch(1998, 55, 56, 5, 17); // asked somebody, but not for ever
        b.limit(1999, 0xfff0);
        b.switch(1999, 56, 0, 5, 13); // asked another window, but not for ever
        b.timers(2000);
        b.expired(2001, 0xaaa0);
        b.expired(2002, 0xbbb0);
        b.expired2(2003, 0xccc0);
        b.expired(2003, 0xddd0);
        b.expired(2003, 0xeee0);
        b.expired(2003, 0xfff0);
        b.ready(2004, 56, 1);
        b.ready(2004, 54, 1);
        b.ready(2004, 55, 1);
        b.ready(2004, 51, 1);
        b.ready(2005, 50, 1);
        b.ready(2006, 52, 1);
        b.switch(2010, 0, 50, 2, 0);
        b.ready(2020, 53, 1); // the timers above have nothing to do with this one
        b.switch(2021, 50, 0, 5, 6);
    });
    check(waits(&e, &machine()), &[(56, "Window Timer"), (54, "Queue Timer"), (55, "Reply Timer"), (51, "Sleep Timer"), (50, "Object Timer"), (52, "Sleep Timer"), (53, "Object Interrupt")]);
}

/// One millisecond in ticks of the test clock.
const MS: u64 = 10_000;

/// `rounds`: how long each wait takes. All but the last end with the thread's own timer; the last
/// is ended by thread 60. Between the waits the thread runs for `run` ticks.
fn asks_again(rounds: &[u64], run: u64, last_by_timer: bool) -> Vec<(Tid, String)> {
    asks_again_for(6, rounds, run, last_by_timer)
}
fn asks_again_for(reason: u8, rounds: &[u64], run: u64, last_by_timer: bool) -> Vec<(Tid, String)> {
    let mut e = etl(true);
    e.buf(0, |b| {
        let mut t = 2000;
        b.switch(t, 0, 50, 2, 0);
        for (i, wait) in rounds.iter().enumerate() {
            b.limit(t + run - 1, 0xaaa0);
            b.switch(t + run, 50, 60, 5, reason);
            t += run + wait * MS;
            if i + 1 < rounds.len() || last_by_timer {
                b.timers(t - 2);
                b.expired(t - 1, 0xaaa0);
                b.ready(t, 50, 1);
            } else {
                b.ready(t, 50, 0);
            }
            t += 100;
            b.switch(t, 60, 50, 5, 6);
        }
    });
    waits(&e, &machine())
}

/// `recv` first waits for one tick of the clock and then as long as it takes.
#[test]
fn a_wait_in_two_slices_is_one_wait() {
    let (clock, other) = ("Object Timer", "Object Thread(60)");
    let by = |v: Vec<(Tid, String)>| v.into_iter().map(|x| x.1).collect::<Vec<_>>();
    assert_eq!(by(asks_again(&[15, 300], 100, false)), [other, other]);
    assert_eq!(by(asks_again_for(17, &[15, 300], 100, false)), ["Reply Thread(60)"; 2]);
    assert_eq!(by(asks_again_for(15, &[15, 300], 100, false)), ["Queue Thread(60)"; 2]);
    // A real time limit stays one.
    assert_eq!(by(asks_again(&[15, 300], 100, true)), [clock, clock]);
    // It did something in between.
    assert_eq!(by(asks_again(&[15, 300], 2000, false)), [clock, other]);
    // Too long for a first slice.
    assert_eq!(by(asks_again(&[40, 300], 100, false)), [clock, other]);
    // A program that asks again and again: the rounds before the last were its own choice.
    assert_eq!(by(asks_again(&[15, 15, 15, 15, 15], 100, false)), [clock, clock, clock, clock, other]);
}

/// Somebody else's timer ran out just before the network's answer came.
#[test]
fn network_and_disk_beside_a_timer() {
    let mut e = etl(true);
    e.buf(0, |b| {
        b.switch(1990, 0, 50, 2, 0);
        b.limit(1991, 0xaaa0);
        b.switch(1992, 50, 51, 5, 6);
        b.io_init(1993, 0, 0xd0, 51);
        b.switch(1994, 51, 0, 5, 15); // for its own disk request, at a completion port
        b.timers(2000);
        b.expired(2001, 0x9990);
        b.raised(2005, 50, 1, 2);
        b.received(2007, false, 5);
        b.routine(2010, 68, 2003, NTFS + 0x2001); // carries network and disk
        b.io_done(2021, 0, 0, 4096, 0, 0xd0, 28, 51);
        b.ready(2022, 51, 1);
        b.routine(2024, 68, 2020, NTFS + 0x2001);
    });
    check(waits(&e, &machine()), &[(50, "Object Network"), (51, "Io disk.sys")]);
}

/// Data arrives without end while another thread of the same program only sleeps. Measured on real Windows: 23 of 1125 such
/// sleeps ended within 0.1 ms after data, in the same routine. An answer raises the priority by two, a timer by none.
#[test]
fn data_that_arrives_does_not_end_a_sleep() {
    let far: (&[u8], &[u8]) = (&[93, 184, 215, 14], &[10, 0, 0, 5]);
    let one = |raised: u8, hook: u16, (from, to): (&[u8], &[u8])| {
        let mut e = etl(true);
        e.buf(0, |b| {
            b.switch(1990, 0, 50, 2, 0);
            b.switch(1992, 50, 0, 5, 6);
            b.arrived(2003, hook, 5, from, to);
            b.raised(2005, 50, 1, raised);
            b.arrived(2007, hook, 5, from, to);
            b.routine(2010, 68, 2002, NTFS + 0x2001);
        });
        let mut w = waits(&e, &machine());
        assert_eq!(w.len(), 1);
        w.remove(0).1
    };
    let network = "Object Network";
    assert_eq!(one(2, 0x060b, far), network);
    assert_eq!(one(2, 0x060c, far), network); // the other computer has accepted a connection
    for raised in [0, 1, 3] {
        assert_ne!(one(raised, 0x060b, far), network);
    }
    // From this computer to itself.
    assert_ne!(one(2, 0x060b, (&[127, 0, 0, 1], &[127, 0, 0, 1])), network);
    assert_ne!(one(2, 0x060b, (&[127, 0, 0, 1], &[127, 0, 0, 2])), network);
    assert_ne!(one(2, 0x060b, (far.1, far.1)), network);
    let mut there = [0x20u8; 16];
    assert_ne!(one(2, 0x061b, (&there, &there)), network);
    there[15] = 1;
    assert_eq!(one(2, 0x061b, (&there, &[0x20; 16])), network);
    assert_eq!(one(2, 0x061c, (&there, &[0x20; 16])), network);
}

/// Two threads of the system wait for free pages all the time, on a healthy computer too. A program does only when memory is short.
#[test]
fn free_pages() {
    let mut e = etl(true);
    e.buf(0, |b| {
        b.switch(2000, 50, 80, 5, 8);
        b.switch(2010, 80, 999, 5, 8);
        b.switch(2020, 999, 0, 5, 8); // nobody knows whose that is
    });
    let r = read_with(&e.bytes(), &machine()).unwrap();
    let off: Vec<Off> = r.trace.events.iter().filter_map(|e| if let Kind::Switch { off, .. } = e.kind { Some(off) } else { None }).collect();
    assert_eq!(off, [Off::Wait(Why::NoMemory), Off::Wait(Why::Unknown), Off::Wait(Why::Unknown)]);
}

#[test]
fn network_data_through_a_system_thread() {
    let mut e = etl(true);
    e.buf(0, |b| {
        b.switch(1990, 0, 50, 2, 0);
        b.switch(1991, 50, 60, 5, 6);
        b.switch(1992, 60, 80, 5, 6); // 80 belongs to the system
        b.received(2000, true, 5);
        b.raised(2002, 50, 0, 2);
        b.received(2010, true, 7);
        b.raised(2012, 60, 0, 2); // that was for another program
        b.switch(2013, 80, 70, 5, 15);
        b.switch(2014, 70, 71, 5, 6);
        b.received(2020, false, 7);
        b.raised(2021, 70, 0, 2); // sent and received on this computer: thread 71 did it
    });
    check(waits(&e, &machine()), &[(50, "Object Network"), (60, "Object Thread(80)"), (70, "Object Thread(71)")]);
}

/// The kernel gives reading from a pipe the reason of a sleep.
#[test]
fn a_sleep_that_somebody_ended_was_none() {
    let mut e = etl(true);
    e.buf(0, |b| {
        b.switch(1990, 0, 50, 2, 0);
        b.switch(1991, 50, 60, 5, 4);
        b.switch(1992, 60, 70, 5, 4);
        b.ready(2000, 50, 0);
        b.switch(2001, 70, 0, 5, 6);
        b.ready(2005, 60, 1);
        b.routine(2010, 68, 2003, NTFS + 1);
    });
    check(waits(&e, &machine()), &[(50, "Object Thread(70)"), (60, "Object storport.sys")]);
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
fn which_files_are_swapped_to() {
    let mut e = etl(true);
    e.buf(0, |b| {
        b.file(2000, 32, 0xf1, r"\Device\HarddiskVolume3\PageFile.sys"); // at the first use
        b.file(2001, 36, 0xf2, r"\Device\HarddiskVolume4\swapfile.sys"); // from the list at the end
        b.file(2002, 36, 0xf3, r"\Device\HarddiskVolume3\old\pagefile.sys");
        b.file(2003, 36, 0xf4, r"\Device\HarddiskVolume3\mypagefile.sys");
        b.file(2004, 0, 0xf5, r"\Device\HarddiskVolume5\pagefile.sys");
        b.file(2005, 35, 0xf5, r"\Device\HarddiskVolume5\pagefile.sys"); // closed
        b.file(2006, 36, 0xf6, r"\Device\HarddiskVolume6\pagefile.sys");
        b.file(2007, 32, 0xf6, r"\Device\HarddiskVolume6\new.txt"); // the key belongs to another one now
        b.file(2008, 36, 0xf1, r"\Device\HarddiskVolume3\PageFile.sys"); // told twice
    });
    let mut all = lagcam_etl::swap_files(&e.bytes());
    all.sort();
    assert_eq!(all, [(0xf1, r"\Device\HarddiskVolume3\PageFile.sys".to_string()), (0xf2, r"\Device\HarddiskVolume4\swapfile.sys".to_string())]);
    assert_eq!(lagcam_etl::swap_files(b"no recording"), []);
}

/// The recording has no names, but somebody has asked before which file is the swap file.
#[test]
fn files_known_before() {
    let swap = r"\Device\HarddiskVolume3\pagefile.sys";
    let known = Known { files: vec![(0xf1, swap.into())], ..Default::default() };
    let faults = |e: &Etl| {
        let t = read_with(&e.bytes(), &known).unwrap().trace;
        let name = |f: Option<Str>| f.map(|f| t.strings[f as usize].clone());
        t.events.iter().filter_map(|e| if let Kind::HardFault { file, .. } = e.kind { Some(name(file)) } else { None }).collect::<Vec<_>>()
    };
    for wide in [true, false] {
        let mut e = etl(wide);
        e.buf(0, |b| {
            b.hard_fault(2500, 2010, 0xf1, 6);
            b.hard_fault(2600, 2510, 0xf2, 6);
            b.hard_fault(2700, 2610, 0, 6);
        });
        assert_eq!(faults(&e), [Some(swap.to_string()), None, None]);
        // The recording knows better: this key belongs to another file by now.
        e.buf(0, |b| {
            b.file(2800, 32, 0xf1, r"\new.txt");
            b.hard_fault(2900, 2810, 0xf1, 6);
        });
        assert_eq!(faults(&e)[3].as_deref(), Some(r"\new.txt"));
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
        });
        let known = Known {
            processes: vec![
                (40, Process { name: "WRONG.exe".into(), path: Some("wrong".into()), parent: 9 }),
                (41, Process { name: "fresh.exe".into(), path: Some(r"C:\fresh.exe".into()), parent: 1 }),
                (99, Process { name: "known.exe".into(), path: None, parent: 1 }),
            ],
            threads: vec![(400, 99), (990, 99)],
            ..Default::default()
        };
        let t = read_with(&e.bytes(), &known).unwrap().trace;
        let p = |pid: Pid| {
            let p = &t.processes[&pid];
            (p.name.as_str(), p.path.as_deref(), p.parent)
        };
        assert_eq!(p(40), ("editor.exe", Some(r"C:\Program Files\Ed\editor.exe"), 4));
        assert_eq!(p(41), ("a_very_long_program_name.exe", Some(r"C:\x\a_very_long_program_name.exe"), 40));
        assert_eq!(p(42), ("Other.exe", Some(r"\Device\HarddiskVolume3\x\Other.exe"), 40));
        assert_eq!(p(99), ("known.exe", None, 1));
        let th = |tid: Tid| (t.threads[&tid].pid, t.threads[&tid].name.as_str());
        assert_eq!([th(400), th(401), th(402), th(990)], [(40, "render"), (41, "audio"), (41, ""), (99, "")]);
        assert_eq!(t.lost, 0);
    }
}

/// Windows gives the number of an ended thread or program to the next one.
#[test]
fn reused_numbers() {
    let mut e = etl(true);
    e.buf(0, |b| {
        b.process(2000, 3, 40, 4, "old.exe", r"C:\old.exe");
        b.process(2000, 3, 44, 40, "child.exe", r"C:\child.exe");
        b.switch(2010, 0, 400, 2, 0);
        b.ready(2011, 404, 0);
        b.io_init(2012, 0, 1, 400);
        b.io_done(2013, 0, 0, 4096, 0, 1, 1, 400);
        b.thread(2020, 2, 40, 400, "");
        b.process(2021, 2, 40, 4, "old.exe", "");
        b.switch(2022, 400, 0, 4, 22); // the last switch of a thread comes after its end
        b.process(2030, 1, 40, 4, "new.exe", r"C:\new.exe");
        b.thread(2031, 1, 40, 400, "");
        b.switch(2032, 0, 400, 2, 0);
        b.thread(2040, 2, 40, 400, "");
        b.switch(2041, 400, 0, 4, 22);
        b.thread(2050, 1, 44, 400, "third"); // a third owner, in another program
        b.switch(2051, 0, 400, 2, 0);
    });
    // Asked for after the recording, so it knows only somebody even later. The file wins.
    let late = Known {
        processes: vec![(40, Process { name: "late.exe".into(), path: Some("late".into()), parent: 1 })],
        threads: vec![(400, 99), (404, 44)],
        ..Default::default()
    };
    let r = read_with(&e.bytes(), &late).unwrap();
    let t = &r.trace;
    let program = |tid: Tid| t.threads.get(&tid).and_then(|th| t.processes.get(&th.pid)).map_or("?", |p| p.name.as_str());
    let mut who = vec![];
    for e in &t.events {
        let tid = match e.kind {
            Kind::Switch { prev, next, .. } => prev.max(next),
            Kind::Wake { by: Waker::Thread(w), .. } => w,
            Kind::IoStart { tid, .. } => tid,
            _ => continue,
        };
        who.push(((e.t / 100 + 1000), program(tid)));
    }
    // The number belongs to the last one, but the one before was there from the beginning.
    let old = t.processes[&44].parent;
    assert_eq!([40, old, 44].map(|p| t.started.get(&p).copied()), [Some(r.ns(2030)), Some(0), Some(0)]);
    let (old, new) = ("old.exe", "new.exe");
    assert_eq!(who, [(2010, old), (2011, old), (2012, old), (2022, old), (2032, new), (2041, new), (2051, "child.exe")]);
    assert_eq!((program(400), program(404)), ("child.exe", "child.exe"));
    // The caller has Windows' number and the time of the freeze.
    let at = |ticks| program(r.thread_at(400, r.ns(ticks)));
    assert_eq!([at(2010), at(2025), at(2035), at(2045), at(2051), at(9999)], [old, old, new, new, "child.exe", "child.exe"]);
    let at = |ticks| t.processes[&r.process_at(40, r.ns(ticks))].name.as_str();
    assert_eq!([at(2010), at(2029), at(2030), at(9999)], [old, old, new, new]);
    // The child was started by the old program, not by the new one with its number.
    assert_eq!(t.processes[&t.processes[&44].parent].name, old);
    assert_eq!(t.processes[&40].name, new);
}

/// 0 means that a program was there before the recording. Where that is not certain, nothing is said.
#[test]
fn when_programs_were_started() {
    // Numbers: 40 in the list at the beginning, 41 seen working only, 42 and 43 started (43 twice), 44 in the list at the end.
    let file = |gone: &[usize], lost: u32| {
        let mut e = etl(true);
        e.events_lost = lost;
        e.buf(0, |b| {
            b.process(2000, 3, 40, 4, "listed.exe", "");
            b.process(2050, 1, 42, 40, "early.exe", "");
        });
        e.buf(1, |b| b.ready(2100, 50, 1));
        e.buf(0, |b| {
            b.process(3000, 1, 43, 40, "first.exe", "");
            b.process(3010, 2, 43, 40, "first.exe", "");
            b.thread(3020, 3, 41, 410, "");
        });
        e.buf(1, |b| b.ready(3100, 50, 1));
        e.buf(0, |b| {
            b.process(4000, 1, 43, 40, "second.exe", "");
            b.process(4010, 4, 44, 40, "end.exe", "");
        });
        e.bufs = std::mem::take(&mut e.bufs).into_iter().enumerate().filter(|(i, _)| !gone.contains(i)).map(|b| b.1).collect();
        let r = open(&e);
        let zero = r.qpc_zero;
        let all = [40, 41, 42, 43, 44].map(|p| r.trace.started.get(&p).map(|t| if *t == 0 { 0 } else { t / 100 + zero }));
        (all, r)
    };
    let known = Some;
    // A program without any name is not in the trace, so nothing is said about it.
    assert_eq!(file(&[], 0).0, [known(0), None, known(2050), known(4000), known(0)]);
    // Events are missing somewhere: the start of number 44 may be among them.
    assert_eq!(file(&[], 3).0, [known(0), None, known(2050), known(4000), None]);
    // A ring that has gone round (pieces 1 and 2 are gone): an old piece is left with the list and an old start. Both
    // numbers may have new owners since.
    let (all, r) = file(&[1, 2], 0);
    assert!(r.trace.lost == 0 && r.whole_from > 0, "{} {}", r.trace.lost, r.whole_from);
    assert_eq!(all, [None, None, None, known(4000), None]);
}

/// Windows' own list of those that still live fills the gaps, and only the gaps.
#[test]
fn programs_that_still_live() {
    let read = |gone: bool, born: &[(Pid, u64)]| {
        let mut e = etl(true);
        e.header_time = 1000;
        e.buf(0, |b| b.process(2000, 1, 40, 4, "old.exe", ""));
        e.buf(1, |b| b.ready(2100, 50, 1));
        e.buf(0, |b| b.ready(600_000, 50, 1));
        e.buf(1, |b| b.ready(600_100, 50, 1));
        e.buf(0, |b| {
            b.process(700_000, 1, 41, 4, "seen.exe", "");
            b.process(700_010, 1, 42, 4, "gone.exe", "");
            b.process(700_020, 2, 42, 4, "gone.exe", "");
        });
        e.buf(0, |b| b.ready(3_000_000, 50, 1));
        if gone {
            e.bufs.remove(1);
        }
        let known = Known { born: born.to_vec(), ..Default::default() };
        let r = read_with(&e.bytes(), &known).unwrap();
        assert_eq!((r.trace.lost, r.whole_from > 0), (0, gone));
        [40, 41, 42, 43].map(|p| r.trace.started.get(&p).map(|t| if *t < 2 { *t } else { t / 100 + r.qpc_zero }))
    };
    let known = Some;
    // One tick is 0.1 us. Program 40 has a new owner whose start is lost, 41 was noted 15 ms too early, 42 lives again but
    // not in here, 43 was there before.
    let born = [(40, 400_000), (41, 550_000), (42, 900_000), (43, 0)];
    assert_eq!(read(true, &[]), [None, known(700_000), known(700_010), None]);
    assert_eq!(read(true, &born), [known(400_000), known(700_000), known(700_010), known(0)]);
    // Nothing is missing: then the recording knows better.
    assert_eq!(read(false, &born), [known(2000), known(700_000), known(700_010), None]);
    // Born after the end: the number belonged to somebody else.
    assert_eq!(read(true, &[(43, 3_000_001)])[3], None);
    // Windows' note is too early by up to 20 ms, so shortly before the beginning is not certainly before.
    let mut e = etl(true);
    e.header_time = 1_000_000;
    e.events_lost = 1;
    e.buf(0, |b| b.ready(1_000_500, 50, 1));
    let known = Known { born: vec![(43, 799_000), (44, 801_000)], ..Default::default() };
    let r = read_with(&e.bytes(), &known).unwrap();
    assert_eq!([43, 44].map(|p| r.trace.started[&p]), [0, 1]);
}

/// The end of the old owner was not recorded: then nobody knows whose the old events are.
#[test]
fn a_new_thread_never_inherits_old_events() {
    let mut e = etl(true);
    e.buf(0, |b| {
        b.switch(2010, 0, 400, 2, 0);
        b.switch(2020, 400, 0, 5, 6);
        b.process(2030, 1, 40, 4, "new.exe", "");
        b.thread(2031, 1, 40, 400, "");
        b.switch(2032, 0, 400, 2, 0);
    });
    let known = Known { threads: vec![(400, 40)], ..Default::default() };
    let r = read_with(&e.bytes(), &known).unwrap();
    let Kind::Switch { next, .. } = r.trace.events[0].kind else { panic!() };
    assert!(next != 400 && !r.trace.threads.contains_key(&next));
    assert_eq!(r.thread_at(400, 0), next);
    // Nor does a program: nothing is known about the one before.
    assert!(!r.trace.processes.contains_key(&r.process_at(40, 0)));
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

/// The end of the file is missing, exactly between two buffers: only the head knows how many there were.
#[test]
fn missing_buffers_at_the_end_count_as_lost() {
    let mut e = Etl::default();
    for i in 0..4 {
        e.buf(0, |b| b.switch(2000 + 1000 * i as u64, 1 + i, 2 + i, 5, 6));
    }
    let bytes = e.bytes();
    assert_eq!(read(&bytes).unwrap().lost, 0);
    for missing in 1..4 {
        let r = read(&bytes[..bytes.len() - missing * e.size]).unwrap();
        assert_eq!((r.lost, r.events.len()), (missing as u64, 4 - missing));
    }
}

/// A buffer is missing: the thread that leaves the processor is not the one that was on it.
#[test]
fn a_gap_between_switches_counts_as_lost() {
    let mut e = etl(true);
    e.buf(0, |b| b.switch(2000, 1, 2, 5, 6));
    e.buf(0, |b| b.switch(3000, 2, 3, 5, 6));
    e.buf(0, |b| b.switch(4000, 3, 4, 5, 6));
    assert_eq!(open(&e).trace.lost, 0);
    e.bufs.remove(1);
    assert_eq!(open(&e).trace.lost, 1);
}

/// Whatever the clock values say, nobody who adds up a few hundred times may overflow.
#[test]
fn absurd_times_do_not_get_through() {
    let mut e = etl(true);
    e.buf(0, |b| {
        b.switch(2000, 1, 2, 5, 6);
        b.switch(u64::MAX - 5, 2, 3, 5, 6);
        b.switch(2100, 2, 4, 5, 6);
    });
    let r = open(&e);
    assert_eq!((r.trace.events.len(), r.trace.lost), (2, 1));
    e.buf(1, |b| b.switch(u64::MAX - 5, 7, 8, 5, 6));
    let r = open(&e);
    assert!(r.trace.events.iter().all(|e| e.t <= 1 << 56) && r.ns(u64::MAX) <= 1 << 56);
}

/// Windows writes only half of every character of a program's name into the process event.
#[test]
fn names_that_are_not_english() {
    let long = format!("{}.exe", "很长的名字ab".repeat(28)); // 200 characters
    let names = ["微信 输入法.exe", "游戏😀🎮.exe", "开始.exe", "中大.exe", "Größe.exe", "乜尜.v1.2 (x).exe", "notepad.exe", &long];
    let read = |known: &Known, tell: &dyn Fn(&mut Buf, u64, u32, &str)| {
        let mut e = etl(true);
        e.buf(0, |b| (0..).zip(names).for_each(|(i, n)| tell(b, 2000 + i * 10, 100 + i as u32, n)));
        let t = read_with(&e.bytes(), known).unwrap().trace;
        (100..108).map(|p| t.processes[&p].name.clone()).collect::<Vec<_>>()
    };
    let none = Known::default();
    // From the command line: with a path, with quotes and arguments, without a path.
    assert_eq!(read(&none, &|b, t, pid, n| b.process(t, 1, pid, 4, n, &format!("C:\\数据 1\\old.exe.d\\{n}"))), names);
    assert_eq!(read(&none, &|b, t, pid, n| b.process(t, 1, pid, 4, n, &format!("\"C:\\a b\\{n}\" -x 1.exe"))), names);
    assert_eq!(read(&none, &|b, t, pid, n| b.process(t, 1, pid, 4, n, &format!("{n} -x"))), names);
    assert_eq!(read(&none, &|b, t, pid, n| b.process(t, 1, pid, 4, n, n)), names);
    assert_eq!(read(&none, &|b, t, pid, n| b.process(t, 1, pid, 4, n, &format!("{} -x", n.trim_end_matches(".exe")))), names);
    // From the loaded file, whichever comes first, also when the process has ended since.
    let path = |n: &str| format!("\\Device\\HarddiskVolume3\\{n}");
    let after = |b: &mut Buf, t, pid, n: &str| {
        b.process(t, 1, pid, 4, n, "");
        b.image(t + 1, 0x030a, pid, 0x40_0000, 4096, &path(n));
        b.process(t + 2, 2, pid, 4, n, "");
    };
    let before = |b: &mut Buf, t, pid, n: &str| {
        b.image(t, 0x1403, pid, 0x40_0000, 4096, &path(n));
        b.process(t + 1, 3, pid, 4, n, "");
    };
    assert_eq!(read(&none, &after), names);
    assert_eq!(read(&none, &before), names);
    // From what the caller knows.
    let known = Known { processes: (100..).zip(names).map(|(p, n)| (p, Process { name: n.into(), path: None, parent: 0 })).collect(), ..Default::default() };
    assert_eq!(read(&known, &|b, t, pid, n| b.process(t, 1, pid, 4, n, "")), names);
    // Another program's name does not fit. Without help there is no name rather than a wrong one;
    // only where all halves look like English nobody can tell.
    let other = read(&none, &|b, t, pid, n| b.process(t, 1, pid, 4, n, "C:\\windows\\cmd.exe /c 微信.exe"));
    assert_eq!(other, ["", "", "", "-'.exe", "", "", "notepad.exe", ""]);
}

/// Names of more than 14 characters are written in the code page of the computer instead.
#[test]
fn long_names_that_are_not_english() {
    let long = format!("{}.exe", "很长的名字abcdefghij".repeat(13));
    let names = ["“quoted” ünï-ö.exe", "długi program.exe", "超级无敌好用的视频播放器软件2.exe", "游戏😀🎮启动器 v1.2 x.exe", "plain english name.exe", &long];
    // One byte (Western Europe), two bytes whose second one looks like a letter or a backslash (Chinese), three (UTF-8).
    let western = |u: u16| if u < 0x100 { vec![u as u8] } else { vec![[0x93, b'l', b'?'][u as usize % 3]] };
    let chinese = |u: u16| if u < 0x80 { vec![u as u8] } else { vec![0x81 + (u % 0x70) as u8, [b'a', b'\\', 0xb0][u as usize % 3]] };
    let utf8 = |u: u16| if u < 0x80 { vec![u as u8] } else { vec![0xe0 | (u >> 12) as u8, 0x80 | (u >> 6 & 63) as u8, 0x80 | (u & 63) as u8] };
    let pages: [&dyn Fn(u16) -> Vec<u8>; 3] = [&western, &chinese, &utf8];
    for page in pages {
        let read = |known: &Known, command: &dyn Fn(&str) -> String| {
            let mut e = etl(true);
            e.buf(0, |b| (0..).zip(names).for_each(|(i, n)| b.process_in(2000 + i * 10, 1, 100 + i as u32, 4, n, &command(n), page)));
            let t = read_with(&e.bytes(), known).unwrap().trace;
            (100..106).map(|p| t.processes[&p].name.clone()).collect::<Vec<_>>()
        };
        assert_eq!(read(&Known::default(), &|n| format!("\"C:\\a b\\{n}\" -x 1.exe")), names);
        assert_eq!(read(&Known::default(), &|n| format!("{n} -x")), names);
        let known = |names: &[&str]| Known { processes: (100..).zip(names).map(|(p, n)| (p, Process { name: n.to_string(), path: None, parent: 0 })).collect(), ..Default::default() };
        assert_eq!(read(&known(&names), &|_| String::new()), names);
        // Another program's name does not fit: one letter more, one letter different, a short one.
        let others = ["“quoted” ünï-öx.exe", "długi programm.exe", "超级无敌好用的视频播放器软件3.exe", "游戏😀🎮启动器 v1.3 x.exe", "plain english nåmed.exe", "微信.exe"];
        for (n, o) in read(&known(&others), &|_| "C:\\windows\\cmd.exe /c 微信.exe".into()).iter().zip(others) {
            assert!(n.is_empty() || n.is_ascii(), "{n} is not {o}");
        }
    }
}

/// Windows numbers the buffers of all processors together.
#[test]
fn missing_buffers_count_as_lost() {
    let file = |cpus: &[u16], gone: &[usize]| {
        let mut e = etl(true);
        for (i, cpu) in cpus.iter().enumerate() {
            e.buf(*cpu, |b| b.ready(2000 + i as u64 * 100, 50, 1));
        }
        e.bufs = std::mem::take(&mut e.bufs).into_iter().enumerate().filter(|(i, _)| !gone.contains(i)).map(|b| b.1).collect();
        let r = open(&e);
        // In buffers; buffer 0 begins at 2000.
        (r.trace.lost, (r.whole_from + r.qpc_zero * 100).saturating_sub(200_000).div_ceil(10_000))
    };
    let busy = [0, 1, 0, 1, 0, 1, 0, 1];
    assert_eq!(file(&busy, &[]), (0, 0));
    assert_eq!(file(&busy, &[4]), (1, 0));
    assert_eq!(file(&busy, &[3, 5]), (2, 0));
    // A ring that has gone round: the oldest are gone, and a quiet processor still holds an old one.
    assert_eq!(file(&busy, &[0, 1, 2]), (0, 4));
    assert_eq!(file(&[2, 0, 1, 0, 1, 0, 1, 0], &[1, 2, 3]), (0, 5));
    assert_eq!(file(&[2, 0, 1, 0, 1, 0, 1, 0], &[1, 2, 6]), (1, 4));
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
                // The buffer before, on the same processor, ended with thread 20.
                b.switch(t + i * 10, if i == 0 && n >= 4 { 20 } else { i as u32 }, i as u32 + 1, 5, 0);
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
                let nth = |i: u64| (n % 8 * 1000 + ((255 - n) / 8 * 1360 + i) % 100) as u32;
                let (t, tid) = (start + i * 70, nth(i));
                b.ready(t, tid + 1, (i % 4 == 0) as u8);
                if i % 4 == 0 {
                    b.routine(t + 5, 68, t - 1, NTFS + i);
                }
                b.switch(t + 10, tid, nth(i + 1), 5, 6);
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
