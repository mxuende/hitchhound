//! The small program every household has: a cash book, a timetable, recipes. Takes notes, and does its work on the window's
//! own thread, as such programs do. view TITLE WORK1 WORK2 ...   the keys F1, F2 ... start WORK1, WORK2 ...
//! A piece of work is `verb|argument|argument`; several are joined by `+`.
//! It writes on its own window from when to when it was busy. So the watcher need not wake it to know, and the truth is exact.
use super::act::{ask, mutex, with_lock};
use super::sys::*;
use std::io::Write;
use std::os::windows::fs::{FileExt, OpenOptionsExt};
use std::ptr::{null, null_mut};
use std::sync::{Mutex, OnceLock};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::Storage::FileSystem::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Memory::*;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::VK_F1;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

pub const CLASS: &str = "HouseholdBook";
/// Since when it is busy (absent = it is not), and from when to when it was the last time.
pub const BUSY: &str = "busy";
pub const LAST: [&str; 2] = ["last from", "last to"];
static WORK: OnceLock<Vec<String>> = OnceLock::new();
static TEXT: Mutex<String> = Mutex::new(String::new());
static TURN: Mutex<u64> = Mutex::new(0);

/// A fixed amount of calculation, in undisturbed milliseconds.
pub fn calculate(milliseconds: f64) {
    fn rounds(n: u64) {
        let mut x = 88172645463325252u64;
        for _ in 0..n {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
        }
        std::hint::black_box(x);
    }
    static PER_MS: OnceLock<f64> = OnceLock::new();
    let per = *PER_MS.get_or_init(|| {
        let one = |_| {
            let t = qpc();
            rounds(200_000);
            ms(qpc() - t)
        };
        200_000.0 / (0..15).map(one).fold(f64::MAX, f64::min).max(0.001)
    });
    rounds((per * milliseconds) as u64);
}

unsafe fn one(work: &str, turn: u64) {
    let p: Vec<&str> = work.split('|').collect();
    let s = |i: usize| p.get(i).copied().unwrap_or("");
    let n = |i: usize| s(i).parse::<u64>().unwrap_or(0);
    match p[0] {
        "cpu" => calculate(n(1) as f64),
        "rest" => sleep(n(1) as u32),
        // Rests or calculates as long as a small file says: so the player decides the length late.
        "told" => {
            let t = std::fs::read_to_string(s(1)).unwrap_or_default();
            let mut w = t.split_whitespace();
            let (what, long) = (w.next().unwrap_or(""), w.next().and_then(|x| x.parse::<u64>().ok()).unwrap_or(0));
            if what == "cpu" { calculate(long as f64) } else { sleep(long as u32) }
        }
        // `n` reads of `kb` past the cache, spread over a big file.
        "read" => {
            let (count, bytes) = (n(2), n(3) as usize * 1024);
            let a = VirtualAlloc(null(), bytes, MEM_COMMIT | MEM_RESERVE, PAGE_READWRITE) as *mut u8;
            if let Ok(f) = std::fs::OpenOptions::new().read(true).share_mode(7).custom_flags(FILE_FLAG_NO_BUFFERING).open(s(1)) {
                let size = f.metadata().map_or(0, |m| m.len()) / bytes as u64;
                for i in 0..count {
                    let _ = f.seek_read(std::slice::from_raw_parts_mut(a, bytes), (turn * 7919 + i * 104_729) % size.max(1) * bytes as u64);
                }
            }
            VirtualFree(a.cast(), 0, MEM_RELEASE);
        }
        "save" => {
            if let Ok(mut f) = std::fs::File::create(s(1)) {
                let _ = f.write_all(&vec![7u8; n(2) as usize * 1024]).and_then(|()| f.sync_all());
            }
        }
        // Tries to open a file until it can, as "save" does in many programs.
        "insist" => {
            let until = qpc() + 30 * freq();
            while std::fs::OpenOptions::new().read(true).write(true).open(s(1)).is_err() && qpc() < until {
                sleep(15);
            }
        }
        "lock" => {
            if let Some(m) = mutex(s(1)) {
                with_lock(&m, || calculate(0.5));
            }
        }
        "ask" => drop(ask(s(1))),
        // Tells a window of another program something and waits for it.
        "tell" => {
            let w = FindWindowW(null(), wide(s(1)).as_ptr());
            SendMessageW(w, WM_NULL, 0, 0);
        }
        "look" => drop(GetFileAttributesW(wide(&s(1).replace('#', &(turn % 200 + 20).to_string())).as_ptr())),
        "fetch" => {
            let a = format!("{}:80", s(1).replace('#', &(turn % 200 + 20).to_string()));
            if let Ok(a) = a.parse() {
                let _ = std::net::TcpStream::connect_timeout(&a, std::time::Duration::from_millis(n(2)));
            }
        }
        _ => {}
    }
}

