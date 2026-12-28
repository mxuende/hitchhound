//! One day from morning to evening: prepares the computer, starts the program under test as its user has it (with its icon
//! and its notes), lets the person live, stops everything, and hands the two lists to the judge.
use super::act::free_mb;
use super::crew::Crew;
use super::evidence::Watch;
use super::play::{say, wild, Player, DOING, FULL};
use super::sys::*;
use crate::day;
use crate::json::Json;
use crate::judge::{said, shows, Hit, Silence, Truth};
use crate::life::Life;
use crate::report::{Cost, Day as Paper, Seen, Verdict, Weight};
use crate::rng::Rng;
use lagcam_face::PRODUCT;
use std::io::Write;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Security::*;
use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
use windows_sys::Win32::System::Diagnostics::Etw::{QueryAllTracesW, EVENT_TRACE_PROPERTIES};
use windows_sys::Win32::System::Memory::*;
use windows_sys::Win32::System::ProcessStatus::*;
use windows_sys::Win32::System::Threading::*;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{VK_DOWN, VK_RETURN};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

pub struct Day {
    pub life: Life,
    pub program: PathBuf,
    pub root: PathBuf,
    /// Look at every freeze. Finds wrong names faster, but nobody has it like that.
    pub no_limit: bool,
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

/// The program under test, in a box that counts everything it and its helpers use. It may be started late, paused, killed and
/// started again: `off` says when it was not watching.
struct Tested {
    exe: PathBuf,
    no_limit: bool,
    dir: PathBuf,
    child: Option<Child>,
    job: Job,
    logs: Vec<PathBuf>,
    off: Vec<(i64, i64)>,
    /// Every half minute, per start.
    weight: Vec<Vec<Weight>>,
    own_ms: f64,
    said_wrong: Vec<String>,
}
fn hub() -> HWND {
    unsafe { FindWindowW(wide(&format!("{PRODUCT}Hub")).as_ptr(), null()) }
}
impl Tested {
    fn new(exe: &Path, dir: &Path, no_limit: bool) -> Tested {
        Tested { exe: exe.into(), no_limit, dir: dir.into(), child: None, job: Job::new(), logs: vec![], off: vec![(i64::MIN, i64::MAX)], weight: vec![], own_ms: 0.0, said_wrong: vec![] }
    }
    fn run(&self, log: &Path) -> Result<Child, String> {
        // As on every day: with the icon, with real notes, and with its own restraint in looking.
        let c = Command::new(&self.exe).args(["tray"]).args(self.no_limit.then_some("--no-limit")).arg("--log").arg(log).creation_flags(CREATE_NO_WINDOW).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::inherit()).spawn().map_err(|e| format!("{}: {e}", self.exe.display()))?;
        self.job.take(&c);
        Ok(c)
    }
    fn start(&mut self) -> Result<(), String> {
        step("starting our program", 60);
        let log = self.dir.join(format!("answers{}.jsonl", self.logs.len()));
        self.child = Some(self.run(&log)?);
        self.logs.push(log.clone());
        self.weight.push(vec![]);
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
        self.on();
        Ok(())
    }
    fn on(&mut self) {
        if let Some(l) = self.off.last_mut().filter(|l| l.1 == i64::MAX) {
            l.1 = qpc() + freq(); // it needs a moment
        }
    }
    /// Things that happen to it. `what` comes from the life of the person.
    fn event(&mut self, what: &str) {
        step(&format!("our program: {what}"), 240);
        say(&format!("our program: {what}"));
        match what {
            "start" => {
                if let Err(e) = self.start() {
                    self.said_wrong.push(e);
                }
            }
            "pause" | "resume" => {
                if what == "pause" {
                    self.off.push((qpc() - freq() / 2, i64::MAX));
                }
                // The menu of the icon, by keyboard: third entry.
                unsafe {
                    let w = hub();
                    PostMessageW(w, WM_APP + 3, 0, WM_RBUTTONUP as isize);
                    sleep(900);
                    for k in [VK_DOWN, VK_DOWN, VK_DOWN, VK_RETURN] {
                        PostMessageW(w, WM_KEYDOWN, usize::from(k), 0);
                        sleep(80);
                    }
                }
                // On a slow computer Windows takes its time to start or stop a recording.
                let (from, mut records) = (qpc(), what == "pause");
                while records == (what == "pause") && ms(qpc() - from) < 25_000.0 {
                    sleep(700);
                    records = recordings().iter().any(|n| n.contains(PRODUCT) && n.contains("Recorder"));
                }
                say(&format!("{what}: seen after {:.1} s", ms(qpc() - from) / 1000.0));
                if records == (what == "pause") {
                    self.said_wrong.push(format!("after '{what}' in the menu the recording {}", if records { "goes on" } else { "has not begun again" }));
                }
                if what == "resume" {
                    self.on();
                }
            }
            "kill" => {
                self.off.push((qpc() - freq() / 2, i64::MAX));
                self.own_ms += self.own_ms_now();
                if let Some(mut c) = self.child.take() {
                    let _ = c.kill();
                    let _ = c.wait();
                }
            }
            "again" => {
                // Somebody double-clicks it a second time: the second copy must go away, the first must stay.
                let log = self.dir.join("second.jsonl");
                // How long does it take on this computer, right now, to start any program and see it end?
                let other = std::thread::spawn(|| {
                    let from = qpc();
                    let _ = std::process::Command::new("cmd.exe").args(["/c", "exit"]).status();
                    ms(qpc() - from) / 1000.0
                });
                if let Ok(mut c) = self.run(&log) {
                    let (from, mut gone) = (qpc(), false);
                    for _ in 0..600 {
                        sleep(100);
                        if matches!(c.try_wait(), Ok(Some(_))) {
                            gone = true;
                            break;
                        }
                    }
                    let (took, usual) = (ms(qpc() - from) / 1000.0, other.join().unwrap_or(0.0));
                    say(&format!("the second copy went away after {took:.1} s: {gone}; cmd /c exit at the same moment took {usual:.1} s"));
                    if took > 10.0 + usual {
                        let last = std::fs::read_to_string(&log).unwrap_or_default().lines().rev().take(3).collect::<Vec<_>>().join(" / ");
                        self.said_wrong.push(format!("a second copy stayed for {took:.0} s, cmd /c exit took {usual:.1} s; its log: {last}"));
                        let _ = c.kill();
                    }
                }
            }
            _ => {}
        }
    }
    fn weigh(&mut self, start: i64) {
        use std::os::windows::io::AsRawHandle;
        let (Some(c), Some(list)) = (&self.child, self.weight.last_mut()) else { return };
        if list.last().is_some_and(|w| ms(qpc() - start) - w.at < 20_000.0) {
            return;
        }
        unsafe {
            let h = c.as_raw_handle();
            let mut m: PROCESS_MEMORY_COUNTERS_EX = std::mem::zeroed();
            m.cb = std::mem::size_of_val(&m) as u32;
            let mut handles = 0;
            if GetProcessMemoryInfo(h, (&raw mut m).cast(), m.cb) != 0 && GetProcessHandleCount(h, &mut handles) != 0 {
                list.push(Weight { at: ms(qpc() - start), private_kb: m.PrivateUsage as u64 >> 10, working_kb: m.WorkingSetSize as u64 >> 10, handles, drawings: GetGuiResources(h, 0) + GetGuiResources(h, 1) });
            }
        }
    }
    fn own_ms_now(&self) -> f64 {
        use std::os::windows::io::AsRawHandle;
        let Some(c) = &self.child else { return 0.0 };
        unsafe {
            let mut t: [FILETIME; 4] = std::mem::zeroed();
            let [a, b, k, u] = &mut t;
            GetProcessTimes(c.as_raw_handle(), a, b, k, u);
            let n = |f: &FILETIME| (u64::from(f.dwHighDateTime) << 32 | u64::from(f.dwLowDateTime)) as f64 / 10_000.0;
            n(&t[2]) + n(&t[3])
        }
    }
    /// Ends it as its menu would. What it leaves behind is somebody else's trouble for ever, so look for it.
    fn stop(&mut self, evening: i64) -> (Vec<Json>, Cost) {
        step("stopping our program", 90);
        let (all_ms, written, programs) = self.job.used();
        let max = |f: fn(&Weight) -> u64| self.weight.iter().flatten().map(f).max().unwrap_or(0);
        let cost = Cost { own_ms: self.own_ms + self.own_ms_now(), all_ms, written, looks: programs.saturating_sub(self.logs.len() as u32), private_kb: max(|w| w.private_kb), working_kb: max(|w| w.working_kb), handles: max(|w| w.handles.into()) };
        if let Some(mut c) = self.child.take() {
            if let Ok(Some(s)) = c.try_wait() {
                self.said_wrong.push(format!("it had ended by itself: {s}"));
            }
            for i in 0..200 {
                if i % 50 == 0 {
                    unsafe { PostMessageW(hub(), WM_CLOSE, 0, 0) };
                }
                if let Ok(Some(s)) = c.try_wait() {
                    if !s.success() {
                        self.said_wrong.push(format!("it ended with {s}"));
                    }
                    break;
                }
                if i == 199 {
                    self.said_wrong.push("it did not stop within 20 s".into());
                    let _ = c.kill();
                }
                sleep(100);
            }
        }
        sleep(1_500);
        step("looking at what our program left behind", 240);
        let exe = self.exe.file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let left = ps(&format!(
            "(logman query -ets | Select-String '{PRODUCT}').Line; Get-Process '{exe}' -ErrorAction SilentlyContinue | % {{ 'still runs: ' + $_.Id }}; (Get-ChildItem C:\\Windows\\Temp -Filter '{PRODUCT}-*').FullName; Get-WinEvent -FilterHashtable @{{ LogName = 'Application'; Id = 1000, 1002; StartTime = (Get-Date).AddMilliseconds(-{}) }} -ErrorAction SilentlyContinue | ? {{ $_.Message -match '{exe}' }} | % {{ 'crash: ' + $_.Message.Split([char]10)[0] }}",
            ms(qpc() - evening) as u64 + 3_600_000
        ));
        if !left.trim().is_empty() {
            self.said_wrong.push(format!("left behind: {}", left.replace(['\r', '\n'], " ")));
            ps(&format!("logman query -ets | Select-String '{PRODUCT}' | % {{ logman stop ($_.Line -split '  ')[0] -ets }}; Remove-Item -Recurse -Force C:\\Windows\\Temp\\{PRODUCT}-*"));
        }
        let lines = self.logs.iter().flat_map(|l| std::fs::read_to_string(l).unwrap_or_default().lines().filter_map(|l| Json::parse(l).ok()).collect::<Vec<_>>()).collect();
        (lines, cost)
    }
}

