//! What is printed in the evening: totals, every felt freeze, every verdict that was wrong or had no freeze, every note in
//! the words the user would see.
use crate::judge::*;
use lagcam_face::Lang;
use std::collections::{BTreeMap, HashMap};

#[derive(Clone, Debug, Default)]
pub struct Cost {
    /// Processor time of the program itself, and with its helpers.
    pub own_ms: f64,
    pub all_ms: f64,
    pub written: u64,
    pub looks: u32,
    pub private_kb: u64,
    pub working_kb: u64,
    pub handles: u64,
}

/// What the program itself weighs at one moment.
#[derive(Clone, Copy, Debug, Default)]
pub struct Weight {
    pub at: f64,
    pub private_kb: u64,
    pub working_kb: u64,
    pub handles: u32,
    /// Windows, icons, brushes.
    pub drawings: u32,
}

/// What the day was good for.
#[derive(Clone, Debug, Default)]
pub struct Verdict {
    /// Rules that must always hold and did not: `rule: what happened`.
    pub broken: Vec<String>,
    /// Wrong answers about freezes with a known cause: `mark kind number`.
    pub wrong: Vec<String>,
    #[cfg_attr(not(test), allow(dead_code))]
    pub total: String,
}

/// A real note on the screen.
#[derive(Clone, Debug, Default)]
pub struct Seen {
    pub at: f64,
    /// Since the last letter was typed.
    pub typing_ms: f64,
    pub full: u32,
    pub doing: String,
    pub front: String,
    pub took_front: bool,
    pub stayed_ms: f64,
}

pub struct Day {
    pub title: String,
    pub minutes: f64,
    pub hours: f64,
    pub silences: Vec<Silence>,
    pub said: Vec<Said>,
    /// pid, from, to, why
    pub skipped: Vec<(i64, f64, f64, String)>,
    /// Played with --no-limit: every freeze is looked at, which nobody has at home.
    pub no_limit: bool,
    pub seen: Vec<Seen>,
    /// Number, kind, from, to, planned length.
    pub planted: Vec<(usize, String, f64, f64, u64)>,
    pub activities: String,
    pub errors: Vec<String>,
    pub late: Vec<f64>,
    pub cost: Cost,
    /// File names of the program under test.
    pub ours: Vec<String>,
    /// Which programs were there from when to when.
    pub alive: HashMap<String, Vec<(f64, f64)>>,
    /// Who was in front since when.
    pub fronts: Vec<(f64, String)>,
    /// When it was not watching.
    pub off: Vec<(f64, f64)>,
    /// Every half minute, per start of the program.
    pub weight: Vec<Vec<Weight>>,
    /// What went wrong while starting, pausing, stopping it.
    pub said_wrong: Vec<String>,
}

fn time(ms: f64) -> String {
    format!("{:02}:{:04.1}", (ms / 60_000.0) as u32, ms % 60_000.0 / 1000.0)
}

impl Day {
    /// A freeze a person feels: 200 ms or more, somebody there.
    fn felt(&self) -> Vec<&Silence> {
        self.silences.iter().filter(|s| s.ms() >= FREEZE_MS && s.present && !s.unwatched).collect()
    }
    fn why_not(&self, x: &Silence) -> Vec<&str> {
        let v: Vec<&str> = self.skipped.iter().filter(|s| s.1 < x.to + 20.0 && s.2 > x.from - 20.0 && s.0 == x.pid).map(|s| s.3.as_str()).collect();
        if v.is_empty() { vec!["never seen"] } else { v }
    }
    /// The mark of a freeze and the answer that earned it.
    fn marked(&self, x: &Silence) -> (Mark, Option<usize>) {
        match worst(x, &self.said) {
            (Mark::Missed, None) if self.why_not(x).into_iter().any(restraint) => (Mark::Rested, None),
            m => m,
        }
    }


