//! Draws small recordings by hand: "this thread ran here from 3 to 7 ms, then waited, and that one woke it".
#![allow(dead_code)]
use lagcam_core::{explain, model::*};

pub const WAIT: Off = Off::Wait(Why::Object);
pub const SLEEP: Off = Off::Wait(Why::Sleep);
pub const IO: Off = Off::Wait(Why::Io);
pub const PAGE: Off = Off::Wait(Why::PageIn);
pub const READY: Off = Off::Runnable;

pub fn ms(x: f64) -> Ns {
    (x * 1e6).round() as Ns
}

struct Run {
    cpu: u16,
    tid: Tid,
    a: Ns,
    b: Ns,
    off: Off,
    prio: i16,
}

/// A recording under construction. All times are in milliseconds.
pub struct Draw {
    runs: Vec<Run>,
    other: Vec<Event>,
    pub trace: Trace,
    next: u32,
    io: u64,
    pub prio: i16,
}

impl Draw {
    pub fn new(cpus: u16) -> Draw {
        let mut trace = Trace { cpus, ..Default::default() };
        trace.threads.insert(0, Thread { pid: 0, name: "Idle".into() });
        trace.processes.insert(0, Process { name: "Idle".into(), ..Default::default() });
        Draw { runs: vec![], other: vec![], trace, next: 100, io: 1, prio: 8 }
    }
    /// A new program with one thread; gives back the thread.
    pub fn program(&mut self, name: &str) -> Tid {
        self.next += 10;
        let pid = self.next;
        self.trace.processes.insert(pid, Process { name: name.into(), path: None, parent: 1 });
        self.trace.threads.insert(pid, Thread { pid, name: "main".into() });
        pid
    }
    /// One more thread in the program that `of` belongs to.
    pub fn thread(&mut self, of: Tid) -> Tid {
        self.next += 1;
        let pid = self.trace.threads[&of].pid;
        self.trace.threads.insert(self.next, Thread { pid, name: "worker".into() });
        self.next
    }
    pub fn child(&mut self, of: Tid, name: &str) -> Tid {
        let t = self.program(name);
        self.trace.processes.get_mut(&t).unwrap().parent = of;
        t
    }
    pub fn kernel(&mut self, name: &str) -> Tid {
        let t = self.program(name);
        self.trace.processes.get_mut(&t).unwrap().parent = 2;
        t
    }
    pub fn text(&mut self, s: &str) -> Str {
        if let Some(i) = self.trace.strings.iter().position(|x| x == s) {
            return i as Str;
        }
        self.trace.strings.push(s.into());
        self.trace.strings.len() as Str - 1
    }
    /// `tid` had processor `cpu` from `a` to `b` and left it for the reason `off`.
    pub fn run(&mut self, cpu: u16, tid: Tid, a: f64, b: f64, off: Off) -> &mut Draw {
        let prio = self.prio;
        self.runs.push(Run { cpu, tid, a: ms(a), b: ms(b), off, prio });
        self
    }
    pub fn wake(&mut self, t: f64, target: Tid, by: Tid) -> &mut Draw {
        self.other.push(Event { t: ms(t), kind: Kind::Wake { target, by: Waker::Thread(by) } });
        self
    }
    pub fn interrupt(&mut self, t: f64, target: Tid) -> &mut Draw {
        self.other.push(Event { t: ms(t), kind: Kind::Wake { target, by: Waker::Interrupt } });
        self
    }
    pub fn woken_by(&mut self, t: f64, target: Tid, by: Waker) -> &mut Draw {
        self.other.push(Event { t: ms(t), kind: Kind::Wake { target, by } });
        self
    }
    /// A disk request of `tid` from `a` to `b`; does not wake anybody by itself.
    pub fn disk(&mut self, tid: Tid, a: f64, b: f64, kb: u32) -> &mut Draw {
        self.disk_file(tid, a, b, kb, None)
    }
    pub fn disk_file(&mut self, tid: Tid, a: f64, b: f64, kb: u32, file: Option<Str>) -> &mut Draw {
        self.disk_on(1, tid, a, b, kb, file)
    }
    pub fn disk_on(&mut self, dev: u32, tid: Tid, a: f64, b: f64, kb: u32, file: Option<Str>) -> &mut Draw {
        let id = self.io;
        self.io += 1;
        self.other.push(Event { t: ms(a), kind: Kind::IoStart { id, tid, dev, bytes: kb * 1024, write: false, file } });
        self.other.push(Event { t: ms(b), kind: Kind::IoDone { id, dev } });
        self
    }
    /// At `t` a request ends that began before the recording.
    #[allow(dead_code)]
    pub fn stray(&mut self, t: f64) -> &mut Draw {
        self.other.push(Event { t: ms(t), kind: Kind::IoDone { id: u64::MAX - self.other.len() as u64, dev: 1 } });
        self
    }
    /// The least free memory and all memory, in MB.
    pub fn free(&mut self, free: u64, all: u64) -> &mut Draw {
        self.trace.free = Some((free << 20, all << 20));
        self
    }
    /// `tid` waits for a page of `file` again and again, `n` times from `t` on, 1 ms of work and `took` ms of waiting each.
    pub fn loads(&mut self, cpu: u16, tid: Tid, t: f64, n: usize, took: f64, file: &str) -> &mut Draw {
        for i in 0..n {
            let t = t + i as f64 * (took + 1.0);
            let f = self.text(file);
            self.run(cpu, tid, t, t + 0.9, Off::Wait(Why::PageIn)).disk_file(tid, t + 0.9, t + 0.9 + took, 64, Some(f)).fault(tid, t + 0.9, t + 0.9 + took, Some(file));
            self.interrupt(t + 0.9 + took, tid);
        }
        self
    }
    pub fn fault(&mut self, tid: Tid, a: f64, b: f64, file: Option<&str>) -> &mut Draw {
        let file = file.map(|f| self.text(f));
        self.other.push(Event { t: ms(b), kind: Kind::HardFault { tid, took: ms(b) - ms(a), file } });
        self
    }
    pub fn driver(&mut self, cpu: u16, a: f64, b: f64, module: &str) -> &mut Draw {
        let module = self.text(module);
        self.other.push(Event { t: ms(b), kind: Kind::Driver { cpu, took: ms(b) - ms(a), module } });
        self
    }
    pub fn trace(&self) -> Trace {
        let mut ev: Vec<(Ns, u8, Event)> = self.other.iter().map(|e| (e.t, 1, *e)).collect();
        let mut cpus: Vec<u16> = self.runs.iter().map(|r| r.cpu).collect();
        cpus.sort();
        cpus.dedup();
        for c in cpus {
            let mut rs: Vec<&Run> = self.runs.iter().filter(|r| r.cpu == c).collect();
            rs.sort_by_key(|r| r.a);
            for (i, r) in rs.iter().enumerate() {
                let before = i.checked_sub(1).map(|j| rs[j]);
                if let Some(p) = before {
                    assert!(p.b <= r.a, "two threads drawn on processor {c} at {} ns", r.a);
                }
                let (prev, off) = match before {
                    Some(p) if p.b == r.a => (p.tid, p.off),
                    _ => (0, Off::Runnable),
                };
                ev.push((r.a, 2, Event { t: r.a, kind: Kind::Switch { cpu: c, prev, next: r.tid, off, next_prio: r.prio } }));
                if rs.get(i + 1).map_or(true, |n| n.a > r.b) {
                    ev.push((r.b, 0, Event { t: r.b, kind: Kind::Switch { cpu: c, prev: r.tid, next: 0, off: r.off, next_prio: 0 } }));
                }
            }
        }
        ev.sort_by_key(|e| (e.0, e.1));
        let mut t = self.trace.clone();
        t.events = ev.into_iter().map(|e| e.2).collect();
        t
    }
    pub fn ask(&self, victim: Tid, from: f64, to: f64) -> Verdict {
        // the computer goes on after what was drawn
        let mut t = self.trace();
        if let Some(e) = t.events.last().copied().filter(|e| e.t >= ms(to)) {
            t.events.push(Event { t: e.t + ms(60.0), kind: Kind::Wake { target: 1, by: Waker::Interrupt } });
        }
        let stall = Stall { victim, from: ms(from), to: ms(to) };
        if std::env::var("WHY").is_ok() {
            println!("WHY {}", lagcam_core::explain_with_notes(&t, &stall, 0).1);
        }
        check(&explain(&t, &stall))
    }
    /// The recording ends where the drawing ends.
    pub fn ask_cut(&self, victim: Tid, from: f64, to: f64) -> Verdict {
        check(&explain(&self.trace(), &Stall { victim, from: ms(from), to: ms(to) }))
    }
}

