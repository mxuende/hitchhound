//! Thin wrappers around what the exam needs from Windows.
use std::os::windows::io::AsRawHandle;
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::ptr::null;
use std::sync::{Mutex, OnceLock};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::System::Console::*;
use windows_sys::Win32::System::JobObjects::*;
use windows_sys::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};
use windows_sys::Win32::System::Threading::*;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

pub fn qpc() -> i64 {
    let mut t = 0;
    unsafe { QueryPerformanceCounter(&mut t) };
    t
}
pub fn freq() -> i64 {
    static F: OnceLock<i64> = OnceLock::new();
    *F.get_or_init(|| {
        let mut f = 0;
        unsafe { QueryPerformanceFrequency(&mut f) };
        f.max(1)
    })
}
pub fn ms(ticks: i64) -> f64 {
    ticks as f64 * 1000.0 / freq() as f64
}
pub fn sleep(n: u32) {
    unsafe { Sleep(n) }
}
pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}
pub fn text(w: &[u16]) -> String {
    String::from_utf16_lossy(&w[..w.iter().position(|c| *c == 0).unwrap_or(w.len())])
}

pub struct Handle(pub HANDLE);
unsafe impl Send for Handle {}
unsafe impl Sync for Handle {}
impl Handle {
    pub fn new(h: HANDLE) -> Option<Handle> {
        (!h.is_null() && h != INVALID_HANDLE_VALUE).then_some(Handle(h))
    }
}
impl Drop for Handle {
    fn drop(&mut self) {
        unsafe { CloseHandle(self.0) };
    }
}

/// Says where we are. Whoever stays longer than `seconds` is ended, with a line that says where.
pub fn step(words: &str, seconds: u32) {
    static STEP: Mutex<(String, i64)> = Mutex::new((String::new(), i64::MAX));
    static WATCHDOG: OnceLock<()> = OnceLock::new();
    *STEP.lock().unwrap_or_else(|e| e.into_inner()) = (words.to_string(), qpc() + i64::from(seconds) * freq());
    WATCHDOG.get_or_init(|| {
        std::thread::spawn(|| loop {
            sleep(500);
            let s = STEP.lock().unwrap_or_else(|e| e.into_inner());
            if qpc() > s.1 {
                println!("::error::stuck at: {}", s.0);
                std::process::exit(3);
            }
        });
    });
}

/// A box around programs: nothing in it outlives it.
pub struct Job(Handle);
impl Job {
    pub fn new() -> Job {
        unsafe {
            let h = Handle(CreateJobObjectW(null(), null()));
            let mut l: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
            l.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            SetInformationJobObject(h.0, JobObjectExtendedLimitInformation, (&raw const l).cast(), std::mem::size_of_val(&l) as u32);
            Job(h)
        }
    }
    pub fn take(&self, c: &Child) {
        unsafe { AssignProcessToJobObject(self.0 .0, c.as_raw_handle()) };
    }
    pub fn kill(&self) {
        unsafe { TerminateJobObject(self.0 .0, 1) };
    }
}

/// How a program is started: hidden console, normal or lower priority.
pub const NORMAL: u32 = CREATE_NO_WINDOW;
pub const LOW: u32 = CREATE_NO_WINDOW | IDLE_PRIORITY_CLASS;
pub const HIGH: u32 = CREATE_NO_WINDOW | HIGH_PRIORITY_CLASS;

/// `line` is a command line as one would type it; the program is its first word.
pub fn start(line: &str, dir: &Path, flags: u32) -> Result<Child, String> {
    let (exe, rest) = match line.strip_prefix('"').and_then(|l| l.split_once('"')) {
        Some((exe, rest)) => (exe, rest),
        None => line.split_once(' ').unwrap_or((line, "")),
    };
    Command::new(exe)
        .raw_arg(rest.trim_start())
        .current_dir(dir)
        .creation_flags(flags)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("{line}: {e}"))
}

