//! What is printed in the evening: totals, every felt freeze, every verdict that was wrong or had no freeze, every note in
//! the words the user would see.
use crate::judge::*;
use lagcam_face::Lang;
use std::collections::BTreeMap;

#[derive(Clone, Debug, Default)]
pub struct Cost {
    /// Processor time of the program itself, and with its helpers.
    pub own_ms: f64,
    pub all_ms: f64,
    pub written: u64,
    pub looks: u32,
    pub private_kb: u64,
    pub working_kb: u64,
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
    pub seen: Vec<Seen>,
    pub planted: Vec<(String, f64, f64)>,
    pub activities: String,
    pub errors: Vec<String>,
    pub late: Vec<f64>,
    pub cost: Cost,
}

fn time(ms: f64) -> String {
    format!("{:02}:{:04.1}", (ms / 60_000.0) as u32, ms % 60_000.0 / 1000.0)
}

impl Day {
    /// A freeze a person feels: 200 ms or more, somebody there.
    fn felt(&self) -> Vec<&Silence> {
        self.silences.iter().filter(|s| s.ms() >= FREEZE_MS && s.present).collect()
    }
    fn why_not(&self, x: &Silence) -> String {
        let v: Vec<&str> = self.skipped.iter().filter(|s| s.1 < x.to + 20.0 && s.2 > x.from - 20.0 && s.0 == x.pid).map(|s| s.3.as_str()).collect();
        if v.is_empty() { "never seen".into() } else { v.join("; ") }
    }

