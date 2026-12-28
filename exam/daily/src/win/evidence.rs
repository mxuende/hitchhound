//! What an independent observer can say about a silent window, without the program under test:
//! * the watcher: asks the window in front all the time, from a thread nobody can hold up;
//! * the sampler: Windows' own table of all threads ten times a second while a window is silent (did the frozen thread run,
//!   want to run, or wait? who used the processors?) and Windows' own wait chains (who has what it waits for?).
use super::sys::*;
use super::view::{BUSY, CLASS, LAST};
use crate::judge::Evidence;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicIsize, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use windows_sys::Wdk::System::SystemInformation::NtQuerySystemInformation;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::System::Diagnostics::Debug::*;
use windows_sys::Win32::System::Threading::*;
use windows_sys::Win32::System::WindowsProgramming::{QueryProcessCycleTime, QueryThreadCycleTime};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

#[derive(Clone, Debug)]
pub struct Gap {
    pub w: Window,
    pub from: i64,
    /// The key of its evidence.
    asked: i64,
    pub to: i64,
    /// Since when nobody had touched mouse or keyboard when the silence began.
    pub input_ago_ms: u32,
    pub name: String,
    /// Age of the program when the silence began.
    pub age_ms: u64,
    /// Counted by the processor for exactly this silence: the frozen thread and its program, in processors.
    pub counted: Option<(f64, f64)>,
    pub evidence: Evidence,
}

struct Shared {
    /// Since when the current question is open, 0 = none; and who was asked.
    open: AtomicI64,
    asked: AtomicIsize,
    gaps: Mutex<Vec<Gap>>,
    seen: Mutex<HashMap<i64, Evidence>>,
    /// The watcher itself was not woken in time: from, to.
    late: Mutex<Vec<(i64, i64)>>,
    /// Which programs were there from when to when.
    alive: Mutex<HashMap<String, Vec<(i64, i64)>>>,
    /// Who was in front since when.
    fronts: Mutex<Vec<(i64, String)>>,
    /// The memory, 20 times a second, so that no silence is without it.
    rooms: Mutex<Vec<(i64, Room)>>,
    stop: AtomicBool,
}
pub struct Watch(Arc<Shared>);
pub struct Seen {
    pub gaps: Vec<Gap>,
    pub late: Vec<(i64, i64)>,
    pub alive: HashMap<String, Vec<(i64, i64)>>,
    pub fronts: Vec<(i64, String)>,
}

impl Watch {
    pub fn new() -> Watch {
        let s = Arc::new(Shared { open: 0.into(), asked: 0.into(), gaps: Mutex::new(vec![]), seen: Mutex::new(HashMap::new()), late: Mutex::new(vec![]), alive: Mutex::default(), fronts: Mutex::default(), rooms: Mutex::default(), stop: false.into() });
        let t = s.clone();
        std::thread::Builder::new().name("watcher".into()).spawn(move || watcher(&t)).expect("a thread");
        let t = s.clone();
        std::thread::Builder::new().name("sampler".into()).spawn(move || sampler(&t)).expect("a thread");
        let t = s.clone();
        std::thread::Builder::new().name("asker".into()).spawn(move || asker(&t)).expect("a thread");
        Watch(s)
    }
    /// Milliseconds the window in front has been silent now.
    pub fn silent(&self) -> f64 {
        match self.0.open.load(Relaxed) {
            0 => 0.0,
            t => ms(qpc() - t),
        }
    }
    pub fn stop(&self) -> Seen {
        self.0.stop.store(true, Relaxed);
        sleep(700);
        let mut g = self.0.gaps.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let seen = self.0.seen.lock().unwrap_or_else(|e| e.into_inner());
        let rooms = self.0.rooms.lock().unwrap_or_else(|e| e.into_inner());
        for x in &mut g {
            if let Some(e) = seen.get(&x.asked) {
                x.evidence = e.clone();
            }
            if let Some((thread, program)) = x.counted {
                x.evidence.count(thread, program);
            }
            // The worst moment from just before to just after.
            let near = rooms.iter().filter(|r| r.0 > x.from - freq() / 5 && r.0 < x.to + freq() / 5).map(|r| r.1);
            if let Some(r) = near.reduce(|a, b| Room { free_mb: a.free_mb.min(b.free_mb), free: a.free.min(b.free), promised: a.promised.max(b.promised), ..b }) {
                let e = &mut x.evidence;
                e.memory = Some(e.memory.map_or((r.free, r.promised), |m| (m.0.min(r.free), m.1.max(r.promised))));
                if !e.text.contains("memory") {
                    e.text = format!("{}only the memory was looked at: {:.0} MB free ({:.0}%), {:.0}% promised", e.text, r.free_mb, r.free * 100.0, r.promised * 100.0);
                }
            }
        }
        Seen { gaps: g, late: self.0.late.lock().unwrap_or_else(|e| e.into_inner()).clone(), alive: std::mem::take(&mut *self.0.alive.lock().unwrap_or_else(|e| e.into_inner())), fronts: std::mem::take(&mut *self.0.fronts.lock().unwrap_or_else(|e| e.into_inner())) }
    }
}

