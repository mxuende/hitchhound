//! One day from morning to evening: prepares the computer, starts the program under test as its user has it (with its icon
//! and its notes), lets the person live, stops everything, and hands the two lists to the judge.
use super::act::free_mb;
use super::crew::Crew;
use super::evidence::Watch;
use super::play::{say, Player, DOING, FULL};
use super::sys::*;
use crate::day::{self, Person};
use crate::json::Json;
use crate::judge::{said, Silence};
use crate::report::{Cost, Day as Paper, Seen};
use crate::rng::Rng;
use std::io::Write;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Security::*;
use windows_sys::Win32::System::Memory::*;
use windows_sys::Win32::System::ProcessStatus::*;
use windows_sys::Win32::System::Threading::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

pub struct Day {
    pub person: Person,
    pub seed: u64,
    /// The length of the play, and how long a day it stands for.
    pub minutes: u64,
    pub hours: u64,
    pub program: PathBuf,
    pub root: PathBuf,
}

fn random_file(path: &Path, mb: u64, seed: u64) -> Result<(), String> {
    let mut f = std::fs::File::create(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut r = Rng::new(seed, "file");
    let mut b = vec![0u8; 1 << 20];
    for _ in 0..mb {
        b.chunks_exact_mut(8).for_each(|w| w.copy_from_slice(&r.next().to_le_bytes()));
        f.write_all(&b).map_err(|e| e.to_string())?;
    }
    f.sync_all().map_err(|e| e.to_string())
}
fn picture(path: &Path, side: u32) -> Result<(), String> {
    let row = side * 3;
    let mut b = b"BM".to_vec();
    for v in [row * side + 54, 0, 54, 40, side, side, 1 | 24 << 16, 0, row * side, 2835, 2835, 0, 0] {
        b.extend_from_slice(&v.to_le_bytes());
    }
    b.extend((0..row * side).map(|i| (i / row / 7 + i % row / 5) as u8));
    std::fs::write(path, b).map_err(|e| e.to_string())
}

/// The program under test, in a box that counts everything it and its helpers use.
struct Tested {
    child: Child,
    job: Job,
    log: PathBuf,
    memory: Arc<Mutex<Vec<(u64, u64)>>>,
}
impl Tested {
    fn start(exe: &Path, dir: &Path) -> Result<Tested, String> {
        step("starting our program", 60);
        let log = dir.join("answers.jsonl");
        // As on every day: with the icon and with real notes. Only the limit on looks per hour is off, because this hour stands for many.
        let child = Command::new(exe).args(["tray", "--no-limit", "--log"]).arg(&log).creation_flags(CREATE_NO_WINDOW).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::inherit()).spawn().map_err(|e| format!("{}: {e}", exe.display()))?;
        let job = Job::new();
        job.take(&child);
        for i in 0.. {
            if std::fs::read_to_string(&log).is_ok_and(|t| t.contains("\"state\"")) {
                break;
            }
            if i > 200 {
                return Err(format!("our program did not begin to watch; its log: {}", std::fs::read_to_string(&log).unwrap_or_default()));
            }
            nudge(1, 0);
            sleep(100);
        }
        Ok(Tested { child, job, log, memory: Arc::default() })
    }
    fn weigh(&self) {
        use std::os::windows::io::AsRawHandle;
        unsafe {
            let mut m: PROCESS_MEMORY_COUNTERS_EX = std::mem::zeroed();
            m.cb = std::mem::size_of_val(&m) as u32;
            if GetProcessMemoryInfo(self.child.as_raw_handle(), (&raw mut m).cast(), m.cb) != 0 {
                self.memory.lock().unwrap_or_else(|e| e.into_inner()).push((m.PrivateUsage as u64 >> 10, m.WorkingSetSize as u64 >> 10));
            }
        }
    }
    fn own_ms(&self) -> f64 {
        use std::os::windows::io::AsRawHandle;
        unsafe {
            let mut t: [FILETIME; 4] = std::mem::zeroed();
            let [a, b, c, d] = &mut t;
            GetProcessTimes(self.child.as_raw_handle(), a, b, c, d);
            let n = |f: &FILETIME| (u64::from(f.dwHighDateTime) << 32 | u64::from(f.dwLowDateTime)) as f64 / 10_000.0;
            n(&t[2]) + n(&t[3])
        }
    }
    fn stop(mut self, trouble: &mut Vec<String>) -> (Vec<Json>, Cost) {
        step("stopping our program", 90);
        let (all_ms, written, programs) = self.job.used();
        let memory = self.memory.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let cost = Cost { own_ms: self.own_ms(), all_ms, written, looks: programs.saturating_sub(1), private_kb: memory.iter().map(|m| m.0).max().unwrap_or(0), working_kb: memory.iter().map(|m| m.1).max().unwrap_or(0) };
        if let Ok(Some(s)) = self.child.try_wait() {
            trouble.push(format!("our program had already ended: {s}"));
        }
        for i in 0..300 {
            let w = unsafe { FindWindowW(wide("LagCamHub").as_ptr(), null()) };
            if !w.is_null() && i % 50 == 0 {
                unsafe { PostMessageW(w, WM_CLOSE, 0, 0) };
            }
            if let Ok(Some(s)) = self.child.try_wait() {
                if !s.success() {
                    trouble.push(format!("our program ended with {s}"));
                }
                break;
            }
            if i == 299 {
                trouble.push("our program did not stop within 30 s".into());
                let _ = self.child.kill();
                ps("logman query -ets | select-string 'LagCam' | % { logman stop ($_.Line -split '  ')[0] -ets }");
            }
            sleep(100);
        }
        (std::fs::read_to_string(&self.log).unwrap_or_default().lines().filter_map(|l| Json::parse(l).ok()).collect(), cost)
    }
}

