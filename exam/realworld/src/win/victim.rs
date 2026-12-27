//! The tiny window for scenes where no real program on the machine freezes the way we need.
//! It does what programs do when their author forgot that a click must not take long: all work on the window's own thread.
//! view.exe WORK [WORK2]   WM_APP+1 does WORK, WM_APP+2 does WORK2. Each piece of work is `verb|argument|argument`, joined by `+`.
use super::sys::*;
use std::io::Write;
use std::os::windows::fs::OpenOptionsExt;
use std::ptr::{null, null_mut};
use std::sync::{Mutex, OnceLock};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::Graphics::Printing::*;
use windows_sys::Win32::Networking::WinSock::*;
use windows_sys::Win32::Storage::FileSystem::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Memory::*;
use windows_sys::Win32::System::Threading::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

pub const ACT: u32 = WM_APP + 1;
pub const ACT2: u32 = WM_APP + 2;
static WORK: OnceLock<Vec<String>> = OnceLock::new();
static TURN: Mutex<u64> = Mutex::new(0);
static MEMORY: Mutex<(usize, usize)> = Mutex::new((0, 0));

fn rounds(n: u64) {
    let mut x = 88172645463325252u64;
    for _ in 0..n {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
    }
    std::hint::black_box(x);
}
/// A fixed amount of calculation, in undisturbed milliseconds.
fn calculate(milliseconds: f64) {
    static PER_MS: OnceLock<f64> = OnceLock::new();
    let per_ms = *PER_MS.get_or_init(|| {
        let one = |_| {
            let t = qpc();
            rounds(200_000);
            ms(qpc() - t)
        };
        200_000.0 / (0..15).map(one).fold(f64::MAX, f64::min).max(0.001)
    });
    rounds((per_ms * milliseconds) as u64);
}

fn file(path: &str, write: bool, alone: bool, flags: u32) -> std::io::Result<std::fs::File> {
    std::fs::OpenOptions::new().read(true).write(write).create(write).share_mode(if alone { 0 } else { 7 }).custom_flags(flags).open(path)
}

unsafe fn one(work: &str, turn: u64) -> String {
    let p: Vec<&str> = work.split('|').collect();
    let s = |i: usize| p.get(i).copied().unwrap_or("");
    let n = |i: usize| s(i).parse::<u64>().unwrap_or(0);
    match p[0] {
        "cpu" => calculate(n(1) as f64),
        // Unpacks: writes `n` new programs made of a real one with its own ending, and reads each again.
        "unpack" => {
            let mut b = std::fs::read(s(1)).unwrap_or_default();
            b.truncate(n(4) as usize * 1024);
            for i in 0..n(3) {
                let path = format!("{}\\u{turn}-{i}.exe", s(2));
                let tail = (turn * 1000 + i + qpc() as u64).to_le_bytes();
                b.extend_from_slice(&tail);
                let _ = std::fs::write(&path, &b);
                let _ = std::fs::read(&path);
            }
        }
        // Opens `n` files nobody has opened since they were made: 1.exe, 2.exe ... in a folder.
        "browse" => {
            for i in 0..n(2) {
                let _ = std::fs::read(format!("{}\\{}.bin", s(1), turn * n(2) + i));
            }
        }
        // `n` reads of `kb` past the cache, spread over a big file.
        "read" => {
            use std::os::windows::fs::FileExt;
            let (count, bytes) = (n(2), n(3) as usize * 1024);
            let a = VirtualAlloc(null(), bytes, MEM_COMMIT | MEM_RESERVE, PAGE_READWRITE) as *mut u8;
            if let Ok(f) = file(s(1), false, false, FILE_FLAG_NO_BUFFERING) {
                let size = f.metadata().map_or(0, |m| m.len()) / bytes as u64;
                for i in 0..count {
                    let at = (turn * 7919 + i * 104_729) % size.max(1) * bytes as u64;
                    let _ = f.seek_read(std::slice::from_raw_parts_mut(a, bytes), at);
                }
            }
            VirtualFree(a.cast(), 0, MEM_RELEASE);
        }
        // Saves: writes and makes sure it is on the disk, as editors do.
        "save" => {
            let b = vec![7u8; n(3) as usize * 1024];
            for i in 0..n(2) {
                if let Ok(mut f) = std::fs::File::create(format!("{}-{i}.sav", s(1))) {
                    let _ = f.write_all(&b);
                    let _ = f.sync_all();
                }
            }
        }
        // Waits for a file somebody else has open, as "save" does in many programs: try, wait a moment, try again.
        "insist" => {
            let until = qpc() + n(2) as i64 * freq();
            while file(s(1), true, true, 0).is_err() && qpc() < until {
                sleep(20);
            }
        }
        // Waits for a lock with a well-known name.
        "lock" => {
            let name = wide(s(1));
            if let Some(m) = Handle::new(OpenMutexW(SYNCHRONIZE | MUTEX_MODIFY_STATE, 0, name.as_ptr())) {
                let r = WaitForSingleObject(m.0, n(2) as u32 * 1000);
                if r == WAIT_OBJECT_0 || r == WAIT_ABANDONED {
                    ReleaseMutex(m.0);
                }
                return format!("lock existed, wait gave {r}");
            }
            return "no such lock".into();
        }
        "run" => {
            use std::os::windows::process::CommandExt;
            let c = std::process::Command::new(s(1)).raw_arg(s(2)).creation_flags(CREATE_NO_WINDOW).stdin(std::process::Stdio::null()).output();
            return c.map_or_else(|e| e.to_string(), |o| format!("{}", o.status));
        }
        // A new program every time: the real one with another ending under another name.
        "runnew" => {
            use std::os::windows::process::CommandExt;
            let c = std::process::Command::new(format!("{}\\{turn}.exe", s(1))).raw_arg(s(2)).creation_flags(CREATE_NO_WINDOW).stdin(std::process::Stdio::null()).output();
            return c.map_or_else(|e| e.to_string(), |o| format!("{}", o.status));
        }
        "touch" => {
            let (a, len) = *MEMORY.lock().unwrap_or_else(|e| e.into_inner());
            let mut sum = 0u64;
            for at in (0..len.min(n(1) as usize * 1_048_576)).step_by(4096) {
                sum = sum.wrapping_add(std::ptr::read_volatile((a + at) as *const u64));
            }
            std::hint::black_box(sum);
        }
        "look" => {
            GetFileAttributesW(wide(&s(1).replace('#', &(turn % 200 + 20).to_string())).as_ptr());
        }
        "printer" => {
            let mut h = std::mem::zeroed();
            if OpenPrinterW(wide(&s(1).replace('#', &(turn % 200 + 20).to_string())).as_ptr(), &mut h, null()) != 0 {
                ClosePrinter(h);
            }
        }
        // Asks a web server for its front page the simplest way there is.
        "fetch" => {
            use std::io::Read;
            use std::net::ToSocketAddrs;
            let wait = std::time::Duration::from_millis(n(2));
            let c = (s(1), 80).to_socket_addrs().ok().and_then(|mut a| a.next()).and_then(|a| std::net::TcpStream::connect_timeout(&a, wait).ok());
            if let Some(mut c) = c {
                let _ = c.write_all(format!("GET / HTTP/1.0\r\nHost: {}\r\n\r\n", s(1)).as_bytes());
                let _ = c.read_to_end(&mut vec![]);
            }
        }
        // Tells every window that a setting changed and waits for all of them, as installers do.
        "tell" => {
            let mut r = 0;
            SendMessageTimeoutW(HWND_BROADCAST, WM_SETTINGCHANGE, 0, wide("Environment").as_ptr() as isize, SMTO_NORMAL, 8_000, &mut r);
        }
        "rest" => sleep(n(1) as u32),
        x => return format!("unknown work {x}"),
    }
    "done".into()
}

