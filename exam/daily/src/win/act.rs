//! The programs behind the known freezes. Each runs all day under an invented name and does next to nothing, like the many
//! small programs on every computer. Now and then it gets an order well in advance: what to do from when to when.
//! So nobody is prompted during a freeze, and the player never appears in the chain of who woke whom.
//! act [pipe=NAME] [relay=NAME,LOCK] [single=NAME] [window=TITLE]   then one order per line on stdin: verb from to busy word word
use super::sys::*;
use std::io::{Read, Write};
use std::os::windows::fs::{FileExt, OpenOptionsExt};
use std::os::windows::io::FromRawHandle;
use std::os::windows::process::CommandExt;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering::Relaxed};
use std::sync::{Arc, Condvar, Mutex};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Security::*;
use windows_sys::Win32::Storage::FileSystem::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Memory::*;
use windows_sys::Win32::System::Pipes::*;
use windows_sys::Win32::System::Threading::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

pub fn spin_until(t: i64) {
    let mut x = 1u64;
    while qpc() < t {
        for _ in 0..2_000 {
            x = x.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
        }
        std::hint::black_box(x);
    }
}
pub fn sleep_until(t: i64) {
    loop {
        let left = ms(t - qpc());
        if left <= 0.0 {
            return;
        }
        sleep((left as u32).max(1));
    }
}
fn hold(to: i64, busy: bool) {
    if busy { spin_until(to) } else { sleep_until(to) }
}

/// "I shall be slow from here to there."
static SLOW: [AtomicI64; 2] = [AtomicI64::new(0), AtomicI64::new(0)];
static BUSY: AtomicBool = AtomicBool::new(false);
fn slow_now() {
    let (from, to) = (SLOW[0].load(Relaxed), SLOW[1].load(Relaxed));
    if (from..to).contains(&qpc()) {
        hold(to, BUSY.load(Relaxed));
    }
}

/// Locks and pipes are open to every user of the computer.
pub fn for_everybody() -> SECURITY_ATTRIBUTES {
    static OPEN: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    let d = *OPEN.get_or_init(|| unsafe {
        let d = Box::leak(Box::new(std::mem::zeroed::<SECURITY_DESCRIPTOR>())) as *mut SECURITY_DESCRIPTOR;
        InitializeSecurityDescriptor(d.cast(), 1);
        SetSecurityDescriptorDacl(d.cast(), 1, null(), 0);
        d as usize
    });
    SECURITY_ATTRIBUTES { nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32, lpSecurityDescriptor: d as _, bInheritHandle: 0 }
}

pub fn mutex(name: &str) -> Option<Handle> {
    Handle::new(unsafe { CreateMutexW(&for_everybody(), 0, wide(&format!("Local\\{name}")).as_ptr()) })
}
pub fn with_lock(m: &Handle, f: impl FnOnce()) {
    unsafe {
        WaitForSingleObject(m.0, INFINITE);
        f();
        ReleaseMutex(m.0);
    }
}

/// One question to a helper program, and its answer.
pub fn ask(name: &str) -> bool {
    let path = format!(r"\\.\pipe\{name}");
    for _ in 0..200 {
        match std::fs::OpenOptions::new().read(true).write(true).open(&path) {
            Ok(mut f) => return f.write_all(&[1]).is_ok() && f.read_exact(&mut [0]).is_ok(),
            Err(e) if e.raw_os_error() == Some(ERROR_PIPE_BUSY as i32) => unsafe {
                WaitNamedPipeW(wide(&path).as_ptr(), 20_000);
            },
            Err(_) => return false,
        }
    }
    false
}

/// A helper program others ask through a pipe: a thread per caller.
fn serve(name: &str, answer: impl Fn() + Send + Sync + 'static) {
    let (path, answer) = (wide(&format!(r"\\.\pipe\{name}")), Arc::new(answer));
    std::thread::spawn(move || loop {
        let h = unsafe { CreateNamedPipeW(path.as_ptr(), PIPE_ACCESS_DUPLEX, PIPE_TYPE_BYTE | PIPE_WAIT, PIPE_UNLIMITED_INSTANCES, 64, 64, 0, &for_everybody()) };
        if h == INVALID_HANDLE_VALUE {
            return sleep(1_000);
        }
        if unsafe { ConnectNamedPipe(h, null_mut()) } == 0 && last_error() != ERROR_PIPE_CONNECTED {
            unsafe { CloseHandle(h) };
            continue;
        }
        let mut f = unsafe { std::fs::File::from_raw_handle(h) };
        let answer = answer.clone();
        std::thread::spawn(move || {
            while f.read_exact(&mut [0]).is_ok() {
                answer();
                if f.write_all(&[1]).is_err() {
                    return;
                }
            }
        });
    });
}
fn last_error() -> u32 {
    unsafe { GetLastError() }
}

