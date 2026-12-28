//! A crash of the test itself must say where it happened. `chains` tries out, before anybody plays, whether the way we ask
//! Windows for wait chains is safe: every way in a process of its own.
use super::evidence::wait_chain;
use super::sys::*;
use std::os::windows::process::CommandExt;
use std::sync::Mutex;
use windows_sys::Win32::System::Diagnostics::Debug::*;
use windows_sys::Win32::System::LibraryLoader::*;
use windows_sys::Win32::System::Threading::*;

/// Exit code of a crash of our own, instead of the "Segmentation fault" of the shell.
pub const CRASHED: i32 = 6;

fn place(address: usize) -> String {
    unsafe {
        let mut m = std::ptr::null_mut();
        if GetModuleHandleExW(GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT, address as *const u16, &mut m) == 0 {
            return format!("{address:#x}");
        }
        let mut b = [0u16; 520];
        GetModuleFileNameW(m, b.as_mut_ptr(), 520);
        format!("{}+{:#x}", text(&b).rsplit('\\').next().unwrap_or(""), address - m as usize)
    }
}

unsafe extern "system" fn crashed(e: *const EXCEPTION_POINTERS) -> i32 {
    let r = &*(*e).ExceptionRecord;
    let mut frames = [std::ptr::null_mut(); 40];
    let n = RtlCaptureStackBackTrace(0, 40, frames.as_mut_ptr(), std::ptr::null_mut()) as usize;
    let way: Vec<String> = frames[..n].iter().map(|f| place(*f as usize)).collect();
    println!("::error::the test itself crashed: {:#x} at {} (data {:#x}), thread {}; step: {}; way: {}", r.ExceptionCode, place(r.ExceptionAddress as usize), r.ExceptionInformation[1], std::thread::current().name().unwrap_or("?"), step_now(), way.join(" "));
    TerminateProcess(GetCurrentProcess(), CRASHED as u32);
    1
}

pub fn guard() {
    unsafe { SetUnhandledExceptionFilter(Some(crashed)) };
}

/// flags, threads at the same time, one lock around all of them
const WAYS: &[(&str, u32, usize, bool)] = &[("one thread, all flags", 15, 1, false), ("two threads, all flags", 15, 2, false), ("two threads, all flags, one lock", 15, 2, true), ("two threads, without COM", 13, 2, false), ("two threads, only other processes", 1, 2, false)];

pub fn chains(way: Option<usize>, seconds: u32) -> i32 {
    let Some(way) = way else {
        let Ok(me) = std::env::current_exe() else { return 1 };
        for (i, w) in WAYS.iter().enumerate() {
            let o = std::process::Command::new(&me).args(["chains", &i.to_string(), &seconds.to_string()]).creation_flags(NORMAL).output();
            match o {
                Ok(o) => println!("chains, {}: ended with {:?}\n{}", w.0, o.status.code(), String::from_utf8_lossy(&o.stdout)),
                Err(e) => println!("chains, {}: {e}", w.0),
            }
        }
        return 0;
    };
    let (_, flags, threads, lock) = WAYS[way.min(WAYS.len() - 1)];
    static LOCK: Mutex<()> = Mutex::new(());
    let end = qpc() + i64::from(seconds) * freq();
    let all: Vec<_> = (0..threads)
        .map(|i| {
            std::thread::Builder::new().name(format!("asking {i}")).spawn(move || {
                let session = unsafe { OpenThreadWaitChainSession(0, None) };
                let (mut n, mut with) = (0u32, 0u32);
                while qpc() < end {
                    for w in windows().into_iter().chain([front()]).filter(|w| w.tid != 0) {
                        let _one = lock.then(|| LOCK.lock());
                        let c = wait_chain(session, w.tid, flags);
                        n += 1;
                        with += u32::from(c.0.contains('>'));
                    }
                    sleep(1);
                }
                unsafe { CloseThreadWaitChainSession(session) };
                (n, with)
            })
        })
        .collect();
    // Programs that come and go at the same time, as on a real desktop.
    while qpc() < end {
        if let Ok(mut c) = std::process::Command::new("cmd.exe").args(["/c", "exit"]).creation_flags(NORMAL).spawn() {
            let _ = c.wait();
        }
    }
    for t in all {
        if let Some((n, with)) = t.ok().and_then(|t| t.join().ok()) {
            println!("  {n} questions, {with} with a chain");
        }
    }
    0
}
