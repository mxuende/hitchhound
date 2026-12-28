//! Test helper: which kinds of handles a program holds, one line of JSON. handles.exe PID
#[cfg(not(windows))]
fn main() {}

#[cfg(windows)]
fn main() {
    use std::collections::BTreeMap;
    use std::ffi::c_void;
    use windows_sys::Win32::Foundation::{CloseHandle, DuplicateHandle, HANDLE};
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcess, PROCESS_DUP_HANDLE, PROCESS_QUERY_INFORMATION};
    #[link(name = "ntdll")]
    extern "system" {
        fn NtQueryInformationProcess(p: HANDLE, class: i32, buf: *mut c_void, len: u32, back: *mut u32) -> i32;
        fn NtQueryObject(h: HANDLE, class: i32, buf: *mut c_void, len: u32, back: *mut u32) -> i32;
    }
    let pid = std::env::args().nth(1).and_then(|a| a.parse().ok()).expect("handles.exe PID");
    let mut kinds = BTreeMap::<String, u32>::new();
    unsafe {
        let p = OpenProcess(PROCESS_DUP_HANDLE | PROCESS_QUERY_INFORMATION, 0, pid);
        assert!(!p.is_null(), "cannot open {pid}");
        // ProcessHandleInformation: a count, a spare word, then per handle: the handle itself and four more words.
        let mut b = vec![0usize; 1 << 15];
        let rc = NtQueryInformationProcess(p, 51, b.as_mut_ptr().cast(), (b.len() * 8) as u32, std::ptr::null_mut());
        assert!(rc >= 0, "NtQueryInformationProcess: {rc:#x}");
        for i in 0..b[0] {
            let (h, mut mine) = (b[2 + 5 * i] as HANDLE, std::ptr::null_mut());
            let name = if DuplicateHandle(p, h, GetCurrentProcess(), &mut mine, 0, 0, 0) == 0 {
                "cannot be copied".into()
            } else {
                let mut t = [0u16; 1024]; // ObjectTypeInformation begins with the name: length in bytes, room, address
                let ok = NtQueryObject(mine, 2, t.as_mut_ptr().cast(), 2048, std::ptr::null_mut()) >= 0;
                CloseHandle(mine);
                let at = (t.as_ptr() as *const usize).add(1).read_unaligned() as *const u16;
                if ok { String::from_utf16_lossy(std::slice::from_raw_parts(at, t[0] as usize / 2)) } else { "?".into() }
            };
            *kinds.entry(name).or_default() += 1;
        }
    }
    println!("{{\"all\":{},\"kinds\":{kinds:?}}}", kinds.values().sum::<u32>());
}
