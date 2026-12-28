//! Who is right? No Windows in here, so that the rules can be tested anywhere.
//! Two independent lists are laid side by side: the silences our own watcher saw, and what the program said.
use crate::json::Json;
use crate::logic::{Limits, Notes};
use lagcam_core::model::{Culprit, How, Link, Sure, Verdict};
use lagcam_face::{note_for, words, Hiccup, Lang};

/// A person feels a window that does not answer from here on.
pub const FREEZE_MS: f64 = 200.0;

/// A freeze we planted, and who may be named for it. Small letters; `itself`, `network`, `memory`, `disk` are kinds.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Truth {
    pub kind: String,
    /// Its number in the day.
    pub index: usize,
    pub right: Vec<String>,
    /// Programs that only pass the delay on. Naming them is wrong; listed to be recognised.
    pub through: Vec<String>,
}

/// What an independent look at the frozen thread says (sampler and Windows' own wait chains, not our program).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Evidence {
    /// Shares of the silence, 0 to 1: the frozen thread ran, wanted to run, waited.
    pub ran: f64,
    pub ready: f64,
    pub waited: f64,
    /// The programs that used the processors meanwhile, in milliseconds, busiest first.
    pub busy: Vec<(String, f64)>,
    /// Program at the end of Windows' own wait chain, the frozen program itself included.
    pub blocker: Option<String>,
    /// Free memory as a share of all, and promised memory as a share of the limit, at the worst moment.
    pub memory: Option<(f64, f64)>,
    /// Processor time of the frozen program, all its threads, as a share of the silence. Programs of the same name together: a
    /// folder window may wait for the other explorer.exe.
    pub own: f64,
    /// The same for this one program alone, counted by the processor.
    pub program: f64,
    /// Share of the looks that found the thread waiting inside Windows for a file or a disk, not for another program.
    pub io: f64,
    /// How much of all processors was in use, 0 to 1.
    pub full: Option<f64>,
    /// `ran` and `own` were counted by the processor itself for exactly this silence, not by looking now and then.
    pub exact: bool,
    /// Who really moved data to and from the disk, by Windows' own counters: share of the bytes, share of the requests, most first.
    pub disk: Vec<(String, f64, f64)>,
    /// All programs together: MB and requests per second.
    pub disk_rate: (f64, f64),
    pub text: String,
}
impl Evidence {
    /// The processor's own count for this silence: the frozen thread, and all threads of its program, in processors.
    pub fn count(&mut self, thread: f64, program: f64) {
        let thread = thread.clamp(0.0, 1.0);
        let both = self.ready + self.waited;
        if both > 0.0 {
            (self.ready, self.waited) = ((1.0 - thread) * self.ready / both, (1.0 - thread) * self.waited / both);
        }
        (self.ran, self.program, self.own, self.exact) = (thread, program, program.max(self.own), true);
        self.text = format!("counted: it ran {:.0}%, its program {:.0}% of the silence; {}", thread * 100.0, program * 100.0, self.text);
    }
}

#[derive(Clone, Debug, Default)]
pub struct Silence {
    pub pid: i64,
    pub name: String,
    /// Milliseconds since the start of the day.
    pub from: f64,
    pub to: f64,
    pub doing: String,
    /// Somebody used mouse or keyboard not long ago.
    pub present: bool,
    /// The program had been started less than 10 s before.
    pub starting: bool,
    /// Our program was paused, killed or not yet started.
    pub unwatched: bool,
    /// Something was planted at that moment, but the watcher cannot say whether it hit this freeze.
    pub unjudged: bool,
    pub truth: Option<Truth>,
    pub evidence: Evidence,
}
impl Silence {
    pub fn ms(&self) -> f64 {
        self.to - self.from
    }
}

