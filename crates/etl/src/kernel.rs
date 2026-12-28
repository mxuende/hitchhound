//! Kernel events -> `Trace`. Payload layouts and how they were checked: docs/ETL.md.
use crate::file::{u32_at, u64_at, Event, File, NO_TID};
use crate::{Driver, Known, Recording};
use lagcam_core::model::{self as m, Kind, Ns, Off, Pid, Process, Str, Thread, Tid, Trace, Waker, Why};
use std::borrow::Cow;
use std::collections::{hash_map::Entry, BTreeMap, HashMap, HashSet};

/// `dev` of a disk request that had not finished when the recording ended: Windows tells
/// the disk and the size only at the end of a request.
pub const DEV_UNKNOWN: u32 = u32::MAX;

pub mod hook {
    pub const HEADER: u16 = 0x0000;
    pub const DISK_READ: u16 = 0x010a;
    pub const DISK_WRITE: u16 = 0x010b;
    pub const DISK_READ_INIT: u16 = 0x010c;
    pub const DISK_WRITE_INIT: u16 = 0x010d;
    pub const DISK_FLUSH: u16 = 0x010e;
    pub const DISK_FLUSH_INIT: u16 = 0x010f;
    pub const HARD_FAULT: u16 = 0x0220;
    pub const PROCESS_START: u16 = 0x0301;
    pub const PROCESS_END: u16 = 0x0302;
    pub const PROCESS_DC_START: u16 = 0x0303;
    pub const PROCESS_DC_END: u16 = 0x0304;
    pub const FILE_NAME: u16 = 0x0400;
    pub const FILE_CREATE: u16 = 0x0420;
    pub const FILE_DELETE: u16 = 0x0423;
    pub const FILE_RUNDOWN: u16 = 0x0424;
    pub const FILE_OPEN: u16 = 0x0440;
    pub const THREAD_START: u16 = 0x0501;
    pub const THREAD_END: u16 = 0x0502;
    pub const THREAD_DC_START: u16 = 0x0503;
    pub const THREAD_DC_END: u16 = 0x0504;
    pub const CSWITCH: u16 = 0x0524;
    pub const READY_THREAD: u16 = 0x0532;
    pub const THREAD_NAME: u16 = 0x0548;
    pub const ISR_MSI: u16 = 0x0f32;
    pub const DPC_THREADED: u16 = 0x0f42;
    pub const ISR: u16 = 0x0f43;
    pub const DPC: u16 = 0x0f44;
    pub const DPC_TIMER: u16 = 0x0f45;
    pub const TIMERS_START: u16 = 0x0f50;
    /// A timer ran out: of a thread's own wait, or an object that somebody waits for.
    pub const TIMER_EXPIRED: u16 = 0x0f51;
    pub const TIMER_SET_THREAD: u16 = 0x0f54;
    pub const TIMER2_EXPIRED: u16 = 0x0f69;
    pub const TCP_RECEIVE: u16 = 0x060b;
    pub const TCP_RECEIVE_6: u16 = 0x061b;
    pub const TCP_CONNECT: u16 = 0x060c;
    pub const TCP_CONNECT_6: u16 = 0x061c;
    pub const UDP_RECEIVE: u16 = 0x080b;
    pub const UDP_RECEIVE_6: u16 = 0x081b;
    pub const IMAGE_UNLOAD: u16 = 0x1402;
    pub const IMAGE_DC_START: u16 = 0x1403;
    pub const IMAGE_DC_END: u16 = 0x1404;
    /// The kernel files this one under processes.
    pub const IMAGE_LOAD: u16 = 0x030a;
    pub const IMAGE_LOAD_OLD: u16 = 0x140a;
}
use hook::*;

/// Does this event become one `model::Event`?
fn counts(h: u16) -> bool {
    matches!(h, DISK_READ..=DISK_FLUSH_INIT | HARD_FAULT | CSWITCH | READY_THREAD | ISR_MSI | DPC_THREADED..=DPC_TIMER)
}

/// The logfile header event (TRACE_LOGFILE_HEADER).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Info {
    pub buffer_size: u32,
    pub windows_build: u32,
    pub cpus: u32,
    pub mode: u32,
    pub buffers_written: u32,
    pub pointer_size: u32,
    pub events_lost: u32,
    pub buffers_lost: u32,
    /// 1 = performance counter, 2 = system time, 3 = processor cycles.
    pub clock: u32,
    /// Ticks of that clock per second.
    pub freq: u64,
}

impl Info {
    pub(crate) fn parse(d: &[u8]) -> Option<Info> {
        let pointer_size = u32_at(d, 44)?;
        // Two pointers, a TIME_ZONE_INFORMATION, padding to 8.
        let rest = if pointer_size == 4 { 240 } else { 248 };
        let clock = u32_at(d, rest + 24)?;
        let freq = match clock {
            2 => 10_000_000,
            3 => u32_at(d, 52)? as u64 * 1_000_000,
            _ => u64_at(d, rest + 8)?,
        };
        Some(Info {
            buffer_size: u32_at(d, 0)?,
            windows_build: u32_at(d, 8)?,
            cpus: u32_at(d, 12)?,
            mode: u32_at(d, 32)?,
            buffers_written: u32_at(d, 36)?,
            pointer_size,
            events_lost: u32_at(d, 48)?,
            buffers_lost: u32_at(d, rest + 28)?,
            clock,
            freq,
        })
    }
}

/// Payload with pointers of either size.
#[derive(Clone, Copy)]
struct Data<'a> {
    b: &'a [u8],
    /// Size of a pointer.
    p: usize,
}

impl<'a> Data<'a> {
    fn u8(&self, at: usize) -> Option<u8> {
        self.b.get(at).copied()
    }
    fn u32(&self, at: usize) -> Option<u32> {
        u32_at(self.b, at)
    }
    fn u64(&self, at: usize) -> Option<u64> {
        u64_at(self.b, at)
    }
    fn ptr(&self, at: usize) -> Option<u64> {
        if self.p == 8 {
            self.u64(at)
        } else {
            self.u32(at).map(u64::from)
        }
    }
    fn rest(&self, at: usize) -> &'a [u8] {
        self.b.get(at..).unwrap_or(&[])
    }
}

/// UTF-16 up to the terminator or the end.
pub(crate) fn wide_text(b: &[u8]) -> String {
    let units = b.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).take_while(|&u| u != 0);
    char::decode_utf16(units).map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER)).collect()
}

fn base_name(path: &str) -> &str {
    path.rsplit(['\\', '/']).next().unwrap_or(path)
}

