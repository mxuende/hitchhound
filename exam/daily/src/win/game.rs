//! A game over the whole screen: a borderless window that paints about 60 pictures a second and now and then loads a level.
use super::sys::*;
use std::os::windows::fs::FileExt;
use std::ptr::{null, null_mut};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::VK_ESCAPE;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

pub const CLASS: &str = "HouseholdGame";

unsafe extern "system" fn procedure(w: HWND, m: u32, a: WPARAM, b: LPARAM) -> LRESULT {
    match m {
        WM_KEYDOWN if a == usize::from(VK_ESCAPE) => drop(DestroyWindow(w)),
        WM_DESTROY => PostQuitMessage(0),
        _ => return DefWindowProcW(w, m, a, b),
    }
    0
}

/// `data`: a big file the levels are read from.
pub fn run(data: &str) {
    const W: usize = 960;
    const H: usize = 540;
    unsafe {
        let class = wide(CLASS);
        let c = WNDCLASSW { lpfnWndProc: Some(procedure), hInstance: GetModuleHandleW(null()), lpszClassName: class.as_ptr(), hCursor: LoadCursorW(null_mut(), IDC_ARROW), ..std::mem::zeroed() };
        RegisterClassW(&c);
        let (sw, sh) = (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN));
        let w = CreateWindowExW(0, class.as_ptr(), wide("Game").as_ptr(), WS_POPUP | WS_VISIBLE, 0, 0, sw, sh, null_mut(), null_mut(), c.hInstance, null());
        let mut info: BITMAPINFO = std::mem::zeroed();
        info.bmiHeader = BITMAPINFOHEADER { biSize: 40, biWidth: W as i32, biHeight: H as i32, biPlanes: 1, biBitCount: 32, ..std::mem::zeroed() };
        let mut picture = vec![0u32; W * H];
        let mut level = vec![0u8; 24 << 20];
        let file = std::fs::File::open(data).ok();
        let (mut n, mut next_level) = (0u64, qpc() + 5 * freq());
        let mut m: MSG = std::mem::zeroed();
        loop {
            while PeekMessageW(&mut m, null_mut(), 0, 0, PM_REMOVE) != 0 {
                if m.message == WM_QUIT {
                    return;
                }
                TranslateMessage(&m);
                DispatchMessageW(&m);
            }
            let from = qpc();
            n += 1;
            if from > next_level {
                if let Some(f) = &file {
                    let _ = f.seek_read(&mut level, n * 7919 % 800 << 20);
                }
                next_level = qpc() + 18 * freq();
            }
            for (i, p) in picture.iter_mut().enumerate() {
                *p = ((i as u64 + n * 3) ^ (i as u64 / W as u64 * n)) as u32 & 0x00FF_FFFF | u32::from(level[i]);
            }
            let d = GetDC(w);
            StretchDIBits(d, 0, 0, sw, sh, 0, 0, W as i32, H as i32, picture.as_ptr().cast(), &info, DIB_RGB_COLORS, SRCCOPY);
            ReleaseDC(w, d);
            let used = ms(qpc() - from);
            sleep((16.0 - used).max(1.0) as u32);
        }
    }
}