/// One verdict of our program.
#[derive(Clone, Debug)]
pub struct Said {
    pub pid: i64,
    pub desktop: bool,
    pub from: f64,
    pub to: f64,
    pub after_ms: f64,
    pub by: String,
    /// The program was just being opened: no note for that.
    pub starting: bool,
    /// What our program itself says about its doubt.
    pub why: String,
    /// What the time went into, as our program noted it.
    pub cost: String,
    /// Memory was short: the recording waited so long before it was saved, on purpose.
    pub held_ms: f64,
    /// Neither a chain nor shares: nothing was recorded or saved.
    pub empty: bool,
    pub hiccup: Hiccup,
}
impl Said {
    /// Small letters: a file name, or the kind of culprit.
    pub fn who(&self) -> String {
        match &self.hiccup.verdict.culprit {
            Culprit::Program { name, .. } => name.to_lowercase(),
            Culprit::Itself => "itself".into(),
            Culprit::AddOn { module } => format!("add-on {}", module.to_lowercase()),
            Culprit::Driver { module } => format!("driver {}", module.to_lowercase()),
            Culprit::SlowDisk { .. } => "disk".into(),
            Culprit::Memory { biggest: Some(b) } if !b.is_empty() => format!("memory {}", b.to_lowercase()),
            Culprit::Memory { .. } => "memory".into(),
            Culprit::Network => "network".into(),
            Culprit::System => "system".into(),
            Culprit::Unknown => "unknown".into(),
        }
    }
    /// For the diary: why there is doubt, in its own words.
    pub fn doubt(&self) -> String {
        match (self.empty, self.why.is_empty()) {
            (true, _) => format!("; EMPTY: {}", self.why),
            (_, true) => String::new(),
            _ => format!("; doubt: {}", self.why.chars().take(200).collect::<String>()),
        }
    }
    pub fn quiet(&self) -> bool {
        words::sure(&self.hiccup) == Sure::Unsure
    }
    pub fn chain(&self) -> String {
        self.hiccup.verdict.chain.iter().map(|l| format!("{} <- {} ({:?} {:.0})", l.who, l.on, l.how, l.took as f64 / 1e6)).collect::<Vec<_>>().join("; ")
    }
    pub fn shares(&self) -> String {
        let one = |c: &Culprit| match c {
            Culprit::Program { name, .. } => name.clone(),
            c => format!("{c:?}").to_lowercase(),
        };
        self.hiccup.verdict.shares.iter().take(4).map(|(c, t)| format!("{} {:.0}", one(c), *t as f64 / 1e6)).collect::<Vec<_>>().join(", ")
    }
}

fn how(s: &str) -> How {
    use How::*;
    [TookProcessor, FloodedDisk, HeldLock, KeptHelperBusy, SlowAnswer, AteMemory, DriverHeldCpu, OwnWork, OwnWait].into_iter().find(|h| format!("{h:?}") == s).unwrap_or(Unknown)
}
fn culprit(kind: &str, name: &str, pid: i64) -> Culprit {
    match kind {
        "program" => Culprit::Program { name: name.into(), pid: pid as u32 },
        "itself" => Culprit::Itself,
        "add_on" => Culprit::AddOn { module: name.into() },
        "driver" => Culprit::Driver { module: name.into() },
        "slow_disk" => Culprit::SlowDisk { dev: 0 },
        "memory" => Culprit::Memory { biggest: (!name.is_empty()).then(|| name.into()) },
        "network" => Culprit::Network,
        "system" => Culprit::System,
        _ => Culprit::Unknown,
    }
}