fn watcher(s: &Shared) {
    unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_TIME_CRITICAL) };
    let (busy, last_from, last_to) = (wide(BUSY), wide(LAST[0]), wide(LAST[1]));
    let mut last = qpc();
    let mut before = 0;
    let mut meter = Meter::default();
    while !s.stop.load(Relaxed) {
        sleep(20);
        let now = qpc();
        if ms(now - last) > 150.0 {
            s.late.lock().unwrap_or_else(|e| e.into_inner()).push((last, now));
        }
        let w = front();
        if w.tid == 0 {
            last = qpc();
            continue;
        }
        if w.hwnd != before {
            before = w.hwnd;
            s.fronts.lock().unwrap_or_else(|e| e.into_inner()).push((now, name_of(w.pid)));
        }
        let ago = input_ago();
        let h = w.hwnd as HWND;
        // Our own small program says itself that it is busy: no need to wake it with a question. Any other has to be asked.
        let says = unsafe { GetPropW(h, busy.as_ptr()) } as i64;
        let mut from = if says != 0 { says } else { qpc() };
        s.asked.store(w.hwnd, Relaxed);
        s.open.store(from, Relaxed);
        meter.of(w.tid, w.pid);
        let count = meter.read();
        let to = if says != 0 {
            while unsafe { GetPropW(h, busy.as_ptr()) } as i64 == says && !s.stop.load(Relaxed) {
                sleep(5);
            }
            let end = unsafe { [&last_from, &last_to].map(|n| GetPropW(h, n.as_ptr()) as i64) };
            if end[0] == says { end[1] } else { qpc() } // or it was ended in the middle of its work
        } else {
            let mut r = 0;
            unsafe { SendMessageTimeoutW(h, WM_NULL, 0, 0, SMTO_NORMAL, 90_000, &mut r) };
            qpc()
        };
        // A window that says itself that it is busy may have begun before we came: the count must cover nearly all of it.
        let counted = count.zip(meter.read()).filter(|(a, _)| ms(to - a.at) >= 0.8 * ms(to - from)).and_then(|(a, b)| a.until(&b));
        let asked = from;
        if says == 0 && ms(to - from) >= 100.0 && class_of(h) == CLASS {
            from = from.min(unsafe { GetPropW(h, last_from.as_ptr()) } as i64).max(from - freq() / 10);
        }
        s.open.store(0, Relaxed);
        last = qpc();
        if ms(to - from) >= 100.0 {
            let mut all = s.gaps.lock().unwrap_or_else(|e| e.into_inner());
            all.push(Gap { w, from, asked, to, input_ago_ms: ago, name: name_of(w.pid), age_ms: age_of(w.pid).saturating_sub(ms(qpc() - from) as u64), counted, evidence: Evidence::default() });
        }
    }
}

// ---- counted by the processor ----

