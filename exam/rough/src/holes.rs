//! Ways of losing events, and the rule every one of them must keep: a hole may make the answer less certain,
//! but must never turn a right answer into a wrong name.
use crate::rng::Rng;
use lagcam_core::model::*;
use std::collections::HashMap;

pub const KINDS: [&str; 13] = [
    "one in many", "everything for a while", "one processor for a while", "the beginning", "a ragged beginning", "the end", "all wake-ups", "some wake-ups", "all disk events",
    "all driver events", "all wake-ups of one thread", "all switches of one thread", "who is who",
];

pub fn name(c: &Culprit) -> String {
    match c {
        Culprit::Program { name, .. } => name.clone(),
        Culprit::Driver { module } => format!("driver {module}"),
        Culprit::SlowDisk { .. } => "slow disk".into(),
        other => format!("{other:?}").split([' ', '{']).next().unwrap_or("").to_lowercase(),
    }
}

/// The processor each event happened on. A wake-up is written where its waker runs.
fn cpus(t: &Trace) -> Vec<u16> {
    let mut at: HashMap<Tid, u16> = HashMap::new();
    let mut last = 0;
    t.events
        .iter()
        .map(|e| {
            let c = match e.kind {
                Kind::Switch { cpu, prev, next, .. } => {
                    at.remove(&prev);
                    at.insert(next, cpu);
                    cpu
                }
                Kind::Wake { by: Waker::Thread(w), .. } => at.get(&w).copied().unwrap_or(last),
                Kind::IoStart { tid, .. } | Kind::HardFault { tid, .. } => at.get(&tid).copied().unwrap_or(last),
                Kind::Driver { cpu, .. } => cpu,
                _ => last,
            };
            last = c;
            c
        })
        .collect()
}

/// `t` with a hole of kind `k` (an index into KINDS) somewhere in or around the stall. `honest` = the recorder
/// says how many events are missing, as Windows does for full buffers. It says nothing when a ring went round.
pub fn cut(t: &Trace, s: &Stall, k: usize, honest: bool, r: &mut Rng) -> Trace {
    let mut out = t.clone();
    let long = s.to.saturating_sub(s.from).max(1);
    let p = *r.pick(&[0.02, 0.2, 1.0, 5.0, 25.0, 60.0]);
    let part = *r.pick(&[1u64, 3, 10, 30, 60, 100]);
    // one time in three the hole sits exactly on an edge of the stall
    let a = match r.below(3) {
        0 => s.from,
        _ => s.from.saturating_sub(long / 5) + r.range(0, long + long / 5),
    };
    let b = a + long * part / 100;
    let on = cpus(t);
    let n = on.iter().copied().max().unwrap_or(0) as usize + 1;
    let ragged: Vec<Ns> = (0..n).map(|_| s.from.saturating_sub(long / 5) + r.range(0, long + long / 5)).collect();
    let cpu = r.below(n) as u16;
    let mut seen: Vec<Tid> = t.events.iter().filter(|e| e.t >= s.from && e.t <= s.to).filter_map(|e| if let Kind::Switch { next, .. } = e.kind { Some(next) } else { None }).collect();
    seen.push(s.victim);
    let tid = if r.percent(30.0) { s.victim } else { *r.pick(&seen) };
    let mut i = 0;
    out.events.retain(|e| {
        let c = on[i];
        i += 1;
        let wake = matches!(e.kind, Kind::Wake { .. });
        !match k {
            0 => r.percent(p),
            1 => e.t >= a && e.t < b,
            2 => c == cpu && e.t >= a && e.t < b,
            3 => e.t < a,
            4 => e.t < ragged[c as usize],
            5 => e.t > a,
            6 => wake,
            7 => wake && r.percent(p.max(5.0)),
            8 => matches!(e.kind, Kind::IoStart { .. } | Kind::IoDone { .. } | Kind::HardFault { .. }),
            9 => matches!(e.kind, Kind::Driver { .. }),
            10 => matches!(e.kind, Kind::Wake { target, .. } if target == tid),
            11 => matches!(e.kind, Kind::Switch { prev, next, .. } if prev == tid || next == tid),
            _ => false,
        }
    });
    if KINDS[k] == "who is who" {
        for (id, _) in &t.threads {
            if *id != s.victim && r.percent(p.max(5.0)) {
                out.threads.remove(id);
            }
        }
        // our own program is running while it asks, so it always knows itself
        for (id, _) in t.processes.iter().filter(|p| !p.1.name.to_lowercase().starts_with("hitchhound") && !p.1.name.to_lowercase().starts_with("lagcam")) {
            if r.percent(p) {
                out.processes.remove(id);
            }
        }
    }
    if honest {
        out.lost += (t.events.len() - out.events.len()) as u64;
    }
    out
}

/// What became of the answers, for one kind of hole.
#[derive(Clone, Copy, Default)]
pub struct Tally {
    pub right: u32,
    pub unsure: u32,
    /// A wrong name with `Likely` or `Certain` although the full recording gave the right one.
    pub wrong: u32,
    /// The full recording gave no answer or a wrong one, the holed one a wrong one.
    pub wrong_before: u32,
}

impl Tally {
    pub fn add(&mut self, truth: &dyn Fn(&str) -> bool, full: &Verdict, holed: &Verdict) -> bool {
        let good = |v: &Verdict| truth(&name(&v.culprit));
        if holed.sure == Sure::Unsure {
            self.unsure += 1;
        } else if good(holed) {
            self.right += 1;
        } else if full.sure > Sure::Unsure && good(full) {
            self.wrong += 1;
            return true;
        } else {
            self.wrong_before += 1;
        }
        false
    }
}
