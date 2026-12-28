//! The checks, in groups that run on machines of their own. Every "nothing is left" check first makes sure that
//! the same look does find something while the program runs.
use super::os::*;
use super::stage::*;
use std::process::Command;
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Storage::FileSystem::*;
use windows_sys::Win32::System::SystemInformation::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

pub const GROUPS: [&str; 16] = ["basic", "kill", "twins", "sessions", "beside", "disk", "loss", "long", "reuse", "names", "misc", "film", "rows", "guard", "home", "days"];
const CAUSES: [&str; 4] = ["sleep", "spin", "held", "hog"];

fn run(program: &str, args: &[&str]) -> (i32, String) {
    match Command::new(program).args(args).output() {
        Ok(o) => (o.status.code().unwrap_or(-1), format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)).replace(['\r', '\n'], " ").chars().filter(|c| *c != '\0').take(20_000).collect()),
        Err(e) => (-1, e.to_string()),
    }
}

/// `n` freezes of each cause, judged.
fn rounds(s: &mut Stage, w: &Watch, v: &mut Victim, causes: &[&str], n: usize, ms: u64, what: &str) -> Sum {
    let mut sum = Sum::default();
    for i in 0..n {
        for c in causes {
            let t = s.freeze(v, c, ms, &format!("{}{}.exe", c.replace('-', ""), i % 5), 4000);
            w.said(&t, 8000, &mut sum, &format!("{what} {c}"));
            sleep(700);
        }
    }
    sum
}

pub fn group(name: &str, lagcam: &str) -> bool {
    urgent();
    no_privileges();
    let mut r = Report { passed: 0, failed: 0, started: Instant::now() };
    let mut s = Stage::new(lagcam);
    s.sweep();
    println!("GROUP {name}: {} processors, administrator: {}, {} recordings running", processors(), elevated(), sessions().len());
    match name {
        "basic" => basic(&mut s, &mut r),
        "kill" => killed(&mut s, &mut r),
        "twins" => twins(&mut s, &mut r),
        "sessions" => places(&mut s, &mut r),
        "beside" => beside(&mut s, &mut r),
        "disk" => disk(&mut s, &mut r),
        "loss" => loss(&mut s, &mut r),
        "long" => long(&mut s, &mut r),
        "reuse" => reuse(&mut s, &mut r),
        "names" => names(&mut s, &mut r),
        "misc" => misc(&mut s, &mut r),
        "film" => film(&mut s, &mut r),
        "rows" => rows(&mut s, &mut r),
        "guard" => guard(&mut s, &mut r),
        "home" => home(&mut s, &mut r),
        "days" => days(&mut s, &mut r),
        _ => r.check("group", false, format!("there is no group {name}")),
    }
    s.sweep();
    println!("GROUP {name}: {} passed, {} failed", r.passed, r.failed);
    r.failed == 0
}

/// Starts the program or notes a failure.
fn go(s: &mut Stage, r: &mut Report, name: &str, more: &[&str]) -> Option<Watch> {
    match s.watch(more) {
        Ok(w) => Some(w),
        Err(e) => {
            r.check(name, false, format!("the program did not start: {e}"));
            None
        }
    }
}

/// Ends it politely; afterwards nothing may be left.
fn clean_end(s: &Stage, r: &mut Report, name: &str, w: Watch) {
    let before = s.left();
    let code = w.quit();
    let mut left = s.left();
    for _ in 0..20 {
        if left.is_empty() {
            break;
        }
        sleep(100); // a helper may still be on its way out
        left = s.left();
    }
    let seen = before.matches("recording").count();
    r.check(name, code == Some(0) && left.is_empty() && seen > 0, format!("exit={code:?} recordings_seen_before={seen} left=[{left}]"));
}

/// Judged freezes: nothing wrong, and enough answers that the check means something.
fn judged(r: &mut Report, name: &str, sum: &Sum, at_least: u32) {
    r.check(name, sum.wrong == 0 && sum.answered() >= at_least, format!("{} wanted_answers={at_least}", sum.text()));
}

fn basic(s: &mut Stage, r: &mut Report) {
    r.step("four causes, three times each, nothing in the way");
    let mut v = s.victim("victim.exe");
    let Some(w) = go(s, r, "basic", &[]) else { return };
    v.grow_up();
    println!("  in front: {}", v.front());
    let sum = rounds(s, &w, &mut v, &CAUSES, 3, 700, "basic");
    r.check("basic-every-freeze-answered", sum.silent == 0 && sum.wrong == 0, sum.text());
    r.check("basic-right-names", sum.wrong == 0 && sum.right >= 8, sum.text());
    clean_end(s, r, "basic-clean-end", w);

    // The judge itself: told the wrong truth, it must say "wrong".
    let line = r#"{"t":"stall","victim":{"name":"a.exe","pid":1,"tid":2},"culprit":"program","name":"b.exe","pid":3,"how":"HeldLock","sure":"Likely"}"#;
    let seen = [judge(line, "b.exe") == Said::Right, matches!(judge(line, "c.exe"), Said::Wrong(_)), judge(&line.replace("Likely", "Unsure"), "c.exe") == Said::Unsure];
    r.check("judge-can-fail", seen == [true; 3], format!("{seen:?}"));

    ordinary_user(s, r);
}

fn ordinary_user(s: &mut Stage, r: &mut Report) {
    r.step("without administrator rights");
    let out = format!("{}\\limited.txt", s.dir);
    let me = s.actor("whoami2.exe");
    let _ = run_limited(&format!("\"{me}\" act admin"), &out, 10_000);
    let who = std::fs::read_to_string(&out).unwrap_or_default().trim().to_string();
    println!("  the test really runs as: {who}");
    for what in ["check", "watch --seconds 5", "record --seconds 2 --out C:\\r\\x.etl"] {
        let start = Instant::now();
        let got = run_limited(&format!("\"{}\" {what}", s.lagcam), &out, 20_000);
        let said = std::fs::read_to_string(&out).unwrap_or_default().replace(['\r', '\n'], " ");
        let code = got.clone().ok().flatten().unwrap_or(0xFFFF);
        // codes from 0xC0000000 on are crashes
        let good = who == "ordinary user" && code != 0 && code < 0xC000_0000 && code != 0xFFFF && said.to_lowercase().contains("administrator") && s.left().is_empty();
        r.check(&format!("no-rights-{}", what.split(' ').next().unwrap()), good, format!("result={got:?} seconds={:.1} left=[{}] said: {}", start.elapsed().as_secs_f64(), s.left(), said.chars().take(220).collect::<String>()));
    }
    let (code, said) = run(&s.lagcam, &["check"]);
    r.check("rights-check-works", code == 0, format!("exit={code} {said}"));
}

/// Kills the program at a moment chosen by `when`, starts it again and looks what is left.
fn killed(s: &mut Stage, r: &mut Report) {
    let mut v = s.victim("victim.exe");
    v.grow_up();
    v.front();

    r.step("killed while recording");
    let Some(w) = go(s, r, "killed-while-recording", &[]) else { return };
    kill(w.p.pid);
    let after_kill = s.left();
    let Some(w) = go(s, r, "killed-while-recording", &[]) else { return };
    let sum = rounds(s, &w, &mut v, &["sleep", "held"], 1, 700, "after a kill");
    r.check("killed-while-recording", after_kill.contains("recording") && sum.wrong == 0 && sum.answered() == 2, format!("left_by_kill=[{after_kill}] then {}", sum.text()));
    clean_end(s, r, "killed-while-recording-clean-end", w);

    for moment in ["saving", "explaining"] {
        r.step(&format!("killed while {moment}"));
        let (mut hits, mut started, mut files, mut stayed) = (0, 0, 0, 0);
        let tries = 8;
        let mut left = String::new();
        for i in 0..tries {
            let Some(w) = go(s, r, &format!("killed-while-{moment}"), &[]) else { return };
            started += 1;
            if i > 0 && leftovers().iter().any(|f| f.0.ends_with(".etl")) {
                stayed += 1;
            }
            sleep(1500);
            v.ready();
            v.p.tell("sleep 500");
            let end = Instant::now() + Duration::from_secs(8);
            while Instant::now() < end {
                let now = match moment {
                    "saving" => leftovers().iter().any(|f| f.0.ends_with(".etl")),
                    _ => !w.helpers().is_empty(),
                };
                if now {
                    if moment == "explaining" {
                        sleep(i as u64 * 40);
                    }
                    let helped = !w.helpers().is_empty();
                    kill(w.p.pid);
                    hits += (moment == "explaining" || !helped) as u32;
                    break;
                }
            }
            v.truth(3000);
            files += leftovers().iter().any(|f| f.0.ends_with(".etl")) as u32;
            sleep(300);
        }
        // a helper whose program is gone has to end by itself
        let end = Instant::now() + Duration::from_secs(10);
        while processes().iter().any(|p| p.name.eq_ignore_ascii_case("lagcam.exe")) && Instant::now() < end {
            sleep(100);
        }
        let orphans = processes().iter().filter(|p| p.name.eq_ignore_ascii_case("lagcam.exe")).count();
        let Some(w) = go(s, r, &format!("killed-while-{moment}"), &[]) else { return };
        let sum = rounds(s, &w, &mut v, &["sleep", "held"], 1, 700, "after a kill");
        r.check(&format!("killed-while-{moment}"), hits >= 4 && orphans == 0 && sum.wrong == 0 && sum.answered() == 2, format!("kills={started} at_the_right_moment={hits} files_left_by_kill={files} orphans={orphans} then {}", sum.text()));
        r.check(&format!("killed-while-{moment}-old-file-goes-at-start"), files > 0 && stayed == 0, format!("files_left_by_kill={files} still_there_after_next_start={stayed}"));
        left += &s.left();
        println!("  before the clean end: {left}");
        clean_end(s, r, &format!("killed-while-{moment}-clean-end"), w);
    }

    r.step("only the helper is killed");
    let Some(mut w) = go(s, r, "helper-killed", &[]) else { return };
    sleep(1500);
    v.ready();
    v.p.tell("sleep 500");
    let end = Instant::now() + Duration::from_secs(8);
    let mut hit = 0;
    while hit == 0 && Instant::now() < end {
        for h in w.helpers() {
            hit += kill(h) as u32;
        }
    }
    v.truth(3000);
    sleep(1500);
    let told = w.lines().iter().filter(|l| l.contains("\"t\":\"error\"")).count();
    let sum = rounds(s, &w, &mut v, &["held"], 1, 700, "after the helper died");
    r.check("helper-killed", hit == 1 && told >= 1 && w.alive() && sum.wrong == 0 && sum.answered() == 1, format!("killed={hit} errors_in_log={told} then {}", sum.text()));
    clean_end(s, r, "helper-killed-clean-end", w);
}

