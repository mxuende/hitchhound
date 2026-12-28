//! What a closer look at the frozen program shows: whose code its thread was in, and who has the file it wants.
//! The pictures are those that real Windows gives (docs/ETL.md); some of the evidence here lies.
mod common;
use common::*;
use lagcam_core::{explain_with_notes, model::*};
use Culprit::*;
use PartOf::*;
use Sure::*;

const P: (&str, PartOf) = ("C:\\App\\app.exe", TheProgram);
const NTDLL: (&str, PartOf) = ("C:\\Windows\\System32\\ntdll.dll", Windows);
const BASE: (&str, PartOf) = ("C:\\Windows\\System32\\KernelBase.dll", Windows);
const USER: (&str, PartOf) = ("C:\\Windows\\System32\\user32.dll", Windows);
const MSCTF: (&str, PartOf) = ("C:\\Windows\\System32\\msctf.dll", Windows);
const SHELL: (&str, PartOf) = ("C:\\Windows\\System32\\shell32.dll", Windows);
const SLEEPER: (&str, PartOf) = ("C:\\Keys\\sleeper.dll", Others);
const EVERY: (&str, PartOf) = ("C:\\Guard\\guard.dll", Everywhere);
const SLEEP_CALL: &str = "NtDelayExecution";
const WAIT_CALL: &str = "NtWaitForSingleObject";

/// The verdict; its notes are shown if the test fails.
fn look(trace: &Trace, stall: &Stall) -> Verdict {
    let (v, notes) = explain_with_notes(trace, stall, 0);
    println!("{notes}");
    check(&v)
}

/// A freeze from 1000 on; `parts` are (pause, work after it) again and again until `end`; a stack for each from `look` on.
struct Play {
    d: Draw,
    app: Tid,
    end: f64,
    stacks: Vec<(f64, &'static str, Vec<(&'static str, PartOf)>, bool)>,
    refused: Vec<(f64, f64, &'static str, Pid)>,
    /// when the pauses ended
    pauses: Vec<f64>,
}

thread_local! {
    /// Does the recording tell a pause from other waits? Real Windows does (`DelayExecution`).
    static KNOWN: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// The same with pauses that look like any other wait, and with pauses that the recording calls so.
fn both(test: impl Fn(bool)) {
    for known in [false, true] {
        KNOWN.set(known);
        println!("pauses are known: {known}");
        test(known);
    }
}

fn play() -> Play {
    let mut d = Draw::new(4);
    let app = d.program("app.exe");
    d.run(0, app, 999.0, 1000.2, WAIT).driver(3, 900.0, 900.05, "storport.sys");
    Play { d, app, end: 0.0, stacks: vec![], refused: vec![], pauses: vec![] }
}

impl Play {
    /// Pauses of `each` ms one after the other from 1000.2 on, ended by the clock, until `end`. Returns when each ended.
    fn pauses(mut self, each: f64, end: f64) -> (Play, Vec<f64>) {
        let mut ends = vec![];
        let mut t = 1000.2;
        while t < end - 0.5 {
            t = (t + each).min(end);
            self.d.woken_by(t - 0.02, self.app, Waker::Timer).run(0, self.app, t, if t >= end { t + 5.0 } else { t + 0.2 }, WAIT);
            ends.push(t);
            t += 0.2;
        }
        self.end = end;
        self.pauses = ends.clone();
        (self, ends)
    }
    fn stack(mut self, t: f64, call: &'static str, modules: &[(&'static str, PartOf)]) -> Play {
        self.stacks.push((t, call, modules.to_vec(), true));
        self
    }
    /// The same stack for every pause that ended after `from`.
    fn all(mut self, ends: &[f64], from: f64, call: &'static str, modules: &[(&'static str, PartOf)]) -> Play {
        for t in ends.iter().filter(|t| **t >= from) {
            self = self.stack(*t, call, modules);
        }
        self
    }
    fn trace(&mut self) -> Trace {
        let mut out = vec![];
        for (t, call, modules, complete) in &self.stacks {
            let modules = modules.iter().map(|m| Module { file: self.d.text(m.0), part_of: m.1 }).collect();
            out.push(Stack { t: ms(*t), tid: self.app, call: self.d.text(call), modules, complete: *complete });
        }
        out.sort_by_key(|s| s.t);
        let refused = self.refused.iter().map(|r| Refused { tid: self.app, from: ms(r.0), to: ms(r.1), file: self.d.text(r.2), holder: r.3 }).collect();
        let mut trace = self.d.trace();
        for t in self.pauses.iter().filter(|t| KNOWN.get() && !self.stacks.iter().any(|s| s.0 == **t && s.1 == WAIT_CALL)) {
            let began = trace.events.iter_mut().rev().filter(|e| e.t < ms(*t)).find_map(|e| match &mut e.kind {
                Kind::Switch { prev, off, .. } if *prev == self.app => Some(off),
                _ => None,
            });
            *began.unwrap() = SLEEP;
        }
        (trace.stacks, trace.refused) = (out, refused);
        // the computer goes on after what was drawn
        if let Some(t) = trace.events.last().map(|e| e.t) {
            trace.events.push(Event { t: t + ms(60.0), kind: Kind::Wake { target: 1, by: Waker::Interrupt } });
        }
        trace
    }
    fn ask(&mut self) -> Verdict {
        let end = self.end;
        let trace = self.trace();
        look(&trace, &Stall { victim: self.app, from: ms(1000.0), to: ms(end + 1.0) })
    }
    /// The verdict without the closer look.
    fn blind(&mut self) -> Verdict {
        let mut trace = self.trace();
        (trace.stacks, trace.refused) = (vec![], vec![]);
        look(&trace, &Stall { victim: self.app, from: ms(1000.0), to: ms(self.end + 1.0) })
    }
}

