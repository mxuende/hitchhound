//! Whose code was a frozen program in? Files made by `builder`; real pieces are in tests/pieces.
mod builder;
use builder::*;
use lagcam_core::model::{PartOf::*, *};
use lagcam_etl::{read_with, Facts, Inside, Known, Loaded, Recording};

const NTDLL: &str = r"\Device\HarddiskVolume3\Windows\System32\ntdll.dll";
const BASE: &str = r"\Device\HarddiskVolume3\Windows\System32\KernelBase.dll";
const APP: &str = r"\Device\HarddiskVolume3\Apps\Editor\editor.exe";
const HOOK: &str = r"\Device\HarddiskVolume3\Apps\Keys\hook.dll";
const ODD: &str = r"\Device\HarddiskVolume3\Apps\Shared\odd.dll";
const PID: u32 = 400;
const TID: u32 = 404;
/// In the core, and in the files above.
const CORE: u64 = 0xffff_f803_1234_5678;
const SLEEP: u64 = 0x7ff8_0000_1014;
const START: u64 = 0x7ff8_0000_2010;
const KB: u64 = 0x7ff8_1000_0100;
const EXE: u64 = 0x7ff6_0000_0100;
const DLL: u64 = 0x7ff7_0000_0100;
const SHARED: u64 = 0x7ff7_1000_0100;
const NOWHERE: u64 = 0x0001_0000_0100;

fn part_of(f: &str) -> Option<PartOf> {
    match f {
        NTDLL | BASE => Some(Windows),
        APP => Some(TheProgram),
        HOOK => Some(Others),
        _ => None,
    }
}
fn inside() -> Inside {
    let l = |from: u64, file: &str| Loaded { from: from & !0xffff, to: (from & !0xffff) + 0x10_0000, file: file.into() };
    Inside {
        pid: PID,
        tid: TID,
        at: 2000,
        loaded: vec![l(SLEEP, NTDLL), l(KB, BASE), l(EXE, APP), l(DLL, HOOK), l(SHARED, ODD)],
        calls: [(SLEEP - 0x14, "NtDelayExecution"), (SLEEP + 0xc, "NtSetTimer"), (START - 0x10, "RtlUserThreadStart"), (START + 0x90, "RtlWait")].map(|c| (c.0, c.1.into())).into(),
    }
}
/// A program with one thread, and what `fill` adds.
fn recording(inside: &Inside, fill: impl FnOnce(&mut Buf)) -> (Recording, usize) {
    let mut e = Etl::default();
    e.buf(0, |b| {
        b.process(1000, 3, PID, 4, "editor.exe", "");
        b.thread(1000, 3, PID, TID, "");
        b.thread(1000, 3, 800, 804, "");
        fill(b);
    });
    let bytes = e.bytes();
    let mut r = read_with(&bytes, &Known::default()).unwrap();
    let n = r.add_stacks(&bytes, inside, &mut part_of).unwrap();
    (r, n)
}
/// Time, call, files with whose they are, complete.
type Seen = (Ns, String, Vec<(String, PartOf)>, bool);
fn seen(r: &Recording) -> Vec<Seen> {
    let s = |i: Str| r.trace.strings[i as usize].clone();
    r.trace.stacks.iter().map(|x| (x.t, s(x.call), x.modules.iter().map(|m| (s(m.file).rsplit('\\').next().unwrap().into(), m.part_of)).collect(), x.complete)).collect()
}
fn files(of: &[(&str, PartOf)]) -> Vec<(String, PartOf)> {
    of.iter().map(|f| (f.0.to_string(), f.1)).collect()
}

