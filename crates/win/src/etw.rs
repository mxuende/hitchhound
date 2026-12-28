//! Windows' own event recorder: the memory ring nobody reads, and the tiny session that reports frozen windows.
use crate::logic::{delay_event, Found, Ring};
use crate::sys::{freq, last_error, wide, why};
use lagcam_face::PRODUCT;
use std::ffi::c_void;
use std::mem::{size_of, zeroed};
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicPtr, Ordering};
use std::sync::Mutex;
use std::thread::JoinHandle;
use windows_sys::core::GUID;
use windows_sys::Win32::Foundation::ERROR_DISK_FULL;
use windows_sys::Win32::System::Diagnostics::Etw::*;
use windows_sys::Win32::System::Threading::SetEvent;

/// Recorder, delay session, and the one for files, which only runs while a window is frozen. The installed program and the test commands use different names,
/// so a test never stops the real one.
pub fn names(real: bool) -> [String; 3] {
    let test = if real { "" } else { " Test" };
    ["Recorder", "Delays", "Files"].map(|n| format!("{PRODUCT}{test} {n}"))
}

/// Practically never: nobody is there to feel a freeze. (0 would mean Windows' default of one second.)
pub const AWAY_FLUSH_S: u32 = 3600;
const FLAGS: u32 = EVENT_TRACE_FLAG_CSWITCH
    | EVENT_TRACE_FLAG_DISPATCHER
    | EVENT_TRACE_FLAG_DISK_IO
    | EVENT_TRACE_FLAG_DISK_IO_INIT
    | EVENT_TRACE_FLAG_MEMORY_HARD_FAULTS
    | EVENT_TRACE_FLAG_DPC
    | EVENT_TRACE_FLAG_INTERRUPT
    | EVENT_TRACE_FLAG_PROCESS
    | EVENT_TRACE_FLAG_THREAD
    | EVENT_TRACE_FLAG_NO_SYSCONFIG;
/// Who waited for an answer from the network.
const NETWORK: u32 = EVENT_TRACE_FLAG_NETWORK_TCPIP;
/// Who waited for the clock: the kernel's own group of timer events (PERF_TIMER) in the third word of the mask.
const TIMERS: u32 = 0x20000;

const WIN32K: GUID = GUID::from_u128(0x8c416c79_d49b_4f01_a467_e56d3aa8234c);
const UI_UNRESPONSIVENESS: u64 = 0x40000;

const ALREADY_EXISTS: u32 = 183;

#[repr(C)]
pub struct Props {
    pub p: EVENT_TRACE_PROPERTIES,
    name: [u16; 128],
    pub file: [u16; 1024],
}

pub fn props() -> Props {
    unsafe {
        let mut x: Props = zeroed();
        x.p.Wnode.BufferSize = size_of::<Props>() as u32;
        x.p.Wnode.Flags = WNODE_FLAG_TRACED_GUID;
        x.p.Wnode.ClientContext = 1; // time stamps are QueryPerformanceCounter values
        x.p.LoggerNameOffset = size_of::<EVENT_TRACE_PROPERTIES>() as u32;
        x
    }
}

pub fn control(name: &str, x: &mut Props, code: EVENT_TRACE_CONTROL) -> u32 {
    unsafe { ControlTraceW(CONTROLTRACE_HANDLE { Value: 0 }, wide(name).as_ptr(), &mut x.p, code) }
}

fn timers(h: CONTROLTRACE_HANDLE) -> u32 {
    let mut mask = [0u32; 8];
    let size = size_of_val(&mask) as u32;
    unsafe {
        let rc = TraceQueryInformation(h, TraceSystemTraceEnableFlagsInfo, mask.as_mut_ptr() as *mut c_void, size, null_mut());
        if rc != 0 {
            return rc;
        }
        mask[2] |= TIMERS;
        TraceSetInformation(h, TraceSystemTraceEnableFlagsInfo, mask.as_ptr() as *const c_void, size)
    }
}