/// Process events carry only the low byte of every UTF-16 unit of the file name, end it at the
/// first unit whose low byte is zero, and cut it to 14 or 15 characters on some versions.
/// Names of more than 14 characters are whole, in the computer's old code page instead.
/// Could `process`, such a name, mean `file`?
fn same_program(file: &str, process: &str) -> bool {
    let low = |s: &str| s.encode_utf16().map(|u| u as u8).take_while(|&b| b != 0).collect::<Vec<u8>>();
    let (f, p) = (low(file), low(process));
    !file.is_empty() && (file == process || f.len() >= p.len() && f[..p.len()].eq_ignore_ascii_case(&p) && (f.len() == p.len() || p.len() >= 14))
        || in_code_page(file, &p)
}

/// Can `p` be `file` in some code page? English letters are the same in all of them; anything else is one to three bytes,
/// which may also look like letters: a similar one without its accent, a question mark, or the second half of a Chinese character.
fn in_code_page(file: &str, p: &[u8]) -> bool {
    let units: Vec<u16> = file.encode_utf16().collect();
    if file.is_ascii() || !(15..=1024).contains(&units.len()) || !(units.len()..=3 * units.len()).contains(&p.len()) {
        return false;
    }
    // Which beginnings of `p` can stand for the units so far?
    let mut ends = vec![false; p.len() + 1];
    ends[0] = true;
    for u in units {
        let before = std::mem::replace(&mut ends, vec![false; p.len() + 1]);
        for i in (0..p.len()).filter(|i| before[*i]) {
            if u < 0x80 {
                ends[i + 1] |= p[i].eq_ignore_ascii_case(&(u as u8));
            } else {
                (i + 1..=p.len().min(i + 3)).for_each(|j| ends[j] = true);
            }
        }
    }
    ends[p.len()]
}

/// Bytes that cannot be meant as they are go here until we find the real name. The low byte stays.
const GARBLED: u32 = 0xf700;

fn short_name(b: &[u8]) -> String {
    let printable = b.iter().all(|b| (0x20..0x7f).contains(b));
    if printable && (b.starts_with(b"\\") || b.get(1..3) == Some(b":\\")) {
        return b.iter().map(|&b| b as char).collect(); // a path, on old versions
    }
    let plain = |b: u8| (0x20..0x7f).contains(&b) && !b"\\/:*?\"<>|".contains(&b);
    b.iter().map(|&b| if plain(b) { b as char } else { char::from_u32(GARBLED + b as u32).unwrap_or('?') }).collect()
}

fn is_garbled(name: &str) -> bool {
    name.chars().any(|c| (GARBLED..GARBLED + 256).contains(&(c as u32)))
}

/// Of two names for the same program, the one that says more.
fn better(a: String, b: String) -> String {
    let rank = |s: &str| (!is_garbled(s), s.encode_utf16().count(), !s.is_ascii());
    if rank(&b) > rank(&a) { b } else { a }
}

/// What the program at the start of a command line may be, with its path if that is given.
/// Without quotes, a space can also be part of a name. ".exe" need not be written.
fn command_paths(cmd: &str) -> impl Iterator<Item = &str> {
    let cmd = cmd.trim_start();
    let (cmd, quoted) = match cmd.strip_prefix('"') {
        Some(q) => (q.split('"').next().unwrap_or(q), true),
        None => (cmd, false),
    };
    let spaces = cmd.char_indices().filter(|c| c.1.is_whitespace()).map(|c| c.0).take(32);
    spaces.filter(move |_| !quoted).chain([cmd.len()]).filter_map(|end| cmd.get(..end))
}

/// Thread and process numbers need no protection against chosen keys, only speed.
#[derive(Default)]
struct Quick(u64);
impl std::hash::Hasher for Quick {
    fn write(&mut self, b: &[u8]) {
        b.iter().for_each(|b| self.write_u64(*b as u64));
    }
    fn write_u32(&mut self, n: u32) {
        self.write_u64(n as u64);
    }
    fn write_u64(&mut self, n: u64) {
        self.0 = (self.0 ^ n).wrapping_mul(0x9e37_79b9_7f4a_7c15).rotate_left(29);
    }
    fn finish(&self) -> u64 {
        self.0
    }
}
type Map<V> = HashMap<u32, V, std::hash::BuildHasherDefault<Quick>>;

/// `Waker::Driver` while reading: an index into `Builder::routines`, or one of these.
const NET: u32 = u32::MAX;
const DISK: u32 = u32::MAX - 1;

/// A thread that is waiting: index of the switch in `out`, when, and whether the reason
/// ("executive") is one that also stands for the disk.
#[derive(Clone, Copy)]
struct Waiting {
    at: usize,
    since: u64,
    maybe_io: bool,
    /// It goes on with an earlier wait, whose time limit was no real one: index of the wake that ended that.
    /// `None`: a wait of its own. `Some(None)`: a later round of asking again and again.
    goes_on: Option<Option<usize>>,
}

/// A blocking `recv` begins with a wait of at most one tick of the clock (1/64 s). If nothing
/// came, it waits again at once, now for as long as it takes. No thread does much in 0.05 ms.
const TICK_US: u64 = 16_500;
const AT_ONCE_US: u64 = 50;

/// A wake-up from interrupt context whose cause is not known yet.
struct Open {
    ts: u64,
    at: usize,
    /// A timer that was not the thread's own had just run out.
    timer: bool,
    wait: Option<Waiting>,
}

#[derive(Default)]
struct Cpu {
    /// Unknown until the first switch on this processor.
    running: Option<Tid>,
    /// When it came.
    since: u64,
    /// Wakes that happened before it.
    unknown: Vec<usize>,
    /// A routine is recorded when it ends, so after the wakes it caused.
    from_interrupt: Vec<Open>,
    // What happened since the last switch or the end of the last routine:
    /// timers that ran out,
    expired: Vec<u64>,
    /// another timer than those ran out,
    timer: bool,
    /// the last network data, with the process it was for,
    received: Option<(u64, Pid)>,
    /// finished disk requests, with the thread that wanted them,
    finished: Vec<(u64, Tid)>,
    /// wakes that a driver or the system may have done: time, index in `out`, the thread, its wait.
    fresh: Vec<(u64, usize, Tid, Option<Waiting>)>,
}