fn add_on(v: &Verdict, file: &str, least: Sure) {
    assert!(matches!(&v.culprit, AddOn { module } if module.ends_with(file)) && v.sure >= least, "wanted {file}, got {v:#?}");
}

#[test]
fn an_add_on_that_sleeps_is_named() {
    both(|known| {
        // called by the program itself: likely at most, for a file in between could look the same
        let (p, _) = play().pauses(900.0, 1900.2);
        let mut p = p.stack(1900.2, SLEEP_CALL, &[NTDLL, BASE, SLEEPER, P, USER, P, BASE, NTDLL]);
        let v = p.ask();
        add_on(&v, "sleeper.dll", Likely);
        assert!(v.sure == Likely && v.how == How::OwnWait && v.chain.last().is_some_and(|l| l.on == "sleeper.dll"), "{v:#?}");
        assert!(p.blind().sure == Unsure || known && p.blind().culprit == Itself);
        // called by Windows, as an input method or an entry of the right-click menu is
        for by in [MSCTF, SHELL, USER] {
            let (p, _) = play().pauses(900.0, 1900.2);
            add_on(&p.stack(1900.2, SLEEP_CALL, &[NTDLL, BASE, SLEEPER, by, P, NTDLL]).ask(), "sleeper.dll", Certain);
            // it waits for a server of its own that never answers
            let (p, _) = play().pauses(900.0, 1900.2);
            add_on(&p.stack(1900.2, WAIT_CALL, &[NTDLL, BASE, SLEEPER, by, P, NTDLL]).ask(), "sleeper.dll", Certain);
        }
    });
}

#[test]
fn an_add_on_that_sleeps_in_short_pieces_is_named() {
    both(|_| {
        // the closer look begins 350 ms after the freeze
        for call in [SLEEP_CALL, WAIT_CALL] {
            let (p, ends) = play().pauses(15.8, 2200.0);
            let mut p = p.all(&ends, 1350.0, call, &[NTDLL, BASE, SLEEPER, P, USER, P, NTDLL]);
            add_on(&p.ask(), "sleeper.dll", Likely);
            assert_eq!(p.blind().sure, Unsure);
        }
    });
}

#[test]
fn an_add_on_that_computes_is_named() {
    for (file, least) in [(SLEEPER, Likely), (EVERY, Likely)] {
        let mut p = play();
        p.end = 2200.0;
        p.d.run(0, p.app, 1000.2, 2205.0, WAIT);
        for i in 0..850 {
            p = p.stack(1350.0 + i as f64, "", &[file, P, USER, P, NTDLL]);
        }
        add_on(&p.ask(), file.0.rsplit('\\').next().unwrap(), least);
        assert_eq!(p.blind().culprit, Itself);
        // half of it, or before the freeze: no
        let mut p = play();
        p.end = 2200.0;
        p.d.run(0, p.app, 1000.2, 2205.0, WAIT);
        for i in 0..850 {
            p = p.stack(1350.0 + i as f64, "", &[if i % 2 == 0 { file } else { P }, P, USER, P, NTDLL]);
        }
        let v = p.ask();
        assert!(v.sure == Unsure || v.culprit == Itself, "{v:#?}");
    }
}