fn twins(s: &mut Stage, r: &mut Report) {
    let mut v = s.victim("victim.exe");
    r.step("a second one beside the first");
    let Some(mut w) = go(s, r, "second-copy", &[]) else { return };
    let start = Instant::now();
    let second = s.watch(&[]);
    let refused = second.is_err();
    let said = second.err().unwrap_or("it started".into());
    let mut others = String::new();
    for c in [vec!["check"], vec!["record", "--seconds", "1", "--out", "C:\\r\\y.etl"]] {
        let (code, t) = run(&s.lagcam, &c);
        others += &format!("{}: exit={code} {t}; ", c[0]);
    }
    v.grow_up();
    v.front();
    let sum = rounds(s, &w, &mut v, &["sleep", "held"], 1, 700, "beside a second copy");
    r.check("second-copy", refused && said.contains("still running") && w.alive() && sum.wrong == 0 && sum.answered() == 2, format!("seconds={:.1} said: {said} | {others} | first: {}", start.elapsed().as_secs_f64(), sum.text()));
    clean_end(s, r, "second-copy-clean-end", w);

    r.step("two started at the same moment, ten times");
    let (mut one, mut none, mut both) = (0, 0, 0);
    for _ in 0..10 {
        let mut a: Vec<_> = (0..2).filter_map(|_| Player::start(&s.lagcam, &["watch", "--always"]).ok()).collect();
        let ready = a.iter().filter(|p| p.line("ready", 6000).is_some()).count();
        match ready {
            0 => none += 1,
            1 => one += 1,
            _ => both += 1,
        }
        a.iter_mut().for_each(|p| p.kill());
    }
    r.check("two-at-once", one == 10, format!("exactly_one={one} none={none} both={both}"));
    s.sweep();

    r.step("the installed program and a test command together");
    match s.program("tray", &[]) {
        Err(e) => r.check("tray-and-watch", false, format!("the tray program did not start: {e}")),
        Ok(mut t) => {
            if let Some(w) = go(s, r, "tray-and-watch", &[]) {
                v.front();
                let mut a = Sum::default();
                let mut b = Sum::default();
                for c in ["sleep", "held", "sleep", "held"] {
                    v.front();
                    let truth = s.freeze(&mut v, c, 700, "keeper.exe", 3000);
                    w.said(&truth, 8000, &mut a, c);
                    t.said(&truth, 3000, &mut b, c);
                    sleep(500);
                }
                r.check("tray-and-watch", a.wrong + b.wrong == 0 && a.answered() >= 3 && b.answered() >= 3, format!("watch: {} | tray: {}", a.text(), b.text()));
                let code = w.quit();
                r.check("watch-ends-tray-stays", code == Some(0) && t.alive() && sessions().iter().filter(|s| ours(&s.name)).count() == 2, format!("exit={code:?} recordings={}", s.left()));
            }
            // last, because it opens the history in the browser, which then is the window in front
            let again = Player::start(&s.lagcam, &["tray"]).ok().and_then(|mut p| p.ended(8000));
            r.check("second-tray", again == Some(0) && t.alive(), format!("second_exit={again:?} first_alive={}", t.alive()));
            clean_end(s, r, "tray-clean-end", t);
        }
    }

    r.step("somebody logs off");
    match s.program("tray", &[]) {
        Err(e) => r.check("log-off", false, e),
        Ok(t) => {
            let before = sessions().iter().filter(|s| ours(&s.name)).count();
            let h = hub_window(t.p.pid);
            let asked = send(h, WM_QUERYENDSESSION, 0, 0x8000_0000u32 as i32 as isize, 5000);
            let told = send(h, WM_ENDSESSION, 1, 0x8000_0000u32 as i32 as isize, 5000);
            kill(t.p.pid); // Windows does not wait longer either
            let left = s.left();
            r.check("log-off", before == 2 && asked && told && left.is_empty(), format!("recordings_before={before} answered={asked},{told} left=[{left}]"));
        }
    }
    s.sweep();

    r.step("a copy in another log-on session takes the recording over in the middle of a freeze");
    let log = "C:\\r\\system.jsonl";
    let made = run("schtasks", &["/create", "/f", "/ru", "SYSTEM", "/sc", "once", "/st", "00:00", "/tn", "rough-other", "/tr", &format!("{} watch --always --seconds 6 --log {log}", s.lagcam)]);
    if let Some(mut w) = go(s, r, "other-session", &[]) {
        v.front();
        let mut sum = Sum::default();
        let mut runs = 0;
        for i in 0..3 {
            let _ = std::fs::remove_file(log);
            v.front();
            sleep(500);
            let m = format!("takeover{i}");
            let k = Player::start(&s.actor("keeper.exe"), &["act", "holder", &m, "3500", "sleep", "3000"]).unwrap();
            k.line("held", 5000);
            v.ready();
            v.p.tell(&format!("lock {m}"));
            sleep(1000);
            run("schtasks", &["/run", "/tn", "rough-other"]);
            let mut t = v.truth(15_000);
            t.who = "keeper.exe".into();
            w.said(&t, 8000, &mut sum, "taken over");
            runs += std::fs::read_to_string(log).is_ok_and(|t| t.contains("state")) as u32;
            sleep(6000);
        }
        let after = rounds(s, &w, &mut v, &["held", "held"], 1, 700, "after the take-over");
        r.check("other-session-never-wrong", runs >= 2 && sum.wrong + after.wrong == 0 && w.alive(), format!("other_copy_ran={runs} setup={made:?} during: {} | after: {}", sum.text(), after.text()));
        r.check("other-session-recovers", after.answered() >= 1, after.text());
        w.p.kill();
    }
    run("schtasks", &["/delete", "/f", "/tn", "rough-other"]);
}

fn places(s: &mut Stage, r: &mut Report) {
    r.step("no free place for another recording of the system");
    let names: Vec<String> = (0..12).map(|i| format!("rough kernel {i}")).collect();
    let mut rc = 0;
    let mut n = 0;
    for x in &names {
        rc = start_session(x, true);
        if rc != 0 {
            break;
        }
        n += 1;
    }
    for c in [vec!["check"], vec!["watch", "--seconds", "3"]] {
        let start = Instant::now();
        let (code, said) = run(&s.lagcam, &c);
        r.check(&format!("no-free-recording-{}", c[0]), n > 0 && rc == 1450 && code != 0 && code > 0 && said.contains("already recording") && s.left().is_empty(), format!("taken_by_us={n} then_code={rc} exit={code} seconds={:.1} left=[{}] said: {said}", start.elapsed().as_secs_f64(), s.left()));
    }
    names.iter().for_each(|n| drop(stop_session(n)));
    let (code, said) = run(&s.lagcam, &["check"]);
    r.check("free-recording-again", code == 0, format!("exit={code} {said}"));

    r.step("no free place at all");
    let names: Vec<String> = (0..80).map(|i| format!("rough plain {i}")).collect();
    let n = names.iter().take_while(|x| start_session(x, false) == 0).count();
    let (code, said) = run(&s.lagcam, &["watch", "--always", "--seconds", "3"]);
    let left = s.left();
    names.iter().for_each(|n| drop(stop_session(n)));
    r.check("no-free-session", n > 0 && said.contains("already recording") && code > 0 && left.is_empty(), format!("taken_by_us={n} exit={code} left=[{left}] said: {said}"));

    r.step("another tool stops our recordings");
    let mut v = s.victim("victim.exe");
    let Some(mut w) = go(s, r, "recorder-stopped", &[]) else { return };
    v.grow_up();
    v.front();
    let find = |what: &str| sessions().into_iter().find(|x| ours(&x.name) && x.name.to_lowercase().ends_with(what)).map(|x| x.name);
    for what in ["recorder", "delays"] {
        let before = rounds(s, &w, &mut v, &["held"], 1, 700, "before");
        let rc = find(what).map(|n| stop_session(&n));
        let first = rounds(s, &w, &mut v, &["held"], 1, 700, "first after");
        let next = rounds(s, &w, &mut v, &["held", "sleep", "held"], 1, 700, "later");
        let good = before.answered() == 1 && rc == Some(0) && first.wrong + next.wrong == 0 && next.answered() == 3 && w.alive();
        r.check(&format!("{what}-stopped-by-others"), good, format!("stopped={rc:?} before: {} | first after: {} | later: {} | running again: {:?}", before.text(), first.text(), next.text(), find(what)));
    }
    clean_end(s, r, "stopped-by-others-clean-end", w);
}

fn beside(s: &mut Stage, r: &mut Report) {
    let mut v = s.victim("victim.exe");
    let mut test = |s: &mut Stage, r: &mut Report, name: &str, start: &[&str], stop: &[&str], theirs: &str| {
        r.step(&format!("beside {name}"));
        let has = || sessions().iter().any(|x| x.name.to_lowercase().contains(&theirs.to_lowercase()));
        // it first, then we; then we first and it later
        let (c1, t1) = run(start[0], &start[1..]);
        let there = has();
        let Some(w) = go(s, r, name, &[]) else {
            run(stop[0], &stop[1..]);
            return;
        };
        let started = s.ready_ms;
        v.grow_up();
        v.front();
        let mut a = rounds(s, &w, &mut v, &CAUSES, 1, 700, "theirs first");
        run(stop[0], &stop[1..]);
        let gone = !has();
        let b = rounds(s, &w, &mut v, &["held"], 1, 700, "theirs stopped");
        run(start[0], &start[1..]);
        let c = rounds(s, &w, &mut v, &["held", "sleep"], 1, 700, "ours first");
        let code = w.quit();
        let survives = has();
        run(stop[0], &stop[1..]);
        a.join(b);
        a.join(c);
        let good = there && gone && survives && started <= 5000 && code == Some(0) && a.wrong == 0 && a.answered() == 7 && s.left().is_empty();
        r.check(&format!("beside-{name}"), good, format!("we_started_in_ms={started} theirs_started={c1} running={there} stopped={gone} still_running_after_our_end={survives} left=[{}] {} {}", s.left(), a.text(), if c1 == 0 { String::new() } else { t1 }));
    };
    test(s, r, "wpr", &["wpr", "-start", "CPU"], &["wpr", "-cancel"], "WPR_initiated");
    test(s, r, "kernel-logger", &["logman", "start", "NT Kernel Logger", "-p", "Windows Kernel Trace", "(process,thread,cswitch,disk)", "-o", "C:\\r\\nt.etl", "-ets"], &["logman", "stop", "NT Kernel Logger", "-ets"], "NT Kernel Logger");
    test(s, r, "logman", &["logman", "start", "rough other", "-p", "Microsoft-Windows-Win32k", "-o", "C:\\r\\other.etl", "-ets"], &["logman", "stop", "rough other", "-ets"], "rough other");

    // Computers with a network drive whose server is gone: whoever asks about it waits.
    r.step("a drive whose server does not answer");
    let made = dead_drive("X:", true);
    let a = Instant::now();
    let answered = std::fs::metadata("X:\\").is_ok();
    let waits = a.elapsed().as_millis();
    let mut times = vec![];
    let mut sum = Sum::default();
    for how in ["watch", "tray"] {
        let w = if how == "watch" { s.watch(&[]) } else { s.program("tray", &[]) };
        match w {
            Ok(w) => {
                times.push(s.ready_ms);
                v.grow_up();
                sum.join(rounds(s, &w, &mut v, &["sleep", "held"], 1, 700, "a dead drive"));
                w.quit();
            }
            Err(e) => println!("  {how}: {e}"),
        }
    }
    dead_drive("X:", false);
    let good = made && !answered && waits > 1000 && times.len() == 2 && times.iter().all(|t| *t <= 5000) && sum.wrong == 0 && sum.answered() == 4 && s.left().is_empty();
    r.check("dead-network-drive", good, format!("somebody_who_asks_waits_ms={waits} answered={answered} we_started_in_ms={times:?} left=[{}] {}", s.left(), sum.text()));
}