pub fn stop(name: &str) -> u32 {
    control(name, &mut props(), EVENT_TRACE_CONTROL_STOP)
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Stats {
    pub buffers: u32,
    pub buffer_kb: u32,
    pub written: u32,
    /// Everything together, as the file counts it.
    pub lost: u64,
    /// Of these: buffers that could not be written into a file.
    pub unwritten: u64,
}

/// None = no such session.
pub fn stats(name: &str) -> Option<Stats> {
    let mut x = props();
    let rc = control(name, &mut x, EVENT_TRACE_CONTROL_QUERY);
    let p = &x.p;
    (rc == 0).then_some(Stats { buffers: p.NumberOfBuffers, buffer_kb: p.BufferSize, written: p.BuffersWritten, lost: p.EventsLost as u64 + p.LogBuffersLost as u64 + p.RealTimeBuffersLost as u64, unwritten: p.LogBuffersLost as u64 })
}

/// Stops when dropped. A session outlives its process, so the panic hook and the next start clean up too.
pub struct Session {
    name: String,
    handle: CONTROLTRACE_HANDLE,
}

impl Drop for Session {
    fn drop(&mut self) {
        stop(&self.name);
    }
}

impl Session {
    /// Stops now and says what Windows answered (0 = fine).
    pub fn stop(self) -> u32 {
        let rc = stop(&self.name);
        std::mem::forget(self);
        rc
    }

    pub fn start(name: &str, fill: impl Fn(&mut EVENT_TRACE_PROPERTIES)) -> Result<(Session, CONTROLTRACE_HANDLE), u32> {
        let mut h = CONTROLTRACE_HANDLE { Value: 0 };
        let mut go = || unsafe {
            let mut x = props();
            fill(&mut x.p);
            StartTraceW(&mut h, wide(name).as_ptr(), &mut x.p)
        };
        let mut rc = go();
        if rc == ALREADY_EXISTS {
            // Left over from a crash: callers hold the "only one of us" mutex, so nobody is using it.
            stop(name);
            rc = go();
        }
        if rc == 0 {
            Ok((Session { name: name.into(), handle: h }, h))
        } else {
            Err(rc)
        }
    }

    /// The memory ring. Nobody reads it; when it is full Windows overwrites the oldest buffer.
    pub fn recorder(name: &str, ring: Ring) -> Result<Session, String> {
        Session::start(name, |p| {
            p.LogFileMode = EVENT_TRACE_BUFFERING_MODE | EVENT_TRACE_SYSTEM_LOGGER_MODE | EVENT_TRACE_STOP_ON_HYBRID_SHUTDOWN;
            p.EnableFlags = match ring.less {
                0 => FLAGS | NETWORK,
                1 => FLAGS,
                n => EVENT_TRACE_FLAG_CSWITCH | EVENT_TRACE_FLAG_PROCESS | EVENT_TRACE_FLAG_THREAD | EVENT_TRACE_FLAG_NO_SYSCONFIG | if n == 2 { EVENT_TRACE_FLAG_DISPATCHER } else { 0 },
            };
            p.BufferSize = ring.buffer_kb;
            p.MinimumBuffers = ring.kb / ring.buffer_kb;
            p.MaximumBuffers = ring.kb / ring.buffer_kb;
        })
        .map(|(s, h)| {
            let rc = if ring.less > 0 { 0 } else { timers(h) };
            if rc != 0 {
                note!("the timer events could not be switched on, so waits for the clock stay unexplained: {}", why(rc));
            }
            s
        })
        .map_err(|rc| match rc {
            5 => "StartTraceW failed: access denied (5). Windows only lets administrators record: use an administrator prompt.".into(),
            1450 => "StartTraceW failed (1450). Eight programs are already recording Windows events, that is the limit. Close other tracing tools (WPR, Process Monitor, LatencyMon) and try again.".into(),
            rc => format!("StartTraceW(system logger, buffering mode) failed: {}", why(rc)),
        })
    }

    /// Windows' reports about windows that stopped looking at their messages. A few per minute at most.
    pub fn delays(name: &str) -> Result<Session, String> {
        let (s, h) = Session::start(name, |p| {
            p.LogFileMode = EVENT_TRACE_REAL_TIME_MODE | EVENT_TRACE_NO_PER_PROCESSOR_BUFFERING | EVENT_TRACE_STOP_ON_HYBRID_SHUTDOWN;
            p.BufferSize = 16;
            p.MinimumBuffers = 4;
            p.MaximumBuffers = 8;
            p.FlushTimer = AWAY_FLUSH_S;
        })
        .map_err(|rc| format!("StartTraceW(real-time) failed: {}", why(rc)))?;
        let rc = unsafe { EnableTraceEx2(h, &WIN32K, EVENT_CONTROL_CODE_ENABLE_PROVIDER, TRACE_LEVEL_INFORMATION as u8, UI_UNRESPONSIVENESS, 0, 0, null()) };
        if rc == 0 {
            Ok(s)
        } else {
            Err(format!("EnableTraceEx2(Microsoft-Windows-Win32k) failed: {}", why(rc)))
        }
    }

    /// Which events are on. All off keeps what the ring holds: nothing is written over it any more.
    pub fn events(&self) -> Result<[u32; 8], u32> {
        let mut mask = [0u32; 8];
        let rc = unsafe { TraceQueryInformation(self.handle, TraceSystemTraceEnableFlagsInfo, mask.as_mut_ptr() as *mut c_void, 32, null_mut()) };
        if rc == 0 { Ok(mask) } else { Err(rc) }
    }
    pub fn set_events(&self, mask: &[u32; 8]) -> Result<(), u32> {
        let rc = unsafe { TraceSetInformation(self.handle, TraceSystemTraceEnableFlagsInfo, mask.as_ptr() as *const c_void, 32) };
        if rc == 0 { Ok(()) } else { Err(rc) }
    }

    /// Hands over what is in the buffers now.
    pub fn flush(&self) {
        control(&self.name, &mut props(), EVENT_TRACE_CONTROL_FLUSH);
    }

    /// Lets Windows hand over the delay reports every so many seconds. Costs us nothing while there are none.
    pub fn flush_every(&self, seconds: u32) {
        let mut x = props();
        x.p.LogFileMode = EVENT_TRACE_REAL_TIME_MODE; // without it an UPDATE ends the delivery
        x.p.FlushTimer = seconds;
        control(&self.name, &mut x, EVENT_TRACE_CONTROL_UPDATE);
        self.flush(); // a recorder that is in the middle of a long wait notices the new time now
    }

    /// Writes the ring to `file` (a full path that does not exist yet). The recording goes on.
    /// Two ways are documented: FLUSH with a file name (FlushTrace), UPDATE with a file name (ControlTrace).
    pub fn save(&self, file: &str) -> Result<Saved, SaveError> {
        let mut tried = String::new();
        let mut last = 0;
        for (code, how) in [(EVENT_TRACE_CONTROL_FLUSH, "FLUSH"), (EVENT_TRACE_CONTROL_UPDATE, "UPDATE")] {
            let mut x = props();
            x.p.EnableFlags = FLAGS | NETWORK; // an UPDATE without them would switch the recording off
            x.p.LogFileNameOffset = (size_of::<EVENT_TRACE_PROPERTIES>() + 2 * x.name.len()) as u32;
            for (to, c) in x.file.iter_mut().zip(wide(file)) {
                *to = c;
            }
            let rc = control(&self.name, &mut x, code);
            let bytes = std::fs::metadata(file).map_or(0, |m| m.len());
            // An error with a file means a torn file. What is missing can be anywhere in it, so it is worthless.
            if bytes > 0 && rc == 0 {
                return Ok(Saved { how, rc, bytes, stats: stats(&self.name).unwrap_or_default() });
            }
            tried += &format!("saving with ControlTraceW({how}) returned {}, file size {bytes}. ", why(rc));
            let _ = std::fs::remove_file(file);
            last = rc;
            if rc == ERROR_DISK_FULL {
                break;
            }
        }
        Err(SaveError { rc: last, text: tried })
    }
}

pub struct Saved {
    pub how: &'static str,
    pub rc: u32,
    pub bytes: u64,
    pub stats: Stats,
}

pub struct SaveError {
    pub rc: u32,
    pub text: String,
}

/// Freezes seen by anybody, waiting for the watch thread; `BELL` wakes it.
pub static QUEUE: Mutex<Vec<Found>> = Mutex::new(Vec::new());
pub static BELL: AtomicPtr<c_void> = AtomicPtr::new(null_mut());

pub fn report(f: Found) {
    QUEUE.lock().unwrap_or_else(|e| e.into_inner()).push(f);
    unsafe { SetEvent(BELL.load(Ordering::Relaxed)) };
}

unsafe extern "system" fn on_event(r: *mut EVENT_RECORD) {
    let r = &*r;
    let h = &r.EventHeader;
    if h.ProviderId.data1 != WIN32K.data1 || r.UserData.is_null() {
        return;
    }
    let data = std::slice::from_raw_parts(r.UserData as *const u8, r.UserDataLength as usize);
    if let Some(f) = delay_event(h.EventDescriptor.Id, data, h.TimeStamp as u64, freq(), h.ProcessId, h.ThreadId) {
        report(f);
    }
}

/// Reads the delay session on a thread of its own, which sleeps until Windows hands over a buffer and ends with the session.
pub fn listen(name: &str) -> Result<JoinHandle<()>, String> {
    unsafe {
        let mut n = wide(name);
        let mut l: EVENT_TRACE_LOGFILEW = zeroed();
        l.LoggerName = n.as_mut_ptr();
        l.Anonymous1.ProcessTraceMode = PROCESS_TRACE_MODE_REAL_TIME | PROCESS_TRACE_MODE_EVENT_RECORD | PROCESS_TRACE_MODE_RAW_TIMESTAMP;
        l.Anonymous2.EventRecordCallback = Some(on_event);
        let h = OpenTraceW(&mut l);
        if h.Value == u64::MAX {
            return Err(format!("OpenTraceW(real-time) failed: {}", why(last_error())));
        }
        let value = h.Value;
        std::thread::Builder::new()
            .stack_size(128 * 1024)
            .spawn(move || {
                let h = PROCESSTRACE_HANDLE { Value: value };
                ProcessTrace(&h, 1, null(), null());
                CloseTrace(h);
                SetEvent(BELL.load(Ordering::Relaxed)); // if this was not us, somebody ended our session
            })
            .map_err(|e| e.to_string())
    }
}