/// Watches the corner of the screen: when did a note appear, and what was the person doing at that moment?
fn notes(stop: Arc<AtomicBool>, out: Arc<Mutex<Vec<(i64, Seen)>>>) {
    let class = wide("LagCamNote");
    let mut open: Option<usize> = None;
    let mut last_front = front();
    while !stop.load(Relaxed) {
        sleep(60);
        let w = unsafe { FindWindowW(class.as_ptr(), null()) };
        let there = !w.is_null() && unsafe { IsWindowVisible(w) } != 0;
        let now = front();
        let mut all = out.lock().unwrap_or_else(|e| e.into_inner());
        if there && open.is_none() {
            let typed = ms(qpc() - LAST_KEY.load(Relaxed));
            all.push((
                qpc(),
                Seen {
                    typing_ms: typed,
                    full: FULL.load(Relaxed),
                    doing: DOING.lock().unwrap_or_else(|e| e.into_inner()).clone(),
                    front: name_of(now.pid),
                    took_front: now.hwnd == w as isize && last_front.hwnd != now.hwnd,
                    stayed_ms: 0.0,
                    ..Seen::default()
                },
            ));
            open = Some(all.len() - 1);
        } else if let (false, Some(i)) = (there, open) {
            all[i].1.stayed_ms = ms(qpc() - all[i].0);
            open = None;
        }
        last_front = now;
    }
}

/// Takes physical memory away, so that this computer looks like an old one. Runs as the system, which may do that.
pub fn balloon(mb: usize) {
    unsafe {
        let mut token = null_mut();
        OpenProcessToken(GetCurrentProcess(), TOKEN_ADJUST_PRIVILEGES | TOKEN_QUERY, &mut token);
        let mut p: TOKEN_PRIVILEGES = std::mem::zeroed();
        p.PrivilegeCount = 1;
        LookupPrivilegeValueW(null(), wide("SeLockMemoryPrivilege").as_ptr(), &mut p.Privileges[0].Luid);
        p.Privileges[0].Attributes = SE_PRIVILEGE_ENABLED;
        AdjustTokenPrivileges(token, 0, &p, 0, null_mut(), null_mut());
        // Pages that belong to nobody's working set: no program looks guilty of them.
        let mut left = mb * 256;
        while left > 0 {
            let mut n = left.min(65_536);
            let mut frames = vec![0usize; n];
            if AllocateUserPhysicalPages(GetCurrentProcess(), &mut n, frames.as_mut_ptr()) == 0 || n == 0 {
                break;
            }
            left -= n;
        }
    }
    sleep(u32::MAX);
}