#[test]
fn a_wait_for_an_own_thread_goes_to_whoever_works_there() {
    // asker.dll waits for a thread of the program itself, for one that cruncher.dll has started, for one of the program
    // that works in cruncher.dll, and for one in code without a file
    const CRUNCHER: (&str, PartOf) = ("C:\\Keys\\cruncher.dll", Others);
    let own = |v: &Verdict| v.culprit == Itself;
    let theirs = |v: &Verdict| matches!(&v.culprit, AddOn { module } if module.ends_with("cruncher.dll"));
    for (files, complete, whose, sure) in [
        (&[P, NTDLL][..], true, &own as &dyn Fn(&Verdict) -> bool, &[Certain][..]),
        (&[CRUNCHER, BASE, NTDLL], true, &theirs, &[Likely]),
        (&[CRUNCHER, P, NTDLL], true, &own, &[Likely, Unsure]),
        (&[CRUNCHER], false, &|v| own(v) || theirs(v), &[Likely, Unsure]),
        (&[], false, &own, &[Likely]),
        (&[NTDLL], true, &own, &[Likely]),
        (&[EVERY, NTDLL], true, &own, &[Likely, Unsure]),
    ] {
        let mut p = play();
        let worker = p.d.thread(p.app);
        p.d.wake(1000.1, worker, p.app).run(1, worker, 1000.3, 2200.0, WAIT).wake(2199.9, p.app, worker).run(0, p.app, 2200.1, 2205.0, WAIT);
        p.end = 2200.1;
        let mut p = p.stack(2200.1, WAIT_CALL, &[NTDLL, BASE, SLEEPER, P, USER, P, NTDLL]);
        let mut t = p.trace();
        for i in 0..850 {
            let modules = files.iter().map(|m| Module { file: p.d.text(m.0), part_of: m.1 }).collect();
            t.stacks.push(Stack { t: ms(1350.0 + i as f64), tid: worker, call: p.d.text(""), modules, complete });
        }
        t.stacks.sort_by_key(|s| s.t);
        t.strings = p.d.trace().strings;
        let v = look(&t, &Stall { victim: p.app, from: ms(1000.0), to: ms(2201.0) });
        assert!((whose(&v) || v.sure == Unsure) && sure.contains(&v.sure), "{files:?} {v:#?}");
    }
}

#[test]
fn a_sleep_in_code_without_a_file_is_the_programs() {
    // .NET and packed programs run code that belongs to no file; an unknown place ends the stack
    KNOWN.set(true);
    for (stack, complete) in [(&[NTDLL, BASE][..], false), (&[NTDLL, BASE], true), (&[], false)] {
        let (p, _) = play().pauses(900.0, 1900.2);
        let mut p = p.stack(1900.2, SLEEP_CALL, stack);
        p.stacks[0].3 = complete;
        let v = p.ask();
        assert!(v.culprit == Itself && v.sure == Likely, "{stack:?} {v:#?}");
        // but many short ones may be tries to get something
        let (p, ends) = play().pauses(50.0, 2200.0);
        let mut p = p.all(&ends, 1350.0, SLEEP_CALL, stack);
        p.stacks.iter_mut().for_each(|s| s.3 = complete);
        assert_eq!(p.ask().sure, Unsure);
    }
}

#[test]
fn a_long_sleep_of_its_own_is_its_own() {
    both(|known| {
        for stack in [&[NTDLL, BASE, P, USER, P, NTDLL][..], &[NTDLL, BASE, P, SLEEPER, P, NTDLL], &[NTDLL, EVERY, BASE, P, USER, P, NTDLL]] {
            let (p, _) = play().pauses(900.0, 1900.2);
            let mut p = p.stack(1900.2, SLEEP_CALL, stack);
            let v = p.ask();
            assert!(v.culprit == Itself && v.sure >= Likely, "{v:#?}");
            assert!(v.sure == if known { Certain } else { Likely }, "{v:#?}");
            // the recording may call it a sleep even if nobody looked closer: then an add-on may have called for it
            let v = p.blind();
            assert!(if known { v.culprit == Itself && v.sure == Likely } else { v.sure == Unsure }, "{v:#?}");
            // a time limit that ran out is no sleep: who should have answered?
            let (p, _) = play().pauses(900.0, 1900.2);
            assert_eq!(p.stack(1900.2, WAIT_CALL, stack).ask().sure, Unsure);
        }
    });
}

