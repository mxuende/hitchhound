//! The window that freezes. It does its work on the window's own thread, as countless small programs do.
//! remedy.exe window WORK    WORK = `verb|argument|argument`, joined by `+`.
use super::sys::*;
use std::io::Write;
use std::os::windows::fs::OpenOptionsExt;
use std::ptr::{null, null_mut};
use std::sync::OnceLock;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Storage::FileSystem::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Memory::*;
use windows_sys::Win32::System::Threading::*;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

pub const ACT: u32 = WM_APP + 1;
pub const CLASS: &str = "remedy_window";
static WORK: OnceLock<Vec<String>> = OnceLock::new();
static MEMORY: OnceLock<(usize, usize)> = OnceLock::new();

fn rounds(n: u64) {
    let mut x = 88172645463325252u64;
    for _ in 0..n {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
    }
    std::hint::black_box(x);
}
fn per_ms() -> f64 {
    static P: OnceLock<f64> = OnceLock::new();
    *P.get_or_init(|| {
        let one = |_| {
            let t = qpc();
            rounds(200_000);
            ms(qpc() - t)
        };
        200_000.0 / (0..25).map(one).fold(f64::MAX, f64::min).max(0.001)
    })
}

fn one(work: &str, turn: u64) {
    let p: Vec<&str> = work.split('|').collect();
    let s = |i: usize| p.get(i).copied().unwrap_or("");
    let n = |i: usize| s(i).parse::<u64>().unwrap_or(0);
    match p[0] {
        // A fixed amount of calculation, in undisturbed milliseconds.
        "cpu" => rounds((per_ms() * n(1) as f64) as u64),
        // `n` reads of `kb` past the cache, spread over a big file.
        "read" => {
            use std::os::windows::fs::FileExt;
            let (count, bytes) = (n(2), n(3) as usize * 1024);
            unsafe {
                let a = VirtualAlloc(null(), bytes, MEM_COMMIT | MEM_RESERVE, PAGE_READWRITE) as *mut u8;
                if let Ok(f) = std::fs::OpenOptions::new().read(true).share_mode(7).custom_flags(FILE_FLAG_NO_BUFFERING).open(s(1)) {
                    let size = f.metadata().map_or(0, |m| m.len()) / bytes as u64;
                    for i in 0..count {
                        let at = (turn * 7919 + i * 104_729) % size.max(1) * bytes as u64;
                        let _ = f.seek_read(std::slice::from_raw_parts_mut(a, bytes), at);
                    }
                }
                VirtualFree(a.cast(), 0, MEM_RELEASE);
            }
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
        // Unpacks: writes `n` new programs of `kb`, each with its own ending, and reads each again.
        "unpack" => {
            let mut b = std::fs::read(s(1)).unwrap_or_default();
            b.truncate(n(4) as usize * 1024);
            for i in 0..n(3) {
                let path = format!("{}\\u{turn}-{i}.exe", s(2));
                b.extend_from_slice(&(turn * 1000 + i + qpc() as u64).to_le_bytes());
                let _ = std::fs::write(&path, &b);
                let _ = std::fs::read(&path);
                let _ = std::fs::remove_file(&path);
            }
        }
        // Waits for a file somebody else has open, as "save" does in many programs.
        "insist" => {
            let until = qpc();
            while std::fs::OpenOptions::new().read(true).write(true).share_mode(0).open(s(1)).is_err() && ms(qpc() - until) < 1000.0 * n(2) as f64 {
                sleep(20);
            }
        }
        // Reads through memory it filled at the start, `n` MB.
        "touch" => {
            let (a, len) = *MEMORY.get().unwrap_or(&(0, 0));
            let mut sum = 0u64;
            for at in (0..len).step_by(4096) {
                sum = sum.wrapping_add(unsafe { std::ptr::read_volatile((a + at) as *const u64) });
            }
            std::hint::black_box(sum);
        }
        // Asks every drive letter for its name and its free space, as "Save as" windows do.
        "drives" => unsafe {
            let have = GetLogicalDrives();
            for d in (0..26).filter(|d| have >> d & 1 == 1) {
                let root = wide(&format!("{}:\\", (b'A' + d as u8) as char));
                let mut free = 0;
                GetVolumeInformationW(root.as_ptr(), null_mut(), 0, null_mut(), null_mut(), null_mut(), null_mut(), 0);
                GetDiskFreeSpaceExW(root.as_ptr(), null_mut(), null_mut(), &mut free);
            }
        },
        _ => {}
    }
}

unsafe extern "system" fn answer(w: HWND, m: u32, a: WPARAM, b: LPARAM) -> LRESULT {
    if m == ACT {
        WORK.get().into_iter().flatten().for_each(|x| one(x, a as u64));
        return 1;
    }
    if m == WM_DESTROY {
        PostQuitMessage(0);
    }
    DefWindowProcW(w, m, a, b)
}

/// Windows lets a window come to the front only while the user "just did something"; a lone Alt counts.
pub fn to_front(w: HWND) -> bool {
    unsafe {
        for _ in 0..10 {
            if GetForegroundWindow() == w {
                return true;
            }
            keybd_event(VK_MENU as u8, 0, 0, 0);
            keybd_event(VK_MENU as u8, 0, KEYEVENTF_KEYUP, 0);
            SetForegroundWindow(w);
            sleep(200);
        }
        GetForegroundWindow() == w
    }
}

pub fn main(work: &str) -> i32 {
    let parts: Vec<String> = work.split('+').map(String::from).collect();
    if let Some(mb) = parts.iter().find_map(|p| p.strip_prefix("touch|")).and_then(|n| n.parse::<usize>().ok()) {
        let len = mb << 20;
        let a = unsafe { VirtualAlloc(null(), len, MEM_COMMIT | MEM_RESERVE, PAGE_READWRITE) } as usize;
        let mut x = 88172645463325252u64;
        for at in (0..len).step_by(8).take_while(|_| a != 0) {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            unsafe { *((a + at) as *mut u64) = x };
        }
        let _ = MEMORY.set((a, if a == 0 { 0 } else { len }));
    }
    per_ms();
    let _ = WORK.set(parts);
    unsafe {
        let (class, me) = (wide(CLASS), GetModuleHandleW(null()));
        let mut c: WNDCLASSW = std::mem::zeroed();
        c.lpfnWndProc = Some(answer);
        c.hInstance = me;
        c.lpszClassName = class.as_ptr();
        c.hbrBackground = 6 as _;
        RegisterClassW(&c);
        let title = wide("Letter");
        CreateWindowExW(0, class.as_ptr(), title.as_ptr(), WS_OVERLAPPEDWINDOW | WS_VISIBLE, 80, 80, 500, 300, null_mut(), null_mut(), me, null());
        let mut m: MSG = std::mem::zeroed();
        while GetMessageW(&mut m, null_mut(), 0, 0) > 0 {
            TranslateMessage(&m);
            DispatchMessageW(&m);
        }
        let _ = GetCurrentThread();
    }
    0
}
