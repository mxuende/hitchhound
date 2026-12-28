//! Who froze this program? A recording of kernel events goes in, a name with a chain of reasons comes out.
//! The rules are written down in docs/ENGINE.md.
mod blame;
mod index;
pub mod model;

use blame::{Actor, Blame};
use index::*;
use model::*;
use std::collections::HashMap;
use std::fmt::Write;

/// A wait that began in the stall may be ended a little after it.
const AFTERMATH: Ns = 2_000_000_000;

/// Who froze `stall.victim`? Never says that we did it ourselves: Hitchhound is known by its name here.
pub fn explain(trace: &Trace, stall: &Stall) -> Verdict {
    explain_for(trace, stall, 0)
}

/// The same for whoever knows our process number (0: nobody). A program file can be renamed, a running process cannot.
pub fn explain_for(trace: &Trace, stall: &Stall, us: Pid) -> Verdict {
    explain_with_notes(trace, stall, us).0
}

/// The verdict, and in one line for the log how sure each step was and which rules were in doubt. Nobody has to understand
/// that line but whoever wants to know why the answer was "not sure".
pub fn explain_with_notes(trace: &Trace, stall: &Stall, us: Pid) -> (Verdict, String) {
    let mut notes = String::new();
    (find(trace, stall, us, &mut notes), notes)
}

fn find(trace: &Trace, stall: &Stall, us: Pid, notes: &mut String) -> Verdict {
    let took = stall.to.saturating_sub(stall.from);
    let nobody = Verdict { culprit: Culprit::Unknown, how: How::Unknown, sure: Sure::Unsure, chain: vec![], shares: vec![], took };
    if took == 0 || trace.events.is_empty() {
        return nobody;
    }
    let sorted;
    let trace = if trace.events.windows(2).all(|w| w[0].t <= w[1].t) {
        trace
    } else {
        let mut t = trace.clone();
        t.events.sort_by_key(|e| e.t);
        sorted = t;
        &sorted
    };
    let ix = Index::new(trace, stall.to.saturating_add(AFTERMATH));
    let Some(victim) = ix.by_tid.get(&stall.victim).copied().filter(|_| stall.victim != 0) else { return nobody };
    let ours = |p: Prog| {
        let p = &ix.programs[p as usize];
        is_ours(&p.name) || us != 0 && p.threads.iter().any(|t| ix.threads[*t as usize].pid == us)
    };
    let b = Blame::new(&ix, victim, stall.from, stall.to, (0..ix.programs.len() as Prog).filter(|p| ours(*p)).collect());
    let v = judge(&ix, &b, victim, nobody.clone(), stall, notes);
    let v = with_biggest(v, trace, us);
    let named = match &v.culprit {
        Culprit::Itself => ours(ix.prog(victim)),
        Culprit::Program { name, .. } => ix.programs.iter().enumerate().any(|(i, p)| p.name == *name && ours(i as Prog)),
        _ => false,
    };
    // Nobody ever waits for us: we ask, we never answer. A chain that leads through us has lost its way there.
    let through = v.chain.iter().any(|l| matches!(l.how, How::SlowAnswer | How::HeldLock) && ix.programs.iter().enumerate().any(|(i, p)| p.name == l.on && ours(i as Prog)));
    if named || through { Verdict { shares: v.shares, ..nobody } } else { v }
}

/// `hitchhound.exe`, `lagcam.exe`, `lagcam-linux`, `Hitchhound (1).exe`, but not `lagcamera.exe`.
fn is_ours(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    ["hitchhound", "lagcam"].iter().any(|n| name.strip_prefix(n).is_some_and(|rest| !rest.starts_with(|c: char| c.is_alphanumeric())))
}

/// Memory was short: who took most of it lately? Only if one program clearly did, all its processes together: more than half
/// of all growth, and at least a tenth of what all programs use and of what the computer has. One that has always been large is not
/// the reason, and a virus scanner that took 250 MB of 16 GB is none either.
fn biggest(trace: &Trace, us: Pid) -> Option<String> {
    if trace.memory.iter().all(|m| m.before.is_none()) {
        return None; // nobody took a note before
    }
    let mut all: HashMap<String, (&str, u64, u64, bool)> = HashMap::new();
    for m in &trace.memory {
        // a process without a note was not there yet
        let e = all.entry(m.name.to_lowercase()).or_insert((&m.name, 0, 0, false));
        (e.1, e.2) = (e.1.saturating_add(m.now), e.2.saturating_add(m.before.unwrap_or(0)));
        e.3 |= is_ours(&m.name) || us != 0 && m.pid == us;
    }
    let grew = |e: &(&str, u64, u64, bool)| u128::from(e.1.saturating_sub(e.2));
    let growth: u128 = all.values().map(grew).sum();
    let used: u128 = all.values().map(|e| u128::from(e.1)).sum();
    let has = trace.free.map_or(0, |f| u128::from(f.1));
    all.values().find(|e| !e.3 && 10 * grew(e) >= has && !e.0.is_empty() && 2 * grew(e) > growth && 10 * grew(e) >= used && used > 0).map(|e| e.0.to_string())
}

