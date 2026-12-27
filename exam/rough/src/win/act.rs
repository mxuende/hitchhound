//! The programs that play in the tests. `rough act NAME ...`; copies of this file under other names are the cast.
use super::os::*;
use std::io::{BufRead, Write};
use std::ptr::{null, null_mut};
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Power::{SetThreadExecutionState, ES_CONTINUOUS, ES_DISPLAY_REQUIRED};
use windows_sys::Win32::System::Threading::*;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

fn say(s: &str) {
    let mut o = std::io::stdout();
    let _ = o.write_all(format!("{s}\n").as_bytes()).and_then(|_| o.flush());
}
fn spin(ms: u64) {
    let t = Instant::now();
    while t.elapsed() < Duration::from_millis(ms) {
        std::hint::spin_loop();
    }
}
fn mutex(name: &str) -> Handle {
    Handle(unsafe { CreateMutexW(null(), 0, wide(name).as_ptr()) })
}

pub fn main(args: &[String]) -> bool {
    let num = |i: usize| args.get(i).and_then(|s| s.parse::<u64>().ok()).unwrap_or(0);
    let word = |i: usize| args.get(i).cloned().unwrap_or_default();
    match args.first().map(|s| s.as_str()) {
        Some("victim") => victim(),
        // holder MUTEX MS spin|sleep: takes a lock and keeps it
        Some("holder") => {
            let m = mutex(&word(1));
            unsafe { WaitForSingleObject(m.0, INFINITE) };
            say("held");
            if word(3) == "spin" { spin(num(2)) } else { sleep(num(2)) }
            unsafe { ReleaseMutex(m.0) };
            say("free");
            // stay a moment: whether the culprit still lives is a test of its own
            sleep(num(4));
        }
        // hog MS: takes every processor with high priority
        Some("hog") => {
            unsafe { SetPriorityClass(GetCurrentProcess(), HIGH_PRIORITY_CLASS) };
            let ms = num(1);
            let all: Vec<_> = (0..processors() * 2).map(|_| std::thread::spawn(move || spin(ms))).collect();
            say("held");
            all.into_iter().for_each(|t| drop(t.join()));
            say("free");
            sleep(num(2));
        }
        // load MS: ordinary work on every processor, many short waits
        Some("load") => {
            let end = Instant::now() + Duration::from_millis(num(1));
            let all: Vec<_> = (0..processors() * 2)
                .map(|_| {
                    std::thread::spawn(move || {
                        while Instant::now() < end {
                            spin(1);
                            for _ in 0..50 {
                                std::thread::yield_now();
                            }
                            std::thread::sleep(Duration::from_micros(200));
                        }
                    })
                })
                .collect();
            all.into_iter().for_each(|t| drop(t.join()));
        }
        // storm MS: as many switches between threads as the computer can do
        Some("storm") => {
            let end = Instant::now() + Duration::from_millis(num(1));
            let mut all = vec![];
            for _ in 0..processors() * 2 {
                let (a, b) = unsafe { (Handle(CreateEventW(null(), 0, 0, null())), Handle(CreateEventW(null(), 0, 0, null()))) };
                let pair = std::sync::Arc::new((a, b));
                let other = pair.clone();
                all.push(std::thread::spawn(move || {
                    while Instant::now() < end {
                        unsafe { SignalObjectAndWait(pair.0 .0, pair.1 .0, 100, 0) };
                    }
                }));
                all.push(std::thread::spawn(move || {
                    while Instant::now() < end {
                        unsafe { SignalObjectAndWait(other.1 .0, other.0 .0, 100, 0) };
                    }
                }));
            }
            all.into_iter().for_each(|t| drop(t.join()));
        }
        // crowd N MS: N threads that wake up now and then
        Some("crowd") => {
            let end = Instant::now() + Duration::from_millis(num(2));
            let mut n = 0;
            for i in 0..num(1) {
                let t = std::thread::Builder::new().stack_size(16 * 1024).spawn(move || {
                    while Instant::now() < end {
                        sleep(500 + i % 700);
                    }
                });
                n += t.is_ok() as u64;
            }
            say(&format!("held {n}"));
            while Instant::now() < end {
                sleep(200);
            }
            std::process::exit(0);
        }
        // sit THREADS MS: does nothing
        Some("sit") => {
            for _ in 1..num(1) {
                let _ = std::thread::Builder::new().stack_size(16 * 1024).spawn(|| sleep(3_600_000));
            }
            sleep(num(2));
            std::process::exit(0);
        }
        Some("nothing") => {}
        Some("admin") => say(if elevated() { "administrator" } else { "ordinary user" }),
        _ => return false,
    }
    true
}

unsafe extern "system" fn proc(h: HWND, m: u32, w: usize, l: isize) -> isize {
    match m {
        WM_APP => {
            let job = Box::from_raw(l as *mut String);
            freeze(h, &job);
            0
        }
        WM_CLOSE => {
            PostQuitMessage(0);
            0
        }
        _ => DefWindowProcW(h, m, w, l),
    }
}