/// The processor's own cycle counters of one thread and its program. Exact, where the usual processor time moves in steps of 16 ms.
#[derive(Default)]
pub struct Meter {
    who: (u32, u32),
    handles: [isize; 2],
}
pub struct Count {
    at: i64,
    clock: u64,
    thread: u64,
    program: u64,
}
impl Count {
    /// Shares of the time between two counts, in processors.
    pub fn until(&self, b: &Count) -> Option<(f64, f64)> {
        let all = b.clock.checked_sub(self.clock).filter(|c| *c > 0)? as f64;
        Some((b.thread.checked_sub(self.thread)? as f64 / all, b.program.checked_sub(self.program)? as f64 / all))
    }
}
impl Meter {
    pub fn of(&mut self, tid: u32, pid: u32) {
        if self.who == (tid, pid) {
            return;
        }
        self.close();
        self.who = (tid, pid);
        self.handles = unsafe { [OpenThread(THREAD_QUERY_LIMITED_INFORMATION, 0, tid) as isize, OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) as isize] };
    }
    pub fn read(&self) -> Option<Count> {
        let (mut thread, mut program) = (0, 0);
        let good = unsafe { QueryThreadCycleTime(self.handles[0] as HANDLE, &mut thread) != 0 && QueryProcessCycleTime(self.handles[1] as HANDLE, &mut program) != 0 };
        good.then(|| Count { at: qpc(), clock: unsafe { std::arch::x86_64::_rdtsc() }, thread, program })
    }
    fn close(&mut self) {
        for h in std::mem::take(&mut self.handles) {
            if h != 0 {
                unsafe { CloseHandle(h as HANDLE) };
            }
        }
    }
}
impl Drop for Meter {
    fn drop(&mut self) {
        self.close();
    }
}

/// Do the two counters say what is known? A thread that computes, one that sleeps, one that does both; and 48 MB written to
/// the disk by ourselves.
pub fn counters_are_right() -> bool {
    let mut good = true;
    for (name, busy, idle, low, high) in [("computes", 400, 0, 0.8, 1.01), ("sleeps", 0, 400, -0.01, 0.02), ("does both", 20, 20, 0.3, 0.7)] {
        let (tell, told) = std::sync::mpsc::channel();
        let end = Arc::new(AtomicBool::new(false));
        let e = end.clone();
        let t = std::thread::spawn(move || {
            let _ = tell.send(unsafe { GetCurrentThreadId() });
            while !e.load(Relaxed) {
                let from = qpc();
                while ms(qpc() - from) < f64::from(busy) && !e.load(Relaxed) {}
                sleep(idle);
            }
        });
        let mut m = Meter::default();
        m.of(told.recv().unwrap_or(0), std::process::id());
        sleep(50);
        let a = m.read();
        sleep(500);
        let share = a.zip(m.read()).and_then(|(a, b)| a.until(&b));
        end.store(true, Relaxed);
        let _ = t.join();
        println!("counters: a thread that {name}: {share:.3?}");
        good &= share.is_some_and(|s| s.0 >= low && s.0 <= high && s.1 >= s.0 - 0.02);
    }
    for way in ["as it is", "after diskperf -y"] {
        if way != "as it is" {
            println!("counters: {}", ps("diskperf -y"));
        }
        for direct in [false, true] {
            println!("counters: 48 MB written {}, {way}: Windows counted {:.1?} (MB, requests) for us", if direct { "past the cache" } else { "and flushed" }, written(48, direct));
        }
    }
    let mut buffer = vec![0u64; 262_144];
    println!("counters: behind our threads: {}", what_moves(&mut buffer));
    good
}
/// How much Windows counts for us when we write so many MB.
fn written(mb: usize, direct: bool) -> Option<(f64, i64)> {
    use std::os::windows::fs::OpenOptionsExt;
    let mut buffer = vec![0u64; 262_144];
    let me = std::process::id();
    let a = table(&mut buffer, 0)?.disk.get(&me).copied()?;
    let file = std::env::temp_dir().join("daily-counters.bin");
    let data = vec![0x0707_0707_0707_0707u64; (1 << 20) / 8 + 512];
    let skip = (4096 - data.as_ptr() as usize % 4096) % 4096; // past the cache only whole pages at whole addresses are written
    let bytes = unsafe { std::slice::from_raw_parts(data.as_ptr().cast::<u8>().add(skip), 1 << 20) };
    let mut o = std::fs::OpenOptions::new();
    o.write(true).create(true).truncate(true);
    if direct {
        o.custom_flags(windows_sys::Win32::Storage::FileSystem::FILE_FLAG_NO_BUFFERING);
    }
    let done = o.open(&file).and_then(|mut f| (0..mb).try_for_each(|_| std::io::Write::write_all(&mut f, bytes)).and_then(|()| f.sync_all()));
    let b = table(&mut buffer, 0).and_then(|t| t.disk.get(&me).copied());
    let _ = std::fs::remove_file(&file);
    done.ok()?;
    b.map(|b| ((b.0 - a.0) as f64 / 1048576.0, b.1 - a.1))
}
/// Our own raw part of the full table: number of threads and everything behind them.
fn behind(buffer: &mut Vec<u64>) -> Option<(usize, Vec<u8>)> {
    table(buffer, 0)?;
    let bytes: &[u8] = unsafe { std::slice::from_raw_parts(buffer.as_ptr().cast(), buffer.len() * 8) };
    let u32_at = |at: usize| bytes.get(at..at + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize);
    let mut p = 0;
    loop {
        let (next, threads) = (u32_at(p)?, u32_at(p + 4)?);
        if u32_at(p + 0x50)? == std::process::id() as usize {
            let from = p + 0x100 + threads * 0x50;
            return Some((threads, bytes.get(from..if next == 0 { from + threads * 0x40 + 0x180 } else { p + next })?.to_vec()));
        }
        if next == 0 {
            return None;
        }
        p += next;
    }
}
/// Which of these numbers move when we write 48 MB?
fn what_moves(buffer: &mut Vec<u64>) -> String {
    let (Some(a), _, Some(b)) = (behind(buffer), written(48, true), behind(buffer)) else { return "we are not in the table".into() };
    let at = |v: &[u8], i: usize| v.get(i..i + 8).map_or(0, |b| u64::from_le_bytes(b.try_into().unwrap_or_default()));
    let n = a.1.len().min(b.1.len()) / 8;
    let moved: Vec<String> = (0..n).filter(|i| at(&a.1, i * 8) != at(&b.1, i * 8)).map(|i| format!("+{:#x}: {:x} -> {:x}", i * 8, at(&a.1, i * 8), at(&b.1, i * 8))).collect();
    let tail: Vec<String> = (n.saturating_sub(48)..n).map(|i| format!("{:x}", at(&b.1, i * 8))).collect();
    format!("{} then {} threads, {} then {} bytes; moved: {}; the last: {}", a.0, b.0, a.1.len(), b.1.len(), moved.join(", "), tail.join(" "))
}