struct Builder<'a> {
    known_threads: Map<Pid>,
    zero: u64,
    freq: u64,
    out: Vec<m::Event>,
    /// Something was appended with a time in the past.
    unsorted: bool,
    cpus: Vec<Cpu>,
    threads: HashMap<Tid, Thread>,
    processes: HashMap<Pid, Process>,
    strings: Vec<String>,
    interned: HashMap<String, Str>,
    requests: u64,
    /// By IRP: index of the IoStart, its thread.
    open_io: HashMap<u64, (usize, Tid)>,
    waiting: Map<Waiting>,
    last_done: Map<u64>,
    /// Threads whose time limit has just ended a wait; with the wake if that may have been the first slice only.
    limits: Map<Option<usize>>,
    /// Wakes that ended only the first slice of a wait, and the wake that ended the wait.
    slices: Vec<(usize, usize)>,
    /// Whose wait a timer ends: the thread that set it, by the address of the timer.
    timers: HashMap<u64, Tid>,
    files: HashMap<u64, Cow<'a, [u8]>>,
    /// Events that wait for the name of a file that was opened before the recording.
    nameless: HashMap<u64, Vec<usize>>,
    images: BTreeMap<u64, (u64, String)>,
    /// Interrupt routines and whether a timer calls them; `Driver::module` is an index into
    /// this until the end.
    routines: Vec<(u64, bool)>,
    routine_ids: HashMap<(u64, bool), u32>,
    /// Threads whose number was given to a new thread later: until which time and which index
    /// of `out` they had it, and the number they have in the trace instead.
    earlier: HashMap<Tid, Vec<(Ns, usize, Tid)>>,
    earlier_processes: HashMap<Pid, Vec<(Ns, Pid)>>,
    /// When programs were started. The list at the beginning of the recording says 0.
    started: HashMap<Pid, Ns>,
    /// Programs that ended, and nobody got their number since.
    ended: HashSet<Pid>,
    /// Next number for an earlier owner.
    spare: u32,
    /// Switches away from a thread that was not running: something is missing before them.
    broken: u64,
    malformed: u64,
}

/// Windows' own numbers are multiples of four and small, these are neither.
const SPARE: u32 = 0x8000_0001;

impl<'a> Builder<'a> {
    fn ns(&self, ticks: u64) -> Ns {
        crate::to_ns(ticks, self.zero, self.freq)
    }

    fn push(&mut self, t: Ns, kind: Kind) -> usize {
        self.unsorted |= self.out.last().is_some_and(|l| l.t > t);
        self.out.push(m::Event { t, kind });
        self.out.len() - 1
    }

    fn intern(&mut self, s: String) -> Str {
        intern(&mut self.strings, &mut self.interned, s)
    }

    fn event(&mut self, e: &Event<'_>, still: Option<&'a [u8]>) {
        // Most events are none of ours.
        if matches!(e.hook >> 8, 0x01..=0x06 | 0x08 | 0x0f | 0x14) && self.kernel(e, still).is_none() {
            self.malformed += 1;
        }
    }

