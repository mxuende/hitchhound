//! A DLL that stands between a program and Windows and passes every call on, as protection software, sandboxes and overlays
//! do. For `examples/whole.rs`; built by itself: rustc -O --crate-type cdylib wrapper.rs -o wrapper.dll
#![cfg(windows)]
use std::ffi::c_void;
use std::hint::black_box;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

#[link(name = "kernel32")]
extern "system" {
    fn Sleep(ms: u32);
    fn GetModuleHandleW(name: *const u16) -> usize;
    fn GetProcAddress(module: usize, name: *const u8) -> usize;
    fn VirtualProtect(at: usize, size: usize, new: u32, old: *mut u32) -> i32;
    fn VirtualAlloc(at: usize, size: usize, kind: u32, protection: u32) -> usize;
}

/// How often it was in between.
static PASSED: AtomicUsize = AtomicUsize::new(0);
static REAL: [AtomicUsize; 6] = [const { AtomicUsize::new(0) }; 6];

/// Every function here gets all it may need: more arguments than the real one takes do no harm.
macro_rules! pass_on {
    ($($name:ident $i:literal)*) => { $(
        #[allow(clippy::too_many_arguments)]
        extern "system" fn $name(a: usize, b: usize, c: usize, d: usize, e: usize, f: usize, g: usize, h: usize, i: usize, j: usize, k: usize) -> usize {
            let real: extern "system" fn(usize, usize, usize, usize, usize, usize, usize, usize, usize, usize, usize) -> usize =
                unsafe { std::mem::transmute(REAL[$i].load(Relaxed)) };
            let r = real(a, b, c, d, e, f, g, h, i, j, k);
            PASSED.fetch_add(1, Relaxed);
            black_box(r)
        }
    )* };
}
pass_on!(sleep 0 create_file 1 wait 2 nt_delay 3 nt_create 4 nt_wait 5);

unsafe fn module(name: &str) -> usize {
    GetModuleHandleW(name.encode_utf16().chain([0]).collect::<Vec<_>>().as_ptr())
}

/// The address to call instead of Windows' own function, for programs that find it in a table of functions: nothing is
/// changed then. 0 = Sleep, 1 = CreateFileW, 2 = WaitForSingleObject.
#[no_mangle]
pub extern "C" fn through(i: usize) -> usize {
    let names = ["Sleep\0", "CreateFileW\0", "WaitForSingleObject\0"];
    unsafe { REAL[i].store(GetProcAddress(module("kernel32.dll"), names[i].as_ptr()), Relaxed) };
    [sleep as *const () as usize, create_file as *const () as usize, wait as *const () as usize][i]
}

/// Puts itself between the program and Windows. `how`: 1 = in the program's table of addresses, 2 = in the first bytes of
/// Windows' functions (64-bit Intel only), 3 = both. Returns in how many places.
#[no_mangle]
pub extern "C" fn wrap(how: u32) -> u32 {
    let mut n = 0;
    unsafe {
        if how & 1 != 0 {
            let kernel = module("kernel32.dll");
            let mine = [("Sleep\0", 0, sleep as *const () as usize), ("CreateFileW\0", 1, create_file as *const () as usize), ("WaitForSingleObject\0", 2, wait as *const () as usize)];
            let real: Vec<usize> = mine.iter().map(|m| GetProcAddress(kernel, m.0.as_ptr())).collect();
            mine.iter().zip(&real).for_each(|(m, r)| REAL[m.1].store(*r, Relaxed));
            let exe = GetModuleHandleW(std::ptr::null());
            let u = |at: usize| ((exe + at) as *const u32).read_unaligned() as usize;
            let (table, len) = (u(u(0x3c) + 24 + 112 + 12 * 8), u(u(0x3c) + 24 + 112 + 12 * 8 + 4));
            for at in (exe + table..exe + table + len).step_by(8) {
                let Some(i) = real.iter().position(|r| *r == *(at as *const usize)) else { continue };
                let mut old = 0;
                VirtualProtect(at, 8, 4, &mut old);
                *(at as *mut usize) = mine[i].2;
                VirtualProtect(at, 8, old, &mut old);
                n += 1;
            }
        }
        if how & 2 != 0 && cfg!(target_arch = "x86_64") {
            n += [("NtDelayExecution\0", 3, nt_delay as *const () as usize), ("NtCreateFile\0", 4, nt_create as *const () as usize), ("NtWaitForSingleObject\0", 5, nt_wait as *const () as usize)]
                .into_iter()
                .filter(|m| patch(GetProcAddress(module("ntdll.dll"), m.0.as_ptr()), m.1, m.2))
                .count() as u32;
        }
    }
    n
}

/// The first five bytes jump to a piece of code nearby and that to `mine`; the real one goes on behind them.
unsafe fn patch(at: usize, i: usize, mine: usize) -> bool {
    let bytes = std::slice::from_raw_parts(at as *const u8, 8).to_vec();
    if bytes[..4] != [0x4c, 0x8b, 0xd1, 0xb8] {
        return false;
    }
    let base = at & !0xffff;
    let Some(near) = (0x10_0000..0x7000_0000).step_by(0x1_0000).map(|d| VirtualAlloc(base - d, 4096, 0x3000, 0x40)).find(|p| *p != 0) else { return false };
    let jump = |to: usize| [&[0xff, 0x25, 0, 0, 0, 0][..], &to.to_le_bytes()].concat();
    let code = [jump(mine), vec![0xcc; 2], bytes, jump(at + 8)].concat();
    std::ptr::copy_nonoverlapping(code.as_ptr(), near as *mut u8, code.len());
    REAL[i].store(near + 16, Relaxed);
    let mut old = 0;
    if VirtualProtect(at, 8, 0x40, &mut old) == 0 {
        return false;
    }
    let way = (near.wrapping_sub(at + 5) as u32).to_le_bytes();
    let first = [0xe9, way[0], way[1], way[2], way[3], 0x90, 0x90, 0x90];
    (at as *mut u64).write_unaligned(u64::from_le_bytes(first));
    VirtualProtect(at, 8, old, &mut old);
    true
}

#[no_mangle]
pub extern "C" fn passed() -> u32 {
    PASSED.load(Relaxed) as u32
}

/// The opposite: it holds the program up itself.
#[no_mangle]
pub extern "C" fn work(_how: u32, ms: u32, _: *const c_void, _: isize) -> u32 {
    unsafe { Sleep(ms) };
    black_box(ms)
}