unsafe extern "system" fn procedure(w: HWND, m: u32, a: WPARAM, b: LPARAM) -> LRESULT {
    match m {
        ACT | ACT2 => {
            let turn = {
                let mut t = TURN.lock().unwrap_or_else(|e| e.into_inner());
                *t += 1;
                *t
            };
            let from = qpc();
            let work = WORK.get().and_then(|w| w.get((m - ACT) as usize)).cloned().unwrap_or_default();
            let said: Vec<String> = work.split('+').map(|x| one(x, turn)).collect();
            let to = qpc();
            println!("{{\"from\":{from},\"to\":{to},\"ms\":{:.1},\"said\":\"{}\"}}", ms(to - from), said.join("; "));
            let _ = std::io::stdout().flush();
            InvalidateRect(w, null(), 1);
        }
        WM_PAINT => {
            let mut p = std::mem::zeroed();
            let d = BeginPaint(w, &mut p);
            let t = wide(&format!("clicks: {}", TURN.lock().map_or(0, |t| *t)));
            TextOutW(d, 20, 20, t.as_ptr(), t.len() as i32 - 1);
            EndPaint(w, &p);
        }
        WM_DESTROY => PostQuitMessage(0),
        _ => return DefWindowProcW(w, m, a, b),
    }
    0
}

pub fn run(args: &[String]) {
    unsafe {
        let mut d: WSADATA = std::mem::zeroed();
        WSAStartup(0x202, &mut d);
        calculate(1.0);
        if let Some(mb) = args.iter().flat_map(|a| a.split('+')).find_map(|a| a.strip_prefix("touch|")).and_then(|m| m.parse::<usize>().ok()) {
            let len = mb * 1_048_576;
            let a = VirtualAlloc(null(), len, MEM_COMMIT | MEM_RESERVE, PAGE_READWRITE) as usize;
            for at in (0..len).step_by(8) {
                *((a + at) as *mut u64) = (at as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15); // nothing Windows could squeeze
            }
            *MEMORY.lock().unwrap_or_else(|e| e.into_inner()) = (a, len);
        }
        let _ = WORK.set(args.to_vec());
        let class = wide("RealworldView");
        let c = WNDCLASSW {
            lpfnWndProc: Some(procedure),
            hInstance: GetModuleHandleW(null()),
            lpszClassName: class.as_ptr(),
            hbrBackground: (COLOR_WINDOW + 1) as usize as HBRUSH,
            hCursor: LoadCursorW(null_mut(), IDC_ARROW),
            ..std::mem::zeroed()
        };
        RegisterClassW(&c);
        let w = CreateWindowExW(0, class.as_ptr(), wide("View").as_ptr(), WS_OVERLAPPEDWINDOW | WS_VISIBLE, 60, 60, 640, 420, null_mut(), null_mut(), c.hInstance, null());
        println!("{{\"window\":{}}}", w as isize);
        let _ = std::io::stdout().flush();
        let mut m = std::mem::zeroed();
        while GetMessageW(&mut m, null_mut(), 0, 0) > 0 {
            TranslateMessage(&m);
            DispatchMessageW(&m);
        }
    }
}
