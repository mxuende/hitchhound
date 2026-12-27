//! Can the contest take place on this computer at all? Fails loudly, before anybody has played.

use super::proc::*;
use super::sys::*;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicU64, Ordering};
use windows_sys::Win32::System::Diagnostics::Etw::*;

const NAME: &str = "Arena Check";
static SWITCHES: AtomicU64 = AtomicU64::new(0);
static WAKE_UPS: AtomicU64 = AtomicU64::new(0);
static OTHERS: AtomicU64 = AtomicU64::new(0);

unsafe extern "system" fn count(e: *mut EVENT_RECORD) {
    // The kernel's thread events: 36 is a context switch, 50 says who woke whom.
    let h = &(*e).EventHeader;
    let which = match (h.ProviderId.data1, h.EventDescriptor.Opcode) {
        (0x3d6fa8d1, 36) => &SWITCHES,
        (0x3d6fa8d1, 50) => &WAKE_UPS,
        _ => &OTHERS,
    };
    which.fetch_add(1, Ordering::Relaxed);
}

fn start(mode: u32) -> Result<CONTROLTRACE_HANDLE, String> {
    stop_session(NAME);
    let mut p = Properties::new();
    p.p.Wnode.Flags = WNODE_FLAG_TRACED_GUID;
    p.p.Wnode.ClientContext = 1;
    p.p.LogFileMode = mode | EVENT_TRACE_SYSTEM_LOGGER_MODE;
    p.p.EnableFlags = EVENT_TRACE_FLAG_CSWITCH | EVENT_TRACE_FLAG_DISPATCHER | EVENT_TRACE_FLAG_THREAD | EVENT_TRACE_FLAG_PROCESS;
    p.p.BufferSize = 128;
    p.p.MinimumBuffers = 64;
    p.p.MaximumBuffers = 256;
    p.p.FlushTimer = 1;
    p.p.LogFileNameOffset = 0;
    let mut h = CONTROLTRACE_HANDLE { Value: 0 };
    match unsafe { StartTraceW(&mut h, wide(NAME).as_ptr(), (&raw mut *p).cast()) } {
        0 => Ok(h),
        rc => Err(format!("a kernel recording does not start here: {}", std::io::Error::from_raw_os_error(rc as i32))),
    }
}

/// Context switches and wake-ups per second, as counted from a live kernel session.
fn kernel() -> Result<(u64, u64), String> {
    start(EVENT_TRACE_REAL_TIME_MODE)?;
    let mut name = wide(NAME);
    let mut log: EVENT_TRACE_LOGFILEW = unsafe { std::mem::zeroed() };
    log.LoggerName = name.as_mut_ptr();
    log.Anonymous1.ProcessTraceMode = PROCESS_TRACE_MODE_REAL_TIME | PROCESS_TRACE_MODE_EVENT_RECORD;
    log.Anonymous2.EventRecordCallback = Some(count);
    let h = unsafe { OpenTraceW(&mut log) };
    if h.Value == u64::MAX {
        let e = last_error("the kernel recording cannot be read");
        stop_session(NAME);
        return Err(e);
    }
    let value = h.Value;
    let reader = std::thread::spawn(move || {
        let h = PROCESSTRACE_HANDLE { Value: value };
        unsafe {
            ProcessTrace(&h, 1, null(), null_mut());
            CloseTrace(h);
        }
    });
    sleep_ms(3_000);
    stop_session(NAME); // the reader ends with the session
    let _ = reader.join();
    Ok((SWITCHES.load(Ordering::Relaxed) / 3, WAKE_UPS.load(Ordering::Relaxed) / 3))
}

pub fn run() -> Result<(), String> {
    need_console();
    let (all, free) = memory_mb();
    println!("{} processors, {all} MB memory, {free} MB free", processors());
    println!("administrator: {}", elevated());
    let taken: Vec<String> = sessions().into_iter().map(|(n, mb)| format!("{n} ({mb:.0} MB)")).collect();
    println!("recordings already running: {}", taken.join(", "));
    if !elevated() {
        return Err("kernel recordings need administrator rights, and this is not an administrator".into());
    }
    step("live kernel recording", 30.0);
    let (switches, wake_ups) = kernel()?;
    println!("live kernel recording: {switches} context switches and {wake_ups} wake-ups per second");
    if switches < 50 || wake_ups < 10 {
        let others = OTHERS.load(Ordering::Relaxed);
        return Err(format!("the kernel recording runs but shows only {switches} context switches and {wake_ups} wake-ups per second ({others} other events)"));
    }
    step("kernel recording into memory", 30.0);
    match start(EVENT_TRACE_BUFFERING_MODE) {
        Ok(_) => println!("kernel recording into memory only: works"),
        Err(e) => println!("::warning::kernel recording into memory only: {e}"),
    }
    stop_session(NAME);
    let (front, picture) = super::victim::try_window()?;
    step("trying what the Alt key does to a window", 30.0);
    println!("a lone Alt key stops a window for {:.0} ms", super::victim::alt_key_stops_a_window());
    step_done();
    println!("a window can be shown; in front: {front}; pictures through {picture}");
    if !front {
        println!("::warning::the window did not come to the front; programs that look at the front window are at a disadvantage");
    }
    if picture != "direct3d" {
        println!("::warning::no Direct3D: Stuttometer cannot notice the victim's freezes here");
    }
    println!("ok: the contest can take place here");
    Ok(())
}
