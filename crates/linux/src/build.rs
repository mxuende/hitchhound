//! Turns raw kernel events (from text or from binary pages) into the shared `Trace`.
use lagcam_core::model::*;
use std::collections::{HashMap, HashSet};

/// Where on the processor the event was written from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ctx {
    Thread,
    Hard,
    Soft,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Ev {
    /// `state` uses the kernel's bits: 0 = still wanted to run, 1 S, 2 D, 0x10 X, 0x20 Z.
    Switch { prev: Tid, next: Tid, state: u32, next_prio: i16 },
    Wake { target: Tid },
    /// Second-best wake event: written on the woken processor, so the waker may be unknown.
    LateWake { target: Tid },
    /// First start of a new thread by its maker.
    Birth { target: Tid },
    Bio { dev: u32, sector: u64, sectors: u32, write: bool },
    Issue { dev: u32, sector: u64, sectors: u32, write: bool },
    Done { dev: u32, sector: u64, sectors: u32 },
    /// `file`: known to be a page of a mapped file; otherwise we cannot tell.
    Fault { file: bool },
    IrqIn { irq: i32, name: String },
    IrqOut { irq: i32 },
    SoftIn { vec: u32 },
    SoftOut { vec: u32 },
    SysIn { nr: i64 },
    SysOut,
    /// A packet handed to another program on this same computer.
    LocalPacket,
    Fork { child: Tid, thread: bool },
    Exec { path: String },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Raw {
    pub t: Ns,
    pub cpu: u16,
    pub tid: Tid,
    pub ctx: Ctx,
    pub ev: Ev,
}

/// Who is who, collected next to the events.
#[derive(Default, Debug)]
pub struct Names {
    /// Latest thread name seen.
    pub comm: HashMap<Tid, String>,
    pub tgid: HashMap<Tid, Pid>,
    pub process: HashMap<Pid, Process>,
}

pub const DEAD: u32 = 0x30;
const SLEEP_CALLS: [i64; 2] = [35, 230];
/// Driver work shorter than this is dropped; it cannot explain a stall anybody notices.
const DRIVER_MIN: Ns = 20_000;
const SOFT: [&str; 10] = ["HI", "TIMER", "NET_TX", "NET_RX", "BLOCK", "IRQ_POLL", "TASKLET", "SCHED", "HRTIMER", "RCU"];

#[derive(Default)]
struct Th {
    /// Index of the last "went off the processor" event whose reason is not settled yet.
    open: Option<(usize, u32)>,
    sleep_call: bool,
    fault: Option<(Ns, bool)>,
    paging_since: Option<(Ns, bool)>,
}

/// Kernel threads carry no program; their names are fixed by the kernel.
pub fn kernel_name(n: &str) -> bool {
    n.contains('/') && ["kworker/", "ksoftirqd/", "jbd2/", "irq/", "migration/", "rcu", "cpuhp/", "nvme", "loop", "md", "scsi"].iter().any(|k| n.starts_with(k))
        || ["kswapd", "kcompactd", "khugepaged", "ksmd", "kthreadd", "rcu_", "btrfs-", "xfs", "kblockd", "writeback", "oom_reaper", "dmcrypt"].iter().any(|k| n.starts_with(k))
}

fn soft_name(vec: u32) -> String {
    format!("softirq {}", SOFT.get(vec as usize).unwrap_or(&"?"))
}

fn intern(all: &mut Vec<String>, seen: &mut HashMap<String, Str>, s: &str) -> Str {
    if let Some(i) = seen.get(s) {
        return *i;
    }
    let i = all.len() as Str;
    all.push(s.into());
    seen.insert(s.into(), i);
    i
}

pub fn build(mut raw: Vec<Raw>, names: Names, lost: u64) -> Trace {
    raw.sort_by_key(|r| r.t);
    let early = raw.iter().any(|r| matches!(r.ev, Ev::Wake { .. }));
    // Only a recording that holds these events can tell a timer from a device; others stay `Interrupt`.
    let calls = raw.iter().any(|r| matches!(r.ev, Ev::SysIn { .. }));
    let bios = raw.iter().any(|r| matches!(r.ev, Ev::Bio { .. }));
    let mut tr = Trace { lost, events: Vec::with_capacity(raw.len()), ..Default::default() };
    let mut strings: HashMap<String, Str> = HashMap::new();
    let mut th: HashMap<Tid, Th> = HashMap::new();
    let (mut tgid, mut comm, mut process) = (names.tgid, names.comm, names.process);
    // (sector start, end, sectors still to come, id, index of the start event)
    let mut open_io: Vec<(u64, u64, u64, u64, usize)> = vec![];
    // Each processor has its own memory for events, and a busy one forgets sooner: from here on nobody has forgotten a start.
    let mut first: HashMap<u16, Ns> = HashMap::new();
    raw.iter().for_each(|r| _ = first.entry(r.cpu).or_insert(r.t));
    let all_from = first.values().max().copied().unwrap_or(0).saturating_sub(first.values().min().copied().unwrap_or(0));
    let sees_starts = lost == 0 && all_from < 50_000_000 && raw.iter().any(|r| matches!(r.ev, Ev::Fork { .. }));
    let mut io_id = 0u64;
    let mut cpus = 0u16;
    // per processor: last finished disk request, last local packet with its sender, open interrupts
    let mut done_at: HashMap<u16, Ns> = HashMap::new();
    let mut packet: HashMap<u16, (Ns, Tid)> = HashMap::new();
    let mut irq_in: HashMap<(u16, bool, i64), (Ns, String)> = HashMap::new();
    // what runs on each processor right now, once we have seen one begin there: interrupt, soft interrupt
    let mut hard_now: HashMap<u16, Option<String>> = HashMap::new();
    let mut soft_now: HashMap<u16, Option<u32>> = HashMap::new();
    let mut kernel: HashSet<Tid> = comm.iter().filter(|(_, n)| kernel_name(n)).map(|(t, _)| *t).collect();
    kernel.insert(0);

    for r in raw {
        cpus = cpus.max(r.cpu.saturating_add(1));
        match r.ev {
            Ev::Switch { prev, next, state, next_prio } => {
                let ix = tr.events.len();
                let off = {
                    let p = th.entry(prev).or_default();
                    p.paging_since = None;
                    if state & 0xff == 0 {
                        p.open = None;
                        Off::Runnable
                    } else if state & DEAD != 0 {
                        p.open = None;
                        Off::Wait(Why::Exited)
                    } else {
                        p.open = Some((ix, state));
                        let fault = p.fault.take().filter(|f| r.t - f.0 < 1_000_000);
                        if p.sleep_call {
                            Off::Wait(Why::Sleep)
                        } else if state & 2 != 0 {
                            p.paging_since = fault;
                            Off::Wait(if fault.is_some() { Why::PageIn } else { Why::Io })
                        } else {
                            Off::Wait(Why::Unknown)
                        }
                    }
                };
                tr.events.push(Event { t: r.t, kind: Kind::Switch { cpu: r.cpu, prev, next, off, next_prio } });
                if let Some((from, file)) = th.entry(next).or_default().paging_since.take() {
                    let file = file.then(|| intern(&mut tr.strings, &mut strings, "mapped file"));
                    tr.events.push(Event { t: r.t, kind: Kind::HardFault { tid: next, took: r.t - from, file } });
                }
            }
            Ev::Wake { target } | Ev::LateWake { target } => {
                let late = matches!(r.ev, Ev::LateWake { .. });
                if late && early {
                    continue;
                }
                let io_just_done = done_at.get(&r.cpu).is_some_and(|d| r.t - d < 100_000);
                // Loopback: the receiver is woken in interrupt style, but it is the sender's own doing.
                let sender = packet.get(&r.cpu).filter(|(t, s)| r.ctx == Ctx::Soft && *s == r.tid && r.t - t < 200_000).map(|p| p.1);
                let by = match (r.ctx, sender) {
                    (_, Some(s)) if s != 0 => Waker::Thread(s),
                    (Ctx::Thread, _) if r.tid != 0 => Waker::Thread(r.tid),
                    _ if late => Waker::Unknown,
                    (Ctx::Hard, _) => match hard_now.get(&r.cpu) {
                        None => Waker::Interrupt,
                        Some(Some(irq)) => Waker::Driver(intern(&mut tr.strings, &mut strings, irq)),
                        // a finished disk request passed on from another processor
                        Some(None) if io_just_done => Waker::Driver(intern(&mut tr.strings, &mut strings, "disk")),
                        // the processor's own clock is the one interrupt without a handler event
                        Some(None) => Waker::Timer,
                    },
                    (Ctx::Soft, _) => match soft_now.get(&r.cpu) {
                        Some(Some(1 | 8)) => Waker::Timer,
                        Some(Some(4 | 5)) => Waker::Driver(intern(&mut tr.strings, &mut strings, "disk")),
                        // the kernel wakes whoever waits at the socket that the packet is for
                        Some(Some(3)) => Waker::Network,
                        Some(Some(v @ (2 | 6 | 0))) => Waker::Driver(intern(&mut tr.strings, &mut strings, &soft_name(*v))),
                        _ => Waker::Interrupt,
                    },
                    _ => Waker::Interrupt,
                };
                if let Some((ix, state)) = th.entry(target).or_default().open.take() {
                    if let Some(Event { kind: Kind::Switch { off: Off::Wait(why), .. }, .. }) = tr.events.get_mut(ix) {
                        let by_program = matches!(by, Waker::Thread(t) if !kernel.contains(&t));
                        *why = match *why {
                            // A kernel lock looks like a disk wait until we see that a program ended it.
                            Why::Io if state & 2 != 0 && by_program && !io_just_done => Why::Object,
                            Why::Unknown if io_just_done && r.ctx != Ctx::Thread && by != Waker::Timer => Why::Io,
                            // with system calls recorded we know it did not simply sleep: a wait that ran out of time
                            Why::Unknown if by == Waker::Timer => if calls { Why::Object } else { Why::Sleep },
                            // we cannot see which interrupt it was; most are the clock
                            Why::Unknown if r.ctx == Ctx::Hard && by == Waker::Interrupt => Why::Sleep,
                            Why::Unknown => Why::Object,
                            w => w,
                        };
                    }
                }
                tr.events.push(Event { t: r.t, kind: Kind::Wake { target, by } });
            }
            Ev::Bio { .. } | Ev::Issue { .. } => {
                let (dev, sector, sectors, write) = match r.ev {
                    Ev::Bio { dev, sector, sectors, write } => (dev, sector, sectors, write),
                    Ev::Issue { dev, sector, sectors, write } if !bios => (dev, sector, sectors, write),
                    _ => continue,
                };
                io_id += 1;
                if sectors > 0 {
                    if open_io.len() > 100_000 {
                        open_io.drain(..50_000);
                    }
                    open_io.push((sector, sector.saturating_add(sectors.into()), sectors.into(), io_id, tr.events.len()));
                }
                tr.events.push(Event { t: r.t, kind: Kind::IoStart { id: io_id, tid: r.tid, dev, bytes: sectors.saturating_mul(512), write, file: None } });
                if sectors == 0 {
                    // a flush: carries no data and cannot be matched, so close it at once
                    tr.events.push(Event { t: r.t, kind: Kind::IoDone { id: io_id, dev } });
                }
            }
            Ev::Done { dev, sector, sectors } => {
                done_at.insert(r.cpu, r.t);
                let end = sector.saturating_add(sectors.into());
                let mut i = 0;
                while let Some(o) = open_io.get_mut(i) {
                    let same = matches!(tr.events[o.4].kind, Kind::IoStart { dev: d, .. } if d == dev || d >> 20 == dev >> 20);
                    let hit = end.min(o.1).saturating_sub(sector.max(o.0));
                    if !same || hit == 0 {
                        i += 1;
                        continue;
                    }
                    // the request names the whole disk, the program's request its partition
                    if let Some(Event { kind: Kind::IoStart { dev: d, .. }, .. }) = tr.events.get_mut(o.4) {
                        *d = dev;
                    }
                    o.2 = o.2.saturating_sub(hit);
                    if o.2 == 0 {
                        let id = o.3;
                        open_io.remove(i);
                        tr.events.push(Event { t: r.t, kind: Kind::IoDone { id, dev } });
                    } else {
                        i += 1;
                    }
                }
            }
            Ev::Fault { file } => th.entry(r.tid).or_default().fault = Some((r.t, file)),
            Ev::SysIn { nr } => {
                let p = th.entry(r.tid).or_default();
                p.sleep_call = SLEEP_CALLS.contains(&nr);
                p.fault = None;
            }
            Ev::SysOut => th.entry(r.tid).or_default().sleep_call = false,
            Ev::LocalPacket => {
                packet.insert(r.cpu, (r.t, r.tid));
            }
            Ev::IrqIn { irq, name } => {
                hard_now.insert(r.cpu, Some(name.clone()));
                irq_in.insert((r.cpu, true, irq.into()), (r.t, name));
            }
            Ev::SoftIn { vec } => {
                soft_now.insert(r.cpu, Some(vec));
                irq_in.insert((r.cpu, false, vec.into()), (r.t, soft_name(vec)));
            }
            Ev::IrqOut { .. } | Ev::SoftOut { .. } => {
                let key = match r.ev {
                    Ev::IrqOut { irq } => {
                        hard_now.insert(r.cpu, None);
                        (r.cpu, true, irq.into())
                    }
                    Ev::SoftOut { vec } => {
                        soft_now.insert(r.cpu, None);
                        (r.cpu, false, vec.into())
                    }
                    _ => continue,
                };
                if let Some((from, name)) = irq_in.remove(&key) {
                    let took = r.t - from;
                    if took >= DRIVER_MIN {
                        let module = intern(&mut tr.strings, &mut strings, &name);
                        tr.events.push(Event { t: r.t, kind: Kind::Driver { cpu: r.cpu, took, module } });
                    }
                }
            }
            Ev::Fork { child, thread } => {
                let parent = tgid.get(&r.tid).copied().unwrap_or(r.tid);
                tgid.entry(child).or_insert(if thread { parent } else { child });
                if !thread {
                    process.entry(child).or_default().parent = parent;
                    tr.started.insert(child, r.t);
                }
                tr.events.push(Event { t: r.t, kind: Kind::Wake { target: child, by: Waker::Thread(r.tid) } });
            }
            Ev::Birth { target } => tr.events.push(Event { t: r.t, kind: Kind::Wake { target, by: Waker::Thread(r.tid) } }),
            Ev::Exec { path } => {
                let p = process.entry(tgid.get(&r.tid).copied().unwrap_or(r.tid)).or_default();
                p.path = Some(path);
            }
        }
    }
    // Waits that never ended inside the recording stay `Unknown` (S) or `Io` (D): we did not see why.
    tr.cpus = cpus;
    comm.insert(0, "idle".into());
    tgid.insert(0, 0);
    let mut tids: HashSet<Tid> = comm.keys().chain(tgid.keys()).copied().collect();
    tids.extend(th.keys());
    for t in tids {
        let pid = tgid.get(&t).copied().unwrap_or(t);
        let name = comm.get(&t).cloned().unwrap_or_default();
        tr.threads.insert(t, Thread { pid, name });
    }
    // A process is called what its first thread is called, unless a better name was given.
    let mut some: HashMap<Pid, (Tid, String)> = HashMap::new();
    for (t, x) in &tr.threads {
        let e = some.entry(x.pid).or_insert((*t, x.name.clone()));
        if (*t == x.pid && e.0 != x.pid) || (e.0 != x.pid && *t < e.0) || e.1.is_empty() {
            *e = (*t, x.name.clone());
        }
    }
    for (pid, (_, n)) in some {
        let p = process.entry(pid).or_default();
        if p.name.is_empty() {
            p.name = n;
        }
        if p.parent == 0 && pid != 2 && kernel_name(&p.name) {
            p.parent = 2;
        }
    }
    tr.processes = process;
    if sees_starts {
        for pid in tr.processes.keys() {
            tr.started.entry(*pid).or_insert(0);
        }
    }
    tr
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wake(before: Vec<Ev>, ctx: Ctx) -> (Off, String) {
        let r = |t: u64, tid, ctx, ev| Raw { t: t * 1000, cpu: 0, tid, ctx, ev };
        let mut v = vec![r(1, 7, Ctx::Thread, Ev::Switch { prev: 7, next: 0, state: 1, next_prio: 0 })];
        v.extend(before.into_iter().map(|e| r(5000, 0, Ctx::Thread, e)));
        v.push(r(5001, 0, ctx, Ev::Wake { target: 7 }));
        let t = build(v, Names::default(), 0);
        let off = t.events.iter().find_map(|e| if let Kind::Switch { off, .. } = e.kind { Some(off) } else { None }).unwrap();
        let by = t.events.iter().find_map(|e| if let Kind::Wake { by, .. } = e.kind { Some(by) } else { None }).unwrap();
        (off, match by { Waker::Driver(s) => t.strings[s as usize].clone(), o => format!("{o:?}") })
    }
    fn irq(n: &str) -> Ev {
        Ev::IrqIn { irq: 5, name: n.into() }
    }

    #[test]
    fn who_ended_the_wait() {
        let out = Ev::IrqOut { irq: 5 };
        // without interrupt events in the recording we must not pretend to know
        assert_eq!(wake(vec![], Ctx::Hard), (Off::Wait(Why::Sleep), "Interrupt".into()));
        assert_eq!(wake(vec![], Ctx::Soft), (Off::Wait(Why::Object), "Interrupt".into()));
        assert_eq!(wake(vec![Ev::SoftIn { vec: 3 }], Ctx::Hard).1, "Interrupt");
        assert_eq!(wake(vec![irq("eth0"), out.clone()], Ctx::Soft).1, "Interrupt");
        // with them we do
        assert_eq!(wake(vec![irq("eth0")], Ctx::Hard), (Off::Wait(Why::Object), "eth0".into()));
        assert_eq!(wake(vec![irq("eth0"), out], Ctx::Hard), (Off::Wait(Why::Sleep), "Timer".into()));
        assert_eq!(wake(vec![Ev::SoftIn { vec: 1 }], Ctx::Soft), (Off::Wait(Why::Sleep), "Timer".into()));
        assert_eq!(wake(vec![Ev::SoftIn { vec: 3 }], Ctx::Soft), (Off::Wait(Why::Object), "Network".into()));
        assert_eq!(wake(vec![Ev::SoftIn { vec: 4 }], Ctx::Soft).1, "disk");
        assert_eq!(wake(vec![Ev::SoftIn { vec: 9 }], Ctx::Soft).1, "Interrupt");
        // a wait that ran out of time is not a sleep when the calls are recorded
        assert_eq!(wake(vec![Ev::SysIn { nr: 7 }, Ev::SoftIn { vec: 1 }], Ctx::Soft), (Off::Wait(Why::Object), "Timer".into()));
    }

    #[test]
    fn when_a_program_was_started() {
        let r = |t, cpu, tid, ev| Raw { t, cpu, tid, ctx: Ctx::Thread, ev };
        let switch = |next| Ev::Switch { prev: 0, next, state: 0, next_prio: 0 };
        let ms = 1_000_000;
        // 5 starts the program 8 and a thread 9 of its own; the second processor's memory begins at `late`
        let started = |late: u64, lost: u64, fork: bool| {
            let mut v = vec![r(ms, 0, 0, switch(5)), r(late, 1, 0, switch(6))];
            if fork {
                v.extend([(8, false), (9, true)].map(|(child, thread)| r(300 * ms, 0, 5, Ev::Fork { child, thread })));
            }
            let t = build(v, Names::default(), lost).started;
            [5, 6, 8, 9].map(|p| t.get(&p).copied())
        };
        assert_eq!(started(2 * ms, 0, true), [Some(0), Some(0), Some(300 * ms), None]);
        // somebody else may have been started in what is missing
        assert_eq!(started(200 * ms, 0, true), [None, None, Some(300 * ms), None]);
        assert_eq!(started(2 * ms, 1, true), [None, None, Some(300 * ms), None]);
        // a recording without a single start may be one that does not record them
        assert_eq!(started(2 * ms, 0, false), [None; 4]);
    }

    #[test]
    fn a_split_disk_request_ends_with_its_last_piece() {
        let r = |t, ev| Raw { t, cpu: 0, tid: 3, ctx: Ctx::Thread, ev };
        let d = 254 << 20;
        let t = build(
            vec![
                r(1, Ev::Bio { dev: d + 1, sector: 100, sectors: 16, write: false }),
                r(2, Ev::Bio { dev: d + 1, sector: 500, sectors: 8, write: true }),
                r(3, Ev::Done { dev: d, sector: 108, sectors: 8 }),
                r(4, Ev::Done { dev: d, sector: 100, sectors: 8 }),
            ],
            Names::default(),
            0,
        );
        let done: Vec<_> = t.events.iter().filter(|e| matches!(e.kind, Kind::IoDone { .. })).collect();
        assert_eq!(done, [&Event { t: 4, kind: Kind::IoDone { id: 1, dev: d } }]);
        assert!(matches!(t.events[0].kind, Kind::IoStart { id: 1, dev, bytes: 8192, .. } if dev == d));
    }
}