#[test]
fn a_wait_and_a_sample() {
    let (r, n) = recording(&inside(), |b| {
        b.switch(2000, TID, 0, 5, 4);
        b.switch(5000, 0, TID, 0, 0);
        b.stack(5003, 5000, PID, TID, &[CORE, CORE + 8]);
        b.stack(5020, 5000, PID, TID, &[SLEEP, KB, KB + 9, DLL, EXE, START]);
        b.sample(6000, EXE, TID);
        b.stack(6001, 6000, PID, TID, &[EXE, KB, START]);
        b.sample(7000, SLEEP, TID); // it only happens to be in there
        b.stack(7001, 7000, PID, TID, &[SLEEP, EXE, START]);
    });
    assert_eq!(n, 3);
    let at = |t| r.ns(t);
    let end = ("ntdll.dll", Windows);
    assert_eq!(
        seen(&r),
        [
            (at(5000), "NtDelayExecution".into(), files(&[end, ("KernelBase.dll", Windows), ("hook.dll", Others), ("editor.exe", TheProgram), end]), true),
            (at(6000), "".into(), files(&[("editor.exe", TheProgram), ("KernelBase.dll", Windows), end]), true),
            (at(7000), "".into(), files(&[end, ("editor.exe", TheProgram), end]), true),
        ]
    );
    // It belongs to the switch that ends the wait, and holds whole paths.
    assert!(r.trace.events.iter().any(|e| e.t == r.trace.stacks[0].t && matches!(e.kind, Kind::Switch { next: TID, .. })));
    assert_eq!(r.trace.strings[r.trace.stacks[0].modules[2].file as usize], HOOK);
}

/// Linux in Windows also answers to such paths. But if Windows' own connection to another computer was tried again and then
/// given up, all within this wait and right before its end, it was that one.
#[test]
fn a_computer_that_never_answers() {
    let [core, mup, other] = [0, 2, 4].map(|i| CORE + i * 0x10_0000);
    let there = [192, 0, 2, 7];
    // when it was tried again and given up, by whom, where, from which address
    let drivers = |wide: bool, [first, last]: [u64; 2], pid: u32, port: u16, here: [u8; 4], made: bool| {
        let (r, _) = recording(&inside(), |b| {
            for (at, name) in [(core, "ntoskrnl.exe"), (mup, "mup.sys"), (other, "p9rdr.sys")] {
                b.image(1100, 0x1403, 0, at, 0x1_0000, &format!(r"\SystemRoot\System32\drivers\{name}"));
            }
            let to = |b: &mut Buf, ts: u64, v4: u16| {
                let mut d = b.p().u32(pid).u32(0);
                for a in [there, here] {
                    d = d.raw(&a.repeat(if wide { 4 } else { 1 }));
                }
                let d = d.raw(&port.to_be_bytes()).raw(&[0xd1, 0x36]).u32(0).u32(0);
                b.perf(ts, v4 + if wide { 16 } else { 0 }, 2, d);
            };
            b.switch(5000, 0, TID, 0, 0);
            b.switch(5400, TID, 0, 5, 0);
            to(b, first, 0x0610);
            if made {
                to(b, last - 10, 0x060c);
            }
            to(b, last, 0x060d);
            b.switch(80_000, 0, TID, 0, 0);
            b.stack(80_003, 80_000, PID, TID, &[core, mup, core]);
            b.stack(80_020, 80_000, PID, TID, &[SLEEP, KB, EXE, START]);
            b.switch(89_000, TID, 0, 5, 0);
        });
        seen(&r).iter().any(|s| s.2.first() == Some(&("mup.sys".to_string(), Windows)))
    };
    let here = [10, 0, 0, 5];
    for wide in [false, true] {
        assert!(drivers(wide, [6000, 79_000], 4, 445, here, false));
        assert!(drivers(wide, [6000, 79_000], 4, 139, here, false));
        for (what, ok) in [
            ("tried before the wait began", drivers(wide, [5300, 79_000], 4, 445, here, false)),
            ("given up long before its end", drivers(wide, [6000, 50_000], 4, 445, here, false)),
            ("by a program", drivers(wide, [6000, 79_000], 77, 445, here, false)),
            ("not a folder", drivers(wide, [6000, 79_000], 4, 443, here, false)),
            ("this computer itself", drivers(wide, [6000, 79_000], 4, 445, there, false)),
            ("it was made after all", drivers(wide, [6000, 79_000], 4, 445, here, true)),
        ] {
            assert!(!ok, "{what}, long addresses: {wide}");
        }
    }
}