fn disk(s: &mut Stage, r: &mut Report) {
    let mut v = s.victim("victim.exe");
    v.grow_up();
    v.front();
    let temp = temp_folder();
    let two = ["sleep", "held"];

    r.step("the temporary folder cannot be written at the first look");
    if let Some(mut w) = go(s, r, "no-writing", &[]) {
        let (c, t) = run("icacls", &[&temp, "/deny", "*S-1-1-0:(AD,WD)"]);
        let blocked = std::fs::create_dir(format!("{temp}\\rough-try")).is_err();
        let a = rounds(s, &w, &mut v, &two, 1, 700, "no right to write");
        run("icacls", &[&temp, "/remove:d", "*S-1-1-0"]);
        let open = std::fs::create_dir(format!("{temp}\\rough-try")).is_ok();
        let _ = std::fs::remove_dir(format!("{temp}\\rough-try"));
        let b = rounds(s, &w, &mut v, &two, 1, 700, "allowed again");
        r.check("no-writing-survives", blocked && a.right + a.wrong == 0 && w.alive(), format!("icacls={c} blocked={blocked} {} {}", a.text(), if c == 0 { String::new() } else { t }));
        r.check("no-writing-recovers", open && b.wrong == 0 && b.answered() == 2, format!("open_again={open} {}", b.text()));
        clean_end(s, r, "no-writing-clean-end", w);
    }
    s.sweep();

    r.step("a cleaning tool deletes our folder in the middle of a look");
    if let Some(mut w) = go(s, r, "folder-deleted", &[]) {
        let (mut sum, mut gone) = (Sum::default(), 0);
        let mut tries = 0;
        for i in 0..16 {
            if i >= 6 && gone >= 3 {
                break;
            }
            tries += 1;
            let t = std::thread::spawn(move || {
                let end = Instant::now() + Duration::from_secs(9);
                while Instant::now() < end {
                    let seen = leftovers();
                    if seen.iter().any(|f| if i % 2 == 0 { !f.0.contains('\\') } else { f.0.ends_with(".etl") && f.1 > 0 }) {
                        let mut ok = false;
                        for f in seen.iter().filter(|f| !f.0.contains('\\')) {
                            ok |= std::fs::remove_dir_all(format!("{}\\{}", temp_folder(), f.0)).is_ok();
                        }
                        return ok;
                    }
                }
                false
            });
            let x = rounds(s, &w, &mut v, &[two[i / 2 % 2]], 1, 700, "folder gone");
            sum.join(x);
            gone += t.join().unwrap_or(false) as u32;
        }
        let b = rounds(s, &w, &mut v, &two, 1, 700, "left alone");
        r.check("folder-deleted", gone >= 3 && sum.wrong + b.wrong == 0 && b.answered() == 2 && w.alive(), format!("deleted_in_time={gone} of {tries} {} | left alone again: {}", sum.text(), b.text()));
        clean_end(s, r, "folder-deleted-clean-end", w);
    }
    s.sweep();

    r.step("another program holds every new file open");
    if let Some(w) = go(s, r, "file-held", &[]) {
        let stop = std::sync::Arc::new(std::sync::atomic::AtomicU32::new(0));
        let see = stop.clone();
        let t = std::thread::spawn(move || {
            let mut held: Vec<(String, Handle, Instant)> = vec![];
            let mut n = 0;
            while see.load(std::sync::atomic::Ordering::Relaxed) == 0 {
                for (f, size) in leftovers() {
                    if f.ends_with(".etl") && size > 0 && !held.iter().any(|h| h.0 == f) {
                        // like a virus scanner that forgot to allow deleting
                        let h = unsafe { CreateFileW(wide(&format!("{}\\{f}", temp_folder())).as_ptr(), GENERIC_READ, FILE_SHARE_READ | FILE_SHARE_WRITE, std::ptr::null(), OPEN_EXISTING, 0, std::ptr::null_mut()) };
                        if h != INVALID_HANDLE_VALUE {
                            n += 1;
                            held.push((f, Handle(h), Instant::now()));
                        }
                    }
                }
                held.retain(|h| h.2.elapsed() < Duration::from_secs(4));
                sleep(1);
            }
            n
        });
        let a = rounds(s, &w, &mut v, &two, 2, 700, "file held open");
        sleep(4500);
        stop.store(1, std::sync::atomic::Ordering::Relaxed);
        let n = t.join().unwrap_or(0);
        r.check("file-held-by-others", n >= 3 && a.wrong == 0 && a.answered() == 4, format!("files_held={n} {}", a.text()));
        clean_end(s, r, "file-held-clean-end", w);
    }
    s.sweep();

    // Started while there was room, the program has put a file aside whose place it uses later. Started on a full disk it has not.
    let ballast_file = "C:\\r\\ballast.bin";
    let second = free("D:\\") > 1 << 30; // is there a second disk with room at all?
    println!("  second disk: {second}, {} MB free", free("D:\\") >> 20);
    for (early, both, sizes) in [(true, false, &[40u64, 20, 0][..]), (false, false, &[20, 0]), (false, true, &[20, 0])] {
        if !early && !both && !second {
            continue;
        }
        let when = match (early, both) {
            (true, _) => "",
            (_, false) => "-started-late",
            _ => "-started-late-all-disks",
        };
        r.step(&format!("the disk is full{when}"));
        if both && second {
            println!("  D: filled: {:?}", ballast("D:\\rough-ballast.bin", free("D:\\") - (100 << 20)));
        }
        let mut running = if early { go(s, r, "disk-full", &[]) } else { None };
        if early {
            sleep(5000);
        }
        for keep_mb in sizes {
            let (mut made, mut left) = (Ok(()), u64::MAX);
            for _ in 0..4 {
                let _ = std::fs::remove_file(ballast_file); // Windows may have given back other space in the meantime
                made = fill(ballast_file, keep_mb << 20);
                sleep(300);
                left = free("C:\\") >> 10;
                if left >> 10 <= keep_mb + 8 {
                    break;
                }
            }
            if !early {
                running = go(s, r, "disk-full-started-late", &[]);
                sleep(1500); // a recording has to reach back before the freeze
            }
            let Some(w) = running.as_mut() else { break };
            v.front();
            let more = "C:\\r\\ballast2.bin";
            if free("C:\\") >> 20 > keep_mb + 8 {
                let _ = fill(more, keep_mb << 20); // Windows gave something back again
            }
            // Nobody's disk may be filled up by us: the least that is free at any moment, the largest our files get
            let stop = std::sync::Arc::new(std::sync::atomic::AtomicU32::new(0));
            let see = stop.clone();
            let from = free("C:\\") >> 10;
            let watcher = std::thread::spawn(move || {
                let (mut least, mut most, mut there) = (u64::MAX, 0, 0);
                while see.load(std::sync::atomic::Ordering::Relaxed) == 0 {
                    least = least.min(free("C:\\") >> 10);
                    most = most.max(leftovers().iter().map(|f| f.1 >> 10).sum::<u64>());
                    there = there.max(elsewhere().len()); // the folder and the file in it
                    sleep(1);
                }
                (least, most, there)
            });
            let said = w.lines().len();
            let a = rounds(s, w, &mut v, &two, 2, 700, &format!("{} MB free", left >> 10));
            stop.store(1, std::sync::atomic::Ordering::Relaxed);
            let (least, ours, there) = watcher.join().unwrap_or((0, 0, 0));
            let told = w.lines().iter().skip(said).filter(|l| l.contains("\"stall\"") && l.contains("disk is full")).count() as u32;
            // 34 MB are needed to write normally and to leave 10 MB alone. The rest of Windows writes a little too, up to 2 MB were seen;
            // a recording of ours would be 13 to 24 MB.
            let spared = if from >= 34 << 10 { least >= 10 << 10 } else { least + (4 << 10) >= from };
            let good = match (early, both) {
                (true, _) => a.right == 4,
                (_, false) => a.right == 4 && ours == 0 && there > 0 && elsewhere().is_empty(),
                _ => ours == 0 && there == 0 && a.right == 0 && told >= a.unsure && a.answered() == 4,
            };
            if !early && !both && *keep_mb == 0 {
                // killed while its recording lies on the other disk: the next start has to find it there
                let (mut hit, mut left_there) = (0, 0);
                for _ in 0..6 {
                    if hit == 1 {
                        break;
                    }
                    v.ready();
                    v.p.tell("sleep 700");
                    let end = Instant::now() + Duration::from_secs(4);
                    while Instant::now() < end && hit == 0 {
                        if elsewhere().iter().any(|f| f.0.ends_with(".etl")) {
                            w.guards().iter().for_each(|p| {
                                kill(*p);
                            });
                            kill(w.p.pid);
                            hit = 1;
                        }
                    }
                    v.truth(4000);
                }
                sleep(300);
                left_there += elsewhere().len();
                if let Some(new) = go(s, r, "disk-full-killed-on-another-disk", &[]) {
                    sleep(500);
                    let after = elsewhere();
                    r.check("disk-full-killed-on-another-disk", hit == 1 && left_there > 0 && after.is_empty(), format!("killed={hit} left_there={left_there} after_the_next_start={after:?}"));
                    *w = new;
                }
            }
            let _ = (std::fs::remove_file(ballast_file), std::fs::remove_file(more));
            room();
            // the disk of such a machine can be busy for a minute after that; there must be an answer, however late
            let b = patient(s, w, &mut v, 1, "space again");
            let files: Vec<_> = leftovers().into_iter().filter(|f| f.0.ends_with(".etl")).collect();
            r.check(&format!("disk-full-{keep_mb}-mb{when}"), made.is_ok() && from >> 10 <= keep_mb + 8 && spared && good && files.is_empty() && a.wrong + b.wrong == 0 && b.answered() == 1 && w.alive(), format!("free_kb={from} least_free_kb={least} largest_files_of_ours_kb={ours} files_on_another_disk={there} said_that_the_disk_is_full={told} full: {} | space again: {} | files={files:?} made={made:?}", a.text(), b.text()));
            if !early {
                running.take().into_iter().for_each(|w| clean_end(s, r, &format!("disk-full-{keep_mb}-mb{when}-clean-end"), w));
            }
        }
        if let Some(w) = running {
            clean_end(s, r, "disk-full-clean-end", w);
        }
        let _ = std::fs::remove_file("D:\\rough-ballast.bin");
        s.sweep();
    }

    r.step("the disk fills up in the middle of saving");
    if let Some(mut w) = go(s, r, "disk-fills-up", &["--ring-kb", "131072"]) {
        // the program wants its ring and 64 MB free before it looks; leave a little more, then take it away
        let _ = fill(ballast_file, 230 << 20);
        let (mut sum, mut hits, mut torn, mut all) = (Sum::default(), 0, vec![], vec![]);
        for i in 0..8 {
            // a large and full ring takes long to save, so there is a middle to hit
            during(s, "load.exe", &["act", "storm", "4000"], |_| sleep(3500));
            let t = std::thread::spawn(move || {
                let end = Instant::now() + Duration::from_secs(9);
                while Instant::now() < end {
                    // the folder comes a moment before the file, and after the program has looked for space
                    if !leftovers().is_empty() {
                        let more = format!("C:\\r\\more{i}.bin");
                        let took = fill(&more, 512 << 10).is_ok();
                        let free_kb = free("C:\\") >> 10;
                        let size = leftovers().iter().map(|f| f.1 >> 10).max().unwrap_or(0);
                        sleep(1500); // saving takes up to half a second
                        while std::path::Path::new(&more).exists() && std::fs::remove_file(&more).is_err() {
                            sleep(5);
                        }
                        return took.then_some((free_kb, size));
                    }
                }
                None
            });
            all.push((s.freeze(&mut v, two[i % 2], 700, "held0.exe", 4000), two[i % 2]));
            sleep(3000);
            if let Ok(Some(y)) = t.join() {
                hits += 1;
                torn.push(y);
            }
        }
        let _ = std::fs::remove_file(ballast_file);
        room();
        // nothing can be written, so its answers come late; but every freeze must get one
        for (t, c) in &all {
            w.said(t, 5000, &mut sum, &format!("filled while saving {c}"));
        }
        // Windows says it while the file is written, or the program says it right before that
        let saving = w.lines().iter().filter(|l| l.contains("(112)")).count();
        let before = w.lines().iter().filter(|l| l.contains("disk is full")).count();
        println!("  free again: {} MB, our folders: {:?}", free("C:\\") >> 20, leftovers());
        let b = patient(s, &w, &mut v, 4, "space again");
        w.digest(24);
        println!("  our folders now: {:?}", leftovers());
        r.check("disk-fills-up", hits >= 4 && saving + before >= 3 && sum.wrong + b.wrong == 0 && sum.answered() == 8 && b.right >= 3 && w.alive(), format!("full_while_saving={saving} full_right_before={before} hits={hits} free_and_file_kb={torn:?} {} | space again: {}", sum.text(), b.text()));
        clean_end(s, r, "disk-fills-up-clean-end", w);
    }
}