#[test]
fn a_file_that_only_passes_calls_on_is_not_named() {
    both(|_| {
        let innocent = |v: &Verdict| assert!(!matches!(v.culprit, AddOn { .. }) || v.sure == Unsure, "{v:#?}");
        let hook = ("C:\\Guard\\guard.dll", Others);
        for call in [SLEEP_CALL, WAIT_CALL] {
            for stack in [
                &[NTDLL, BASE, EVERY, P, USER, P, NTDLL][..], // it hooks Sleep in the program
                &[NTDLL, EVERY, BASE, P, USER, P, NTDLL],     // ... or one level deeper
                &[NTDLL, hook, BASE, P, USER, P, NTDLL],
                &[NTDLL, EVERY, P, NTDLL],
                &[NTDLL, BASE, EVERY, SHELL, P, NTDLL], // Windows' own part waited there, or an entry of the menu: not to be told
            ] {
                let (p, _) = play().pauses(900.0, 1900.2);
                innocent(&p.stack(1900.2, call, stack).ask());
                let (p, ends) = play().pauses(50.0, 2200.0);
                innocent(&p.all(&ends, 1350.0, call, stack).ask());
            }
            // but an input method that Windows calls is named, although it is loaded everywhere
            let (p, _) = play().pauses(900.0, 1900.2);
            add_on(&p.stack(1900.2, call, &[NTDLL, BASE, ("C:\\Windows\\System32\\words.ime", Everywhere), MSCTF, USER, P, NTDLL]).ask(), "words.ime", Likely);
            // and the guilty one is found behind the hook
            let (p, _) = play().pauses(900.0, 1900.2);
            add_on(&p.stack(1900.2, call, &[NTDLL, EVERY, BASE, SLEEPER, SHELL, P, NTDLL]).ask(), "sleeper.dll", Certain);
        }
        // the outer end is missing, as always in .NET: whoever called the add-on is not known, but it called Sleep itself
        for (stack, named) in [(&[NTDLL, BASE, SLEEPER][..], true), (&[NTDLL, BASE, SLEEPER, SHELL], true), (&[NTDLL, hook], false), (&[NTDLL, hook, BASE], false), (&[NTDLL, BASE, EVERY], false), (&[NTDLL, EVERY], false)] {
            let (p, _) = play().pauses(900.0, 1900.2);
            let mut p = p.stack(1900.2, SLEEP_CALL, stack);
            p.stacks[0].3 = false;
            let v = p.ask();
            if named {
                assert!(matches!(&v.culprit, AddOn { module } if module.ends_with("sleeper.dll")) && v.sure == Likely, "{v:#?}");
            } else {
                innocent(&v);
            }
        }
    });
}

#[test]
fn a_cause_of_its_own_goes_first() {
    // the add-on waits for a lock that another program has, or for the disk: that is what it was
    let mut p = play();
    let holder = p.d.program("holder.exe");
    p.d.run(1, holder, 900.0, 2200.0, WAIT).wake(2199.9, p.app, holder).run(0, p.app, 2200.1, 2205.0, WAIT);
    p.end = 2200.1;
    let mut p = p.stack(2200.1, WAIT_CALL, &[NTDLL, BASE, SLEEPER, SHELL, P, NTDLL]);
    let v = p.ask();
    assert_eq!(v, p.blind());
    assert!(matches!(&v.culprit, Program { name, .. } if name == "holder.exe"), "{v:#?}");
}

#[test]
fn stacks_of_another_moment_or_thread_change_nothing() {
    both(|_| {
        let (p, _) = play().pauses(900.0, 1900.2);
        let blamed = &[NTDLL, BASE, SLEEPER, SHELL, P, NTDLL];
        let mut p = p.stack(999.0, SLEEP_CALL, blamed).stack(1500.0, SLEEP_CALL, blamed).stack(1900.1, SLEEP_CALL, blamed).stack(1903.0, "", blamed).stack(2500.0, SLEEP_CALL, blamed);
        let v = p.ask();
        assert!(v == p.blind() || v.sure == Unsure, "{v:#?}");
        let mut t = p.trace();
        t.stacks.retain(|s| s.t == ms(1900.1));
        t.stacks.iter_mut().for_each(|s| (s.t, s.tid) = (ms(1900.2), 7777));
        let v = look(&t, &Stall { victim: p.app, from: ms(1000.0), to: ms(1901.2) });
        assert_eq!(v, p.blind());
    });
}

/// app.exe tries to open a file every 50 ms, and holder.exe has it open. The last try before the end is the last refusal
/// (`LAST`); the one at the end goes well.
const LAST: f64 = f64::INFINITY;
fn locked(end: f64, seen: (f64, f64), holder: impl Fn(&mut Play) -> Pid) -> Play {
    let (mut p, ends) = play().pauses(50.0, end);
    let pid = holder(&mut p);
    p.refused = vec![(seen.0, seen.1.min(ends[ends.len() - 2] + 0.1), "C:\\Work\\report.docx", pid)];
    p.all(&ends, 1350.0, SLEEP_CALL, &[NTDLL, BASE, P, USER, P, NTDLL])
}

