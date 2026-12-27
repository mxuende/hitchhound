//! A DLL to plant in another program, for `examples/stacks.rs`. Built by itself, once per name:
//! rustc -O --crate-type cdylib planted.rs -o sleeper.dll
#![cfg(windows)]
use std::hint::black_box;
use std::io::{Read, Write};
use std::time::{Duration, Instant};

#[link(name = "kernel32")]
extern "system" {
    fn Sleep(ms: u32);
    fn WaitForSingleObject(h: isize, ms: u32) -> u32;
}
#[link(name = "user32")]
extern "system" {
    fn CallNextHookEx(h: isize, code: i32, w: usize, l: isize) -> isize;
}

fn compute(ms: u32) {
    let end = Instant::now() + Duration::from_millis(ms as u64);
    let mut x = 1u64;
    while Instant::now() < end {
        for _ in 0..1000 {
            x = black_box(x.wrapping_mul(0x9e37_79b9_7f4a_7c15).rotate_left(7));
        }
    }
}

/// `back`: a function of the program; `h`: something of the program to wait for.
#[no_mangle]
pub extern "system" fn work(how: u32, ms: u32, back: extern "system" fn(u32), h: isize) -> u32 {
    match how {
        1 => unsafe { Sleep(ms) },
        2 => compute(ms),
        3 => {
            // Ask a server in another process and wait for its answer.
            let _ = std::fs::OpenOptions::new().read(true).write(true).open(r"\\.\pipe\hitchhound-planted").and_then(|mut p| {
                p.write_all(&ms.to_le_bytes())?;
                p.read_exact(&mut [0])
            });
        }
        4 => (0..ms / 16).for_each(|_| unsafe { Sleep(10) }),
        5 => back(ms),
        6 => drop(std::thread::spawn(move || compute(ms)).join()),
        7 => {
            unsafe { WaitForSingleObject(h, u32::MAX) };
        }
        _ => {}
    }
    black_box(how)
}

/// WH_GETMESSAGE: sees every message of the window it is hooked to.
#[no_mangle]
pub extern "system" fn hook(code: i32, removed: usize, msg: *const usize) -> isize {
    // MSG on 64-bit Windows: window, message, first value.
    let (what, ms) = unsafe { (*msg.add(1) as u32, *msg.add(2) as u32) };
    if code >= 0 && removed == 1 && what == 0x8000 + 77 {
        unsafe { Sleep(ms) };
    }
    unsafe { CallNextHookEx(0, code, removed, msg as isize) }
}