    /// None = payload too short.
    fn kernel(&mut self, e: &Event<'_>, still: Option<&'a [u8]>) -> Option<()> {
        let d = Data { b: e.data, p: if e.wide { 8 } else { 4 } };
        let p = d.p;
        let header_tid = if e.tid == NO_TID { 0 } else { e.tid };
        match e.hook {
            CSWITCH => {
                let (next, prev) = (d.u32(0)?, d.u32(4)?);
                let (prio, reason, state) = (d.u8(8)? as i8, d.u8(12)?, d.u8(14)?);
                let t = self.ns(e.ts);
                let (mut off, maybe_io) = why(state, reason);
                // Two threads of the system always rest like this, also where there is plenty of memory.
                if off == Off::Wait(Why::NoMemory) && self.pid_of(prev).is_none_or(|p| p == SYSTEM) {
                    off = Off::Wait(Why::Unknown);
                }
                let kind = Kind::Switch { cpu: e.cpu, prev, next, off, next_prio: prio as i16 };
                let at = self.push(t, kind);
                self.waiting.remove(&next);
                if matches!(off, Off::Wait(_)) && prev != 0 {
                    let goes_on = self.limits.remove(&prev).filter(|_| {
                        let since = self.cpus.get(e.cpu as usize).map_or(0, |c| c.since);
                        matches!(off, Off::Wait(Why::Object | Why::Queue | Why::Reply | Why::Window)) && since > 0 && e.ts.saturating_sub(since) <= self.us(AT_ONCE_US)
                    });
                    self.waiting.insert(prev, Waiting { at, since: e.ts, maybe_io, goes_on });
                } else {
                    self.limits.remove(&prev);
                }
                self.no_routine(e.cpu, u64::MAX);
                self.forget(e.cpu);
                let c = self.cpu(e.cpu);
                c.expired.clear();
                c.since = e.ts;
                let broken = c.running.replace(next).is_some_and(|r| r != prev);
                for w in std::mem::take(&mut c.unknown) {
                    self.set_waker(w, waker(prev));
                }
                self.broken += broken as u64;
            }
            READY_THREAD => {
                let (target, flags) = (d.u32(0)?, d.u8(6)?);
                let by = if flags & 1 != 0 { Some(Waker::Interrupt) } else { self.cpu(e.cpu).running.map(waker) };
                let t = self.ns(e.ts);
                let at = self.push(t, Kind::Wake { target, by: by.unwrap_or(Waker::Unknown) });
                let wait = self.waiting.remove(&target);
                if let Some(Some(slice)) = wait.and_then(|w| w.goes_on) {
                    self.slices.push((slice, at));
                }
                // What drivers of the network finish raises the thread by two, what a timer or a disk ends by none and one.
                let answer = d.u8(4)? == 1 && d.u8(5)? == 2;
                self.wake(e, at, target, by, wait, answer);
            }
            TIMERS_START => {
                let c = self.cpu(e.cpu);
                c.expired.clear();
                c.timer = false;
            }
            TIMER_SET_THREAD => {
                let timer = d.ptr(8)?;
                if let Some(tid) = self.cpu(e.cpu).running {
                    self.timers.insert(timer, tid);
                }
            }
            TIMER_EXPIRED => {
                let timer = d.ptr(8)?;
                let own = self.timers.contains_key(&timer);
                let c = self.cpu(e.cpu);
                if own {
                    c.expired.push(timer);
                } else {
                    c.timer = true;
                }
            }
            TIMER2_EXPIRED => self.cpu(e.cpu).timer = true,
            TCP_RECEIVE | TCP_RECEIVE_6 | TCP_CONNECT | TCP_CONNECT_6 | UDP_RECEIVE | UDP_RECEIVE_6 => {
                let pid = d.u32(0)?;
                // What a program of this computer sends to another one is not the network.
                let n = if matches!(e.hook, TCP_RECEIVE_6 | TCP_CONNECT_6 | UDP_RECEIVE_6) { 16 } else { 4 };
                let (from, to) = (d.b.get(8..8 + n)?, d.b.get(8 + n..8 + 2 * n)?);
                if from == to || n == 4 && from[0] == 127 {
                    return Some(());
                }
                let near = self.near();
                let c = self.cpu(e.cpu);
                c.received = Some((e.ts, pid));
                // The network tells it before or after it has woken the thread.
                for (_, at, target, wait) in std::mem::take(&mut c.fresh).into_iter().filter(|f| f.0 + near >= e.ts) {
                    if self.pid_of(target) == Some(pid) && self.set_waker(at, Waker::Driver(NET)) {
                        self.not_sleep(wait);
                    }
                }
            }
            DISK_READ_INIT | DISK_WRITE_INIT | DISK_FLUSH_INIT => {
                let irp = d.ptr(0)?;
                let tid = d.u32(p).unwrap_or(header_tid);
                let i = self.io_start(self.ns(e.ts), tid, e.hook != DISK_READ_INIT);
                self.open_io.insert(irp, (i, tid));
            }
            DISK_READ | DISK_WRITE | DISK_FLUSH => {
                let dev = d.u32(0)?;
                let flush = e.hook == DISK_FLUSH;
                let (bytes, file, irp, took, tid) = if flush {
                    (0, 0, d.ptr(16)?, d.u64(8)?, d.u32(16 + p))
                } else {
                    (d.u32(8)?, d.ptr(24)?, d.ptr(24 + p)?, d.u64(24 + 2 * p)?, d.u32(32 + 2 * p))
                };
                let (i, tid) = self.open_io.remove(&irp).unwrap_or_else(|| {
                    // The start was not recorded; it is known from the response time.
                    let tid = tid.unwrap_or(header_tid);
                    (self.io_start(self.ns(e.ts.saturating_sub(took)), tid, e.hook != DISK_READ), tid)
                });
                let name = self.file(file, i);
                let mut id = 0;
                if let Kind::IoStart { id: n, dev: dv, bytes: b, file: f, .. } = &mut self.out[i].kind {
                    (*dv, *b, *f, id) = (dev, bytes, name, *n);
                }
                self.last_done.insert(tid, e.ts);
                self.cpu(e.cpu).finished.push((e.ts, tid));
                self.push(self.ns(e.ts), Kind::IoDone { id, dev });
            }
            HARD_FAULT => {
                let (from, file, tid) = (d.u64(0)?, d.ptr(16 + p)?, d.u32(16 + 2 * p)?);
                let took = self.ns(e.ts).saturating_sub(self.ns(from));
                let i = self.push(self.ns(e.ts), Kind::HardFault { tid, took, file: None });
                let name = self.file(file, i);
                if let Kind::HardFault { file, .. } = &mut self.out[i].kind {
                    *file = name;
                }
            }
            DPC | DPC_TIMER | DPC_THREADED | ISR | ISR_MSI => {
                let (from, routine) = (d.u64(0)?, d.ptr(8)?);
                let took = self.ns(e.ts).saturating_sub(self.ns(from));
                let next = self.routines.len() as u32;
                let key = (routine, e.hook == DPC_TIMER);
                let module = *self.routine_ids.entry(key).or_insert(next);
                if module == next {
                    self.routines.push(key);
                }
                // Interrupts only queue such routines; it is these that wake threads.
                if !matches!(e.hook, ISR | ISR_MSI) {
                    self.no_routine(e.cpu, from);
                    for w in std::mem::take(&mut self.cpu(e.cpu).from_interrupt) {
                        if self.set_waker(w.at, Waker::Driver(module)) && e.hook != DPC_TIMER {
                            self.not_sleep(w.wait);
                        }
                    }
                    self.forget(e.cpu);
                }
                self.push(self.ns(e.ts), Kind::Driver { cpu: e.cpu, took, module });
            }
            FILE_NAME | FILE_CREATE | FILE_DELETE | FILE_RUNDOWN => {
                let name = d.b.get(p..)?;
                let key = d.ptr(0)?;
                self.name_file(key, e.hook, name, still.map(|s| &s[p..]));
            }
            FILE_OPEN => {
                // IRP, [thread], file object, options, attributes, sharing, [thread], path
                let (object, at) = if e.version >= 3 { (p, 2 * p + 16) } else { (2 * p, 3 * p + 12) };
                let key = d.ptr(object)?;
                self.name_file(key, FILE_CREATE, d.b.get(at..)?, still.and_then(|s| s.get(at..)));
            }
            THREAD_START | THREAD_END | THREAD_DC_START | THREAD_DC_END => {
                let (a, b) = (d.u32(0)?, d.u32(4)?);
                let (pid, tid) = if e.version == 0 { (b, a) } else { (a, b) };
                let name = if e.version >= 3 { wide_text(d.rest(16 + 7 * p)) } else { String::new() };
                if e.hook == THREAD_START {
                    self.new_thread(tid, self.ns(e.ts));
                }
                self.thread(tid, pid, name);
            }
            THREAD_NAME => {
                let (pid, tid) = (d.u32(0)?, d.u32(4)?);
                self.thread(tid, pid, wide_text(d.rest(8)));
            }
            PROCESS_START | PROCESS_END | PROCESS_DC_START | PROCESS_DC_END => {
                let pid = self.process(d, e.version, (e.hook == PROCESS_START).then_some(e.ts))?;
                match e.hook {
                    PROCESS_START => drop((self.started.insert(pid, self.ns(e.ts)), self.ended.remove(&pid))),
                    PROCESS_DC_START => drop(self.started.entry(pid).or_insert(0)),
                    PROCESS_END => drop(self.ended.insert(pid)),
                    _ => {}
                }
            }
            IMAGE_LOAD | IMAGE_LOAD_OLD | IMAGE_DC_START | IMAGE_DC_END | IMAGE_UNLOAD => {
                let base = d.ptr(0)?;
                let (size, pid, name) = match e.version {
                    0 => (d.u32(p)? as u64, 0, p + 4),
                    1 => (d.ptr(p)?, d.u32(2 * p)?, 2 * p + 4),
                    _ => (d.ptr(p)?, d.u32(2 * p)?, 3 * p + 32),
                };
                self.image(base, size, pid, d.b.get(name..)?);
            }
            _ => {}
        }
        Some(())
    }

    fn cpu(&mut self, cpu: u16) -> &mut Cpu {
        let i = cpu as usize;
        if self.cpus.len() <= i {
            self.cpus.resize_with(i + 1, Cpu::default);
        }
        &mut self.cpus[i]
    }

    /// Microseconds in ticks of the clock.
    fn us(&self, us: u64) -> u64 {
        (self.freq as u128 * us as u128 / 1_000_000) as u64
    }