fn with_biggest(mut v: Verdict, trace: &Trace, us: Pid) -> Verdict {
    let short = |c: &Culprit| matches!(c, Culprit::Memory { .. });
    if short(&v.culprit) || v.shares.iter().any(|s| short(&s.0)) {
        let biggest = biggest(trace, us);
        for c in v.shares.iter_mut().map(|s| &mut s.0).chain([&mut v.culprit]).filter(|c| short(c)) {
            *c = Culprit::Memory { biggest: biggest.clone() };
        }
    }
    v
}

fn culprit(ix: &Index, b: &Blame, who: Actor, me: Prog) -> Culprit {
    match who {
        Actor::Prog(p) if p == me => Culprit::Itself,
        Actor::Prog(p) => {
            // the process that did most of it stands for the program
            let mut by: HashMap<Pid, f64> = HashMap::new();
            for (th, ns) in b.hands.get(&who).into_iter().flatten() {
                *by.entry(ix.threads[*th as usize].pid).or_default() += ns;
            }
            let pid = by.into_iter().max_by(|x, y| x.1.total_cmp(&y.1).then(y.0.cmp(&x.0))).map_or(0, |x| x.0);
            Culprit::Program { name: ix.programs[p as usize].name.clone(), pid }
        }
        Actor::Driver(m) => Culprit::Driver { module: ix.text(m).into() },
        Actor::AddOn(m) => Culprit::AddOn { module: ix.text(m).into() },
        Actor::Disk(dev) => Culprit::SlowDisk { dev },
        Actor::Memory => Culprit::Memory { biggest: None },
        Actor::Network => Culprit::Network,
        Actor::System => Culprit::System,
        Actor::Nobody => Culprit::Unknown,
    }
}

fn label(ix: &Index, who: Actor) -> String {
    match who {
        Actor::Prog(p) if !ix.programs[p as usize].name.is_empty() => ix.programs[p as usize].name.clone(),
        Actor::Driver(m) => ix.text(m).into(),
        Actor::AddOn(m) => ix.text(m).rsplit(['\\', '/']).next().unwrap_or("").into(),
        Actor::Disk(_) => "disk".into(),
        Actor::Memory => "memory".into(),
        Actor::Network => "network".into(),
        Actor::System => "system".into(),
        Actor::Prog(_) | Actor::Nobody => "unknown".into(),
    }
}