/// Many callers, a single worker: whoever comes later waits for all before him.
fn one_worker() -> impl Fn() + Send + Sync {
    let s = Arc::new((Mutex::new((0u64, 0u64)), Condvar::new()));
    let w = s.clone();
    std::thread::spawn(move || loop {
        let mut n = w.0.lock().unwrap_or_else(|e| e.into_inner());
        while n.0 == n.1 {
            n = w.1.wait(n).unwrap_or_else(|e| e.into_inner());
        }
        drop(n);
        spin_until(qpc() + freq() / 125);
        w.0.lock().unwrap_or_else(|e| e.into_inner()).1 += 1;
        w.1.notify_all();
    });
    move || {
        let mut n = s.0.lock().unwrap_or_else(|e| e.into_inner());
        n.0 += 1;
        let mine = n.0;
        s.1.notify_all();
        while n.1 < mine {
            n = s.1.wait(n).unwrap_or_else(|e| e.into_inner());
        }
    }
}

unsafe extern "system" fn procedure(w: HWND, m: u32, a: WPARAM, b: LPARAM) -> LRESULT {
    if m == WM_TIMER {
        slow_now();
        return 0;
    }
    if m == WM_CLOSE {
        return 0;
    }
    DefWindowProcW(w, m, a, b)
}
/// A window of its own, behind the others, that now and then is too busy to answer.
fn window(title: String) {
    std::thread::spawn(move || unsafe {
        let class = wide("SideWindow");
        let c = WNDCLASSW { lpfnWndProc: Some(procedure), hInstance: GetModuleHandleW(null()), lpszClassName: class.as_ptr(), hbrBackground: 6 as _, ..std::mem::zeroed() };
        RegisterClassW(&c);
        let w = CreateWindowExW(WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW, class.as_ptr(), wide(&title).as_ptr(), WS_OVERLAPPED | WS_CAPTION, 40, 480, 260, 140, null_mut(), null_mut(), c.hInstance, null());
        ShowWindow(w, SW_SHOWNOACTIVATE);
        SetTimer(w, 1, 20, None);
        let mut m = std::mem::zeroed();
        while GetMessageW(&mut m, null_mut(), 0, 0) > 0 {
            DispatchMessageW(&m);
        }
    });
}

fn together(n: usize, f: impl Fn(usize) + Send + Sync + 'static) {
    let f = Arc::new(f);
    let all: Vec<_> = (0..n)
        .map(|i| {
            let f = f.clone();
            std::thread::spawn(move || f(i))
        })
        .collect();
    all.into_iter().for_each(|t| drop(t.join()));
}

