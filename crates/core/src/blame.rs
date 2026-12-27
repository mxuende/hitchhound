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
}

/// How often one program turned to another first, and the other way round.
#[derive(Default, Clone, Copy, Debug)]
struct Pair {
    came: f64,
    went: f64,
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
}

pub struct Blame<'a> {
    ix: &'a Index<'a>,
    me: Prog,
    from: Ns,
    pub steps: Vec<Step>,
    child: Map<(usize, Actor, How), usize>,
    /// Thread that did the most in a step, to name a process.
    pub hands: Map<Actor, Map<Th, f64>>,
    /// Time that was explained by a guess rather than by an event.
    pub weak: f64,
    guessing: bool,
    budget: u32,
    relations: Map<Prog, Relations>,
    speeds: Map<u32, Speed>,
    last_clients: Option<(Th, Ns, Ns, bool, Vec<(Th, f64)>)>,
    bosses: Map<(Th, u32), (Actor, Th)>,
    /// Per program: how new its processor use is, 0.3 (as always) to 1 (only now).
    fresh: Map<Prog, f64>,
}

fn len(a: Ns, b: Ns) -> f64 {
    b.saturating_sub(a) as f64
}

impl<'a> Blame<'a> {
    pub fn new(ix: &'a Index<'a>, victim: Th, from: Ns, to: Ns) -> Blame<'a> {
        let me = ix.prog(victim);
        let mut b = Blame {
            ix,
            me,
            from,
            steps: vec![Step { up: 0, who: Actor::Prog(me), how: How::Unknown, own: 0.0 }],
            child: Map::default(),
            hands: Map::default(),
            weak: 0.0,
            guessing: false,
            budget: STEPS,
            relations: Map::default(),
            speeds: Map::default(),
            last_clients: None,
            bosses: Map::default(),
            fresh: Map::default(),
        };
        b.compare_with_before(from, to);
        let q = Quest { asker: NOBODY, since: from, until: to, depth: 0, strict: false };
        b.walk(victim, from.max(ix.start), to.min(ix.end), 0, q);
        b
    }

    // ---- writing down ------------------------------------------------------------------

    fn step(&mut self, at: usize, who: Actor, how: How) -> usize {
        if self.steps[at].who == who {
            return at;
        }
        let steps = &mut self.steps;
        *self.child.entry((at, who, how)).or_insert_with(|| {
            steps.push(Step { up: at, who, how, own: 0.0 });
            steps.len() - 1
        })
    }

    fn charge(&mut self, at: usize, th: Th, ns: f64) {
        if !(ns > 0.0) {
            return;
        }
        self.steps[at].own += ns;
        if self.guessing {
            self.weak += ns;
        }
        if th < SPECIAL {
            *self.hands.entry(self.steps[at].who).or_default().entry(th).or_default() += ns;
        }
    }

    /// Time the frozen program spent on itself.
    fn charge_me(&mut self, at: usize, how: How, ns: f64) {
        let steps = &mut self.steps;
        let n = *self.child.entry((at, Actor::Prog(self.me), how)).or_insert_with(|| {
            steps.push(Step { up: at, who: Actor::Prog(self.me), how, own: 0.0 });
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
        self.own(th, a, b, len(a, b) - stolen, How::OwnWork, at, q);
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
        let known = wake.is_some() || after.is_some() && why == Why::Sleep || own_io;
        let tw = wake.map_or(g1, |w| w.t.max(g0));
        if a < tw.min(b) {
            let by = wake.map_or(INTERRUPT, |w| w.by);
            if known {
                self.waiting(th, why, by, g0, tw, a, tw.min(b), at, q);
            } else {
                self.guess(th, k, a, tw.min(b), at, q);
            }
        }
        if tw.max(a) < b {
            self.ready(th, before, after, tw.max(a), b, at);
        }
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
        (x.t > run_start && x.t + MS / 5 >= g0).then_some(Wake { t: g0, ..x })
    }

    #[allow(clippy::too_many_arguments)]
    fn waiting(&mut self, th: Th, why: Why, by: Th, g0: Ns, tw: Ns, a: Ns, b: Ns, at: usize, q: Quest) {
        let ix = self.ix;
        let me = &ix.threads[th as usize];
        // a page came back from disk during this wait
        let k = me.faults.partition_point(|f| f.1 <= g0);
        let fault = me.faults[k..].iter().take_while(|f| f.0 < tw || f.1 <= tw).take(256).find(|f| f.1.min(tw).saturating_sub(f.0.max(g0)) * 2 >= tw - g0);
        if why == Why::PageIn || fault.is_some() {
            return self.paging(th, fault.and_then(|f| f.2), g0, tw, a, b, at, q);
        }
        let sort = if by < SPECIAL { ix.sort(by) } else { Sort::Relay };
        let relay = by == th || matches!(sort, Sort::Relay | Sort::Idle);
        // a disk request that finished just before the wake-up is what it was waiting for
        if relay && by != TIMER || sort == Sort::Kernel || why == Why::Io {
            // a pile of finished requests is worked off one by one, so the news may come late
            let near = if why == Why::Io && relay { (2 * MS).max((tw - g0) / 2) } else { MS / 5 };
            let mine = self.finished(&me.ios, g0, tw, near);
            let askers = if mine.is_none() && q.asker < SPECIAL && relay { self.finished(&ix.threads[q.asker as usize].ios, g0, tw, near) } else { None };
            let any = if mine.is_none() && askers.is_none() && why == Why::Io && relay { self.finished_by_anyone(g0, tw) } else { None };
            if let Some(io) = mine.or(askers).or(any) {
                return self.disk(th, io, g0, tw, a, b, at, q);
            }
        }
        if !relay && by < SPECIAL {
            let how = if self.asked(th, by, g0, tw) || self.usually_asks(th, by) { How::SlowAnswer } else { How::HeldLock };
            let n = self.step(at, self.actor(by), how);
            let deeper = Quest { asker: th, since: a, until: tw, depth: q.depth + 1, strict: false };
            return self.walk(by, a, b, n, deeper);
        }
        // long driver routines right up to the wake-up held it back
        let late = self.held_by_drivers(tw, a, b, at);
        let b = b.min(late).max(a);
        if why == Why::Sleep {
            return self.own(th, a, b, len(a, b), How::OwnWait, at, q);
        }
        if why == Why::Io {
            // a disk style wait, but no request to show for it
            return self.lost_track(at, len(a, b));
        }
        let (what, certain) = self.outside(by, tw);
        let was = self.guessing;
        self.guessing |= !certain;
        match what {
            Outside::Timer => self.own(th, a, b, len(a, b), How::OwnWait, at, q),
            Outside::Net => {
                let n = self.step(at, Actor::Network, How::SlowAnswer);
                self.charge(n, NOBODY, len(a, b))
            }
            Outside::Device(m) => {
                let n = self.step(at, Actor::Driver(m), How::SlowAnswer);
                self.charge(n, NOBODY, len(a, b))
            }
            Outside::Unclear => self.lost_track(at, len(a, b)),
        }
        self.guessing = was;
    }

    /// Nobody was seen waking it. If it had just asked somebody, look at that one, but remember that it is a guess.
    fn guess(&mut self, th: Th, k: usize, a: Ns, b: Ns, at: usize, q: Quest) {
        let ix = self.ix;
        let last = k.checked_sub(1).map(|k| ix.runs[ix.threads[th as usize].runs[k] as usize]);
        let w = &ix.threads[th as usize].wakes;
        let asked = last.and_then(|r| {
            let n = w.partition_point(|w| ix.wakes[*w as usize].t <= r.b);
            let x = ix.wakes[w[n.checked_sub(1)?] as usize];
            (x.t >= r.a && r.b - x.t < 5 * MS && x.target != q.asker && x.target != th).then_some(x.target)
        });
        let was = std::mem::replace(&mut self.guessing, true);
        match asked {
            Some(x) => {
                let n = self.step(at, self.actor(x), How::SlowAnswer);
                self.walk(x, a, b, n, Quest { asker: th, since: a, until: b, depth: q.depth + 4, strict: false });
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
        w[k..].iter().map(|w| ix.wakes[*w as usize]).take_while(|x| x.t < tw).take(1000).any(|x| x.by < SPECIAL && ix.prog(x.by) == p)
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
                let (who, hand) = self.behind(r.th, x, 0);
                if let Actor::Prog(p) = who {
                    weight *= self.fresh.get(&p).copied().unwrap_or(1.0);
                }
                add(&mut users, who, hand, t * weight, c == home);
            }
            if c == home { at_home = busy } else { elsewhere += busy }
        }
        let others = (cpus.len() as f64 - 1.0).max(0.0) * span;
        // free processors next door, yet it had to stay in this queue: only this processor counts
        let bound = others == 0.0 || (at_home > 0.8 * span && elsewhere < 0.7 * others);
        let mut sum = 0.0;
        for u in &mut users {
            u.ns *= if u.flag { 2.0 } else if bound { 0.0 } else { 1.0 };
            sum += u.ns;
        }
        let full = if bound || others == 0.0 { at_home / span } else { ((at_home + elsewhere) / (others + span)).max(at_home / span) };
        // a processor was free and it still did not run: the system held it back, or we do not know
        let explained = if full > 0.8 { span } else { span * full };
        if sum > 0.0 {
            for u in users {
                let ns = explained * u.ns / sum;
                if u.who == Actor::Prog(self.me) {
                    self.charge_me(at, How::OwnWork, ns);
                } else {
                    let n = self.step(at, u.who, if matches!(u.who, Actor::Driver(_)) { How::DriverHeldCpu } else { How::TookProcessor });
                    self.charge_servant(n, u.hand, ns, u.ns > 0.2 * sum, a, b);
                }
            }
        }
        let hole = ix.hole_on(home, a, b) as f64;
        self.weak += explained.min(hole);
        let rest = if sum > 0.0 { span - explained } else { span };
        if rest > 0.0 {
            let was = std::mem::replace(&mut self.guessing, true);
            let blind = rest.min(hole);
            self.lost_track(at, blind);
            let n = self.step(at, Actor::System, How::TookProcessor);
            self.charge(n, NOBODY, rest - blind);
            self.guessing = was;
        }
    }

    /// Compares processor use during the stall with the time before it.
    fn compare_with_before(&mut self, from: Ns, to: Ns) {
        let ix = self.ix;
        let (from, to) = (from.max(ix.start), to.min(ix.end));
        let start = from.saturating_sub(USUAL_WINDOW).max(ix.start);
        if to <= from || from - start < 200 * MS {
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
    fn behind(&mut self, th: Th, t: Ns, hops: u8) -> (Actor, Th) {
        let ix = self.ix;
        if ix.sort(th) != Sort::Kernel {
            return (self.actor(th), th);
        }
        let me = &ix.threads[th as usize];
        let last = me.woken.partition_point(|w| ix.wakes[*w as usize].t <= t);
        let mut found = (Actor::System, NOBODY);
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
        if last > 0 {
            self.bosses.insert((th, last as u32 - 1), found);
        }
        found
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
        if p == self.me {
            return self.charge_me(at, how, ns);
        }
        if q.depth == 0 {
            return self.charge(at, th, ns);
        }
        if ix.sort(th) == Sort::Kernel {
            let (who, hand) = self.behind(th, a, 0);
            if who == Actor::System {
                return self.charge(at, th, ns);
            }
            if who == Actor::Prog(self.me) {
                return self.charge_me(at, how, ns);
            }
            let n = self.step(at, who, How::KeptHelperBusy);
            return self.charge(n, hand, ns);
        }
        let mut left = 1.0;
        for (client, part) in self.clients(th, q) {
            left -= part;
            if ix.prog(client) == self.me {
                self.charge_me(at, how, ns * part);
            } else {
                let n = self.step(at, self.actor(client), How::KeptHelperBusy);
                self.charge(n, client, ns * part);
            }
        }
        self.charge(at, th, ns * left.max(0.0));
    }

    /// `th` used up a processor or the disk. If it did so on the repeated orders of others, they pay.
    fn charge_servant(&mut self, at: usize, th: Th, ns: f64, matters: bool, a: Ns, b: Ns) {
        let mut left = 1.0;
        if matters && th < SPECIAL && self.ix.sort(th) == Sort::User {
            let q = Quest { asker: NOBODY, since: a.min(b.saturating_sub(300 * MS)).max(self.ix.start), until: b, depth: 1, strict: true };
            for (client, part) in self.clients(th, q) {
                left -= part;
                if self.ix.prog(client) == self.me {
                    self.charge_me(at, How::OwnWork, ns * part);
                } else {
                    let n = self.step(at, self.actor(client), How::KeptHelperBusy);
                    self.charge(n, client, ns * part);
                }
            }
        }
        self.charge(at, th, ns * left.max(0.0));
    }

    /// For whom was the helper `th` working while the asker waited? Parts of its time per client; the rest is its own.
    /// We look at its whole busy stretch, because a queue may have filled up before the asker came.
    fn clients(&mut self, th: Th, q: Quest) -> Vec<(Th, f64)> {
        if let Some((t, a, b, strict, m)) = &self.last_clients {
            if (*t, *a, *b, *strict) == (th, q.since, q.until, q.strict) {
                return m.clone();
            }
        }
        let ix = self.ix;
        let p = ix.prog(th);
        let (began, starter) = self.busy_since(th, q.since);
        let queued = began < q.since;
        // it wakes a client when it answers, or when it takes the next request out of a full queue:
        // either way the time between two such moments was somebody's request
        let mut found: Vec<Client> = vec![];
        let w = &ix.threads[th as usize].wakes;
        let k = w.partition_point(|w| ix.wakes[*w as usize].t <= began);
        let mut t = began;
        for x in w[k..].iter().map(|w| ix.wakes[*w as usize]).take(5000).take_while(|x| x.t.saturating_add(MS / 10) < q.until) {
            let c = ix.prog(x.target);
            if x.target == q.asker || c == p || ix.sort(x.target) != Sort::User {
                continue;
            }
            let ns = len(t, x.t);
            t = x.t;
            match found.iter_mut().find(|f| f.prog == c) {
                Some(f) => {
                    f.ns += ns;
                    f.answers += 1;
                }
                None => found.push(Client { prog: c, th: x.target, ns, answers: 1, trust: 0.0, weight: 0.0 }),
            }
        }
        let whole = len(began, q.until).max(1.0);
        let tail = len(t, q.until);
        let mut out: Vec<(Th, f64)> = vec![];
        // Somebody set it to work before the asker came and was never answered: a pile of orders, or one it is stuck with?
        if found.is_empty() {
            if let Some(x) = starter.filter(|x| queued && ix.prog(*x) != p && ix.prog(*x) != ix.prog(q.asker) && ix.sort(*x) == Sort::User) {
                found.push(Client { prog: ix.prog(x), th: x, ns: 0.0, answers: 0, trust: 0.0, weight: 0.0 });
            }
        }
        for f in &mut found {
            f.trust = self.serves(p, f.prog);
            // One answer proves no flood: the helper may simply have been slow with it. All the more
            // if the client is a regular whose earlier questions did no harm.
            let regular = self.relations.get(&p).and_then(|r| r.with.get(&f.prog)).is_some_and(|x| x.came >= 3.0);
            f.weight = if regular { [0.2, 0.2, 0.4, 1.0] } else { [0.4, 0.5, 0.8, 1.0] }[f.answers.min(3)];
            if f.answers == 0 && self.ran(f.th, began, q.until) > 0.1 * whole {
                f.weight = 0.85;
            }
            if q.strict && f.answers < 3 {
                f.weight *= 0.7;
            }
        }
        // The leading client: came most often for most of the time.
        let lead = (0..found.len()).max_by(|x, y| (found[*x].ns * found[*x].weight).total_cmp(&(found[*y].ns * found[*y].weight)));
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
        out.extend(found.iter().map(|f| (f.th, f.ns * f.trust * f.weight / whole)));
        out.retain(|o| o.1 > 0.0);
        self.last_clients = Some((th, q.since, q.until, q.strict, out.clone()));
        out
    }

    /// When did the stretch of work begin that `th` was in at `t`, and who had woken it for that?
    fn busy_since(&self, th: Th, t: Ns) -> (Ns, Option<Th>) {
        let ix = self.ix;
        let runs = &ix.threads[th as usize].runs;
        let mut k = runs.partition_point(|r| ix.runs[*r as usize].a <= t);
        let mut began = t;
        while k > 0 && t - began < 3_000 * MS {
            let r = ix.runs[runs[k - 1] as usize];
            let next = runs.get(k).map_or(ix.end, |r| ix.runs[*r as usize].a);
            if let End::Wait(why) = r.end {
                if r.b <= t {
                    let wake = self.woken(th, r.b, next, r.a);
                    let tw = wake.map_or(next, |w| w.t);
                    // a short breath, a disk request or a question to somebody else belongs to the work
                    let work = tw - r.b < MS || matches!(why, Why::Io | Why::PageIn) || self.finished(&ix.threads[th as usize].ios, r.b, tw, MS / 5).is_some() || self.answered(th, &r, wake);
                    if !work {
                        return if tw > t { (t, None) } else { (tw, wake.map(|w| w.by).filter(|w| *w < SPECIAL)) };
                    }
                }
            }
            began = began.min(r.a);
            k -= 1;
        }
        (began, None)
    }

    /// Did the wake-up after run `r` come from a program that `th` had turned to during that run?
    fn answered(&self, th: Th, r: &Run, wake: Option<Wake>) -> bool {
        let ix = self.ix;
        let Some(by) = wake.map(|w| w.by).filter(|w| *w < SPECIAL) else { return false };
        let (p, w) = (ix.prog(by), &ix.threads[th as usize].wakes);
        let k = w.partition_point(|w| ix.wakes[*w as usize].t < r.a);
        // the last one it turned to: whoever it answered before that was a client
        let last = w[k..].iter().map(|w| ix.wakes[*w as usize]).take_while(|x| x.t <= r.b).last();
        last.is_some_and(|x| ix.prog(x.target) == p && r.b - x.t < MS / 5) && ix.prog(th) != p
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
        let mut last: Map<Prog, Ns> = Map::default();
        for w in all.iter().rev().take(200_000).rev() {
            let x = ix.wakes[*w as usize];
            let into = ix.prog(x.target) == p;
            let other = ix.prog(if into { x.by } else { x.target });
            let met = last.insert(other, x.t);
            // is this an answer? then the one who speaks was itself started by the other, or never stopped since they last spoke
            let started = self.started_by(x.by, x.t.saturating_sub(1)).filter(|s| s.by < SPECIAL || met.map_or(true, |m| s.t > m));
            let answer = match started {
                Some(s) if s.by < SPECIAL => ix.prog(s.by) == ix.prog(x.target) || met.is_some_and(|m| s.t <= m) || ix.prog(s.by) == ix.prog(x.by),
                Some(_) => false,
                None => met.is_some(),
            };
            if !answer {
                let e = r.with.entry(other).or_default();
                if into {
                    e.came += 1.0;
                    r.came += 1.0;
                } else {
                    e.went += 1.0;
                    r.went += 1.0;
                }
            }
        }
        r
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
    fn speed(&mut self, dev: u32) -> Speed {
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
        let middle = |v: &mut Vec<f64>, other: f64| {
            v.sort_by(f64::total_cmp);
            if v.len() < 5 { other } else { v[v.len() / 2] }
        };
        let s = Speed { seek: middle(&mut small, 4e6).clamp(0.2e6, 15e6), per_byte: middle(&mut large, 10.0).clamp(2.5, 200.0) };
        self.speeds.insert(dev, s);
        s
    }

    /// Everybody's demand on the disk while `io` was under way, in ns of disk time.
    fn demand(&mut self, io: &Io, since: Ns, tw: Ns) -> Vec<User> {
        let ix = self.ix;
        let s = self.speed(io.dev);
        let mut users = vec![];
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
                let (who, hand) = self.asker_of(&x);
                add(&mut users, who, hand, cost, x.paging);
            }
        }
        users
    }

    /// Who wanted this request? Kernel workers write what programs left behind.
    fn asker_of(&mut self, x: &Io) -> (Actor, Th) {
        let (who, hand) = self.behind(x.th, x.a, 0);
        if who != Actor::System {
            return (who, hand);
        }
        let Some(f) = x.file else { return (who, hand) };
        let other = self.ix.devs.get(&x.dev).and_then(|d| {
            d.ios.iter().rev().map(|i| self.ix.ios[*i as usize]).take(20_000).find(|o| o.file == Some(f) && self.ix.sort(o.th) == Sort::User)
        });
        other.map_or((who, hand), |o| (self.actor(o.th), o.th))
    }

    #[allow(clippy::too_many_arguments)]
    fn disk(&mut self, th: Th, io: u32, g0: Ns, tw: Ns, a: Ns, b: Ns, at: usize, q: Quest) {
        let ix = self.ix;
        let io = ix.ios[io as usize];
        let since = io.a.min(g0).max(g0.saturating_sub(2_000 * MS));
        let took = len(since, tw);
        let users = self.demand(&io, since, tw);
        let own = Actor::Prog(ix.prog(th));
        let total: f64 = users.iter().map(|u| u.ns).sum();
        let span = len(a, b);
        if total <= 0.0 {
            return self.lost_track(at, span);
        }
        // far slower than all the open requests together can explain: the disk itself
        let explained = if took > 3.0 * total + 2e6 { total / took } else { 1.0 };
        for u in users {
            let ns = span * explained * u.ns / total;
            if u.who == own || u.who == Actor::Prog(self.me) || u.hand == th {
                self.own(th, a, b, ns, How::OwnWait, at, q);
            } else if u.flag {
                let n = self.step(at, Actor::Memory, How::AteMemory);
                self.charge(n, u.hand, ns);
            } else {
                let n = self.step(at, u.who, How::FloodedDisk);
                self.charge_servant(n, u.hand, ns, u.ns > 0.2 * total, since, tw);
            }
        }
        if explained < 1.0 {
            let n = self.step(at, Actor::Disk(io.dev), How::SlowAnswer);
            self.charge(n, NOBODY, span * (1.0 - explained));
        }
    }

    // ---- memory ------------------------------------------------------------------------------

    #[allow(clippy::too_many_arguments)]
    fn paging(&mut self, th: Th, file: Option<Str>, g0: Ns, tw: Ns, a: Ns, b: Ns, at: usize, q: Quest) {
        let ix = self.ix;
        // the page came late because somebody else (who is not short of memory) keeps the disk busy
        if let Some(io) = self.finished(&ix.threads[th as usize].ios, g0, tw, 2 * MS) {
            let x = ix.ios[io as usize];
            let users = self.demand(&x, x.a.min(g0), tw);
            let me = self.actor(th);
            let others: f64 = users.iter().filter(|u| !u.flag && u.who != me).map(|u| u.ns).sum();
            let pages: f64 = users.iter().filter(|u| u.flag).map(|u| u.ns).sum();
            if others > 0.5 * len(g0, tw) && others > 3.0 * pages {
                return self.disk(th, io, g0, tw, a, b, at, q);
            }
        }
        if self.reads_a_mapped_file(ix.prog(th), file) {
            return self.own(th, a, b, len(a, b), How::OwnWait, at, q);
        }
        let n = self.step(at, Actor::Memory, How::AteMemory);
        self.charge(n, NOBODY, len(a, b));
    }

    /// Program code and swap space come back because they were thrown out. A data file that only
    /// this program touches is simply being read.
    fn reads_a_mapped_file(&self, p: Prog, file: Option<Str>) -> bool {
        let Some(f) = file.map(|f| self.ix.text(f).to_lowercase()).filter(|f| !f.is_empty()) else { return false };
        if is_swap(&f) || [".dll", ".exe", ".sys", ".so", ".mui", ".node", ".dylib"].iter().any(|e| f.ends_with(e)) || f.contains(".so.") {
            return false;
        }
        let mine: usize = self.ix.programs[p as usize].threads.iter().map(|t| self.ix.threads[*t as usize].faults.len()).sum();
        mine * 10 >= self.ix.faults * 8
    }

    // ---- woken by an interrupt -------------------------------------------------------------------

    /// Long driver routines that ran back to back until the moment `tw`; returns where they began.
    fn held_by_drivers(&mut self, tw: Ns, a: Ns, b: Ns, at: usize) -> Ns {
        let r = &self.ix.routines;
        let mut k = r.partition_point(|r| r.1 < tw);
        // the routine that did the waking ends a little later
        while k < r.len() && r[k].0 <= tw && r[k].1 <= tw + 200 * MS {
            k += 1;
        }
        let mut edge = tw;
        let mut parts = vec![];
        for (x, y, m) in r[..k].iter().rev().take(2000).filter(|r| r.1 - r.0 >= MS) {
            if *x < edge && y.saturating_add(MS / 5) >= edge {
                parts.push((*x, edge, *m));
                edge = *x;
            } else if y + 50 * MS < edge {
                break;
            }
        }
        for (x, y, m) in parts {
            let n = self.step(at, self.routine(m), How::DriverHeldCpu);
            self.charge(n, NOBODY, len(x.max(a), y.min(b)));
        }
        edge
    }

    /// An interrupt ended a wait that was not a plain sleep: a time limit, or news from outside?
    /// Also says whether that is shown by the recording or only our best guess.
    fn outside(&self, by: Th, tw: Ns) -> (Outside, bool) {
        if by == TIMER {
            return (Outside::Timer, true);
        }
        if by == NOBODY {
            return (Outside::Unclear, false);
        }
        if (SPECIAL..TIMER).contains(&by) {
            let m = by - SPECIAL;
            return match kind_of(self.ix.text(m)) {
                Module::Net => (Outside::Net, true),
                Module::Clock => (Outside::Timer, false),
                Module::Disk => (Outside::Unclear, false),
                Module::Other => (Outside::Device(m), false),
            };
        }
        // not said, but perhaps we know which routine was running at that moment
        let r = &self.ix.routines;
        let k = r.partition_point(|r| r.1 < tw.saturating_sub(MS / 50));
        let mut clock = false;
        for x in r[k..].iter().take(200).take_while(|x| x.1 <= tw + 20 * MS).filter(|x| x.0 <= tw + MS / 50) {
            match kind_of(self.ix.text(x.2)) {
                Module::Net => return (Outside::Net, true),
                Module::Clock => clock = true,
                _ => {}
            }
        }
        if clock {
            (Outside::Timer, true)
        } else if self.ix.marks_every_sleep() {
            // it would have been called a sleep
            (Outside::Net, true)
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
const DISK: [&str; 13] = ["stor", "nvme", "ahci", "disk", "classpnp", "partmgr", "volmgr", "volsnap", "ntfs", "scsi", "block", "ataport", "virtio_blk"];

/// What a driver is for, as far as its file name tells.
fn kind_of(module: &str) -> Module {
    let m = module.to_lowercase();
    if DISK.iter().any(|n| m.contains(n)) {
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
    flag: bool,
}

fn add(users: &mut Vec<User>, who: Actor, hand: Th, ns: f64, flag: bool) {
    match users.iter_mut().find(|u| u.who == who && u.flag == flag) {
        Some(u) => {
            u.ns += ns;
            if ns > u.most {
                (u.hand, u.most) = (hand, ns);
            }
        }
        None => users.push(User { who, hand, most: ns, ns, flag }),
    }
}
