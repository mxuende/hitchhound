//! Tests `src/closer.rs` on real Windows (administrator) with causes we know. See docs/ETL.md.
//!
//! closer scenes <stacks.exe> <folder of the planted DLLs> <rounds> [--load]
//! closer files <locked.exe> <rounds>
//! closer killed <stacks.exe> <folder of the planted DLLs>     what stays when we are killed; what the guard costs
#![allow(dead_code)]
#[cfg(not(windows))]
fn main() {
    eprintln!("only on Windows");
}

#[cfg(windows)]
#[macro_use]
#[path = "../src/sys.rs"]
mod sys;
#[cfg(windows)]
#[path = "../src/cli.rs"]
mod cli;
#[cfg(windows)]
#[path = "../src/closer.rs"]
mod closer;
#[cfg(windows)]
#[path = "../src/cost.rs"]
mod cost;
#[cfg(windows)]
#[path = "../src/etw.rs"]
mod etw;
#[cfg(windows)]
#[path = "../src/explain.rs"]
mod explain;
#[cfg(windows)]
#[path = "../src/hub.rs"]
mod hub;
#[cfg(windows)]
#[path = "../src/logic.rs"]
mod logic;
#[cfg(windows)]
#[path = "../src/setup.rs"]
mod setup;
#[cfg(windows)]
#[path = "../src/tables.rs"]
mod tables;
#[cfg(windows)]
#[path = "../src/tray.rs"]
mod tray;

#[cfg(windows)]
fn main() {
    real::main();
}

#[cfg(windows)]
mod real {
    use crate::closer::{self, Closer};
    use crate::sys::*;
    use crate::{etw, logic, setup, tables};
    use lagcam_core::model::*;
    use lagcam_etl::{read_with, Recording};
    use std::collections::HashMap;
    use std::io::{BufRead, BufReader, Lines, Write};
    use std::process::{Child, ChildStdout, Command, Stdio};
    use std::time::{Duration, Instant};
    use windows_sys::Win32::System::Threading::CreateMutexW;
    use windows_sys::Win32::UI::WindowsAndMessaging::{PostMessageW, SendMessageTimeoutW, SMTO_NORMAL};

    const ONE: &str = "Local\\Hitchhound closer example";
    fn names() -> [String; 3] {
        ["Recorder", "Delays", "Files"].map(|n| format!("Hitchhound Example {n}"))
    }
    const FREEZE: u32 = 1200;

    /// As in examples/stacks.rs: what happens, whose fault it is ("" = the program's own, or nobody's), what it calls.
    const SCENES: [(&str, &str, &str); 21] = [
        ("sleeper.dll sleeps", "sleeper.dll", "NtDelayExecution"),
        ("cruncher.dll computes", "cruncher.dll", ""),
        ("asker.dll waits for a server", "asker.dll", "NtReadFile"),
        ("sleeper.dll sleeps in many short pieces", "sleeper.dll", "NtDelayExecution"),
        ("a thread of cruncher.dll computes, the window waits", "cruncher.dll", ""),
        ("hook.dll, brought in by another program, sleeps", "hook.dll", "NtDelayExecution"),
        ("a foreign file in System32 sleeps", "hhplant.ime", "NtDelayExecution"),
        ("the program sleeps", "", "NtDelayExecution"),
        ("the program computes", "", ""),
        ("the program sleeps, called by through.dll", "", "NtDelayExecution"),
        ("the program computes, called by through.dll", "", ""),
        ("a thread of the program computes, asker.dll waits for it", "", ""),
        ("own.dll from the program's folder sleeps", "", "NtDelayExecution"),
        ("the program waits for a server", "", "NtReadFile"),
        ("60% the program, 40% sleeper.dll", "", "NtDelayExecution"),
        ("recv from a server that never answers, with a limit", "", "NtDeviceIoControlFile"),
        ("connect to a dead address, with a limit", "", ""),
        ("opens a locked file again and again, 50 ms between", "", "NtDelayExecution"),
        ("pauses of 50 ms, nothing else", "", "NtDelayExecution"),
        ("a helper computes on the program's own order", "", "NtReadFile"),
        ("a helper is busy for somebody else first", "", "NtReadFile"),
    ];
    /// Needs a hook, or a second program at work.
    const LEFT_OUT: [usize; 4] = [2, 5, 13, 20];