/// Reads one `"t":"stall"` line of the program's log. `clock` turns its counter into milliseconds of the day.
pub fn said(j: &Json, clock: impl Fn(i64) -> f64) -> Said {
    let ns = |x: &Json, k: &str| (x.get(k).num() * 1e6) as u64;
    let verdict = Verdict {
        culprit: culprit(j.get("culprit").str(), j.get("name").str(), j.get("pid").int()),
        how: how(j.get("how").str()),
        sure: match j.get("sure").str() {
            "Certain" => Sure::Certain,
            "Likely" => Sure::Likely,
            _ => Sure::Unsure,
        },
        chain: j.get("chain").arr().iter().map(|l| Link { who: l.get("who").str().into(), on: l.get("on").str().into(), how: how(l.get("how").str()), took: ns(l, "took_ms") }).collect(),
        shares: j.get("shares").arr().iter().map(|s| (culprit(s.get("kind").str(), s.get("name").str(), 0), ns(s, "ms"))).collect(),
        took: ns(j, "took_ms"),
    };
    let to = clock(j.get("to_qpc").int());
    Said {
        pid: j.get("victim").get("pid").int(),
        desktop: j.get("desktop").bool(),
        from: clock(j.get("from_qpc").int()),
        to,
        after_ms: j.get("verdict_after_ms").num(),
        by: j.get("by").str().into(),
        starting: j.get("starting").bool(),
        why: match j.get("why") {
            Json::Arr(a) => a.iter().map(Json::str).collect::<Vec<_>>().join("; "),
            w => w.str().into(),
        },
        held_ms: j.get("held_ms").num(),
        cost: {
            let n = |k: &str| j.get(k).num();
            let steps: Vec<String> = j.get("steps_ms").arr().iter().map(|s| format!("{:.0}", s.num())).collect();
            format!("look {:.0} ms after it, saving {:.0}, helper {:.0} (processor {:.0}, steps {}), file {:.0} MB", n("look_after_ms"), n("saved_ms"), n("helper_ms"), n("helper_cpu_ms"), steps.join(" "), n("file_bytes") / 1048576.0)
        },
        empty: j.get("shares").arr().is_empty() && j.get("chain").arr().is_empty(),
        hiccup: Hiccup { at: (to / 1000.0) as i64, victim: if j.get("desktop").bool() { String::new() } else { j.get("victim").get("name").str().into() }, verdict, complete: j.get("complete").bool(), unrecorded: lagcam_face::Unrecorded::from_log(j.get("why").str()) },
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Mark {
    Right,
    Unsure,
    /// Nobody was named although the freeze was felt.
    Missed,
    /// Seen, but our program had looked often enough and left the computer alone, as it does for every user.
    Rested,
    /// The right trouble, but without the program behind it ("too little memory").
    Half,
    /// Another kind of cause than the true one, but no program accused.
    WrongKind,
    /// A program that had nothing to do with it, or only passed it on. The worst that can happen.
    Innocent,
    /// Natural freeze: the independent evidence says the same.
    Agrees,
    /// Natural freeze: the evidence says something else, or says nothing.
    Unexplained,
    /// Natural freeze: what was said cannot be true, whatever else happened.
    Refuted,
}

fn is_one_of(who: &str, list: &[String], victim: &str) -> bool {
    list.iter().any(|x| x == who || x == "itself" && who == victim || who == "itself" && x == victim || who.strip_prefix("memory ").is_some_and(|m| m == x))
}
fn names_a_program(who: &str) -> bool {
    who == "itself" || who.ends_with(".exe") || who.starts_with("memory ") || !matches!(who, "network" | "memory" | "disk" | "system" | "unknown") && !who.starts_with("driver ")
}

/// One verdict about a planted freeze.
pub fn mark(t: &Truth, s: &Said, victim: &str) -> Mark {
    let who = s.who();
    if s.quiet() {
        Mark::Unsure
    } else if is_one_of(&who, &t.right, victim) {
        Mark::Right
    } else if is_one_of(&who, &t.through, victim) {
        Mark::Innocent
    } else if t.right.iter().any(|r| r == &format!("+{who}")) {
        Mark::Half
    } else if names_a_program(&who) {
        Mark::Innocent
    } else {
        Mark::WrongKind
    }
}

/// What the evidence alone says about a natural freeze. Empty = it cannot say.
pub fn guess(e: &Evidence, victim: &str) -> Vec<String> {
    let total: f64 = e.busy.iter().map(|b| b.1).sum();
    // Counted exactly, more than half of the silence is the largest part. Looks now and then have to show more.
    if e.ran >= if e.exact { 0.5 } else { 0.7 } {
        return vec!["itself".into()];
    }
    if e.ready >= 0.6 {
        // The one that had the processors; two similar ones are no answer.
        return match e.busy.iter().find(|b| b.0 != victim) {
            Some(b) if b.1 >= 0.6 * total => vec![b.0.clone()],
            _ => vec![],
        };
    }
    let others_hold_it = e.blocker.as_ref().is_some_and(|b| b != victim);
    if e.io >= 0.6 && e.waited >= 0.6 && !others_hold_it && !e.disk.is_empty() {
        // It waited for a file. Who moved most of the data meanwhile?
        let other = |f: fn(&(String, f64, f64)) -> f64| e.disk.iter().filter(|d| d.0 != victim).map(f).sum::<f64>();
        return match e.disk.iter().find(|d| d.0 != victim && d.1.max(d.2) >= 0.6) {
            _ if e.disk_rate.0 < 10.0 && e.disk_rate.1 < 200.0 => vec!["disk".into(), "itself".into()],
            Some(d) => vec![d.0.clone()],
            None if other(|d| d.1) < 0.3 && other(|d| d.2) < 0.3 => vec!["disk".into(), "itself".into()],
            None => vec![],
        };
    }
    // The window waited for the other threads of its own program, and they computed.
    if e.exact && e.program >= 0.6 && e.ready < 0.2 && e.io < 0.2 && !others_hold_it {
        return vec!["itself".into()];
    }
    match &e.blocker {
        Some(b) if e.waited >= 0.6 => vec![if b == victim { "itself".into() } else { b.clone() }],
        _ => vec![],
    }
}

/// What the rules of 2026-12-28 changed about a natural freeze, so that nobody has to take our word for a better number.
/// The rules before: "itself" from 70% of the silence, no disk counters, no counting of the program's other threads.
pub fn changed(e: &Evidence, s: &Said, victim: &str) -> Option<&'static str> {
    let before = natural(&Evidence { exact: false, disk: vec![], ..e.clone() }, s, victim);
    match (before, natural(e, s, victim)) {
        (Mark::Unexplained, Mark::Agrees) if e.ran >= 0.5 => Some("half: it computed 50 to 70% of the silence"),
        (Mark::Unexplained, Mark::Agrees) if e.io >= 0.6 => Some("disk: by the disk counters"),
        (Mark::Unexplained, Mark::Agrees) => Some("threads: the other threads of the same program computed"),
        (Mark::Agrees, Mark::Unexplained) => Some("lost: it agreed by the rules before"),
        _ => None,
    }
}

/// Did the trouble hit this freeze?
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Hit {
    Yes,
    /// The watcher has proof that it did not: the freeze is somebody else's.
    No,
    /// Neither the one nor the other, or nobody looked. The planted cause stays, but the answer does not count as right or unsure;
    /// one that contradicts the planted cause stays on the list of mistakes.
    Unknown,
}
/// Trouble for whatever is in front (a hog, a crowd, no memory) hits it only if it shows. Taken away only with proof against it.
pub fn shows(kind: &str, e: &Evidence, ms: f64) -> Hit {
    let looked = e.ran + e.ready + e.waited >= 0.5;
    let (yes, no) = match kind {
        "burst" | "hog" | "swarm" => (looked && e.ready + e.ran >= 0.3 && e.ready >= 0.15, looked && e.ready < 0.05),
        "memory" => (e.memory.is_some_and(|m| m.0 < 0.15 || m.1 > 0.9), e.memory.is_some_and(|m| m.0 > 0.25 && m.1 < 0.85)),
        // How long a dead folder holds up a window is up to Windows, and opening the dialog takes time as well.
        "share-gone" => (e.io >= 0.7 && ms >= 1_000.0, looked && e.io < 0.2),
        _ => (true, false),
    };
    match (yes, no) {
        (true, _) => Hit::Yes,
        (_, true) => Hit::No,
        _ => Hit::Unknown,
    }
}

/// Things that can be checked without knowing the cause.
fn refuted(e: &Evidence, s: &Said) -> bool {
    let v = &s.hiccup.verdict;
    if e.ran + e.ready + e.waited < 0.5 {
        return false; // nobody looked
    }
    match (&v.culprit, v.how) {
        // "Memory was short", with a quarter of it free and nothing promised beyond reason.
        (Culprit::Memory { .. }, _) => e.memory.is_some_and(|m| m.0 > 0.25 && m.1 < 0.85),
        // "It was busy itself", and it hardly ran.
        (Culprit::Itself, How::OwnWork) => e.ran + e.ready < 0.15 && e.own < 0.12,
        // "Somebody hogged the processor", and it did not even want to run, and there was room on the processors. Without the
        // last part nothing is refuted: it may have waited for a helper that stood in the queue.
        (_, How::TookProcessor) => e.ready < 0.1 && e.full.is_some_and(|f| f < 0.4),
        _ => false,
    }
}

pub fn natural(e: &Evidence, s: &Said, victim: &str) -> Mark {
    if s.quiet() {
        return Mark::Unsure;
    }
    if refuted(e, s) {
        return Mark::Refuted;
    }
    let g = guess(e, victim);
    if !g.is_empty() && is_one_of(&s.who(), &g, victim) { Mark::Agrees } else { Mark::Unexplained }
}

/// Verdicts about this silence: the same time, and the same program or everybody.
pub fn about<'a>(x: &Silence, all: &'a [Said]) -> Vec<(usize, &'a Said)> {
    // They must share a good part of the shorter one: an answer about the freeze before may just touch this one.
    let same = |s: &Said| s.to.min(x.to) - s.from.max(x.from) + 20.0 >= 0.3 * (s.to - s.from).min(x.ms());
    all.iter().enumerate().filter(|(_, s)| same(s) && (s.pid == x.pid || s.desktop)).collect()
}