    /// How close two events must be to belong together: 0.1 ms.
    fn near(&self) -> u64 {
        self.freq / 10_000
    }

    fn pid_of(&self, tid: Tid) -> Option<Pid> {
        self.threads.get(&tid).map(|t| t.pid).or_else(|| self.known_threads.get(&tid).copied())
    }

    /// Who ended the wait of `target`? Only what the recording shows counts; without a sign it
    /// stays "from interrupt context".
    fn wake(&mut self, e: &Event<'_>, at: usize, target: Tid, by: Option<Waker>, wait: Option<Waiting>, answer: bool) {
        let near = self.near();
        let from_interrupt = by == Some(Waker::Interrupt);
        // A program's thread that wakes another is always the cause. Threads of the system also
        // deliver what came from the network or the disk.
        let system = matches!(by, Some(Waker::Thread(w)) if self.pid_of(w) == Some(SYSTEM));
        if from_interrupt {
            let own = self.cpus.get(e.cpu as usize).is_some_and(|c| c.expired.iter().any(|t| self.timers.get(t) == Some(&target)));
            if own {
                // Its time limit. What it was waiting for did not come.
                self.set_waker(at, Waker::Timer);
                if let Some(w) = wait {
                    let short = w.goes_on.is_none() && e.ts.saturating_sub(w.since) <= self.us(TICK_US);
                    self.limits.insert(target, short.then_some(at));
                }
                return;
            }
        }
        // The disk: a request of this thread or program was finished here just now.
        let (mut own_request, mut request) = (false, false);
        if let Some(c) = self.cpus.get(e.cpu as usize).filter(|_| from_interrupt || system) {
            for &(t, tid) in c.finished.iter().rev().take_while(|f| f.0 + near >= e.ts) {
                own_request |= tid == target && wait.is_none_or(|w| t >= w.since);
                request |= tid == target || self.pid_of(tid).is_some_and(|p| self.pid_of(target) == Some(p));
            }
        }
        if let Some(w) = wait {
            // Finished on another processor, or by a detour through a thread.
            let recent = self.last_done.get(&target).is_some_and(|&t| t >= w.since && t + near * 10 >= e.ts);
            if own_request || w.maybe_io && recent {
                self.set_off(w.at, Why::Io);
            }
        }
        if request || own_request {
            self.set_waker(at, Waker::Driver(DISK));
            return;
        }
        let pid = self.pid_of(target);
        let c = self.cpu(e.cpu);
        if answer && (from_interrupt || system) {
            if c.received.is_some_and(|(t, p)| t + near >= e.ts && Some(p) == pid) {
                self.set_waker(at, Waker::Driver(NET));
                self.not_sleep(wait);
                return;
            }
            c.fresh.push((e.ts, at, target, wait));
        }
        let c = self.cpu(e.cpu);
        match by {
            None => c.unknown.push(at),
            Some(Waker::Interrupt) => {
                let timer = c.timer;
                c.from_interrupt.push(Open { ts: e.ts, at, timer, wait });
            }
            _ => self.not_sleep(wait),
        }
    }

    /// No routine was running when these threads were woken, or it would have been recorded
    /// before a routine that started later (at `from`) and before the next switch.
    fn no_routine(&mut self, cpu: u16, from: u64) {
        let i = cpu as usize;
        let n = self.cpus.get(i).map_or(0, |c| c.from_interrupt.iter().take_while(|w| w.ts < from).count());
        if n > 0 {
            for w in self.cpus[i].from_interrupt.drain(..n).collect::<Vec<_>>() {
                // The kernel itself ended the wait because a timer object ran out: a sleep.
                if w.timer && self.set_waker(w.at, Waker::Timer) {
                    if let Some(w) = w.wait {
                        self.set_off(w.at, Why::Sleep);
                    }
                }
            }
        }
    }

    /// A switch or the end of a routine: what comes now has nothing to do with what was before.
    fn forget(&mut self, cpu: u16) {
        if let Some(c) = self.cpus.get_mut(cpu as usize) {
            c.timer = false;
            c.received = None;
            c.finished.clear();
            c.fresh.clear();
        }
    }

    /// False if something better is known already.
    fn set_waker(&mut self, i: usize, who: Waker) -> bool {
        match self.out.get_mut(i).map(|e| &mut e.kind) {
            Some(Kind::Wake { by, .. }) if !matches!(by, Waker::Driver(NET | DISK)) => {
                *by = who;
                true
            }
            _ => false,
        }
    }

    fn set_off(&mut self, i: usize, why: Why) {
        if let Some(Kind::Switch { off, .. }) = self.out.get_mut(i).map(|e| &mut e.kind) {
            // Memory that comes back from the disk also ends with a disk request. Who waited for a job, for a reply or for
            // another window until his time was up did not want to sleep.
            let for_others = matches!(off, Off::Wait(Why::Queue | Why::Reply | Why::Window)) && why == Why::Sleep;
            if !matches!(off, Off::Wait(Why::PageIn | Why::NoMemory)) && !for_others {
                *off = Off::Wait(why);
            }
        }
    }

    /// Somebody else ended it, so it was no sleep. The kernel gives the same reason for a sleep
    /// and, for example, for reading from a pipe.
    fn not_sleep(&mut self, wait: Option<Waiting>) {
        if let Some(Kind::Switch { off, .. }) = wait.and_then(|w| self.out.get_mut(w.at)).map(|e| &mut e.kind) {
            if *off == Off::Wait(Why::Sleep) {
                *off = Off::Wait(Why::Object);
            }
        }
    }

    fn io_start(&mut self, t: Ns, tid: Tid, write: bool) -> usize {
        self.requests += 1;
        self.push(t, Kind::IoStart { id: self.requests, tid, dev: DEV_UNKNOWN, bytes: 0, write, file: None })
    }

    /// Name of a file by its key; if it is not known yet, event `i` gets it later.
    fn file(&mut self, key: u64, i: usize) -> Option<Str> {
        if key == 0 {
            return None;
        }
        match self.files.get(&key) {
            Some(name) => {
                let s = wide_text(name);
                Some(self.intern(s))
            }
            None => {
                self.nameless.entry(key).or_default().push(i);
                None
            }
        }
    }