#[test]
fn the_holder_of_a_file_is_named() {
    both(|_| {
        for (end, from) in [(2200.0, 1400.0), (1900.0, 1400.0), (3500.0, 1420.0)] {
            // it sleeps, works, or does nothing at all with the file open
            for what in 0..3 {
                let mut p = locked(end, (from, LAST), |p| {
                    let h = p.d.program("holder.exe");
                    match what {
                        0 => drop(p.d.run(1, h, 900.0, 900.5, WAIT).woken_by(end - 20.0, h, Waker::Timer).run(1, h, end - 20.0, end - 19.5, WAIT)),
                        1 => drop(p.d.run(1, h, 900.0, end - 19.5, WAIT)),
                        _ => {}
                    }
                    h
                });
                expect(&p.ask(), "holder.exe", How::HeldLock, Likely);
                let v = p.blind();
                assert_eq!(v.sure, Unsure, "{v:#?}");
            }
        }
    });
}

#[test]
fn every_try_may_have_short_waits_of_its_own() {
    // ReplaceFile opens three files each time: two waits of 0.3 ms, then the pause. The closer look begins in the middle.
    for before in [false, true] {
        let mut p = play();
        let h = p.d.program("holder.exe");
        p.d.run(1, h, 900.0, 900.5, WAIT);
        let (mut t, mut ends) = (1000.2, vec![]);
        while t < 2300.0 {
            // before 1370 it does something else, with pauses of its own: 5 ms each (and once, by chance, a long one)
            let other = before && t < 1370.0;
            for pause in if other && t < 1001.0 { vec![50.0] } else if other { vec![5.0; 11] } else { vec![0.3, 0.3, 50.0] } {
                t += pause;
                p.d.woken_by(t - 0.02, p.app, Waker::Timer).run(0, p.app, t, t + 0.1, if pause == 0.3 { WAIT } else { SLEEP });
                t += 0.1;
            }
            ends.push(t - 0.1);
        }
        p.d.woken_by(t + 49.9, p.app, Waker::Timer).run(0, p.app, t + 50.0, t + 55.0, WAIT);
        p.end = t + 50.0;
        p.refused = vec![(1370.0, t - 50.5, "C:\\Work\\report.docx", h)];
        let v = p.all(&ends, 1370.0, SLEEP_CALL, &[NTDLL, BASE, P, USER, P, NTDLL]).ask();
        assert!(name(&v.culprit) == "holder.exe" && v.how == How::HeldLock && (v.sure >= Likely) != before, "{before} {v:#?}");
        let took: Ns = v.shares.iter().filter(|s| s.0 == v.culprit).map(|s| s.1).sum();
        assert!(!before || took < ms(1020.0), "{v:#?}");
    }
}

#[test]
fn a_pause_that_ends_one_tick_of_the_clock_later_is_the_same_pause() {
    // It tries every 15 ms. Windows' clock ticks every 15.6 ms, so a pause takes one tick or two. The look begins in the middle.
    // And the opposite: before the look it paused for something else, for longer.
    for (every, other, sure) in [(4, 0.0, true), (2, 0.0, true), (3, 5.0, false), (3, 60.0, false), (3, 125.0, false)] {
        let mut p = play();
        let h = p.d.program("holder.exe");
        p.d.run(1, h, 900.0, 900.5, WAIT);
        let (mut t, mut ends, mut k) = (1000.2, vec![], 0);
        while t < 1950.0 {
            k += 1;
            t += if t < 1470.0 && other > 0.0 { other } else if k % every == 0 { 31.23 } else { 15.6 };
            p.d.woken_by(t - 0.02, p.app, Waker::Timer).run(0, p.app, t, t + 0.05, SLEEP);
            ends.push(t);
            t += 0.05;
        }
        p.d.woken_by(t + 15.58, p.app, Waker::Timer).run(0, p.app, t + 15.6, t + 20.0, WAIT);
        p.end = t + 15.6;
        let from = ends.iter().find(|x| **x > 1470.0).unwrap() + 0.02;
        p.refused = vec![(from, t - 0.02, "C:\\Work\\report.docx", h)];
        let v = p.all(&ends, 1500.0, SLEEP_CALL, &[NTDLL, BASE, P, USER, P, NTDLL]).ask();
        assert!(if sure { name(&v.culprit) == "holder.exe" && v.how == How::HeldLock && v.sure >= Likely } else { v.sure == Unsure }, "{every} {other} {v:#?}");
    }
}