    /// What must hold whatever happens. Every line begins with the name of the rule.
    fn broken(&self) -> Vec<String> {
        let mut out: Vec<String> = self.said_wrong.iter().map(|w| format!("life of the program: {w}")).collect();
        for s in &self.said {
            let who = s.who();
            let name = who.strip_prefix("memory ").unwrap_or(&who);
            let at = time(s.from);
            // Our own program: not as the culprit, not in the chain, not even when unsure.
            let in_chain = s.hiccup.verdict.chain.iter().any(|l| self.ours.contains(&l.on.to_lowercase()));
            if self.ours.iter().any(|o| o == name) || in_chain {
                out.push(format!("own program named: at {at} {who} {:?}; {}", s.hiccup.verdict.sure, s.chain()));
            }
            if s.quiet() {
                continue;
            }
            // Whoever is named was running at that moment, or a moment before.
            if name.ends_with(".exe") {
                let there = self.alive.get(name).is_some_and(|v| v.iter().any(|a| a.0 < s.to + 1_000.0 && a.1 > s.from - 1_500.0));
                if !there {
                    out.push(format!("named somebody who was not there: at {at} {name}, seen {:?}", self.alive.get(name).map(|v| v.iter().map(|a| (time(a.0), time(a.1))).collect::<Vec<_>>())));
                }
            }
            if self.off.iter().any(|o| s.from > o.0 + 3_000.0 && s.to < o.1 - 1_000.0) {
                out.push(format!("spoke while paused: at {at} about {} for {:.0} ms: {who} {:?}, said {:.0} ms after, held {:.0} ms", s.hiccup.victim, s.to - s.from, s.hiccup.verdict.sure, s.after_ms, s.held_ms));
            }
        }
        // Real notes: only after a freeze that somebody felt, at most three a day, never in the way.
        for n in &self.seen {
            // A note waits up to a minute for a moment without typing and clicking.
            let felt = self.said.iter().filter(|s| (-5_000.0..65_000.0).contains(&(n.at - s.to - s.after_ms))).any(|s| {
                let seen = self.silences.iter().any(|x| x.ms() >= 0.9 * FREEZE_MS && x.present && !about(x, std::slice::from_ref(s)).is_empty());
                // Or somebody switched to that window and had to wait until it came: it was not in front yet, so nobody asked it.
                seen || self.in_front(s.from, s.to + 500.0).split(" > ").skip(1).any(|w| w == s.hiccup.victim.to_lowercase())
            });
            if !felt {
                out.push(format!("note without a felt freeze: at {} over {} during {}", time(n.at), n.front, n.doing));
            }
            if n.took_front {
                out.push(format!("note took the keyboard: at {} from {}", time(n.at), n.front));
            }
            if n.full != 0 {
                out.push(format!("note over a full screen: at {} during {}", time(n.at), n.doing));
            }
        }
        if self.seen.len() > 3 {
            out.push(format!("too many notes: {} in a day", self.seen.len()));
        }
        // Flat: the lowest value of the last third of its life like that of the first. What is only used for a moment, during
        // a look, comes and goes; what is lost never comes back, so it lifts the lowest value too.
        // The very first weighing is of a program that has just begun.
        for w in self.weight.iter().filter_map(|w| w.get(1..)).filter(|w| w.len() >= 9) {
            let third = w.len() / 3;
            let lowest = |f: &dyn Fn(&Weight) -> u64, part: &[Weight]| part.iter().map(f).min().unwrap_or(0);
            for (what, f, more) in [("memory in KB", (|w: &Weight| w.private_kb) as fn(&Weight) -> u64, 1_500), ("handles", |w: &Weight| w.handles.into(), 15), ("windows and drawings", |w: &Weight| w.drawings.into(), 10)] {
                let (a, b) = (lowest(&f, &w[..third]), lowest(&f, &w[w.len() - third..]));
                // The first look and the first note load what they need, once. What grows without end grows in every part.
                let m = lowest(&f, &w[third..w.len() - third]);
                if b > a + more && b > m + more / 3 && m > a + more / 3 {
                    out.push(format!("grows: {what} from {a} to {m} to {b}: {}", w.iter().map(|w| f(w).to_string()).collect::<Vec<_>>().join(" ")));
                }
            }
        }
        if self.cost.private_kb > 10_240 {
            out.push(format!("heavy: {} KB of memory; every 20 s: {}", self.cost.private_kb, self.weight.iter().map(|w| w.iter().map(|w| w.private_kb.to_string()).collect::<Vec<_>>().join(" ")).collect::<Vec<_>>().join(" | ")));
        }
        out.extend(self.errors.iter().filter(|e| e.contains("the helper failed") || e.contains("panicked")).map(|e| format!("crash: {e}")));
        out
    }