    fn name_file(&mut self, key: u64, hook: u16, name: &[u8], still: Option<&'a [u8]>) {
        match hook {
            // A new file: whatever used this key before was another one.
            FILE_CREATE => drop(self.nameless.remove(&key)),
            // The other three name a file that has been there all along.
            _ => {
                if let Some(events) = self.nameless.remove(&key) {
                    let s = self.intern(wide_text(name));
                    for i in events {
                        if let Kind::IoStart { file, .. } | Kind::HardFault { file, .. } = &mut self.out[i].kind {
                            *file = Some(s);
                        }
                    }
                }
            }
        }
        if hook == FILE_DELETE {
            self.files.remove(&key);
        } else {
            self.files.insert(key, still.map_or_else(|| Cow::Owned(name.to_vec()), Cow::Borrowed));
        }
    }

    fn thread(&mut self, tid: Tid, pid: Pid, name: String) {
        match self.threads.entry(tid) {
            Entry::Occupied(mut o) if o.get().pid == pid => {
                if !name.is_empty() {
                    o.get_mut().name = name;
                }
            }
            Entry::Occupied(mut o) => drop(o.insert(Thread { pid, name })),
            Entry::Vacant(v) => drop(v.insert(Thread { pid, name })),
        }
    }

    fn spare(&mut self) -> u32 {
        self.spare = self.spare.wrapping_add(2).max(SPARE);
        self.spare
    }

    /// A thread was created: whoever had its number until now was somebody else.
    fn new_thread(&mut self, tid: Tid, t: Ns) {
        let other = self.spare();
        if let Some(old) = self.threads.remove(&tid) {
            self.threads.insert(other, old);
        }
        self.earlier.entry(tid).or_default().push((t, self.out.len(), other));
        self.waiting.remove(&tid);
        self.limits.remove(&tid);
        self.last_done.remove(&tid);
    }

    /// The same for processes.
    fn new_process(&mut self, pid: Pid, t: Ns) {
        let other = self.spare();
        self.earlier_processes.entry(pid).or_default().push((t, other));
        if let Some(t) = self.started.remove(&pid) {
            self.started.insert(other, t);
        }
        let Some(old) = self.processes.remove(&pid) else { return };
        self.processes.insert(other, old);
        self.threads.values_mut().filter(|t| t.pid == pid).for_each(|t| t.pid = other);
        self.processes.values_mut().filter(|p| p.parent == pid).for_each(|p| p.parent = other);
    }

    /// Gives the events of earlier owners their own number.
    fn rename(&mut self) {
        // Most threads are not in there; this answers that without a real look.
        let mut some = vec![false; 1 << 14];
        self.earlier.keys().for_each(|t| some[(t / 4) as usize % (1 << 14)] = true);
        let earlier = &self.earlier;
        for (i, e) in self.out.iter_mut().enumerate() {
            let fix = |tid: &mut Tid| {
                if some[(*tid / 4) as usize % (1 << 14)] {
                    if let Some(l) = earlier.get(tid).and_then(|l| l.iter().find(|l| i < l.1)) {
                        *tid = l.2;
                    }
                }
            };
            match &mut e.kind {
                Kind::Switch { prev, next, .. } => {
                    fix(prev);
                    fix(next);
                }
                Kind::Wake { target, by } => {
                    fix(target);
                    if let Waker::Thread(w) = by {
                        fix(w);
                    }
                }
                Kind::IoStart { tid, .. } | Kind::HardFault { tid, .. } => fix(tid),
                Kind::IoDone { .. } | Kind::Driver { .. } => {}
            }
        }
    }

    fn process(&mut self, d: Data<'_>, version: u8, new: Option<u64>) -> Option<Pid> {
        let p = d.p;
        let (pid, parent, sid) = match version {
            0 => (d.ptr(0)? as u32, d.ptr(p)? as u32, 2 * p),
            1 | 2 => (d.u32(p)?, d.u32(p + 4)?, p + 16),
            3 => (d.u32(p)?, d.u32(p + 4)?, 2 * p + 16),
            _ => (d.u32(p)?, d.u32(p + 4)?, 2 * p + 20),
        };
        if let Some(ts) = new {
            self.new_process(pid, self.ns(ts));
        }
        // Owner: two pointers and the owner's id of variable length, or four zero bytes.
        let id = sid + 2 * p;
        let at = match (d.u8(id), d.u8(id + 1), d.u32(sid)?) {
            (Some(1), Some(n @ 0..=15), _) => id + 8 + 4 * n as usize,
            (_, Some(n), 1..) => id + 8 + 4 * n as usize,
            _ => sid + 4,
        };
        let text = d.b.get(at..)?;
        // The command line follows the name. A zero may also be a part of the name.
        let ends = text.iter().enumerate().filter(|c| *c.1 == 0).map(|c| c.0).take(8);
        let mut name = short_name(&text[..ends.clone().next().unwrap_or(text.len())]);
        if pid == 0 && name.is_empty() {
            name = "Idle".into();
        }
        let mut path = None;
        for end in ends.filter(|_| version >= 2) {
            let command = wide_text(text.get(end + 1..).unwrap_or(&[]));
            // An ending must be there or be added: a short name may stop before it, so it proves nothing about it.
            let whole = |c: &str| {
                let ending = c.rsplit_once('.').map_or("", |e| e.1).to_lowercase();
                if ["exe", "com", "scr", "pif", "bat", "cmd"].contains(&ending.as_str()) { c.to_string() } else { format!("{c}.exe") }
            };
            let found = command_paths(&command).map(whole).find(|c| same_program(base_name(c), &name));
            if let Some(c) = found {
                name = better(name, base_name(&c).to_string());
                path = Some(c).filter(|c| c.contains('\\'));
                break;
            }
        }
        if name.contains('\\') {
            path = Some(name.clone());
            name = base_name(&name).to_string();
        }
        let old = self.processes.remove(&pid).filter(|o| same_program(&o.name, &name) || same_program(&name, &o.name));
        let mut p = Process { name, path, parent };
        if let Some(old) = old {
            // The path from the loaded image is better than the one from the command line.
            p.path = old.path.or(p.path);
            p.name = better(p.name, old.name);
        }
        self.processes.insert(pid, p);
        Some(pid)
    }

    fn image(&mut self, base: u64, size: u64, pid: Pid, name: &[u8]) {
        if base >= KERNEL_64 || (pid == 0 && size > 0) {
            let path = wide_text(name);
            self.images.insert(base, (size, base_name(&path).to_string()));
        } else if ends_with_exe(name) {
            let path = wide_text(name);
            let full = base_name(&path).to_string();
            // Loaded before or after we hear of the process itself.
            let p = self.processes.entry(pid).or_insert_with(|| Process { name: full.clone(), path: None, parent: 0 });
            if same_program(&full, &p.name) {
                p.name = full;
                p.path = Some(path);
            }
        }
    }
}