#[link(name = "ntdll", kind = "raw-dylib")]
extern "system" {
    fn NtSetInformationProcess(p: HANDLE, what: u32, v: *const u32, len: u32) -> i32;
    fn NtQueryInformationProcess(p: HANDLE, what: u32, v: *mut u32, len: u32, got: *mut u32) -> i32;
}
/// GitHub starts everything with below-normal processor, low disk and low memory priority, and children inherit that.
/// At home a program started by hand has none of it. Says what is in force afterwards.
pub fn as_at_home() -> String {
    const DISK: u32 = 33;
    unsafe {
        let me = GetCurrentProcess();
        // Short work, but it must not wait behind the load it starts. Children of a HIGH process start as NORMAL.
        SetPriorityClass(me, HIGH_PRIORITY_CLASS);
        NtSetInformationProcess(me, DISK, &2, 4);
        let m = MEMORY_PRIORITY_INFORMATION { MemoryPriority: MEMORY_PRIORITY_NORMAL };
        SetProcessInformation(me, ProcessMemoryPriority, (&raw const m).cast(), std::mem::size_of_val(&m) as u32);
        let (mut disk, mut n) = (9, 0);
        NtQueryInformationProcess(me, DISK, &mut disk, 4, &mut n);
        let mut m = MEMORY_PRIORITY_INFORMATION { MemoryPriority: 9 };
        GetProcessInformation(me, ProcessMemoryPriority, (&raw mut m).cast(), std::mem::size_of_val(&m) as u32);
        let child = ps("(Get-Process -Id $PID).PriorityClass");
        format!("disk priority {disk} (at home 2), memory priority {} (at home 5), a child starts as {child}", m.MemoryPriority)
    }
}

/// Runs Windows PowerShell and returns what it said.
pub fn ps(script: &str) -> String {
    let o = Command::new("powershell.exe").args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-Command", script]).creation_flags(CREATE_NO_WINDOW).stdin(Stdio::null()).output();
    match o {
        Ok(o) => format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)).trim().to_string(),
        Err(e) => e.to_string(),
    }
}

/// Ctrl+Break only reaches programs that share a console with us. Our own output stays where it was.
pub fn need_console() {
    unsafe {
        let mut n = 0;
        if GetConsoleProcessList(&mut n, 1) == 0 {
            let kinds = [STD_INPUT_HANDLE, STD_OUTPUT_HANDLE, STD_ERROR_HANDLE];
            let before = kinds.map(|k| GetStdHandle(k));
            AllocConsole();
            kinds.iter().zip(before).for_each(|(k, h)| { SetStdHandle(*k, h); });
            let w = GetConsoleWindow();
            if !w.is_null() {
                ShowWindow(w, SW_HIDE);
            }
        }
    }
}

// ---- windows ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Window {
    pub hwnd: isize,
    pub pid: u32,
    pub tid: u32,
}

pub fn class_of(h: HWND) -> String {
    let mut c = [0u16; 128];
    unsafe { GetClassNameW(h, c.as_mut_ptr(), 128) };
    text(&c)
}
pub fn title_of(h: HWND) -> String {
    let mut c = [0u16; 160];
    unsafe { GetWindowTextW(h, c.as_mut_ptr(), 160) };
    text(&c)
}
pub fn owner(h: HWND) -> Window {
    let mut pid = 0;
    let tid = unsafe { GetWindowThreadProcessId(h, &mut pid) };
    Window { hwnd: h as isize, pid, tid }
}
pub fn front() -> Window {
    owner(unsafe { GetForegroundWindow() })
}
pub fn name_of(pid: u32) -> String {
    unsafe {
        let Some(h) = Handle::new(OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid)) else { return format!("pid {pid}") };
        let (mut b, mut n) = ([0u16; 520], 520);
        QueryFullProcessImageNameW(h.0, 0, b.as_mut_ptr(), &mut n);
        text(&b).rsplit('\\').next().unwrap_or("").to_lowercase()
    }
}

unsafe extern "system" fn collect(h: HWND, l: LPARAM) -> i32 {
    (*(l as *mut Vec<isize>)).push(h as isize);
    1
}
/// All visible windows of the desktop, front to back.
pub fn windows() -> Vec<Window> {
    let mut v: Vec<isize> = vec![];
    unsafe { EnumWindows(Some(collect), (&raw mut v) as isize) };
    v.into_iter().filter(|h| unsafe { IsWindowVisible(*h as HWND) } != 0).map(|h| owner(h as HWND)).collect()
}
pub fn children(w: &Window) -> Vec<isize> {
    let mut v: Vec<isize> = vec![];
    unsafe { EnumChildWindows(w.hwnd as HWND, Some(collect), (&raw mut v) as isize) };
    v
}
pub fn child(w: &Window, class: &str) -> Option<isize> {
    children(w).into_iter().find(|h| class_of(*h as HWND).starts_with(class))
}
/// Waits for a visible window that was not there before.
pub fn new_window(before: &[Window], good: impl Fn(&Window) -> bool, seconds: u32) -> Option<Window> {
    for _ in 0..seconds * 10 {
        if let Some(w) = windows().into_iter().find(|w| !before.iter().any(|b| b.hwnd == w.hwnd) && good(w)) {
            return Some(w);
        }
        sleep(100);
    }
    None
}