#[test]
fn the_holder_that_waits_for_somebody_is_not_the_end() {
    both(|_| {
        let mut p = locked(2200.0, (1400.0, LAST), |p| {
            let (h, slow) = (p.d.program("holder.exe"), p.d.program("slow.exe"));
            p.d.run(1, h, 900.0, 990.0, WAIT).wake(989.0, slow, h).run(2, slow, 989.1, 2180.0, WAIT).wake(2179.9, h, slow).run(1, h, 2180.0, 2180.5, WAIT);
            h
        });
        let v = p.ask();
        assert!(name(&v.culprit) == "slow.exe" || v.sure == Unsure, "{v:#?}");
        assert!(v.chain.iter().any(|l| l.on == "holder.exe"), "{v:#?}");
    });
}

#[test]
fn a_file_of_its_own_that_it_cannot_open_is_its_own_fault() {
    both(|_| {
        let v = locked(2200.0, (1400.0, LAST), |p| p.app).ask();
        assert!(v.culprit == Itself && v.sure >= Likely, "{v:#?}");
    });
}

#[test]
fn many_short_pauses_without_a_known_holder_are_not_sure() {
    both(|_| {
        // two programs have the file, or it is replaced and not opened: nothing says so
        let mut p = locked(2200.0, (1400.0, LAST), |_| 0);
        p.refused.clear();
        assert_eq!(p.ask().sure, Unsure);
    });
}

#[test]
fn a_holder_that_let_go_long_before_is_not_named() {
    both(|_| {
        // the file was free after 1600, and the program went on pausing for some other reason; or it was refused before the freeze
        for seen in [(1400.0, 1600.0), (500.0, 900.0), (2300.0, 2900.0)] {
            let v = locked(2200.0, seen, |p| p.d.program("holder.exe")).ask();
            assert!(v.sure == Unsure || name(&v.culprit) != "holder.exe", "{seen:?} {v:#?}");
        }
        // refused only while it slept for something else in between
        let (mut p, _) = play().pauses(1200.0, 2200.0);
        let h = p.d.program("holder.exe");
        p.refused = vec![(1000.1, 2200.1, "C:\\Work\\report.docx", h)];
        let v = p.ask();
        assert!(v.sure == Unsure || name(&v.culprit) != "holder.exe", "{v:#?}");
    });
}

#[test]
fn a_refused_file_of_another_thread_changes_nothing() {
    both(|_| {
        let mut p = locked(2200.0, (1400.0, LAST), |p| p.d.program("holder.exe"));
        let mut t = p.trace();
        t.refused[0].tid = 4242;
        t.stacks.clear();
        let v = look(&t, &Stall { victim: p.app, from: ms(1000.0), to: ms(2201.0) });
        assert_eq!(v, p.blind());
    });
}

/// Memory is short. `notes`: name, process number, GB now, GB before.
fn eater(notes: &[(&str, Pid, u64, Option<u64>)]) -> Option<String> {
    let mut d = Draw::new(2);
    let app = d.program("app.exe");
    for i in 0..30 {
        let t = 10.0 * i as f64;
        d.run(0, app, t, t + 0.2, Off::Wait(Why::PageIn)).disk(app, t + 0.1, t + 10.0, 4).fault(app, t + 0.1, t + 10.0, Some("C:\\pagefile.sys")).interrupt(t + 10.0, app);
    }
    d.run(0, app, 300.0, 301.0, WAIT);
    let mut t = d.trace();
    t.memory = notes.iter().map(|n| MemoryUse { pid: n.1, name: n.0.into(), now: n.2 << 28, before: n.3.map(|b| b << 28) }).collect();
    let v = check(&explain_with_notes(&t, &Stall { victim: app, from: 0, to: ms(301.0) }, 77).0);
    let Memory { biggest } = &v.culprit else { panic!("{v:#?}") };
    assert!(v.sure >= Likely && v.shares.iter().all(|s| !matches!(&s.0, Memory { biggest: b } if b != biggest)), "{v:#?}");
    biggest.clone()
}

