//! The walk: follow the frozen thread's time, moment by moment, to whoever was behind each moment.
//! docs/ENGINE.md explains the rules in plain words.
use crate::index::*;
use crate::model::*;

const DEPTH: u8 = 24;
/// Upper bound on the pieces of time looked at, so that no recording can keep us busy for long.
const STEPS: u32 = 400_000;
/// Others doing the same thing before the trouble started are less suspicious than newcomers.
const USUAL_WINDOW: Ns = 3_000_000_000;
const MS: Ns = 1_000_000;

/// Whoever can appear in a chain.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Actor {
    Prog(Prog),
    Driver(Str),
    /// A file of somebody else's inside the frozen program.
    AddOn(Str),
    Disk(u32),
    Memory,
    Network,
    System,
    Nobody,
}

/// One step of a chain. Steps form a tree with the frozen program at the root.
pub struct Step {
    pub up: usize,
    pub who: Actor,
    pub how: How,
    /// Time that ends here.
    pub own: f64,
    /// Part of it that no event in the recording proves.
    pub guess: f64,
    /// Part of it where the events are clear but could still have another meaning. Good for "likely", not for "certain".
    pub soft: f64,
}

/// How often one program turned to another first, and the other way round.
#[derive(Default, Clone, Copy, Debug)]
struct Pair {
    came: f64,
    went: f64,
    /// How long its questions usually took when the helper had nothing else to do: sum and number, before the stall.
    cost: f64,
    times: f64,
    /// The same for questions that came alone, long after the answer before them. In a pile of questions nobody can tell
    /// whether each is dear or the helper is slow.
    lone_cost: f64,
    lone: f64,
    /// How many of its questions it waited for.
    waited: f64,
}
#[derive(Default)]
struct Relations {
    with: Map<Prog, Pair>,
    came: f64,
    went: f64,
}

struct Client {
    prog: Prog,
    th: Th,
    ns: f64,
    answers: usize,
    /// How sure it is that the helper works for it, and not the other way round.
    trust: f64,
    /// How much its answers prove.
    weight: f64,
    /// More than this its questions never cost, judging by earlier ones.
    most: f64,
    /// More than one of its threads got answers.
    several: bool,
    /// Answers it got while the asker waited for a single one.
    inside: usize,
}

/// How fast a disk answers when nothing is wrong.
#[derive(Clone, Copy)]
struct Speed {
    seek: f64,
    per_byte: f64,
}

/// Why we look at a thread: `asker` waits for it until `until`.
#[derive(Clone, Copy)]
struct Quest {
    asker: Th,
    since: Ns,
    until: Ns,
    depth: u8,
    /// Believe in clients only if they came back again and again.
    strict: bool,
    /// The thread we look at only passes things on (see `passes_on`): its waiting is the waiting of `owner`.
    owner: Th,
    owner_depth: u8,
    /// Was this wait one of many answers?
    many: Many,
}

/// Somebody waited for the same helper again and again during the stall, and no single answer took most of the time.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Many {
    /// No: one late answer.
    No,
    /// A program in between asked that often. Its fault, the helper's, or did somebody order all that? We cannot tell.
    Theirs,
    /// The frozen program asked that often. How well that explains the time: 0 a guess, 1 soft, 2 clear.
    Ours(u8),
}

/// A wait that went on although `th` was woken in between: who ended it in the end, and from when to when it lasted.
struct Real {
    by: Th,
    from: Ns,
    to: Ns,
    sure: bool,
}

/// Zero: proven. Otherwise the line of this file that says why not, so that a log can tell which rule was in doubt.
#[derive(Clone, Copy)]
struct Doubt(u32);

impl Doubt {
    #[track_caller]
    fn here() -> Doubt {
        Doubt(std::panic::Location::caller().line())
    }
}

impl std::ops::BitOrAssign<bool> for Doubt {
    #[track_caller]
    fn bitor_assign(&mut self, doubtful: bool) {
        if doubtful && self.0 == 0 {
            *self = Doubt::here();
        }
    }
}

/// Whose code a thread was in.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Code {
    Own,
    /// Somebody else's file, and whether it was clearly called to do something, or may only stand in between.
    AddOn(Str, bool),
    /// Somebody else's file was there, but whether it did anything does not show.
    Unclear,
    /// No file at all: .NET, a packed program, or the stack was cut off.
    NoFile,
}

/// The bottom of Windows: whoever sits right under it only passes on what Windows itself wanted there.
const BASE: [&str; 5] = ["kernelbase.dll", "kernel32.dll", "win32u.dll", "ucrtbase.dll", "msvcrt.dll"];
/// Parts of Windows that call add-ons: window hooks, right-click entries, input methods, sounds, printers.
const CALLS_ADD_ONS: [&str; 15] = [
    "user32.dll", "msctf.dll", "imm32.dll", "shell32.dll", "ole32.dll", "combase.dll", "comctl32.dll", "comdlg32.dll", "windows.storage.dll", "explorerframe.dll",
    "shlwapi.dll", "propsys.dll", "winspool.drv", "winmm.dll", "oleaut32.dll",
];
/// They ask an input method, and never sleep themselves.
const INPUT: [&str; 2] = ["msctf.dll", "imm32.dll"];

/// The switch for `keeps_coming`: with `false` such a window gets "not sure" as before. It has not proven itself on real Windows yet.
const KEEPS_COMING: bool = true;
/// The one who ends the wait of a window last may be named (`Likely` at most) although others woke the window before that and
/// nothing shows a question to him. Not yet counted on real Windows; `false` makes it "not sure".
const LAST_OF_SEVERAL: bool = true;

/// Why a thread that was ready could have had a processor, although it did not get one.
enum Held {
    No,
    /// one did nothing
    Idle,
    /// its own one was given to equals who had just had their turn, or came later
    Overtaken,
    /// all of them worked for somebody less important at the same time
    Everywhere,
    /// somebody less important was given one meanwhile, or had it for longer than any slice
    Chosen,
    /// somebody less important went on with the slice he had begun before
    GoesOn,
}

/// The frozen thread was refused a file from `from` to `to`; proven is only the middle.
#[derive(Clone, Copy)]
struct Refusal {
    from: Ns,
    sure: (Ns, Ns),
    to: Ns,
    holder: Th,
    /// The usual pause between two tries.
    usual: Ns,
}

pub struct Blame<'a> {
    ix: &'a Index<'a>,
    me: Prog,
    /// Our own program: it asks every window whether it still answers, and nothing else.
    ours: Vec<Prog>,
    /// During the stall a program had to wait until a page of memory was free. (Threads of Windows itself rest that way on a
    /// healthy computer: measured by the reader's tests.)
    no_page: bool,
    from: Ns,
    to: Ns,
    paging_programs: Option<Vec<Prog>>,
    /// Who clearly took most of the memory lately.
    grower: Option<Prog>,
    swapping: Map<Prog, bool>,
    /// How long the windows waited for somebody who was only the last of several to wake them (`LAST_OF_SEVERAL`).
    pub last_of_several: f64,
    /// How long a wait went on past somebody who keeps coming (`KEEPS_COMING`).
    pub kept_coming: f64,
    /// Which of the programs that were started a moment ago have been reading their files ever since?
    starting: std::cell::RefCell<Map<Pid, bool>>,
    pub steps: Vec<Step>,
    child: Map<(usize, Actor, How), usize>,
    /// Thread that did the most in a step, to name a process.
    pub hands: Map<Actor, Map<Th, f64>>,
    guessing: Doubt,
    /// How much time each doubt spoiled, by the line of this file where it arose.
    pub doubts: Map<u32, f64>,
    budget: u32,
    relations: Map<Prog, Relations>,
    speeds: Map<u32, (Speed, Speed)>,
    /// How long requests of a kind (disk, writing, size) take while nobody else wants anything from the disk.
    alone: Map<(u32, bool, u32), Option<f64>>,
    /// Per disk: what everybody wanted from it during the stall, in bytes and in time of the disk.
    loads: Map<u32, Vec<(Actor, f64, f64)>>,
    refusals: Vec<Refusal>,
    /// Own time of the frozen thread by whose code it was in (`None`: its own), as far as anybody looked.
    inside: Map<Option<Str>, f64>,
    /// ... and own time for which there is no stack: all, guessed, soft.
    unseen: Map<(usize, Actor, How), (f64, f64, f64)>,
    soft: bool,
    pokers: Map<(Th, Prog), bool>,
    /// The time in question was slept, not worked.
    asleep: bool,
    /// ... in one piece that takes up most of the wait we look at.
    long_sleep: bool,
    /// Clients of a helper in a stretch of time, once found.
    clients: Map<(Th, Th, Ns, Ns, bool), (Vec<(Th, f64, f64)>, f64, f64)>,
    many: Map<(Th, Prog), Many>,
    /// Who started all the short-lived processes of a program.
    parents: Map<Prog, Prog>,
    bosses: Map<(Th, u32), (Actor, Th, bool)>,
    /// The first thread of a program that was started during the recording, and when: to start somebody is no question.
    born: Map<Th, Ns>,
    /// Per program: how new its processor use is, 0.3 (as always) to 1 (only now).
    fresh: Map<Prog, f64>,
}

fn len(a: Ns, b: Ns) -> f64 {
    b.saturating_sub(a) as f64
}