/// Freezes whose answer may take as long as it likes, but has to come.
fn patient(s: &mut Stage, w: &Watch, v: &mut Victim, n: usize, what: &str) -> Sum {
    let mut sum = Sum::default();
    let all: Vec<Truth> = (0..n)
        .map(|i| {
            let t = s.freeze(v, "held", 700, &format!("held{i}.exe"), 4000);
            sleep(700);
            t
        })
        .collect();
    all.iter().for_each(|t| drop(w.said(t, 90_000, &mut sum, what)));
    sum
}

/// How long the disk itself takes for a file as large as a recording: to write it, to read it past the cache.
fn disk_ms() -> (u128, u128) {
    let f = "C:\\r\\speed.bin";
    let a = Instant::now();
    let _ = std::fs::File::create(f).and_then(|mut x| std::io::Write::write_all(&mut x, &vec![7; 24 << 20]).and_then(|_| x.sync_all()));
    let wrote = a.elapsed().as_millis();
    let b = Instant::now();
    read_uncached(f);
    let read = b.elapsed().as_millis();
    let _ = std::fs::remove_file(f);
    (wrote, read)
}

/// Windows gives the space of a deleted file back a little later.
fn room() {
    for _ in 0..100 {
        if free("C:\\") > 2 << 30 {
            break;
        }
        sleep(100);
    }
    // and is busy with a deleted file of many GB for up to a minute
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(90) {
        let one = Instant::now();
        let f = "C:\\r\\calm.bin";
        let ok = std::fs::File::create(f).and_then(|mut x| std::io::Write::write_all(&mut x, &vec![7; 24 << 20]).and_then(|_| x.sync_all())).is_ok();
        let _ = std::fs::remove_file(f);
        if ok && one.elapsed() < Duration::from_millis(700) {
            break;
        }
        sleep(500);
    }
    println!("  {} MB free, the disk was busy for {:.1} s", free("C:\\") >> 20, start.elapsed().as_secs_f64());
}

/// Runs a player in the background while `f` works.
fn during<T>(s: &Stage, name: &str, args: &[&str], f: impl FnOnce(&Stage) -> T) -> T {
    let p = Player::start(&s.actor(name), args);
    let r = f(s);
    drop(p);
    r
}

fn loss(s: &mut Stage, r: &mut Report) {
    let mut v = s.victim("victim.exe");
    v.grow_up();
    v.front();
    for c in CAUSES {
        r.step(&format!("holes cut into a real recording: {c}"));
        let file = format!("{}\\real-{c}.etl", s.dir);
        // Without a sure answer to begin with, holes cannot make it wrong and the check proves nothing: try again.
        let mut last = Err(String::new());
        let mut made: Option<Truth> = None;
        for _ in 0..4 {
            let Ok(mut p) = Player::start(&s.lagcam, &["record", "--seconds", "5", "--out", &file]) else { continue };
            p.line("ready", 10_000);
            sleep(1000); // a recording that begins with the freeze is rightly never sure
            let t = s.freeze(&mut v, c, 700, "guilty.exe", 8000);
            p.ended(20_000);
            made = Some(t.clone());
            last = crate::real::holes(&file, t.tid, t.from, t.to, &t.who, 1300).map_err(|e| format!("{e}; the recorder said: {}", p.rest()));
            match &last {
                Ok((_, x)) if x.right > 0 && crate::real::verdicts(&file, t.tid, t.from, t.to, &[]).is_ok_and(|v| v[0].sure != lagcam_core::model::Sure::Unsure) => break,
                Ok((text, x)) => {
                    println!("  {}: {}", if x.wrong + x.wrong_before > 0 { "WRONG" } else { "not sure to begin with" }, text.chars().take(600).collect::<String>());
                    if let Ok(v) = crate::real::verdicts(&file, t.tid, t.from, t.to, &[]) {
                        println!("  {}", format!("{:?} {:?}", v[0].chain, v[0].shares).chars().take(500).collect::<String>());
                    }
                    crate::real::story(&file, t.tid, t.from, t.to);
                    if x.wrong + x.wrong_before > 0 {
                        break;
                    }
                }
                Err(_) => break,
            }
        }
        if let Some(t) = &made {
            match crate::real::cut_off(&file, t.tid, t.from, t.to, &t.who) {
                Ok((text, right, wrong)) => r.check(&format!("cut-off-real-recording-{c}"), right > 0 && wrong == 0, text),
                Err(e) => r.check(&format!("cut-off-real-recording-{c}"), false, e),
            }
        }
        match last {
            Ok((text, x)) => r.check(&format!("holes-in-a-real-recording-{c}"), x.wrong + x.wrong_before == 0 && x.right > 0, text),
            Err(e) => r.check(&format!("holes-in-a-real-recording-{c}"), false, e),
        }
    }

    // Somebody ends the frozen program. Whoever does that ends its wait, but has not caused it.
    // The reader may only trust the number in the head of a file if it is right in every kind of ring.
    r.step("how many buffers a file says it has: a fresh ring, a full one, saved again and again");
    if let Ok(w) = s.watch(&[]) {
        let name = sessions().into_iter().map(|x| x.name).find(|n| ours(n) && n.ends_with("Recorder")).unwrap_or_default();
        let file = format!("{}\\counted.etl", s.dir);
        let (mut good, mut full, mut seen) = (0, 0, vec![]);
        for i in 0..6 {
            if i == 2 {
                if let Ok(mut p) = Player::start(&s.actor("storm.exe"), &["act", "storm", "8000"]) {
                    p.ended(15_000);
                }
            }
            sleep(300);
            let _ = std::fs::remove_file(&file);
            let rc = save_session(&name, &file);
            match crate::real::count(&file) {
                Ok((says, has, whole)) => {
                    good += (says == has) as u32;
                    full += (whole > 1_000_000_000) as u32;
                    seen.push(format!("says {says} has {has} whole_from_ms {}", whole / 1_000_000));
                }
                Err(e) => seen.push(format!("{rc}: {e}")),
            }
        }
        r.check("head-counts-its-buffers", good == 6 && full > 0, format!("right={good} of 6, rings_that_had_gone_round={full}: {}", seen.join(", ")));
        clean_end(s, r, "head-counts-clean-end", w);
    }

    r.step("frozen programs that are ended, a recording of each");
    let (mut wrong, mut n) = (0, 0);
    let file = format!("{}\\ended.etl", s.dir);
    for i in 0..30 {
        let mut x = s.victim("dying.exe");
        let Ok(mut p) = Player::start(&s.lagcam, &["record", "--seconds", "3", "--out", &file]) else { continue };
        p.line("ready", 10_000);
        x.p.tell(if i % 3 == 2 { "wait 30000" } else { "sleep 30000" });
        sleep(50);
        let (from, tid) = (qpc(), x.tid);
        sleep(700 + 100 * (i % 12));
        drop(x);
        let to = qpc();
        p.ended(20_000);
        // the look can come so soon that the end of the thread is no longer in it
        let ends = [200, 100, 50, 20, 5, 1, 0];
        match crate::real::verdicts(&file, tid, from, to, &ends) {
            Ok(all) => {
                n += 1;
                let mut told = false;
                for (k, v) in all.iter().enumerate() {
                    if v.sure != lagcam_core::model::Sure::Unsure && !matches!(v.culprit, lagcam_core::model::Culprit::Itself) {
                        wrong += 1;
                        println!("  WRONG ended {i}, recording goes on for {} ms: {} {:?} {:?}", k.checked_sub(1).map_or(3000, |k| ends[k]), crate::holes::name(&v.culprit), v.how, v.sure);
                        if !told && wrong < 12 {
                            crate::real::story(&file, tid, from, to);
                        }
                        told = true;
                    }
                }
            }
            Err(e) => println!("  {e}"),
        }
    }
    r.check("whoever-ends-it-is-not-blamed", n >= 26 && wrong == 0, format!("ended={n} WRONG={wrong}"));

    r.step("the same recordings, damaged");
    let good = crate::fuzz::run(60, 1, 3, &s.dir);
    r.check("real-recordings-damaged", good, String::new());
    for (kb, buffer) in [("64", "4"), ("512", "16"), ("4096", "64")] {
        r.step(&format!("a ring of {kb} KB in pieces of {buffer} KB, at extreme load"));
        let Some(w) = go(s, r, "events-lost", &["--ring-kb", kb, "--buffer-kb", buffer]) else { return };
        let find = || sessions().into_iter().find(|x| ours(&x.name) && x.name.to_lowercase().ends_with("recorder")).map_or((0, 0), |x| (x.kb, x.lost));
        let ring = find().0;
        v.front();
        let mut sum = Sum::default();
        for i in 0..3 {
            for c in CAUSES {
                stormy(s, &w, &mut v, c, 700, &mut sum, i);
            }
        }
        let whole = w.lines().iter().filter(|l| l.contains("\"t\":\"stall\"")).map(|l| value(l, "\"recording\":", "whole_seconds").and_then(|x| x.parse::<f64>().ok()).unwrap_or(0.0)).fold(0.0, f64::max);
        // the recording may not reach back over the freezes, or this check tests nothing
        let short = w.lines().iter().filter(|l| l.contains("\"complete\":false")).count();
        r.check(&format!("events-lost-{kb}-kb"), sum.wrong == 0 && sum.answered() >= 9 && ring < 16 * 1024 && short >= 8, format!("too_short={short} ring_kb={ring} lost_events={} longest_whole_recording_s={whole} {}", find().1, sum.text()));
        clean_end(s, r, &format!("events-lost-{kb}-kb-clean-end"), w);
    }

    r.step("a verdict while the extreme load goes on");
    let Some(w) = go(s, r, "verdict-under-extreme-load", &[]) else { return };
    let storm = Player::start(&s.actor("storm.exe"), &["act", "storm", "120000"]).unwrap();
    sleep(1500);
    let mut sum = Sum::default();
    for c in ["sleep", "held"] {
        let t = s.freeze(&mut v, c, 700, "keeper.exe", 2000);
        w.said(&t, 45_000, &mut sum, c);
    }
    drop(storm);
    if sum.silent > 0 {
        w.digest(12);
    }
    r.check("verdict-under-extreme-load", sum.wrong == 0 && sum.answered() == 2 && sum.slowest <= 10_000, format!("{} (allowed here: 10000 ms)", sum.text()));
    clean_end(s, r, "extreme-load-clean-end", w);
}