pub fn to_front(w: &Window) -> bool {
    for _ in 0..10 {
        if front().hwnd == w.hwnd {
            return true;
        }
        unsafe {
            // Windows lets only the program that got the last key press choose the front window.
            key(VK_F24, true);
            key(VK_F24, false);
            ShowWindow(w.hwnd as HWND, SW_SHOW);
            SetForegroundWindow(w.hwnd as HWND);
        }
        sleep(150);
    }
    front().hwnd == w.hwnd
}

fn send(i: &[INPUT]) {
    unsafe { SendInput(i.len() as u32, i.as_ptr(), std::mem::size_of::<INPUT>() as i32) };
}
pub fn key(vk: u16, down: bool) {
    let mut i: INPUT = unsafe { std::mem::zeroed() };
    i.r#type = INPUT_KEYBOARD;
    i.Anonymous.ki.wVk = vk;
    i.Anonymous.ki.dwFlags = if down { 0 } else { KEYEVENTF_KEYUP };
    send(&[i]);
}
/// Presses keys together, like Ctrl+O.
pub fn press(keys: &[u16]) {
    keys.iter().for_each(|k| key(*k, true));
    keys.iter().rev().for_each(|k| key(*k, false));
}
pub fn typing(s: &str) {
    for u in s.encode_utf16() {
        let mut i: INPUT = unsafe { std::mem::zeroed() };
        i.r#type = INPUT_KEYBOARD;
        i.Anonymous.ki.wScan = u;
        i.Anonymous.ki.dwFlags = KEYEVENTF_UNICODE;
        let mut j = i;
        j.Anonymous.ki.dwFlags = KEYEVENTF_UNICODE | KEYEVENTF_KEYUP;
        send(&[i, j]);
        sleep(4);
    }
}
pub fn nudge(dx: i32, dy: i32) {
    let mut i: INPUT = unsafe { std::mem::zeroed() };
    i.r#type = INPUT_MOUSE;
    i.Anonymous.mi.dx = dx;
    i.Anonymous.mi.dy = dy;
    i.Anonymous.mi.dwFlags = MOUSEEVENTF_MOVE;
    send(&[i]);
}

// ---- the truth about a freeze ------------------------------------------------------------

/// Asks a window again and again whether it still answers, from a thread nobody can hold up,
/// and notes every silence of 60 ms or more.
pub struct Prober {
    s: std::sync::Arc<Shared>,
}
struct Shared {
    window: std::sync::atomic::AtomicIsize,
    /// Since when the current question is open, 0 = none.
    open: std::sync::atomic::AtomicI64,
    gaps: Mutex<Vec<Gap>>,
    /// Follow whatever window is in front instead of a fixed one.
    front: bool,
}
#[derive(Clone, Debug)]
pub struct Gap {
    pub w: Window,
    /// Asked at once: the program may be gone later.
    pub name: String,
    pub from: i64,
    pub to: i64,
}
impl Gap {
    pub fn ms(&self) -> f64 {
        ms(self.to - self.from)
    }
}

use std::sync::atomic::Ordering::Relaxed;
impl Prober {
    pub fn new(front_window: bool) -> Prober {
        let s = std::sync::Arc::new(Shared { window: 0.into(), open: 0.into(), gaps: Mutex::new(vec![]), front: front_window });
        let t = s.clone();
        std::thread::spawn(move || {
            unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_TIME_CRITICAL) };
            loop {
                sleep(if t.front { 15 } else { 30 });
                let w = if t.front { front() } else { owner(t.window.load(Relaxed) as HWND) };
                if w.tid == 0 {
                    continue;
                }
                let from = qpc();
                t.open.store(from, Relaxed);
                let mut r = 0;
                unsafe { SendMessageTimeoutW(w.hwnd as HWND, WM_NULL, 0, 0, SMTO_NORMAL, 90_000, &mut r) };
                t.open.store(0, Relaxed);
                let to = qpc();
                if ms(to - from) >= 60.0 {
                    t.gaps.lock().unwrap_or_else(|e| e.into_inner()).push(Gap { w, name: name_of(w.pid), from, to });
                }
            }
        });
        Prober { s }
    }
    pub fn aim(&self, w: &Window) {
        self.s.window.store(w.hwnd, Relaxed);
    }
    /// Milliseconds the window has been silent now.
    pub fn silent(&self) -> f64 {
        match self.s.open.load(Relaxed) {
            0 => 0.0,
            t => ms(qpc() - t),
        }
    }
    pub fn gaps(&self, from: i64, to: i64) -> Vec<Gap> {
        self.s.gaps.lock().unwrap_or_else(|e| e.into_inner()).iter().filter(|g| g.to > from && g.from < to).cloned().collect()
    }
}