/// The same when the stacks had to be switched off before the wait ended.
#[test]
fn a_computer_that_never_answers_without_a_stack() {
    const S: u64 = 10_000_000;
    // how long it waited, when it was tried again and given up, by whom, with a stack that says something else
    let one = |end: u64, tries: [u64; 2], pid: u32, other: bool| {
        let (r, _) = recording(&inside(), |b| {
            let to = |b: &mut Buf, ts: u64, hook: u16| {
                let d = b.p().u32(pid).u32(0).raw(&[192, 0, 2, 7]).raw(&[10, 0, 0, 5]).raw(&445u16.to_be_bytes()).raw(&[0xd1, 0x36]).u32(0).u32(0);
                b.perf(ts, hook, 2, d);
            };
            b.switch(5000, 0, TID, 0, 0);
            b.switch(5400, TID, 0, 5, 0);
            to(b, tries[0], 0x0610);
            to(b, tries[1], 0x060d);
            b.switch(end, 0, TID, 0, 0);
            if other {
                b.stack(end + 20, end, PID, TID, &[SLEEP, KB, EXE, START]);
            }
            b.switch(end + 5000, TID, 0, 5, 0);
        });
        seen(&r)
    };
    let end = 22 * S;
    let good = one(end, [S, end - 10_000], 4, false);
    assert_eq!(good.iter().map(|s| (s.1.as_str(), s.2.clone(), s.3)).collect::<Vec<_>>(), [("", files(&[("mup.sys", Windows)]), false)]);
    for (what, seen) in [
        ("a short wait", one(4 * S, [S, 4 * S - 10_000], 4, false)),
        ("tried before the wait began", one(end, [5300, end - 10_000], 4, false)),
        ("given up too early", one(end, [S, end - 30_000], 4, false)),
        ("by a program", one(end, [S, end - 10_000], 77, false)),
        ("the stack knows better", one(end, [S, end - 10_000], 4, true)),
    ] {
        assert!(!seen.iter().any(|s| s.2.iter().any(|f| f.0 == "mup.sys")), "{what}");
    }
}

/// The drivers a thread waited in come first. That is how a folder on a computer that does not answer is recognised.
#[test]
fn the_drivers_of_a_wait() {
    let [core, filter, mup, smb, other] = [0, 1, 2, 3, 4].map(|i| CORE + i * 0x10_0000);
    let one = |more: &str| recording(&inside(), |b| {
        for (at, name) in [(core, "ntoskrnl.exe"), (filter, "FLTMGR.SYS"), (mup, "mup.sys"), (smb, "mrxsmb.sys"), (other, more)] {
            b.image(1100, 0x1403, 0, at, 0x1_0000, &format!(r"\SystemRoot\System32\drivers\{name}"));
        }
        let ask = [core, core + 8, smb, smb + 9, mup, filter, core];
        b.switch(5000, 0, TID, 0, 0);
        b.stack(5003, 5000, PID, TID, &ask);
        b.stack(5020, 5000, PID, TID, &[SLEEP, KB, EXE, START]);
        // It waits again before it is back in its own code.
        b.switch(5400, TID, 0, 5, 0);
        b.switch(8000, 0, TID, 0, 0);
        b.stack(8003, 8000, PID, TID, &ask);
        b.switch(8900, TID, 0, 5, 0);
        // The same, but on a disk of this computer.
        b.switch(9000, 0, TID, 0, 0);
        b.stack(9003, 9000, PID, TID, &[core, filter, core]);
        b.switch(9900, TID, 0, 5, 0);
        // Computing: what the drivers do is no wait.
        b.switch(11000, 0, TID, 0, 0);
        b.sample(12000, EXE, TID);
        b.stack(12001, 12000, PID, TID, &ask);
        b.stack(12002, 12000, PID, TID, &[EXE, START]);
    });
    let (r, n) = one("ntfs.sys");
    assert_eq!(n, 3);
    let drivers = files(&[("mrxsmb.sys", Windows), ("mup.sys", Windows), ("FLTMGR.SYS", Windows)]);
    let own = files(&[("ntdll.dll", Windows), ("KernelBase.dll", Windows), ("editor.exe", TheProgram), ("ntdll.dll", Windows)]);
    let all = seen(&r);
    assert_eq!((all[0].2.clone(), all[0].3), ([drivers.clone(), own.clone()].concat(), true));
    assert_eq!((all[1].1.as_str(), all[1].2.clone(), all[1].3), ("", drivers, false));
    assert_eq!(all[2].2, files(&[("editor.exe", TheProgram), ("ntdll.dll", Windows)]));
    // A path that looks like another computer may lead to Linux inside Windows or to a cloud folder: then nothing is said.
    for more in ["P9Rdr.sys", "winfsp-x64.sys", "dokan2.sys"] {
        let all = seen(&one(more).0);
        assert_eq!((all.len(), all[0].2.clone(), all[0].3), (2, [files(&[("FLTMGR.SYS", Windows)]), own.clone()].concat(), true));
    }
}