#[test]
fn who_took_the_memory_is_told_only_if_it_is_clear() {
    // in quarters of a GB
    let some = |n: &str| Some(n.to_string());
    assert_eq!(eater(&[("eater.exe", 1, 30, Some(4)), ("app.exe", 2, 4, Some(4)), ("mail.exe", 3, 6, Some(5))]), some("eater.exe"));
    // all its processes together, and one that is new
    assert_eq!(eater(&[("web.exe", 1, 6, Some(4)), ("WEB.exe", 2, 6, Some(4)), ("web.exe", 4, 5, None), ("mail.exe", 3, 9, Some(6))]).map(|n| n.to_lowercase()), some("web.exe"));
    assert_eq!(eater(&[("new.exe", 1, 12, None), ("mail.exe", 3, 9, Some(8))]), some("new.exe"));
    // always been large; got smaller; two that grew alike; grew most, but hardly
    assert_eq!(eater(&[("large.exe", 1, 50, Some(50)), ("mail.exe", 3, 9, Some(8))]), None);
    assert_eq!(eater(&[("large.exe", 1, 30, Some(50)), ("mail.exe", 3, 9, Some(9))]), None);
    assert_eq!(eater(&[("one.exe", 1, 20, Some(4)), ("two.exe", 3, 20, Some(4))]), None);
    assert_eq!(eater(&[("large.exe", 1, 50, Some(47)), ("mail.exe", 3, 9, Some(9))]), None);
    // nobody took a note before, nobody looked at all, it has no name, or it is Hitchhound itself
    assert_eq!(eater(&[("eater.exe", 1, 30, None), ("mail.exe", 3, 6, None)]), None);
    assert_eq!(eater(&[]), None);
    assert_eq!(eater(&[("", 1, 30, Some(4)), ("mail.exe", 3, 6, Some(5))]), None);
    assert_eq!(eater(&[("hitchhound.exe", 1, 30, Some(4)), ("mail.exe", 3, 6, Some(5))]), None);
    assert_eq!(eater(&[("renamed.exe", 77, 30, Some(4)), ("mail.exe", 3, 6, Some(5))]), None);
    // numbers that cannot be
    assert_eq!(eater(&[("one.exe", 1, u64::MAX >> 28, Some(0)), ("two.exe", 3, u64::MAX >> 28, Some(0))]), None);
}

#[test]
fn a_little_growth_took_nobodys_memory() {
    // app.exe gets its pages back out of the page file. scan.exe took 246 MB, or 5 GB, of 16 GB; plenty is free again, or a sixth, or hardly any
    let gb = 1u64 << 30;
    for free in [14_900, 2_700, 60] {
        for (took, named) in [(gb * 246 / 1024, None), (gb, None), (5 * gb, Some("scan.exe".to_string()))] {
            let mut d = Draw::new(4);
            let (app, scan) = (d.program("app.exe"), d.program("scan.exe"));
            d.driver(3, 1.0, 1.1, "storport.sys").run(3, scan, 0.0, 1.0, SLEEP).loads(0, app, 1000.0, 45, 5.0, "C:\\pagefile.sys").run(0, app, 1270.0, 1271.0, WAIT).free(free, 16_384);
            let mut t = d.trace();
            t.memory = vec![MemoryUse { pid: 1, name: "scan.exe".into(), now: took + gb / 20, before: Some(gb / 20) }, MemoryUse { pid: 2, name: "app.exe".into(), now: gb, before: Some(gb) }];
            let v = lagcam_core::explain(&t, &Stall { victim: app, from: ms(1000.0), to: ms(1270.5) });
            assert_eq!(v.culprit, Culprit::Memory { biggest: named }, "{free} {took} {v:#?}");
        }
    }
}

/// Memory is short. The one who took it is thrown out itself and keeps the disk busy, Windows writes pages away, and app.exe
/// waits for its pages behind them. Nothing in a Windows recording names the swap file.
fn shortage(free: u64, eater: &str, grew: bool, eater_pages: bool) -> Verdict {
    let mut d = Draw::new(4);
    let (app, big, windows) = (d.program("app.exe"), d.program(eater), d.kernel("System"));
    d.free(free, 16_384).driver(3, 1.0, 1.05, "storport.sys");
    for i in 0..10 {
        // before that a page takes 1 ms; the program has been there for long
        let t = 5.0 + 20.0 * i as f64;
        d.run(0, app, t, t + 0.2, IO).disk(app, t + 0.1, t + 1.1, 16).interrupt(t + 1.1, app).run(0, app, t + 1.15, t + 1.3, WAIT).woken_by(t + 19.95, app, Waker::Timer);
    }
    for i in 0..60 {
        let t = 1000.0 + 20.0 * i as f64;
        d.run(0, app, t, t + 0.5, WAIT).disk(app, t + 0.4, t + 19.8, 16).fault(app, t + 0.4, t + 19.8, None).interrupt(t + 19.8, app);
        for k in 0..4 {
            d.disk(big, t + 5.0 * k as f64, t + 10.0 + 5.0 * k as f64, 1024).disk(windows, t + 5.0 * k as f64, t + 9.0 + 5.0 * k as f64, 512);
        }
        d.run(1, big, t, t + 1.0, IO).interrupt(t + 18.0, big);
        if eater_pages {
            d.fault(big, t + 1.0, t + 18.0, None);
        }
    }
    d.run(0, app, 2200.0, 2205.0, WAIT);
    let mut t = d.trace();
    let gb = 1 << 30;
    let was = if grew { 1 } else { 9 };
    t.memory = vec![MemoryUse { pid: 1, name: eater.into(), now: 9 * gb, before: Some(was * gb) }, MemoryUse { pid: 2, name: "app.exe".into(), now: gb, before: Some(gb) }];
    look(&t, &Stall { victim: app, from: ms(1000.0), to: ms(2200.0) })
}

