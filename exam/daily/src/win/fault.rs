//! A crash of the test itself must say where it happened. `chains` tries out, before anybody plays, whether the way we ask
//! Windows for wait chains is safe.
use super::evidence::{wait_chain, Chains};
use super::sys::*;
use std::os::windows::process::CommandExt;
use windows_sys::Win32::Foundation::GetLastError;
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

/// What crashed 25 of 28 people: two threads ask, and then close their sessions at the same moment. In a process of its own.
fn both_close() {
    for round in 1..=50 {
        let line = std::sync::Barrier::new(2);
        std::thread::scope(|s| {
            for _ in 0..2 {
                s.spawn(|| unsafe {
                    let c = OpenThreadWaitChainSession(0, None);
                    if c.is_null() {
                        println!("round {round}: no session, error {}", GetLastError());
                    }
                    wait_chain(c, front().tid);
                    line.wait();
                    CloseThreadWaitChainSession(c);
                });
            }
        });
    }
}

/// Two threads at a time, as in the watcher, open their wait chains and ask about every window, again and again, while programs
/// come and go. Ends with 6 when that crashes.
pub fn chains(what: &str) -> i32 {
    if what == "both-close" {
        both_close();
        return 0;
    }
    if let Some(o) = std::env::current_exe().ok().and_then(|me| std::process::Command::new(me).args(["chains", "both-close"]).creation_flags(NORMAL).output().ok()) {
        println!("chains: two that close at the same moment without care end with {:?}: {}", o.status.code(), String::from_utf8_lossy(&o.stdout).replace("::error::", ""));
    }
    let seconds = what.parse().unwrap_or(15);
    let end = qpc() + seconds * freq();
    let mut asked = 0;
    while qpc() < end {
        let round = (qpc() + freq()).min(end);
        let both: Vec<_> = (0..2)
            .map(|_| {
                std::thread::spawn(move || {
                    let c = Chains::open();
                    let mut n = 0u32;
                    while qpc() < round {
                        n += windows().into_iter().chain([front()]).filter(|w| w.tid != 0).map(|w| c.of(w.tid)).filter(|c| !c.0.starts_with("no ")).count() as u32;
                        sleep(1);
                    }
                    n
                })
            })
            .collect();
        while qpc() < round {
            if let Ok(mut c) = std::process::Command::new("cmd.exe").args(["/c", "exit"]).creation_flags(NORMAL).spawn() {
                let _ = c.wait();
            }
        }
        asked += both.into_iter().filter_map(|t| t.join().ok()).sum::<u32>();
    }
    println!("chains: {asked} answers, no crash");
    i32::from(asked == 0)
}