/// Two processors and 4 GB, all programs that make a good start in the morning, the search indexer at work.
fn old_computer(dir: &Path) {
    let exe = dir.join("ramlimit.exe");
    let _ = std::env::current_exe().map(|e| std::fs::copy(e, &exe));
    let before = free_mb();
    let take = before.saturating_sub(3_300);
    say(&ps(&format!(
        "schtasks /create /f /tn dayballoon /sc once /st 00:00 /ru SYSTEM /tr '{} balloon {take}' | Out-Null; schtasks /run /tn dayballoon | Out-Null; Set-Service WSearch -StartupType Manual; Start-Service WSearch; (Get-Service WSearch).Status",
        exe.display()
    )));
    sleep(6_000);
    unsafe {
        SetProcessAffinityMask(GetCurrentProcess(), 0b11);
        for w in windows() {
            if let Some(h) = Handle::new(OpenProcess(PROCESS_SET_INFORMATION | PROCESS_QUERY_INFORMATION, 0, w.pid)) {
                SetProcessAffinityMask(h.0, 0b11);
            }
        }
    }
    say(&format!("an old computer: 2 processors, {} MB free of {before}", free_mb()));
}

impl Day {
    pub fn play(&self) -> Result<(), String> {
        let started = qpc();
        println!("== a day of the {}, seed {}, {} minutes for {} hours", self.person.key(), self.seed, self.minutes, self.hours);
        let dir = self.root.join(format!("{}-{}", self.person.key(), self.seed));
        std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        self.morning(&dir)?;
        let tested = Tested::start(&self.program, &dir)?;
        if self.person == Person::Parent {
            old_computer(&dir);
        }
        let job = Job::new();
        step("starting the household programs", 90);
        let crew = Crew::start(&dir, self.seed, &job)?;
        say(&format!("cast: {}", crew.list()));
        let watch = Watch::new();
        let (stop, seen) = (Arc::new(AtomicBool::new(false)), Arc::new(Mutex::new(vec![])));
        let t = (stop.clone(), seen.clone());
        std::thread::spawn(move || notes(t.0, t.1));

        let plants = day::plants(self.person, self.seed, self.minutes);
        let mut habits = Rng::new(self.seed, "habits");
        let mut p = Player::new(self.person, self.seed, &dir, crew, job);
        let start = qpc();
        let end = start + self.minutes as i64 * 60 * freq();
        let (mut due, mut last) = (plants.iter().peekable(), "");
        p.book();
        while qpc() < end {
            tested.weigh();
            if let Some(x) = due.next_if(|x| ms(qpc() - start) >= x.at_ms as f64) {
                p.trouble(x, &watch);
                if day::needs_window(x.kind) {
                    continue;
                }
            }
            let next = day::next(self.person, &mut habits, last);
            // Nobody feels a freeze while he is away: trouble that is due waits until he is back.
            let next = if next == "coffee" && p.planted.last().is_some_and(|x| qpc() < x.to) { "read" } else { next };
            p.activity(next);
            last = next;
            p.think(500, 6_000);
        }
        step("evening", 200);
        let end = qpc();
        sleep(3_500); // the last verdict may still be on its way
        stop.store(true, Relaxed);
        let left = due.count();
        let (gaps, late) = watch.stop();
        let mut trouble = std::mem::take(&mut p.trouble);
        let gone = p.crew.gone();
        if !gone.is_empty() {
            trouble.push(format!("ended by themselves: {}", gone.join(", ")));
        }
        if left > 0 {
            trouble.push(format!("no time left for {left} known freezes"));
        }
        let (log, cost) = tested.stop(&mut trouble);
        let births: Vec<(i64, String)> = std::mem::take(&mut p.diary);
        let planted = std::mem::take(&mut p.planted);
        p.side.kill();
        p.job.kill();
        drop(p);

        // ---- the two lists on one clock ----
        let clock = |q: i64| ms(q - start);
        let doing = |q: i64| births.iter().rev().find(|d| d.0 <= q).map_or(String::new(), |d| d.1.clone());
        let mut silences: Vec<Silence> = vec![];
        for g in &gaps {
            if g.from < start || g.from > end {
                continue;
            }
            let truth = planted.iter().find(|x| match x.pid {
                Some(pid) => pid == g.w.pid && g.to > x.from && g.from < x.to,
                None => g.to > x.from && g.from >= x.from - freq() / 10 && g.from < x.to,
            });
            silences.push(Silence {
                pid: i64::from(g.w.pid),
                name: g.name.clone(),
                from: clock(g.from),
                to: clock(g.to),
                doing: doing(g.from),
                present: g.input_ago_ms < 20_000,
                starting: g.age_ms < 10_000,
                truth: truth.map(|t| t.truth.clone()),
                evidence: g.evidence.clone(),
            });
        }
        let mut counts: std::collections::BTreeMap<String, usize> = Default::default();
        births.iter().for_each(|d| *counts.entry(d.1.clone()).or_default() += 1);
        let paper = Paper {
            title: format!("{} {}", self.person.key(), self.seed),
            minutes: ms(end - start) / 60_000.0,
            hours: self.hours as f64,
            silences,
            said: log.iter().filter(|j| j.get("t").str() == "stall").map(|j| said(j, clock)).collect(),
            skipped: log.iter().filter(|j| j.get("t").str() == "skip").map(|j| (j.get("victim").get("pid").int(), clock(j.get("from_qpc").int()), clock(j.get("to_qpc").int()), j.get("why").str().to_string())).collect(),
            seen: seen.lock().unwrap_or_else(|e| e.into_inner()).iter().map(|(t, s)| Seen { at: clock(*t), ..s.clone() }).collect(),
            planted: planted.iter().map(|x| (x.truth.kind.clone(), clock(x.from), clock(x.to))).collect(),
            activities: counts.iter().map(|(k, n)| format!("{k} {n}")).collect::<Vec<_>>().join(", "),
            errors: log.iter().filter(|j| j.get("t").str() == "error").map(|j| format!("our program: {}", j.get("text").str())).chain(trouble).collect(),
            late: late.iter().map(|(a, b)| ms(b - a)).collect(),
            cost,
        };
        paper.print();
        println!("== took {:.1} minutes", ms(qpc() - started) / 60_000.0);
        let _ = std::io::stdout().flush();
        Ok(())
    }