#[test]
fn a_stack_ends_where_something_is_not_clear() {
    let cases: [(&[u64], &[(&str, PartOf)], bool); 7] = [
        // code that lies in no file
        (&[SLEEP, KB, NOWHERE, EXE, START], &[("ntdll.dll", Windows), ("KernelBase.dll", Windows)], false),
        // a file whose owner is not clear
        (&[SLEEP, SHARED, EXE, START], &[("ntdll.dll", Windows)], false),
        (&[DLL, SHARED, START], &[("hook.dll", Others)], false),
        // the outer end is missing, also when it happens to end in the right file
        (&[SLEEP, KB, EXE], &[("ntdll.dll", Windows), ("KernelBase.dll", Windows), ("editor.exe", TheProgram)], false),
        (&[SLEEP, EXE, START + 0x90], &[("ntdll.dll", Windows), ("editor.exe", TheProgram), ("ntdll.dll", Windows)], false),
        // just before the first function and far behind the last one
        (&[EXE, SLEEP - 0x20], &[("editor.exe", TheProgram), ("ntdll.dll", Windows)], false),
        (&[EXE, START], &[("editor.exe", TheProgram), ("ntdll.dll", Windows)], true),
    ];
    for (addresses, right, complete) in cases {
        let (r, _) = recording(&inside(), |b| {
            b.switch(5000, 0, TID, 0, 0);
            b.stack(5020, 5000, PID, TID, addresses);
        });
        let s = seen(&r);
        assert_eq!((s[0].2.clone(), s[0].3), (files(right), complete), "{addresses:x?}");
    }
    // Nothing certain at all: no stack.
    assert_eq!(recording(&inside(), |b| { b.switch(5000, 0, TID, 0, 0); b.stack(5020, 5000, PID, TID, &[NOWHERE, EXE, START]); }).1, 0);
}

#[test]
fn the_name_of_the_call_is_exact_or_missing() {
    for (first, right) in [(SLEEP, "NtDelayExecution"), (SLEEP + 0x40, ""), (START, ""), (KB, ""), (EXE, "")] {
        let (r, _) = recording(&inside(), |b| {
            b.switch(5000, 0, TID, 0, 0);
            b.stack(5020, 5000, PID, TID, &[first, EXE, START]);
        });
        assert_eq!(seen(&r)[0].1, right, "{first:x}");
    }
}

