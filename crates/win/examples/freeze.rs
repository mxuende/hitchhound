//! Test helper: a window in front that freezes on purpose and prints when (one JSON line per freeze).
//! freeze.exe [--ms 600] [--every 4000] [--count 5] [--input] [--spin] [--film]
//! --film keeps the screen on, as a video player does. --input moves the mouse during every freeze, --spin burns the processor instead of sleeping.
#[cfg(not(windows))]
fn main() {}

#[cfg(windows)]
fn main() {
    use std::ptr::{null, null_mut};
    use std::time::{Duration, Instant};
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::System::Performance::QueryPerformanceCounter;
    use windows_sys::Win32::System::Power::{SetThreadExecutionState, ES_CONTINUOUS, ES_DISPLAY_REQUIRED};
    use windows_sys::Win32::System::Threading::{GetCurrentProcessId, GetCurrentThreadId};
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{mouse_event, MOUSEEVENTF_MOVE};
    use windows_sys::Win32::UI::WindowsAndMessaging::*;

    let args: Vec<String> = std::env::args().collect();
    let num = |n: &str, or: u64| args.iter().position(|a| a == n).and_then(|i| args.get(i + 1)?.parse().ok()).unwrap_or(or);
    let has = |n: &str| args.iter().any(|a| a == n);
    let (ms, every, count) = (num("--ms", 600), num("--every", 4000), num("--count", 5));
    let qpc = || {
        let mut n = 0;
        unsafe { QueryPerformanceCounter(&mut n) };
        n
    };
    unsafe extern "system" fn proc(h: windows_sys::Win32::Foundation::HWND, m: u32, w: usize, l: isize) -> isize {
        DefWindowProcW(h, m, w, l)
    }
    let wide = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<u16>>();
    if has("--film") {
        unsafe { SetThreadExecutionState(ES_CONTINUOUS | ES_DISPLAY_REQUIRED) };
    }
    unsafe {
        let class = wide("FreezeOnPurpose");
        let c = WNDCLASSW { lpfnWndProc: Some(proc), hInstance: GetModuleHandleW(null()), lpszClassName: class.as_ptr(), ..std::mem::zeroed() };
        RegisterClassW(&c);
        let w = CreateWindowExW(WS_EX_TOPMOST, class.as_ptr(), class.as_ptr(), WS_OVERLAPPEDWINDOW | WS_VISIBLE, 50, 50, 400, 300, null_mut(), null_mut(), c.hInstance, null());
        SetForegroundWindow(w);
        SetTimer(w, 1, 16, None);
        let mut next = Instant::now() + Duration::from_millis(every);
        let mut done = 0;
        let mut m = std::mem::zeroed();
        while done < count && GetMessageW(&mut m, null_mut(), 0, 0) > 0 {
            DispatchMessageW(&m);
            if Instant::now() < next {
                continue;
            }
            let (from, start) = (qpc(), Instant::now());
            let mover = has("--input").then(|| {
                std::thread::spawn(move || {
                    for i in 0..ms / 50 {
                        mouse_event(MOUSEEVENTF_MOVE, if i % 2 == 0 { 3 } else { -3 }, 0, 0, 0);
                        std::thread::sleep(Duration::from_millis(50));
                    }
                })
            });
            if has("--spin") {
                while start.elapsed() < Duration::from_millis(ms) {
                    std::hint::spin_loop();
                }
            } else {
                std::thread::sleep(Duration::from_millis(ms));
            }
            println!("{{\"pid\":{},\"tid\":{},\"from_qpc\":{from},\"to_qpc\":{}}}", GetCurrentProcessId(), GetCurrentThreadId(), qpc());
            if let Some(t) = mover {
                let _ = t.join();
            }
            done += 1;
            next = Instant::now() + Duration::from_millis(every);
        }
        // Keep answering for a moment, so that the last freeze has an end others can see.
        let end = Instant::now() + Duration::from_secs(2);
        while Instant::now() < end && GetMessageW(&mut m, null_mut(), 0, 0) > 0 {
            DispatchMessageW(&m);
        }
    }
}