/// The process of the kernel's own threads.
const SYSTEM: Pid = 4;
/// First address of the kernel half on 64-bit Windows.
const KERNEL_64: u64 = 0xffff_8000_0000_0000;

fn ends_with_exe(name: &[u8]) -> bool {
    let len = name.chunks_exact(2).position(|c| c == [0, 0]).unwrap_or(name.len() / 2) * 2;
    len > 8 && name[len - 8..len].iter().step_by(2).zip(b".exe").all(|(a, b)| a.eq_ignore_ascii_case(b))
}

fn waker(running: Tid) -> Waker {
    // The idle thread wakes nobody by itself.
    if running == 0 {
        Waker::Interrupt
    } else {
        Waker::Thread(running)
    }
}

/// Why a thread left the processor: KTHREAD_STATE and KWAIT_REASON. The second value says
/// that it may have been the disk, which only its requests can tell.
fn why(state: u8, reason: u8) -> (Off, bool) {
    let wait = |w| (Off::Wait(w), false);
    match (state, reason) {
        // Terminated
        (4, _) => wait(Why::Exited),
        // Ready, running, standby, deferred ready
        (1..=3 | 7, _) => (Off::Runnable, false),
        // Quantum end, dispatch interrupt, preempted, yield, deferred preempt
        (_, 30..=33 | 38) => (Off::Runnable, false),
        (_, 4 | 11) => wait(Why::Sleep),
        // Page in, page in, physical fault
        (_, 2 | 9 | 39) => wait(Why::PageIn),
        // Terminated
        (_, 22) => wait(Why::Exited),
        // Executive: drivers and the file system wait like this, for a disk or for anything else
        (_, 0 | 7) => (Off::Wait(Why::Object), true),
        // Free page
        (_, 8) => wait(Why::NoMemory),
        // Free page (never seen), pool, suspended, virtual memory, page out, swapped out, processor cap. A program with a
        // hard limit does not wait with that last one: it is ready and gets no processor.
        (_, 1 | 3 | 5 | 10 | 12 | 18 | 19 | 23 | 24) => wait(Why::Unknown),
        // Queue, a message from whoever asks
        (_, 15 | 16) => wait(Why::Queue),
        // The answer to a message
        (_, 17) => wait(Why::Reply),
        // A message of its windows, or the answer of another window
        (_, 13) => wait(Why::Window),
        // Resource, push lock, fast mutex: only threads end these waits
        (_, 27 | 28 | 34) => wait(Why::Lock),
        // User request, event pair, keyed event, mutex, ...
        (_, 6 | 14 | 20 | 21 | 25 | 26 | 29 | 35..=37 | 40..=42) => wait(Why::Object),
        _ => wait(Why::Unknown),
    }
}

fn intern(strings: &mut Vec<String>, map: &mut HashMap<String, Str>, s: String) -> Str {
    let next = strings.len() as Str;
    match map.entry(s) {
        Entry::Occupied(o) => *o.get(),
        Entry::Vacant(v) => {
            strings.push(v.key().clone());
            *v.insert(next)
        }
    }
}

/// Address ranges of drivers, for looking up interrupt routines and what a thread waited in.
#[derive(Clone, Debug, Default)]
pub struct Drivers(Vec<(u64, u64, String)>);

impl Drivers {
    fn new(images: BTreeMap<u64, (u64, String)>, known: &[Driver]) -> Drivers {
        let mut all: BTreeMap<u64, (u64, String)> = known.iter().map(|d| (d.base, (d.size, d.name.clone()))).collect();
        all.extend(images);
        let starts: Vec<u64> = all.keys().copied().collect();
        let list = all.into_iter().enumerate().map(|(i, (base, (size, name)))| {
            let next = starts.get(i + 1).copied().unwrap_or(u64::MAX);
            (base, if size == 0 { next } else { base.saturating_add(size) }, name)
        });
        Drivers(list.collect())
    }

    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.0.iter().map(|d| d.2.as_str())
    }

    /// "" = not known.
    pub fn find(&self, at: u64) -> &str {
        let i = self.0.partition_point(|d| d.0 <= at);
        self.0[..i].last().filter(|d| at < d.1).map_or("", |d| &d.2)
    }
}

/// Buffers that should be there and are not, and the clock value from which on everything is there.
/// Windows numbers buffers when it begins them. A ring that has gone round drops the ones that were
/// finished first, but a quiet processor may still hold an old one. So a gap is no loss until some
/// processor has a finished buffer that was kept: then the recording just begins later.
fn missing(buffers: &[crate::file::Buffer]) -> (u64, u64) {
    let mut all: Vec<(u64, u16, u64)> = buffers.iter().map(|b| (b.number, b.cpu, b.first)).collect();
    all.sort_unstable();
    if all.windows(2).any(|w| w[0].0 == w[1].0) {
        return (0, 0); // several recordings in one file
    }
    // The first buffer describes the recording and always stays.
    let kept = &all[(all.first().is_some_and(|b| b.0 == 0)) as usize..];
    let mut seen = std::collections::HashSet::new();
    let (mut finished, mut n, mut from) = (false, 0u64, 0);
    for (i, b) in kept.iter().enumerate() {
        let gap = b.0 - if i == 0 { 0 } else { kept[i - 1].0 } - 1;
        if gap > 0 && finished {
            n = n.saturating_add(gap);
        } else if gap > 0 {
            from = i + 1;
        }
        finished |= !seen.insert(b.1);
    }
    // After the gap every processor is whole from its first buffer on.
    seen.clear();
    let begins = kept.iter().skip(from.saturating_sub(1)).filter(|b| from > 0 && seen.insert(b.1)).map(|b| b.2);
    (n, begins.max().unwrap_or(0))
}

pub fn is_core(module: &str) -> bool {
    ["ntoskrnl.exe", "ntkrnlmp.exe", "ntkrnlpa.exe", "ntkrpamp.exe", "hal.dll"].iter().any(|k| k.eq_ignore_ascii_case(module))
}

