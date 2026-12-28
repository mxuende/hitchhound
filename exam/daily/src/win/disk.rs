//! Who really moved data to and from the disk: Windows' own event for every finished request, in a small recording of the
//! watcher's own. The program under test reads the same events, but nothing of its code or its thinking is used here: only
//! which thread asked, how much, and from when to when.
use super::sys::*;
use std::collections::HashMap;
use std::sync::Mutex;
use windows_sys::Win32::System::Diagnostics::Etw::*;

const NAME: &str = "DailyWatcherDisk";
/// Windows' kernel events about disks.
const DISK: u32 = 0x3d6f_a8d4;

#[derive(Clone, Copy)]
pub struct Request {
    pub from: i64,
    pub to: i64,
    pub bytes: u32,
    pub tid: u32,
}
static ALL: Mutex<Vec<Request>> = Mutex::new(vec![]);

unsafe extern "system" fn event(e: *mut EVENT_RECORD) {
    let e = unsafe { &*e };
    // 10 = read, 11 = written. A flush carries no size.
    if e.EventHeader.ProviderId.data1 != DISK || !matches!(e.EventHeader.EventDescriptor.Opcode, 10 | 11) || e.UserDataLength < 52 {
        return;
    }
    let d = unsafe { std::slice::from_raw_parts(e.UserData.cast::<u8>(), 52) };
    let u32_at = |i: usize| u32::from_le_bytes([d[i], d[i + 1], d[i + 2], d[i + 3]]);
    let took = i64::from(u32_at(40)) | i64::from(u32_at(44)) << 32;
    let mut all = ALL.lock().unwrap_or_else(|e| e.into_inner());
    if all.len() < 4_000_000 {
        all.push(Request { from: e.EventHeader.TimeStamp - took, to: e.EventHeader.TimeStamp, bytes: u32_at(8), tid: u32_at(48) });
    }
}

fn properties() -> Vec<u64> {
    let mut b = vec![0u64; (std::mem::size_of::<EVENT_TRACE_PROPERTIES>() + 256) / 8 + 1];
    let p = unsafe { &mut *b.as_mut_ptr().cast::<EVENT_TRACE_PROPERTIES>() };
    p.Wnode.BufferSize = (b.len() * 8) as u32;
    p.Wnode.Flags = WNODE_FLAG_TRACED_GUID;
    p.Wnode.ClientContext = 1; // the counter we use everywhere
    p.BufferSize = 64;
    p.MinimumBuffers = 16;
    p.MaximumBuffers = 64;
    p.LogFileMode = EVENT_TRACE_REAL_TIME_MODE | EVENT_TRACE_SYSTEM_LOGGER_MODE;
    p.FlushTimer = 1;
    p.EnableFlags = EVENT_TRACE_FLAG_DISK_IO;
    p.LoggerNameOffset = std::mem::size_of::<EVENT_TRACE_PROPERTIES>() as u32;
    b
}

/// Begins to listen. Says why not, if it cannot.
pub fn listen() -> Result<(), u32> {
    hush();
    ALL.lock().unwrap_or_else(|e| e.into_inner()).clear();
    unsafe {
        let mut session = std::mem::zeroed();
        let r = StartTraceW(&mut session, wide(NAME).as_ptr(), properties().as_mut_ptr().cast());
        if r != 0 {
            return Err(r);
        }
        std::thread::Builder::new()
            .name("disk".into())
            .spawn(|| {
                let mut name = wide(NAME);
                let mut l: EVENT_TRACE_LOGFILEW = std::mem::zeroed();
                l.LoggerName = name.as_mut_ptr();
                l.Anonymous1.ProcessTraceMode = PROCESS_TRACE_MODE_REAL_TIME | PROCESS_TRACE_MODE_EVENT_RECORD | PROCESS_TRACE_MODE_RAW_TIMESTAMP;
                l.Anonymous2.EventRecordCallback = Some(event);
                let h = OpenTraceW(&mut l);
                ProcessTrace(&h, 1, std::ptr::null(), std::ptr::null()); // until the recording is stopped
                CloseTrace(h);
            })
            .map_err(|_| 0u32)?;
    }
    Ok(())
}
/// Stops listening; also what was left over from before.
pub fn hush() {
    unsafe { ControlTraceW(std::mem::zeroed(), wide(NAME).as_ptr(), properties().as_mut_ptr().cast(), EVENT_TRACE_CONTROL_STOP) };
}
pub fn requests() -> Vec<Request> {
    ALL.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// What was under way between two moments: share of the bytes and of the requests by program, and MB and requests a second.
pub type Load = (Vec<(String, f64, f64)>, (f64, f64));
pub fn load(all: &[Request], from: i64, to: i64, who: impl Fn(u32, i64) -> String) -> Load {
    let mut by: HashMap<String, (f64, f64)> = HashMap::new();
    for r in all.iter().filter(|r| r.to > from && r.from < to) {
        // Of a request that hangs out over the edge only the part inside counts.
        let part = (r.to.min(to) - r.from.max(from)) as f64 / (r.to - r.from).max(1) as f64;
        let x = by.entry(who(r.tid, r.to)).or_default();
        (x.0, x.1) = (x.0 + f64::from(r.bytes) * part.min(1.0), x.1 + 1.0);
    }
    let sum = by.values().fold((0.0, 0.0), |a, x| (a.0 + x.0, a.1 + x.1));
    let seconds = ms(to - from).max(1.0) / 1000.0;
    let mut v: Vec<_> = by.into_iter().map(|(n, x)| (n, x.0 / sum.0.max(1.0), x.1 / sum.1.max(1.0))).collect();
    v.sort_by(|a, b| (b.1 + b.2).total_cmp(&(a.1 + a.2)));
    v.truncate(6);
    (v, (sum.0 / 1048576.0 / seconds, sum.1 / seconds))
}