// ---- the table of all threads ------------------------------------------------------------

#[derive(Default)]
struct Table {
    at: i64,
    /// pid -> name, processor time in 100 ns, bytes read and written.
    programs: HashMap<u32, (String, i64, i64)>,
    /// pid -> bytes and requests that really went to a disk. Empty when Windows does not tell.
    disk: HashMap<u32, (i64, i64)>,
    /// The thread we ask for: processor time in 100 ns, state, reason of the wait.
    thread: Option<(i64, u32, u32)>,
    room: Option<Room>,
}

/// Free memory in MB, promised memory as a share of the limit, pages fetched from the disk since the start.
#[derive(Clone, Copy, Default)]
struct Room {
    free_mb: f64,
    free: f64,
    promised: f64,
    fetched: u32,
}
fn room() -> Option<Room> {
    let mut b = [0u32; 128];
    let mut need = 0;
    let pages = {
        static ALL: std::sync::OnceLock<f64> = std::sync::OnceLock::new();
        *ALL.get_or_init(|| unsafe {
            let mut m: windows_sys::Win32::System::SystemInformation::MEMORYSTATUSEX = std::mem::zeroed();
            m.dwLength = std::mem::size_of_val(&m) as u32;
            windows_sys::Win32::System::SystemInformation::GlobalMemoryStatusEx(&mut m);
            m.ullTotalPhys as f64 / 4096.0
        })
    };
    // The memory taken away to make this computer small does not count as its memory: free pages say enough.
    if unsafe { NtQuerySystemInformation(2, b.as_mut_ptr().cast(), 512, &mut need) } < 0 {
        return None;
    }
    Some(Room { free_mb: f64::from(b[11]) / 256.0, free: f64::from(b[11]) / pages.max(1.0), promised: f64::from(b[12]) / f64::from(b[13].max(1)), fetched: b[20] })
}

fn fetched(t: &Table) -> u32 {
    t.room.map_or(0, |r| r.fetched)
}