/// Rules every verdict has to keep, whatever happened.
pub fn check(v: &Verdict) -> Verdict {
    let sum: Ns = v.shares.iter().map(|s| s.1).sum();
    assert!(sum <= v.took, "shares {sum} exceed the stall {}: {v:?}", v.took);
    assert!(v.shares.windows(2).all(|w| w[0].1 >= w[1].1), "shares not sorted: {v:?}");
    assert!(v.chain.iter().all(|l| l.took <= v.took), "a step longer than the stall: {v:?}");
    assert!(v.chain.windows(2).all(|w| w[0].on == w[1].who && w[0].took >= w[1].took), "broken chain: {v:?}");
    if v.sure > Sure::Unsure {
        assert!(!v.chain.is_empty(), "named somebody without a chain: {v:?}");
        assert!(v.culprit != Culprit::Unknown, "sure about nobody: {v:?}");
    }
    v.clone()
}

pub fn name(c: &Culprit) -> String {
    match c {
        Culprit::Program { name, .. } => name.clone(),
        Culprit::Itself => "itself".into(),
        Culprit::AddOn { module } => format!("add-on {module}"),
        Culprit::Driver { module } => format!("driver {module}"),
        Culprit::SlowDisk { .. } => "slow disk".into(),
        Culprit::Memory { .. } => "memory".into(),
        Culprit::Network => "network".into(),
        Culprit::System => "system".into(),
        Culprit::Unknown => "unknown".into(),
    }
}

/// The verdict has to be this culprit, for this reason, and at least this sure.
#[track_caller]
pub fn expect(v: &Verdict, who: &str, how: How, sure: Sure) {
    assert!(name(&v.culprit) == who && v.how == how && v.sure >= sure, "wanted {who} / {how:?} / {sure:?}, got {v:#?}");
}

/// Nobody may be accused: either not sure, or one of the allowed answers.
#[track_caller]
pub fn expect_not(v: &Verdict, innocent: &str) {
    assert!(v.sure == Sure::Unsure || name(&v.culprit) != innocent, "accused the innocent {innocent}: {v:#?}");
}