#[test]
fn coming_back_for_a_moment_is_still_the_same_wait() {
    // Three waits in a row in one call; the program's part comes with the last.
    let run = |moment: u64, last: bool| {
        recording(&inside(), |b| {
            for i in 0..3 {
                b.switch(3000 + i * 5000, 0, TID, 0, 0);
                b.stack(3001 + i * 5000, 3000 + i * 5000, PID, TID, &[CORE]);
                if i < 2 {
                    b.switch(3000 + i * 5000 + moment, TID, 0, 5, 4);
                }
            }
            if last {
                b.stack(13_040, 13_000, PID, TID, &[SLEEP, EXE, START]);
            }
        })
    };
    let (r, n) = run(900, true); // 90 us
    assert_eq!((n, r.trace.stacks[0].t, &r.trace.stacks[0].modules), (3, r.ns(3000), &r.trace.stacks[2].modules));
    let (r, n) = run(1100, true); // long enough to have done something else in between
    assert_eq!((n, r.trace.stacks[0].t), (1, r.ns(13_000)));
    assert_eq!(run(900, false).1, 0);
}

#[test]
fn only_the_frozen_program_counts() {
    // The same thread number belonged to somebody else before.
    let (r, n) = recording(&inside(), |b| {
        b.switch(2500, 0, 804, 0, 0);
        b.stack(2520, 2500, 800, 804, &[SLEEP, EXE, START]); // another program
        b.switch(3000, 0, TID, 0, 0);
        b.stack(3020, 3000, PID, TID, &[SLEEP, EXE, START]);
        b.thread(4000, 2, PID, TID, "");
        b.thread(5000, 1, 800, TID, "");
        b.switch(6000, 0, TID, 0, 0);
        b.stack(6020, 6000, 800, TID, &[SLEEP, DLL, START]); // not ours any more
        b.switch(7000, 0, TID, 0, 0);
        b.stack(7020, 7000, PID, TID, &[SLEEP, DLL, START]); // says it is, but the thread is not
    });
    assert_eq!((n, r.trace.stacks[0].t), (1, r.ns(3000)));
    assert_ne!(r.trace.stacks[0].tid, TID); // the number the earlier owner has in the trace
    assert_eq!(r.trace.stacks[0].tid, r.thread_at(TID, r.ns(3000)));
    // Nobody we know.
    assert_eq!(recording(&Inside { tid: 999, ..inside() }, |b| b.switch(3000, 0, TID, 0, 0)).1, 0);
}

