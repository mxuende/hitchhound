//! Thin wrappers around what the test needs from Windows.
use std::os::windows::io::AsRawHandle;
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::ptr::null;
use std::sync::{Mutex, OnceLock};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Security::*;
use windows_sys::Win32::System::Diagnostics::ToolHelp::*;
use windows_sys::Win32::System::JobObjects::*;
use windows_sys::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};
use windows_sys::Win32::System::Threading::*;

pub fn qpc() -> i64 {
    let mut t = 0;
    unsafe { QueryPerformanceCounter(&mut t) };
    t
}
pub fn ms(ticks: i64) -> f64 {
    static F: OnceLock<i64> = OnceLock::new();
    let f = *F.get_or_init(|| {
        let mut f = 0;
        unsafe { QueryPerformanceFrequency(&mut f) };
        f.max(1)
    });
    ticks as f64 * 1000.0 / f as f64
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
    let end = qpc() + (f64::from(seconds) * 1000.0 / ms(1)) as i64;
    *STEP.lock().unwrap_or_else(|e| e.into_inner()) = (words.to_string(), end);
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
            SetInformationJobObject(h.0, JobObjectExtendedLimitInformation, (&raw const l).cast(), size_of_val(&l) as u32);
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

/// `line` is a command line as one would type it; the program is its first word.
pub fn start(line: &str, dir: &Path) -> Result<Child, String> {
    let (exe, rest) = match line.strip_prefix('"').and_then(|l| l.split_once('"')) {
        Some((exe, rest)) => (exe, rest),
        None => line.split_once(' ').unwrap_or((line, "")),
    };
    Command::new(exe)
        .raw_arg(rest.trim_start())
        .current_dir(dir)
        .creation_flags(CREATE_NO_WINDOW)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("{line}: {e}"))
}

/// Runs Windows PowerShell and returns what it said, on one line.
pub fn ps(script: &str) -> String {
    let o = Command::new("powershell.exe").args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-Command", script]).creation_flags(CREATE_NO_WINDOW).stdin(Stdio::null()).output();
    match o {
        Ok(o) => format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)).split_whitespace().collect::<Vec<_>>().join(" "),
        Err(e) => e.to_string(),
    }
}

/// Every running program with one of these file names.
pub fn named(names: &[&str]) -> Vec<u32> {
    let mut out = vec![];
    unsafe {
        let Some(s) = Handle::new(CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0)) else { return out };
        let mut e: PROCESSENTRY32W = std::mem::zeroed();
        e.dwSize = size_of_val(&e) as u32;
        let mut more = Process32FirstW(s.0, &mut e);
        while more != 0 {
            let n = text(&e.szExeFile);
            if names.iter().any(|x| n.eq_ignore_ascii_case(x)) {
                out.push(e.th32ProcessID);
            }
            more = Process32NextW(s.0, &mut e);
        }
    }
    out
}

/// Administrators have these rights, but they are off until asked for. Our real program runs as administrator too.
pub fn privilege(name: &str) -> bool {
    unsafe {
        let mut t = std::ptr::null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_ADJUST_PRIVILEGES | TOKEN_QUERY, &mut t) == 0 {
            return false;
        }
        let t = Handle(t);
        let mut p: TOKEN_PRIVILEGES = std::mem::zeroed();
        p.PrivilegeCount = 1;
        p.Privileges[0].Attributes = SE_PRIVILEGE_ENABLED;
        LookupPrivilegeValueW(null(), wide(name).as_ptr(), &mut p.Privileges[0].Luid);
        AdjustTokenPrivileges(t.0, 0, &p, 0, std::ptr::null_mut(), std::ptr::null_mut()) != 0 && GetLastError() == 0
    }
}
