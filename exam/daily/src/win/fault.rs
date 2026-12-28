//! A crash of the test itself must say where it happened. `chains` tries out, before anybody plays, whether the way we ask
//! Windows for wait chains is safe.
use super::evidence::Chains;
use super::sys::*;
use std::os::windows::process::CommandExt;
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

/// What crashed 25 of 28 people, in a new process each time: two threads open their first session and ask, as the watcher does.
/// Then the sessions are closed, or kept until the program ends.
fn first_steps(close: bool) -> i32 {
    std::thread::scope(|s| {
        for _ in 0..2 {
            s.spawn(|| {
                let c = Chains::open();
                c.of(front().tid);
                sleep(30);
                if close {
                    unsafe { CloseThreadWaitChainSession(c.0) };
                }
            });
        }
    });
    0
}

/// Two threads at a time, as in the watcher, open their wait chains and ask about every window, again and again, while programs
/// come and go. Ends with 6 when that crashes.
pub fn chains(what: &str) -> i32 {
    if what == "closed" || what == "kept" {
        return first_steps(what == "closed");
    }
    let mut good = true;
    for way in ["closed", "kept"] {
        let ends: Vec<_> = (0..20).filter_map(|_| std::process::Command::new(std::env::current_exe().ok()?).args(["chains", way]).creation_flags(NORMAL).output().ok()).collect();
        let crashes = ends.iter().filter(|o| o.status.code() != Some(0)).count();
        println!("chains: sessions {way}: {crashes} of {} new programs crash", ends.len());
        good &= way == "closed" || crashes == 0 && !ends.is_empty();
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
    i32::from(asked == 0 || !good)
}