#[test]
fn whoever_is_busy_with_the_shortage_is_part_of_it() {
    for free in [0, 190, 273] {
        let v = shortage(free, "eater.exe", true, true);
        assert!(v.culprit == Memory { biggest: Some("eater.exe".into()) } && v.sure == Likely, "{free} {v:#?}");
    }
    assert_eq!(shortage(0, "eater.exe", false, true).culprit, Memory { biggest: None });
}

#[test]
fn a_copier_during_a_shortage_is_no_part_of_it() {
    for free in [0, 273] {
        let v = shortage(free, "copier.exe", false, false);
        assert!(v.sure == Unsure || name(&v.culprit) == "copier.exe", "{v:#?}");
    }
    // plenty of memory: then it is a flood, whoever grew
    let v = shortage(9_000, "copier.exe", true, false);
    assert!(name(&v.culprit) == "copier.exe" || v.sure == Unsure, "{v:#?}");
}

/// app.exe opens a file and waits 4 s for it in `drivers`; a thread of Windows (or `waker`) ends the wait. `disk`: threads of
/// Windows wait for the disk of this computer meanwhile.
fn far(drivers: &[&'static str], waker: &str, disk: bool) -> Verdict {
    let mut p = play();
    let system = p.d.kernel("System");
    let by = if waker == "System" { system } else { p.d.program(waker) };
    let odd = p.d.program("agent.exe");
    p.d.run(1, system, 990.0, 990.5, WAIT).run(2, odd, 995.0, 995.5, WAIT);
    // agent.exe talks to Windows meanwhile, as programs do
    for i in 0..30 {
        let t = 1100.0 + 100.0 * i as f64;
        p.d.interrupt(t, odd).run(2, odd, t + 0.1, t + 0.5, WAIT).wake(t + 0.4, system, odd).run(1, system, t + 0.5, t + 0.8, WAIT);
        if disk {
            p.d.disk(system, t + 0.6, t + 90.0, 64);
        }
    }
    p.d.interrupt(5000.0, by).run(1, by, 5000.1, 5000.5, WAIT).wake(5000.4, p.app, by).run(0, p.app, 5000.6, 5010.0, WAIT);
    p.end = 5000.6;
    let mut stack: Vec<(&'static str, PartOf)> = drivers.iter().map(|m| (*m, Windows)).collect();
    stack.extend([NTDLL, BASE, P]);
    p.stack(5000.6, "NtCreateFile", &stack).ask()
}

#[test]
fn a_wait_for_a_file_on_another_computer_shows_in_the_stack() {
    const MUP: &str = "\\SystemRoot\\System32\\drivers\\mup.sys";
    const FLT: &str = "\\SystemRoot\\System32\\drivers\\FLTMGR.SYS";
    for drivers in [&[MUP, FLT, "C:\\Windows\\System32\\drivers\\dfsc.sys", MUP, FLT][..], &[FLT, MUP, FLT], &["C:\\Windows\\System32\\drivers\\mrxsmb20.sys", MUP], &["rdbss.sys"]] {
        let v = far(drivers, "System", false);
        assert!(v.culprit == Network && v.sure == Certain, "{drivers:?} {v:#?}");
        // The threads of Windows waited for a disk of this computer all the time: the folder may be on this one.
        let v = far(drivers, "System", true);
        assert!(v.sure == Unsure, "{drivers:?} {v:#?}");
        // a program ended it: whatever that is, it is not known to be the network
        assert!(far(drivers, "guard.exe", false).culprit != Network, "{drivers:?}");
    }
    // another driver has the request: a virus scanner before it, or a disk of this computer
    for drivers in [&["C:\\Windows\\System32\\drivers\\WdFilter.sys", FLT, MUP][..], &["ntfs.sys", FLT], &[FLT], &[]] {
        assert!(far(drivers, "System", false).culprit != Network, "{drivers:?}");
    }
}