    /// Returns the line with the totals, too.
    pub fn print(&self) -> String {
        let felt = self.felt();
        println!("== {}: {:.1} minutes; {}", self.title, self.minutes, self.activities);
        let mut table: BTreeMap<String, BTreeMap<Mark, usize>> = BTreeMap::new();
        let mut used = vec![false; self.said.len()];
        for x in &self.silences {
            about(x, &self.said).iter().filter(|_| x.ms() >= 150.0).for_each(|(i, _)| used[*i] = true);
        }
        for x in &felt {
            let (m, i) = worst(x, &self.said);
            let kind = x.truth.as_ref().map_or("natural", |t| t.kind.as_str());
            let group = if x.starting { "starting" } else { kind };
            *table.entry(group.into()).or_default().entry(m).or_default() += 1;
            let a = i.map(|i| &self.said[i]);
            let truth = x.truth.as_ref().map_or_else(|| format!("evidence says {:?}", guess(&x.evidence, &x.name)), |t| format!("truth {:?}", t.right));
            println!(
                "  {} {:>6.0} ms {} [{}] {group}: {m:?}; {truth}; answer {}{}",
                time(x.from), x.ms(), x.name, x.doing,
                a.map_or(format!("none ({})", self.why_not(x)), |a| format!("{} {:?} {:?}, {:.0} ms, {:.0} ms after, {}", a.who(), a.hiccup.verdict.sure, a.hiccup.verdict.how, a.to - a.from, a.after_ms, a.by)),
                if matches!(m, Mark::Right | Mark::Unsure | Mark::Agrees) && x.truth.is_some() { String::new() } else { format!("\n      chain {}\n      shares {}\n      evidence {}", a.map_or(String::new(), Said::chain), a.map_or(String::new(), Said::shares), x.evidence.text) }
            );
        }
        let mut false_alarms = 0;
        for (s, _) in self.said.iter().zip(&used).filter(|x| !x.1) {
            false_alarms += 1;
            let near = self.silences.iter().filter(|x| x.from < s.to && x.to > s.from).map(|x| format!("{} {:.0}", x.name, x.ms())).collect::<Vec<_>>().join(", ");
            println!("  {} verdict without a freeze: {}{} {:.0} ms by {}: {} {:?}; chain {}; shares {}; silences then: {near}", time(s.from), s.hiccup.victim, if s.desktop { "the whole desktop" } else { "" }, s.to - s.from, s.by, s.who(), s.hiccup.verdict.sure, s.chain(), s.shares());
        }

        let count = |m: &[Mark], planted: bool| felt.iter().filter(|x| x.truth.is_some() == planted && m.contains(&worst(x, &self.said).0)).count();
        println!("== table {}", self.title);
        for (k, v) in &table {
            println!("  {k:<14} {}", v.iter().map(|(m, n)| format!("{m:?} {n}")).collect::<Vec<_>>().join(", "));
        }
        for (kind, from, to) in &self.planted {
            if !felt.iter().any(|x| x.from < *to && x.to > *from) {
                println!("  planted {kind} at {} froze nothing", time(*from));
            }
        }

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
                _ if n.typing_ms < 1_500.0 => "while typing",
                _ => "at a quiet moment",
            };
            shown[3] += usize::from(n.full != 0 || n.typing_ms < 1_500.0);
            println!("  a real note was on the screen at {} for {:.1} s, {moment}, during '{}' over {}{}", time(n.at), n.stayed_ms / 1000.0, n.doing, n.front, if n.took_front { ", AND TOOK THE KEYBOARD" } else { "" });
        }
        self.errors.iter().for_each(|e| println!("  !! {e}"));

        // ---- one line that can be added up ----
        let c = &self.cost;
        let planted = felt.iter().filter(|x| x.truth.is_some()).count();
        let after: Vec<f64> = self.said.iter().map(|s| s.after_ms).collect();
        let total = format!(
            "TOTAL {{\"day\":\"{}\",\"minutes\":{:.1},\"felt\":{},\"starting\":{},\"planted\":{planted},\"right\":{},\"unsure\":{},\"missed\":{},\"half\":{},\"wrong_kind\":{},\"innocent\":{},\"natural\":{},\"agrees\":{},\"n_unsure\":{},\"n_missed\":{},\"unexplained\":{},\"false_alarms\":{false_alarms},\"verdicts\":{},\"notes\":{},\"notes_right\":{},\"notes_no_freeze\":{},\"real_notes\":{},\"bad_moment\":{},\"slowest_verdict_ms\":{:.0},\"cpu_own_percent\":{:.4},\"cpu_all_percent\":{:.4},\"looks\":{},\"private_kb\":{},\"working_kb\":{},\"written_mb\":{:.1},\"watcher_late\":{}}}",
            self.title, self.minutes, felt.len(), felt.iter().filter(|x| x.starting).count(),
            count(&[Mark::Right], true), count(&[Mark::Unsure], true), count(&[Mark::Missed], true), count(&[Mark::Half], true), count(&[Mark::WrongKind], true), count(&[Mark::Innocent], true),
            felt.len() - planted, count(&[Mark::Agrees], false), count(&[Mark::Unsure], false), count(&[Mark::Missed], false), count(&[Mark::Unexplained], false),
            self.said.len(), shown[0], shown[1], shown[2], self.seen.len(), shown[3], after.iter().copied().fold(0.0, f64::max),
            c.own_ms / (self.minutes * 600.0), c.all_ms / (self.minutes * 600.0), c.looks, c.private_kb, c.working_kb, c.written as f64 / 1048576.0, self.late.len()
        );
        println!("{total}");
        total
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::json::Json;
    #[test]
    fn a_small_day_adds_up() {
        let t = |k: &str, r: &str| Some(Truth { kind: k.into(), right: vec![r.into()], through: vec![] });
        let s = |from: f64, ms: f64, truth| Silence { pid: 7, name: "cashbook.exe".into(), from, to: from + ms, doing: "x".into(), present: true, truth, ..Silence::default() };
        let v = |from: i64, ms: i64, who: &str| {
            let j = format!(r#"{{"victim":{{"name":"cashbook.exe","pid":7}},"from_qpc":{from},"to_qpc":{},"culprit":"program","name":"{who}","sure":"Certain","how":"HeldLock","chain":[],"shares":[],"took_ms":{ms}.0,"complete":true,"verdict_after_ms":900}}"#, from + ms);
            said(&Json::parse(&j).unwrap(), |q| q as f64)
        };
        let d = Day {
            title: "x 1".into(), minutes: 45.0, hours: 8.0,
            silences: vec![s(1e5, 500.0, t("lock", "a.exe")), s(2e5, 900.0, t("lock", "a.exe")), s(3e5, 300.0, None), s(4e5, 190.0, None), s(5e5, 700.0, t("lock", "a.exe"))],
            said: vec![v(100_000, 500, "a.exe"), v(200_000, 900, "b.exe"), v(900_000, 800, "c.exe")],
            skipped: vec![], seen: vec![Seen { full: 1, ..Seen::default() }], planted: vec![("lock".into(), 7e5, 8e5)], activities: String::new(), errors: vec![], late: vec![], cost: Cost::default(),
        };
        let t = Json::parse(d.print().trim_start_matches("TOTAL ")).unwrap();
        let n = |k: &str| t.get(k).int();
        assert_eq!([n("felt"), n("planted"), n("right"), n("innocent"), n("missed"), n("natural"), n("n_missed")], [4, 3, 1, 1, 1, 1, 1]);
        assert_eq!([n("verdicts"), n("false_alarms"), n("notes"), n("notes_right"), n("notes_no_freeze"), n("real_notes"), n("bad_moment")], [3, 1, 3, 1, 1, 1, 1]);
    }
}
