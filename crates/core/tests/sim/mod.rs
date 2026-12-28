//! A tiny computer: processors, a scheduler, locks, message queues, disks, interrupts.
//! Programs are little scripts; everything that happens is written down as the events a recorder would see.
#![allow(dead_code)]
use lagcam_core::model::*;
use std::cmp::Reverse;
use std::collections::{BinaryHeap, VecDeque};

pub const MS: Ns = 1_000_000;
pub const US: Ns = 1_000;

#[derive(Clone)]
pub struct Rng(pub u64);
impl Rng {
    pub fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }
    /// From `a` up to and including `b`.
    pub fn range(&mut self, a: u64, b: u64) -> u64 {
        a + self.next() % (b - a + 1)
    }
    pub fn chance(&mut self, percent: u64) -> bool {
        self.next() % 100 < percent
    }
    pub fn pick<T: Copy>(&mut self, x: &[T]) -> T {
        x[self.next() as usize % x.len()]
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Msg {
    pub from: usize,
    pub cost: Ns,
    pub kb: u32,
    pub reply: bool,
}

#[derive(Clone, Copy, Debug)]
pub enum Op {
    Cpu(Ns),
    Sleep(Ns),
    Lock(usize),
    Unlock(usize),
    /// `n` requests of `kb` at the same time, then wait for all of them.
    Read { dev: u32, kb: u32, n: u32 },
    /// Put a message into a queue; blocks while the queue is full.
    Send { to: usize, cost: Ns, kb: u32, reply: bool },
    Recv(usize),
    /// Wait for the answer to a message sent with `reply`.
    Await,
    Answer(usize),
    /// Wake a thread that waits for an answer or a lock, as every message to a window does. It takes note (or answers)
    /// and goes back to waiting for the same. `by`: a hardware interrupt does it, not this thread.
    Poke { to: usize, answer: bool, by: Option<Waker> },
    /// Something outside the computer takes this long.
    Net(Ns),
    Fault { swap: bool },
    /// A driver routine sits on this thread's processor for so long.
    DriverHere(Ns),
    FrameStart,
    FrameEnd,
    Exit,
}

/// What a thread does next. The message is the one its last `Recv` got.
pub type Brain = Box<dyn FnMut(&mut Rng, Ns, Option<Msg>) -> Op>;

struct Thread {
    tid: Tid,
    prio: i16,
    pinned: Option<usize>,
    brain: Brain,
    msg: Option<Msg>,
    left: Ns,
    then: Option<Op>,
    ready: bool,
    on: Option<usize>,
    pending_io: u32,
    answers: u32,
    awaiting: bool,
    locking: Option<usize>,
    /// What it still has to do before its own program goes on.
    again: Vec<Op>,
    fault: Option<(Ns, bool)>,
    frame: Ns,
    /// When it was last woken: a picture is due from then on, whether or not a processor is free.
    due: Ns,
}

#[derive(Default)]
struct Cpu {
    cur: Option<usize>,
    since: Ns,
    slice: Ns,
    gen: u64,
    /// A driver routine keeps everybody off until then.
    held: Ns,
}

#[derive(Default)]
struct Lock {
    owner: Option<usize>,
    queue: VecDeque<usize>,
}

struct Chan {
    cap: usize,
    items: VecDeque<Msg>,
    readers: VecDeque<usize>,
    writers: VecDeque<(usize, Msg)>,
}

pub struct Disk {
    pub lanes: usize,
    pub seek: Ns,
    pub mb_per_s: u64,
    /// During this time nothing gets finished.
    pub stuck: (Ns, Ns),
    busy: usize,
    queue: VecDeque<(u64, usize, u32)>,
}

#[derive(PartialEq, Eq, PartialOrd, Ord)]
enum Ev {
    Cpu(usize, u64),
    Timer(usize),
    Net(usize),
    Disk(usize, u64, usize),
    Release(usize),
}

pub struct Sim {
    pub now: Ns,
    pub rng: Rng,
    pub linux: bool,
    /// The recorder cannot tell disk waits from others (as on Windows).
    pub vague: bool,
    /// The recorder says which hardware ended a wait (as the newer readers do).
    pub exact: bool,
    /// Sleeping looks like waiting for something with a time limit (as `thread::sleep` does on Windows).
    pub hazy_sleep: bool,
    /// The recorder says "waits in a queue" and "waits for a reply" where Windows does. Not everybody uses those calls.
    pub reasons: bool,
    /// The file pages come from that are not in the swap file.
    pub code: Option<Str>,
    threads: Vec<Thread>,
    cpus: Vec<Cpu>,
    ready: VecDeque<usize>,
    locks: Vec<Lock>,
    chans: Vec<Chan>,
    pub disks: Vec<Disk>,
    queue: BinaryHeap<Reverse<(Ns, u64, Ev)>>,
    seq: u64,
    io: u64,
    pub trace: Trace,
    pub frames: Vec<(Ns, Ns)>,
}

impl Sim {
    pub fn new(seed: u64, cpus: usize) -> Sim {
        let mut trace = Trace { cpus: cpus as u16, strings: ["tcpip.sys", "nvlddmkm.sys", "C:\\pagefile.sys", "softirq NET_RX", "storport.sys", "virtio4-req.0", "USBXHCI.SYS"].map(String::from).to_vec(), ..Default::default() };
        trace.threads.insert(0, Thread0());
        trace.processes.insert(0, Process { name: "Idle".into(), ..Default::default() });
        Sim {
            now: 1000 * MS,
            rng: Rng(seed),
            linux: false,
            vague: false,
            exact: false,
            code: None, hazy_sleep: false, reasons: false,
            threads: vec![],
            cpus: (0..cpus).map(|_| Cpu::default()).collect(),
            ready: VecDeque::new(),
            locks: (0..16).map(|_| Lock::default()).collect(),
            chans: vec![],
            disks: vec![],
            queue: BinaryHeap::new(),
            seq: 0,
            io: 0,
            trace,
            frames: vec![],
        }
    }
    pub fn disk(&mut self, lanes: usize, seek: Ns, mb_per_s: u64) {
        self.disks.push(Disk { lanes, seek, mb_per_s, stuck: (0, 0), busy: 0, queue: VecDeque::new() });
    }
    pub fn chan(&mut self, cap: usize) -> usize {
        self.chans.push(Chan { cap, items: VecDeque::new(), readers: VecDeque::new(), writers: VecDeque::new() });
        self.chans.len() - 1
    }
    /// A new process; its first thread starts at `at`.
    pub fn process(&mut self, name: &str, kernel: bool) -> Pid {
        let pid = 1000 + 4 * (self.trace.processes.len() as u32);
        self.trace.processes.insert(pid, Process { name: name.into(), path: None, parent: if kernel { 2 } else { 1 } });
        pid
    }
    pub fn thread(&mut self, pid: Pid, prio: i16, at: Ns, brain: Brain) -> usize {
        let i = self.threads.len();
        let tid = 10_000 + 4 * i as u32;
        self.trace.threads.insert(tid, lagcam_core::model::Thread { pid, name: "t".into() });
        self.threads.push(Thread { tid, prio, pinned: None, brain, msg: None, left: 0, then: None, ready: false, on: None, pending_io: 0, answers: 0, awaiting: false, locking: None, again: vec![], fault: None, frame: 0, due: 0 });
        self.at(at.max(self.now), Ev::Timer(i));
        i
    }
    pub fn tid(&self, i: usize) -> Tid {
        self.threads[i].tid
    }
    pub fn pin(&mut self, i: usize, cpu: usize) {
        self.threads[i].pinned = Some(cpu);
    }
    fn at(&mut self, t: Ns, e: Ev) {
        self.seq += 1;
        self.queue.push(Reverse((t, self.seq, e)));
    }
    fn emit(&mut self, kind: Kind) {
        self.trace.events.push(Event { t: self.now, kind });
    }
    fn shown_prio(&self, p: i16) -> i16 {
        if self.linux { 128 - p } else { p }
    }

    pub fn run(&mut self, until: Ns) {
        while let Some(Reverse((t, _, e))) = self.queue.pop() {
            if t > until {
                break;
            }
            self.now = t;
            match e {
                Ev::Cpu(c, gen) if self.cpus[c].gen == gen => self.tick(c),
                Ev::Cpu(..) => {}
                Ev::Timer(i) => self.hardware(i, Waker::Timer),
                Ev::Net(i) => {
                    let module = if self.linux { 3 } else { 0 };
                    let c = self.rng.range(0, self.cpus.len() as u64 - 1) as u16;
                    self.hardware(i, Waker::Driver(module));
                    self.trace.events.push(Event { t: self.now + 15 * US, kind: Kind::Driver { cpu: c, took: 35 * US, module } });
                }
                Ev::Disk(d, id, i) => self.disk_done(d, id, i),
                Ev::Release(c) => {
                    if self.cpus[c].cur.is_none() {
                        self.dispatch(c);
                    }
                }
            }
        }
        self.now = until;
        if !self.linux {
            // Windows is never without small driver routines
            let first = self.trace.events.first().map_or(0, |e| e.t);
            for k in 0..(until - first) / (16 * MS) {
                self.trace.events.push(Event { t: first + (k + 1) * 16 * MS, kind: Kind::Driver { cpu: 0, took: 5 * US, module: 6 } });
            }
        }
        self.trace.events.sort_by_key(|e| e.t);
    }

    // ---- scheduler ----

    fn account(&mut self, c: usize) {
        let from = self.cpus[c].since.max(self.cpus[c].held.min(self.now));
        if let Some(i) = self.cpus[c].cur {
            let ran = self.now.saturating_sub(from);
            self.threads[i].left = self.threads[i].left.saturating_sub(ran);
        }
        self.cpus[c].since = self.now;
    }
    fn plan(&mut self, c: usize) {
        let Some(i) = self.cpus[c].cur else { return };
        self.cpus[c].gen += 1;
        let start = self.now.max(self.cpus[c].held);
        let t = start + self.threads[i].left.min(self.cpus[c].slice.saturating_sub(start).max(US));
        let gen = self.cpus[c].gen;
        self.at(t, Ev::Cpu(c, gen));
    }
    fn tick(&mut self, c: usize) {
        self.account(c);
        let i = self.cpus[c].cur.unwrap();
        if self.threads[i].left == 0 && !self.go_on(i, c) {
            return;
        }
        // time slice over: somebody at least as important waits for this processor?
        if self.now >= self.cpus[c].slice {
            let p = self.threads[i].prio;
            if self.ready.iter().any(|r| self.threads[*r].prio >= p && self.threads[*r].pinned.map_or(true, |x| x == c)) {
                return self.leave(i, c, Off::Runnable);
            }
            self.cpus[c].slice = self.now + 4 * MS;
        }
        self.plan(c);
    }
    /// The thread's step is finished: next one. False if it left the processor.
    fn go_on(&mut self, i: usize, c: usize) -> bool {
        loop {
            if let Some(op) = self.threads[i].then.take() {
                if let Some(off) = self.perform(i, c, op) {
                    self.leave(i, c, off);
                    return false;
                }
            }
            if let Some(op) = self.threads[i].again.pop() {
                if let Op::Cpu(d) = op {
                    self.threads[i].left = d;
                } else {
                    self.threads[i].left = 3 * US;
                    self.threads[i].then = Some(op);
                }
                return true;
            }
            let msg = self.threads[i].msg.take();
            let op = (self.threads[i].brain)(&mut self.rng, self.now, msg);
            if let Op::Cpu(d) = op {
                self.threads[i].left = d.max(US);
                return true;
            }
            self.threads[i].left = 3 * US;
            self.threads[i].then = Some(op);
            return true;
        }
    }
    fn leave(&mut self, i: usize, c: usize, off: Off) {
        self.threads[i].on = None;
        if off == Off::Runnable {
            self.threads[i].ready = true;
            self.ready.push_back(i);
        }
        self.cpus[c].cur = None;
        self.cpus[c].gen += 1;
        self.switch(c, Some((i, off)));
    }
    fn next_for(&mut self, c: usize) -> Option<usize> {
        let mut best: Option<(i16, usize)> = None;
        for (k, r) in self.ready.iter().enumerate() {
            let t = &self.threads[*r];
            if t.pinned.map_or(true, |x| x == c) && best.map_or(true, |b| t.prio > b.0) {
                best = Some((t.prio, k));
            }
        }
        self.ready.remove(best?.1)
    }
    fn switch(&mut self, c: usize, from: Option<(usize, Off)>) {
        let next = if self.cpus[c].held > self.now { None } else { self.next_for(c) };
        let (prev, off) = from.map_or((0, Off::Runnable), |(i, off)| (self.threads[i].tid, off));
        if next.is_none() && from.is_none() {
            return;
        }
        let (tid, prio) = next.map_or((0, 0), |n| (self.threads[n].tid, self.threads[n].prio));
        let next_prio = self.shown_prio(prio);
        self.emit(Kind::Switch { cpu: c as u16, prev, next: tid, off, next_prio });
        if let Some(n) = next {
            self.threads[n].ready = false;
            self.threads[n].on = Some(c);
            self.cpus[c].cur = Some(n);
            self.cpus[c].since = self.now;
            self.cpus[c].slice = self.now + 4 * MS;
            if self.threads[n].left == 0 && self.threads[n].then.is_none() {
                self.threads[n].left = 2 * US;
            }
            self.plan(c);
        }
    }
    fn dispatch(&mut self, c: usize) {
        self.switch(c, None);
    }
    fn hardware(&mut self, i: usize, by: Waker) {
        self.wake_up(i, if self.exact { by } else { Waker::Interrupt });
    }
    fn wake(&mut self, i: usize, by: Option<usize>) {
        self.wake_up(i, by.map_or(Waker::Interrupt, |b| Waker::Thread(self.threads[b].tid)));
    }
    fn wake_up(&mut self, i: usize, by: Waker) {
        let target = self.threads[i].tid;
        self.emit(Kind::Wake { target, by });
        self.threads[i].due = self.now;
        self.threads[i].ready = true;
        self.ready.push_back(i);
        let mine = |c: &usize| self.threads[i].pinned.map_or(true, |x| x == *c);
        let idle = (0..self.cpus.len()).filter(mine).find(|c| self.cpus[*c].cur.is_none() && self.cpus[*c].held <= self.now);
        if let Some(c) = idle {
            return self.dispatch(c);
        }
        let p = self.threads[i].prio;
        let weak = (0..self.cpus.len()).filter(mine).filter(|c| self.cpus[*c].held <= self.now).filter_map(|c| self.cpus[c].cur.map(|x| (self.threads[x].prio, c))).min();
        if let Some((q, c)) = weak {
            if q < p {
                self.account(c);
                let x = self.cpus[c].cur.unwrap();
                // it may be in the middle of its own system call; then it goes first
                if self.threads[x].left > 0 {
                    self.leave(x, c, Off::Runnable);
                }
            }
        }
    }

    // ---- what steps do ----

    fn perform(&mut self, i: usize, c: usize, op: Op) -> Option<Off> {
        let io = Off::Wait(if self.vague { Why::Object } else { Why::Io });
        let object = Off::Wait(Why::Object);
        match op {
            Op::Cpu(_) => None,
            Op::Sleep(d) => {
                self.at(self.now + d.max(US), Ev::Timer(i));
                Some(Off::Wait(if self.hazy_sleep { Why::Object } else { Why::Sleep }))
            }
            Op::Net(d) => {
                self.at(self.now + d, Ev::Net(i));
                Some(object)
            }
            Op::Lock(l) => {
                if self.locks[l].owner.is_none() {
                    self.locks[l].owner = Some(i);
                    return None;
                }
                self.locks[l].queue.push_back(i);
                self.threads[i].locking = Some(l);
                Some(object)
            }
            Op::Unlock(l) => {
                if self.locks[l].owner == Some(i) {
                    self.locks[l].owner = self.locks[l].queue.pop_front();
                    if let Some(n) = self.locks[l].owner {
                        self.threads[n].locking = None;
                        self.wake(n, Some(i));
                    }
                }
                None
            }
            Op::Read { dev, kb, n } => {
                self.threads[i].pending_io = n;
                for _ in 0..n {
                    self.request(i, dev as usize, kb);
                }
                Some(io)
            }
            Op::Fault { swap } => {
                self.threads[i].pending_io = 1;
                self.threads[i].fault = Some((self.now, swap));
                self.request(i, 0, 16);
                Some(Off::Wait(if self.vague { Why::Object } else { Why::PageIn }))
            }
            Op::Send { to, cost, kb, reply } => {
                let m = Msg { from: i, cost, kb, reply };
                if self.chans[to].items.len() >= self.chans[to].cap {
                    self.chans[to].writers.push_back((i, m));
                    return Some(object);
                }
                self.put(to, m, i);
                None
            }
            Op::Recv(ch) => {
                if let Some(m) = self.chans[ch].items.pop_front() {
                    self.threads[i].msg = Some(m);
                    if let Some((w, m)) = self.chans[ch].writers.pop_front() {
                        self.chans[ch].items.push_back(m);
                        self.wake(w, Some(i));
                    }
                    return None;
                }
                self.chans[ch].readers.push_back(i);
                // (a window waits for its messages in another way)
                Some(if self.reasons && self.threads[i].frame == 0 && ch % 4 != 3 { Off::Wait(Why::Queue) } else { object })
            }
            Op::Answer(to) => {
                self.threads[to].answers += 1;
                if self.threads[to].awaiting {
                    self.threads[to].awaiting = false;
                    self.threads[to].answers -= 1;
                    self.wake(to, Some(i));
                }
                None
            }
            Op::Poke { to, answer, by } => {
                let t = &mut self.threads[to];
                let back = if std::mem::take(&mut t.awaiting) {
                    Op::Await
                } else if let Some(l) = t.locking.take() {
                    self.locks[l].queue.retain(|x| *x != to);
                    Op::Lock(l)
                } else {
                    // it is not waiting; whoever wants an answer has it at once
                    self.threads[i].answers += u32::from(answer);
                    return None;
                };
                t.again.push(back);
                if answer {
                    t.again.push(Op::Answer(i));
                }
                t.again.push(Op::Cpu(40 * US));
                match by {
                    Some(by) => self.hardware(to, by),
                    None => self.wake(to, Some(i)),
                }
                None
            }
            Op::Await => {
                if self.threads[i].answers > 0 {
                    self.threads[i].answers -= 1;
                    return None;
                }
                self.threads[i].awaiting = true;
                Some(if self.reasons && self.threads[i].tid % 3 != 0 { Off::Wait(Why::Reply) } else { object })
            }
            Op::DriverHere(d) => {
                self.cpus[c].held = self.now + d;
                self.trace.events.push(Event { t: self.now + d, kind: Kind::Driver { cpu: c as u16, took: d, module: 1 } });
                self.at(self.now + d, Ev::Release(c));
                None
            }
            Op::FrameStart => {
                self.threads[i].frame = self.threads[i].due;
                None
            }
            Op::FrameEnd => {
                self.frames.push((self.threads[i].frame, self.now));
                None
            }
            Op::Exit => Some(Off::Wait(Why::Exited)),
        }
    }
    fn put(&mut self, ch: usize, m: Msg, by: usize) {
        if let Some(r) = self.chans[ch].readers.pop_front() {
            self.threads[r].msg = Some(m);
            self.wake(r, Some(by));
        } else {
            self.chans[ch].items.push_back(m);
        }
    }
    fn request(&mut self, i: usize, d: usize, kb: u32) {
        self.io += 1;
        let (id, tid) = (self.io, self.threads[i].tid);
        self.emit(Kind::IoStart { id, tid, dev: d as u32, bytes: kb * 1024, write: false, file: None });
        self.disks[d].queue.push_back((id, i, kb));
        self.serve(d);
    }
    fn serve(&mut self, d: usize) {
        while self.disks[d].busy < self.disks[d].lanes {
            let Some((id, i, kb)) = self.disks[d].queue.pop_front() else { return };
            self.disks[d].busy += 1;
            let k = &self.disks[d];
            let mut t = k.seek * self.rng.range(60, 140) / 100 + kb as u64 * 1024 * 1000 / k.mb_per_s;
            if self.now + t > k.stuck.0 && self.now < k.stuck.1 {
                t += k.stuck.1 - self.now.max(k.stuck.0);
            }
            self.at(self.now + t, Ev::Disk(d, id, i));
        }
    }
    fn disk_done(&mut self, d: usize, id: u64, i: usize) {
        self.disks[d].busy -= 1;
        self.emit(Kind::IoDone { id, dev: d as u32 });
        self.threads[i].pending_io -= 1;
        if self.threads[i].pending_io == 0 {
            if let Some((from, swap)) = self.threads[i].fault.take() {
                let tid = self.threads[i].tid;
                self.emit(Kind::HardFault { tid, took: self.now - from, file: if swap { Some(2) } else { self.code } });
            }
            self.hardware(i, Waker::Driver(if self.linux { 5 } else { 4 }));
        }
        self.serve(d);
    }
}

#[allow(non_snake_case)]
fn Thread0() -> lagcam_core::model::Thread {
    lagcam_core::model::Thread { pid: 0, name: "Idle".into() }
}