impl<'a> Blame<'a> {
    pub fn new(ix: &'a Index<'a>, victim: Th, from: Ns, to: Ns, ours: Vec<Prog>) -> Blame<'a> {
        let me = ix.prog(victim);
        let mut b = Blame {
            ix,
            me,
            ours,
            no_page: ix.runs.iter().any(|r| r.end == End::Wait(Why::NoMemory) && ix.sort(r.th) == Sort::User && r.b >= from.saturating_sub(MS) && r.b < to),
            from,
            to,
            paging_programs: None,
            grower: crate::biggest(ix.trace, 0).and_then(|n| ix.programs.iter().position(|p| p.name.eq_ignore_ascii_case(&n))).map(|p| p as Prog),
            swapping: Map::default(),
            last_of_several: 0.0,
            kept_coming: 0.0,
            starting: Default::default(),
            steps: vec![Step { up: 0, who: Actor::Prog(me), how: How::Unknown, own: 0.0, guess: 0.0, soft: 0.0 }],
            child: Map::default(),
            hands: Map::default(),
            guessing: Doubt(0),
            doubts: Map::default(),
            budget: STEPS,
            relations: Map::default(),
            speeds: Map::default(),
            alone: Map::default(),
            loads: Map::default(),
            refusals: vec![],
            inside: Map::default(),
            unseen: Map::default(),
            clients: Map::default(),
            many: Map::default(),
            parents: Map::default(),
            soft: false,
            pokers: Map::default(),
            asleep: false,
            long_sleep: false,
            bosses: Map::default(),
            born: Map::default(),
            fresh: Map::default(),
        };
        b.compare_with_before(from, to);
        b.find_parents();
        b.find_births();
        let q = Quest { asker: NOBODY, since: from, until: to, depth: 0, strict: false, owner: NOBODY, owner_depth: 0, many: Many::No };
        b.find_refusals(victim);
        b.walk(victim, from.max(ix.start), to.min(ix.end), 0, q);
        b.settle();
        b
    }

    // ---- writing down ------------------------------------------------------------------

    fn step(&mut self, at: usize, who: Actor, how: How) -> usize {
        if self.steps[at].who == who {
            return at;
        }
        let steps = &mut self.steps;
        *self.child.entry((at, who, how)).or_insert_with(|| {
            steps.push(Step { up: at, who, how, own: 0.0, guess: 0.0, soft: 0.0 });
            steps.len() - 1
        })
    }

    fn charge(&mut self, at: usize, th: Th, ns: f64) {
        if !(ns > 0.0) {
            return;
        }
        self.steps[at].own += ns;
        if self.guessing.0 != 0 {
            self.steps[at].guess += ns;
            *self.doubts.entry(self.guessing.0).or_default() += ns;
        }
        if self.soft {
            self.steps[at].soft += ns;
        }
        if th < SPECIAL {
            *self.hands.entry(self.steps[at].who).or_default().entry(th).or_default() += ns;
        }
    }

    /// Time the frozen program spent on itself.
    fn charge_me(&mut self, at: usize, how: How, ns: f64) {
        let steps = &mut self.steps;
        let n = *self.child.entry((at, Actor::Prog(self.me), how)).or_insert_with(|| {
            steps.push(Step { up: at, who: Actor::Prog(self.me), how, own: 0.0, guess: 0.0, soft: 0.0 });
            steps.len() - 1
        });
        self.charge(n, NOBODY, ns);
    }

    fn lost_track(&mut self, at: usize, ns: f64) {
        let n = self.step(at, Actor::Nobody, How::Unknown);
        self.charge(n, NOBODY, ns);
    }

    fn actor(&self, th: Th) -> Actor {
        match self.ix.sort(th) {
            Sort::User => Actor::Prog(self.ix.prog(th)),
            Sort::Kernel | Sort::Relay | Sort::Idle => Actor::System,
            Sort::Stranger if self.ix.prog(th) == self.me => Actor::Prog(self.me),
            Sort::Stranger => Actor::Nobody,
        }
    }

    // ---- the walk ----------------------------------------------------------------------

    /// What was `th` doing from `a` to `b`? Every moment goes to somebody.
    fn walk(&mut self, th: Th, a: Ns, b: Ns, at: usize, q: Quest) {
        let ix = self.ix;
        let Some(me) = ix.threads.get(th as usize) else { return self.lost_track(at, len(a, b)) };
        let was = self.guessing;
        self.guessing |= me.odd.iter().rev().take(1000).any(|o| o.0 < b && o.1 > a);
        self.follow(me, th, a, b, at, q);
        self.guessing = was;
    }

    fn follow(&mut self, me: &Thr, th: Th, a: Ns, b: Ns, at: usize, q: Quest) {
        let ix = self.ix;
        let mut k = me.runs.partition_point(|r| ix.runs[*r as usize].b <= a);
        let mut t = a;
        while t < b {
            if self.budget == 0 || q.depth > DEPTH {
                return self.lost_track(at, len(t, b));
            }
            self.budget -= 1;
            let run = me.runs.get(k).map(|r| ix.runs[*r as usize]);
            match run {
                Some(r) if r.a <= t => {
                    let e = r.b.min(b);
                    if e > t {
                        self.running(th, r, t, e, at, q);
                        t = e;
                    }
                    k += 1;
                }
                _ => {
                    let e = run.map_or(ix.end, |r| r.a).min(b);
                    if e <= t {
                        return self.lost_track(at, len(t, b));
                    }
                    self.gap(th, k, t, e, at, q);
                    t = e;
                }
            }
        }
    }

    fn running(&mut self, th: Th, r: Run, a: Ns, b: Ns, at: usize, q: Quest) {
        let mut stolen = 0.0;
        for (x, y, module) in self.ix.driver_on(r.cpu as usize, a, b) {
            stolen += len(x, y);
            let n = self.step(at, self.routine(module), How::DriverHeldCpu);
            self.charge(n, NOBODY, len(x, y));
        }
        // Woken although it seems to run: it had left the processor meanwhile, and that is missing.
        let w = &self.ix.threads[th as usize].woken;
        let k = w.partition_point(|w| self.ix.wakes[*w as usize].t <= r.a.saturating_add(MS / 5));
        let was = self.guessing;
        self.guessing |= self.ix.blind_for_drivers() || w.get(k).is_some_and(|w| self.ix.wakes[*w as usize].t.saturating_add(MS / 5) < r.b);
        if self.ix.prog(th) == self.me && q.owner == NOBODY { self.compute(th, r, a, b, len(a, b) - stolen, at, q) } else { self.own(th, a, b, len(a, b) - stolen, How::OwnWork, at, q) }
        self.guessing = was;
    }

    fn routine(&self, module: Str) -> Actor {
        let m = self.ix.text(module).to_lowercase();
        if m.starts_with("ntoskrnl") || m.starts_with("ntkrnl") || m.starts_with("hal.") || m.is_empty() { Actor::System } else { Actor::Driver(module) }
    }

    /// Between run `k-1` and run `k` the thread was off the processor; we look at `a..b` of that.
    fn gap(&mut self, th: Th, k: usize, a: Ns, b: Ns, at: usize, q: Quest) {
        let ix = self.ix;
        let runs = &ix.threads[th as usize].runs;
        let before = k.checked_sub(1).map(|k| ix.runs[runs[k] as usize]);
        let after = runs.get(k).map(|r| ix.runs[*r as usize]);
        let g0 = before.map_or(ix.start, |r| r.b);
        let g1 = after.map_or(ix.end, |r| r.a);
        let end = before.map_or(End::Unseen, |r| r.end);
        if end == End::Ready {
            return self.ready(th, before, after, a, b, at);
        }
        if end == End::Wait(Why::Exited) {
            return self.lost_track(at, len(a, b));
        }
        let why = if let End::Wait(w) = end { w } else { Why::Unknown };
        let wake = self.woken(th, g0, g1, before.map_or(g0, |r| r.a));
        let own_io = wake.is_none() && after.is_some() && matches!(why, Why::Io | Why::PageIn);
        // Nobody goes on after a wait without having been woken. Without a wake-up something is missing in the
        // recording, and nobody can say what happened meanwhile. Only an own disk request can still explain it.
        let known = wake.is_some() || own_io;
        let tw = wake.map_or(g1, |w| w.t.max(g0));
        if a < tw.min(b) {
            let by = wake.map_or(INTERRUPT, |w| w.by);
            // Woken only to go: somebody ended the program. That ends every wait and says nothing about its reason.
            if wake.is_some_and(|w| w.by < SPECIAL && !self.others_live_on(th, w) && self.only_exits(th, k, q.depth == 0, ix.prog(w.by) != ix.prog(th))) {
                return if why == Why::Sleep { self.sleep(th, g0, tw, a, b.min(tw), at, q) } else { self.lost_track(at, len(a, b)) };
            }
            let was = self.guessing;
            self.guessing |= wake.is_none() || wake.is_some_and(|w| w.odd);
            // a closer look shows every single pause of the frozen thread
            let seen = known && q.depth == 0 && q.owner == NOBODY && by >= SPECIAL && self.seen(th, by, a, tw.min(b), tw);
            let real = if known && !seen { self.goes_on(th, k) } else { None };
            if why == Why::Window && real.as_ref().is_some_and(|r| r.sure) && self.keeps_coming(th, by) {
                self.kept_coming += len(a, tw.min(b));
            }
            let real = if real.is_none() && known && why == Why::Window { self.goes_on_after_ours(th, by, g0, tw) } else { real };
            if let Some(real) = real {
                // only a poke: the wait went on afterwards
                self.guessing |= !real.sure;
                self.waiting(th, why, real.by, real.from, real.to, a, tw.min(b), at, q);
            } else if known {
                self.waiting(th, why, by, g0, tw, a, tw.min(b), at, q);
            } else {
                self.guess(th, k, a, tw.min(b), at, q);
            }
            self.guessing = was;
        }
        // woken twice without a run in between: it did run, and that is missing
        let again = wake.and_then(|_| {
            let w = &ix.threads[th as usize].woken;
            w[..w.partition_point(|w| ix.wakes[*w as usize].t < g1)].last().map(|w| ix.wakes[*w as usize].t)
        }).filter(|t| *t > tw.saturating_add(MS / 10));
        if let Some(t) = again {
            let (x, y) = (tw.max(a), t.min(b));
            if x < y {
                self.lost_track(at, len(x, y));
            }
            if t.max(a) < b {
                self.ready(th, before, after, t.max(a), b, at);
            }
            return;
        }
        if tw.max(a) < b {
            self.ready(th, before, after, tw.max(a), b, at);
        }
    }

    /// The wait before run `k` was ended, but `th` only said a word and went on waiting. For whom does it really wait?
    /// A window that waits for another one wakes up for every message, answers it, and goes on with the same wait.
    /// `None`: it is no such wait. Two waits one after the other look much alike (first one lock, then the next), so
    /// something must show that it is a single one: whoever ends it had been asked before it began, or
    /// the others were answered, which means that they wanted something from `th` and not the other way round.
    fn goes_on(&mut self, th: Th, k: usize) -> Option<Real> {
        let first = (0..k).rev().take(2_000).find(|j| self.poke(th, *j).is_none()).map_or(0, |j| j + 1);
        // (before the stall a window sits at its messages: that looks the same, and is no part of this wait)
        let runs = &self.ix.threads[th as usize].runs;
        let sat = runs.partition_point(|r| self.ix.runs[*r as usize].b <= self.from.saturating_add(MS / 5));
        let window = |j: usize| self.ix.runs[runs[j] as usize].end == End::Wait(Why::Window);
        let guest = k > 0 && window(k - 1) && self.woken(th, self.ix.runs[runs[k - 1] as usize].b, self.ix.runs[runs[k] as usize].a, self.ix.runs[runs[k - 1] as usize].a).is_some_and(|w| self.keeps_coming(th, w.by));
        let first = if guest && sat > first && sat <= k && window(sat - 1) { sat } else { first };
        // the run in which the wait began is `first - 1`; pokes are the runs from `first` on
        // (whatever it did after the stall was no part of the wait, however alike it looks)
        let over = |j: usize| self.ix.runs[self.ix.threads[th as usize].runs[j] as usize].b >= self.to;
        let last = (k..self.ix.threads[th as usize].runs.len()).take(2_000).find(|j| over(*j) || self.poke(th, *j).is_none())?;
        if first == 0 || first > k {
            return None;
        }
        let ix = self.ix;
        let runs = &ix.threads[th as usize].runs;
        let run = |k: usize| ix.runs[runs[k] as usize];
        let began = run(first - 1);
        let End::Wait(_) = began.end else { return None };
        let ended = |k: usize| self.woken(th, run(k - 1).b, run(k).a, run(k - 1).a).filter(|w| !w.odd);
        // whom did it ask just before?
        let w = &ix.threads[th as usize].wakes;
        let n = w.partition_point(|w| ix.wakes[*w as usize].t <= began.b);
        let asked = n.checked_sub(1).map(|n| ix.wakes[w[n] as usize]).filter(|x| x.t >= began.a && began.b.saturating_sub(x.t) < MS / 2).map(|x| ix.prog(x.target));
        let from = began.b;
        // (a window answers whoever sends it something: if that one had just woken it, this was the answer, and no question)
        let sender = first.checked_sub(2).and_then(|k| self.woken(th, run(k).b, began.a, run(k).a)).filter(|w| w.by < SPECIAL).map(|w| ix.prog(w.by));
        let asked = asked.filter(|p| began.end != End::Wait(Why::Window) || Some(*p) != sender);
        // (we ask every window whether it still answers: what it tells us is no question)
        if let Some(asked) = asked.filter(|p| ix.programs[*p as usize].sort == Sort::User && !self.ours.contains(p)) {
            // (what looked like a question to it may have been our answer: then it did not have to work on anything)
            let idle = |w: &Wake| began.end == End::Wait(Why::Window) && self.sat_at_its_messages(w.by, th, from, w.t);
            if let Some(w) = (k..=last).filter_map(ended).find(|w| w.by < SPECIAL && ix.prog(w.by) == asked && !idle(w)) {
                // the end is here: nothing special
                return (ended(k).is_none_or(|x| x.t != w.t)).then_some(Real { by: w.by, from, to: w.t, sure: true });
            }
        }
        if last == k {
            return None;
        }
        let end = ended(last)?;
        let here = ended(k)?;
        if end.by < SPECIAL && here.by < SPECIAL && ix.prog(end.by) == ix.prog(here.by) {
            return None;
        }
        // If yet another program woke it in between, that one may have been the answer, and the last one a passer-by. (An answer
        // comes once: whoever woke it three times or more during this wait is none.)
        let mut others: Vec<(Prog, u32)> = vec![];
        for w in (k..last).filter_map(ended).filter(|w| w.by < SPECIAL && !self.passes_on(w.by)) {
            let p = ix.prog(w.by);
            match others.iter_mut().find(|o| o.0 == p) {
                Some(o) => o.1 += 1,
                None => others.push((p, 1)),
            }
        }
        let is = |x: &Wake, p: Prog| x.by < SPECIAL && ix.prog(x.by) == p;
        let rival = others.iter().any(|(p, n)| *n < 3 && !is(&here, *p) && !is(&end, *p) && !self.ours.contains(p) && !self.keeps_coming(th, ix.programs[*p as usize].threads[0]));
        // (Somebody it had asked before is no poker: that was an answer, and the next question to him.)
        let answered = (k..last).all(|j| self.poke(th, j) == Some(true));
        // Our own question ends no wait: we hold nothing and answer nobody.
        if here.by < SPECIAL && self.ours.contains(&ix.prog(here.by)) && !(end.by < SPECIAL && self.ours.contains(&ix.prog(end.by))) {
            return Some(Real { by: end.by, from, to: end.t, sure: !rival && (end.by >= SPECIAL || self.steady(end.by, from.max(self.from), end.t)) });
        }
        // It waits for a window, not for a lock, and is woken by somebody who often turns to it and whom it never asked
        // for anything: whoever moves the mouse, or asks whether it still answers. (Had that one been stuck itself all
        // the time, it may have been the one that did not answer.)
        // Nor is it an answer if that one sat at its own messages meanwhile: a question of ours would have come first.
        if began.end == End::Wait(Why::Window) && here.by < SPECIAL && ix.prog(here.by) != ix.prog(th)
            && (self.only_comes(th, here.by) && !self.steady(here.by, from.max(self.from), here.t) || self.sat_at_its_messages(here.by, th, from, here.t)) {
            return Some(Real { by: end.by, from, to: end.t, sure: !rival && self.steady(end.by, from.max(self.from), end.t) });
        }
        // Whoever kept sending it something before the stall does so now too.
        if guest && !(end.by < SPECIAL && self.keeps_coming(th, end.by)) {
            return Some(Real { by: end.by, from, to: end.t, sure: !rival && self.steady(end.by, from.max(self.from), end.t) });
        }
        let passed_on = here.by >= SPECIAL || self.passes_on(here.by) || ix.sort(here.by) != Sort::User;
        if answered {
            return Some(Real { by: end.by, from, to: end.t, sure: !rival && self.steady(end.by, from, end.t) });
        }
        // A wait for one and then a wait for another, or a poke in the middle of one? If what comes after it is long, it matters.
        let rest = len(here.t, end.t.min(self.to));
        if rest < 2e6 || rest < 0.02 * len(self.from, self.to) || here.by < SPECIAL && self.asked(th, here.by, from, here.t) {
            return None;
        }
        Some(if passed_on || self.poke(th, k) == Some(true) { Real { by: end.by, from, to: end.t, sure: false } } else { Real { by: here.by, from, to: here.t, sure: false } })
    }

    /// Is `by` a part of Hitchhound, and `th` is not?
    fn only_we(&self, th: Th, by: Th) -> bool {
        by < SPECIAL && self.ours.contains(&self.ix.prog(by)) && self.ix.prog(by) != self.ix.prog(th)
    }

    /// The window `th` waited for another one from `from` on, and at `tw` we asked it whether it still answers. That ends no wait,
    /// even if it had more to do then than to answer us (it works off whatever has come in). Who ended it later?
    fn goes_on_after_ours(&self, th: Th, by: Th, from: Ns, tw: Ns) -> Option<Real> {
        let ix = self.ix;
        if !self.only_we(th, by) {
            return None;
        }
        let me = &ix.threads[th as usize];
        let run = |k: usize| me.runs.get(k).map(|r| ix.runs[*r as usize]);
        let first = me.runs.partition_point(|r| ix.runs[*r as usize].b <= tw);
        for k in (first..me.runs.len()).take(2_000) {
            let (r, next) = (run(k)?, run(k + 1)?);
            match r.end {
                End::Ready => continue,
                End::Wait(Why::Window) if r.b < self.to => {}
                _ => return None,
            }
            let end = self.woken(th, r.b, next.a, r.a).filter(|w| !w.odd)?;
            if end.by < SPECIAL && !self.ours.contains(&ix.prog(end.by)) && !self.passes_on(end.by) {
                return Some(Real { by: end.by, from, to: end.t, sure: self.steady(end.by, from.max(self.from), end.t) });
            }
        }
        None
    }

    /// Did `th` do one and the same thing from `a` to `b`: one long sleep, one long wait, or computing without a break?
    /// After every poke we queue up anew, so somebody may have come in between who did not hold us up for the whole time.
    /// Whoever lives a life of its own meanwhile, with many short sleeps and waits, is such a one.
    fn steady(&self, th: Th, a: Ns, b: Ns) -> bool {
        if th >= SPECIAL {
            return false;
        }
        let ix = self.ix;
        let runs = &ix.threads[th as usize].runs;
        let k = runs.partition_point(|r| ix.runs[*r as usize].b <= a);
        let mut before = k.checked_sub(1).map(|k| ix.runs[runs[k] as usize]);
        let (mut longest, mut busy) = (0.0f64, a);
        for r in runs[k..].iter().take(5_000).map(|r| ix.runs[*r as usize]).take_while(|r| r.a < b) {
            if before.is_none_or(|p| matches!(p.end, End::Wait(_))) {
                longest = longest.max(len(before.map_or(a, |p| p.b).max(a), r.a));
                busy = r.a.max(a);
            }
            longest = longest.max(len(busy, r.b.min(b)));
            before = Some(r);
        }
        longest >= 0.9 * len(a, b)
    }

    /// Did the window thread `x` wait for its next message at some moment of `a..b`, and somebody else than `asker` or one it had
    /// asked itself ended that? A window answers what others ask it before it waits for the next message.
    fn sat_at_its_messages(&self, x: Th, asker: Th, a: Ns, b: Ns) -> bool {
        let ix = self.ix;
        let them = &ix.threads[x as usize];
        let k = them.runs.partition_point(|r| ix.runs[*r as usize].b <= a).saturating_sub(1);
        them.runs[k..].windows(2).take(5_000).map(|w| (ix.runs[w[0] as usize], ix.runs[w[1] as usize])).take_while(|(r, _)| r.b < b).any(|(r, next)| {
            if r.end != End::Wait(Why::Window) || next.a > b || next.a <= a {
                return false;
            }
            let Some(w) = self.woken(x, r.b, next.a, r.a).filter(|w| !w.odd) else { return false };
            let told = &them.wakes[them.wakes.partition_point(|w| ix.wakes[*w as usize].t < r.a)..];
            let told = |p: Prog| told.iter().map(|w| ix.wakes[*w as usize]).take_while(|w| w.t <= r.b).any(|w| ix.prog(w.target) == p);
            w.by >= SPECIAL || ix.prog(w.by) != ix.prog(asker) && !told(ix.prog(w.by))
        })
    }

    /// Did the program of `by` send the window `th` something at least three times before the stall? Then the window still
    /// answered, so it sat at its messages, and whoever woke it wanted something from it. And `th` never turned to that program
    /// of its own accord, only in answer: so it had no question there. It must keep its rhythm during the stall.
    fn keeps_coming(&self, th: Th, by: Th) -> bool {
        let ix = self.ix;
        if !KEEPS_COMING || by >= SPECIAL || ix.prog(by) == ix.prog(th) || ix.sort(by) != Sort::User {
            return false;
        }
        let (me, p) = (&ix.threads[th as usize], ix.prog(by));
        let end = me.runs.partition_point(|r| ix.runs[*r as usize].a < self.to);
        // when it came, the latest first; how often before the stall
        let (mut times, mut came) = (vec![], 0);
        for k in (1..end).rev().take(5_000) {
            let (before, r) = (ix.runs[me.runs[k - 1] as usize], ix.runs[me.runs[k] as usize]);
            let by_them = before.end != End::Ready && self.woken(th, before.b, r.a, before.a).is_some_and(|w| w.by < SPECIAL && ix.prog(w.by) == p);
            let n = me.wakes.partition_point(|w| ix.wakes[*w as usize].t < r.a);
            if !by_them && me.wakes[n..].iter().map(|w| ix.wakes[*w as usize]).take_while(|w| w.t <= r.b).any(|w| ix.prog(w.target) == p) {
                return false;
            }
            if by_them {
                times.push(r.a);
                came += (before.end == End::Wait(Why::Window) && r.b <= self.from) as u32;
            }
        }
        // If it falls silent during the stall, it may have been stuck itself, and be the one that did not answer.
        // (One time left out is no silence: it may have come while the window was at work.)
        let gap = |inside: bool| times.windows(2).filter(|w| (w[0] > self.from) == inside).map(|w| w[0] - w[1]).max().unwrap_or(0);
        came >= 3 && gap(true) <= gap(false) * 5 / 2
    }

    /// Has the program of `by` turned to that of `th` again and again, and never the other way round?
    fn only_comes(&mut self, th: Th, by: Th) -> bool {
        let (me, other) = (self.ix.prog(th), self.ix.prog(by));
        self.serves(me, other);
        me != other && self.relations.get(&me).and_then(|r| r.with.get(&other)).is_some_and(|x| x.came >= 3.0 && x.went == 0.0)
    }

    /// Did `th` do nothing in its run `k` but take note of something and go back to waiting? `Some(true)`: it answered
    /// the one that had woken it, and nobody else.
    fn poke(&self, th: Th, k: usize) -> Option<bool> {
        let ix = self.ix;
        let me = &ix.threads[th as usize];
        let run = |k: usize| ix.runs[me.runs[k] as usize];
        let (before, r) = (run(k.checked_sub(1)?), run(k));
        let same = matches!((before.end, r.end), (End::Wait(x), End::Wait(y)) if x == y && matches!(x, Why::Object | Why::Queue | Why::Reply | Why::Window | Why::Lock | Why::Unknown));
        if !same || r.b.saturating_sub(r.a) > 2 * MS || k + 1 >= me.runs.len() {
            return None;
        }
        let inside = |l: &[u32], t: &dyn Fn(u32) -> Ns| { let n = l.partition_point(|i| t(*i) < r.a); l[n..].iter().take_while(|i| t(**i) <= r.b).count() };
        if inside(&me.ios, &|i| ix.ios[i as usize].a) > 0 || me.faults.iter().rev().take(200).any(|f| f.1 >= r.a && f.0 <= r.b) {
            return None;
        }
        let by = self.woken(th, before.b, r.a, before.a)?.by;
        let n = me.wakes.partition_point(|w| ix.wakes[*w as usize].t < r.a);
        let mut told = me.wakes[n..].iter().map(|w| ix.wakes[*w as usize]).take_while(|w| w.t <= r.b).peekable();
        if told.peek().is_none() {
            return Some(false);
        }
        (by < SPECIAL && ix.prog(by) != ix.prog(th) && told.all(|w| w.target == by)).then_some(true)
    }

    /// Who ended the wait `g0..g1`? The first wake-up counts; one that raced with falling asleep is accepted too.
    fn woken(&self, th: Th, g0: Ns, g1: Ns, run_start: Ns) -> Option<Wake> {
        let ix = self.ix;
        let w = &ix.threads[th as usize].woken;
        let k = w.partition_point(|w| ix.wakes[*w as usize].t <= g0);
        if let Some(x) = w.get(k).map(|w| ix.wakes[*w as usize]).filter(|x| x.t <= g1.saturating_add(20_000)) {
            return Some(Wake { t: x.t.min(g1), ..x });
        }
        let x = ix.wakes[w[k.checked_sub(1)?] as usize];
        (x.t > run_start && x.t.saturating_add(MS / 5) >= g0).then_some(Wake { t: g0, ..x })
    }

    #[allow(clippy::too_many_arguments)]
    fn waiting(&mut self, th: Th, why: Why, by: Th, g0: Ns, tw: Ns, a: Ns, b: Ns, at: usize, q: Quest) {
        let was = self.guessing;
        let usual = why == Why::Window && by < SPECIAL && self.usually_asks(th, by);
        if why == Why::Window {
            let (doubtful, others_before) = self.may_not_be_the_answer(th, by, usual, g0, tw);
            self.guessing |= doubtful;
            self.guessing |= others_before && !LAST_OF_SEVERAL;
            if others_before && !doubtful {
                self.last_of_several += len(a, b);
            }
        }
        self.waited(th, why, by, g0, tw, a, b, at, q);
        self.guessing = was;
    }

    #[allow(clippy::too_many_arguments)]
    fn waited(&mut self, th: Th, why: Why, by: Th, g0: Ns, tw: Ns, a: Ns, b: Ns, at: usize, q: Quest) {
        let ix = self.ix;
        let me = &ix.threads[th as usize];
        if why == Why::NoMemory {
            // whoever ended it gave a page back; that there was none is the reason
            let n = self.step(at, Actor::Memory, How::AteMemory);
            return self.charge(n, NOBODY, len(a, b));
        }
        if why == Why::Quota || why == Why::Lock && by >= SPECIAL {
            // The system rations its processor time: nobody else robbed it. And only a thread hands over a lock: here the clock
            // let it look again, and it is not known who has it.
            return self.lost_track(at, len(a, b));
        }
        // Our own question ends no wait, and whatever we waited for has nothing to do with it. For whom it waited is not known then.
        if why == Why::Window && self.only_we(th, by) {
            return self.lost_track(at, len(a, b));
        }
        // the closer look saw it wait inside the part of Windows that fetches files from other computers
        if q.depth == 0 && q.owner == NOBODY && (by >= SPECIAL || ix.sort(by) == Sort::Kernel) && self.stack_of_wait(th, tw).is_some_and(|s| self.far_file(s)) {
            let was = self.guessing;
            self.guessing |= self.full(g0, tw);
            self.guessing |= self.system_was_held_up(g0, tw);
            let n = self.step(at, Actor::Network, How::SlowAnswer);
            self.charge(n, NOBODY, len(a, b));
            self.guessing = was;
            return;
        }
        // a page came back from disk during this wait
        let k = me.faults.partition_point(|f| f.1 <= g0);
        let fault = me.faults[k..].iter().take_while(|f| f.0 < tw || f.1 <= tw).take(256).find(|f| f.1.min(tw).saturating_sub(f.0.max(g0)).saturating_mul(2) >= tw.saturating_sub(g0));
        if why == Why::PageIn || fault.is_some_and(|f| self.really_paging(th, by, why, f.2, g0, tw)) {
            return self.paging(th, fault.and_then(|f| f.2), g0, tw, a, b, at, q);
        }
        let sort = if by < SPECIAL { ix.sort(by) } else { Sort::Relay };
        let relay = by == th || matches!(sort, Sort::Relay | Sort::Idle);
        // a disk request that finished just before the wake-up is what it was waiting for
        if relay && by != TIMER && by != NETWORK || sort == Sort::Kernel || why == Why::Io && by != NETWORK {
            // a pile of finished requests is worked off one by one, so the news may come late
            let near = if why == Why::Io && relay { (2 * MS).max((tw.saturating_sub(g0)) / 2) } else { MS / 5 };
            let mine = self.finished(&me.ios, g0, tw, near);
            let askers = if mine.is_none() && q.asker < SPECIAL && relay { self.finished(&ix.threads[q.asker as usize].ios, g0, tw, near) } else { None };
            let any = if mine.is_none() && askers.is_none() && why == Why::Io && relay { self.finished_by_anyone(g0, tw) } else { None };
            if let Some(io) = mine.or(askers).or(any) {
                // somebody else's request that happened to end at that moment proves nothing,
                // unless there is only one disk at work and its queue was long all the time
                let was = self.guessing;
                let dev = ix.ios[io as usize].dev;
                self.guessing |= any.is_some() && !(self.worked_off(dev, g0, tw) && ix.devs.iter().all(|(d, x)| *d == dev || self.finished(&x.ios, g0, tw, tw.saturating_sub(g0)).is_none()));
                self.disk(th, io, g0, tw, a, b, at, q);
                self.guessing = was;
                return;
            }
        }
        if !relay && by < SPECIAL && self.passes_on(by) {
            // csrss.exe tells a window that its timer has run out: look at what csrss itself was waiting for,
            // as if the window had waited for that
            let first = q.owner == NOBODY;
            let deeper = Quest { depth: q.depth + 1, owner: if first { th } else { q.owner }, owner_depth: if first { q.depth } else { q.owner_depth }, ..q };
            let was = (self.guessing, self.soft);
            self.guessing |= first && self.again_and_again(th, g0, tw);
            self.soft = true;
            self.walk(by, a, b, at, deeper);
            (self.guessing, self.soft) = was;
            return;
        }
        if sort == Sort::Kernel && !relay && self.handed_by_network(th, by, a, tw) {
            // A thread that does the odd jobs of Windows took this one out of its queue when news came through the network.
            // What it did before that was for others. Until then our request was out there, unless a program had it for a while.
            let open = self.elsewhere(th, a, tw).min(len(a, b));
            let n = self.step(at, Actor::System, How::HeldLock);
            let n = self.step(n, Actor::Network, How::SlowAnswer);
            self.charge(n, NOBODY, len(a, b) - open);
            let was = std::mem::replace(&mut self.guessing, Doubt::here());
            self.charge(n, NOBODY, open);
            self.guessing = was;
            return;
        }
        if !relay && by < SPECIAL {
            // whoever poked a helper that only passes things on need not have anything to do with us
            let was = self.guessing;
            let next = self.next_customer(th, by, q);
            self.guessing |= q.owner != NOBODY || why == Why::Sleep || next;
            // (a wait for a window is a question, whether it left a trace or not)
            let how = if why == Why::Window && ix.prog(by) != ix.prog(th) || why != Why::Lock && (self.asked(th, by, g0, tw) || self.usually_asks(th, by)) { How::SlowAnswer } else { How::HeldLock };
            // it turned to a thread that nobody can put a name to: was that a question to this one?
            self.guessing |= how == How::HeldLock && sort == Sort::User && self.told_a_stranger(th, g0, tw);
            let n = self.step(at, self.actor(by), how);
            let many = if how == How::SlowAnswer { self.one_of_many(th, by, q.many) } else { q.many };
            let deeper = Quest { asker: th, since: a, until: tw, depth: q.depth + 1, strict: false, owner: NOBODY, owner_depth: 0, many };
            self.walk(by, a, b, n, deeper);
            self.guessing = was;
            return;
        }
        // long driver routines right up to the wake-up held it back
        let late = self.held_by_drivers(tw, a, b, at);
        let b = b.min(late).max(a);
        let was = self.guessing;
        if why == Why::Sleep {
            // only the clock ends a sleep; anything else belongs to a later wait that we did not see begin
            self.guessing |= (SPECIAL..NETWORK).contains(&by) && !matches!(kind_of(ix.text(by - SPECIAL)), Module::Clock)
                || by == NETWORK || by == INTERRUPT && (self.routines_at(tw).0 || ix.stray_at(tw));
            self.sleep(th, g0, tw, a, b, at, q);
            self.guessing = was;
            return;
        }
        if why == Why::Io && by != NETWORK {
            // a disk style wait, but no request to show for it: somebody else's request, or the system slowed it down
            return self.lost_track(at, len(a, b));
        }
        // the frozen thread itself: a closer look may have seen more
        let first = q.depth == 0 && q.owner == NOBODY;
        if first && self.refused(th, a, b, at) {
            return self.guessing = was;
        }
        let stack = if first { self.stack_of_wait(th, tw) } else { None };
        let slept = stack.is_some_and(|s| ix.text(s.call) == "NtDelayExecution");
        let (what, certain) = if slept { (Outside::Timer, true) } else { self.outside(by, tw) };
        self.guessing |= !certain;
        match what {
            Outside::Timer => {
                // The recording does not tell "it slept" from "something did not come within the time limit":
                // a server that never answers, a lock that never gets free. Only a window's own timer is clear.
                // Whoever holds a lock meanwhile is to blame for that all the same, whatever it was waiting for.
                let code = stack.map(|s| self.code(s, true));
                if let Some(Code::AddOn(file, clear)) = code {
                    self.charge_add_on(at, file, clear, How::OwnWait, len(a, b));
                    self.guessing = was;
                    return;
                }
                // Its own code called for a single long sleep. (Many short ones may be tries to get something.)
                let chosen = slept && code == Some(Code::Own) && len(g0, tw) >= 0.6 * len(self.from, self.to);
                self.guessing |= q.owner == NOBODY && !chosen && (q.depth == 0 || ix.prog(th) == self.me || self.ordered(th, q));
                let clear = std::mem::replace(&mut self.soft, true);
                self.asleep = true;
                if first && stack.is_none() {
                    self.own_unseen(th, a, b, len(a, b), How::OwnWait, at, q);
                } else {
                    if first {
                        *self.inside.entry(None).or_default() += len(a, b);
                    }
                    self.own(th, a, b, len(a, b), How::OwnWait, at, q);
                }
                self.asleep = false;
                self.soft = clear;
            }
            Outside::Net if self.sender_next_door(th, g0, tw).is_some() => {
                self.guessing = Doubt::here();
                let n = self.sender_next_door(th, g0, tw).map_or(at, |x| self.step(at, self.actor(x), How::SlowAnswer));
                self.charge(n, NOBODY, len(a, b))
            }
            Outside::Net => {
                // An answer may come from this computer. If the processors were full, its sender may have waited for one.
                self.guessing |= self.full(g0, tw);
                let n = self.step(at, Actor::Network, How::SlowAnswer);
                self.charge(n, NOBODY, len(a, b))
            }
            Outside::Device(m) => {
                // The driver may have had to wait for a part of the system that got no processor.
                if let Some((x, before, run, since)) = self.starved_helper(g0, tw) {
                    self.guessing = was;
                    let soft = std::mem::replace(&mut self.soft, true);
                    self.ready(x, before, Some(run), since.max(a), run.a.min(b), at);
                    (self.guessing, self.soft) = (Doubt::here(), soft);
                    let rest = len(a, b) - len(since.max(a), run.a.min(b));
                    self.lost_track(at, rest);
                    self.guessing = was;
                    return;
                }
                let n = self.step(at, Actor::Driver(m), How::SlowAnswer);
                self.charge(n, NOBODY, len(a, b))
            }
            Outside::Unclear => self.lost_track(at, len(a, b)),
        }
        self.guessing = was;
    }

    /// Part of the system, or another thread of the frozen program, that ran just before `tw` and had been waiting for a processor for most of `g0..tw`:
    /// the thread, its runs before and after, and since when it was ready.
    fn starved_helper(&self, g0: Ns, tw: Ns) -> Option<(Th, Option<Run>, Run, Ns)> {
        let ix = self.ix;
        let half = tw.saturating_sub(g0) / 2;
        let late = (0..ix.cpus.len()).flat_map(|c| ix.on_cpu(c, tw.saturating_sub(2 * MS).max(g0), tw)).filter(|r| r.a > g0 && r.a < tw && (self.passes_on(r.th) || ix.sort(r.th) == Sort::Kernel || ix.prog(r.th) == self.me));
        late.filter_map(|r| {
            let me = &ix.threads[r.th as usize];
            let k = me.runs.partition_point(|x| ix.runs[*x as usize].a < r.a);
            let before = k.checked_sub(1).map(|k| ix.runs[me.runs[k] as usize]);
            let since = match before {
                Some(p) if p.end == End::Ready => p.b,
                p => self.woken(r.th, p.map_or(ix.start, |p| p.b), r.a, p.map_or(ix.start, |p| p.a))?.t,
            };
            (r.a.saturating_sub(since.max(g0)) > half).then_some((r.th, before, *r, since))
        }).min_by_key(|x| x.3)
    }

    /// Do both `by` and the one who waits for `th` keep asking `th`? Then `th` was idle until its next customer came,
    /// and that customer did not hold it up: the question it should have been working on is missing.
    fn next_customer(&mut self, th: Th, by: Th, q: Quest) -> bool {
        let ix = self.ix;
        if q.asker >= SPECIAL || ix.prog(by) == ix.prog(q.asker) {
            return false;
        }
        self.serves(ix.prog(th), ix.prog(by));
        let r = &self.relations[&ix.prog(th)];
        [by, q.asker].iter().all(|x| r.with.get(&ix.prog(*x)).is_some_and(|x| x.came >= 3.0 && x.came > 4.0 * x.went))
    }

    /// `th` slept from `g0` to `tw`; we look at `a..b` of it.
    #[allow(clippy::too_many_arguments)]
    fn sleep(&mut self, th: Th, g0: Ns, tw: Ns, a: Ns, b: Ns, at: usize, q: Quest) {
        // the frozen thread itself: a closer look may show what it paused for, and whose code did it
        let first = q.depth == 0 && q.owner == NOBODY;
        if first && self.refused(th, a, b, at) {
            return;
        }
        let code = if first { self.stack_of_wait(th, tw).map(|s| self.code(s, true)) } else { None };
        if let Some(Code::AddOn(file, clear)) = code {
            return self.charge_add_on(at, file, clear, How::OwnWait, len(a, b));
        }
        let was = self.guessing;
        // (a short sleep for each of our many questions is no search for something else)
        self.guessing |= !matches!(q.many, Many::Ours(1..)) && self.again_and_again(th, g0, tw) || code == Some(Code::Unclear);
        self.asleep = true;
        self.long_sleep = q.asker < SPECIAL && len(a, b) > 0.6 * len(q.since, q.until) && len(a, b) > 50e6;
        if first && code.is_none() {
            // it slept, but an add-on inside may have called for that
            let was = std::mem::replace(&mut self.soft, true);
            self.own_unseen(th, a, b, len(a, b), How::OwnWait, at, q);
            self.soft = was;
        } else {
            if first {
                *self.inside.entry(None).or_default() += len(a, b);
            }
            // (without a file nobody knows whose code called for it, but the program did sleep)
            let was = self.soft;
            self.soft |= code == Some(Code::NoFile);
            self.own(th, a, b, len(a, b), How::OwnWait, at, q);
            self.soft = was;
        }
        (self.asleep, self.long_sleep) = (false, false);
        self.guessing = was;
    }

    /// Whoever ends a program wakes all its threads at once. If other threads of the program that waited at that moment were
    /// not woken by the same one, `w` was an ordinary wake-up, even if the program ended soon after.
    fn others_live_on(&self, th: Th, w: Wake) -> bool {
        let ix = self.ix;
        let me = &ix.threads[th as usize];
        let (mut waited, mut hit) = (0, 0);
        for t in ix.programs[me.prog as usize].threads.iter().filter(|t| **t != th).map(|t| &ix.threads[*t as usize]).filter(|t| t.pid == me.pid) {
            let k = t.runs.partition_point(|r| ix.runs[*r as usize].a <= w.t);
            let Some(before) = k.checked_sub(1).map(|k| ix.runs[t.runs[k] as usize]) else { continue };
            if before.b > w.t || !matches!(before.end, End::Wait(why) if why != Why::Exited) {
                continue;
            }
            waited += 1;
            let k = t.woken.partition_point(|x| ix.wakes[*x as usize].t.saturating_add(5 * MS) < w.t);
            hit += usize::from(t.woken[k..].iter().map(|x| ix.wakes[*x as usize]).take_while(|x| x.t <= w.t.saturating_add(5 * MS)).any(|x| x.by < SPECIAL && ix.prog(x.by) == ix.prog(w.by)));
        }
        2 * hit < waited
    }

    /// Does `th` do nothing more from its run `k` on but end? Dying takes many short runs (windows are closed,
    /// other threads are waited for), so time and work count, not the number of runs. The clock wakes nobody who dies,
    /// and a helper that still did its work for somebody was not dying: it has to be gone at once.
    fn only_exits(&self, th: Th, k: usize, victim: bool, from_outside: bool) -> bool {
        let ix = self.ix;
        let runs = &ix.threads[th as usize].runs;
        let runs = &runs[k.min(runs.len())..];
        let Some(first) = runs.first().map(|r| ix.runs[*r as usize].a) else { return false };
        let limit = first.saturating_add(if victim { 200 } else { 10 } * MS);
        let mut worked = 0;
        let mut before: Option<Run> = None;
        for r in runs.iter().take(5_000).map(|r| ix.runs[*r as usize]) {
            let clock = before.filter(|p| matches!(p.end, End::Wait(_))).and_then(|p| self.woken(th, p.b, r.a, p.a)).is_some_and(|w| w.by == TIMER || w.by == INTERRUPT);
            worked += r.b.saturating_sub(r.a);
            if worked >= 20 * MS || r.a > limit || clock {
                return false;
            }
            if r.end == End::Wait(Why::Exited) {
                return true;
            }
            before = Some(r);
        }
        // The recording ends before it did anything of its own: it may have been about to end. Dying takes some
        // milliseconds of work too; if another thread of the same process has just ended, it may take longer.
        // (An own thread that has done its work and ends is no such sign: somebody else does the killing.)
        let me = &ix.threads[th as usize];
        let sister = || {
            ix.programs[me.prog as usize].threads.iter().filter(|t| **t != th).map(|t| &ix.threads[*t as usize]).filter(|t| t.pid == me.pid).any(|t| {
                t.runs.last().map(|r| ix.runs[*r as usize]).is_some_and(|r| r.end == End::Wait(Why::Exited) && r.b.saturating_add(5 * MS) > first && r.b < first.saturating_add(20 * MS))
            })
        };
        victim && (ix.end < first.saturating_add(20 * MS) || from_outside && ix.end < limit && sister())
    }

    /// Many short sleeps in a row: it looks again and again for something that leaves no trace in the recording.
    fn again_and_again(&self, th: Th, g0: Ns, tw: Ns) -> bool {
        let ix = self.ix;
        let w = &ix.threads[th as usize].woken;
        let k = w.partition_point(|w| ix.wakes[*w as usize].t < self.from);
 tw.saturating_sub(g0) < 100 * MS && w[k..].iter().map(|w| ix.wakes[*w as usize]).take_while(|x| x.t <= self.to).filter(|x| x.by >= SPECIAL || self.passes_on(x.by)).take(5).count() == 5
    }

    /// The window system hands on what the clock, the mouse or the screen tells it. It is never the reason itself,
    /// unless it computes for long.
    fn passes_on(&self, th: Th) -> bool {
        self.ix.sort(th) == Sort::User && PASSERS.iter().any(|n| self.ix.programs[self.ix.prog(th) as usize].name.eq_ignore_ascii_case(n))
    }

    /// Does the program of `by` wake `th` again and again during the stall, and `th` goes back to waiting each time
    /// without having done anything? Then these are pokes, and what it really waits for is something else.
    fn only_pokes(&mut self, th: Th, by: Th) -> bool {
        let ix = self.ix;
        let (me, p) = (&ix.threads[th as usize], ix.prog(by));
        if let Some(known) = self.pokers.get(&(th, p)) {
            return *known;
        }
        let k = me.woken.partition_point(|w| ix.wakes[*w as usize].t < self.from);
        let found = me.woken[k..].iter().map(|w| ix.wakes[*w as usize]).take_while(|x| x.t <= self.to).take(5_000).filter(|x| x.by < SPECIAL && ix.prog(x.by) == p).filter(|x| {
            let n = me.runs.partition_point(|r| ix.runs[*r as usize].b <= x.t);
            let Some(run) = me.runs.get(n).map(|r| ix.runs[*r as usize]) else { return false };
            let turned = me.wakes[me.wakes.partition_point(|w| ix.wakes[*w as usize].t < run.a)..].first().is_some_and(|w| ix.wakes[*w as usize].t <= run.b);
            let read = me.ios[me.ios.partition_point(|i| ix.ios[*i as usize].a < run.a)..].first().is_some_and(|i| ix.ios[*i as usize].a <= run.b);
            matches!(run.end, End::Wait(_)) && run.b.saturating_sub(run.a) < MS / 2 && !turned && !read
        }).take(4).count() == 4;
        self.pokers.insert((th, p), found);
        found
    }

    /// The news came through the network driver at `tw`, but perhaps from a program on this computer: one that was
    /// itself reached through the network during the wait and is running at the moment of the news.
    fn sender_next_door(&self, th: Th, g0: Ns, tw: Ns) -> Option<Th> {
        let ix = self.ix;
        (0..ix.cpus.len()).flat_map(|c| ix.on_cpu(c, tw.saturating_sub(MS / 20), tw.saturating_add(MS / 20))).map(|r| r.th).find(|x| {
            let w = &ix.threads[*x as usize].woken;
            let k = w.partition_point(|w| ix.wakes[*w as usize].t < g0.saturating_sub(MS));
            ix.prog(*x) != ix.prog(th) && ix.sort(*x) == Sort::User
                && w[k..].iter().map(|w| ix.wakes[*w as usize]).take_while(|w| w.t < tw).take(1000).any(|w| w.by == NETWORK)
        })
    }

    /// `worker`, a thread of Windows, let `th` go on at `t`. Had it waited in its queue until something came through the network,
    /// just before that? (It may have passed the job on to another such thread.)
    fn handed_by_network(&self, th: Th, worker: Th, since: Ns, t: Ns) -> bool {
        let ix = self.ix;
        let (mut worker, mut t) = (worker, t);
        for _ in 0..6 {
            let runs = &ix.threads[worker as usize].runs;
            let Some(k) = runs.partition_point(|r| ix.runs[*r as usize].a <= t).checked_sub(2) else { return false };
            let (before, r) = (ix.runs[runs[k] as usize], ix.runs[runs[k + 1] as usize]);
            if before.end != End::Wait(Why::Queue) || before.b < since || t.saturating_sub(r.a) > MS {
                return false;
            }
            let Some(w) = self.woken(worker, before.b, r.a, before.a).filter(|w| !w.odd && r.a.saturating_sub(w.t) < 5 * MS) else { return false };
            if w.by == NETWORK {
                return self.sender_next_door(th, since, w.t).is_none();
            }
            if w.by >= SPECIAL || ix.sort(w.by) != Sort::Kernel {
                return false;
            }
            (worker, t) = (w.by, w.t);
        }
        false
    }

    /// `th` waited from `a` to `b` for a job that Windows did for it. For how long may another program have had that job:
    /// from when Windows or `th` first turned to it until it last turned to Windows?
    fn elsewhere(&self, th: Th, a: Ns, b: Ns) -> f64 {
        let ix = self.ix;
        let me = ix.prog(th);
        let inside = |x: Th| ix.sort(x) == Sort::Kernel || ix.prog(x) == me;
        let k = ix.wakes.partition_point(|w| w.t.saturating_add(MS) < a);
        let mut had: Map<Prog, (Ns, Ns)> = Map::default();
        for w in ix.wakes[k..].iter().take_while(|w| w.t < b).filter(|w| w.by < SPECIAL) {
            if inside(w.by) && !inside(w.target) && ix.sort(w.target) == Sort::User {
                had.entry(ix.prog(w.target)).or_insert((w.t.max(a), a));
            } else if !inside(w.by) && ix.sort(w.by) == Sort::User && inside(w.target) {
                if let Some(x) = had.get_mut(&ix.prog(w.by)) {
                    x.1 = w.t;
                }
            }
        }
        had.values().map(|x| len(x.0, x.1)).fold(0.0, f64::max)
    }

    /// Nobody was seen waking it. If it had just asked somebody, look at that one, but remember that it is a guess.
    fn guess(&mut self, th: Th, k: usize, a: Ns, b: Ns, at: usize, q: Quest) {
        let ix = self.ix;
        let last = k.checked_sub(1).map(|k| ix.runs[ix.threads[th as usize].runs[k] as usize]);
        let w = &ix.threads[th as usize].wakes;
        let asked = last.and_then(|r| {
            let n = w.partition_point(|w| ix.wakes[*w as usize].t <= r.b);
            let x = ix.wakes[w[n.checked_sub(1)?] as usize];
            (x.t >= r.a && r.b.saturating_sub(x.t) < 5 * MS && x.target != q.asker && x.target != th && !self.only_we(th, x.target)).then_some(x.target)
        });
        let was = std::mem::replace(&mut self.guessing, Doubt::here());
        match asked {
            Some(x) => {
                let n = self.step(at, self.actor(x), How::SlowAnswer);
                self.walk(x, a, b, n, Quest { asker: th, since: a, until: b, depth: q.depth + 4, strict: false, owner: NOBODY, owner_depth: 0, many: Many::No });
            }
            None => self.lost_track(at, len(a, b)),
        }
        self.guessing = was;
    }

    /// Did `th` (or its program) turn to `by` shortly before or during this wait?
    fn asked(&self, th: Th, by: Th, g0: Ns, tw: Ns) -> bool {
        let ix = self.ix;
        let w = &ix.threads[by as usize].woken;
        let k = w.partition_point(|w| ix.wakes[*w as usize].t < g0.saturating_sub(20 * MS));
        let p = ix.prog(th);
        if w[k..].iter().map(|w| ix.wakes[*w as usize]).take_while(|x| x.t < tw).take(1000).any(|x| x.by < SPECIAL && ix.prog(x.by) == p) {
            return true;
        }
        // one thread takes the questions, others answer them
        let w = &ix.threads[th as usize].wakes;
        let k = w.partition_point(|w| ix.wakes[*w as usize].t < g0.saturating_sub(MS));
        ix.prog(by) != p && w[k..].iter().map(|w| ix.wakes[*w as usize]).take_while(|x| x.t < tw).take(1000).any(|x| ix.prog(x.target) == ix.prog(by))
    }

    /// `by` ended a wait of the window thread `th` for another window at `tw`. Every message that is sent to `th` ends it too, and
    /// then `th` waits on for the answer. Was `by` the one that was asked, or did it only send something? Either `th` visibly
    /// asked it, or often does (then somebody else must have ended a noticeable part of the waiting afterwards to cast a doubt), or it is the
    /// only one that woke `th` from there on, and did so once: an answer comes once, whoever comes again is on a visit.
    /// (That `th` had turned to `by` earlier proves nothing: that may have been a note, or an answer.)
    /// The second answer: did others wake `th` during this wait, before `by` did, and nothing shows a question to `by`?
    fn may_not_be_the_answer(&self, th: Th, by: Th, usual: bool, g0: Ns, tw: Ns) -> (bool, bool) {
        let ix = self.ix;
        let me = &ix.threads[th as usize];
        let run = |k: usize| me.runs.get(k).map(|r| ix.runs[*r as usize]);
        let woken = |k: usize| run(k).and_then(|r| { let p = run(k.checked_sub(1)?)?; self.woken(th, p.b, r.a, p.a) });
        let of = |w: Option<Wake>| w.filter(|w| w.by < SPECIAL).map(|w| ix.prog(w.by));
        // Whom did it turn to of its own accord in run `k`, and then wait? (What it tells the one that has just woken it is an answer.)
        let told = |k: usize, since: Ns| {
            let (r, guest) = (run(k), of(woken(k)));
            let n = r.map_or(me.wakes.len(), |r| me.wakes.partition_point(|w| ix.wakes[*w as usize].t < r.a.max(since)));
            me.wakes[n..].iter().map(|w| ix.wakes[*w as usize]).take_while(move |w| r.is_some_and(|r| w.t <= r.b)).map(|w| ix.prog(w.target)).filter(move |p| Some(*p) != guest)
        };
        let p = if by < SPECIAL { Some(ix.prog(by)) } else { None };
        let another = |w: Option<Wake>| w.is_none_or(|w| w.by >= SPECIAL || of(Some(w)) != p && !self.ours.contains(&ix.prog(w.by)));
        let first = me.runs.partition_point(|r| ix.runs[*r as usize].b <= tw);
        let began = me.runs.partition_point(|r| ix.runs[*r as usize].b < g0);
        // from the run in which the waiting began to the one that `by` started
        let (mut asked, mut visits, mut others) = (usual, 0, false);
        for k in (began..first).rev().take(2_000) {
            let Some(r) = run(k) else { break };
            asked |= p.is_some() && told(k, r.b.saturating_sub(MS / 2)).any(|x| Some(x) == p);
            visits += (k > began && p.is_some() && of(woken(k)) == p) as u32;
            others |= k > began && run(k - 1).is_some_and(|r| r.end != End::Ready) && another(woken(k));
        }
        // (and before that, as long as it did nothing but wait for a window)
        for k in (0..=began).rev().take(2_000) {
            let (Some(r), Some(before)) = (run(k), k.checked_sub(1).and_then(run)) else { break };
            asked |= p.is_some() && told(k, r.b.saturating_sub(MS / 2)).any(|x| Some(x) == p);
            if r.b <= self.from.saturating_add(MS / 5) || !matches!(before.end, End::Ready | End::Wait(Why::Window)) {
                break;
            }
            visits += (before.end != End::Ready && p.is_some() && of(woken(k)) == p) as u32;
            others |= before.end != End::Ready && another(woken(k));
        }
        let others = others && !asked;
        if !asked && visits > 0 {
            return (true, others);
        }
        let much = if asked { (2e6f64).max(0.02 * len(self.from, self.to)) } else { 0.0 };
        let mut open: Vec<Prog> = vec![];
        let mut more = 0.0;
        for k in (first..me.runs.len()).take(2_000) {
            let (Some(r), Some(next)) = (run(k), run(k + 1)) else { break };
            if r.b >= self.to {
                break;
            }
            open.extend(told(k, 0));
            let waited = len(r.b, next.a.min(self.to));
            match r.end {
                End::Wait(Why::Window) => {}
                End::Wait(_) if waited > 2e6 => break,
                _ => continue,
            }
            let end = woken(k + 1);
            let other = of(end);
            if other.is_some_and(|x| self.ours.contains(&x)) || asked && other.is_some() && other == p {
                continue;
            }
            // the answer to a new question
            if let Some(n) = other.and_then(|x| open.iter().position(|o| *o == x)) {
                open.swap_remove(n);
                continue;
            }
            more += waited;
            if more > 0.0 && more >= much {
                return (true, others);
            }
        }
        (false, others)
    }

    /// Did `th` wake a thread shortly before or during this wait of which the recording does not say whose it is?
    fn told_a_stranger(&self, th: Th, g0: Ns, tw: Ns) -> bool {
        let w = &self.ix.threads[th as usize].wakes;
        let k = w.partition_point(|w| self.ix.wakes[*w as usize].t < g0.saturating_sub(MS));
        w[k..].iter().map(|w| self.ix.wakes[*w as usize]).take_while(|x| x.t < tw).take(1000).any(|x| self.ix.sort(x.target) == Sort::Stranger)
    }

    /// While the helper is busy a new question leaves no trace, but earlier ones did.
    fn usually_asks(&mut self, th: Th, by: Th) -> bool {
        let (me, by) = (self.ix.prog(th), self.ix.prog(by));
        me != by && self.serves(by, me) > 0.6
    }

    // ---- ready, but no processor --------------------------------------------------------

    fn ready(&mut self, th: Th, before: Option<Run>, after: Option<Run>, a: Ns, b: Ns, at: usize) {
        let ix = self.ix;
        let span = len(a, b);
        let (Some(home), prio) = (after.or(before).map(|r| r.cpu as usize), after.or(before).map_or(NO_PRIO, |r| r.prio)) else {
            return self.lost_track(at, span);
        };
        // who had the processors meanwhile: the one it got in the end, and all others
        let cpus = if span < 50_000.0 { home..home + 1 } else { 0..ix.cpus.len() };
        let mut users: Vec<User> = vec![];
        // the same without asking who is new
        let mut plain: Vec<User> = vec![];
        let (mut at_home, mut elsewhere) = (0.0, 0.0);
        for c in cpus.clone() {
            let mut busy = 0.0;
            for (x, y, m) in ix.driver_on(c, a, b) {
                busy += len(x, y);
                add(&mut users, self.routine(m), NOBODY, len(x, y), c == home);
            }
            for r in ix.on_cpu(c, a, b) {
                let (x, y) = (r.a.max(a), r.b.min(b));
                if ix.sort(r.th) == Sort::Idle || r.th == th {
                    continue;
                }
                let under: f64 = ix.driver_on(c, x, y).map(|d| len(d.0, d.1)).sum();
                let t = len(x, y) - under;
                busy += t;
                let mut weight = if ix.less_important(r.prio, prio) { 0.1 } else { 1.0 };
                let (who, hand, clear) = self.behind(r.th, x, 0);
                if let Actor::Prog(p) = who {
                    weight *= self.fresh.get(&p).copied().unwrap_or(1.0);
                }
                add(&mut users, who, hand, t * weight, c == home);
                doubt(&mut users, who, if clear { 0.0 } else { t * weight }, c == home);
                add(&mut plain, who, hand, t * if ix.less_important(r.prio, prio) { 0.1 } else { 1.0 }, false);
            }
            if c == home { at_home = busy } else { elsewhere += busy }
        }
        let others = (cpus.len() as f64 - 1.0).max(0.0) * span;
        // free processors next door, yet it had to stay in this queue: only this processor counts
        let bound = others == 0.0 || (at_home > 0.8 * span && elsewhere < 0.7 * others);
        let mut sum = 0.0;
        for u in &mut users {
            let f = if u.flag { 2.0 } else if bound { 0.0 } else { 1.0 };
            u.ns *= f;
            u.doubt *= f;
            sum += u.ns;
        }
        let full = if bound || others == 0.0 { at_home / span } else { ((at_home + elsewhere) / (others + span)).max(at_home / span) };
        // a processor was free and it still did not run: the system held it back, or we do not know
        let explained = if full > 0.8 { span } else { span * full };
        // it may have run on any processor whose story is missing
        let hole = cpus.clone().map(|c| ix.hole_on(c, a, b)).max().unwrap_or(0) as f64;
        let was = self.guessing;
        let top = users.iter().max_by(|x, y| x.ns.total_cmp(&y.ns)).map(|u| u.who);
        let most = plain.iter().map(|u| u.ns).fold(0.0, f64::max);
        let doubtful = !bound && plain.iter().any(|u| Some(u.who) == top && u.ns < 0.9 * most);
        // (one line each, so that the notes tell which it was)
        self.guessing |= doubtful;
        self.guessing |= hole > 0.2 * span;
        self.guessing |= bound && others > 0.0 && !self.stays_on(th, home);
        // (each reason has its own line here too: which of them real Windows gives is not known yet)
        match self.held_back(th, before, after, home, a, b) {
            Held::No => {}
            Held::Idle => self.guessing |= true,
            Held::Overtaken => self.guessing |= true,
            Held::Everywhere => self.guessing |= true,
            Held::Chosen => self.guessing |= true,
            Held::GoesOn => self.guessing |= true,
        }
        if sum > 0.0 {
            for u in users {
                let ns = explained * u.ns / sum;
                if u.who == Actor::Prog(self.me) {
                    self.charge_me(at, How::OwnWork, ns);
                } else {
                    let n = self.step(at, u.who, if matches!(u.who, Actor::Driver(_)) { How::DriverHeldCpu } else { How::TookProcessor });
                    let was = self.guessing;
                    self.guessing |= u.doubt > 0.2 * u.ns;
                    self.charge_servant(n, u.hand, ns, u.ns > 0.2 * sum, a, b);
                    self.guessing = was;
                }
            }
        }
        let rest = if sum > 0.0 { span - explained } else { span };
        self.guessing = was;
        if rest > 0.0 {
            let was = std::mem::replace(&mut self.guessing, Doubt::here());
            let blind = rest.min(hole);
            self.lost_track(at, blind);
            let n = self.step(at, Actor::System, How::TookProcessor);
            self.charge(n, NOBODY, rest - blind);
            self.guessing = was;
        }
    }

    /// `th` was ready from `a` to `b` and did not run. Was there a processor it could have had, for a good part of that time:
    /// one that did nothing, or worked for somebody less important? Then nobody next door robbed it. The system held it back:
    /// a ration of processor time, for instance.
    /// The weakest sign is somebody less important who was in the middle of his slice next door: Windows is said to compare a
    /// thread that gets ready only with the one on its usual processor, and a slice takes up to 188 ms on a server.
    fn held_back(&self, th: Th, before: Option<Run>, after: Option<Run>, home: usize, a: Ns, b: Ns) -> Held {
        const SLICE: Ns = 200 * MS;
        let ix = self.ix;
        if len(a, b) < 5e6 {
            return Held::No;
        }
        // Windows lends importance to whoever has waited for long, and takes it back later: the lower one counts
        let of = |r: Option<Run>| r.map_or(NO_PRIO, |r| r.prio);
        let prio = if ix.less_important(of(before), of(after)) || of(after) == NO_PRIO { of(before) } else { of(after) };
        // when it was not to be had, if `low` says which of the less important ones are no excuse either
        let taken = |c: usize, low: &dyn Fn(&Run) -> bool| {
            let mut taken: Vec<(Ns, Ns)> = ix.driver_on(c, a, b).map(|d| (d.0, d.1)).collect();
            taken.extend(ix.on_cpu(c, a, b).filter(|r| ix.sort(r.th) != Sort::Idle && r.th != th && (!ix.less_important(r.prio, prio) || !low(r))).map(|r| (r.a.max(a), r.b.min(b))));
            taken
        };
        let gaps = |mut taken: Vec<(Ns, Ns)>| {
            taken.sort_unstable();
            let (mut gaps, mut at) = (vec![], a);
            for (x, y) in taken {
                if x > at {
                    gaps.push((at, x));
                }
                at = at.max(y);
            }
            if at < b {
                gaps.push((at, b));
            }
            gaps
        };
        let sum = |mut g: Vec<(Ns, Ns)>| {
            g.sort_unstable();
            let (mut all, mut at) = (0.0, a);
            for (x, y) in g {
                all += len(x.max(at), y);
                at = at.max(y);
            }
            all
        };
        let much = 0.2 * len(a, b);
        let cpus = if self.stays_on(th, home) { home..home + 1 } else { 0..ix.cpus.len() };
        let any = |low: &dyn Fn(&Run) -> bool| sum(cpus.clone().flat_map(|c| gaps(taken(c, low))).collect()) > much;
        if any(&|_| false) {
            Held::Idle
        } else if sum(gaps(cpus.clone().flat_map(|c| taken(c, &|_| true)).collect())) > much {
            Held::Everywhere
        } else if len(a, b) >= 10e6 && self.overtaken(th, prio, home, a, b) > 0.5 * len(a, b) {
            Held::Overtaken
        } else if any(&|r| r.a > a || r.b.min(b).saturating_sub(a) > SLICE) {
            Held::Chosen
        } else if any(&|_| true) {
            Held::GoesOn
        } else {
            Held::No
        }
    }

    /// How long did `home` work from `a` to `b` for threads that should have come after `th`? Equals take turns: `th` stood in the
    /// queue since `a`, so everybody else gets one turn before it. Whoever comes again, or joined the queue only later, has
    /// overtaken it, and then it was no longer in the queue.
    fn overtaken(&self, th: Th, prio: i16, home: usize, a: Ns, b: Ns) -> f64 {
        let ix = self.ix;
        let (mut seen, mut last, mut late, mut all) = (vec![], NOBODY, false, 0.0);
        for r in ix.on_cpu(home, a, b).filter(|r| ix.sort(r.th) != Sort::Idle && r.th != th && !ix.less_important(prio, r.prio)) {
            let (x, me) = (len(r.a.max(a), r.b.min(b)), &ix.threads[r.th as usize]);
            // (somebody more important only interrupted this turn)
            if r.th == last {
                all += if late { x } else { 0.0 };
                continue;
            }
            let k = me.runs.partition_point(|q| ix.runs[*q as usize].a < r.a);
            let since = k.checked_sub(1).map(|k| ix.runs[me.runs[k] as usize]).map_or(0, |p| if p.end == End::Ready { p.b } else { self.woken(r.th, p.b, r.a, p.a).map_or(0, |w| w.t) });
            late = seen.contains(&r.th) || r.a > a && since > a;
            all += if late { x } else { 0.0 };
            seen.push(r.th);
            last = r.th;
        }
        all
    }

    /// Has `th` always run on this one processor, although it changed places often enough to notice?
    /// If not, a free processor next door should have taken it, and something we cannot see held it back.
    fn stays_on(&self, th: Th, cpu: usize) -> bool {
        let runs = &self.ix.threads[th as usize].runs;
        runs.len() >= 5 && runs.iter().rev().take(200).all(|r| self.ix.runs[*r as usize].cpu as usize == cpu)
    }

    // ---- whose code, and who has the file: only seen in a closer look at the frozen program ---------------

    /// Is there a stack for the wait of `th` that ended at `tw`? It comes with the switch that lets it run again.
    fn stack_of_wait(&self, th: Th, tw: Ns) -> Option<&'a Stack> {
        let (ix, me) = (self.ix, &self.ix.threads[th as usize]);
        let k = me.runs.partition_point(|r| ix.runs[*r as usize].a < tw);
        let at = ix.runs[*me.runs.get(k)? as usize].a;
        let all = &ix.trace.stacks;
        let k = all.partition_point(|s| s.t < at);
        all[k..].iter().take_while(|s| s.t == at).find(|s| ix.by_tid.get(&s.tid) == Some(&th))
    }

    /// Did the thread wait in the driver for files on other computers? FLTMGR.SYS only passes the request on to it; any other
    /// driver above it has the request itself. (The reader leaves these drivers out if they may lead to this computer.)
    fn far_file(&self, s: &Stack) -> bool {
        let name = |m: &crate::model::Module| self.ix.text(m.file).rsplit(['\\', '/']).next().unwrap_or("").to_ascii_lowercase();
        s.modules.iter().map(name).find(|n| n != "fltmgr.sys").is_some_and(|n| n == "mup.sys" || n == "rdbss.sys" || n.starts_with("mrxsmb") && n.ends_with(".sys"))
    }

    /// Did a thread of Windows itself wait for a disk for a good part of this time, all in all? Then the files may be on this
    /// computer after all (\\localhost), and the disk is what took so long.
    fn system_was_held_up(&self, a: Ns, b: Ns) -> bool {
        let ix = self.ix;
        let k = ix.ios.partition_point(|x| x.a.saturating_add(60_000 * MS) < a);
        let mut parts: Vec<(Ns, Ns)> = ix.ios[k..].iter().take_while(|x| x.a < b).filter(|x| x.b > a && x.th < SPECIAL && ix.sort(x.th) == Sort::Kernel).map(|x| (x.a.max(a), x.b.min(b))).collect();
        parts.sort_unstable();
        let (mut sum, mut at) = (0.0, a);
        for (x, y) in parts {
            sum += len(x.max(at), y);
            at = at.max(y);
        }
        sum > 0.2 * len(a, b)
    }

    /// Is it known what this wait was? A window that waits for messages goes on with the same wait after each one.
    fn seen(&self, th: Th, by: Th, a: Ns, b: Ns, tw: Ns) -> bool {
        self.refusal(a, b).is_some() || self.stack_of_wait(th, tw).map(|s| self.ix.text(s.call)).is_some_and(|c| c == "NtDelayExecution" || by == TIMER && !c.is_empty() && !c.starts_with("NtUser"))
    }

    fn refusal(&self, a: Ns, b: Ns) -> Option<Refusal> {
        self.refusals.iter().find(|r| r.from <= a.saturating_add(MS) && b <= r.to.saturating_add(MS)).copied()
    }

    /// Whose code is this? The innermost file that is no part of Windows counts.
    fn code(&self, s: &Stack, waiting: bool) -> Code {
        let name = |m: &crate::model::Module| self.ix.text(m.file).to_lowercase().rsplit(['\\', '/']).next().unwrap_or("").to_string();
        for (i, m) in s.modules.iter().enumerate() {
            let outer = s.modules.get(i + 1).map(|m| (m.part_of, name(m)));
            let under = |list: &[&str]| outer.as_ref().is_some_and(|o| o.0 == PartOf::Windows && list.contains(&o.1.as_str()));
            match m.part_of {
                PartOf::Windows => {}
                PartOf::TheProgram => return Code::Own,
                // The rest is cut off (.NET makes code that lies in no file). Whoever called Sleep or computes did so itself.
                PartOf::Others if !s.complete && (!waiting || i > 0 && s.modules[i - 1].part_of == PartOf::Windows && BASE.contains(&name(&s.modules[i - 1]).as_str()) && !under(&BASE)) => return Code::AddOn(m.file, false),
                _ if !s.complete => return Code::Unclear,
                PartOf::Others if waiting && under(&BASE) => return Code::Unclear, // it stands in the way of a call of Windows' own
                PartOf::Others => return Code::AddOn(m.file, !waiting || under(&CALLS_ADD_ONS)),
                PartOf::Everywhere if !waiting => return Code::AddOn(m.file, false),
                PartOf::Everywhere if under(&INPUT) => return Code::AddOn(m.file, false),
                PartOf::Everywhere if under(&BASE) => {} // it only passes a call on: go on with whoever called
                PartOf::Everywhere => return Code::Unclear,
            }
        }
        Code::NoFile
    }

    /// Time that the frozen thread spent in somebody else's code.
    fn charge_add_on(&mut self, at: usize, file: Str, clear: bool, how: How, ns: f64) {
        let n = self.step(at, Actor::AddOn(file), how);
        let was = self.soft;
        self.soft |= !clear;
        self.charge(n, NOBODY, ns);
        self.soft = was;
        *self.inside.entry(Some(file)).or_default() += ns;
    }

    /// Own time of the frozen thread. If no stack says whose code it was, remember that.
    fn own_unseen(&mut self, th: Th, a: Ns, b: Ns, ns: f64, how: How, at: usize, q: Quest) {
        let key = (at, Actor::Prog(self.me), how);
        let now = |b: &Self| b.child.get(&key).map_or((0.0, 0.0, 0.0), |n| (b.steps[*n].own, b.steps[*n].guess, b.steps[*n].soft));
        let before = now(self);
        self.own(th, a, b, ns, how, at, q);
        let after = now(self);
        let u = self.unseen.entry(key).or_default();
        *u = (u.0 + after.0 - before.0, u.1 + after.1 - before.1, u.2 + after.2 - before.2);
    }

    /// The closer look begins late. If all it saw was in one add-on, what came before was probably the same.
    fn settle(&mut self) {
        let all: f64 = self.inside.values().sum();
        let Some((Some(file), most)) = self.inside.iter().map(|x| (*x.0, *x.1)).max_by(|x, y| x.1.total_cmp(&y.1).then(y.0.cmp(&x.0))) else { return };
        if most < 0.9 * all {
            return;
        }
        for (key, (own, guess, soft)) in std::mem::take(&mut self.unseen) {
            let (at, _, how) = key;
            if let Some(n) = self.child.get(&key).copied() {
                let s = &mut self.steps[n];
                (s.own, s.guess, s.soft) = (s.own - own, s.guess - guess, s.soft - soft);
                let n = self.step(at, Actor::AddOn(file), how);
                let was = std::mem::replace(&mut self.guessing, Doubt::here());
                self.charge(n, NOBODY, own);
                self.guessing = was;
            }
        }
    }

    /// Computing of a thread of the frozen program: whose code was it, as far as the samples tell?
    fn compute(&mut self, th: Th, r: Run, a: Ns, b: Ns, ns: f64, at: usize, q: Quest) {
        let ix = self.ix;
        let all = &ix.trace.stacks;
        // the stack at the very beginning of a run belongs to the wait before it
        let k = all.partition_point(|s| s.t < a.max(r.a + 1));
        let seen: Vec<&Stack> = all[k..].iter().take_while(|s| s.t < b).filter(|s| ix.by_tid.get(&s.tid) == Some(&th) && ix.text(s.call).is_empty()).collect();
        if seen.is_empty() || ns <= 0.0 {
            return if q.depth == 0 { self.own_unseen(th, a, b, ns, How::OwnWork, at, q) } else { self.own(th, a, b, ns, How::OwnWork, at, q) };
        }
        let mut found: Vec<(Code, f64)> = vec![];
        for s in &seen {
            let c = self.code(s, false);
            match found.iter_mut().find(|f| f.0 == c) {
                Some(f) => f.1 += 1.0,
                None => found.push((c, 1.0)),
            }
        }
        let n = seen.len() as f64;
        if q.depth > 0 {
            // A thread of the program worked in somebody else's code. If nothing else called for that, it is the thread of an add-on.
            let its = |file: Str| seen.iter().filter(|s| s.complete && s.modules.iter().rev().find(|m| m.part_of != PartOf::Windows).is_some_and(|m| m.file == file && m.part_of == PartOf::Others)).count() as f64;
            if let Some((file, _)) = found.iter().filter_map(|f| if let Code::AddOn(file, _) = f.0 { Some((file, f.1)) } else { None }).find(|f| f.1 >= 0.9 * n && its(f.0) >= 0.9 * n) {
                return self.charge_add_on(at, file, false, How::OwnWork, ns);
            }
            let was = self.soft;
            self.soft |= found.iter().any(|f| f.0 != Code::Own && f.1 > 0.3 * n);
            self.own(th, a, b, ns, How::OwnWork, at, q);
            self.soft = was;
            return;
        }
        // a sample stands for the time around it, not for a stretch without any
        let mut covered = 0.0;
        let mut last = a;
        for t in seen.iter().map(|s| s.t).chain([b]) {
            covered += len(last, t).min(4e6);
            last = t;
        }
        let covered = (covered / len(a, b).max(1.0)).min(1.0) * ns;
        for (c, part) in found {
            let part = covered * part / n;
            match c {
                Code::AddOn(file, clear) => self.charge_add_on(at, file, clear, How::OwnWork, part),
                _ => {
                    *self.inside.entry(None).or_default() += part;
                    let was = (self.guessing, self.soft);
                    self.guessing |= c == Code::Unclear;
                    self.soft |= c == Code::NoFile;
                    self.own(th, a, b, part, How::OwnWork, at, q);
                    (self.guessing, self.soft) = was;
                }
            }
        }
        if ns - covered > 0.0 {
            self.own_unseen(th, a, b, ns - covered, How::OwnWork, at, q);
        }
    }

    /// Who has the file that the frozen thread tried again and again to open?
    fn find_refusals(&mut self, victim: Th) {
        let ix = self.ix;
        let me = &ix.threads[victim as usize];
        let run = |k: usize| ix.runs[me.runs[k] as usize];
        for r in ix.trace.refused.iter().filter(|r| ix.by_tid.get(&r.tid) == Some(&victim) && r.from < self.to && r.to > self.from) {
            let Some(holder) = ix.holders.get(&r.holder).copied() else { continue };
            // the runs in which it tried
            let first = me.runs.partition_point(|x| ix.runs[*x as usize].b < r.from);
            let last = me.runs.partition_point(|x| ix.runs[*x as usize].a <= r.to);
            if last < first + 3 || last > me.runs.len() {
                continue;
            }
            let mut pauses: Vec<Ns> = (first + 1..last).map(|k| run(k).a.saturating_sub(run(k - 1).b)).collect();
            pauses.sort_unstable();
            // (a try may have short waits of its own)
            let long = pauses[pauses.len() - 1] / 4;
            pauses.retain(|p| *p >= long);
            let usual = pauses[pauses.len() / 2];
            // the same try and the same pause as before; the closer look began late, and it ends after a few seconds
            // (a pause ends when the clock ticks, every 15.6 ms on Windows: the same pause may take one tick more or less)
            const TICK: Ns = 16_500_000;
            let same = |k: usize| {
                let pause = run(k).a.saturating_sub(run(k - 1).b);
                (pause / 2 < usual || pause < usual + TICK) && (usual / 2 < pause || usual < pause + TICK && pause > TICK - 2 * MS) && run(k).b.saturating_sub(run(k).a) < usual.max(MS)
            };
            let (mut from, mut to) = (r.from, r.to);
            let mut k = first;
            let mut short = 0;
            while k >= 1 && k < me.runs.len() && run(k - 1).a.saturating_add(1_000 * MS) > r.from {
                if same(k) {
                    from = from.min(run(k - 1).a);
                    short = 0;
                } else {
                    short += run(k).a.saturating_sub(run(k - 1).b);
                    if short > usual / 4 {
                        break;
                    }
                }
                k -= 1;
            }
            let long = r.to.saturating_sub(r.from) > 3_500 * MS;
            let mut k = last;
            let mut sure = r.to;
            while k < me.runs.len() && (run(k).a.saturating_sub(run(k - 1).b) / 2 < usual || run(k).a.saturating_sub(run(k - 1).b) < usual + TICK) && (k == last || long && same(k)) {
                to = to.max(run(k).a);
                if k == last {
                    // the pause after the last refusal; the next try went well
                    sure = to;
                }
                k += 1;
            }
            self.refusals.push(Refusal { from, sure: (r.from, sure), to, holder, usual });
        }
    }

    /// The frozen thread paused between two tries to open a file that somebody else has.
    fn refused(&mut self, th: Th, a: Ns, b: Ns, at: usize) -> bool {
        let Some(r) = self.refusal(a, b) else { return false };
        let ix = self.ix;
        let was = self.soft;
        self.soft |= a.saturating_add(MS) < r.sure.0 || b > r.sure.1.saturating_add(MS);
        if ix.prog(r.holder) == self.me {
            self.charge_me(at, How::OwnWait, len(a, b));
            self.soft = was;
            return true;
        }
        let n = self.step(at, self.actor(r.holder), How::HeldLock);
        // Did the holder itself wait for an answer all the time? Only if a single thread of it did anything when it let go.
        let mut active = vec![];
        for t in &ix.programs[ix.prog(r.holder) as usize].threads {
            let me = &ix.threads[*t as usize];
            let k = me.runs.partition_point(|x| ix.runs[*x as usize].b < r.sure.1.saturating_sub(2 * r.usual));
            if me.pid == ix.threads[r.holder as usize].pid && me.runs.get(k).is_some_and(|x| ix.runs[*x as usize].a <= r.sure.1) {
                active.push((*t, k));
            }
        }
        if let [(t, k)] = active[..] {
            let runs = &ix.threads[t as usize].runs;
            let (before, after) = (k.checked_sub(1).map(|k| ix.runs[runs[k] as usize]), ix.runs[runs[k] as usize]);
            if let Some(before) = before.filter(|x| x.b <= a && 2 * after.a.saturating_sub(x.b) > r.to.saturating_sub(r.from)) {
                let wake = self.woken(t, before.b, after.a, before.a).filter(|w| w.by < SPECIAL && !w.odd && ix.sort(w.by) == Sort::User && ix.prog(w.by) != ix.prog(t));
                if wake.is_some_and(|w| self.asked(t, w.by, before.b, w.t)) {
                    let q = Quest { asker: th, since: a, until: b, depth: 1, strict: false, owner: NOBODY, owner_depth: 0, many: Many::No };
                    self.walk(t, a, b, n, q);
                    self.soft = was;
                    return true;
                }
            }
        }
        self.charge(n, r.holder, len(a, b));
        self.soft = was;
        true
    }

    /// Compares processor use during the stall with the time before it.
    fn compare_with_before(&mut self, from: Ns, to: Ns) {
        let ix = self.ix;
        let (from, to) = (from.max(ix.start), to.min(ix.end));
        let start = from.saturating_sub(USUAL_WINDOW).max(ix.start);
        if to <= from || from.saturating_sub(start) < 200 * MS {
            return;
        }
        let mut use_of: Map<Prog, (f64, f64)> = Map::default();
        for c in 0..ix.cpus.len() {
            for r in ix.on_cpu(c, start, to) {
                let u = use_of.entry(ix.prog(r.th)).or_default();
                u.0 += len(r.a.max(start), r.b.min(from));
                u.1 += len(r.a.max(from), r.b.min(to));
            }
        }
        for (p, (before, now)) in use_of {
            let (before, now) = (before / len(start, from), now / len(from, to));
            self.fresh.insert(p, 0.3 + 0.7 * (1.0 - before / now.max(1e-9)).max(0.0));
        }
    }

    /// Kernel workers do other people's work: whose? Whoever woke this one last. Waiting for a disk request
    /// in between does not end a job, being started by a timer or a device does.
    /// The last value says whether only one program can be meant.
    fn behind(&mut self, th: Th, t: Ns, hops: u8) -> (Actor, Th, bool) {
        let ix = self.ix;
        // csrss has work whenever a program starts or ends
        let servant = ix.sort(th) == Sort::User && ix.programs[ix.prog(th) as usize].name.eq_ignore_ascii_case("csrss.exe");
        if ix.sort(th) != Sort::Kernel && !servant {
            return (self.actor(th), th, true);
        }
        let me = &ix.threads[th as usize];
        let last = me.woken.partition_point(|w| ix.wakes[*w as usize].t <= t);
        let mut found = if servant { (self.actor(th), th, true) } else { (Actor::System, NOBODY, true) };
        let mut k = last;
        while k > 0 && last - k < 5_000 {
            k -= 1;
            if let Some(f) = self.bosses.get(&(th, k as u32)) {
                found = *f;
                break;
            }
            let w = ix.wakes[me.woken[k] as usize];
            if t.saturating_sub(w.t) > 5_000 * MS {
                break;
            }
            if w.by < SPECIAL && w.by != th {
                if hops < 6 {
                    found = self.behind(w.by, w.t, hops + 1);
                }
                break;
            }
            if w.by == TIMER || self.finished(&me.ios, w.t.saturating_sub(5_000 * MS), w.t, MS).is_none() {
                break;
            }
        }
        // It worked for several programs lately: the last one to wake it need not be the one it works for now.
        if let (Actor::Prog(p), true) = (found.0, last - k < 5_000) {
            let recent = me.woken[..k].iter().rev().map(|w| ix.wakes[*w as usize]).take(200).take_while(|w| t.saturating_sub(w.t) < 1_000 * MS);
            found.2 &= !recent.filter(|w| w.by < SPECIAL && ix.sort(w.by) == Sort::User).any(|w| !self.same_family(ix.prog(w.by), p));
        }
        if last > 0 {
            self.bosses.insert((th, last as u32 - 1), found);
        }
        found
    }

    /// A program that starts one short job after the other, and these jobs, are one party.
    pub fn same_family(&self, a: Prog, b: Prog) -> bool {
        a == b || self.parents.get(&a) == Some(&b) || self.parents.get(&b) == Some(&a) || self.parents.get(&a).is_some_and(|x| self.parents.get(&b) == Some(x))
    }

    /// Which programs started at least five processes of another one since shortly before the stall?
    fn find_births(&mut self) {
        // The first sign of a whole process, the end of its creation, comes from its parent.
        let ix = self.ix;
        let mut first: Map<u32, (Ns, Option<(Th, Th)>)> = Map::default();
        for (i, th) in ix.threads.iter().enumerate() {
            let run = th.runs.first().map(|r| (ix.runs[*r as usize].a, None));
            let wake = th.woken.first().map(|w| ix.wakes[*w as usize]).map(|w| (w.t, Some((i as Th, w.by))));
            for x in run.into_iter().chain(wake) {
                let f = first.entry(th.pid).or_insert(x);
                if x.0 < f.0 {
                    *f = x;
                }
            }
        }
        for (pid, (t, wake)) in first {
            let Some((th, by)) = wake.filter(|w| w.1 < SPECIAL) else { continue };
            if ix.trace.processes.get(&pid).is_some_and(|p| p.parent != 0 && p.parent == ix.threads[by as usize].pid) {
                self.born.insert(th, t);
            }
        }
    }

    fn find_parents(&mut self) {
        let ix = self.ix;
        let of_pid: Map<Pid, Prog> = ix.threads.iter().map(|t| (t.pid, t.prog)).collect();
        for (p, program) in ix.programs.iter().enumerate().filter(|(_, p)| p.sort == Sort::User && p.threads.len() >= 5) {
            let mut born: Map<Pid, Ns> = Map::default();
            for t in program.threads.iter().map(|t| &ix.threads[*t as usize]) {
                let first = t.runs.first().map_or(Ns::MAX, |r| ix.runs[*r as usize].a);
                born.entry(t.pid).and_modify(|x| *x = first.min(*x)).or_insert(first);
            }
            let mut by: Map<Prog, usize> = Map::default();
            for pid in born.iter().filter(|x| *x.1 > self.from.saturating_sub(2_000 * MS).max(ix.start) && *x.1 < self.to).map(|x| x.0) {
                if let Some(parent) = ix.trace.processes.get(pid).and_then(|x| of_pid.get(&x.parent)) {
                    *by.entry(*parent).or_default() += 1;
                }
            }
            if let Some((parent, _)) = by.into_iter().filter(|x| x.1 >= 5 && x.0 != p as Prog && ix.programs[x.0 as usize].sort == Sort::User).max_by_key(|x| (x.1, x.0)) {
                self.parents.insert(p as Prog, parent);
            }
        }
    }

    // ---- somebody's own doing -------------------------------------------------------------

    /// `th` itself used `a..b` (`ns` of it counts). If it is a helper busy with other people's requests, they pay.
    #[allow(clippy::too_many_arguments)]
    fn own(&mut self, th: Th, a: Ns, b: Ns, ns: f64, how: How, at: usize, q: Quest) {
        if ns <= 0.0 || b <= a {
            return;
        }
        let ix = self.ix;
        let p = ix.prog(th);
        if q.owner != NOBODY {
            if how == How::OwnWait {
                return self.own(q.owner, a, b, ns, how, at, Quest { owner: NOBODY, depth: q.owner_depth, ..q });
            }
            let n = self.step(at, self.actor(th), How::SlowAnswer);
            return self.charge(n, th, ns);
        }
        if p == self.me {
            return self.charge_me(at, how, ns);
        }
        if q.depth == 0 {
            return self.charge(at, th, ns);
        }
        if ix.sort(th) == Sort::Kernel {
            let (who, hand, clear) = self.behind(th, a, 0);
            if who == Actor::System {
                // a part of the system that only waited passes something on, and we do not see what
                let was = (self.guessing, self.soft);
                self.guessing |= how == How::OwnWait;
                self.soft = true;
                self.charge(at, th, ns);
                (self.guessing, self.soft) = was;
                return;
            }
            if who == Actor::Prog(self.me) {
                return self.charge_me(at, how, ns);
            }
            let n = self.step(at, who, How::KeptHelperBusy);
            let was = self.guessing;
            self.guessing |= !clear;
            self.charge(n, hand, ns);
            self.guessing = was;
            return;
        }
        // A single sleep that takes up most of the wait is no pile of orders, whoever else may be queuing.
        if self.long_sleep && q.many == Many::No {
            return self.charge(at, th, ns);
        }
        let mut left = 1.0;
        // one of many answers: what counts is whom it served during the whole stall, not during this one short wait
        let (clients, open, before) = self.clients(th, if q.many == Many::No { q } else { Quest { since: self.from, until: self.to, ..q } });
        for (client, part, guess) in clients {
            left -= part + guess;
            self.charge_client(at, client, how, ns * part, ns * guess);
        }
        // Earlier questions of the asker himself were worked off first; hardly the helper's fault.
        let open = if q.many == Many::No { open + before } else { open };
        if open > 0.0 && !self.asleep && q.many == Many::No && self.own_account(th, q) {
            let open = open.min(left).max(0.0);
            self.charge(at, th, ns * (left - open).max(0.0));
            let soft = std::mem::replace(&mut self.soft, true);
            self.charge(at, th, ns * open);
            self.soft = soft;
            return;
        }
        // it slept between two pokes; our wait was for something else
        if self.asleep && q.asker < SPECIAL && self.only_pokes(q.asker, th) {
            return self.charge_rest(at, th, ns, left, 1.0);
        }
        match q.many {
            Many::Ours(sure) => {
                // Others had their part of it. For the rest it answered us again and again.
                let was = (self.guessing, self.soft);
                // with quick answers all along there was no room for a pile of somebody else's orders
                let open = if sure == 2 { 0.0 } else { open.min(left).max(0.0) };
                self.guessing |= sure == 0;
                self.soft |= sure == 1;
                self.charge_me(at, How::KeptHelperBusy, ns * (left - open).max(0.0));
                self.guessing = Doubt::here();
                self.charge_me(at, How::KeptHelperBusy, ns * open);
                (self.guessing, self.soft) = was;
                return;
            }
            Many::Theirs => return self.charge_rest(at, th, ns, left, 1.0),
            Many::No => {}
        }
        if !self.asleep && left > 0.05 && self.ordered(th, q) {
            // It worked on our own order. Did it take too long, or did we ask for too much?
            return self.charge_rest(at, th, ns, left, 1.0);
        }
        self.charge_rest(at, th, ns, left, open);
    }

    /// Is the helper `th` busy with something of its own? It began by the clock, after it had waited for orders in vain;
    /// it has told nobody anything since; and all its other customers wait for their answers, so that none of them can have
    /// left a pile of orders behind.
    fn own_account(&mut self, th: Th, q: Quest) -> bool {
        if q.asker >= SPECIAL || self.ordered(th, q) {
            return false;
        }
        let ix = self.ix;
        let (began, starter, whole) = self.busy_since(th, q.since);
        let me = &ix.threads[th as usize];
        let by_clock = ix.last_woken(th, began).is_some_and(|w| w.by == TIMER && !w.odd && began.saturating_sub(w.t) < 100 * MS);
        let k = me.wakes.partition_point(|w| ix.wakes[*w as usize].t <= began);
        let spoke = me.wakes[k..].first().is_some_and(|w| ix.wakes[*w as usize].t.saturating_add(MS / 10) < q.until);
        if !whole || starter.is_some() || !by_clock || spoke || began >= q.until {
            return false;
        }
        let (p, asker) = (ix.prog(th), ix.prog(q.asker));
        self.serves(p, asker);
        self.relations[&p].with.iter().all(|(c, x)| *c == asker || x.came == 0.0 || x.waited >= 0.8 * x.came)
    }

    /// Did the helper `th` start its work because the one who waits for it had asked?
    fn ordered(&self, th: Th, q: Quest) -> bool {
        if q.asker >= SPECIAL {
            return false;
        }
        let (began, starter, _) = self.busy_since(th, q.since);
        let p = self.ix.prog(q.asker);
        starter.is_some_and(|s| self.ix.prog(s) == p)
            || self.started_by(th, q.until.saturating_sub(1)).is_some_and(|w| w.by < SPECIAL && self.ix.prog(w.by) == p)
            || began >= q.since && self.asked(q.asker, th, q.since, q.until)
    }

    /// `th` waited for an answer of `by`. Did it get many of them during the stall? Then the number of questions is
    /// what took so long, not one slow answer: the helper worked for `th` all the time, whichever of its threads did it.
    fn one_of_many(&mut self, th: Th, by: Th, before: Many) -> Many {
        if before != Many::No {
            return before;
        }
        let ix = self.ix;
        let (me, p) = (&ix.threads[th as usize], ix.prog(by));
        if let Some(known) = self.many.get(&(th, p)) {
            return *known;
        }
        let found = self.count_answers(th, me, p);
        self.many.insert((th, p), found);
        found
    }

    fn count_answers(&mut self, th: Th, me: &Thr, p: Prog) -> Many {
        let ix = self.ix;
        let k = me.woken.partition_point(|w| ix.wakes[*w as usize].t <= self.from);
        let (mut n, mut sum, mut longest) = (0, 0.0, 0.0f64);
        for x in me.woken[k..].iter().map(|w| ix.wakes[*w as usize]).take_while(|x| x.t <= self.to).filter(|x| x.by < SPECIAL && ix.prog(x.by) == p) {
            let r = me.runs.partition_point(|r| ix.runs[*r as usize].b <= x.t);
            let since = r.checked_sub(1).map_or(self.from, |r| ix.runs[me.runs[r] as usize].b).max(self.from);
            n += 1;
            sum += len(since, x.t);
            longest = longest.max(len(since, x.t));
        }
        if n < 2 || longest > 0.6 * sum {
            return Many::No;
        }
        // Whoever wants many answers asks many times (a question to a helper that still runs leaves no trace, but not all
        // of them can come at such a moment). Wake-ups without questions may be anything: pokes, or a wake-up by
        // the clock that was put down to whoever was running at that moment.
        let mine = me.wakes[me.wakes.partition_point(|w| ix.wakes[*w as usize].t < self.from.saturating_sub(MS))..].iter().map(|w| ix.wakes[*w as usize]);
        let asked = mine.take_while(|x| x.t <= self.to).filter(|x| ix.prog(x.target) == p).count();
        if ix.prog(th) == self.me && asked < 3.max(n / 10) {
            return Many::Theirs;
        }
        self.serves(p, self.me);
        // If somebody else keeps it busy, our first question may have left no trace. Then it must be known as a helper that
        // people come to, and that hardly ever began to talk itself.
        let known = self.relations.get(&p).is_some_and(|r| {
            let us = r.with.get(&self.me).copied().unwrap_or_default();
            us.came >= 1.0 && 8.0 * us.went <= us.came || r.came >= 3.0 && r.went == 0.0
        });
        if ix.prog(th) != self.me || !known && !self.we_began(me, p) {
            return Many::Theirs;
        }
        let each = sum / n as f64;
        let usual = self.relations.get(&p).and_then(|r| r.with.get(&self.me)).filter(|x| x.lone >= 3.0).map(|x| x.lone_cost / x.lone);
        Many::Ours(match usual {
            _ if n < 5 => 0,
            _ if n >= 20 && each < 3e6 => 2,
            Some(u) => 2 * u8::from(each < 3.0 * u),
            // every answer took long, and nobody knows whether it always does
            None => u8::from(n >= 20 && each < 8e6),
        })
    }

    /// Questions and answers, or pokes that we answer? Both look the same: they wake us, we wake them, over and over. The
    /// difference is who began. The first question finds a helper that had been waiting since before we were woken;
    /// whoever pokes us waits only from then on.
    fn we_began(&self, me: &Thr, p: Prog) -> bool {
        let ix = self.ix;
        let run = |j: usize| ix.runs[me.runs[j] as usize];
        let k = me.woken.partition_point(|w| ix.wakes[*w as usize].t <= self.from);
        let Some(first) = me.woken[k..].iter().map(|w| ix.wakes[*w as usize]).find(|x| x.by < SPECIAL && ix.prog(x.by) == p) else { return false };
        let last = me.runs.partition_point(|r| ix.runs[*r as usize].b <= first.t);
        for j in (0..last).rev().take(20_000) {
            let r = run(j);
            let n = me.woken.partition_point(|w| ix.wakes[*w as usize].t <= r.a);
            let woken = n.checked_sub(1).map(|n| ix.wakes[me.woken[n] as usize]).filter(|w| j == 0 || w.t >= run(j - 1).a);
            let n = me.wakes.partition_point(|w| ix.wakes[*w as usize].t < r.a);
            let asked = me.wakes[n..].iter().map(|w| ix.wakes[*w as usize]).take_while(|w| w.t <= r.b).find(|w| ix.prog(w.target) == p);
            let by_them = woken.is_some_and(|w| w.by < SPECIAL && ix.prog(w.by) == p);
            match asked {
                Some(_) if by_them => {}
                Some(x) => {
                    let them = &ix.threads[x.target as usize];
                    let n = them.runs.partition_point(|r| ix.runs[*r as usize].b <= x.t);
                    let since = n.checked_sub(1).map_or(0, |n| ix.runs[them.runs[n] as usize].b);
                    return since < woken.map_or(r.a, |w| w.t);
                }
                // somebody else woke us in between, and we went on waiting
                None if !by_them && r.b.saturating_sub(r.a) < 2 * MS => {}
                None => return false,
            }
        }
        false
    }

    fn charge_client(&mut self, at: usize, client: Th, how: How, ns: f64, guess: f64) {
        for (ns, unproven) in [(ns, false), (guess, true)] {
            let was = self.guessing;
            self.guessing |= unproven;
            if self.ix.prog(client) == self.me {
                self.charge_me(at, how, ns);
            } else if ns > 0.0 {
                let n = self.step(at, self.actor(client), How::KeptHelperBusy);
                self.charge(n, client, ns);
            }
            self.guessing = was;
        }
    }

    /// What is left for the helper itself; the open part of it only as a guess.
    fn charge_rest(&mut self, at: usize, th: Th, ns: f64, left: f64, open: f64) {
        let open = open.min(left).max(0.0);
        self.charge(at, th, ns * (left - open).max(0.0));
        let was = std::mem::replace(&mut self.guessing, Doubt::here());
        self.charge(at, th, ns * open);
        self.guessing = was;
    }

    /// `th` used up a processor or the disk. If it did so on the repeated orders of others, they pay.
    fn charge_servant(&mut self, at: usize, th: Th, ns: f64, matters: bool, a: Ns, b: Ns) {
        let (mut left, mut open) = (1.0, 0.0);
        if matters && th < SPECIAL && self.ix.sort(th) == Sort::User {
            let q = Quest { asker: NOBODY, since: a.min(b.saturating_sub(300 * MS)).max(self.ix.start), until: b, depth: 1, strict: true, owner: NOBODY, owner_depth: 0, many: Many::No };
            let (clients, o, _) = self.clients(th, q);
            open = o;
            for (client, part, guess) in clients {
                left -= part + guess;
                self.charge_client(at, client, How::OwnWork, ns * part, ns * guess);
            }
        }
        self.charge_rest(at, th, ns, left, open);
    }

    /// Somebody woke a thread of his own program. Did that one do nothing but wake a thread of another program at once? Whom?
    fn passed_out(&self, x: Wake) -> Option<Th> {
        let ix = self.ix;
        let door = &ix.threads[x.target as usize];
        let k = door.runs.partition_point(|r| ix.runs[*r as usize].a < x.t);
        let run = ix.runs[*door.runs.get(k)? as usize];
        let n = door.wakes.partition_point(|w| ix.wakes[*w as usize].t < run.a);
        let out = ix.wakes[*door.wakes.get(n)? as usize];
        (out.t <= run.b && out.t < run.a.saturating_add(2 * MS) && ix.prog(out.target) != ix.prog(x.target)).then_some(out.target)
    }

    /// For whom was the helper `th` working while the asker waited? Parts of its time per client; the rest is its own.
    /// We look at its whole busy stretch, because a queue may have filled up before the asker came.
    /// The last number is the part that may have been for others or not: nothing in the recording decides it.
    fn clients(&mut self, th: Th, q: Quest) -> (Vec<(Th, f64, f64)>, f64, f64) {
        let key = (th, q.asker, q.since, q.until, q.strict);
        if let Some(known) = self.clients.get(&key) {
            return known.clone();
        }
        let ix = self.ix;
        let p = ix.prog(th);
        let (mut began, starter, whole) = self.busy_since(th, q.since);
        let starter = starter.filter(|_| self.born.get(&th) != Some(&began));
        let queued = began < q.since;
        // it wakes a client when it answers, or when it takes the next request out of a full queue:
        // either way the time between two such moments was somebody's request
        let mut found: Vec<Client> = vec![];
        let w = &ix.threads[th as usize].wakes;
        let mut k = w.partition_point(|w| ix.wakes[*w as usize].t <= began);
        // of a very long stretch only the end, but then nothing before it counts
        let end = w.partition_point(|w| ix.wakes[*w as usize].t.saturating_add(MS / 10) < q.until);
        if end > k + 5_000 {
            k = end - 5_000;
            began = ix.wakes[w[k - 1] as usize].t;
        }
        let mut t = began;
        // what it did for the asker himself before this: how long, how many answers
        let mut asker = (0.0, 0);
        // time that nobody we know can be charged for
        let mut nobodys = if whole { 0.0 } else { len(began, q.until) };
        for mut x in w[k..end.max(k)].iter().map(|w| ix.wakes[*w as usize]) {
            if ix.prog(x.target) == p && x.target != q.asker {
                // A queue inside the program: it hands the result to the thread that talks to the customer. The door hears every
                // question, so whoever was never seen asking is only told something.
                if let Some(out) = self.passed_out(x) {
                    self.serves(p, ix.prog(out));
                    if self.relations[&p].with.get(&ix.prog(out)).is_some_and(|c| c.came >= 1.0) {
                        x.target = out;
                    }
                }
            }
            let c = ix.prog(x.target);
            if x.target != q.asker && ix.sort(x.target) == Sort::Stranger {
                nobodys += len(t, x.t);
                t = x.t;
                continue;
            }
            if x.target == q.asker && c != p {
                asker = (asker.0 + len(t, x.t), asker.1 + 1);
                t = x.t;
                continue;
            }
            // the window system is told of every new thread and window; it orders nothing, and neither do we
            if c == p || ix.sort(x.target) != Sort::User || self.passes_on(x.target) || self.ours.contains(&c) {
                continue;
            }
            let ns = len(t, x.t);
            t = x.t;
            let inside = usize::from(x.t > q.since);
            match found.iter_mut().find(|f| f.prog == c) {
                Some(f) => {
                    f.ns += ns;
                    f.answers += 1;
                    f.several |= f.th != x.target;
                    f.inside += usize::from(x.t > q.since);
                }
                None => found.push(Client { prog: c, th: x.target, ns, answers: 1, trust: 0.0, weight: 0.0, most: f64::INFINITY, several: false, inside }),
            }
        }
        let span = len(began, q.until).max(1.0);
        let tail = len(t, q.until);
        let mut out: Vec<(Th, f64, f64)> = vec![];
        // Somebody set it to work before the asker came and was never answered: a pile of orders, or one it is stuck with?
        if found.is_empty() {
            if let Some(x) = starter.filter(|x| queued && ix.prog(*x) != p && ix.prog(*x) != ix.prog(q.asker) && ix.sort(*x) == Sort::User) {
                found.push(Client { prog: ix.prog(x), th: x, ns: 0.0, answers: 0, trust: 0.0, weight: 0.0, most: f64::INFINITY, several: false, inside: 0 });
            }
        }
        // Whoever has one question at a time gets one answer per round of the queue, like everybody else. Many more
        // than all others mean that it had a pile of orders in the queue all the time.
        let answers: Vec<usize> = found.iter().map(|f| f.answers).collect();
        let times_more = |i: usize, k: usize| (answers.len() > 1 || asker.1 > 0) && k * asker.1 <= answers[i] && answers.iter().enumerate().all(|(j, n)| j == i || k * n <= answers[i]);
        for (i, f) in found.iter_mut().enumerate() {
            f.trust = self.serves(p, f.prog);
            let met = self.relations.get(&p).and_then(|r| r.with.get(&f.prog)).copied().unwrap_or_default();
            if f.answers >= 3 && met.went == 0.0 && met.came >= 1.0 {
                // it asked, got told something again and again, and was never asked itself: a customer
                f.trust = f.trust.max(0.97);
            } else if f.answers >= 3 && met.came == 0.0 && f.several {
                // Customers whose questions all came while the helper was busy, or somebody the helper told things to?
                // We cannot tell. A single thread is the second: while it waits for its answer it cannot ask again,
                // so the helper would have run out of work and its next question would have left a trace.
                f.trust = f.trust.max(0.35);
            }
            if let Some(x) = self.relations.get(&p).and_then(|r| r.with.get(&f.prog)).filter(|x| x.times >= 3.0) {
                let usual = x.cost / x.times;
                f.most = f.answers.max(1) as f64 * (3.0 * usual).max(usual + 1e6);
            }
            // One answer proves no flood: the helper may simply have been slow with it. All the more
            // if the client is a regular whose earlier questions did no harm.
            let regular = self.relations.get(&p).and_then(|r| r.with.get(&f.prog)).is_some_and(|x| x.came >= 3.0);
            // With nobody to compare it with, only the answers count that it got while the asker waited for a single one.
            let n = if q.strict || f.answers >= 4 && times_more(i, 3) { f.answers } else { f.inside };
            f.weight = if regular { [0.2, 0.2, 0.4, 1.0] } else { [0.4, 0.5, 0.8, 1.0] }[n.min(3)];
            if f.answers == 0 && self.ran(f.th, began, q.until) > 0.1 * span {
                f.weight = 0.85;
            }
            if q.strict && f.answers < 3 {
                f.weight *= 0.7;
            }
        }
        // The leading client: came most often for most of the time.
        let lead = (0..found.len()).max_by(|x, y| (found[*x].ns.min(found[*x].most) * found[*x].weight).total_cmp(&(found[*y].ns.min(found[*y].most) * found[*y].weight)));
        if let Some(l) = lead {
            let usual = found[l].ns / found[l].answers.max(1) as f64;
            let mut more = 0.0;
            if found[l].answers >= 3 {
                // When a full queue is worked off, the one woken is the next in line, not the one being served.
                // So a single wake-up says little if the time before it looks like one more order of the leading client.
                for f in found.iter_mut().filter(|f| f.answers < 3 && f.ns <= 2.5 * usual * f.answers as f64) {
                    more += std::mem::take(&mut f.ns);
                }
            }
            // what was in the queue when the asker came is worked off without waking anybody
            if queued {
                more += if found[l].answers == 0 { tail } else { tail.min(usual * if found[l].answers >= 3 { 12.0 } else { 2.5 }) };
            }
            found[l].ns += more;
        }
        // An old customer whose question usually takes a moment did not suddenly cause all this work: somebody we
        // do not see did. Unless one had by far the largest pile of orders, then it was probably that one.
        let piles = lead.filter(|l| found[*l].answers >= 4 && times_more(*l, 3));
        let clear = piles.filter(|l| found[*l].answers >= 5 && times_more(*l, 5));
        let mut excess = 0.0;
        for (i, f) in found.iter_mut().enumerate() {
            if Some(i) != clear {
                excess += (f.ns - f.most).max(0.0);
                f.ns = f.ns.min(f.most);
            }
        }
        if piles.is_none() {
            nobodys += excess;
        }
        // signs of other customers, but too few to be sure; and what was waiting in the queue could be anybody's
        // Whoever takes up a processor or the disk does so on its own account, unless one of those it spoke to had come
        // to it with something: to have told somebody something does not make it a servant.
        let with = self.relations.get(&p).map(|r| &r.with);
        let came = |c: Prog| with.and_then(|w| w.get(&c)).is_some_and(|x| x.came >= 1.0);
        // If a customer set it to work and it never stopped since, orders may have come that left no trace.
        let on_order = starter.is_some_and(|s| came(ix.prog(s)));
        let served = |f: &Client| !q.strict || came(f.prog) || on_order && f.trust > 0.5;
        // Whoever asked at least once may be a customer, however often the helper told it something of its own accord.
        let asked = |f: &Client| f.answers >= 3 && with.and_then(|w| w.get(&f.prog)).is_some_and(|x| x.came >= 1.0 && x.went <= 3.0 * x.came);
        let theirs: f64 = found.iter().filter(|f| served(f)).map(|f| if f.trust > 0.3 || asked(f) { f.ns } else { f.ns * f.trust }).sum();
        let queue = if queued && lead.is_some_and(|l| served(&found[l]) && (found[l].trust > 0.1 || asked(&found[l]))) { (span - nobodys - asker.0 - found.iter().map(|f| f.ns).sum::<f64>()).clamp(0.0, tail) } else { 0.0 };
        out.extend(found.iter().enumerate().map(|(i, f)| (f.th, f.ns * f.trust * f.weight / span, if Some(i) == piles { excess / span } else { 0.0 })));
        out.retain(|o| o.1 > 0.0);
        let open = ((theirs + queue + nobodys).min(span) / span - out.iter().map(|o| o.1).sum::<f64>()).max(0.0);
        let open = open.min(1.0 - out.iter().map(|o| o.1 + o.2).sum::<f64>()).max(0.0);
        let asked = (asker.0 / span).min(1.0 - open - out.iter().map(|o| o.1 + o.2).sum::<f64>()).max(0.0);
        self.clients.insert(key, (out.clone(), open, asked));
        (out, open, asked)
    }

    /// When did the stretch of work begin that `th` was in at `t`, and who had woken it for that?
    /// The last value is false if the beginning lies before the recording or in a hole.
    fn busy_since(&self, th: Th, t: Ns) -> (Ns, Option<Th>, bool) {
        let ix = self.ix;
        let runs = &ix.threads[th as usize].runs;
        let mut k = runs.partition_point(|r| ix.runs[*r as usize].a <= t);
        let mut began = t;
        while k > 0 && t.saturating_sub(began) < 3_000 * MS {
            let r = ix.runs[runs[k - 1] as usize];
            let next = runs.get(k).map_or(ix.end, |r| ix.runs[*r as usize].a);
            if let End::Wait(why) = r.end {
                if r.b <= t {
                    let wake = self.woken(th, r.b, next, r.a);
                    let tw = wake.map_or(next, |w| w.t);
                    // a short breath, a disk request or a question to somebody else belongs to the work
                    let work = tw.saturating_sub(r.b) < MS || matches!(why, Why::Io | Why::PageIn) || self.finished(&ix.threads[th as usize].ios, r.b, tw, MS / 5).is_some() || self.answered(th, &r, wake);
                    if !work {
                        return if tw > t { (t, None, true) } else { (tw, wake.map(|w| w.by).filter(|w| *w < SPECIAL), wake.is_some()) };
                    }
                }
            }
            if r.end == End::Unseen && r.b < t {
                return (began, None, false);
            }
            began = began.min(r.a);
            k -= 1;
        }
        (began, None, k > 0 || runs.first().is_some_and(|r| { let r = ix.runs[*r as usize]; ix.hole_on(r.cpu as usize, r.a, r.b) == 0 }))
    }

    /// Did the wake-up after run `r` come from a program that `th` had turned to during that run?
    fn answered(&self, th: Th, r: &Run, wake: Option<Wake>) -> bool {
        let ix = self.ix;
        let Some(by) = wake.map(|w| w.by).filter(|w| *w < SPECIAL) else { return false };
        let (p, w) = (ix.prog(by), &ix.threads[th as usize].wakes);
        let k = w.partition_point(|w| ix.wakes[*w as usize].t < r.a);
        // the last one it turned to: whoever it answered before that was a client
        let last = w[k..].iter().map(|w| ix.wakes[*w as usize]).take_while(|x| x.t <= r.b).last();
        last.is_some_and(|x| ix.prog(x.target) == p && r.b.saturating_sub(x.t) < MS / 5) && ix.prog(th) != p
    }

    /// Processor time of `th` between `a` and `b`.
    fn ran(&self, th: Th, a: Ns, b: Ns) -> f64 {
        let ix = self.ix;
        let runs = &ix.threads[th as usize].runs;
        let k = runs.partition_point(|r| ix.runs[*r as usize].b <= a);
        runs[k..].iter().map(|r| &ix.runs[*r as usize]).take_while(|r| r.a < b).map(|r| len(r.a.max(a), r.b.min(b))).sum()
    }

    /// How sure is it that `helper` works for `client`, and not the other way round?
    /// The one who turns to the other out of the blue is the client.
    fn serves(&mut self, helper: Prog, client: Prog) -> f64 {
        if !self.relations.contains_key(&helper) {
            let r = self.relate(helper);
            self.relations.insert(helper, r);
        }
        let r = &self.relations[&helper];
        let p = r.with.get(&client).copied().unwrap_or_default();
        (p.came + r.came / 4.0) / (p.came + p.went + (r.came + r.went) / 4.0 + 0.15)
    }

    fn relate(&self, p: Prog) -> Relations {
        let ix = self.ix;
        let mut all: Vec<u32> = vec![];
        for th in &ix.programs[p as usize].threads {
            let t = &ix.threads[*th as usize];
            all.extend(t.woken.iter().chain(&t.wakes).copied().filter(|w| {
                let x = ix.wakes[*w as usize];
                x.by < SPECIAL && ix.prog(x.by) != ix.prog(x.target) && ix.sort(x.by) == Sort::User && ix.sort(x.target) == Sort::User
            }));
        }
        all.sort_unstable();
        let mut r = Relations::default();
        // when they last spoke, who spoke, and whether that was a question that is still open
        let mut last: Map<Prog, (Ns, bool, bool)> = Map::default();
        // the last question that found the helper at rest: who asked, when, and how long the helper had had nothing to do
        let mut alone: Option<(Th, Ns, f64)> = None;
        let mut quiet = ix.start;
        for w in all.iter().rev().take(200_000).rev() {
            let x = ix.wakes[*w as usize];
            if self.born.get(&x.target) == Some(&x.t) {
                continue;
            }
            let into = ix.prog(x.target) == p;
            let other = ix.prog(if into { x.by } else { x.target });
            let before = last.get(&other).copied();
            let met = before.map(|m| m.0);
            // is this an answer? then the one who speaks was itself started by the other, or never stopped since they last spoke
            let started = self.started_by(x.by, x.t.saturating_sub(1)).filter(|s| s.by < SPECIAL || met.map_or(true, |m| s.t > m));
            let answer = match started {
                Some(s) if s.by < SPECIAL => ix.prog(s.by) == ix.prog(x.target) || met.is_some_and(|m| s.t <= m) || ix.prog(s.by) == ix.prog(x.by),
                Some(_) => false,
                None => met.is_some(),
            } || before.is_some_and(|(_, from_other, open)| open && from_other != into);
            last.insert(other, (x.t, into, !answer));
            let customer = r.with.get(&other).is_some_and(|e| e.came > 0.0);
            if into && (!answer || customer) {
                alone = (!answer && alone.is_none()).then_some((x.by, x.t, len(quiet, x.t)));
                quiet = x.t;
            } else if !into && customer {
                if let Some((_, t, rest)) = alone.take().filter(|a| a.0 == x.target && x.t < self.from) {
                    let (e, cost) = (r.with.entry(other).or_default(), len(t, x.t));
                    if rest > 3.0 * cost {
                        e.lone_cost += cost;
                        e.lone += 1.0;
                    }
                }
                quiet = x.t;
            }
            if let Some(s) = started.filter(|s| !into && x.t < self.from && s.by < SPECIAL && ix.prog(s.by) == other) {
                let e = r.with.entry(other).or_default();
                e.cost += len(s.t, x.t);
                e.times += 1.0;
            }
            if !answer {
                let e = r.with.entry(other).or_default();
                if into {
                    e.came += 1.0;
                    e.waited += f64::from(u8::from(self.then_waits_for(x.by, x.t, p)));
                    r.came += 1.0;
                } else if e.came == 0.0 || self.then_waits_for(x.by, x.t, other) {
                    // whoever asks a question waits for the answer; whoever goes on has given one to its customer
                    e.went += 1.0;
                    r.went += 1.0;
                }
            }
        }
        r
    }

    /// Is the next wait of `th` after `t` ended by the program `other`?
    fn then_waits_for(&self, th: Th, t: Ns, other: Prog) -> bool {
        let ix = self.ix;
        let me = &ix.threads[th as usize];
        let k = me.runs.partition_point(|r| ix.runs[*r as usize].b <= t);
        let Some(run) = me.runs[k..].iter().map(|r| ix.runs[*r as usize]).take(20).find(|r| matches!(r.end, End::Wait(_))) else { return false };
        let k = me.woken.partition_point(|w| ix.wakes[*w as usize].t < run.b);
        me.woken.get(k).map(|w| ix.wakes[*w as usize]).is_some_and(|w| w.by < SPECIAL && ix.prog(w.by) == other)
    }

    /// What set `th` going before `t`? Its own disk requests coming back do not count.
    fn started_by(&self, th: Th, mut t: Ns) -> Option<Wake> {
        for _ in 0..50 {
            let w = self.ix.last_woken(th, t)?;
            if w.by < SPECIAL || self.finished(&self.ix.threads[th as usize].ios, w.t.saturating_sub(5_000 * MS), w.t, MS / 5).is_none() {
                return Some(w);
            }
            t = w.t.saturating_sub(1);
        }
        None
    }

    // ---- disk ------------------------------------------------------------------------------

    /// The request in `list` that was open during the wait and finished at its end.
    fn finished(&self, list: &[u32], g0: Ns, tw: Ns, near: Ns) -> Option<u32> {
        let ix = self.ix;
        let k = list.partition_point(|i| ix.ios[*i as usize].a <= tw);
        list[..k].iter().rev().take(2000).copied().filter(|i| {
            let io = ix.ios[*i as usize];
            io.b > g0 && io.b <= tw.saturating_add(MS / 20) && io.b.saturating_add(near) >= tw
        }).max_by_key(|i| ix.ios[*i as usize].b)
    }

    fn finished_by_anyone(&self, g0: Ns, tw: Ns) -> Option<u32> {
        self.ix.devs.values().filter_map(|d| self.finished(&d.ios, g0, tw, MS / 5)).max_by_key(|i| self.ix.ios[*i as usize].b)
    }

    /// Learned from requests that had the disk to themselves, outside the stall.
    /// Without such requests the disk may be anything: `.0` is the slowest usual one, `.1` the fastest.
    fn speed(&mut self, dev: u32) -> (Speed, Speed) {
        if let Some(s) = self.speeds.get(&dev) {
            return *s;
        }
        let ix = self.ix;
        let (mut small, mut large) = (vec![], vec![]);
        if let Some(d) = ix.devs.get(&dev) {
            for (k, i) in d.ios.iter().enumerate() {
                let io = ix.ios[*i as usize];
                if io.a >= self.from {
                    break;
                }
                let alone = k == 0 || d.reach[k - 1] <= io.a;
                if alone && io.done && io.bytes > 0 && io.b <= self.from {
                    if io.bytes <= 128 << 10 { small.push(len(io.a, io.b)) } else if io.bytes >= 512 << 10 { large.push(len(io.a, io.b) / io.bytes as f64) }
                }
            }
        }
        let middle = |v: &mut Vec<f64>, (slow, fast): (f64, f64)| {
            v.sort_by(f64::total_cmp);
            if v.len() < 5 { (slow, fast) } else { (v[v.len() / 2], v[v.len() / 2]) }
        };
        let (seek, per_byte) = (middle(&mut small, (8e6, 0.2e6)), middle(&mut large, (10.0, 1.0)));
        let speed = |seek: f64, per_byte: f64| Speed { seek: seek.clamp(0.1e6, 15e6), per_byte: per_byte.clamp(1.0, 200.0) };
        let s = (speed(seek.0, per_byte.0), speed(seek.1, per_byte.1));
        self.speeds.insert(dev, s);
        s
    }

    /// How long do requests like `io` usually take when no other program has one at the same time? What it would have taken
    /// anyway is nobody else's fault, however much the others wanted meanwhile: many disks do several things at once.
    fn usual_alone(&mut self, io: &Io) -> Option<f64> {
        let size = |bytes: u32| (bytes >> 14).max(1).ilog2();
        let key = (io.dev, io.write, size(io.bytes));
        if let Some(known) = self.alone.get(&key) {
            return *known;
        }
        let ix = self.ix;
        let (mut before, mut during) = (vec![], vec![]);
        let d = ix.devs.get(&io.dev).map_or(&[][..], |d| &d.ios[..]);
        // the latest end of all requests so far, whose it was, and the latest of anybody else
        let (mut last, mut whose, mut other) = (0, None, 0);
        for (k, i) in d.iter().enumerate() {
            let x = ix.ios[*i as usize];
            if x.a >= self.to {
                break;
            }
            let p = Some(ix.prog(x.th));
            let foreign = if whose == p { other } else { last };
            let next = d[k + 1..].iter().take(50).map(|i| ix.ios[*i as usize]).take_while(|y| y.a < x.b).any(|y| Some(ix.prog(y.th)) != p);
            if x.done && x.bytes > 0 && (x.dev, x.write, size(x.bytes)) == key && foreign <= x.a && !next {
                if x.b <= self.from {
                    before.push(len(x.a, x.b));
                } else if x.a >= self.from && foreign.saturating_add(x.b - x.a) <= x.a {
                    // what others wanted just before may still keep the disk busy
                    during.push(len(x.a, x.b));
                }
            }
            if whose == p {
                last = last.max(x.b);
            } else if x.b > last {
                (last, whose, other) = (x.b, p, last);
            } else {
                other = other.max(x.b);
            }
        }
        let v = if before.len() >= 5 { &mut before } else { &mut during };
        v.sort_by(f64::total_cmp);
        let usual = (v.len() >= 5).then(|| v[v.len() / 2]);
        self.alone.insert(key, usual);
        usual
    }

    /// Everybody's demand on the disk while `io` was under way, in ns of disk time on the slowest usual disk;
    /// the sum of it on the fastest; and how many bytes others than the asker wanted.
    fn demand(&mut self, io: &Io, since: Ns, tw: Ns) -> (Vec<User>, f64, u64) {
        let ix = self.ix;
        let (s, fast) = self.speed(io.dev);
        let mut users = vec![];
        let mut least = 0.0;
        let mut others = 0;
        if let Some(d) = ix.devs.get(&io.dev) {
            let k = d.reach.partition_point(|r| *r <= since);
            for i in d.ios[k..].iter().take(20_000) {
                let x = ix.ios[*i as usize];
                if x.a >= tw {
                    break;
                }
                if x.b <= since {
                    continue;
                }
                self.budget = self.budget.saturating_sub(1);
                let cost = s.seek + x.bytes as f64 * s.per_byte;
                least += fast.seek + x.bytes as f64 * fast.per_byte;
                if ix.prog(x.th) != ix.prog(io.th) {
                    others += u64::from(x.bytes);
                }
                let (who, hand, clear) = self.asker_of(&x);
                // thrown out before and now fetched back, or just a program reading its files?
                let swap = x.file.is_some_and(|f| is_swap(ix.text(f)));
                let part = self.of_the_shortage(who);
                let back = part || x.paging && (swap || self.short() == Some(true) || x.file.is_none() && self.mostly_swap(ix.prog(x.th)));
                add(&mut users, who, hand, cost, back);
                doubt(&mut users, who, if clear && (back || !x.paging || self.first_time(x.th)) { 0.0 } else { cost }, back);
            }
        }
        // Windows also writes what a program copies. Then its writing says nothing about memory.
        let all: f64 = users.iter().map(|u| u.ns).sum();
        let copied: f64 = users.iter().filter(|u| !u.flag && matches!(u.who, Actor::Prog(p) if p != ix.prog(io.th))).map(|u| u.ns).sum();
        if copied > 0.1 * all {
            if let Some(i) = users.iter().position(|u| u.flag && u.who == Actor::System) {
                let u = users.swap_remove(i);
                add(&mut users, u.who, u.hand, u.ns, false);
            }
        }
        (users, least, others)
    }

    /// Did `who` want clearly more from the disk during the stall than `own`, in bytes and in time of the disk? If not, `own`
    /// filled the queue itself as much, or one of them had many small requests and the other few large ones: then who held
    /// up whom depends on the disk.
    fn wanted_more(&mut self, dev: u32, who: Actor, own: Actor) -> bool {
        let ix = self.ix;
        if !self.loads.contains_key(&dev) {
            let (from, to) = (self.from, self.to);
            let (s, _) = self.speed(dev);
            let mut all: Vec<(Actor, f64, f64)> = vec![];
            if let Some(d) = ix.devs.get(&dev) {
                let k = d.reach.partition_point(|r| *r <= from);
                for x in d.ios[k..].iter().take(50_000).map(|i| ix.ios[*i as usize]).take_while(|x| x.a < to).filter(|x| x.b > from) {
                    let who = self.asker_of(&x).0;
                    let (bytes, cost) = (x.bytes as f64, s.seek + x.bytes as f64 * s.per_byte);
                    match all.iter_mut().find(|a| a.0 == who) {
                        Some(a) => (a.1, a.2) = (a.1 + bytes, a.2 + cost),
                        None => all.push((who, bytes, cost)),
                    }
                }
            }
            self.loads.insert(dev, all);
        }
        let of = |who: Actor| self.loads[&dev].iter().find(|a| a.0 == who).map_or((0.0, 0.0), |a| (a.1, a.2));
        let (them, us) = (of(who), of(own));
        them.0 > 1.5 * us.0 && them.1 > 1.5 * us.1
    }

    /// All bytes wanted from the disk in this time.
    fn wanted(&self, dev: u32, since: Ns, tw: Ns) -> f64 {
        let ix = self.ix;
        let Some(d) = ix.devs.get(&dev) else { return 0.0 };
        let k = d.reach.partition_point(|r| *r <= since);
        d.ios[k..].iter().take(20_000).map(|i| ix.ios[*i as usize]).take_while(|x| x.a < tw).filter(|x| x.b > since).map(|x| x.bytes as f64).sum()
    }

    /// Did another disk have a lot to do for most of this time?
    fn busy_elsewhere(&self, dev: u32, since: Ns, tw: Ns) -> bool {
        self.ix.devs.keys().filter(|d| **d != dev).any(|d| {
            let ios = &self.ix.devs[d];
            let k = ios.reach.partition_point(|r| *r <= since);
            let (mut open, mut bytes) = (0.0, 0.0);
            for x in ios.ios[k..].iter().take(20_000).map(|i| self.ix.ios[*i as usize]).take_while(|x| x.a < tw).filter(|x| x.b > since) {
                open += len(x.a.max(since), x.b.min(tw));
                bytes += f64::from(x.bytes);
            }
            open > 0.5 * len(since, tw) && (bytes > 4e6 || open > 3.0 * len(since, tw))
        })
    }

    /// Whatever the speed of the disk: was there a queue all the time, and did the disk work it off steadily?
    fn worked_off(&self, dev: u32, since: Ns, tw: Ns) -> bool {
        let ix = self.ix;
        let Some(d) = ix.devs.get(&dev) else { return false };
        let k = d.reach.partition_point(|r| *r <= since);
        let (mut open, mut ends) = (0.0, vec![since, tw]);
        for x in d.ios[k..].iter().take(20_000).map(|i| ix.ios[*i as usize]).take_while(|x| x.a < tw).filter(|x| x.b > since) {
            open += len(x.a.max(since), x.b.min(tw));
            if x.done && x.b < tw {
                ends.push(x.b);
            }
        }
        ends.sort_unstable();
        let pause = ends.windows(2).map(|w| w[1] - w[0]).max().unwrap_or(0);
        ends.len() >= 10 && pause < (tw - since) / 4 && open > 3.0 * len(since, tw)
    }

    /// Who wanted this request? Kernel workers write what programs left behind.
    fn asker_of(&mut self, x: &Io) -> (Actor, Th, bool) {
        let (who, hand, clear) = self.behind(x.th, x.a, 0);
        // the same file is no proof when the system writes many files, so only one possible program counts
        if who != Actor::System {
            return (who, hand, clear);
        }
        let Some(f) = x.file else { return (who, hand, clear) };
        let mut found: Option<Th> = None;
        if let Some(d) = self.ix.devs.get(&x.dev) {
            for o in d.ios.iter().rev().map(|i| self.ix.ios[*i as usize]).take(20_000).filter(|o| o.file == Some(f) && self.ix.sort(o.th) == Sort::User) {
                if found.is_some_and(|t| self.ix.prog(t) != self.ix.prog(o.th)) {
                    return (who, hand, clear);
                }
                found = Some(o.th);
            }
        }
        found.map_or((who, hand, clear), |t| (self.actor(t), t, true))
    }

    #[allow(clippy::too_many_arguments)]
    fn disk(&mut self, th: Th, io: u32, g0: Ns, tw: Ns, a: Ns, b: Ns, at: usize, q: Quest) {
        let ix = self.ix;
        let io = ix.ios[io as usize];
        let since = io.a.min(g0).max(g0.saturating_sub(2_000 * MS));
        let took = len(since, tw);
        let (users, least, others) = self.demand(&io, since, tw);
        let own = Actor::Prog(ix.prog(th));
        let total: f64 = users.iter().map(|u| u.ns).sum();
        let span = len(a, b);
        if total <= 0.0 {
            return self.lost_track(at, span);
        }
        // far slower than all the open requests together can explain: the disk itself
        // Fast compared with what an ordinary disk needs for all that is not slow, even if it was faster before.
        let bytes: f64 = self.wanted(io.dev, since, tw);
        let slower = took > 3.0 * total + 2e6;
        let slow = slower && took > 16e6 + bytes * 20.0;
        // It had nothing to do for half of the time, so something else held our request up. Or it was no real disk, and the
        // one it lies on had plenty to do.
        let idle = slow && (self.wanted(io.dev, since, since + tw.saturating_sub(since) / 2) == 0.0 || self.busy_elsewhere(io.dev, since, tw));
        let explained = if slow { total / took } else { 1.0 };
        // between "clearly the queue" and "clearly the disk" we do not know
        let was = self.guessing;
        self.guessing |= idle || if slow { took < 5.0 * total + 2e6 } else if slower { bytes < 256e3 } else { took > 3.0 * least + 2e6 && !self.worked_off(io.dev, since, tw) };
        let mine: f64 = users.iter().filter(|u| u.who == own || u.who == Actor::Prog(self.me) || u.hand == th).map(|u| u.ns).sum::<f64>() / total;
        // of all this time others can only have caused what it took longer than usual
        let theirs = if slow { 1.0 - mine } else { (1.0 - mine).min(self.usual_alone(&io).map_or(1.0, |usual| (1.0 - usual / took).max(0.0))) };
        let part = |mine_too: bool| if mine_too { (1.0 - theirs) / mine.max(1e-9) } else { theirs / (1.0 - mine).max(1e-9) };
        for u in users {
            let ns = span * explained * u.ns / total * part(u.who == own || u.who == Actor::Prog(self.me) || u.hand == th);
            if u.who == own || u.who == Actor::Prog(self.me) || u.hand == th {
                self.own(th, a, b, ns, How::OwnWait, at, q);
            } else if u.flag {
                let n = self.step(at, Actor::Memory, How::AteMemory);
                let was = self.soft;
                self.soft |= self.short() == Some(true) && !self.mostly_swap(ix.prog(th));
                self.charge(n, u.hand, ns);
                self.soft = was;
            } else {
                // the system hardly ever reads or writes for itself: somebody made it do so, and we do not see who
                let was = self.guessing;
                self.guessing |= u.who == Actor::System || u.doubt > 0.2 * u.ns;
                let more = self.wanted_more(io.dev, u.who, own);
                self.guessing |= !more;
                let n = self.step(at, u.who, How::FloodedDisk);
                self.charge_servant(n, u.hand, ns, u.ns > 0.2 * total, since, tw);
                self.guessing = was;
            }
        }
        if explained < 1.0 {
            // Slow by itself, or slower than we thought under what others had given it to do? The second cannot be
            // ruled out if that was a lot: a disk with a full cache is many times slower than before.
            self.guessing |= others > 4 << 20;
            // Requests from before the recording were still open: nobody knows whose they were, or how much they wanted.
            let k = ix.strays.partition_point(|t| *t < since);
            self.guessing |= ix.strays.get(k).is_some_and(|t| *t <= tw);
            // Lost pages that are fetched back one by one: the disk may be slow, but why had they been lost?
            let paging = io.paging || self.pages(ix.prog(io.th));
            self.guessing |= paging && !self.first_time(io.th);
            let n = self.step(at, Actor::Disk(io.dev), How::SlowAnswer);
            self.charge(n, NOBODY, span * (1.0 - explained));
        }
        self.guessing = was;
    }

    // ---- memory ------------------------------------------------------------------------------

    #[allow(clippy::too_many_arguments)]
    fn paging(&mut self, th: Th, file: Option<Str>, g0: Ns, tw: Ns, a: Ns, b: Ns, at: usize, q: Quest) {
        let ix = self.ix;
        // the page came late because somebody else (who is not short of memory) keeps the disk busy
        if let Some(io) = self.finished(&ix.threads[th as usize].ios, g0, tw, 2 * MS) {
            let x = ix.ios[io as usize];
            let (users, ..) = self.demand(&x, x.a.min(g0), tw);
            let me = self.actor(th);
            let others: f64 = users.iter().filter(|u| !u.flag && u.who != me).map(|u| u.ns).sum();
            let pages: f64 = users.iter().filter(|u| u.flag).map(|u| u.ns).sum();
            // what this disk usually needs tells more than any estimate of what the others wanted
            let hindered = match self.usual_alone(&x) {
                Some(usual) => others > 0.0 && usual < 0.5 * len(x.a.min(g0), tw),
                None => others > 0.5 * len(g0, tw),
            };
            if hindered && others > 3.0 * pages {
                return self.disk(th, io, g0, tw, a, b, at, q);
            }
        }
        let name = file.map_or(String::new(), |f| ix.text(f).to_lowercase());
        let was = (self.guessing, self.soft);
        // a file on another computer
        if ["\\\\", "\\device\\mup\\", "\\device\\lanmanredirector\\"].iter().any(|x| name.starts_with(x)) {
            self.soft = true;
            let n = self.step(at, Actor::Network, How::SlowAnswer);
            self.charge(n, NOBODY, len(a, b));
            (self.guessing, self.soft) = was;
            return;
        }
        // Pages come back from the swap space only if they had been thrown out before. Pages of ordinary files prove
        // nothing by themselves, however many programs read some: every program that starts reads its own files
        // that way. They are pages that had to be fetched back only if hardly any memory was free.
        let p = ix.prog(th);
        let code = [".dll", ".exe", ".sys", ".so", ".mui", ".node", ".dylib"].iter().any(|e| name.ends_with(e)) || name.contains(".so.");
        let swap = is_swap(&name) || name.is_empty() && self.mostly_swap(p);
        let (short, others) = (self.short(), self.others_paging(p));
        // (when most of its pages come from the swap space, the rest had been thrown out with them, even if the shortage is over)
        let short = if self.mostly_swap(p) { Some(true) } else { short };
        // What a program that is just starting reads of its own was never there. The files that all programs share had been.
        let lost = !self.just_started(th) || ["\\windows\\", "/lib/", "/lib64/"].iter().any(|x| name.contains(x));
        if swap || short == Some(true) && lost && (code || name.is_empty() || others > 0) {
            // Pages in the page file show that the memory was used for something else at some time. That it ran short is certain
            // only if little was free as well: a very large copy on a healthy computer might push them out too. And a handful of
            // them proves nothing: healthy computers fetch one now and then (up to 24 were counted with 13 of 16 GB free).
            self.guessing |= self.short() != Some(true) && self.from_swap(p) < 30;
            self.soft |= !swap || self.short() != Some(true);
            let n = self.step(at, Actor::Memory, How::AteMemory);
            self.charge(n, NOBODY, len(a, b));
            (self.guessing, self.soft) = was;
            return;
        }
        // It reads its own files for the first time: proven only if it was seen starting a moment ago. A program that has been
        // there for longer may have lost these pages to somebody, however much memory is free again by now.
        self.soft |= short.is_none();
        self.guessing |= !self.first_time(th);
        let io = self.finished(&ix.threads[th as usize].ios, g0, tw, 2 * MS);
        match io.filter(|io| len(g0, tw) > 16e6 + 20.0 * f64::from(ix.ios[*io as usize].bytes)) {
            // that is long even for an old disk: ask what kept it
            Some(io) => self.disk(th, io, g0, tw, a, b, at, q),
            None => {
                // no request to be seen: a page usually takes a moment, so who knows what kept this one
                self.guessing |= io.is_none() && len(g0, tw) > 100e6;
                self.own(th, a, b, len(a, b), How::OwnWait, at, q);
            }
        }
        (self.guessing, self.soft) = was;
    }

    /// A page came back during this wait. Was that what `th` waited for? If the wait was no page wait, and somebody else
    /// ended it, or the disk had nothing to do for most of the time, then something held the page up on its way to the
    /// disk: a virus scanner, a network drive.
    fn really_paging(&self, th: Th, by: Th, why: Why, file: Option<Str>, g0: Ns, tw: Ns) -> bool {
        let ix = self.ix;
        if !matches!(why, Why::Object | Why::Queue | Why::Reply | Why::Window | Why::Lock | Why::Unknown) || file.is_some_and(|f| is_swap(ix.text(f))) {
            return true;
        }
        if by < SPECIAL && by != th && ix.sort(by) == Sort::User && !self.passes_on(by) {
            return false;
        }
        let half = g0 + tw.saturating_sub(g0) / 2;
        self.finished(&ix.threads[th as usize].ios, g0, tw, 2 * MS).is_some_and(|io| ix.ios[io as usize].a <= half)
    }

    /// For the notes, unless plenty was free: is memory short, and who took it?
    pub fn about_memory(&self) -> Option<String> {
        let short = match self.short() {
            Some(false) => return None,
            Some(true) => "short",
            None => "tight or not known",
        };
        let mb = |bytes: u64| bytes >> 20;
        let free = self.ix.trace.free.map_or(String::new(), |f| format!(", {} of {} MB free", mb(f.0), mb(f.1)));
        let who = self.grower.map_or(String::new(), |p| format!(", taken by {}", self.ix.programs[p as usize].name));
        let waited = if self.no_page { ", a program had to wait for a page" } else { "" };
        (self.ix.trace.free.is_some() || self.no_page).then(|| format!("memory {short}{waited}{free}{who}"))
    }

    /// Was memory short during the stall? `None`: nobody looked, or it is neither clearly short nor clearly plenty.
    /// Windows itself reports low memory below 32 MB for every 4 GB, but at most 64 MB, and plenty again above three
    /// times that (CreateMemoryResourceNotification). Below the second limit it counts as short here; from a tenth
    /// of all memory on nothing has to be thrown out that is in use. While one program takes a lot of memory quickly that is
    /// no proof: what is free also counts what was thrown out for it a moment ago.
    fn short(&self) -> Option<bool> {
        if self.no_page {
            return Some(true);
        }
        let (free, all) = self.ix.trace.free.filter(|f| f.1 > 0)?;
        let low = 3 * (all / 128).min(64 << 20);
        // a little above the limit it still counts if one program has clearly just taken the memory
        if free <= low || free <= 2 * low && self.grower.is_some() { Some(true) } else if free >= (all / 10).max(low) && self.grower.is_none() { Some(false) } else { None }
    }

    /// Memory is short, and `who` keeps the disk busy with that: Windows writes away what it throws out, the one who took the
    /// memory is thrown out itself, and whoever else waits for pages is a victim too. Not so a program that only copies files.
    fn of_the_shortage(&mut self, who: Actor) -> bool {
        if self.short() != Some(true) {
            return false;
        }
        match who {
            Actor::System => true,
            Actor::Prog(p) => self.grower == Some(p) || self.pages(p),
            _ => false,
        }
    }

    /// Did `p` itself lose noticeable time to pages coming back from disk during the stall?
    fn pages(&mut self, p: Prog) -> bool {
        self.others_paging(p);
        self.paging_programs.as_ref().is_some_and(|all| all.contains(&p))
    }

    /// Was the program of `th` seen starting, not long before the stall or during it? (That it did nothing before proves no
    /// start: an old program that nobody used for a while looks the same, and that one has lost its pages.)
    fn just_started(&self, th: Th) -> bool {
        self.ix.trace.started.get(&self.ix.threads[th as usize].pid).is_some_and(|t| *t > 0 && *t < self.to && t.saturating_add(5_000 * MS) > self.from)
    }

    /// Did the frozen program have to fetch many pages from the disk that it may have had in memory before? Then waiting for them is
    /// only a part of it: every page costs it work as well, and none of that is proof against it.
    pub fn fetches_back(&self) -> bool {
        let ix = self.ix;
        let mut lost = 0.0;
        for t in ix.programs[self.me as usize].threads.iter().filter(|t| !self.first_time(**t)) {
            lost += ix.threads[*t as usize].faults.iter().filter(|f| f.1 > self.from && f.0 < self.to).map(|f| len(f.0.max(self.from), f.1.min(self.to)) + 0.25e6).sum::<f64>();
        }
        lost > 0.1 * len(self.from, self.to)
    }

    /// Do the pages that `th` reads come from the disk because its program needs them for the first time?
    /// A start reads without a break. Whoever did without the disk for a while after it was started already had what it needs.
    fn first_time(&self, th: Th) -> bool {
        const BREAK: Ns = 1_000 * MS;
        if !self.just_started(th) || self.grower.is_some() || self.short() == Some(true) {
            return false;
        }
        let ix = self.ix;
        let pid = ix.threads[th as usize].pid;
        if let Some(known) = self.starting.borrow().get(&pid) {
            return *known;
        }
        let all = &ix.programs[ix.prog(th) as usize].threads;
        let mut reads: Vec<(Ns, Ns)> = all.iter().map(|t| &ix.threads[*t as usize]).filter(|t| t.pid == pid).flat_map(|t| &t.faults).filter(|f| f.0 < self.from).map(|f| (f.0, f.1)).collect();
        reads.sort_unstable();
        reads.push((self.from, self.from));
        let mut at = ix.trace.started.get(&pid).copied().unwrap_or(0).max(ix.start);
        let known = reads.iter().all(|(x, y)| {
            let near = *x <= at.saturating_add(BREAK);
            at = at.max(*y);
            near
        });
        self.starting.borrow_mut().insert(pid, known);
        known
    }

    /// How many pages did `p` read back from swap space during the stall?
    fn from_swap(&self, p: Prog) -> usize {
        let ix = self.ix;
        let known = |f: Option<Str>| f.is_some_and(|f| is_swap(ix.text(f)));
        ix.programs[p as usize].threads.iter().flat_map(|t| &ix.threads[*t as usize].faults).filter(|f| f.1 > self.from && f.0 < self.to && known(f.2)).count()
    }

    /// Were most of the pages that `p` waited for during the stall read back from swap space?
    fn mostly_swap(&mut self, p: Prog) -> bool {
        if let Some(known) = self.swapping.get(&p) {
            return *known;
        }
        let ix = self.ix;
        let (mut swap, mut other) = (0.0, 0.0);
        for t in &ix.programs[p as usize].threads {
            for f in &ix.threads[*t as usize].faults {
                let ns = len(f.0.max(self.from), f.1.min(self.to));
                if f.2.is_some_and(|f| is_swap(&ix.text(f).to_lowercase())) { swap += ns } else { other += ns }
            }
        }
        self.swapping.insert(p, swap > other);
        swap > other
    }

    /// How many programs besides `p` lost noticeable time to pages coming back from disk during the stall?
    fn others_paging(&mut self, p: Prog) -> usize {
        if self.paging_programs.is_none() {
            let mut lost: Map<Prog, f64> = Map::default();
            for t in &self.ix.threads {
                let ns: f64 = t.faults.iter().map(|f| len(f.0.max(self.from), f.1.min(self.to))).sum();
                *lost.entry(t.prog).or_default() += ns;
            }
            self.paging_programs = Some(lost.into_iter().filter(|l| l.1 > 0.03 * len(self.from, self.to)).map(|l| l.0).collect());
        }
        self.paging_programs.iter().flatten().filter(|x| **x != p).count()
    }

    // ---- woken by an interrupt -------------------------------------------------------------------

    /// Long driver routines that ran back to back until the moment `tw`; returns where they began.
    fn held_by_drivers(&mut self, tw: Ns, a: Ns, b: Ns, at: usize) -> Ns {
        let r = &self.ix.routines;
        let mut k = r.partition_point(|r| r.1 < tw);
        // the routine that did the waking ends a little later
        while k < r.len() && r[k].0 <= tw && r[k].1 <= tw.saturating_add(200 * MS) {
            k += 1;
        }
        let mut edge = tw;
        let mut parts = vec![];
        for (x, y, m) in r[..k].iter().rev().take(2000).filter(|r| r.1.saturating_sub(r.0) >= MS) {
            if *x < edge && y.saturating_add(MS / 5) >= edge {
                parts.push((*x, edge, *m));
                edge = *x;
            } else if y.saturating_add(50 * MS) < edge {
                break;
            }
        }
        for (x, y, m) in parts {
            let n = self.step(at, self.routine(m), How::DriverHeldCpu);
            self.charge(n, NOBODY, len(x.max(a), y.min(b)));
        }
        edge
    }

    /// Did programs keep all processors busy for most of `a..b`?
    fn full(&self, a: Ns, b: Ns) -> bool {
        let ix = self.ix;
        let busy: f64 = (0..ix.cpus.len()).flat_map(|c| ix.on_cpu(c, a, b)).filter(|r| ix.sort(r.th) != Sort::Idle).map(|r| len(r.a.max(a), r.b.min(b))).sum();
        busy > 0.8 * len(a, b) * ix.cpus.len() as f64
    }

    /// Was a routine of the network, or of the clock, running at this moment on any processor?
    fn routines_at(&self, t: Ns) -> (bool, bool) {
        let r = &self.ix.routines;
        let k = r.partition_point(|r| r.1 < t.saturating_sub(MS / 50));
        let now = r[k..].iter().take(200).take_while(|x| x.1 <= t.saturating_add(20 * MS)).filter(|x| x.0 <= t.saturating_add(MS / 50));
        now.fold((false, false), |f, x| match kind_of(self.ix.text(x.2)) {
            Module::Net => (true, f.1),
            Module::Clock => (f.0, true),
            _ => f,
        })
    }

    /// An interrupt ended a wait that was not a plain sleep: a time limit, or news from outside?
    /// Also says whether that is shown by the recording or only our best guess.
    fn outside(&self, by: Th, tw: Ns) -> (Outside, bool) {
        if by == TIMER {
            // the reader of the recording may take a network answer for the clock when both come at once
            let r = &self.ix.routines;
            let k = r.partition_point(|r| r.1 < tw.saturating_sub(MS / 3));
            let net = r[k..].iter().take(200).take_while(|x| x.1 <= tw.saturating_add(20 * MS)).any(|x| x.0 <= tw && matches!(kind_of(self.ix.text(x.2)), Module::Net));
            return (Outside::Timer, !net);
        }
        if by == NOBODY {
            return (Outside::Unclear, false);
        }
        if by == NETWORK {
            return (Outside::Net, true);
        }
        if (SPECIAL..NETWORK).contains(&by) {
            let m = by - SPECIAL;
            return match kind_of(self.ix.text(m)) {
                // that the routine of a network card ran just then proves nothing: on a virtual machine the disk comes the same
                // way, and on a busy network one always runs
                Module::Net => (Outside::Unclear, false),
                Module::Clock => (Outside::Timer, false),
                Module::Disk => (Outside::Unclear, false),
                Module::Other => (Outside::Device(m), false),
            };
        }
        // Not said, but perhaps we know which routine was running at that moment.
        let (net, clock) = self.routines_at(tw);
        if net {
            return (Outside::Unclear, false);
        }
        if clock {
            (Outside::Timer, true)
        } else if self.ix.marks_every_sleep() {
            // it would have been called a sleep
            (Outside::Unclear, false)
        } else {
            // most such waits simply ran into their time limit
            (Outside::Timer, false)
        }
    }
}