/// How much of a silence the answers talk about, 0 to 1. Whoever waited 11 s and reads "2.7 seconds" does not believe the rest.
pub fn told(x: &Silence, all: &[Said]) -> f64 {
    let mut parts: Vec<(f64, f64)> = about(x, all).iter().map(|(_, s)| (s.from.max(x.from), s.to.min(x.to))).filter(|p| p.1 > p.0).collect();
    parts.sort_by(|a, b| a.0.total_cmp(&b.0));
    let (mut sum, mut until) = (0.0, x.from);
    for (a, b) in parts {
        sum += (b - a.max(until)).max(0.0);
        until = until.max(b);
    }
    sum / x.ms().max(1.0)
}

/// The reasons in the log for not looking that are our program's own restraint.
pub fn restraint(why: &str) -> bool {
    why.starts_with("seen, not looked into: ") || why == "the computer just woke up"
}

/// The verdict that counts: every one would be told, so a bad one counts even beside a good one.
pub fn worst(x: &Silence, all: &[Said]) -> (Mark, Option<usize>) {
    let one = |s: &Said| match &x.truth {
        Some(t) => mark(t, s, &x.name),
        None => natural(&x.evidence, s, &x.name),
    };
    about(x, all).into_iter().map(|(i, s)| (one(s), Some(i))).max_by_key(|(m, _)| match m {
        Mark::Innocent => 9,
        Mark::WrongKind | Mark::Refuted => 8,
        Mark::Unexplained => 7,
        Mark::Half => 6,
        Mark::Right | Mark::Agrees => 5,
        _ => 1,
    }).unwrap_or((Mark::Missed, None))
}