/// One freeze while the computer does as many thread switches as it can; quiet again before the verdict is read.
fn stormy(s: &mut Stage, w: &Watch, v: &mut Victim, c: &str, ms: u64, sum: &mut Sum, i: usize) {
    let storm = Player::start(&s.actor("storm.exe"), &["act", "storm", "60000"]).unwrap();
    sleep(1200);
    let t = s.freeze(v, c, ms, "keeper.exe", 3000);
    sleep(300);
    drop(storm);
    w.said(&t, 20_000, sum, &format!("storm {i} {c} {ms} ms"));
    sleep(600);
}

fn long(s: &mut Stage, r: &mut Report) {
    let mut v = s.victim("victim.exe");
    let Some(mut w) = go(s, r, "long", &[]) else { return };
    v.grow_up();
    v.front();

    r.step("freezes longer than the recording reaches back");
    let mut sum = Sum::default();
    for (i, (c, ms)) in [("sleep", 3000), ("held", 3000), ("held-spin", 3000), ("held", 3000), ("sleep", 3000), ("held", 3000), ("sleep", 14_000), ("held", 14_000), ("held-spin", 9000)].into_iter().enumerate() {
        stormy(s, &w, &mut v, c, ms, &mut sum, i);
    }
    if sum.silent > 0 {
        w.digest(20);
    }
    let reach = w.lines().iter().filter(|l| l.contains("\"t\":\"stall\"")).map(|l| number(l, "\"recording\":", "seconds")).min();
    let incomplete = w.lines().iter().filter(|l| l.contains("\"complete\":false")).count();
    r.check("longer-than-the-recording", sum.wrong == 0 && sum.missed == 0 && sum.answered() >= 7 && incomplete > 0, format!("shortest_recording_s={reach:?} incomplete={incomplete} {}", sum.text()));

    r.step("how short may a freeze be and still be noticed");
    let mut heard = String::new();
    let mut all = true;
    for ms in [250u64, 300, 400, 500, 600] {
        let mut sum = Sum::default();
        for _ in 0..3 {
            let t = s.freeze(&mut v, "sleep", ms, "", 0);
            w.said(&t, 3000, &mut sum, "short");
            sleep(800);
        }
        all &= sum.wrong == 0 && (ms < 400 || sum.answered() == 3);
        heard += &format!("{ms} ms: {} of 3 (wrong {}); ", sum.answered(), sum.wrong);
    }
    r.check("short-freezes", all, heard);

    r.step("thirty freezes in a row");
    let before = usage(w.p.pid).unwrap_or_default();
    let mut sum = Sum::default();
    let mut all = vec![];
    for i in 0..30 {
        all.push((s.freeze(&mut v, if i % 2 == 0 { "sleep" } else { "held" }, 700, "keeper.exe", 500), i % 2));
        sleep(250);
    }
    sleep(6000);
    for (t, k) in &all {
        w.said(t, 0, &mut sum, if *k == 0 { "row sleep" } else { "row held" });
    }
    let after = usage(w.p.pid).unwrap_or_default();
    let own: Vec<String> = w.lines().iter().filter(|l| l.contains("\"t\":\"stall\"")).filter_map(|l| Some(l[l.find("\"threads_handles_kb\":")? + 21..].split(']').next()?.to_string() + "]")).collect();
    println!("  threads, handles, private KB of the program itself: {}", own.iter().step_by(5).cloned().collect::<Vec<_>>().join(" "));
    if sum.answered() < 10 {
        w.digest(25);
    }
    // it looks at one at a time and may leave some out, but not most
    r.check("many-in-a-row", sum.wrong == 0 && sum.answered() >= 10 && w.alive() && after.handles <= before.handles + 10, format!("{} handles {} -> {} private_kb {} -> {}", sum.text(), before.handles, after.handles, before.private_kb, after.private_kb));

    r.step("two windows frozen at the same time, for different reasons");
    let mut v2 = s.victim("second.exe");
    v2.grow_up();
    let mut sum = Sum::default();
    for i in 0..4 {
        v.front();
        sleep(400);
        v.ready();
        v.p.tell("sleep 2500");
        sleep(150);
        v2.front();
        let t2 = s.freeze(&mut v2, "held", 1500, "keeper.exe", 3000);
        let t1 = v.truth(8000);
        w.said(&t1, 8000, &mut sum, &format!("first window {i}"));
        w.said(&t2, 3000, &mut sum, &format!("second window {i}"));
        sleep(500);
    }
    r.check("two-at-the-same-time", sum.wrong == 0 && sum.answered() >= 5, sum.text());
    drop(v2);

    r.step("the frozen program is killed while it is frozen");
    let mut sum = Sum::default();
    let mut seen = 0;
    for ms in [600u64, 3000, 5600, 6500, 7200] {
        let mut x = s.victim("dying.exe");
        x.grow_up();
        x.front();
        let from = qpc();
        x.p.tell("sleep 30000");
        sleep(ms);
        let pid = x.p.pid;
        drop(x); // killed
        let to = qpc();
        sleep(3000);
        for l in w.lines().iter().filter(|l| l.contains("\"t\":\"stall\"") && number(l, "", "from_qpc") < to && number(l, "", "to_qpc") > from && number(l, "\"victim\":", "pid") as u32 == pid) {
            seen += 1;
            let said = judge(l, "itself");
            if matches!(said, Said::Wrong(_)) {
                println!("  WRONG killed after {ms} ms: {}", l.chars().take(1500).collect::<String>());
            }
            sum.add(&said, &format!("killed after {ms} ms"));
        }
    }
    v.front();
    let after = rounds(s, &w, &mut v, &["held"], 1, 700, "afterwards");
    r.check("victim-ends-while-frozen", sum.wrong + after.wrong == 0 && after.answered() == 1 && seen > 0 && w.alive(), format!("verdicts_about_the_dead={seen} {} | afterwards: {}", sum.text(), after.text()));
    clean_end(s, r, "long-clean-end", w);
}

/// The culprit ends and its numbers are given to somebody else before we ask who is who.
fn reuse(s: &mut Stage, r: &mut Report) {
    let mut v = s.victim("victim.exe");
    let Some(w) = go(s, r, "numbers-reused", &[]) else { return };
    v.grow_up();
    v.front();
    s.actor("innocent.exe");
    let (mut sum, mut reused) = (Sum::default(), 0);
    for i in 0..14 {
        r.step(&format!("round {i}"));
        s.count += 1;
        let m = format!("reuse{i}");
        let hog = i % 2 == 0;
        let args: Vec<&str> = if hog { vec!["act", "hog", "700", "0"] } else { vec!["act", "holder", &m, "700", "spin", "0"] };
        let mut p = Player::start(&s.actor("guilty.exe"), &args).unwrap();
        p.line("held", 8000);
        let mine: Vec<u32> = threads().iter().filter(|t| t.1 == p.pid).map(|t| t.0).collect();
        v.ready();
        v.p.tell(&if hog { "work 40".to_string() } else { format!("lock {m}") });
        p.ended(8000);
        let guilty = p.pid;
        drop(p); // the last handle: only now the numbers are free
        let mut crowd = vec![];
        let mut hit = false;
        let end = Instant::now() + Duration::from_millis(900);
        while !hit && Instant::now() < end && crowd.len() < 60 {
            if let Ok(x) = Player::start(&s.actor("innocent.exe"), &["act", "sit", "30", "6000"]) {
                crowd.push(x);
            }
            let ours: Vec<u32> = crowd.iter().map(|x| x.pid).collect();
            hit = ours.contains(&guilty) || threads().iter().any(|t| mine.contains(&t.0) && ours.contains(&t.1));
        }
        reused += hit as u32;
        let mut t = v.truth(5000);
        t.who = "guilty.exe".into();
        w.said(&t, 8000, &mut sum, if hog { "hog gone" } else { "holder gone" });
        drop(crowd);
        sleep(500);
    }
    r.check("numbers-reused", sum.wrong == 0 && reused >= 2 && sum.answered() >= 10, format!("rounds_with_a_reused_number={reused} {}", sum.text()));
    clean_end(s, r, "numbers-reused-clean-end", w);
}