pub fn build(file: &mut File<'_>, known: &Known) -> Recording {
    // The header event is normally the first of the file, but nothing depends on it.
    let mut info: Option<(u64, Info)> = None;
    file.first_header(|e| info = Info::parse(e.data).map(|i| (e.ts, i)));
    let (head_ts, info) = info.unwrap_or_default();
    let times = file.buffers.iter().map(|b| b.first).chain([head_ts]);
    let zero = times.filter(|&t| t > 0).min().unwrap_or(0);
    let freq = if info.freq == 0 { 10_000_000 } else { info.freq };

    let mut b = Builder {
        known_threads: known.threads.iter().copied().collect(),
        zero,
        freq,
        out: Vec::with_capacity(file.count(counts)),
        unsorted: false,
        cpus: vec![],
        threads: HashMap::new(),
        processes: HashMap::new(),
        strings: vec![],
        interned: HashMap::new(),
        requests: 0,
        open_io: HashMap::new(),
        waiting: Map::default(),
        last_done: Map::default(),
        limits: Map::default(),
        slices: vec![],
        timers: HashMap::new(),
        files: known.files.iter().map(|f| (f.0, Cow::Owned(f.1.encode_utf16().flat_map(u16::to_le_bytes).collect()))).collect(),
        nameless: HashMap::new(),
        images: BTreeMap::new(),
        routines: vec![],
        routine_ids: HashMap::new(),
        earlier: HashMap::new(),
        earlier_processes: HashMap::new(),
        started: HashMap::new(),
        ended: HashSet::new(),
        spare: SPARE,
        broken: 0,
        malformed: 0,
    };
    file.each(|e, still| b.event(&e, still));

    // The first slice of a wait ended for the same reason as the wait itself.
    for (slice, end) in std::mem::take(&mut b.slices) {
        if let Some(Kind::Wake { by, .. }) = b.out.get(end).map(|e| e.kind).filter(|k| !matches!(k, Kind::Wake { by: Waker::Timer, .. })) {
            b.set_waker(slice, by);
        }
    }

    // Still waiting at the end: for the disk, if a request of theirs is still open.
    let busy: std::collections::HashSet<Tid> = b.open_io.values().map(|v| v.1).collect();
    for (tid, w) in std::mem::take(&mut b.waiting) {
        if w.maybe_io && busy.contains(&tid) {
            b.set_off(w.at, Why::Io);
        }
    }

    let seen = file.buffers.iter().map(|b| b.cpu as u32 + 1).max().unwrap_or(0);
    let lossy = file.buffers.iter().filter(|b| b.lossy).count() as u64;
    let lost = (info.events_lost as u64 + info.buffers_lost as u64).max(lossy) + file.damaged + b.malformed + b.broken;
    let (gone, whole) = missing(&file.buffers);
    // Without the last buffers no number is missing in between, but Windows writes into the file how many it should have.
    let fewer = (info.buffers_written as u64).saturating_sub(file.found);
    let lost = lost.saturating_add(gone.max(fewer));
    let whole_from = b.ns(whole);

    let drivers = Drivers::new(std::mem::take(&mut b.images), &known.drivers);
    let routines = std::mem::take(&mut b.routines);
    let mut disk = None;
    let modules: Vec<Str> = routines
        .iter()
        .map(|r| intern(&mut b.strings, &mut b.interned, drivers.find(r.0).to_string()))
        .collect();
    for e in &mut b.out {
        match &mut e.kind {
            Kind::Driver { module, .. } => *module = modules[*module as usize],
            Kind::Wake { by, .. } => {
                let Waker::Driver(m) = *by else { continue };
                *by = match m {
                    NET => Waker::Network,
                    DISK => Waker::Driver(*disk.get_or_insert_with(|| intern(&mut b.strings, &mut b.interned, "disk.sys".into()))),
                    _ => match b.strings[modules[m as usize] as usize].as_str() {
                        "" => Waker::Interrupt,
                        // Windows' own core: its timers are timers, the rest could be anything.
                        k if is_core(k) => if routines[m as usize].1 { Waker::Timer } else { Waker::Interrupt },
                        _ => Waker::Driver(modules[m as usize]),
                    },
                };
            }
            _ => {}
        }
    }
    if !b.earlier.is_empty() {
        b.rename();
    }
    if b.unsorted {
        sort(&mut b.out);
    }

    for (tid, pid) in &known.threads {
        b.threads.entry(*tid).or_insert_with(|| Thread { pid: *pid, name: String::new() });
    }
    for (pid, k) in &known.processes {
        match b.processes.entry(*pid) {
            Entry::Vacant(v) => drop(v.insert(k.clone())),
            Entry::Occupied(mut o) => {
                let p = o.get_mut();
                if same_program(&k.name, &p.name) || same_program(&p.name, &k.name) {
                    p.path = p.path.take().or_else(|| k.path.clone());
                    p.name = better(std::mem::take(&mut p.name), k.name.clone());
                }
            }
        }
    }
    // Nothing is missing, so whoever has no start was there before. In a ring that has gone round a start may have been
    // written over. What an old piece of it says is no help: the number may have a new owner since.
    if whole > 0 {
        b.started.retain(|_, t| *t >= whole_from);
    } else if lost == 0 {
        for pid in b.processes.keys() {
            b.started.entry(*pid).or_insert(0);
        }
    }
    // Windows remembers it for those that still live. Whoever ended here, or was born after the end, is somebody else.
    let end = b.out.last().map_or(0, |e| e.t);
    for &(pid, born) in known.born.iter().filter(|_| whole > 0 || lost > 0) {
        let t = if born == 0 || born.saturating_add(b.us(20_000)) <= zero { 0 } else { b.ns(born).max(1) };
        // A start that was recorded is exact, unless the number has a new owner since.
        if t <= end && !b.ended.contains(&pid) && b.started.get(&pid).is_none_or(|s| s.saturating_add(50_000_000) < t) {
            b.started.insert(pid, t);
        }
    }
    // Better no name than a wrong one.
    b.processes.values_mut().filter(|p| is_garbled(&p.name)).for_each(|p| p.name.clear());
    Recording {
        drivers,
        trace: Trace {
            events: b.out,
            threads: b.threads,
            processes: b.processes,
            started: b.started,
            strings: b.strings,
            cpus: info.cpus.max(seen).min(u16::MAX as u32) as u16,
            lost,
            ..Default::default()
        },
        qpc_freq: freq,
        qpc_zero: zero,
        skipped_bytes: file.skipped,
        whole_from,
        earlier: b.earlier.into_iter().map(|(tid, l)| (tid, l.into_iter().map(|l| (l.0, l.2)).collect())).collect(),
        earlier_processes: b.earlier_processes,
        info,
    }
}

/// Events are nearly in order, so moving the few late ones back is much cheaper than a full
/// sort and needs no second copy. Equal times keep their order.
fn sort(v: &mut [m::Event]) {
    let mut budget = v.len() * 8;
    for i in 1..v.len() {
        if v[i - 1].t <= v[i].t {
            continue;
        }
        let e = v[i];
        let at = v[..i].partition_point(|x| x.t <= e.t);
        if i - at > budget {
            return v.sort_by_key(|x| x.t);
        }
        budget -= i - at;
        v.copy_within(at..i, at + 1);
        v[at] = e;
    }
}