/// Which verdicts would have become notes on a whole day, by the program's own rules. A day of `minutes` stands for
/// `hours`: only the counting of looks per hour is stretched, the freezes keep their length.
pub fn notes(all: &[Said], minutes: f64, hours: f64) -> Vec<bool> {
    let stretch = hours * 60.0 / minutes.max(1.0);
    let (mut limits, mut notes) = (Limits::default(), Notes::default());
    let mut shown = vec![false; all.len()];
    let mut order: Vec<usize> = (0..all.len()).collect();
    order.sort_by(|a, b| (all[*a].to + all[*a].after_ms).total_cmp(&(all[*b].to + all[*b].after_ms)));
    for i in order {
        let s = &all[i];
        if !s.starting && limits.allow((s.to * stretch) as u64 + 100_000, (s.to - s.from) as u64, 2_000, 0).is_ok() {
            shown[i] = notes.allow(1, &words::mute_key(&s.hiccup), &s.hiccup.verdict);
        }
    }
    shown
}

/// The words on the screen.
pub fn words_of(s: &Said, lang: Lang) -> String {
    let n = note_for(&s.hiccup, lang, &[]);
    format!("{} | {}", n.title, n.body).replace('\n', " ")
}

#[cfg(test)]
mod tests {
    use super::*;
    fn line(culprit: &str, name: &str, sure: &str, from: i64, to: i64) -> Said {
        let t = format!(
            r#"{{"t":"stall","victim":{{"name":"Cashbook.exe","pid":7,"tid":8}},"desktop":false,"from_qpc":{from},"to_qpc":{to},"by":"win32k","culprit":"{culprit}","name":"{name}","pid":9,"how":"HeldLock","sure":"{sure}","chain":[{{"who":"Cashbook.exe","on":"{name}","how":"HeldLock","took_ms":600.0}}],"shares":[{{"kind":"{culprit}","name":"{name}","ms":600.0}}],"took_ms":{}.0,"complete":true,"verdict_after_ms":900}}"#,
            to - from
        );
        said(&Json::parse(&t).unwrap(), |q| q as f64)
    }
    fn silence(truth: Option<Truth>) -> Silence {
        Silence { pid: 7, name: "cashbook.exe".into(), from: 1000.0, to: 1600.0, present: true, truth, ..Silence::default() }
    }
    /// The words are those of the program itself, not a copy that can grow old.
    #[test]
    fn our_own_restraint_is_known_by_its_words() {
        use crate::logic::{Limits, No};
        let mut why = std::collections::BTreeSet::new();
        let mut l = Limits::default();
        for i in 0..40u64 {
            for ms in [250, 9_000 + 9_000 * i] {
                if let Err(No::Never(w)) = l.allow(60_000 * i, ms, 5_000, 0) {
                    why.insert(w);
                }
            }
        }
        assert!(!why.is_empty() && why.iter().all(|w| restraint(w)), "{why:?}");
        assert!(!restraint("shorter than 200 ms") && !restraint("not the window in front") && !restraint("never seen"));
    }
    #[test]
    fn an_answer_about_the_freeze_before_is_not_about_this_one() {
        let x = silence(None); // 1000 to 1600
        let n = |a, b| about(&x, &[line("program", "a.exe", "Certain", a, b)]).len();
        assert_eq!([n(100, 1050), n(400, 1000), n(1590, 2500)], [0, 0, 0]);
        assert_eq!([n(100, 1200), n(1000, 1100), n(1300, 9000), n(500, 9000)], [1, 1, 1, 1]);
    }
    #[test]
    fn how_much_of_a_freeze_is_told() {
        let x = silence(None);
        let part = |all: &[(i64, i64)]| (told(&x, &all.iter().map(|a| line("program", "a.exe", "Certain", a.0, a.1)).collect::<Vec<_>>()) * 100.0).round();
        assert_eq!([part(&[]), part(&[(990, 1610)]), part(&[(1000, 1150)]), part(&[(1000, 1300), (1200, 1450)]), part(&[(1450, 1900), (900, 1150)])], [0.0, 100.0, 25.0, 75.0, 50.0]);
    }
    fn planted(right: &str, through: &str) -> Option<Truth> {
        Some(Truth { index: 0, kind: "lock".into(), right: vec![right.into()], through: vec![through.into()] })
    }