enum Outside {
    Timer,
    Net,
    Device(Str),
    Unclear,
}

enum Module {
    Net,
    Disk,
    Clock,
    Other,
}

const NET: [&str; 24] = [
    "net", "tcpip", "ndis", "afd.", "wifi", "wlan", "http.sys", "msquic", "vmbus", "e1000", "e1d", "e1g", "e1r", "e1y", "e1i", "rtl8", "rt64", "rt68", "rtw", "bcm", "athw", "mrvl", "rndis",
    "eth",
];
/// Windows, and the usual screens of Linux.
const PASSERS: [&str; 8] = ["csrss.exe", "dwm.exe", "Xorg", "Xwayland", "gnome-shell", "kwin_x11", "kwin_wayland", "sway"];
/// Network cards whose driver names are too short to look for them inside other names.
const CARDS: [&str; 9] = ["mana", "mlx", "igb", "igc", "ixg", "i40e", "ena.", "enad", "killer"];
const DISK: [&str; 13] = ["stor", "nvme", "ahci", "disk", "classpnp", "partmgr", "volmgr", "volsnap", "ntfs", "scsi", "block", "ataport", "virtio_blk"];

/// What a driver is for, as far as its file name tells.
fn kind_of(module: &str) -> Module {
    let m = module.to_lowercase();
    let virtio = |ends: &[&str]| m.starts_with("virtio") && ends.iter().any(|e| m.contains(e));
    // Linux names its network cards enp3s0, eno1, ens5, wlp2s0 ...
    let card = ["enp", "eno", "ens", "enx", "wlp", "wlo", "wls", "wlx"].iter().any(|n| m.strip_prefix(n).is_some_and(|r| r.starts_with(|c: char| c.is_ascii_hexdigit())));
    if virtio(&["-req", "-event"]) {
        Module::Disk
    } else if card || virtio(&["-input", "-output"]) || CARDS.iter().any(|n| m.starts_with(n)) {
        Module::Net
    } else if DISK.iter().any(|n| m.contains(n)) {
        Module::Disk
    } else if NET.iter().any(|n| m.contains(n)) {
        Module::Net
    } else if m.contains("timer") || m.starts_with("ntoskrnl") || m.starts_with("ntkrnl") || m.starts_with("hal.") {
        Module::Clock
    } else {
        Module::Other
    }
}

/// Somebody who used a processor or the disk while others waited for it.
struct User {
    who: Actor,
    /// The thread that used most, and how much that was.
    hand: Th,
    most: f64,
    ns: f64,
    /// Part of it that may have been on somebody else's order.
    doubt: f64,
    flag: bool,
}

fn doubt(users: &mut [User], who: Actor, ns: f64, flag: bool) {
    if let Some(u) = users.iter_mut().find(|u| u.who == who && u.flag == flag) {
        u.doubt += ns;
    }
}

fn add(users: &mut Vec<User>, who: Actor, hand: Th, ns: f64, flag: bool) {
    match users.iter_mut().find(|u| u.who == who && u.flag == flag) {
        Some(u) => {
            u.ns += ns;
            if ns > u.most {
                (u.hand, u.most) = (hand, ns);
            }
        }
        None => users.push(User { who, hand, most: ns, ns, doubt: 0.0, flag }),
    }
}