/// Watches the corner of the screen: when did a note appear, and what was the person doing at that moment?
fn notes(stop: Arc<AtomicBool>, out: Arc<Mutex<Vec<(i64, Seen)>>>) {
    let class = wide(&format!("{PRODUCT}Note"));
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

/// These computers cannot sleep. What can be played: Windows tells everybody that it goes to sleep, the screen goes dark, an
/// hour later by the clock it wakes up. The counter that times the freezes goes on, as it does in real sleep.
fn lid_closed(off: &mut Vec<(i64, i64)>) {
    let from = qpc();
    say("the lid is closed for an hour");
    unsafe {
        let all = HWND_BROADCAST;
        PostMessageW(all, WM_POWERBROADCAST, PBT_APMSUSPEND as usize, 0);
        PostMessageW(all, WM_SYSCOMMAND, SC_MONITORPOWER as usize, 2);
        sleep(9_000);
        ps("Set-Date (Get-Date).AddHours(1) | Out-Null");
        PostMessageW(all, WM_POWERBROADCAST, PBT_APMRESUMEAUTOMATIC as usize, 0);
        PostMessageW(all, WM_POWERBROADCAST, PBT_APMRESUMESUSPEND as usize, 0);
        PostMessageW(all, WM_SYSCOMMAND, SC_MONITORPOWER as usize, -1);
    }
    nudge(30, 20);
    off.push((from, qpc())); // nobody sits before a closed lid
}

/// Windows keeps quiet in the first hour of a new user, and every one of these computers is new. Let the clock go on, so that
/// notes come up as they do on any other day.
fn notes_allowed() {
    let why = || lagcam_face::note::obstacle(false);
    if let Some(w) = why() {
        ps("Stop-Service w32time -Force; Set-Date (Get-Date).AddHours(3) | Out-Null");
        sleep(2_000);
        say(&format!("notes would not come up: {w}; with the clock 3 hours on: {}", why().unwrap_or_else(|| "they would".into())));
    }
}

/// The names of all recordings that run now, asked without a program of Windows: those need half a minute on a slow computer.
fn recordings() -> Vec<String> {
    const SIZE: usize = std::mem::size_of::<EVENT_TRACE_PROPERTIES>() + 4_096;
    let mut room = vec![0u64; SIZE.div_ceil(8) * 64];
    let mut each: Vec<*mut EVENT_TRACE_PROPERTIES> = room.chunks_exact_mut(SIZE.div_ceil(8)).map(|c| c.as_mut_ptr().cast()).collect();
    let mut n = 0;
    unsafe {
        for p in &each {
            (**p).Wnode.BufferSize = SIZE as u32;
            (**p).LoggerNameOffset = std::mem::size_of::<EVENT_TRACE_PROPERTIES>() as u32;
            (**p).LogFileNameOffset = (**p).LoggerNameOffset + 2_048;
        }
        QueryAllTracesW(each.as_mut_ptr(), 64, &mut n);
        each.iter().take(n.min(64) as usize).map(|p| text(std::slice::from_raw_parts(p.cast::<u8>().add((**p).LoggerNameOffset as usize).cast(), 1_024))).collect()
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

/// The programs of the play write too, and a disk without a single byte stops the machinery that writes our log (run 52202660596).
/// So whenever less than half is left, a little is tidied up, as Windows does it.
fn keep_free(mb: u64) {
    let (root, mut free, mut tidied, mut next) = (wide("C:\\"), 0u64, 0, 0);
    loop {
        sleep(150);
        if unsafe { GetDiskFreeSpaceExW(root.as_ptr(), &mut free, null_mut(), null_mut()) } == 0 || free >> 20 >= mb / 2 {
            continue;
        }
        let Ok(f) = std::fs::OpenOptions::new().write(true).open("C:\\dayfill.bin") else { return };
        let more = (mb << 20) - free;
        if f.metadata().and_then(|m| f.set_len(m.len().saturating_sub(more))).is_err() {
            return;
        }
        tidied += more >> 20;
        if tidied >= next {
            next = tidied * 2;
            say(&format!("disk: only {} MB were left, {tidied} MB tidied up so far", free >> 20));
        }
    }
}

/// Makes this computer the one the person has. What cannot be undone by ending programs is undone in `new_again`.
fn computer(life: &Life, dir: &Path) {
    let old = life.old_computer();
    let leave = if old { 3_300 } else { [0, 3_300, 1_600][usize::from(life.level("memory"))] };
    if leave > 0 {
        let exe = dir.join("ramlimit.exe");
        let _ = std::env::current_exe().map(|e| std::fs::copy(e, &exe));
        let before = free_mb();
        ps(&format!("schtasks /create /f /tn dayballoon /sc once /st 00:00 /ru SYSTEM /tr '{} balloon {}'; schtasks /run /tn dayballoon", exe.display(), before.saturating_sub(leave)));
        sleep(6_000);
        say(&format!("memory: {} MB free of {before}", free_mb()));
    }
    if old {
        say(&format!("search: {}", ps("Set-Service WSearch -StartupType Manual; Start-Service WSearch; (Get-Service WSearch).Status")));
    }
    let two = old || life.level("processors") == 1;
    unsafe {
        let mask = if two { 0b11 } else { usize::MAX >> (usize::BITS - GetActiveProcessorCount(0).clamp(1, 63)) };
        SetProcessAffinityMask(GetCurrentProcess(), mask);
        for w in windows() {
            if let Some(h) = Handle::new(OpenProcess(PROCESS_SET_INFORMATION | PROCESS_QUERY_INFORMATION, 0, w.pid)) {
                SetProcessAffinityMask(h.0, mask);
            }
        }
    }
    let room = [0u64, 1_200, 40][usize::from(life.level("disk"))];
    if room > 0 {
        say(&format!("disk: {}", ps(&format!("$f = (Get-PSDrive C).Free; fsutil file createnew C:\\dayfill.bin ($f - {room}MB) | Out-Null; [string][int]((Get-PSDrive C).Free / 1MB) + ' MB left on C:'"))));
        std::thread::spawn(move || keep_free(room.min(40)));
    }
    if life.level("desktop") > 0 {
        ps("$d = [Environment]::GetFolderPath('Desktop'); New-Item -Force -ItemType Directory $d | Out-Null; 1..4000 | % { [IO.File]::WriteAllText(\"$d\\day $_.txt\", 'x') }");
    }
    if life.level("recorder") > 0 {
        say(&format!("another recorder: {}", ps("wpr -start CPU; if ($?) { 'runs' }")));
    }
    if life.level("scanner") == 1 {
        ps("Set-MpPreference -DisableRealtimeMonitoring $true");
    }
    // What this computer needs to stay in touch with the world must not starve: it is not part of the play.
    ps("Get-Process Runner.*, hosted-compute-agent, provjobd*, WaAppAgent, WindowsAzureGuestAgent -ErrorAction SilentlyContinue | % { $_.PriorityClass = 'High'; $_.MaxWorkingSet = 400MB; $_.MinWorkingSet = 120MB }");
    if life.level("printer") > 0 {
        say(&format!("printer: {}", ps("Set-Service Spooler -StartupType Automatic; Start-Service Spooler; Add-PrinterPort -Name off77 -PrinterHostAddress 192.0.2.77 -ErrorAction SilentlyContinue; Add-PrinterDriver -Name 'Generic / Text Only'; Add-Printer -Name 'Kitchen printer' -DriverName 'Generic / Text Only' -PortName off77; Get-CimInstance Win32_Printer -Filter \"Name='Kitchen printer'\" | Invoke-CimMethod -MethodName SetDefaultPrinter | Out-Null; (Get-CimInstance Win32_Printer -Filter 'Default=TRUE').Name")));
    }
    if life.level("stick") > 0 {
        stick(dir, true);
    }
    if life.level("network") > 0 {
        let d = dir.join("links").display().to_string();
        ps(&format!("New-Item -Force -ItemType Directory '{d}' | Out-Null; 1..12 | % {{ [IO.File]::WriteAllText(\"{d}\\old $_.url\", \"[InternetShortcut]`r`nURL=file://192.0.2.$_/files/a.txt`r`nIconFile=\\\\192.0.2.$_\\files\\a.ico`r`nIconIndex=0`r`n\") }}"));
    }
}
/// The stick is a small disk in a file. Pulling it out is what Windows calls a surprise.
pub fn stick(dir: &Path, there: bool) {
    // Beside the person's folder: diskpart does not read every script's letters.
    let near = dir.parent().unwrap_or(dir);
    let (file, script) = (near.join("stick.vhdx"), near.join("stick.txt"));
    let new = if file.exists() { "" } else { "create partition primary\r\nformat fs=ntfs quick label=STICK\r\n" };
    let text = match (there, new.is_empty()) {
        (true, false) => format!("create vdisk file=\"{0}\" maximum=900 type=expandable\r\nselect vdisk file=\"{0}\"\r\nattach vdisk\r\n{new}assign letter=U\r\n", file.display()),
        (true, true) => format!("select vdisk file=\"{}\"\r\nattach vdisk\r\n", file.display()),
        _ => format!("select vdisk file=\"{}\"\r\ndetach vdisk\r\n", file.display()),
    };
    let _ = std::fs::write(&script, text);
    let said = ps(&format!("diskpart /s '{}' | Select-Object -Last 3; Test-Path U:\\", script.display()));
    if said.ends_with("True") != there {
        say(&format!("the stick should be {there}: {}", said.replace(['\r', '\n'], " ")));
    }
}

fn new_again() {
    unsafe {
        let mask = usize::MAX >> (usize::BITS - GetActiveProcessorCount(0).clamp(1, 63));
        SetProcessAffinityMask(GetCurrentProcess(), mask);
    }
    ps(&format!("Get-Process -IncludeUserName -ErrorAction SilentlyContinue | ? {{ $_.UserName -like '*\\{0}' }} | Stop-Process -Force; if (Get-LocalUser {0} -ErrorAction SilentlyContinue) {{ Remove-LocalUser {0} }}; Get-Printer 'Kitchen printer' -ErrorAction SilentlyContinue | Remove-Printer", crate::win::crew::OTHER));
    ps("schtasks /end /tn dayballoon; schtasks /delete /f /tn dayballoon; Stop-Process -Name ramlimit -Force; Remove-Item C:\\dayfill.bin; wpr -cancel; Remove-Item ([Environment]::GetFolderPath('Desktop') + '\\day *.txt'); & 'C:\\Program Files\\Windows Defender\\MpCmdRun.exe' -Scan -Cancel; Set-MpPreference -DisableRealtimeMonitoring $false");
}

impl Day {
    pub fn play(&self) -> Result<Verdict, String> {
        let started = qpc();
        let life = &self.life;
        println!("== {}: {}", life.name(), life.words());
        println!("LIFE {}", life.text());
        // Folder names in the person's own script, too.
        let place = ["", "用户", "Пользователь", "مستخدم"][usize::from(life.level("names"))];
        // The system disk of these computers is a slow one over the network, D: is a fast one inside.
        let root = if life.level("drive") > 0 && life.level("disk") == 0 { PathBuf::from("C:\\day") } else { self.root.clone() };
        let dir = root.join(format!("{}{place}", life.name()));
        std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        self.morning(&dir)?;
        step("the computer", 240);
        new_again();
        // Every person is a new user with a day of his own.
        // The place of its settings: until 2026-12-27 with the user, since then beside the program, one folder per user.
        let sid = ps("[Security.Principal.WindowsIdentity]::GetCurrent().User.Value");
        let of = |v: &str| PathBuf::from(std::env::var(v).unwrap_or_default()).join(PRODUCT);
        for settings in [of("LOCALAPPDATA"), of("ProgramFiles").join("data").join(sid.trim())] {
            let _ = std::fs::remove_dir_all(&settings);
            if life.word("ours") == "in Chinese" {
                if let Err(e) = std::fs::create_dir_all(&settings).and_then(|()| std::fs::write(settings.join("settings.txt"), "lang=zh\n")) {
                    say(&format!("settings: {}: {e}", settings.display()));
                }
            }
        }
        notes_allowed();
        let mut tested = Tested::new(&self.program, &dir, self.no_limit);
        let total = life.minutes * 60_000;
        let events: Vec<(u64, &str)> = match life.word("ours") {
            "started late" => vec![(total / 6, "start")],
            "paused and resumed" => vec![(total * 3 / 10, "pause"), (total / 2, "resume")],
            "killed and started again" => vec![(total * 4 / 10, "kill"), (total * 4 / 10 + 5_000, "start")],
            "started twice" => vec![(total * 3 / 10, "again")],
            _ => vec![],
        };
        let watch = Watch::new();
        if events.first().is_none_or(|e| e.1 != "start") {
            tested.start()?;
        }
        step("the computer", 300);
        computer(life, &dir);
        let job = Job::new();
        step("starting the household programs", 90);
        let noise = if life.fixed.is_some() { 4 } else { [4, 0, 9][usize::from(life.level("background"))] };
        let account = life.level("users") + life.level("remote") > 0 && crate::win::crew::other_user(&dir);
        if life.level("remote") > 0 && account {
            wild::remote_ready();
        }
        if life.level("power") > 0 {
            wild::battery(true);
        }
        let other = life.level("users") > 0 && account;
        if life.level("users") > 0 {
            say(&format!("the other user is there: {other}"));
        }
        let crew = Crew::start(&dir, life.seed, usize::from(life.level("names")), noise, other, &job)?;
        say(&format!("cast: {}", crew.list()));
        let (stop, seen) = (Arc::new(AtomicBool::new(false)), Arc::new(Mutex::new(vec![])));
        let t = (stop.clone(), seen.clone());
        std::thread::spawn(move || notes(t.0, t.1));

        let (plants, all_habits) = (life.plants(), life.habits());
        let mut habits = Rng::new(life.seed, "habits");
        let scans = life.level("scanner") == 2;
        let mut p = Player::new(life.clone(), &dir, crew, job);
        let start = qpc();
        let end = start + total as i64 * freq() / 1000;
        let (mut due, mut last, mut events) = (plants.iter().peekable(), "", events.into_iter().peekable());
        if life.level("breaks") > 0 {
            say("a long break is planned");
        }
        let long_break = total / 2;
        let mut rested = life.level("breaks") == 0 || life.minutes < 8;
        if life.level("morning") > 0 {
            step("morning rush", 200);
            p.everything();
        }
        if life.level("evening") > 0 {
            p.evening();
        }
        p.book();
        // Taken from the dock and put back again.
        let mut docks = if life.level("screen") == 1 { vec![0.9, 0.6, 0.3] } else { vec![] };
        let mut away = false;
        let mut lid = life.level("lid") > 0;
        while qpc() < end {
            step("between two things", 300);
            let now = ms(qpc() - start);
            tested.weigh(start);
            if let Some((_, what)) = events.next_if(|e| now >= e.0 as f64) {
                tested.event(what);
            }
            if lid && now >= total as f64 * 0.45 {
                lid = false;
                lid_closed(&mut tested.off);
            }
            if docks.last().is_some_and(|d| now >= total as f64 * d) {
                docks.pop();
                away = !away;
                let size = if away { wild::other_size() } else { None };
                say(&format!("the screen changes to {size:?}: {}", wild::screen(size)));
            }
            if scans && p.side.active() == 0 {
                p.scan();
            }
            if let Some((i, x)) = due.next_if(|x| now >= x.1.at_ms as f64) {
                p.trouble(*i, x, &watch);
                if day::needs_window(x.kind) {
                    continue;
                }
            }
            let next = if !rested && now >= long_break as f64 { "long-break" } else { day::next(&all_habits, &mut habits, last) };
            rested |= next == "long-break";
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
        let look = watch.stop();
        let mut trouble = std::mem::take(&mut p.trouble);
        let gone = p.crew.gone();
        if !gone.is_empty() {
            trouble.push(format!("ended by themselves: {}", gone.join(", ")));
        }
        if left > 0 {
            trouble.push(format!("no time left for {left} known freezes"));
        }
        for (_, what) in events {
            tested.event(what);
        }
        let (log, cost) = tested.stop(start);
        let own: Vec<String> = log.iter().filter(|j| j.get("t").str() == "own memory").map(|j| format!("{}/{}", j.get("after").arr().iter().map(|n| n.int().to_string()).collect::<Vec<_>>().join("+"), j.get("handles").int())).collect();
        own.chunks(16).for_each(|c| say(&format!("our memory in KB / handles after each look: {}", c.join(" "))));
        let diary: Vec<(i64, String)> = std::mem::take(&mut p.diary);
        let planted = std::mem::take(&mut p.planted);
        p.side.kill();
        p.job.kill();
        drop(p);
        step("cleaning the computer", 200);
        wild::screen(None);
        if life.level("remote") > 0 {
            wild::remote_over();
        }
        if life.level("power") > 0 {
            wild::battery(false);
        }
        new_again();

        // ---- the two lists on one clock ----
        let clock = |q: i64| ms(q.saturating_sub(start));
        let doing = |q: i64| diary.iter().rev().find(|d| d.0 <= q).map_or(String::new(), |d| d.1.clone());
        let mut silences: Vec<Silence> = vec![];
        for g in &look.gaps {
            if g.from > end {
                continue;
            }
            // More than one trouble at the same moment: each of them may be named.
            let mut truth: Option<Truth> = None;
            for x in planted.iter().filter(|x| match x.pid {
                Some(pid) => pid == g.w.pid && g.to > x.from && g.from < x.to,
                None => g.to > x.from && g.from >= x.from - freq() / 10 && g.from < x.to,
            }) {
                match &mut truth {
                    None => truth = Some(Truth { index: x.index, ..x.truth.clone() }),
                    Some(t) => t.right.extend(x.truth.right.iter().cloned()),
                }
            }
            let hit = truth.as_ref().map(|t| shows(&t.kind, &g.evidence, ms(g.to - g.from)));
            let truth = truth.filter(|_| hit != Some(Hit::No));
            silences.push(Silence {
                pid: i64::from(g.w.pid),
                name: g.name.clone(),
                from: clock(g.from),
                to: clock(g.to),
                doing: doing(g.from),
                present: g.input_ago_ms < 20_000,
                starting: g.age_ms < 10_000,
                unjudged: hit == Some(Hit::Unknown),
                unwatched: tested.off.iter().any(|o| g.from < o.1 && g.to > o.0),
                truth,
                evidence: g.evidence.clone(),
            });
        }
        let mut counts: std::collections::BTreeMap<String, usize> = Default::default();
        diary.iter().for_each(|d| *counts.entry(d.1.clone()).or_default() += 1);
        let ours = [self.program.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default(), format!("{}.exe", PRODUCT.to_lowercase())];
        let paper = Paper {
            title: life.name(),
            minutes: ms(end - start) / 60_000.0,
            // The four people of the first round live 8 hours in 45 minutes; the others live their minutes.
            hours: if life.fixed.is_some() { 8.0 } else { ms(end - start) / 3_600_000.0 },
            silences,
            said: log.iter().filter(|j| j.get("t").str() == "stall").map(|j| said(j, clock)).collect(),
            no_limit: self.no_limit,
            skipped: log.iter().filter(|j| j.get("t").str() == "skip").map(|j| (j.get("victim").get("pid").int(), clock(j.get("from_qpc").int()), clock(j.get("to_qpc").int()), j.get("why").str().to_string())).collect(),
            seen: seen.lock().unwrap_or_else(|e| e.into_inner()).iter().map(|(t, s)| Seen { at: clock(*t), ..s.clone() }).collect(),
            planted: planted.iter().map(|x| (x.index, x.truth.kind.clone(), clock(x.from), clock(x.to), x.hold_ms)).collect(),
            activities: counts.iter().map(|(k, n)| format!("{k} {n}")).collect::<Vec<_>>().join(", "),
            errors: log.iter().filter(|j| j.get("t").str() == "error").map(|j| format!("our program: {}", j.get("text").str())).chain(trouble).collect(),
            late: look.late.iter().map(|(a, b)| ms(b - a)).collect(),
            cost,
            ours: ours.to_vec(),
            fronts: look.fronts.into_iter().map(|(t, n)| (clock(t), n)).collect(),
            alive: look.alive.into_iter().map(|(n, v)| (n, v.into_iter().map(|(a, b)| (clock(a), clock(b))).collect())).collect(),
            off: tested.off.iter().map(|o| (clock(o.0), clock(o.1))).collect(),
            weight: std::mem::take(&mut tested.weight),
            said_wrong: std::mem::take(&mut tested.said_wrong),
        };
        let verdict = paper.print();
        println!("== took {:.1} minutes", ms(qpc() - started) / 60_000.0);
        let _ = std::io::stdout().flush();
        Ok(verdict)
    }

    /// Everything the person has on the computer already.
    fn morning(&self, dir: &Path) -> Result<(), String> {
        step("making files", 900);
        let f = |n: &str| dir.join(n);
        if f("ready").exists() {
            return Ok(()); // the same person again
        }
        let w = |n: &str, t: String| std::fs::write(dir.join(n), t).map_err(|e| format!("{n}: {e}"));
        let seed = self.life.seed;
        random_file(&f("records.bin"), 900, seed)?;
        random_file(&f("flood.bin"), 400, seed + 1)?;
        random_file(&f("report.bin"), 260, seed + 2)?;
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
        std::fs::write(f("ready"), "").map_err(|e| e.to_string())
    }
}