    /// Everything the person has on the computer already.
    fn morning(&self, dir: &Path) -> Result<(), String> {
        step("making files", 500);
        let f = |n: &str| dir.join(n);
        let w = |n: &str, t: String| std::fs::write(dir.join(n), t).map_err(|e| format!("{n}: {e}"));
        random_file(&f("records.bin"), 900, self.seed)?;
        random_file(&f("flood.bin"), 400, self.seed + 1)?;
        random_file(&f("report.bin"), 260, self.seed + 2)?;
        w("shared.dat", "shared".into())?;
        w("told.txt", "cpu 5".into())?;
        w("notes.txt", "Notes\r\n".into())?;
        let line = format!("{}\r\n", "The quick brown fox jumps over the lazy dog and then goes home for dinner. ".repeat(8));
        w("huge.txt", line.repeat(6 << 20 >> 9))?;
        w("table.csv", format!("name,a,b,c,d\n{}", (0..30_000).map(|i| format!("row {i},{},{},{},{}\n", i % 97, i * 7 % 1013, i % 13, i * i % 9973)).collect::<String>()))?;
        w("letter.html", format!("<h1>A letter</h1>{}", (0..400).map(|i| format!("<p>{i}. {line}</p>")).collect::<String>()))?;
        picture(&f("photo.bmp"), 2_400)?;
        picture(&f("big.bmp"), 9_000)?;
        let git = r"C:\Program Files\Git";
        ps(&format!("robocopy '{git}' '{}' /E /MT:16 /NFL /NDL /NJH | Out-Null", f("many").display()));
        let src = std::env::current_dir().map_err(|e| e.to_string())?;
        ps(&format!("git clone -q --no-local '{}' '{}'; git config --global --add safe.directory '*'", src.display(), f("src").display()));
        std::fs::write(f("src").join("go.mod"), "module x\ngo 1.21\n").map_err(|e| e.to_string())?;
        ps(&format!("& 'C:\\Program Files\\7-Zip\\7z.exe' a -mx1 '{}' '{}' | Out-Null", f("many.7z").display(), f("many").display()));
        ps("New-Item -Force -Path HKLM:\\SOFTWARE\\Policies\\Microsoft\\Edge | Out-Null; Set-ItemProperty HKLM:\\SOFTWARE\\Policies\\Microsoft\\Edge HideFirstRunExperience 1 -Type DWord");
        let office = r"C:\Program Files\LibreOffice\program\soffice.exe";
        if Path::new(office).exists() {
            say(&format!("office: {}", ps(&format!("& '{office}' --headless --convert-to odt --outdir '{}' '{}' | Out-String", dir.display(), f("letter.html").display()))));
        } else {
            say("no office on this computer");
        }
        Ok(())
    }
}