fn names(s: &mut Stage, r: &mut Report) {
    let long: String = "很长的名字abcdefghij".chars().cycle().take(196).collect::<String>() + ".exe";
    let list = [
        "微信 输入法.exe".to_string(),
        "游戏😀🎮.exe".into(),
        "two  spaces and.dots.exe".into(),
        "it's &lt;b&gt; & %PATH% `x` $(y).exe".into(),
        "“quoted” ünï-ö.exe".into(),
        "a;b,c=d+[e]{f}#g.exe".into(),
        "-dash.exe".into(),
        "\u{202e}exe.txt.exe".into(),
        "fifteen-letters-and-more.exe".into(),
        long,
    ];
    let mut v = s.victim("victim.exe");
    let Some(w) = go(s, r, "names", &[]) else { return };
    v.grow_up();
    v.front();
    r.step("strange names, living and already gone");
    for (living, name) in [(true, "names-living"), (false, "names-gone")] {
        let mut sum = Sum::default();
        let (mut named, mut exact) = (0, 0);
        for n in &list {
            for cause in ["held", "hog"] {
                let t = s.freeze(&mut v, cause, 600, n, if living { 5000 } else { 0 });
                w.said(&t, 8000, &mut sum, &format!("{cause} by {}", n.chars().take(30).collect::<String>()));
                // The real name has to be in the answer, letter for letter, also when it is not sure.
                let l = w.answer(&t, 0).unwrap_or_default();
                let said: Vec<String> = l.match_indices("\"name\":").filter_map(|m| value(&l[m.0..], "", "name")).collect();
                named += 1;
                if said.contains(n) {
                    exact += 1;
                } else {
                    println!("  NAME {cause}: {:?} is missing, the answer has {said:?}", n.chars().take(30).collect::<String>());
                }
                sleep(400);
            }
        }
        r.check(name, sum.wrong == 0 && sum.answered() >= 18 && exact == named && (!living || sum.right >= 10), format!("answers={named} with_the_name_letter_for_letter={exact} {}", sum.text()));
    }
    r.step("strange names of the frozen program");
    let mut sum = Sum::default();
    let mut named = 0;
    for n in list.iter().step_by(2).chain(list.last()) {
        let mut x = s.victim(n);
        x.grow_up();
        x.front();
        let t = s.freeze(&mut x, "sleep", 700, "", 0);
        w.said(&t, 8000, &mut sum, n);
        named += w.answer(&t, 0).is_some_and(|l| value(&l, "\"victim\":", "name").as_deref() == Some(n)) as u32;
    }
    r.check("names-of-victims", sum.wrong == 0 && sum.answered() >= 5 && named >= 5, format!("exact_names={named} {}", sum.text()));
    clean_end(s, r, "names-clean-end", w);
    r.step("what Windows writes about these programs");
    for n in &list {
        let file = format!("{}\\who.etl", s.dir);
        let Ok(mut p) = Player::start(&s.lagcam, &["record", "--seconds", "2", "--out", &file]) else { continue };
        p.line("ready", 10_000);
        let holder = Player::start(&s.actor(n), &["act", "holder", "who", "500", "sleep", "3000"]);
        let pid = holder.as_ref().map_or(0, |h| h.pid);
        p.ended(20_000);
        println!("  {:?}, process {pid}", n.chars().take(30).collect::<String>());
        crate::real::who(&file, pid, n);
    }
}

fn set_clock(by_hours: i64) -> bool {
    unsafe {
        let mut f = std::mem::zeroed();
        GetSystemTimeAsFileTime(&mut f);
        let t = ((f.dwHighDateTime as u64) << 32 | f.dwLowDateTime as u64).wrapping_add_signed(by_hours * 36_000_000_000);
        let f = FILETIME { dwLowDateTime: t as u32, dwHighDateTime: (t >> 32) as u32 };
        let mut st = std::mem::zeroed();
        windows_sys::Win32::System::Time::FileTimeToSystemTime(&f, &mut st);
        privilege("SeSystemtimePrivilege");
        SetSystemTime(&st) != 0
    }
}

fn misc(s: &mut Stage, r: &mut Report) {
    let mut v = s.victim("victim.exe");
    let Some(mut w) = go(s, r, "many-threads", &[]) else { return };
    v.grow_up();
    v.front();

    r.step("5,000 threads");
    let n = threads().len();
    let sum = during(s, "crowd.exe", &["act", "crowd", "5000", "90000"], |s| {
        sleep(6000);
        let more = threads().len() - n;
        println!("  {more} threads more than before");
        let mut s2 = Stage::borrow(s);
        let sum = rounds(&mut s2, &w, &mut v, &CAUSES, 2, 700, "crowd");
        (sum, more)
    });
    let (sum, more) = sum;
    r.check("many-threads", more >= 4900 && sum.wrong == 0 && sum.answered() == 8 && sum.slowest <= 2000, format!("threads_added={more} {} (A5: 2000 ms)", sum.text()));

    r.step("300 more programs");
    let crowd: Vec<_> = (0..300).filter_map(|_| Player::start(&s.actor("many.exe"), &["act", "sit", "2", "120000"]).ok()).collect();
    let sum = rounds(s, &w, &mut v, &CAUSES, 1, 700, "300 programs");
    r.check("many-programs", crowd.len() == 300 && sum.wrong == 0 && sum.answered() == 4 && sum.slowest <= 2000, format!("programs={} {}", crowd.len(), sum.text()));
    drop(crowd);
    sleep(5000); // 300 programs that end at once are a load of their own

    r.step("the clock jumps");
    println!("  virus protection is watching: {}", run("powershell", &["-NoProfile", "-Command", "(Get-MpComputerStatus).RealTimeProtectionEnabled"]).1.trim());
    let mut sum = Sum::default();
    let mut moved = 0;
    for hours in [1i64, -1, -1, 1] {
        let before = std::time::SystemTime::now();
        moved += set_clock(hours) as u32;
        let real = match std::time::SystemTime::now().duration_since(before) {
            Ok(d) => d.as_secs() as i64,
            Err(e) => -(e.duration().as_secs() as i64),
        };
        println!("  the clock moved by {real} s");
        let at = sum.slowest.max(2000);
        let x = rounds(s, &w, &mut v, &["sleep", "held"], 1, 700, "clock moved");
        sum.join(x);
        // and in the middle of a freeze
        v.ready();
        v.p.tell("sleep 900");
        sleep(400);
        moved += set_clock(-hours) as u32;
        let t = v.truth(5000);
        w.said(&t, 8000, &mut sum, "clock moved during a freeze");
        if sum.slowest > at {
            let d = disk_ms();
            println!("  at that moment 24 MB took {} ms to write and {} ms to read without us", d.0, d.1);
        }
    }
    r.check("clock-changed", moved == 8 && sum.wrong == 0 && sum.answered() == 12 && sum.slowest <= 2000 && w.alive(), format!("jumps={moved} {}", sum.text()));

    r.step("the screen is locked");
    let ok = unsafe { windows_sys::Win32::System::Shutdown::LockWorkStation() } != 0;
    sleep(3000);
    let front = unsafe { GetForegroundWindow() };
    let mut sum = Sum::default();
    for _ in 0..2 {
        let t = s.freeze(&mut v, "held", 700, "keeper.exe", 1000);
        w.said(&t, 3000, &mut sum, "locked");
        sleep(500);
    }
    r.check("screen-locked", ok && sum.wrong == 0 && w.alive(), format!("locked={ok} a_window_in_front={} {}", !front.is_null(), sum.text()));
    clean_end(s, r, "misc-clean-end", w);
}

/// Short freezes one after the other, with the limit the installed program has. Everybody waits at most 2 s (A5).
fn rows(s: &mut Stage, r: &mut Report) {
    s.no_limit = false;
    let mut v = s.victim("victim.exe");
    v.grow_up();
    for (name, n) in [("three-in-a-row", 3), ("ten-in-a-row", 10)] {
        for again in 0..2 {
            // a new start, so that no earlier look counts against the limit
            let Some(w) = go(s, r, name, &[]) else { return };
            sleep(2000);
            v.ready();
            r.step(&format!("{n} freezes of 0.5 s, 0.3 s apart, round {again}"));
            let all: Vec<Truth> = (0..n)
                .map(|_| {
                    v.p.tell("sleep 500");
                    let t = v.truth(8000);
                    sleep(300);
                    if !t.front {
                        v.ready();
                    }
                    t
                })
                .collect();
            sleep(15_000);
            let (mut sum, mut after, mut looks) = (Sum::default(), vec![], std::collections::HashSet::new());
            for t in &all {
                w.said(t, 0, &mut sum, name);
                let l = w.answer(t, 0).unwrap_or_default();
                after.push(number(&l, "", "verdict_after_ms"));
                // answers from one look share its recording
                looks.insert(number(&l, "", "file_bytes"));
            }
            r.check(&format!("{name}-{again}"), sum.wrong == 0 && sum.silent == 0 && sum.slowest <= 2000, format!("looks={} answered_after_ms={after:?} {} (A5: 2000 ms)", looks.len(), sum.text()));
            clean_end(s, r, &format!("{name}-{again}-clean-end"), w);
        }
    }
    s.no_limit = true;
}

/// Nobody at the computer: the program rests. Somebody who only looks at the screen is still somebody.
fn film(s: &mut Stage, r: &mut Report) {
    r.step("somebody watches a film and touches nothing");
    s.always = false;
    for (film, name) in [(true, "film-somebody-is-there"), (false, "nobody-is-there")] {
        // the film has begun before our program starts, or that would rest already
        let mut v = s.victim("victim.exe");
        v.p.tell(if film { "film" } else { "no-film" });
        v.truth(5000);
        let Some(w) = go(s, r, name, &[]) else { continue };
        v.grow_up();
        sleep(40_000); // no keys, no mouse, longer than the program waits before it rests
        let quiet = w.lines().iter().any(|l| l.contains("\"Quiet\""));
        let t = s.freeze(&mut v, "sleep", 1200, "", 0);
        let mut sum = Sum::default();
        w.said(&t, 8000, &mut sum, name);
        w.digest(6);
        // with a film it goes on watching; without one it must rest, or this check shows nothing
        r.check(name, quiet != film && (!film || sum.right + sum.unsure == 1), format!("resting={quiet} {}", sum.text()));
        clean_end(s, r, &format!("{name}-clean-end"), w);
    }
    s.always = true;
}

/// What is left when the program, its guard, or both are killed in the middle of a long freeze.
fn guard(s: &mut Stage, r: &mut Report) {
    let mut v = s.victim("victim.exe");
    v.grow_up();
    for (name, main, guard) in [("program-killed-in-a-freeze", true, false), ("guard-killed-in-a-freeze", false, true), ("both-killed-in-a-freeze", true, true)] {
        r.step(name);
        let (mut hits, mut swept, mut after) = (0, 0, Sum::default());
        let mut seen = String::new();
        for _ in 0..4 {
            let Some(mut w) = go(s, r, name, &[]) else { return };
            sleep(1500);
            v.ready();
            v.p.tell("sleep 4500");
            sleep(2500);
            let (g, m) = (w.guards(), w.p.pid);
            hits += !g.is_empty() as u32;
            // both at once: the guard first, or it would do its work before we get to it
            if guard {
                g.iter().for_each(|p| drop(kill(*p)));
            }
            if main {
                kill(m);
            }
            let t = v.truth(9000);
            sleep(1500);
            let left = s.left();
            if main {
                swept += left.is_empty() as u32; // the guard also removes the files, within 3 s and without a new start
                seen = left;
            } else {
                // it goes on as if nothing had happened, and looks after itself again
                w.said(&t, 8000, &mut after, name);
                v.ready();
                v.p.tell("sleep 4500");
                sleep(3000);
                swept += (w.alive() && !w.guards().is_empty()) as u32;
                let t = v.truth(9000);
                w.said(&t, 8000, &mut after, name);
            }
            if main {
                let Some(w) = go(s, r, name, &[]) else { return };
                after.join(rounds(s, &w, &mut v, &["held"], 1, 700, "after that"));
                let code = w.quit();
                seen += &format!(" then exit={code:?} left=[{}]", s.left());
            } else {
                let code = w.quit();
                seen = format!("exit={code:?} left=[{}]", s.left());
            }
        }
        let good = match (main, guard) {
            (true, true) => true, // nobody is left who could clean up; the next start does it
            _ => swept == 4,
        };
        let wanted = if main { 4 } else { 8 };
        r.check(name, hits == 4 && good && after.wrong == 0 && after.answered() == wanted && s.left().is_empty(), format!("guard_was_there={hits} cleaned_up={swept} of 4, last: {seen} | {}", after.text()));
        s.sweep();
    }

    // The guard of the dead one must not stop the recording of the one that comes after it.
    r.step("killed in a freeze and started again at once");
    let (mut good, mut lost, mut sum) = (0, 0, Sum::default());
    for i in 0..40u64 {
        let Some(w) = go(s, r, "killed-and-started-at-once", &[]) else { return };
        sleep(1500);
        v.ready();
        v.p.tell("sleep 3500");
        sleep(2500);
        good += !w.guards().is_empty() as u32;
        kill(w.p.pid);
        sleep(i * 7 % 60);
        let Some(w) = go(s, r, "killed-and-started-at-once", &[]) else { return };
        // A recording that was ended and quietly started again has another thread of Windows that writes it.
        let which = || -> Vec<u64> {
            let mut x: Vec<_> = sessions().into_iter().filter(|x| ours(&x.name) && !x.name.to_lowercase().ends_with("files")).map(|x| x.writer).collect();
            x.sort();
            x
        };
        let first = which();
        let same = first.len() == 2 && (0..40).all(|_| {
            sleep(50);
            which() == first
        });
        v.truth(9000);
        lost += !same as u32;
        sum.join(rounds(s, &w, &mut v, &["held"], 1, 700, "started at once"));
        let _ = w.quit();
        s.sweep();
    }
    r.check("killed-and-started-at-once", good >= 30 && lost == 0 && sum.wrong == 0 && sum.answered() == 40, format!("guard_was_there={good} of 40 new_recording_ended_by_the_old_guard={lost} {}", sum.text()));
}