    struct Victim {
        child: Child,
        lines: Lines<BufReader<ChildStdout>>,
        window: isize,
        tid: u32,
    }
    impl Victim {
        fn new(exe: &str, folder: &str) -> Victim {
            let mut child = Command::new(exe).args(["--victim", folder]).stdout(Stdio::piped()).spawn().unwrap();
            let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
            let l: Vec<i64> = lines.next().unwrap().unwrap().split(' ').filter_map(|x| x.parse().ok()).collect();
            Victim { child, lines, window: l[0] as isize, tid: l[1] as u32 }
        }
        fn answers(&self, ms: u32) -> bool {
            unsafe { SendMessageTimeoutW(self.window as _, 0, 0, 0, SMTO_NORMAL, ms, &mut 0) != 0 }
        }
    }
    impl Drop for Victim {
        fn drop(&mut self) {
            let _ = self.child.kill();
        }
    }

    /// How long was the thread in whose code? A wait by the stack that came with its end, computing by samples.
    fn sums(t: &Trace, tid: Tid, from: Ns, to: Ns, deep: u32, out: &mut HashMap<String, u64>) {
        let innermost = |s: &Stack| {
            let m = s.modules.iter().find(|m| m.part_of != PartOf::Windows)?;
            let name = t.strings[m.file as usize].rsplit('\\').next().unwrap_or("").to_string();
            Some(if m.part_of == PartOf::Others { name } else { String::new() })
        };
        let of = |ts: Ns| t.stacks.iter().skip_while(move |s| s.t < ts);
        let (mut since, mut away, mut by) = (from, None, None);
        for e in t.events.iter().take_while(|e| e.t <= to + 50_000_000) {
            match e.kind {
                Kind::Wake { target, by: Waker::Thread(w) } if target == tid => by = Some(w),
                Kind::Wake { target, .. } if target == tid => by = None,
                Kind::Switch { prev, next, .. } if prev == tid || next == tid => {
                    let (a, b) = (since.max(from), e.t.min(to));
                    let gone = away.unwrap_or(next == tid);
                    if a < b && gone {
                        let same = by.filter(|w| t.threads.get(w).map(|x| x.pid) == t.threads.get(&tid).map(|x| x.pid) && *w != tid);
                        if let (Some(w), 1..) = (same, deep) {
                            sums(t, w, a, b, deep - 1, out);
                        } else if let Some(k) = of(e.t).take_while(|s| s.t == e.t).find(|s| s.tid == tid).and_then(innermost) {
                            *out.entry(k).or_default() += b - a;
                        }
                    } else if a < b {
                        let all: Vec<_> = of(a).take_while(|s| s.t < b).filter(|s| s.tid == tid && t.strings[s.call as usize].is_empty()).filter_map(innermost).collect();
                        all.iter().for_each(|k| *out.entry(k.clone()).or_default() += (b - a) / all.len() as u64);
                    }
                    (since, away, by) = (e.t, Some(prev == tid), None);
                }
                _ => {}
            }
        }
    }

    fn milliseconds(what: &str, v: &mut [f64]) {
        v.sort_by(f64::total_cmp);
        println!("{what:28} {:.2} ms, longest {:.2} ms ({} times)", v.get(v.len() / 2).unwrap_or(&0.0), v.last().unwrap_or(&0.0), v.len());
    }

    /// Saves the ring as our program does and reads it with what the closer look has seen.
    fn save(rec: &etw::Session, c: &Closer, took: &mut [Vec<f64>; 5]) -> (Recording, String, Vec<u8>, String) {
        let folder = setup::Folder::new().unwrap();
        let etl = folder.file("look.etl");
        rec.save(&etl).map_err(|e| e.text).unwrap();
        let mut timed = |i: usize, t: Instant| took[i].push(t.elapsed().as_secs_f64() * 1e3);
        let t = Instant::now();
        c.hand_over(&etl, Duration::from_millis(300));
        timed(2, t);
        let bytes = std::fs::read(&etl).unwrap();
        let known = tables::known(now_file_time());
        let t = Instant::now();
        let mut r = read_with(&bytes, &known).unwrap();
        timed(3, t);
        let t = Instant::now();
        let note = closer::fill(&mut r, &bytes, &etl);
        timed(4, t);
        let saw = std::fs::read_to_string(folder.file("closer.txt")).unwrap_or_default();
        (r, note, bytes, saw)
    }
    const STEPS: [&str; 5] = ["look() returned after", "over() returned after", "hand_over() waited", "reading the recording", "filling in the closer look"];