/// Windows' full table (148) has the disk counters of every program; only an administrator gets it. Else the plain one (5).
static FULL: AtomicBool = AtomicBool::new(true);

fn table(buffer: &mut Vec<u64>, tid: u32) -> Option<Table> {
    let mut need = 0;
    for _ in 0..5 {
        let r = unsafe { NtQuerySystemInformation(if FULL.load(Relaxed) { 148 } else { 5 }, buffer.as_mut_ptr().cast(), (buffer.len() * 8) as u32, &mut need) };
        if r == 0 {
            break;
        }
        if r != STATUS_INFO_LENGTH_MISMATCH {
            FULL.store(false, Relaxed);
        }
        buffer.resize(buffer.len().max(need as usize / 8 + 32_768), 0);
    }
    let full = FULL.load(Relaxed);
    let size = if full { 0x88 } else { 0x50 }; // of one thread
    let bytes: &[u8] = unsafe { std::slice::from_raw_parts(buffer.as_ptr().cast(), buffer.len() * 8) };
    let u32_at = |at: usize| bytes.get(at..at + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]));
    let i64_at = |at: usize| bytes.get(at..at + 8).map(|b| i64::from_le_bytes([b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7]]));
    let base = bytes.as_ptr() as usize;
    let mut t = Table { at: qpc(), room: room(), ..Table::default() };
    let mut p = 0;
    loop {
        let (next, threads) = (u32_at(p)? as usize, u32_at(p + 4)? as usize);
        let pid = i64_at(p + 0x50)? as u32;
        let (len, name_at) = (u32_at(p + 0x38)? as usize & 0xFFFF, (i64_at(p + 0x40)? as usize).wrapping_sub(base));
        let name = bytes.get(name_at..name_at.wrapping_add(len)).map(|b| String::from_utf16_lossy(&b.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect::<Vec<_>>())).unwrap_or_default();
        // The full table gives the whole path, the plain one the file name.
        let name = name.rsplit('\\').next().unwrap_or_default().to_lowercase();
        t.programs.insert(pid, (name, i64_at(p + 0x28)? + i64_at(p + 0x30)?, i64_at(p + 0xE8)? + i64_at(p + 0xF0)?));
        for i in 0..threads {
            let q = p + 0x100 + i * size;
            if i64_at(q + 0x30)? as u32 == tid {
                t.thread = Some((i64_at(q)? + i64_at(q + 8)?, u32_at(q + 0x44)?, u32_at(q + 0x48)?));
            }
        }
        if full {
            // Behind the threads: bytes read, bytes written, reads, writes, flushes.
            let q = p + 0x100 + threads * size;
            t.disk.insert(pid, (i64_at(q)? + i64_at(q + 8)?, i64_at(q + 16)? + i64_at(q + 24)?));
        }
        if next == 0 {
            return Some(t);
        }
        p += next;
    }
}

const REASONS: &[&str] = &[
    "executive", "free page", "page in", "pool", "sleep", "suspended", "user request", "executive", "free page", "page in", "pool", "sleep", "suspended", "user request", "event pair", "queue",
    "lpc receive", "lpc reply", "virtual memory", "page out", "rendezvous", "keyed event", "terminated", "process swap", "cpu rate", "callout stack", "kernel", "resource", "push lock", "mutex", "quantum end",
    "dispatch", "preempted", "yield", "fast mutex", "guarded mutex", "rundown", "alert by thread", "deferred preempt", "physical fault", "io ring",
];

/// Other programs, COM, critical sections, network.
const EVERYTHING: u32 = 15;

