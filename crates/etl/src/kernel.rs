//! Kernel events -> `Trace`. Payload layouts and how they were checked: docs/ETL.md.
use crate::file::{u32_at, u64_at, Event, File, NO_TID};
use crate::{Driver, Known, Recording};
use lagcam_core::model::{self as m, Kind, Ns, Off, Pid, Process, Str, Thread, Tid, Trace, Waker, Why};
use std::borrow::Cow;
use std::collections::{hash_map::Entry, BTreeMap, HashMap};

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
fn wide_text(b: &[u8]) -> String {
    let units = b.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).take_while(|&u| u != 0);
    char::decode_utf16(units).map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER)).collect()
}

fn base_name(path: &str) -> &str {
    path.rsplit(['\\', '/']).next().unwrap_or(path)
}

/// Process events carry the file name cut to 14 or 15 characters on some versions.
fn same_program(file: &str, process: &str) -> bool {
    let (f, p) = (file.as_bytes(), process.as_bytes());
    !p.is_empty() && f.len() >= p.len() && f[..p.len()].eq_ignore_ascii_case(p) && (f.len() == p.len() || p.len() >= 14)
}

/// The program at the start of a command line, if it is a full path.
fn command_path(cmd: &str) -> Option<&str> {
    let cmd = cmd.trim_start();
    let path = match cmd.strip_prefix('"') {
        Some(q) => q.split('"').next()?,
        None => {
            let end = cmd.as_bytes().windows(4).position(|w| w.eq_ignore_ascii_case(b".exe"))?;
            cmd.get(..end + 4)?
        }
    };
    path.contains('\\').then_some(path)
}

#[derive(Default)]
struct Cpu {
    /// Unknown until the first switch on this processor.
    running: Option<Tid>,
    /// Wakes that happened before it.
    unknown: Vec<usize>,
    /// Wakes from interrupt context, with their time, whose cause is not known yet: a routine
    /// is recorded when it ends, so after the wakes it caused.
    from_interrupt: Vec<(u64, usize)>,
}

