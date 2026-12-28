//! Thin wrappers around what the day player needs from Windows. The first half is the same as in exam/realworld.
use std::os::windows::io::AsRawHandle;
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::ptr::null;
use std::sync::{Mutex, OnceLock};
use windows_sys::Win32::Foundation::*;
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

static STEP: Mutex<(String, i64)> = Mutex::new((String::new(), i64::MAX));
/// The step we are in, for the report of a crash.
pub fn step_now() -> String {
    STEP.try_lock().map(|s| s.0.clone()).unwrap_or_default()
}
/// Says where we are. Whoever stays longer than `seconds` is ended, with a line that says where.
pub fn step(words: &str, seconds: u32) {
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

/// How a program is started: hidden console.
pub const NORMAL: u32 = CREATE_NO_WINDOW;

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

/// Whoever reads our output waits until everybody who holds it has ended. Without this, an Explorer that we started would hold
/// it, and the job would never end.
pub fn keep_our_output() {
    use windows_sys::Win32::System::Console::{GetStdHandle, STD_ERROR_HANDLE, STD_OUTPUT_HANDLE};
    for h in [STD_OUTPUT_HANDLE, STD_ERROR_HANDLE] {
        unsafe { SetHandleInformation(GetStdHandle(h), HANDLE_FLAG_INHERIT, 0) };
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

// ---- more hands --------------------------------------------------------------------------

/// When the last letter was typed.
pub static LAST_KEY: std::sync::atomic::AtomicI64 = std::sync::atomic::AtomicI64::new(0);

fn unicode(u: u16) {
    let mut i: INPUT = unsafe { std::mem::zeroed() };
    i.r#type = INPUT_KEYBOARD;
    i.Anonymous.ki.wScan = u;
    i.Anonymous.ki.dwFlags = KEYEVENTF_UNICODE;
    let mut j = i;
    j.Anonymous.ki.dwFlags = KEYEVENTF_UNICODE | KEYEVENTF_KEYUP;
    send(&[i, j]);
    LAST_KEY.store(qpc(), std::sync::atomic::Ordering::Relaxed);
}
/// Types like a person: quick within words, slower between them, a slip now and then.
pub fn human_typing(s: &str, r: &mut crate::rng::Rng) {
    for u in s.encode_utf16() {
        if u == 10 {
            press(&[VK_RETURN]);
        } else {
            unicode(u);
        }
        sleep(if u == 32 { r.skewed(70, 500) } else { r.skewed(35, 160) } as u32);
        if r.chance(1) {
            unicode(120);
            sleep(r.range(150, 400) as u32);
            press(&[VK_BACK]);
            sleep(80);
        }
    }
}
pub fn wheel(clicks: i32) {
    let mut i: INPUT = unsafe { std::mem::zeroed() };
    i.r#type = INPUT_MOUSE;
    i.Anonymous.mi.mouseData = (clicks * 120) as u32;
    i.Anonymous.mi.dwFlags = MOUSEEVENTF_WHEEL;
    send(&[i]);
}
/// Moves the mouse to a place in the window, as a hand does: fast first, then slower.
pub fn point_at(w: &Window, fx: f64, fy: f64) {
    unsafe {
        let mut r = std::mem::zeroed();
        let mut p = std::mem::zeroed();
        if GetWindowRect(w.hwnd as HWND, &mut r) == 0 || GetCursorPos(&mut p) == 0 {
            return;
        }
        let (sw, sh) = (GetSystemMetrics(SM_CXSCREEN).max(1), GetSystemMetrics(SM_CYSCREEN).max(1));
        let to = ((f64::from(r.left) + f64::from(r.right - r.left) * fx).clamp(4.0, f64::from(sw - 5)), (f64::from(r.top) + f64::from(r.bottom - r.top) * fy).clamp(4.0, f64::from(sh - 50)));
        let from = (f64::from(p.x), f64::from(p.y));
        for step in 1..=18 {
            let f = 1.0 - (1.0 - f64::from(step) / 18.0).powi(3);
            let mut i: INPUT = std::mem::zeroed();
            i.r#type = INPUT_MOUSE;
            i.Anonymous.mi.dx = ((from.0 + (to.0 - from.0) * f) * 65535.0 / f64::from(sw)) as i32;
            i.Anonymous.mi.dy = ((from.1 + (to.1 - from.1) * f) * 65535.0 / f64::from(sh)) as i32;
            i.Anonymous.mi.dwFlags = MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE;
            send(&[i]);
            sleep(14);
        }
    }
}
pub fn click() {
    for f in [MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP] {
        let mut i: INPUT = unsafe { std::mem::zeroed() };
        i.r#type = INPUT_MOUSE;
        i.Anonymous.mi.dwFlags = f;
        send(&[i]);
        sleep(40);
    }
}
/// Milliseconds since anybody used mouse or keyboard.
pub fn input_ago() -> u32 {
    unsafe {
        let mut l = LASTINPUTINFO { cbSize: std::mem::size_of::<LASTINPUTINFO>() as u32, dwTime: 0 };
        GetLastInputInfo(&mut l);
        windows_sys::Win32::System::SystemInformation::GetTickCount().wrapping_sub(l.dwTime)
    }
}
pub fn alive(w: &Window) -> bool {
    unsafe { IsWindow(w.hwnd as HWND) != 0 && owner(w.hwnd as HWND).pid == w.pid }
}
pub fn close(w: &Window) {
    unsafe { PostMessageW(w.hwnd as HWND, WM_CLOSE, 0, 0) };
}

impl Job {
    pub fn active(&self) -> u32 {
        unsafe {
            let mut a: JOBOBJECT_BASIC_ACCOUNTING_INFORMATION = std::mem::zeroed();
            QueryInformationJobObject(self.0 .0, JobObjectBasicAccountingInformation, (&raw mut a).cast(), std::mem::size_of_val(&a) as u32, std::ptr::null_mut());
            a.ActiveProcesses
        }
    }
    /// Processor time in ms, bytes written, and how many programs, of everybody who was ever in the box.
    pub fn used(&self) -> (f64, u64, u32) {
        unsafe {
            let mut a: JOBOBJECT_BASIC_AND_IO_ACCOUNTING_INFORMATION = std::mem::zeroed();
            QueryInformationJobObject(self.0 .0, JobObjectBasicAndIoAccountingInformation, (&raw mut a).cast(), std::mem::size_of_val(&a) as u32, std::ptr::null_mut());
            ((a.BasicInfo.TotalUserTime + a.BasicInfo.TotalKernelTime) as f64 / 10_000.0, a.IoInfo.WriteTransferCount, a.BasicInfo.TotalProcesses)
        }
    }
}
/// Milliseconds since the program was started; for one that is gone, a long time.
pub fn age_of(pid: u32) -> u64 {
    unsafe {
        let Some(h) = Handle::new(OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid)) else { return u64::MAX / 2 };
        let mut t: [FILETIME; 5] = std::mem::zeroed();
        let [a, b, c, d, now] = &mut t;
        GetProcessTimes(h.0, a, b, c, d);
        windows_sys::Win32::System::SystemInformation::GetSystemTimeAsFileTime(now);
        let n = |f: &FILETIME| u64::from(f.dwHighDateTime) << 32 | u64::from(f.dwLowDateTime);
        n(&t[4]).saturating_sub(n(&t[0])) / 10_000
    }
}