/// Windows' own answer to "who has what this thread waits for": text, and the program at the end.
/// Windows' wait chains. Two things are odd about them. Closing the first sessions of a program crashes inside advapi32.dll most
/// of the time (16 of 20 new programs, run 52207252485; it cost 25 of 28 people), so a session is never closed: it ends with the
/// program. And some sessions answer nothing but "wrong parameter" (a whole day, run 52237646827), so each has to show first that it
/// can answer about our own thread, and again whenever it fails.
pub struct Chains(std::cell::Cell<*const core::ffi::c_void>);
static ONE_BY_ONE: Mutex<()> = Mutex::new(());
impl Chains {
    pub fn open() -> Chains {
        let _one = ONE_BY_ONE.lock().unwrap_or_else(|e| e.into_inner());
        for i in 0..50 {
            let c = Chains(std::cell::Cell::new(unsafe { OpenThreadWaitChainSession(0, None) }));
            if c.works() {
                if i > 0 {
                    println!("  # wait chains: session {} is the first that answers", i + 1);
                }
                return c;
            }
            sleep(20);
        }
        println!("  # no wait chains on this computer: error {}", unsafe { GetLastError() });
        Chains(std::cell::Cell::new(std::ptr::null()))
    }
    pub fn works(&self) -> bool {
        !self.0.get().is_null() && !wait_chain(self.0.get(), unsafe { GetCurrentThreadId() }).0.starts_with("no chain")
    }
    pub fn of(&self, tid: u32) -> (String, Option<String>) {
        if self.0.get().is_null() {
            return ("no wait chains on this computer".into(), None);
        }
        let c = wait_chain(self.0.get(), tid);
        if c.0.starts_with("no chain") && !self.works() {
            self.0.set(Chains::open().0.get());
            return if self.0.get().is_null() { c } else { wait_chain(self.0.get(), tid) };
        }
        c
    }
    /// Only to show that it crashes.
    pub fn close(self) {
        unsafe { CloseThreadWaitChainSession(self.0.get()) };
    }
    pub fn first() -> Chains {
        Chains(std::cell::Cell::new(unsafe { OpenThreadWaitChainSession(0, None) }))
    }
}

fn wait_chain(session: *const core::ffi::c_void, tid: u32) -> (String, Option<String>) {
    let mut n = WCT_MAX_NODE_COUNT;
    let mut nodes: [WAITCHAIN_NODE_INFO; WCT_MAX_NODE_COUNT as usize] = unsafe { std::mem::zeroed() };
    let mut cycle = 0;
    let ok = unsafe { GetThreadWaitChain(session, 0, EVERYTHING, tid, &mut n, nodes.as_mut_ptr(), &mut cycle) };
    if ok == 0 {
        return (format!("no chain ({})", unsafe { GetLastError() }), None);
    }
    let mut words = vec![];
    let mut end = None;
    for x in nodes.iter().take(n as usize) {
        if x.ObjectType == WctThreadType {
            let t = unsafe { x.Anonymous.ThreadObject };
            let name = if t.ProcessId == 0 { "?".into() } else { name_of(t.ProcessId) };
            words.push(format!("{name}:{}{}", t.ThreadId, if x.ObjectStatus == WctStatusBlocked { "" } else { " runs" }));
            end = (t.ProcessId != 0).then_some(name);
        } else if matches!(x.ObjectType, 11 | 12) {
            words.push(["socket", "smb"][x.ObjectType as usize - 11].into());
            end = Some("network".into());
        } else {
            let kind = ["", "critical section", "sendmessage", "mutex", "alpc", "com", "thread wait", "process wait", "thread", "com activation", "unknown", "socket", "smb"].get(x.ObjectType as usize).copied().unwrap_or("?");
            words.push(kind.to_string());
        }
    }
    (words.join(" > "), if words.len() > 1 { end } else { None })
}

/// Notes who is there. Somebody seen twice within three seconds was there all the time between.
fn register(s: &Shared, t: &Table) {
    let mut all = s.alive.lock().unwrap_or_else(|e| e.into_inner());
    for (name, _, _) in t.programs.values() {
        match all.get_mut(name) {
            Some(v) => match v.last_mut() {
                Some(l) if ms(t.at - l.1) < 3_000.0 => l.1 = t.at,
                _ => v.push((t.at, t.at)),
            },
            None => drop(all.insert(name.clone(), vec![(t.at, t.at)])),
        }
    }
}