#[test]
fn what_does_not_fit_together_is_left_out() {
    let whole = [SLEEP, EXE, START];
    // Twice the same moment.
    assert_eq!(recording(&inside(), |b| { b.switch(3000, 0, TID, 0, 0); b.stack(3010, 3000, PID, TID, &whole); b.stack(3020, 3000, PID, TID, &whole); }).1, 0);
    // The switch or the sample is missing.
    assert_eq!(recording(&inside(), |b| b.stack(3010, 3000, PID, TID, &whole)).1, 0);
    let one = |all: &[u64]| {
        let (r, n) = recording(&inside(), |b| { b.switch(3000, 0, TID, 0, 0); b.stack(3010, 3000, PID, TID, all); });
        assert_eq!(n, 1);
        (seen(&r)[0].2.clone(), seen(&r)[0].3)
    };
    // The core calls the program back, for a hook or a message that was sent: always through ntdll.dll.
    let back = files(&[("ntdll.dll", Windows), ("hook.dll", Others), ("ntdll.dll", Windows), ("editor.exe", TheProgram), ("ntdll.dll", Windows)]);
    assert_eq!(one(&[SLEEP, DLL, SLEEP, CORE, CORE + 8, EXE, START]), (back, true));
    // Anything else is mixed up: only what came before counts.
    assert_eq!(one(&[SLEEP, EXE, CORE, START]), (files(&[("ntdll.dll", Windows), ("editor.exe", TheProgram)]), false));
    assert_eq!(one(&[SLEEP, 1 << 50, EXE, START]), (files(&[("ntdll.dll", Windows)]), false));
    assert!(!one(&[SLEEP, EXE, START, CORE]).1);
    // Two files at the same place: whatever was there, we do not know it.
    let mut two = inside();
    two.loaded.push(Loaded { from: DLL & !0xffff, to: DLL + 0x1000, file: APP.into() });
    let (r, _) = recording(&two, |b| { b.switch(3000, 0, TID, 0, 0); b.stack(3010, 3000, PID, TID, &[SLEEP, DLL, START]); });
    assert_eq!(seen(&r)[0].2, files(&[("ntdll.dll", Windows)]));
    // The same one twice is no contradiction.
    let mut same = inside();
    same.loaded.extend(inside().loaded);
    let (r, _) = recording(&same, |b| { b.switch(3000, 0, TID, 0, 0); b.stack(3010, 3000, PID, TID, &[SLEEP, DLL, START]); });
    assert!(seen(&r)[0].3);
    // The same file for 32-bit programs: no names, so the file must do.
    let mut small = inside();
    small.loaded.push(Loaded { from: 0x7700_0000, to: 0x7710_0000, file: NTDLL.replace("System32", "SysWOW64") });
    let mut p = |f: &str| if f.contains("SysWOW64") { Some(Windows) } else { part_of(f) };
    let mut e = Etl::default();
    e.buf(0, |b| { b.thread(1000, 3, PID, TID, ""); b.switch(3000, 0, TID, 0, 0); b.stack(3010, 3000, PID, TID, &[EXE, 0x7700_1234]); });
    let mut r = read_with(&e.bytes(), &Known::default()).unwrap();
    r.add_stacks(&e.bytes(), &small, &mut p).unwrap();
    assert!(seen(&r)[0].3);
}

/// Cut anywhere and every byte changed: never a panic, and never a file that was not in there.
#[test]
fn damaged_ones() {
    let mut e = Etl::default();
    e.buf(0, |b| {
        b.thread(1000, 3, PID, TID, "");
        b.switch(2000, TID, 0, 5, 4);
        b.switch(5000, 0, TID, 0, 0);
        b.stack(5003, 5000, PID, TID, &[CORE]);
        b.stack(5020, 5000, PID, TID, &[SLEEP, KB, EXE, START]);
        b.sample(6000, EXE, TID);
        b.stack(6001, 6000, PID, TID, &[EXE, START]);
    });
    let good = e.bytes();
    let (mut read, mut found, mut wrong) = (0, 0, vec![]);
    let mut check = |bytes: &[u8], what: String| {
        let Ok(mut r) = read_with(bytes, &Known::default()) else { return };
        let _ = r.add_stacks(bytes, &inside(), &mut part_of);
        read += 1;
        found += (r.trace.stacks.len() == 2) as u32;
        // A changed address may lie in another of the program's files. But whatever claims to be whole must begin and end properly.
        for s in seen(&r) {
            if s.3 && s.2.last().is_none_or(|l| l.0 != "ntdll.dll") {
                wrong.push(format!("{what}: {s:?}"));
            }
        }
    };
    for cut in (0..good.len().min(6000)).step_by(8) {
        check(&good[..cut], format!("cut at {cut}"));
    }
    let used = good.iter().rposition(|b| *b != 0 && *b != 0xff).unwrap();
    for at in 0..=used {
        for bit in [0x01, 0x80, 0xff] {
            let mut b = good.clone();
            b[at] ^= bit;
            check(&b, format!("byte {at} ^ {bit:x}"));
        }
    }
    assert!(read > 1000 && found > read / 3, "{found} of {read}");
    assert!(wrong.is_empty(), "{wrong:?}");
}