struct Builder<'a> {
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
    /// Threads in a wait that is a disk wait only if a request of theirs ends in it.
    maybe_io: HashMap<Tid, (usize, u64)>,
    last_done: HashMap<Tid, u64>,
    files: HashMap<u64, Cow<'a, [u8]>>,
    /// Events that wait for the name of a file that was opened before the recording.
    nameless: HashMap<u64, Vec<usize>>,
    images: BTreeMap<u64, (u64, String)>,
    /// Interrupt routines; `Driver::module` is an index into this until the end.
    routines: Vec<u64>,
    routine_ids: HashMap<u64, u32>,
    /// Wakes from interrupt context during which no routine ran.
    no_routine: Vec<usize>,
    malformed: u64,
}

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
        if matches!(e.hook >> 8, 0x01..=0x05 | 0x0f | 0x14) && self.kernel(e, still).is_none() {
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
                let (off, maybe_io) = why(state, reason);
                let kind = Kind::Switch { cpu: e.cpu, prev, next, off, next_prio: prio as i16 };
                let i = self.push(t, kind);
                self.settle(next);
                if maybe_io && prev != 0 {
                    self.maybe_io.insert(prev, (i, e.ts));
                }
                let c = self.cpu(e.cpu);
                c.running = Some(next);
                for w in std::mem::take(&mut c.unknown) {
                    self.set_waker(w, waker(prev));
                }
                self.settle_interrupts(e.cpu, u64::MAX);
            }
            READY_THREAD => {
                let (target, flags) = (d.u32(0)?, d.u8(6)?);
                let by = if flags & 1 != 0 { Some(Waker::Interrupt) } else { self.cpu(e.cpu).running.map(waker) };
                let t = self.ns(e.ts);
                self.settle(target);
                let i = self.push(t, Kind::Wake { target, by: by.unwrap_or(Waker::Unknown) });
                match by {
                    None => self.cpu(e.cpu).unknown.push(i),
                    Some(Waker::Interrupt) if flags & 1 != 0 => self.cpu(e.cpu).from_interrupt.push((e.ts, i)),
                    _ => {}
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
                let module = *self.routine_ids.entry(routine).or_insert(next);
                if module == next {
                    self.routines.push(routine);
                }
                // Interrupts only queue such routines; it is these that wake threads.
                if !matches!(e.hook, ISR | ISR_MSI) {
                    self.settle_interrupts(e.cpu, from);
                    let by = if e.hook == DPC_TIMER { Waker::Timer } else { Waker::Driver(module) };
                    for (_, w) in std::mem::take(&mut self.cpu(e.cpu).from_interrupt) {
                        self.set_waker(w, by);
                    }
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
                let start = matches!(e.hook, THREAD_START | THREAD_DC_START);
                self.thread(tid, pid, name, start);
            }
            THREAD_NAME => {
                let (pid, tid) = (d.u32(0)?, d.u32(4)?);
                self.thread(tid, pid, wide_text(d.rest(8)), false);
            }
            PROCESS_START | PROCESS_END | PROCESS_DC_START | PROCESS_DC_END => self.process(d, e.version)?,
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

    /// No routine was running when these threads were woken, or it would have been recorded
    /// before a routine that started later (at `from`) and before the next switch.
    fn settle_interrupts(&mut self, cpu: u16, from: u64) {
        let i = cpu as usize;
        let n = self.cpus.get(i).map_or(0, |c| c.from_interrupt.iter().take_while(|w| w.0 < from).count());
        if n > 0 {
            self.no_routine.extend(self.cpus[i].from_interrupt.drain(..n).map(|w| w.1));
        }
    }

    fn set_waker(&mut self, i: usize, who: Waker) {
        if let Kind::Wake { by, .. } = &mut self.out[i].kind {
            *by = who;
        }
    }

    /// `tid` stops waiting: was it the disk?
    fn settle(&mut self, tid: Tid) {
        if self.maybe_io.is_empty() {
            return;
        }
        if let Some((i, since)) = self.maybe_io.remove(&tid) {
            if self.last_done.get(&tid).is_some_and(|&t| t >= since) {
                self.set_io(i);
            }
        }
    }

    fn set_io(&mut self, i: usize) {
        if let Kind::Switch { off, .. } = &mut self.out[i].kind {
            *off = Off::Wait(Why::Io);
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

    fn thread(&mut self, tid: Tid, pid: Pid, name: String, start: bool) {
        match self.threads.entry(tid) {
            Entry::Occupied(mut o) if o.get().pid == pid && !start => {
                if !name.is_empty() {
                    o.get_mut().name = name;
                }
            }
            Entry::Occupied(mut o) => drop(o.insert(Thread { pid, name })),
            Entry::Vacant(v) => drop(v.insert(Thread { pid, name })),
        }
    }

    fn process(&mut self, d: Data<'_>, version: u8) -> Option<()> {
        let p = d.p;
        let (pid, parent, sid) = match version {
            0 => (d.ptr(0)? as u32, d.ptr(p)? as u32, 2 * p),
            1 | 2 => (d.u32(p)?, d.u32(p + 4)?, p + 16),
            3 => (d.u32(p)?, d.u32(p + 4)?, 2 * p + 16),
            _ => (d.u32(p)?, d.u32(p + 4)?, 2 * p + 20),
        };
        // Owner: two pointers and the owner's id of variable length, or four zero bytes.
        let id = sid + 2 * p;
        let at = match (d.u8(id), d.u8(id + 1), d.u32(sid)?) {
            (Some(1), Some(n @ 0..=15), _) => id + 8 + 4 * n as usize,
            (_, Some(n), 1..) => id + 8 + 4 * n as usize,
            _ => sid + 4,
        };
        let text = d.b.get(at..)?;
        let end = text.iter().position(|&c| c == 0).unwrap_or(text.len());
        let mut name = String::from_utf8_lossy(&text[..end]).into_owned();
        if pid == 0 && name.is_empty() {
            name = "Idle".into();
        }
        let command = if version >= 2 { wide_text(d.rest(at + end + 1)) } else { String::new() };
        let mut path = command_path(&command).filter(|c| same_program(base_name(c), &name)).map(str::to_string);
        if name.contains('\\') {
            path = Some(name.clone());
            name = base_name(&name).to_string();
        }
        if let Some(full) = path.as_deref().map(base_name).filter(|f| f.len() > name.len()) {
            name = full.to_string();
        }
        let old = self.processes.remove(&pid).filter(|o| same_program(&o.name, &name) || same_program(&name, &o.name));
        let mut new = Process { name, path, parent };
        if let Some(old) = old {
            // The path from the loaded image is better than the one from the command line.
            new.path = old.path.or(new.path);
            if old.name.len() > new.name.len() {
                new.name = old.name;
            }
        }
        self.processes.insert(pid, new);
        Some(())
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
        // Free page, pool, suspended, virtual memory, page out, swapped out, processor cap
        (_, 1 | 3 | 5 | 8 | 10 | 12 | 18 | 19 | 23 | 24) => wait(Why::Unknown),
        // User request, queue, message, event pair, keyed event, resource, push lock, mutex, ...
        (_, 6 | 13..=17 | 20 | 21 | 25..=29 | 34..=37 | 40..=42) => wait(Why::Object),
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

/// Address ranges of drivers, for looking up interrupt routines.
struct Drivers(Vec<(u64, u64, String)>);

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

    fn find(&self, at: u64) -> &str {
        let i = self.0.partition_point(|d| d.0 <= at);
        self.0[..i].last().filter(|d| at < d.1).map_or("", |d| &d.2)
    }
}

/// A known module that is not Windows' own core.
fn is_driver(module: &str) -> bool {
    !["", "ntoskrnl.exe", "ntkrnlmp.exe", "ntkrnlpa.exe", "ntkrpamp.exe", "hal.dll"].iter().any(|k| k.eq_ignore_ascii_case(module))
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
        maybe_io: HashMap::new(),
        last_done: HashMap::new(),
        files: HashMap::new(),
        nameless: HashMap::new(),
        images: BTreeMap::new(),
        routines: vec![],
        routine_ids: HashMap::new(),
        no_routine: vec![],
        malformed: 0,
    };
    file.each(|e, still| b.event(&e, still));

    // Still waiting at the end: for the disk, if a request of theirs is still open.
    let busy: std::collections::HashSet<Tid> = b.open_io.values().map(|v| v.1).collect();
    for (tid, (i, _)) in std::mem::take(&mut b.maybe_io) {
        if busy.contains(&tid) {
            b.set_io(i);
        }
    }

    let seen = file.buffers.iter().map(|b| b.cpu as u32 + 1).max().unwrap_or(0);
    let lossy = file.buffers.iter().filter(|b| b.lossy).count() as u64;
    let lost = (info.events_lost as u64 + info.buffers_lost as u64).max(lossy) + file.damaged + b.malformed;

    // The kernel ends the waits of sleeping threads itself, without a routine that is recorded.
    // That "no routine" means "timer" is only certain if routines are recorded and none is lost.
    if lost == 0 && !b.routines.is_empty() {
        for i in std::mem::take(&mut b.no_routine) {
            b.set_waker(i, Waker::Timer);
        }
    }

    let drivers = Drivers::new(std::mem::take(&mut b.images), &known.drivers);
    let modules: Vec<Str> = std::mem::take(&mut b.routines)
        .into_iter()
        .map(|r| intern(&mut b.strings, &mut b.interned, drivers.find(r).to_string()))
        .collect();
    for e in &mut b.out {
        match &mut e.kind {
            Kind::Driver { module, .. } => *module = modules[*module as usize],
            Kind::Wake { by, .. } => {
                if let Waker::Driver(m) = *by {
                    let m = modules[m as usize];
                    *by = if is_driver(&b.strings[m as usize]) { Waker::Driver(m) } else { Waker::Interrupt };
                }
            }
            _ => {}
        }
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
                if p.path.is_none() && (same_program(&k.name, &p.name) || same_program(&p.name, &k.name)) {
                    p.path = k.path.clone();
                }
            }
        }
    }
    Recording {
        trace: Trace {
            events: b.out,
            threads: b.threads,
            processes: b.processes,
            strings: b.strings,
            cpus: info.cpus.max(seen).min(u16::MAX as u32) as u16,
            lost,
        },
        qpc_freq: freq,
        qpc_zero: zero,
        skipped_bytes: file.skipped,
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