/// A window that has itself asked a window of another program goes on answering questions while it waits, but it does nothing
/// else: no key, no click, no picture. Our own question does not find that, Windows' wait chain does.
fn asker(s: &Shared) {
    unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_TIME_CRITICAL) };
    let chains = Chains::open();
    let mut since: Option<(i64, Window, String, Option<String>)> = None;
    while !s.stop.load(Relaxed) {
        sleep(50);
        if let Some(r) = room() {
            s.rooms.lock().unwrap_or_else(|e| e.into_inner()).push((qpc(), r));
        }
        let w = front();
        let c = if w.tid == 0 || s.open.load(Relaxed) != 0 { Default::default() } else { chains.of(w.tid) };
        let waits = c.0.split(" > ").nth(1) == Some("sendmessage") && !c.0.contains("daily.exe");
        match &since {
            Some(x) if waits && x.1.hwnd == w.hwnd => continue,
            Some(x) => {
                let (to, x) = (qpc(), x.clone());
                let mut all = s.gaps.lock().unwrap_or_else(|e| e.into_inner());
                if ms(to - x.0) >= 150.0 && !all.iter().any(|g| g.w.pid == x.1.pid && g.from < to && g.to > x.0) {
                    let e = Evidence { waited: 1.0, blocker: x.3, text: format!("it had asked another window and waited; chain {}", x.2), ..Evidence::default() };
                    all.push(Gap { w: x.1, from: x.0, asked: 0, to, input_ago_ms: input_ago(), name: name_of(x.1.pid), age_ms: age_of(x.1.pid).saturating_sub(ms(to - x.0) as u64), counted: None, evidence: e });
                }
                since = None;
            }
            None => {}
        }
        if waits {
            since = Some((qpc(), w, c.0, c.1));
        }
    }
}