fn order(line: &str) -> Option<()> {
    let w: Vec<&str> = line.split_whitespace().collect();
    let (verb, from, to, busy) = (*w.first()?, w.get(1)?.parse::<i64>().ok()?, w.get(2)?.parse::<i64>().ok()?, *w.get(3)? == "1");
    let word = |i: usize| w.get(3 + i).map(|s| s.to_string()).unwrap_or_default();
    let cpus = std::thread::available_parallelism().map_or(4, |n| n.get());
    match verb {
        // Slow to answer: pipes and the window.
        "slow" => {
            BUSY.store(busy, Relaxed);
            SLOW[0].store(from, Relaxed);
            SLOW[1].store(to, Relaxed);
        }
        "lock" => {
            let m = mutex(&word(1))?;
            sleep_until(from);
            with_lock(&m, || hold(to, busy));
        }
        "file" => {
            sleep_until(from);
            let f = std::fs::OpenOptions::new().read(true).write(true).share_mode(0).open(word(1));
            hold(to, busy);
            drop(f);
        }
        // All processors, at high priority: whatever is in front stands still.
        "burst" => {
            sleep_until(from);
            unsafe { SetPriorityClass(GetCurrentProcess(), HIGH_PRIORITY_CLASS) };
            together(cpus, move |_| spin_until(to));
            unsafe { SetPriorityClass(GetCurrentProcess(), NORMAL_PRIORITY_CLASS) };
        }
        "hog" => {
            sleep_until(from);
            together(cpus * 6, move |_| spin_until(to));
        }
        // Starts and ends small programs as fast as it can, as builds and installers do.
        "swarm" => {
            sleep_until(from);
            let exe = word(1);
            together(cpus * 3, move |_| {
                while qpc() < to {
                    if let Ok(mut c) = std::process::Command::new(&exe).arg("blink").creation_flags(CREATE_NO_WINDOW).stdin(std::process::Stdio::null()).spawn() {
                        let _ = c.wait();
                    }
                }
            });
        }
        "disk" => {
            sleep_until(from);
            let path = word(1);
            together(16, move |i| unsafe {
                let Ok(f) = std::fs::OpenOptions::new().read(true).write(true).custom_flags(FILE_FLAG_NO_BUFFERING | FILE_FLAG_WRITE_THROUGH).open(&path) else { return };
                let a = VirtualAlloc(null(), 1 << 20, MEM_COMMIT | MEM_RESERVE, PAGE_READWRITE) as *mut u8;
                let b = std::slice::from_raw_parts_mut(a, 1 << 20);
                let mut x = i as u64 * 7919 + 1;
                while qpc() < to {
                    x = x.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
                    b[0] = x as u8;
                    let _ = f.seek_write(b, (x >> 40) % 380 * (1 << 20));
                }
                VirtualFree(a.cast(), 0, MEM_RELEASE);
            });
        }
        "flood" => {
            sleep_until(from);
            let name = word(1);
            together(40, move |_| while qpc() < to && ask(&name) {});
        }
        // Takes what memory there is and keeps using it.
        "memory" => {
            sleep_until(from);
            let leave = word(1).parse::<u64>().ok()?;
            let mut mine: Vec<Vec<u64>> = vec![];
            let mut x = 88172645463325252u64;
            while qpc() < to {
                if free_mb() > leave {
                    mine.push((0..4 << 20).map(|_| { x ^= x << 13; x ^= x >> 7; x ^= x << 17; x }).collect());
                } else {
                    mine.iter_mut().for_each(|b| b.iter_mut().step_by(512).for_each(|v| *v = v.wrapping_add(1)));
                    sleep(10);
                }
            }
        }
        _ => return None,
    }
    Some(())
}

pub fn free_mb() -> u64 {
    unsafe {
        let mut m: windows_sys::Win32::System::SystemInformation::MEMORYSTATUSEX = std::mem::zeroed();
        m.dwLength = std::mem::size_of_val(&m) as u32;
        windows_sys::Win32::System::SystemInformation::GlobalMemoryStatusEx(&mut m);
        m.ullAvailPhys >> 20
    }
}

pub fn run(args: &[String]) {
    for a in args {
        match a.split_once('=') {
            Some(("pipe", n)) => serve(n, slow_now),
            Some(("single", n)) => serve(n, one_worker()),
            Some(("relay", n)) => {
                let (n, lock) = n.split_once(',').unwrap_or((n, ""));
                if let Some(m) = mutex(lock) {
                    serve(n, move || with_lock(&m, || spin_until(qpc() + freq() / 2_000)));
                }
            }
            Some(("window", t)) => window(t.to_string()),
            _ => {}
        }
    }
    // A little life of its own.
    std::thread::spawn(|| loop {
        sleep(700);
        spin_until(qpc() + freq() / 2_000);
    });
    for l in std::io::stdin().lines().map_while(Result::ok) {
        std::thread::spawn(move || order(&l));
    }
}

/// An everyday program in the background: wakes often, does a little, reads and writes a little.
pub fn noise(seed: u64, dir: &str) {
    let mut r = crate::rng::Rng::new(seed, "noise");
    let (tx, rx) = std::sync::mpsc::channel::<u64>();
    std::thread::spawn(move || rx.into_iter().for_each(|us| spin_until(qpc() + us as i64 * freq() / 1_000_000)));
    let path = format!(r"{dir}\n{seed}.tmp");
    loop {
        sleep(r.range(5, 160) as u32);
        match r.range(0, 11) {
            0 => drop(std::fs::write(&path, vec![seed as u8; r.range(1, 96) as usize * 1024])),
            1 => drop(std::fs::read(&path)),
            2 => spin_until(qpc() + r.range(2, 25) as i64 * freq() / 1000),
            3..=6 => drop(tx.send(r.range(50, 3_000))),
            _ => spin_until(qpc() + r.range(20, 1_500) as i64 * freq() / 1_000_000),
        }
    }
}