    /// Prints a small real piece of a recording for tests/stacks.rs of the reader: P name, F files in memory, E events.
    fn piece(name: &str, bytes: &[u8], saw: &str, pid: u32, tid: u32, from: u64, to: u64) {
        let word = |d: &[u8], i: usize| d.get(i..i + 4).map_or(0, |b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]));
        let mut addresses = vec![];
        let mut samples = 0;
        println!("P\t{name}\t{pid}\t{tid}\t{from}\t{to}");
        let _ = lagcam_etl::raw(bytes, |e| {
            if e.ts < from - 1000 || e.ts > to + 100_000 {
                return;
            }
            samples += (e.hook == 0x0f2e && word(e.data, 8) == tid) as u32;
            let ours = match e.hook {
                0x0524 => word(e.data, 0) == tid || word(e.data, 4) == tid,
                0x0f2e => word(e.data, 8) == tid && samples <= 6,
                0x1820 => word(e.data, 8) == pid && word(e.data, 12) == tid && samples <= 6,
                _ => false,
            };
            if ours {
                if e.hook == 0x1820 {
                    addresses.extend(e.data.chunks_exact(8).skip(2).map(|b| u64::from_le_bytes(b.try_into().unwrap())).filter(|a| *a < 1 << 47));
                }
                println!("E\t{}\t{}\t{:x}\t{}", e.ts, e.cpu, e.hook, e.data.iter().map(|b| format!("{b:02x}")).collect::<String>());
            }
        });
        for l in saw.lines().filter(|l| l.starts_with("file\t")) {
            let f: Vec<&str> = l.split('\t').collect();
            let (a, b): (u64, u64) = (f[1].parse().unwrap(), f[2].parse().unwrap());
            if addresses.iter().any(|x| (a..b).contains(x)) {
                println!("F\t{a}\t{b}\t{}", f[3]);
            }
        }
    }

    fn recorder() -> etw::Session {
        etw::Session::recorder(&names()[0], logic::ring(cpus(), &[])).unwrap()
    }
    fn stats() -> [Option<etw::Stats>; 3] {
        names().map(|n| etw::stats(&n))
    }

    fn scenes(exe: &str, folder: &str, rounds: usize, busy: bool) {
        if busy {
            (0..cpus()).for_each(|_| drop(std::thread::spawn(|| loop { std::hint::black_box(qpc()); })));
        }
        std::fs::write("locked.txt", "x").unwrap();
        use std::os::windows::fs::OpenOptionsExt;
        let _locked = std::fs::OpenOptions::new().write(true).share_mode(0).open("locked.txt").unwrap();
        let rec = recorder();
        let c = Closer::new(names(), ONE);
        let mut v = Victim::new(exe, folder);
        let mut took: [Vec<f64>; 5] = Default::default();
        let mut total = [0; 3];
        println!("right / not sure / wrong; how often the call was the right one; whole stacks of all\n");
        let (mut notes, mut shown) = (String::new(), false);
        for (k, (name, guilty, call)) in SCENES.iter().enumerate().filter(|s| !LEFT_OUT.contains(&s.0)) {
            let (mut n, mut calls, mut whole, mut wrong) = ([0; 3], 0, [0, 0], vec![]);
            for round in 0..rounds {
                let sent = Instant::now();
                unsafe { PostMessageW(v.window as _, 0x8001, k, FREEZE as isize) };
                std::thread::sleep(Duration::from_millis(20));
                while sent.elapsed() < Duration::from_millis(300) && !v.answers(50) {}
                let t = Instant::now();
                c.look(v.child.id(), v.tid);
                took[0].push(t.elapsed().as_secs_f64() * 1e3);
                while !v.answers(5000) {}
                let t = Instant::now();
                c.over();
                took[1].push(t.elapsed().as_secs_f64() * 1e3);
                std::thread::sleep(Duration::from_millis(100));
                let l: Vec<u64> = v.lines.next().unwrap().unwrap().split(' ').filter_map(|x| x.parse().ok()).collect();
                let (r, note, bytes, saw) = save(&rec, &c, &mut took);
                let (from, to) = (r.ns(l[0]), r.ns(l[1]));
                let mut sum = HashMap::new();
                sums(&r.trace, v.tid, from, to, 2, &mut sum);
                let named = sum.iter().find(|s| *s.1 as f64 >= 0.6 * (to - from) as f64).map(|s| s.0.clone());
                n[match &named {
                    Some(x) if x == guilty => 0,
                    None => 1,
                    _ => {
                        wrong.push(format!("{sum:?} {note}"));
                        2
                    }
                }] += 1;
                let mine = || r.trace.stacks.iter().filter(|s| s.tid == v.tid && s.t > from && s.t < to + 5_000_000);
                calls += mine().any(|s| r.trace.strings[s.call as usize] == *call) as u32;
                whole = [whole[0] + mine().filter(|s| s.complete).count(), whole[1] + mine().count()];
                if round == 0 && !busy && [1, 3, 4, 6].contains(&k) {
                    piece(name, &bytes, &saw, v.child.id(), v.tid, l[0], l[1]);
                }
                if round == 0 {
                    notes += &format!("{name}: {note}; {} KB, lost {}, refused {:?}\n", bytes.len() >> 10, r.trace.lost, r.trace.refused);
                }
                if named.is_none() && !shown {
                    shown = true;
                    println!("  not sure, for example: {sum:?} of {} ms; {note}", (to - from) / 1_000_000);
                }
            }
            println!("{name:58} {:>3}/{}/{}   call {calls:>2}   whole {} of {}", n[0], n[1], n[2], whole[0], whole[1]);
            wrong.iter().take(2).for_each(|w| println!("  WRONG {}", w.chars().take(300).collect::<String>()));
            (0..3).for_each(|i| total[i] += n[i]);
        }
        println!("{:58} {:>3}/{}/{}\n\n{notes}", "all", total[0], total[1], total[2]);
        STEPS.iter().zip(&mut took).for_each(|(s, t)| milliseconds(s, t));
        drop(v);
        let t = Instant::now();
        drop(c);
        println!("ending took {:.1} ms; sessions left besides the recorder: {}", t.elapsed().as_secs_f64() * 1e3, stats()[1..].iter().flatten().count());
    }

    /// What is wanted, how the file is held, who may be named (0 = the program itself).
    type Held = (&'static str, &'static str, &'static [(usize, &'static str, u32)], Option<usize>);
    const HELD: [Held; 7] = [
        ("wants to read, one allows nobody", "read", &[(1, "rw", 0)], Some(1)),
        ("wants to write, a reader forbids it", "write", &[(2, "r", 1)], Some(2)),
        ("wants to delete, a reader has it open", "delete", &[(2, "r", 3)], Some(2)),
        ("the program itself has it open", "read", &[(0, "rw", 0)], Some(0)),
        ("two readers forbid writing", "write", &[(1, "r", 1), (2, "r", 1)], None),
        ("one reader forbids writing, another only has it open", "write", &[(1, "r", 3), (2, "r", 1)], None),
        ("only sleeps, its file is open elsewhere", "sleep", &[(2, "r", 7)], None),
    ];

    struct Helper {
        child: Child,
        lines: Lines<BufReader<ChildStdout>>,
    }
    impl Helper {
        fn new(exe: &str, name: &str) -> Helper {
            let copy = std::env::current_dir().unwrap().join(name);
            std::fs::copy(exe, &copy).unwrap();
            let mut child = Command::new(copy).arg("--child").stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
            let lines = BufReader::new(child.stdout.take().unwrap()).lines();
            Helper { child, lines }
        }
        fn ask(&mut self, order: &str) -> String {
            writeln!(self.child.stdin.as_mut().unwrap(), "{order}").unwrap();
            self.hear()
        }
        fn hear(&mut self) -> String {
            self.lines.next().unwrap().unwrap()
        }
    }
    impl Drop for Helper {
        fn drop(&mut self) {
            let _ = self.child.kill();
        }
    }

    fn files(exe: &str, rounds: usize) {
        let rec = recorder();
        let c = Closer::new(names(), ONE);
        let mut all = ["victim.exe", "backup 备份.exe", "reader.exe"].map(|n| Helper::new(exe, n));
        let pids: Vec<u32> = all.iter().map(|h| h.child.id()).collect();
        let mut took: [Vec<f64>; 5] = Default::default();
        let mut total = [0; 3];
        println!("right / not sure / wrong; how much of the freeze is proven");
        for (what, order, held, right) in HELD {
            let file = std::env::current_dir().unwrap().join("我的 file 1.txt").display().to_string();
            let (mut n, mut part, mut said) = ([0; 3], 0.0, String::new());
            for _ in 0..rounds {
                std::fs::write(&file, "x").unwrap();
                for (who, access, share) in held {
                    assert_eq!(all[*who].ask(&format!("hold {access} {share} {file}")), "held");
                }
                let tid: u32 = all[0].ask(&format!("do {order} {FREEZE} {file}")).parse().unwrap();
                let from = qpc();
                std::thread::sleep(Duration::from_millis(300));
                c.look(pids[0], tid);
                assert_eq!(all[0].hear(), "done");
                c.over();
                let to = qpc();
                std::thread::sleep(Duration::from_millis(50));
                let (r, note, _, _) = save(&rec, &c, &mut took);
                let named = r.trace.refused.last().map(|x| x.holder);
                n[match (named, right) {
                    (Some(p), Some(k)) if pids[k] == p => 0,
                    (None, None) => 0,
                    (None, _) => 1,
                    _ => 2,
                }] += 1;
                if let Some(x) = r.trace.refused.last() {
                    part += (x.to - x.from) as f64 / (r.ns(to) - r.ns(from)) as f64;
                }
                said = format!("{:?} {note}", r.trace.refused.last().map(|x| &r.trace.strings[x.file as usize]));
                for h in held {
                    all[h.0].ask("drop");
                }
            }
            println!("{what:54} {:>3}/{}/{}  {:.0}%  {said}", n[0], n[1], n[2], part * 100.0 / rounds as f64);
            (0..3).for_each(|i| total[i] += n[i]);
        }
        println!("{:54} {:>3}/{}/{}\n", "all", total[0], total[1], total[2]);
        STEPS.iter().zip(&mut took).for_each(|(s, t)| milliseconds(s, t));
    }

    /// Looks at a frozen program and waits to be killed.
    fn hold(exe: &str, folder: &str) {
        let _one = Handle(unsafe { CreateMutexW(std::ptr::null(), 1, wide(ONE).as_ptr()) });
        let _rec = recorder();
        let c = Closer::new(names(), ONE);
        let v = Victim::new(exe, folder);
        unsafe { PostMessageW(v.window as _, 0x8001, 7, 4000) };
        std::thread::sleep(Duration::from_millis(300));
        c.look(v.child.id(), v.tid);
        println!("{}", v.child.id());
        std::thread::sleep(Duration::from_secs(60));
    }
    fn powershell(what: &str) -> String {
        let o = Command::new("powershell").args(["-NoProfile", "-Command", what]).output().unwrap();
        String::from_utf8_lossy(&o.stdout).trim().replace("\r\n", " | ")
    }
    fn killed(exe: &str, folder: &str) {
        let me = std::env::current_exe().unwrap();
        let name = me.file_stem().unwrap().to_string_lossy().into_owned();
        let left = || stats().iter().flatten().count();
        for (what, wait) in [("in the middle of a closer look", 700), ("while the closer look begins", 60), ("after it", 6000)] {
            for round in 0..5 {
                let mut h = Command::new(&me).args(["hold", exe, folder]).stdout(Stdio::piped()).spawn().unwrap();
                let mut lines = BufReader::new(h.stdout.take().unwrap()).lines();
                let victim = lines.next().unwrap().unwrap();
                std::thread::sleep(Duration::from_millis(wait));
                if round == 0 && wait == 6000 {
                    let guard: u32 = powershell(&format!("(Get-CimInstance Win32_Process -Filter 'ParentProcessId={} AND Name=\"{name}.exe\"').ProcessId", h.id())).parse().unwrap_or(0);
                    let of = |pid: u32| powershell(&format!("Get-Process -Id {pid} | % {{ \"private $($_.PrivateMemorySize64/1KB) KB, in memory $($_.WorkingSet64/1KB) KB, handles $($_.HandleCount), threads $($_.Threads.Count)\" }}"));
                    let before = tables::switches(guard);
                    std::thread::sleep(Duration::from_secs(10));
                    println!("the guard: {}; its threads ran {:?} times, 10 s later {:?}\nthe recording one: {}", of(guard), before, tables::switches(guard), of(h.id()));
                }
                let before = left();
                h.kill().unwrap();
                let t = Instant::now();
                while left() > 0 && t.elapsed() < Duration::from_secs(5) {
                    std::thread::sleep(Duration::from_millis(5));
                }
                let (ms, after) = (t.elapsed().as_millis(), left());
                let mut processes = String::new();
                while t.elapsed() < Duration::from_secs(8) {
                    processes = powershell(&format!("(Get-Process -Name '{name}' | Measure-Object).Count"));
                    if processes == "1" {
                        break;
                    }
                }
                println!("killed {what}: {before} sessions before, {after} after {ms} ms; our processes {processes}, seen after {} ms", t.elapsed().as_millis());
                let _ = Command::new("taskkill").args(["/f", "/pid", &victim]).output();
                names().iter().for_each(|n| drop(etw::stop(n)));
            }
        }
    }

    pub fn main() {
        let args: Vec<String> = std::env::args().skip(1).collect();
        let a = |i: usize| args.get(i).map(String::as_str).unwrap_or("");
        match a(0) {
            "guard" => drop(closer::guard(&args[1..])),
            "scenes" => scenes(a(1), a(2), a(3).parse().unwrap_or(5), a(4) == "--load"),
            "files" => files(a(1), a(2).parse().unwrap_or(5)),
            "hold" => hold(a(1), a(2)),
            "killed" => killed(a(1), a(2)),
            _ => println!("scenes, files or killed"),
        }
    }
}