fn sampler(s: &Shared) {
    unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_TIME_CRITICAL) };
    let chains = Chains::open();
    let mut buffer = vec![0u64; 262_144];
    let mut before = table(&mut buffer, 0);
    let mut quiet = 0;
    while !s.stop.load(Relaxed) {
        sleep(50);
        let from = s.open.load(Relaxed);
        if from == 0 || ms(qpc() - from) < 90.0 {
            quiet += 1;
            if quiet % 12 == 0 {
                before = table(&mut buffer, owner(s.asked.load(Relaxed) as HWND).tid);
                before.iter().for_each(|t| register(s, t));
            }
            continue;
        }
        // Silent for 90 ms: look every 100 ms, later every 500 ms, until it answers.
        let w = owner(s.asked.load(Relaxed) as HWND);
        let (mut samples, mut chain, mut states): (Vec<Table>, (String, Option<String>), HashMap<String, usize>) = (vec![], Default::default(), HashMap::new());
        while s.open.load(Relaxed) == from {
            if let Some(t) = table(&mut buffer, w.tid) {
                register(s, &t);
                if let Some((_, state, reason)) = t.thread {
                    let word = match state {
                        2 => "running",
                        1 | 3 | 7 => "ready",
                        _ => REASONS.get(reason as usize).copied().unwrap_or("wait"),
                    };
                    *states.entry(word.into()).or_default() += 1;
                }
                samples.push(t);
                if samples.len() > 2 {
                    samples.remove(1); // the first and the newest are enough
                }
            }
            if chain.1.is_none() {
                let c = chains.of(w.tid);
                if c.1.is_some() || chain.0.is_empty() {
                    chain = c;
                }
            }
            sleep(if ms(qpc() - from) < 2_000.0 { 90 } else { 480 });
            if s.stop.load(Relaxed) {
                break;
            }
        }
        let Some(after) = table(&mut buffer, w.tid) else { continue };
        // The last table before the silence is at most 0.6 s older than its beginning.
        let first = before.as_ref().filter(|b| b.at <= from && b.thread.is_some() && b.programs.contains_key(&w.pid)).or(samples.first());
        let low = samples.iter().chain([&after]).filter_map(|t| t.room).min_by(|a, b| a.free.total_cmp(&b.free));
        let mut e = Evidence { blocker: chain.1.clone(), memory: low.map(|l| (l.free, l.promised)), ..Evidence::default() };
        if let Some(b) = first {
            let time = ms(after.at - b.at).max(1.0);
            let ran = match (after.thread, b.thread) {
                (Some(a), Some(b)) => (a.0 - b.0) as f64 / 10_000.0,
                _ => 0.0,
            };
            e.ran = (ran / ms(after.at - from).max(1.0)).min(1.0);
            let n = states.values().sum::<usize>().max(1) as f64;
            // Processor time is exact, the rest is divided as the samples saw it.
            let (ready, waited) = (states.get("ready").copied().unwrap_or(0) as f64 / n, states.iter().filter(|(k, _)| !matches!(k.as_str(), "ready" | "running")).map(|x| *x.1).sum::<usize>() as f64 / n);
            let rest = (1.0 - e.ran).max(0.0);
            let both = (ready + waited).max(0.001);
            (e.ready, e.waited) = (rest * ready / both, rest * waited / both);
            let mut busy: HashMap<&str, (f64, i64)> = HashMap::new();
            for (pid, (name, cpu, io)) in &after.programs {
                let old = b.programs.get(pid);
                if *pid != 0 {
                    let x = busy.entry(name).or_default();
                    x.0 += (cpu - old.map_or(0, |o| o.1)) as f64 / 10_000.0;
                    x.1 += io - old.map_or(0, |o| o.2);
                }
            }
            let mut real: HashMap<&str, (f64, f64)> = HashMap::new();
            for (pid, d) in &after.disk {
                let (old, name) = (b.disk.get(pid).copied().unwrap_or_default(), after.programs.get(pid).map_or("", |p| p.0.as_str()));
                let x = real.entry(name).or_default();
                (x.0, x.1) = (x.0 + (d.0 - old.0).max(0) as f64, x.1 + (d.1 - old.1).max(0) as f64);
            }
            let sum = real.values().fold((0.0, 0.0), |a, x| (a.0 + x.0, a.1 + x.1));
            e.disk_rate = (sum.0 / 1048.576 / time, sum.1 * 1000.0 / time);
            // The kernel writes for everybody: under its name it stands as "system".
            e.disk = real.into_iter().filter(|x| x.1.0 + x.1.1 > 0.0).map(|(n, x)| (n.to_string(), x.0 / sum.0.max(1.0), x.1 / sum.1.max(1.0))).collect();
            e.disk.sort_by(|a, b| (b.1 + b.2).total_cmp(&(a.1 + a.2)));
            e.disk.truncate(6);
            let processors = unsafe { GetActiveProcessorCount(0) }.max(1);
            e.full = Some(busy.values().map(|x| x.0).sum::<f64>() / time / f64::from(processors));
            let mut disk: Vec<_> = busy.iter().map(|(n, x)| (n.to_string(), x.1)).collect();
            disk.sort_by_key(|d| -d.1);
            let mut list: Vec<(String, f64)> = busy.into_iter().map(|(n, x)| (n.to_string(), x.0)).filter(|x| x.1 >= 10.0).collect();
            list.sort_by(|a, b| b.1.total_cmp(&a.1));
            list.truncate(6);
            let mut st: Vec<_> = states.iter().collect();
            st.sort_by_key(|x| std::cmp::Reverse(x.1));
            e.text = format!(
                "states {}; over {time:.0} ms: processors {:.0}% in use, cpu {}; files {}; disk {:.0} MB/s {:.0} requests/s {}; memory {:.0} MB free, {:.0}% promised, {} pages fetched; chain {}",
                st.iter().take(3).map(|(k, n)| format!("{k} {n}")).collect::<Vec<_>>().join(" "),
                e.full.unwrap_or(0.0) * 100.0,
                list.iter().take(5).map(|(n, t)| format!("{n} {t:.0}")).collect::<Vec<_>>().join(" "),
                disk.iter().take(3).filter(|d| d.1 > 1 << 20).map(|(n, b)| format!("{n} {} MB", b >> 20)).collect::<Vec<_>>().join(" "),
                e.disk_rate.0, e.disk_rate.1,
                e.disk.iter().take(3).map(|d| format!("{} {:.0}%/{:.0}%", d.0, d.1 * 100.0, d.2 * 100.0)).collect::<Vec<_>>().join(" "),
                low.map_or(-1.0, |l| l.free_mb), low.map_or(-1.0, |l| l.promised * 100.0), fetched(&after).wrapping_sub(fetched(b)), chain.0
            );
            e.own = list.iter().find(|x| x.0 == name_of(w.pid)).map_or(0.0, |x| x.1 / time);
            e.io = states.get("executive").copied().unwrap_or(0) as f64 / n;
            e.busy = list;
        }
        s.seen.lock().unwrap_or_else(|e| e.into_inner()).insert(from, e);
        before = Some(after);
        quiet = 0;
    }
}