/// Runs inside the window's own thread: while this lasts, the window answers nobody.
fn freeze(h: HWND, job: &str) {
    let w: Vec<&str> = job.split_whitespace().collect();
    let n = |i: usize| w.get(i).and_then(|s| s.parse::<u64>().ok()).unwrap_or(0);
    let first = w.first() == Some(&"front") || unsafe { GetForegroundWindow() } == h;
    let from = qpc();
    match w.first().copied().unwrap_or("") {
        "sleep" => sleep(n(1)),
        "spin" => spin(n(1)),
        // for something that never comes
        "wait" => {
            let _ = { let (_keep, r) = std::sync::mpsc::channel::<()>(); r.recv_timeout(Duration::from_millis(n(1))) };
        }
        "lock" => {
            let m = mutex(w.get(1).unwrap_or(&"x"));
            unsafe {
                WaitForSingleObject(m.0, 60_000);
                ReleaseMutex(m.0);
            }
        }
        // a little work that takes long only when somebody else has the processors
        "work" => {
            let end = Instant::now() + Duration::from_millis(n(1));
            while Instant::now() < end {
                spin(1);
                sleep(1);
            }
        }
        "front" => front(h),
        // as a film or a game does: the screen has to stay on although nobody touches anything
        "film" => unsafe {
            SetThreadExecutionState(ES_CONTINUOUS | ES_DISPLAY_REQUIRED);
        },
        "no-film" => unsafe {
            SetThreadExecutionState(ES_CONTINUOUS);
        },
        "quit" => unsafe { PostQuitMessage(0) },
        _ => {}
    }
    let to = qpc();
    // when a window hangs for 5 s, Windows puts a copy of it ("Ghost") in its place; that is still our window
    let now = unsafe { GetForegroundWindow() };
    let mut class = [0u16; 16];
    unsafe { GetClassNameW(now, class.as_mut_ptr(), 16) };
    let front = first && (now == h || text(&class) == "Ghost");
    say(&format!("{{\"job\":\"{job}\",\"pid\":{},\"tid\":{},\"from_qpc\":{from},\"to_qpc\":{to},\"front\":{front}}}", std::process::id(), unsafe { GetCurrentThreadId() }));
}

/// Gets the window to the front in every way Windows knows, the gentle ones first.
fn front(h: HWND) {
    unsafe {
        for i in 0..12 {
            let other = GetForegroundWindow();
            if other == h {
                return;
            }
            let (me, them) = (GetCurrentThreadId(), GetWindowThreadProcessId(other, null_mut()));
            SetWindowPos(h, HWND_TOPMOST, 60, 60, 420, 320, SWP_SHOWWINDOW);
            match i % 4 {
                // Windows lets a program come to the front when it got the last input: click into our own window
                0 => {
                    SetCursorPos(200, 250);
                    mouse_event(MOUSEEVENTF_LEFTDOWN, 0, 0, 0, 0);
                    mouse_event(MOUSEEVENTF_LEFTUP, 0, 0, 0, 0);
                }
                1 if them != 0 && them != me => {
                    windows_sys::Win32::System::Threading::AttachThreadInput(me, them, 1);
                    BringWindowToTop(h);
                    SetForegroundWindow(h);
                    windows_sys::Win32::System::Threading::AttachThreadInput(me, them, 0);
                }
                2 if !other.is_null() && i > 4 => {
                    ShowWindowAsync(other, SW_MINIMIZE);
                }
                _ => {
                    keybd_event(0xE8, 0, 0, 0); // a key without a meaning
                    keybd_event(0xE8, 0, KEYEVENTF_KEYUP, 0);
                }
            }
            SetForegroundWindow(h);
            // the click has to be read by this very thread
            let mut m = std::mem::zeroed();
            while PeekMessageW(&mut m, null_mut(), 0, 0, PM_REMOVE) != 0 {
                if m.message == WM_APP {
                    PostMessageW(m.hwnd, m.message, m.wParam, m.lParam);
                    break;
                }
                DispatchMessageW(&m);
            }
            sleep(60);
        }
    }
}

/// A window in front. Every line it is given is something to freeze on; it answers with when that was.
fn victim() {
    unsafe {
        let class = wide("RoughVictim");
        let me = GetModuleHandleW(null());
        let c = WNDCLASSW { lpfnWndProc: Some(proc), hInstance: me, lpszClassName: class.as_ptr(), ..std::mem::zeroed() };
        RegisterClassW(&c);
        let w = CreateWindowExW(0, class.as_ptr(), class.as_ptr(), WS_OVERLAPPEDWINDOW | WS_VISIBLE, 60, 60, 420, 320, null_mut(), null_mut(), me, null());
        SetTimer(w, 1, 16, None);
        front(w);
        let to = w as isize;
        std::thread::spawn(move || {
            for l in std::io::stdin().lock().lines().map_while(Result::ok) {
                PostMessageW(to as HWND, WM_APP, 0, Box::into_raw(Box::new(l)) as isize);
            }
            PostMessageW(to as HWND, WM_CLOSE, 0, 0); // nobody is left who could tell us anything
        });
        say(&format!("window {} front {}", GetCurrentThreadId(), GetForegroundWindow() == w));
        let mut m = std::mem::zeroed();
        while GetMessageW(&mut m, null_mut(), 0, 0) > 0 {
            DispatchMessageW(&m);
        }
    }
}