/// Pieces of real recordings (Server 2025, the hook Server 2022, and Windows 11 on ARM): P what happened, process, thread, from, to; E time,
/// processor, event, its bytes; F a file in the program's memory. Made by crates/win/examples/closer.rs.
#[test]
fn real_pieces() {
    let guilty = [
        ("cruncher.dll computes", r"C:\planted\cruncher.dll"),
        ("sleeper.dll sleeps in many short pieces", r"C:\planted\sleeper.dll"),
        ("a thread of cruncher.dll computes, the window waits", r"C:\planted\cruncher.dll"),
        ("a foreign file in System32 sleeps", r"C:\Windows\System32\hhplant.ime"),
        ("hook.dll, brought in by another program, sleeps", r"C:\planted\hook.dll"),
    ];
    let mut facts = |f: &str| Some(Facts { by_windows: f.starts_with(r"C:\Windows\") && !f.ends_with(".ime"), company: String::new() });
    let (mut pieces, mut damaged) = (0, 0);
    for text in [include_str!("pieces/x64.txt"), include_str!("pieces/arm64.txt")] {
        for piece in text.split("P\t").skip(1) {
            let mut lines = piece.lines().map(|l| l.split('\t').collect::<Vec<_>>());
            let head = lines.next().unwrap();
            let num = |s: &str| s.parse::<u64>().unwrap();
            let [pid, tid, from, to] = [1, 2, 3, 4].map(|i| num(head[i]));
            let mut at = Inside { pid: pid as u32, tid: tid as u32, at: from, ..Default::default() };
            let mut e = Etl { header_time: from - 100_000, ..Default::default() };
            let (mut waits, mut samples) = (0, 0);
            e.buf(0, |b| {
                b.thread(from - 50_000, 3, pid as u32, tid as u32, "");
                for l in lines {
                    if l[0] == "F" {
                        at.loaded.push(Loaded { from: num(l[1]), to: num(l[2]), file: l[3].into() });
                        continue;
                    }
                    let hook = u16::from_str_radix(l[3], 16).unwrap();
                    let data: Vec<u8> = (0..l[4].len() / 2).map(|i| u8::from_str_radix(&l[4][2 * i..2 * i + 2], 16).unwrap()).collect();
                    // The first switch to it that comes with a stack ends the wait.
                    waits += (hook == 0x1820 && data[22..24] == [0, 0]) as usize;
                    samples += (hook == 0x0f2e) as usize;
                    let d = b.p().raw(&data);
                    b.perf(num(l[1]), hook, 2, d);
                }
            });
            let bytes = e.bytes();
            let mut whose = |f: &str| lagcam_etl::whose(f, r"D:\a\hitchhound\hitchhound\waits\theirs\stacks.exe", r"C:\Windows", &mut facts);
            let mut r = read_with(&bytes, &Known::default()).unwrap();
            r.add_stacks(&bytes, &at, &mut whose).unwrap();
            let right = guilty.iter().find(|g| g.0 == head[0]).unwrap().1;
            let name = |s: &Stack| s.modules.iter().find(|m| m.part_of != Windows).map(|m| r.trace.strings[m.file as usize].clone());
            assert!(!r.trace.stacks.is_empty() && waits >= r.trace.stacks.len(), "{}: {waits} {samples}", head[0]);
            for s in r.trace.stacks.iter().filter(|s| s.t <= r.ns(to)) {
                assert_eq!((name(s).as_deref(), s.complete), (Some(right), true), "{}", head[0]);
            }
            pieces += 1;
            // One byte in fifty is wrong: no panic, and whatever claims to be whole still begins and ends properly.
            for shift in 0..50 {
                let mut b = bytes.clone();
                b.iter_mut().skip(200 + shift).step_by(50).for_each(|x| *x ^= 0x15);
                let Ok(mut r) = read_with(&b, &Known::default()) else { continue };
                let _ = r.add_stacks(&b, &at, &mut whose);
                assert!(seen(&r).iter().all(|s| !s.3 || s.2.last().unwrap().0 == "ntdll.dll"));
                damaged += 1;
            }
        }
    }
    assert!(pieces == 7 && damaged > 100, "{pieces} {damaged}");
}