/// Something happens to the computer or its user in the middle of a freeze. The installed program is running.
fn home(s: &mut Stage, r: &mut Report) {
    let mut v = s.victim("victim.exe");
    let mut w = match s.program("tray", &[]) {
        Ok(w) => w,
        Err(e) => return r.check("home", false, format!("the program did not start: {e}")),
    };
    v.grow_up();
    let own = own_icon();
    println!("  screen {:?}, taskbar {}, icon {}, an icon of our own (added, found by its place, found by a change) {own:?}, session state {}", screen_size(), taskbar(), icon(w.p.pid), session_state());

    // `f` is what happens, 1.2 s after the beginning of a freeze of 5 s. Afterwards everything has to work again.
    // `quiet` is the reason the program may give for saying nothing about that freeze.
    let mut test = |s: &mut Stage, r: &mut Report, w: &mut Watch, name: &str, quiet: &str, f: &mut dyn FnMut(&Watch) -> (bool, String), after: &mut dyn FnMut(&Watch) -> (bool, String)| {
        r.step(name);
        v.ready();
        v.p.tell("sleep 5000");
        sleep(1200);
        let (done, what) = f(w);
        let t = v.truth(30_000);
        let mut during = Sum::default();
        w.said(&t, 8000, &mut during, name);
        let told = during.answered() == 1 || (!quiet.is_empty() && during.text().contains(quiet));
        let (fine, then) = after(w);
        let b = rounds(s, w, &mut v, &["held", "sleep", "held"], 1, 700, "afterwards");
        let two = sessions().iter().filter(|x| ours(&x.name)).count() >= 2;
        r.check(name, done && told && fine && two && w.alive() && during.wrong + b.wrong == 0 && b.answered() == 3, format!("it_happened={done} ({what}) afterwards={fine} ({then}) still_recording={two} during: {} | afterwards: {}", during.text(), b.text()));
    };
    let mut nothing = |_: &Watch| (true, String::new());

    // the screen
    let old = screen_size();
    let sizes = [(1280u32, 1024u32), (1280, 720), (800, 600), (1024, 768)];
    test(s, r, &mut w, "screen-size-changes", "", &mut |_| {
        let done = sizes.iter().filter(|x| (x.0 as i32, x.1 as i32) != (old.0, old.1)).any(|x| resize_screen(x.0, x.1));
        sleep(500);
        (done && screen_size() != old, format!("{old:?} -> {:?}", screen_size()))
    }, &mut nothing);
    resize_screen(1920, 1080);
    let old = screen_size();
    test(s, r, &mut w, "screen-scale-changes", "", &mut |w| {
        let done = [1, 2, -1].into_iter().any(|n| {
            scale_screen(n);
            sleep(700);
            screen_size().2 != old.2
        });
        // These machines have no such screen. Then at least the news of it reaches all our windows.
        let told = if done { 0 } else { tell_all(w.p.pid, WM_DPICHANGED, 144 | 144 << 16) + tell_all(w.p.pid, WM_DISPLAYCHANGE, 32) };
        (done || told >= 2, format!("{old:?} -> {:?}, windows told without a change: {told}", screen_size()))
    }, &mut |_| {
        scale_screen(0);
        sleep(700);
        (true, format!("{:?}", screen_size()))
    });

    // Explorer, with the taskbar and all icons in it
    let before = icon(w.p.pid);
    test(s, r, &mut w, "explorer-restarts", "", &mut |w| {
        let all: Vec<u32> = processes().into_iter().filter(|p| p.name.eq_ignore_ascii_case("explorer.exe")).map(|p| p.pid).collect();
        all.iter().for_each(|p| {
            kill(*p);
        });
        let gone = (0..200).any(|_| !icon(w.p.pid) || { sleep(5); false });
        (!all.is_empty() && gone, format!("killed {}, icon gone={gone}", all.len()))
    }, &mut |w| {
        let start = Instant::now();
        let mut by = "Windows";
        while start.elapsed() < Duration::from_secs(40) && !(taskbar() && icon(w.p.pid)) {
            if by == "Windows" && start.elapsed() > Duration::from_secs(8) && !taskbar() {
                by = "us";
                let _ = std::process::Command::new("C:\\Windows\\explorer.exe").spawn();
            }
            sleep(200);
        }
        // A computer that shows nobody's icon cannot show whether ours comes back.
        (taskbar() && if own.0 { before && icon(w.p.pid) } else { !before }, format!("this computer has icons={own:?} icon before={before} after={} taskbar={} started by {by} after {:.1} s", icon(w.p.pid), taskbar(), start.elapsed().as_secs_f64()))
    });

    // a second copy; it only shows the history and goes
    let exe = s.lagcam.clone();
    test(s, r, &mut w, "second-copy-in-a-freeze", "", &mut |_| {
        let code = Player::start(&exe, &["tray"]).ok().and_then(|mut p| p.ended(8000));
        (code == Some(0), format!("the second one ended with {code:?}"))
    }, &mut |_| (true, String::new()));

    // Sleep: nothing runs, then Windows says that it is awake. These machines cannot sleep, so this is only an imitation.
    println!("  what Windows says about sleep: {}", run("powercfg", &["/a"]).1.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(700).collect::<String>());
    test(s, r, &mut w, "sleep-imitated", "just woke up", &mut |w| {
        let h = hub_window(w.p.pid);
        send(h, WM_POWERBROADCAST, 4, 0, 2000);
        let done = hold(w.p.pid, true);
        sleep(8000);
        let back = hold(w.p.pid, false);
        send(h, WM_POWERBROADCAST, 0x12, 0, 2000);
        (done && back, "stood still for 8 s".into())
    }, &mut |_| {
        // the program leaves the first ten seconds after waking up alone, on purpose
        sleep(11_000);
        (true, String::new())
    });

    // The user is switched away and comes back. GitHub's machines log their user on again at once, so that has to be off.
    auto_logon("0");
    // Last, because the way back needs help from Windows' own account.
    let id = unsafe {
        let mut n = 0;
        windows_sys::Win32::System::RemoteDesktop::ProcessIdToSessionId(std::process::id(), &mut n);
        n
    };
    run("schtasks", &["/create", "/f", "/ru", "SYSTEM", "/sc", "once", "/st", "00:00", "/tn", "rough-back", "/tr", &format!("tscon {id} /dest:console")]);
    test(s, r, &mut w, "user-switched-in-a-freeze", "not the window in front", &mut |_| {
        let before = session_state();
        let mut how = leave_screen();
        let mut states = vec![];
        let mut away_ms = 0;
        for _ in 0..200 {
            let x = session_state();
            if states.last() != Some(&x) {
                states.push(x);
            }
            away_ms += (x == 4) as u32 * 10;
            sleep(10);
        }
        how += &format!("; states {states:?}; {}", run("qwinsta", &[]).1.split_whitespace().collect::<Vec<_>>().join(" "));
        // 0 = at the screen, 4 = switched away
        (before == 0 && away_ms > 0, format!("session {id}: state {before}, away for {away_ms} ms or more, {how}"))
    }, &mut |_| {
        let (_, said) = run("schtasks", &["/run", "/tn", "rough-back"]);
        for _ in 0..50 {
            if session_state() == 0 {
                break;
            }
            sleep(200);
        }
        sleep(1500);
        (session_state() == 0, format!("state {}, {said}", session_state()))
    });
    run("schtasks", &["/delete", "/f", "/tn", "rough-back"]);
    auto_logon("1");
    clean_end(s, r, "home-clean-end", w);
}