    #[test]
    fn every_kind_of_answer_gets_its_mark() {
        let x = silence(planted("syncagent.exe", "helper.exe"));
        let m = |c, n, s| worst(&x, &[line(c, n, s, 990, 1600)]).0;
        assert_eq!(m("program", "SyncAgent.exe", "Certain"), Mark::Right);
        assert_eq!(m("program", "SyncAgent.exe", "Unsure"), Mark::Unsure);
        assert_eq!(m("program", "helper.exe", "Likely"), Mark::Innocent);
        assert_eq!(m("program", "msedge.exe", "Likely"), Mark::Innocent);
        assert_eq!(m("itself", "", "Certain"), Mark::Innocent);
        assert_eq!(m("network", "", "Certain"), Mark::WrongKind);
        assert_eq!(worst(&x, &[]).0, Mark::Missed);
        // Somebody else's freeze and another moment do not count.
        assert_eq!(worst(&x, &[line("program", "syncagent.exe", "Certain", 3000, 3600)]).0, Mark::Missed);
        // A wrong one beside a right one is wrong.
        assert_eq!(worst(&x, &[line("program", "syncagent.exe", "Certain", 990, 1600), line("network", "", "Likely", 990, 1600)]).0, Mark::WrongKind);
        let own = silence(planted("itself", ""));
        assert_eq!(worst(&own, &[line("program", "cashbook.exe", "Certain", 990, 1600)]).0, Mark::Right);
        assert_eq!(worst(&own, &[line("program", "syncagent.exe", "Certain", 990, 1600)]).0, Mark::Innocent);
    }