unsafe extern "system" fn procedure(w: HWND, m: u32, a: WPARAM, b: LPARAM) -> LRESULT {
    match m {
        WM_KEYDOWN if (VK_F1 as usize..VK_F1 as usize + 20).contains(&a) => {
            let turn = {
                let mut t = TURN.lock().unwrap_or_else(|e| e.into_inner());
                *t += 1;
                *t
            };
            let work = WORK.get().and_then(|x| x.get(a - VK_F1 as usize)).cloned().unwrap_or_default();
            let from = qpc();
            SetPropW(w, wide(BUSY).as_ptr(), from as HANDLE);
            work.split('+').for_each(|x| one(x, turn));
            SetPropW(w, wide(LAST[0]).as_ptr(), from as HANDLE);
            SetPropW(w, wide(LAST[1]).as_ptr(), qpc() as HANDLE);
            RemovePropW(w, wide(BUSY).as_ptr());
            InvalidateRect(w, null(), 1);
        }
        WM_CHAR => {
            let mut t = TEXT.lock().unwrap_or_else(|e| e.into_inner());
            t.push(char::from_u32(a as u32).filter(|c| !c.is_control()).unwrap_or(' '));
            if t.len() > 1500 {
                t.clear();
            }
            drop(t);
            InvalidateRect(w, null(), 0);
        }
        WM_PAINT => {
            let mut p = std::mem::zeroed();
            let d = BeginPaint(w, &mut p);
            let mut r = std::mem::zeroed();
            GetClientRect(w, &mut r);
            let mut t = wide(&TEXT.lock().unwrap_or_else(|e| e.into_inner()));
            DrawTextW(d, t.as_mut_ptr(), -1, &mut r, DT_WORDBREAK);
            EndPaint(w, &p);
        }
        WM_DESTROY => PostQuitMessage(0),
        _ => return DefWindowProcW(w, m, a, b),
    }
    0
}

pub fn run(args: &[String]) {
    unsafe {
        calculate(1.0);
        let title = args.first().cloned().unwrap_or_default();
        let _ = WORK.set(args.iter().skip(1).cloned().collect());
        let class = wide(CLASS);
        let c = WNDCLASSW {
            lpfnWndProc: Some(procedure),
            hInstance: GetModuleHandleW(null()),
            lpszClassName: class.as_ptr(),
            hbrBackground: (COLOR_WINDOW + 1) as usize as HBRUSH,
            hCursor: LoadCursorW(null_mut(), IDC_ARROW),
            ..std::mem::zeroed()
        };
        RegisterClassW(&c);
        CreateWindowExW(0, class.as_ptr(), wide(&title).as_ptr(), WS_OVERLAPPEDWINDOW | WS_VISIBLE, 80, 60, 700, 460, null_mut(), null_mut(), c.hInstance, null());
        let mut m = std::mem::zeroed();
        while GetMessageW(&mut m, null_mut(), 0, 0) > 0 {
            TranslateMessage(&m);
            DispatchMessageW(&m);
        }
    }
}