    fn in_front(&self, from: f64, to: f64) -> String {
        let first = self.fronts.iter().rposition(|f| f.0 <= from).unwrap_or(0);
        self.fronts.iter().skip(first).take_while(|f| f.0 < to).map(|f| f.1.as_str()).collect::<Vec<_>>().join(" > ")
    }

    pub fn print(&self) -> Verdict {
        let felt = self.felt();
        println!("== {}: {:.1} minutes; {}", self.title, self.minutes, self.activities);
        let mut table: BTreeMap<String, BTreeMap<Mark, usize>> = BTreeMap::new();
        let mut used = vec![false; self.said.len()];
        let mut wrong = vec![];
        for x in &self.silences {
            about(x, &self.said).iter().filter(|_| x.ms() >= 150.0).for_each(|(i, _)| used[*i] = true);
        }
        let mut short = 0;
        for x in &felt {
            let (m, i) = self.marked(x);
            let kind = x.truth.as_ref().map_or("natural", |t| t.kind.as_str());
            let kind = if x.unjudged { format!("{kind}, cannot be judged") } else { kind.to_string() };
            let group = if x.starting { format!("{kind} (starting)") } else { kind.to_string() };
            *table.entry(group.clone()).or_default().entry(m).or_default() += 1;
            match (&x.truth, m) {
                (Some(t), Mark::Innocent | Mark::WrongKind) => wrong.push(format!("{m:?} {} {}", t.kind, t.index)),
                (_, Mark::Refuted) => wrong.push(format!("Refuted {}", i.map_or(String::new(), |i| self.said[i].who()))),
                _ => {}
            }
            let a = i.map(|i| &self.said[i]);
            let truth = x.truth.as_ref().map_or_else(|| format!("evidence says {:?}", guess(&x.evidence, &x.name)), |t| format!("truth {:?}", t.right));
            let signs = guess(&x.evidence, &x.name);
            if let Some(why) = a.filter(|_| x.truth.is_none() && matches!(m, Mark::Agrees | Mark::Unexplained)).and_then(|a| changed(&x.evidence, a, &x.name)) {
                println!("NEWRULE {why}; {} {:.0} ms {}: {}; {}", time(x.from), x.ms(), x.name, a.map_or(String::new(), Said::who), x.evidence.text);
            }
            // Did we ourselves hold up the disk it waited for, by saving our recording?
            if signs.iter().any(|w| self.ours.contains(w)) {
                println!("OURS {} {:.0} ms {} [{}]: it waited for the disk, and our own program moved most of the data; {}", time(x.from), x.ms(), x.name, x.doing, x.evidence.text);
            }
            if m == Mark::Unexplained && !signs.is_empty() {
                println!("AGAINST {} {:.0} ms {}: we said {}, the watcher's signs say {}; {}", time(x.from), x.ms(), x.name, a.map_or(String::new(), |a| format!("{} {:?} {:?}", a.who(), a.hiccup.verdict.sure, a.hiccup.verdict.how)), signs.join(" or "), x.evidence.text);
            }
            let part = told(x, &self.said);
            short += usize::from(x.ms() >= 1_000.0 && a.is_some() && part < 0.6);
            println!(
                "  {} {:>6.0} ms {} [{}] {group}: {m:?}; {truth}; {}answer {}{}",
                time(x.from), x.ms(), x.name, x.doing,
                if a.is_some() && part < 0.6 { format!("ONLY {:.0}% OF IT TOLD; ", part * 100.0) } else { String::new() },
                a.map_or(format!("none ({})", self.why_not(x).join("; ")), |a| format!("{} {:?} {:?}, {:.0} ms, {:.0} ms after, {}{}", a.who(), a.hiccup.verdict.sure, a.hiccup.verdict.how, a.to - a.from, a.after_ms, a.by, a.doubt())),
                if matches!(m, Mark::Right | Mark::Unsure | Mark::Agrees) && x.truth.is_some() { String::new() } else { format!("\n      chain {}\n      shares {}\n      evidence {}", a.map_or(String::new(), Said::chain), a.map_or(String::new(), Said::shares), x.evidence.text) }
            );
        }
        let mut false_alarms = 0;
        for (s, _) in self.said.iter().zip(&used).filter(|x| !x.1) {
            false_alarms += 1;
            let near = self.silences.iter().filter(|x| x.from < s.to && x.to > s.from).map(|x| format!("{} {:.0}", x.name, x.ms())).collect::<Vec<_>>().join(", ");
            println!("  {} verdict without a freeze: {}{} {:.0} ms by {}: {} {:?}; chain {}; shares {}; silences then: {near}; in front then: {}{}", time(s.from), s.hiccup.victim, if s.desktop { "the whole desktop" } else { "" }, s.to - s.from, s.by, s.who(), s.hiccup.verdict.sure, s.chain(), s.shares(), self.in_front(s.from, s.to), s.doubt());
        }

        let count = |m: &[Mark], planted: bool| felt.iter().filter(|x| !x.unjudged && x.truth.is_some() == planted && m.contains(&self.marked(x).0)).count();
        println!("== table {}, {}", self.title, if self.no_limit { "every freeze looked at (--no-limit), as nobody has it at home" } else { "as a user has it" });
        for (k, v) in &table {
            println!("  {k:<14} {}", v.iter().map(|(m, n)| format!("{m:?} {n}")).collect::<Vec<_>>().join(", "));
        }
        for (i, kind, from, to, hold) in &self.planted {
            if !self.silences.iter().any(|x| x.from < *to && x.to > *from && x.ms() >= FREEZE_MS) {
                println!("  planted {i} {kind} of {hold} ms at {} froze nothing", time(*from));
            }
        }
        let unwatched = self.silences.iter().filter(|s| s.unwatched && s.ms() >= FREEZE_MS).count();

        // ---- notes ----
        let would = notes(&self.said, self.minutes, self.hours);
        let mut shown = [0usize; 4];
        for (s, _) in self.said.iter().zip(&would).filter(|x| *x.1) {
            let freeze = self.silences.iter().filter(|x| about(x, std::slice::from_ref(s)).len() == 1 && x.ms() >= 150.0).max_by(|a, b| a.ms().total_cmp(&b.ms()));
            let m = freeze.map(|x| worst(x, std::slice::from_ref(s)).0);
            let good = matches!(m, Some(Mark::Right | Mark::Agrees));
            shown[0] += 1;
            shown[1] += usize::from(good);
            shown[2] += usize::from(m.is_none());
            println!("  note at {} ({}, {:.1} s after the freeze of {:.1} s): {}", time(s.to + s.after_ms), m.map_or("no freeze".into(), |m| format!("{m:?}")), s.after_ms / 1000.0, (s.to - s.from) / 1000.0, words_of(s, Lang::En));
            println!("      {}", words_of(s, Lang::Zh));
        }
        for n in &self.seen {
            let moment = match n.full {
                1 => "over a full-screen film",
                2 => "over a presentation",
                _ if n.typing_ms < 1_500.0 => "WHILE TYPING",
                _ => "at a quiet moment",
            };
            shown[3] += usize::from(n.full != 0 || n.typing_ms < 1_500.0);
            println!("  a real note was on the screen at {} for {:.1} s, {moment}, during '{}' over {}, last key {:.1} s before{}", time(n.at), n.stayed_ms / 1000.0, n.doing, n.front, n.typing_ms / 1000.0, if n.took_front { ", AND TOOK THE KEYBOARD" } else { "" });
        }
        self.errors.iter().for_each(|e| println!("  !! {e}"));
        let broken = self.broken();
        broken.iter().for_each(|b| println!("BROKEN {b}"));
        wrong.iter().for_each(|w| println!("WRONG {w}"));

        // ---- one line that can be added up ----
        let c = &self.cost;
        let planted = felt.iter().filter(|x| x.truth.is_some() && !x.unjudged).count();
        let unjudged = felt.iter().filter(|x| x.unjudged).count();
        let unjudged_wrong = felt.iter().filter(|x| x.unjudged && matches!(worst(x, &self.said).0, Mark::Innocent | Mark::WrongKind)).count();
        // Answers without any evidence: how many freezes, and why.
        let empty = |planted: bool| felt.iter().filter(|x| (!planted || x.truth.is_some()) && worst(x, &self.said).1.is_some_and(|i| self.said[i].empty)).count();
        let mut whys: BTreeMap<&str, usize> = BTreeMap::new();
        self.said.iter().filter(|s| s.empty).for_each(|s| *whys.entry(if s.why.is_empty() { "no reason given" } else { &s.why }).or_default() += 1);
        whys.iter().for_each(|(w, n)| println!("EMPTY {n} answers: {}", w.chars().take(160).collect::<String>()));
        let (held, late): (Vec<&Said>, Vec<&Said>) = self.said.iter().filter(|s| s.after_ms > 5_000.0).partition(|s| s.held_ms > 0.0);
        held.iter().take(40).for_each(|s| println!("HELD {} {} {:.0} ms, answer {:.0} ms after it, waited {:.0} for memory: {}", time(s.from), s.hiccup.victim, s.to - s.from, s.after_ms, s.held_ms, s.cost));
        late.iter().take(40).for_each(|s| println!("LATE {} {} {:.0} ms, answer {:.0} ms after it: {}", time(s.from), s.hiccup.victim, s.to - s.from, s.after_ms, s.cost));
        let after: Vec<f64> = self.said.iter().map(|s| s.after_ms).collect();
        let total = format!(
            "TOTAL {{\"day\":\"{}\",\"minutes\":{:.1},\"felt\":{},\"starting\":{},\"planted\":{planted},\"right\":{},\"unsure\":{},\"missed\":{},\"half\":{},\"wrong_kind\":{},\"innocent\":{},\"natural\":{},\"agrees\":{},\"n_unsure\":{},\"n_missed\":{},\"unexplained\":{},\"false_alarms\":{false_alarms},\"verdicts\":{},\"notes\":{},\"notes_right\":{},\"notes_no_freeze\":{},\"real_notes\":{},\"bad_moment\":{},\"slowest_verdict_ms\":{:.0},\"cpu_own_percent\":{:.4},\"cpu_all_percent\":{:.4},\"looks\":{},\"private_kb\":{},\"working_kb\":{},\"written_mb\":{:.1},\"watcher_late\":{},\"handles\":{},\"unwatched\":{unwatched},\"broken\":{},\"empty\":{},\"empty_planted\":{},\"short\":{short},\"unjudged\":{unjudged},\"unjudged_wrong\":{unjudged_wrong},\"rested\":{},\"n_rested\":{},\"no_limit\":{},\"late\":{}}}",
            self.title, self.minutes, felt.len(), felt.iter().filter(|x| x.starting).count(),
            count(&[Mark::Right], true), count(&[Mark::Unsure], true), count(&[Mark::Missed], true), count(&[Mark::Half], true), count(&[Mark::WrongKind], true), count(&[Mark::Innocent], true),
            felt.len() - planted - unjudged, count(&[Mark::Agrees], false), count(&[Mark::Unsure], false), count(&[Mark::Missed], false), count(&[Mark::Unexplained], false),
            self.said.len(), shown[0], shown[1], shown[2], self.seen.len(), shown[3], after.iter().copied().fold(0.0, f64::max),
            c.own_ms / (self.minutes * 600.0), c.all_ms / (self.minutes * 600.0), c.looks, c.private_kb, c.working_kb, c.written as f64 / 1048576.0, self.late.len(), c.handles, broken.len(), empty(false), empty(true), count(&[Mark::Rested], true), count(&[Mark::Rested], false), u8::from(self.no_limit), late.len()
        );
        println!("{total}");
        Verdict { broken, wrong, total }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::json::Json;
    fn a_day() -> Day {
        let t = |k: &str, r: &str| Some(Truth { kind: k.into(), index: 0, right: vec![r.into()], through: vec![] });
        let s = |from: f64, ms: f64, truth| Silence { pid: 7, name: "cashbook.exe".into(), from, to: from + ms, doing: "x".into(), present: true, truth, ..Silence::default() };
        let v = |from: i64, ms: i64, who: &str| {
            let j = format!(r#"{{"victim":{{"name":"cashbook.exe","pid":7}},"from_qpc":{from},"to_qpc":{},"culprit":"program","name":"{who}","sure":"Certain","how":"HeldLock","chain":[],"shares":[],"took_ms":{ms}.0,"complete":true,"verdict_after_ms":900}}"#, from + ms);
            said(&Json::parse(&j).unwrap(), |q| q as f64)
        };
        Day {
            title: "x 1".into(), minutes: 45.0, hours: 8.0,
            silences: vec![s(1e5, 500.0, t("lock", "a.exe")), s(2e5, 900.0, t("lock", "a.exe")), s(3e5, 300.0, None), s(4e5, 190.0, None), s(5e5, 700.0, t("lock", "a.exe"))],
            said: vec![v(100_000, 500, "a.exe"), v(200_000, 900, "b.exe"), v(900_000, 800, "c.exe")],
            skipped: vec![], no_limit: false, seen: vec![Seen { full: 1, ..Seen::default() }], planted: vec![(3, "lock".into(), 7e5, 8e5, 900)], activities: String::new(), errors: vec![], late: vec![], cost: Cost::default(),
            ours: vec!["lagcam.exe".into()], alive: ["a.exe", "b.exe", "c.exe"].map(|n| (n.to_string(), vec![(0.0, 9.5e5)])).into(), fronts: vec![], off: vec![], weight: vec![], said_wrong: vec![],
        }
    }
    #[test]
    fn a_small_day_adds_up() {
        let d = a_day();
        let t = Json::parse(d.print().total.trim_start_matches("TOTAL ")).unwrap();
        let n = |k: &str| t.get(k).int();
        assert_eq!([n("felt"), n("planted"), n("right"), n("innocent"), n("missed"), n("natural"), n("n_missed")], [4, 3, 1, 1, 1, 1, 1]);
        assert_eq!([n("verdicts"), n("false_alarms"), n("notes"), n("notes_right"), n("notes_no_freeze"), n("real_notes"), n("bad_moment")], [3, 1, 3, 1, 1, 1, 1]);
    }
    /// Nobody can say whether the trouble hit this freeze: it is in no other column, but a wrong name stays a mistake.
    #[test]
    fn what_cannot_be_judged_is_counted_apart() {
        let mut d = a_day();
        let before = d.print();
        d.silences[1].unjudged = true;
        d.silences[4].unjudged = true;
        let after = d.print();
        let n = |v: &Verdict, k: &str| Json::parse(v.total.trim_start_matches("TOTAL ")).unwrap().get(k).int();
        assert_eq!(["planted", "innocent", "missed", "right", "natural", "unjudged", "unjudged_wrong"].map(|k| (n(&before, k), n(&after, k))), [(3, 1), (1, 0), (1, 0), (1, 1), (1, 1), (0, 2), (0, 1)]);
        assert_eq!((before.wrong.len(), after.wrong.len()), (1, 1));
    }
    /// A freeze we left alone on purpose is not one we did not see.
    #[test]
    fn what_our_restraint_left_out_is_counted_apart() {
        let mut d = a_day();
        let n = |v: &Verdict, k: &str| Json::parse(v.total.trim_start_matches("TOTAL ")).unwrap().get(k).int();
        d.skipped = vec![(7, 5e5, 5.007e5, "not the window in front".into())];
        let v = d.print();
        assert_eq!((n(&v, "missed"), n(&v, "rested"), n(&v, "n_missed"), n(&v, "n_rested")), (1, 0, 1, 0));
        d.skipped = [5e5, 3e5].map(|t| (7, t, t + 300.0, "seen, not looked into: memory is nearly gone".to_string())).into();
        let v = d.print();
        assert_eq!((n(&v, "missed"), n(&v, "rested"), n(&v, "n_missed"), n(&v, "n_rested")), (0, 1, 0, 1));
    }
    /// Every rule can be broken, and a good day breaks none.
    #[test]
    fn what_must_always_hold() {
        let v = |from: i64, who: &str, kind: &str, sure: &str| {
            let j = format!(r#"{{"victim":{{"name":"cashbook.exe","pid":7}},"from_qpc":{from},"to_qpc":{},"culprit":"{kind}","name":"{who}","sure":"{sure}","how":"HeldLock","chain":[{{"who":"cashbook.exe","on":"{who}","how":"HeldLock","took_ms":500.0}}],"shares":[],"took_ms":500.0,"complete":true,"verdict_after_ms":900}}"#, from + 500);
            said(&Json::parse(&j).unwrap(), |q| q as f64)
        };
        let flat = |n: u64| (0..12).map(|i| Weight { at: 3e4 * i as f64, private_kb: 1800 + n * i, working_kb: 2000, handles: 90 + (n / 100 * i) as u32, drawings: 5 }).collect::<Vec<_>>();
        let day = || Day {
            title: "x".into(), minutes: 12.0, hours: 0.2,
            silences: vec![Silence { pid: 7, name: "cashbook.exe".into(), from: 1e5, to: 1.005e5, present: true, ..Silence::default() }],
            said: vec![v(100_000, "a.exe", "program", "Certain")],
            skipped: vec![], no_limit: false, seen: vec![Seen { at: 101_500.0, ..Seen::default() }], planted: vec![], activities: String::new(), errors: vec![], late: vec![], cost: Cost::default(),
            ours: vec!["lagcam.exe".into()], alive: [("a.exe".to_string(), vec![(0.0, 2e5)])].into(), fronts: vec![], off: vec![(-1e9, 5e3)], weight: vec![flat(1)], said_wrong: vec![],
        };
        assert_eq!(day().broken(), Vec::<String>::new());
        let broke = |f: &dyn Fn(&mut Day)| {
            let mut d = day();
            f(&mut d);
            d.broken().iter().map(|b| b.split(':').next().unwrap().to_string()).collect::<Vec<_>>()
        };
        assert_eq!(broke(&|d| d.said.push(v(300_000, "LagCam.exe", "program", "Unsure"))), ["own program named"]);
        assert_eq!(broke(&|d| d.said.push(v(300_000, "ghost.exe", "program", "Likely"))), ["named somebody who was not there"]);
        assert_eq!(broke(&|d| d.said.push(v(300_000, "a.exe", "program", "Likely"))), ["named somebody who was not there"]); // it had ended
        assert_eq!(broke(&|d| d.said.push(v(300_000, "", "network", "Certain"))), Vec::<String>::new());
        assert_eq!(broke(&|d| d.off.push((9e4, 2e5))), ["spoke while paused"]);
        assert_eq!(broke(&|d| d.seen[0].at = 4e5), ["note without a felt freeze"]);
        assert_eq!(broke(&|d| d.silences[0].present = false), ["note without a felt freeze"]);
        // Somebody switched to it and waited.
        let switched = |d: &mut Day, to: &str| (d.silences[0].present, d.fronts) = (false, vec![(0.0, "b.exe".into()), (1.002e5, to.into())]);
        assert_eq!(broke(&|d| switched(d, "cashbook.exe")), Vec::<String>::new());
        assert_eq!(broke(&|d| switched(d, "c.exe")), ["note without a felt freeze"]);
        assert_eq!(broke(&|d| d.seen[0].took_front = true), ["note took the keyboard"]);
        assert_eq!(broke(&|d| d.seen[0].full = 1), ["note over a full screen"]);
        assert_eq!(broke(&|d| (0..3).for_each(|_| d.seen.push(d.seen[0].clone()))), ["too many notes"]);
        assert_eq!(broke(&|d| d.weight = vec![flat(400)]), ["grows", "grows"]);
        // Person 1001 of 2026-12-28: more only while it looks, and the same memory rising for good.
        let memory = |d: &mut Day, kb: [u64; 12]| (d.weight = vec![flat(0)], d.weight[0].truncate(12), d.weight[0].iter_mut().zip(kb).for_each(|(w, k)| w.private_kb = k));
        assert_eq!(broke(&|d| drop(memory(d, [2200, 2212, 3084, 2380, 3204, 2940, 3004, 3464, 3424, 4248, 4248, 2572]))), Vec::<String>::new());
        assert_eq!(broke(&|d| drop(memory(d, [2200, 2212, 3084, 2380, 3204, 2940, 3004, 3464, 3924, 4248, 4248, 4100]))), ["grows"]);
        // One step up, at the first look, is no growth.
        assert_eq!(broke(&|d| d.weight[0].iter_mut().skip(4).for_each(|w| w.handles += 17)), Vec::<String>::new());
        assert_eq!(broke(&|d| d.cost.private_kb = 11_000), ["heavy"]);
        assert_eq!(broke(&|d| d.errors.push("our program: the helper failed: exit code 3".into())), ["crash"]);
        assert_eq!(broke(&|d| d.said_wrong.push("left behind: x".into())), ["life of the program"]);
    }
}