    #[test]
    fn natural_freezes_need_evidence() {
        let mut x = silence(None);
        let own = [line("itself", "", "Certain", 990, 1600)];
        assert_eq!(worst(&x, &own).0, Mark::Unexplained);
        x.evidence.ran = 0.9;
        assert_eq!(worst(&x, &own).0, Mark::Agrees);
        assert_eq!(worst(&x, &[line("program", "msedge.exe", "Certain", 990, 1600)]).0, Mark::Unexplained);
        x.evidence = Evidence { ready: 0.8, busy: vec![("cashbook.exe".into(), 10.0), ("7z.exe".into(), 900.0), ("a.exe".into(), 300.0)], ..Evidence::default() };
        assert_eq!(worst(&x, &[line("program", "7z.exe", "Certain", 990, 1600)]).0, Mark::Agrees);
        x.evidence.busy[2].1 = 890.0;
        assert_eq!(worst(&x, &[line("program", "7z.exe", "Certain", 990, 1600)]).0, Mark::Unexplained);
    }

    #[test]
    fn notes_follow_the_programs_own_rules() {
        let mut all = vec![line("program", "a.exe", "Certain", 0, 600), line("program", "a.exe", "Certain", 100_000, 100_600), line("program", "b.exe", "Unsure", 200_000, 200_600)];
        all.push(line("program", "b.exe", "Certain", 300_000, 300_300));
        all.push(line("program", "b.exe", "Certain", 400_000, 400_900));
        assert_eq!(notes(&all, 45.0, 8.0), [true, false, false, false, true]);
        assert!(words_of(&all[0], Lang::En).to_lowercase().contains("cashbook"));
    }
    #[test]
    fn what_cannot_be_true_is_refuted() {
        let calm = Evidence { waited: 1.0, memory: Some((0.6, 0.4)), ..Evidence::default() };
        let short = Evidence { memory: Some((0.05, 0.9)), ..calm.clone() };
        let m = line("memory", "", "Certain", 1000, 1600);
        assert_eq!((natural(&calm, &m, "x.exe"), natural(&short, &m, "x.exe")), (Mark::Refuted, Mark::Unexplained));
        assert_eq!(natural(&calm, &line("memory", "", "Unsure", 1000, 1600), "x.exe"), Mark::Unsure);
        assert_eq!(natural(&Evidence::default(), &m, "x.exe"), Mark::Unexplained);
        let mut s = line("itself", "", "Certain", 1000, 1600);
        s.hiccup.verdict.how = How::OwnWork;
        assert_eq!(natural(&calm, &s, "x.exe"), Mark::Refuted);
        // Its other threads worked, and the window waited for them.
        assert_eq!(natural(&Evidence { own: 0.8, ..calm.clone() }, &s, "x.exe"), Mark::Unexplained);
        s.hiccup.verdict.how = How::OwnWait;
        assert_eq!(natural(&calm, &s, "x.exe"), Mark::Unexplained);
        s.hiccup.verdict.how = How::TookProcessor;
        assert_eq!(natural(&Evidence { full: Some(0.2), ..calm.clone() }, &s, "x.exe"), Mark::Refuted);
        assert_eq!(natural(&Evidence { full: Some(0.9), ..calm.clone() }, &s, "x.exe"), Mark::Unexplained); // a helper stood in the queue
        assert_eq!(natural(&calm, &s, "x.exe"), Mark::Unexplained);
        // The network at the end of Windows' own wait chain agrees with "the network".
        let net = Evidence { waited: 1.0, blocker: Some("network".into()), ..Evidence::default() };
        assert_eq!(natural(&net, &line("network", "", "Certain", 1000, 1600), "x.exe"), Mark::Agrees);
    }
    #[test]
    fn counted_time_says_whose_code_computed() {
        let mut e = Evidence { ran: 0.2, ready: 0.4, waited: 0.4, ..Evidence::default() };
        assert!(guess(&e, "x.exe").is_empty());
        e.count(0.6, 0.6);
        assert_eq!(guess(&e, "x.exe"), ["itself"]);
        assert!((e.ready - 0.2).abs() < 1e-9 && (e.waited - 0.2).abs() < 1e-9);
        e.count(0.4, 0.4);
        assert!(guess(&e, "x.exe").is_empty());
        // The other explorer.exe computed: nothing refutes "itself".
        let mut e = Evidence { waited: 1.0, own: 0.9, ..Evidence::default() };
        e.count(0.0, 0.02);
        let mut s = line("itself", "", "Certain", 1000, 1600);
        s.hiccup.verdict.how = How::OwnWork;
        assert_eq!(natural(&e, &s, "x.exe"), Mark::Unexplained);
        e.own = 0.02;
        assert_eq!(natural(&e, &s, "x.exe"), Mark::Refuted);
        // Its other threads computed while the window waited for them; not if another program held it up.
        let mut e = Evidence { waited: 1.0, ..Evidence::default() };
        e.count(0.05, 0.8);
        assert_eq!(guess(&e, "x.exe"), ["itself"]);
        e.blocker = Some("y.exe".into());
        assert_eq!(guess(&e, "x.exe"), ["y.exe"]);
        // Nobody else looked, and it did not run: nothing can be said.
        let mut e = Evidence::default();
        e.count(0.02, 0.02);
        assert!(guess(&e, "x.exe").is_empty());
    }
    #[test]
    fn disk_counters_say_who_moved_the_data() {
        let e = |disk: &[(&str, f64, f64)], rate| Evidence { waited: 1.0, io: 0.9, blocker: Some("x.exe".into()), disk: disk.iter().map(|d| (d.0.into(), d.1, d.2)).collect(), disk_rate: rate, ..Evidence::default() };
        assert_eq!(guess(&e(&[("scan.exe", 0.9, 0.5), ("x.exe", 0.1, 0.5)], (80.0, 900.0)), "x.exe"), ["scan.exe"]);
        assert_eq!(guess(&e(&[("tiny.exe", 0.1, 0.8), ("x.exe", 0.9, 0.2)], (80.0, 900.0)), "x.exe"), ["tiny.exe"]);
        assert_eq!(guess(&e(&[("x.exe", 0.9, 0.9)], (80.0, 900.0)), "x.exe"), ["disk", "itself"]);
        assert_eq!(guess(&e(&[("scan.exe", 1.0, 1.0)], (0.5, 20.0)), "x.exe"), ["disk", "itself"]);
        assert!(guess(&e(&[("a.exe", 0.5, 0.5), ("b.exe", 0.5, 0.5)], (80.0, 900.0)), "x.exe").is_empty());
        // What the new rules changed is said, in both directions.
        let itself = line("itself", "", "Certain", 1000, 1600);
        let scan = line("program", "scan.exe", "Certain", 1000, 1600);
        let flood = e(&[("scan.exe", 0.9, 0.5)], (80.0, 900.0));
        assert!(changed(&flood, &scan, "x.exe").is_some_and(|c| c.starts_with("disk")));
        assert!(changed(&flood, &itself, "x.exe").is_some_and(|c| c.starts_with("lost")));
        let mut half = Evidence { ready: 0.5, waited: 0.5, ..Evidence::default() };
        half.count(0.6, 0.6);
        assert!(changed(&half, &itself, "x.exe").is_some_and(|c| c.starts_with("half")));
        half.count(0.8, 0.8);
        assert_eq!(changed(&half, &itself, "x.exe"), None);
        // Another program holds it: the chain counts, not the disk.
        let held = Evidence { blocker: Some("y.exe".into()), ..e(&[("scan.exe", 1.0, 1.0)], (80.0, 900.0)) };
        assert_eq!(guess(&held, "x.exe"), ["y.exe"]);
    }
    #[test]
    fn a_trouble_for_everybody_must_show() {
        let e = |ready, free| Evidence { ready, waited: 1.0 - ready, memory: Some((free, 0.5)), ..Evidence::default() };
        assert_eq!([shows("hog", &e(0.8, 0.5), 300.0), shows("hog", &e(0.0, 0.5), 300.0), shows("hog", &e(0.1, 0.5), 300.0)], [Hit::Yes, Hit::No, Hit::Unknown]);
        assert_eq!([shows("memory", &e(0.0, 0.05), 300.0), shows("memory", &e(0.0, 0.5), 300.0), shows("memory", &e(0.0, 0.2), 300.0)], [Hit::Yes, Hit::No, Hit::Unknown]);
        // Nobody looked: nothing is taken away.
        for k in ["hog", "swarm", "burst", "memory", "share-gone"] {
            assert_eq!(shows(k, &Evidence::default(), 2_000.0), Hit::Unknown, "{k}");
        }
        assert_eq!(shows("lock", &Evidence::default(), 400.0), Hit::Yes);
    }
}