fn judge(ix: &Index, b: &Blame, victim: Th, nobody: Verdict, stall: &Stall, notes: &mut String) -> Verdict {
    let took = nobody.took as f64;
    let me = ix.prog(victim);
    let mut shares: Vec<(Actor, f64)> = vec![];
    for s in b.steps.iter().filter(|s| s.own > 0.0) {
        match shares.iter_mut().find(|x| x.0 == s.who) {
            Some(x) => x.1 += s.own,
            None => shares.push((s.who, s.own)),
        }
    }
    shares.sort_by(|x, y| y.1.total_cmp(&x.1));
    // crumbs explain nothing and only confuse
    let mut left = nobody.took;
    let mut listed = vec![];
    for s in shares.iter().filter(|s| s.1 >= 0.005 * took) {
        let ns = (s.1 as Ns).min(left);
        left -= ns;
        listed.push((culprit(ix, b, s.0, me), ns));
    }
    let known: Vec<_> = shares.iter().filter(|s| s.0 != Actor::Nobody).collect();
    let Some(&&(who, first)) = known.first() else { return Verdict { shares: listed, ..nobody } };
    // a program and the short jobs it starts one after the other are one party; the one that did most stands for all
    let party = |x: Actor| x == who || matches!((x, who), (Actor::Prog(a), Actor::Prog(c)) if a != me && c != me && b.same_family(a, c));
    let first = known.iter().filter(|s| party(s.0)).map(|s| s.1).sum::<f64>().max(first);
    let second = known.iter().filter(|s| !party(s.0)).map(|s| s.1).fold(0.0, f64::max);
    let unknown = took - known.iter().map(|s| s.1).sum::<f64>();

    // the heaviest path to the culprit is the story we tell
    let mut through: Vec<f64> = b.steps.iter().map(|s| s.own).collect();
    for i in (1..b.steps.len()).rev() {
        through[b.steps[i].up] += through[i];
    }
    let best = (0..b.steps.len()).filter(|i| b.steps[*i].who == who).max_by(|x, y| b.steps[*x].own.total_cmp(&b.steps[*y].own)).unwrap_or(0);
    let mut chain = vec![];
    let mut i = best;
    while i != 0 {
        let s = &b.steps[i];
        chain.push(Link { who: label(ix, b.steps[s.up].who), on: label(ix, s.who), how: s.how, took: through[i].min(took) as Ns });
        i = s.up;
    }
    chain.reverse();
    // "waited for its own thread" and "that thread was its own" is one step
    if chain.len() > 1 && chain.last().is_some_and(|l| l.who == l.on) {
        let how = chain.pop().map_or(How::Unknown, |l| l.how);
        if let Some(l) = chain.last_mut() {
            l.how = how;
        }
    }

    // To name somebody it takes a clear lead AND events that prove it. A guess in the deciding part ends in "not sure".
    let guess: f64 = b.steps.iter().filter(|s| party(s.who)).map(|s| s.guess).sum();
    let soft: f64 = b.steps.iter().filter(|s| party(s.who)).map(|s| s.soft).sum();
    let proven = first - guess;
    let mut sure = if proven - soft >= 0.75 * took && second <= 0.25 * first && unknown <= 0.1 * took {
        Sure::Certain
    } else if proven >= 0.6 * took && second <= 0.35 * first || proven >= 0.42 * took && second <= 0.25 * first && unknown <= 0.1 * took {
        Sure::Likely
    } else {
        Sure::Unsure
    };
    // Something is missing in the recording: the deciding event may be among it. Nobody knows how much a lost buffer held, or when.
    let torn = ix.torn(stall.from, stall.to);
    let covered = stall.from >= ix.start && stall.to <= ix.trace.events.last().map_or(0, |e| e.t) && !ix.begins_late(stall.from);
    let whole = |ns: f64| (ns / 1e6).round();
    let _ = write!(notes, "first {} proven {} soft {} second {} unknown {}", whole(first), whole(proven), whole(soft), whole(second), whole(unknown));
    if torn > 0 || !covered || ix.trace.lost > 0 {
        let _ = write!(notes, ", torn {torn} lost {} covered {covered}", ix.trace.lost);
    }
    if let Some(text) = b.about_memory() {
        let _ = write!(notes, ", {text}");
    }
    let mut doubts: Vec<(f64, u32)> = b.doubts.iter().map(|d| (*d.1, *d.0)).filter(|d| d.0 >= 1e6).collect();
    doubts.sort_by(|x, y| y.0.total_cmp(&x.0).then(x.1.cmp(&y.1)));
    for (ns, line) in doubts.iter().take(6) {
        let _ = write!(notes, "; doubt {line}: {}", whole(*ns));
    }
    let mut steps: Vec<&blame::Step> = b.steps.iter().filter(|s| s.own >= 0.02 * took).collect();
    steps.sort_by(|x, y| y.own.total_cmp(&x.own));
    for s in steps.iter().take(6) {
        let _ = write!(notes, "; {} on {} {:?} {}, guess {} soft {}", label(ix, b.steps[s.up].who), label(ix, s.who), s.how, whole(s.own), whole(s.guess), whole(s.soft));
    }
    if b.kept_coming >= 0.05 * took {
        let _ = write!(notes, "; keeps coming: {}", whole(b.kept_coming));
    }
    if b.last_of_several >= 0.05 * took {
        sure = sure.min(Sure::Likely);
        let _ = write!(notes, "; last of several: {}", whole(b.last_of_several));
    }
    if ix.trace.lost > 0 || torn >= 2 || !covered || ix.sort(victim) != Sort::User || chain.is_empty() {
        sure = Sure::Unsure;
    }
    // pages that somebody may have taken from it: whatever it computed besides, that is no proof against the frozen program
    if who == Actor::Prog(me) && b.fetches_back() {
        sure = Sure::Unsure;
        let _ = write!(notes, "; fetches pages back");
    }
    Verdict { culprit: culprit(ix, b, who, me), how: b.steps[best].how, sure, chain, shares: listed, took: nobody.took }
}