/// What a person does to the computer in the course of days, as far as these machines can do it.
fn days(s: &mut Stage, r: &mut Report) {
    let mut v = s.victim("victim.exe");
    let mut w = match s.program("tray", &[]) {
        Ok(w) => w,
        Err(e) => return r.check("days", false, format!("the program did not start: {e}")),
    };
    v.grow_up();
    let recording = || sessions().iter().filter(|x| ours(&x.name)).count();
    let held = ["held"];
    rounds(s, &w, &mut v, &held, 3, 700, "at the beginning");
    let start = usage(w.p.pid).unwrap_or_default();
    println!("  {}", power());

    // Nothing of ours runs, and the clock has moved on when it wakes up. An imitation: these machines cannot sleep.
    r.step("asleep and awake, ten times");
    let (mut done, mut sum) = (0, Sum::default());
    for i in 0..10 {
        let h = hub_window(w.p.pid);
        send(h, WM_POWERBROADCAST, 4, 0, 2000);
        let still = hold(w.p.pid, true);
        sleep(3000);
        let clock = set_clock(if i % 2 == 0 { 1 } else { -1 });
        let goes = hold(w.p.pid, false);
        send(h, WM_POWERBROADCAST, 0x12, 0, 2000);
        send(h, WM_POWERBROADCAST, 7, 0, 2000);
        done += (still && clock && goes) as u32;
        sleep(11_000); // the first ten seconds are left alone on purpose
        sum.join(rounds(s, &w, &mut v, &held, 1, 700, &format!("morning {i}")));
    }
    r.check("asleep-ten-times", done == 10 && sum.wrong == 0 && sum.answered() == 10 && w.alive() && recording() >= 2, format!("nights={done} {}", sum.text()));

    r.step("a restart is announced and called off, three times");
    let (mut done, mut sum) = (0, Sum::default());
    for i in 0..3 {
        let h = hub_window(w.p.pid);
        // the second time Windows says that it wants to replace files, as its update does
        let why = if i == 1 { 1 } else { 0 };
        done += (send(h, WM_QUERYENDSESSION, 0, why, 5000) && send(h, WM_ENDSESSION, 0, why, 5000)) as u32;
        sum.join(rounds(s, &w, &mut v, &held, 1, 700, "called off"));
    }
    r.check("restart-called-off", done == 3 && sum.wrong == 0 && sum.answered() == 3 && w.alive() && recording() >= 2, format!("announced={done} {}", sum.text()));

    r.step("screens go dark, come back and change, ten times");
    println!("  screens Windows knows: {}", screens());
    let (mut done, mut sum) = (0, Sum::default());
    let sizes = [(1280u32, 1024u32), (800, 600), (1280, 720), (1024, 768)];
    for i in 0..10 {
        let dark = |how: isize| unsafe { PostMessageW(HWND_BROADCAST, WM_SYSCOMMAND, 0xf170, how) };
        dark(2);
        sleep(700);
        let (a, b) = sizes[i % 4];
        resize_screen(a, b);
        dark(-1);
        sleep(700);
        done += (screen_size().0 == a as i32 && screen_size().1 == b as i32) as u32;
        sum.join(rounds(s, &w, &mut v, &held, 1, 700, &format!("screen {a}x{b}")));
    }
    r.check("screens-ten-times", done == 10 && sum.wrong == 0 && sum.answered() == 10 && w.alive() && recording() >= 2, format!("changed={done} {}", sum.text()));

    r.step("power plans: saving, full power, balanced");
    let plans = ["a1841308-3541-4fab-bc81-f71556f20b4a", "8c5e7fda-e8bf-4a96-9a85-a6e23a8c635c", "381b4222-f694-41f0-9685-ff5bb260df2e"];
    let (mut done, mut sum) = (0, Sum::default());
    for plan in plans.iter().chain(&plans) {
        if run("powercfg", &["/setactive", plan]).0 != 0 {
            run("powercfg", &["/duplicatescheme", plan, plan]);
            run("powercfg", &["/setactive", plan]);
        }
        done += run("powercfg", &["/getactivescheme"]).1.contains(plan) as u32;
        sum.join(rounds(s, &w, &mut v, &held, 1, 700, "power plan"));
    }
    r.check("power-plans", done == 6 && sum.wrong == 0 && sum.answered() == 6 && w.alive(), format!("switched={done} {}", sum.text()));

    let end = usage(w.p.pid).unwrap_or_default();
    r.check("days-nothing-grows", end.private_kb > 0 && end.private_kb <= start.private_kb + 1000 && end.handles <= start.handles + 6 && end.threads <= start.threads + 2, format!("private_kb {} -> {} handles {} -> {} threads {} -> {}", start.private_kb, end.private_kb, start.handles, end.handles, start.threads, end.threads));

    r.step("paused and resumed in the menu, twelve times");
    let (mut done, mut sum, mut away, mut handles) = (0, Sum::default(), Sum::default(), vec![]);
    for _ in 0..12 {
        let until = |on: bool| (0..50).any(|_| {
            sleep(200);
            (recording() > 0) == on
        });
        menu(w.p.pid, 3);
        let off = until(false);
        let t = s.freeze(&mut v, "held", 700, "keeper.exe", 1000);
        w.said(&t, 1500, &mut away, "paused");
        menu(w.p.pid, 3);
        done += (off && until(true)) as u32;
        sleep(1500); // a recording has to reach back before the freeze
        sum.join(rounds(s, &w, &mut v, &held, 1, 700, "resumed"));
        handles.push(usage(w.p.pid).unwrap_or_default().handles);
    }
    r.check("paused-and-resumed", done == 12 && away.silent == 12 && sum.wrong == 0 && sum.answered() == 12 && w.alive() && recording() >= 2, format!("done={done} answers_while_paused={} | resumed: {}", 12 - away.silent, sum.text()));
    r.check("pausing-costs-no-handles", handles.len() == 12 && handles[5] > 0 && handles[11] <= handles[5] + 1, format!("after each: {handles:?}"));

    r.step("the user goes and comes back, twenty times");
    auto_logon("0");
    way_back(true);
    let (mut done, mut quiet, mut sum, mut away, mut handles) = (0, 0, Sum::default(), Sum::default(), vec![]);
    let mut kinds = vec![];
    for _ in 0..20 {
        leave_screen();
        sleep(1500);
        let gone = session_state() == 4;
        let t = s.freeze(&mut v, "held", 700, "keeper.exe", 1000);
        w.said(&t, 3000, &mut away, "nobody at the screen");
        quiet += (recording() == 0) as u32; // nobody sees this screen, so nothing is recorded
        run("schtasks", &["/run", "/tn", "rough-back"]);
        for _ in 0..50 {
            if session_state() == 0 {
                break;
            }
            sleep(200);
        }
        sleep(1500);
        done += (gone && session_state() == 0) as u32;
        sum.join(rounds(s, &w, &mut v, &held, 1, 700, "back again"));
        handles.push(usage(w.p.pid).unwrap_or_default().handles);
        if handles.len() < 2 || handles[handles.len() - 1] != handles[handles.len() - 2] {
            kinds.push((handles.len(), run("handles.exe", &[&w.p.pid.to_string()]).1)); // which ones came or went
        }
    }
    way_back(false);
    auto_logon("1");
    r.check("user-comes-and-goes", done == 20 && quiet == 20 && sum.wrong + away.wrong == 0 && sum.answered() == 20 && w.alive() && recording() >= 2, format!("switched={done} no_recording_while_away={quiet} while away: {} | back: {}", away.text(), sum.text()));

    println!("  kinds, before and after: {kinds:?}");
    // Windows' parts come once and stay; what is lost at every switch would be 10 more in the second half
    r.check("switching-costs-no-handles", handles.len() == 20 && handles[9] > 0 && handles[19] <= handles[9] + 1, format!("after each: {handles:?}"));
    clean_end(s, r, "days-clean-end", w);

    // Installed as a user does it. A restart is imitated: everything ends at once, recordings too, only files stay.
    r.step("installed; then the computer restarts, three times");
    let here = || -> Vec<u32> { processes().iter().filter(|p| p.name.eq_ignore_ascii_case("hitchhound.exe")).map(|p| p.pid).collect() };
    let ready = || -> u128 {
        let a = Instant::now();
        while a.elapsed() < Duration::from_secs(15) && (here().is_empty() || recording() < 2) {
            sleep(20);
        }
        a.elapsed().as_millis()
    };
    let history = || -> String {
        let all = std::fs::read_dir("C:\\Program Files\\Hitchhound\\data").into_iter().flatten().flatten();
        all.map(|u| std::fs::read_to_string(u.path().join("history.txt")).unwrap_or_default()).collect()
    };
    let did = |lagcam: &str, args: &[&str]| Player::start(lagcam, args).ok().and_then(|mut p| p.ended(60_000));
    let code = did(&s.lagcam, &["install"]);
    let mut times = vec![ready()];
    let task = tasks();
    let (mut named, mut files, mut dirty) = (0, 0, 0);
    for _ in 0..3 {
        v.ready();
        v.p.tell("sleep 4500");
        sleep(2500);
        let mut all = processes();
        all.retain(|p| p.name.eq_ignore_ascii_case("hitchhound.exe"));
        all.sort_by_key(|p| !command_line(p.pid).contains(" guard ")); // the guard first, or it would clean up
        all.iter().for_each(|p| {
            kill(p.pid);
        });
        for x in sessions().iter().filter(|x| ours(&x.name)) {
            stop_session(&x.name);
        }
        files += !leftovers().is_empty() as u32;
        v.truth(9000);
        let started = task.first().map(|t| run("schtasks", &["/run", "/tn", t])); // what Windows does when the user logs on
        times.push(ready());
        if here().is_empty() {
            println!("  not started: {started:?}, tasks of ours: {task:?}");
        }
        sleep(500);
        dirty += !leftovers().is_empty() as u32;
        let old = history().lines().count();
        v.front();
        s.freeze(&mut v, "held", 900, "keeper.exe", 3000);
        named += (0..80).any(|_| {
            sleep(100);
            history().lines().skip(old).any(|l| l.contains("keeper.exe"))
        }) as u32;
    }
    r.check("restarts", code == Some(0) && task.len() == 1 && files == 3 && dirty == 0 && named == 3 && times.iter().all(|t| *t < 5000), format!("install={code:?} watching_after_ms={times:?} files_left_by_the_restart={files} still_there_after_the_start={dirty} next_freeze_named_in_the_history={named} of 3"));
    let gone = did(&s.lagcam, &["uninstall"]);
    sleep(1000);
    let after = tasks();
    r.check("uninstalled", gone == Some(0) && here().is_empty() && s.left().is_empty() && history().is_empty() && task.len() == 1 && after.is_empty(), format!("exit={gone:?} programs={} left=[{}] history={} tasks_before={} tasks_after={}", here().len(), s.left(), history().len(), task.len(), after.len()));

    r.step("killed, and then removed without another start");
    let code = did(&s.lagcam, &["install"]);
    ready();
    v.ready();
    v.p.tell("sleep 4500");
    sleep(2500);
    let mut all = processes();
    all.retain(|p| p.name.eq_ignore_ascii_case("hitchhound.exe"));
    all.sort_by_key(|p| !command_line(p.pid).contains(" guard "));
    all.iter().for_each(|p| {
        kill(p.pid);
    });
    v.truth(9000);
    let files = leftovers().len();
    let gone = did(&s.lagcam, &["uninstall"]);
    sleep(1000);
    r.check("uninstalled-after-a-kill", code == Some(0) && gone == Some(0) && files > 0 && s.left().is_empty() && tasks().is_empty(), format!("exit={gone:?} files_left_by_the_kill={files} left=[{}] tasks={}", s.left(), tasks().len()));
}

/// Our tasks in Windows' Task Scheduler: every user has one of his own.
fn tasks() -> Vec<String> {
    let all = run("schtasks", &["/query", "/fo", "csv", "/nh"]).1;
    let mut t: Vec<String> = all.split('"').filter(|x| x.starts_with("\\Hitchhound")).map(|x| x.to_string()).collect();
    t.dedup();
    t
}

/// GitHub's machines log their user on again at once, unless this is "0".
fn auto_logon(on: &str) {
    run("reg", &["add", "HKLM\\SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion\\Winlogon", "/v", "AutoAdminLogon", "/t", "REG_SZ", "/d", on, "/f"]);
}

/// Bringing the user back to the screen needs Windows' own account: a task for it, or its end.
fn way_back(on: bool) {
    let mut id = 0;
    unsafe { windows_sys::Win32::System::RemoteDesktop::ProcessIdToSessionId(std::process::id(), &mut id) };
    if on {
        run("schtasks", &["/create", "/f", "/ru", "SYSTEM", "/sc", "once", "/st", "00:00", "/tn", "rough-back", "/tr", &format!("tscon {id} /dest:console")]);
    } else {
        run("schtasks", &["/delete", "/f", "/tn", "rough-back"]);
    }
}
