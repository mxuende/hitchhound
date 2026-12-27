//! From scored rounds to the tables of the summary. Everything that counts is computed here, on any
//! computer, from the raw results.

use crate::contestants::{Contestant, Family, CONTROL};
use crate::json::Json;
use crate::plan::Cause;
use crate::rng::Rng;
use crate::score::{Outcome, Round, Row};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write;

/// The causes WTFIsStalling is built for.
const SHARED: [Cause; 5] = [Cause::Hog, Cause::HighBurst, Cause::ChildSwarm, Cause::DiskFlood, Cause::Memory];

/// Share of `good` rows among the valid ones, every cause with the same weight. None without data.
fn share(rows: &[&Row], good: impl Fn(&Row) -> bool) -> Option<f64> {
    let mut causes: BTreeMap<Cause, (f64, f64)> = BTreeMap::new();
    for r in rows.iter().filter(|r| r.top.is_some()) {
        let c = causes.entry(r.cause).or_default();
        c.0 += f64::from(u8::from(good(r)));
        c.1 += 1.0;
    }
    (!causes.is_empty()).then(|| causes.values().map(|(g, n)| g / n).sum::<f64>() / causes.len() as f64)
}

fn right(r: &Row) -> bool {
    r.top == Some(Outcome::Right)
}

/// How far `a` is ahead of `b`, with the 95% interval, in points. Whole rounds are drawn at random
/// with replacement, within each cause, because the two stalls of a round resemble each other.
fn lead(rows: &[Row], a: &str, b: &str, causes: &[Cause]) -> Option<(f64, f64, f64)> {
    let of = |name: &str| -> Vec<&Row> { rows.iter().filter(|r| r.contestant == name && causes.contains(&r.cause)).collect() };
    let (a, b) = (of(a), of(b));
    let points = |a: &[&Row], b: &[&Row]| Some(100.0 * (share(a, right)? - share(b, right)?));
    let middle = points(&a, &b)?;
    let mut rounds: BTreeMap<Cause, BTreeSet<i64>> = BTreeMap::new();
    a.iter().chain(&b).for_each(|r| drop(rounds.entry(r.cause).or_default().insert(r.seed)));
    let index = |rows: &[&Row]| -> BTreeMap<(Cause, i64), Vec<Row>> {
        let mut m: BTreeMap<(Cause, i64), Vec<Row>> = BTreeMap::new();
        rows.iter().for_each(|r| m.entry((r.cause, r.seed)).or_default().push((*r).clone()));
        m
    };
    let (ia, ib) = (index(&a), index(&b));
    let mut random = Rng::new(20261226);
    let mut drawn: Vec<f64> = Vec::new();
    for _ in 0..2_000 {
        let (mut da, mut db) = (Vec::new(), Vec::new());
        for (cause, seeds) in &rounds {
            let seeds: Vec<i64> = seeds.iter().copied().collect();
            for _ in 0..seeds.len() {
                let key = (*cause, seeds[random.range(0, seeds.len() as u32 - 1) as usize]);
                da.extend(ia.get(&key).into_iter().flatten());
                db.extend(ib.get(&key).into_iter().flatten());
            }
        }
        drawn.extend(points(&da, &db));
    }
    drawn.sort_by(f64::total_cmp);
    let at = |q: f64| drawn[((drawn.len() - 1) as f64 * q).round() as usize];
    (!drawn.is_empty()).then(|| (middle, at(0.025), at(0.975)))
}

/// Which rounds count: the same round with a silent culprit went smoothly.
pub fn rows(rounds: &[Round]) -> (Vec<Row>, String) {
    let mut proven: BTreeMap<(i64, Cause), bool> = BTreeMap::new();
    for r in rounds.iter().filter(|r| r.contestant == CONTROL.name) {
        let ran = r.trouble.is_empty() && (0..r.planned).all(|i| r.silences.iter().any(|s| s.planned == Some(i)));
        let smooth = ran && !(0..r.planned).any(|i| r.froze(i));
        proven.insert((r.seed, r.cause), smooth);
    }
    let unproven: Vec<String> = proven.iter().filter(|(_, ok)| !**ok).map(|((s, c), _)| format!("{} {s}", c.key())).collect();
    let all = rounds
        .iter()
        .filter(|r| r.contestant != CONTROL.name)
        .flat_map(|r| r.rows(proven.get(&(r.seed, r.cause)) == Some(&true)))
        .collect();
    let mut note = format!("{} of {} rounds void for everybody (the victim froze without the culprit's doing)", unproven.len(), proven.len());
    if !unproven.is_empty() {
        let _ = write!(note, ": {}", unproven.join(", "));
    }
    (all, note)
}

fn percent(x: Option<f64>) -> String {
    x.map_or("-".into(), |x| format!("{:.0}%", 100.0 * x))
}

/// The whole contest as Markdown.
pub fn contest(rounds: &[Round]) -> String {
    let (rows, void) = rows(rounds);
    let mut names: Vec<&str> = Vec::new();
    for r in &rows {
        if !names.contains(&r.contestant.as_str()) {
            names.push(&r.contestant);
        }
    }
    names.sort_by_key(|n| crate::contestants::CONTEST.iter().position(|c| c.name == *n).unwrap_or(99));
    let of = |n: &str| -> Vec<&Row> { rows.iter().filter(|r| r.contestant == n).collect() };
    let family = |n: &str| Contestant::parse(n).map(|c| c.family);
    let mut out = String::from("# Who names the culprit\n\nRules: docs/CONTEST.md. Every cause has the same weight.\n\n");

    let best = names
        .iter()
        .filter(|n| family(n) == Some(Family::Wtfis))
        .max_by(|a, b| share(&of(a), right).partial_cmp(&share(&of(b), right)).unwrap_or(std::cmp::Ordering::Equal))
        .copied();
    if names.contains(&"lagcam") {
        for rival in best.into_iter().chain(names.iter().copied().filter(|n| family(n) == Some(Family::Stut))) {
            for (what, causes) in [("all causes", &Cause::ALL[..]), ("only what WTFIsStalling is built for", &SHARED[..])] {
                if let Some((d, lo, hi)) = lead(&rows, "lagcam", rival, causes) {
                    let _ = writeln!(out, "* LagCam against **{rival}**, {what}: **{d:+.0} points** (95% interval {lo:+.0} to {hi:+.0})");
                }
            }
        }
        if let Some((d, lo, _)) = best.and_then(|b| lead(&rows, "lagcam", b, &Cause::ALL)) {
            let verdict = match (d >= 20.0, lo >= 20.0) {
                (true, true) => "R1 **passed**: at least 20 points ahead.",
                (true, false) => "R1 **passed, but the lead is not certain**: the lower end of the interval is under 20 points.",
                _ => "R1 **failed**: less than 20 points ahead.",
            };
            let _ = writeln!(out, "* {verdict}");
        }
        out.push('\n');
    }

    out.push_str("## The top finding\n\n| | stalls |");
    Outcome::ALL.iter().for_each(|o| drop(write!(out, " {} |", o.text())));
    out.push_str(" right anywhere | rounds with trouble | false alarms |\n|---|---:|");
    out.push_str(&"---:|".repeat(Outcome::ALL.len() + 3));
    out.push('\n');
    for n in &names {
        let mine = of(n);
        let _ = write!(out, "| {n} | {} |", mine.iter().filter(|r| r.top.is_some()).count());
        for o in Outcome::ALL {
            let _ = write!(out, " {} |", percent(share(&mine, |r| r.top == Some(o))));
        }
        let own: Vec<&Round> = rounds.iter().filter(|r| r.contestant == *n).collect();
        let trouble = own.iter().filter(|r| !r.trouble.is_empty()).count();
        let alarms: usize = own.iter().map(|r| r.false_alarms).sum();
        let mark = if trouble * 20 > own.len() { " **over 5%: do not compare**" } else { "" };
        let _ = writeln!(out, " {} | {trouble} of {}{mark} | {alarms} |", percent(share(&mine, |r| r.anywhere)), own.len());
    }

    out.push_str("\n## Right in the top finding, per cause\n\n| cause |");
    names.iter().for_each(|n| drop(write!(out, " {n} |")));
    let _ = writeln!(out, "\n|---|{}", "---:|".repeat(names.len()));
    for c in Cause::ALL {
        if !rows.iter().any(|r| r.cause == c) {
            continue;
        }
        let _ = write!(out, "| {} |", c.key());
        for n in &names {
            let mine: Vec<&Row> = of(n).into_iter().filter(|r| r.cause == c && r.top.is_some()).collect();
            let _ = write!(out, " {} of {} |", mine.iter().filter(|r| right(r)).count(), mine.len());
        }
        out.push('\n');
    }

    let short = rows.iter().filter(|r| r.top.is_none()).count();
    let lengths = |n: &str| {
        let mut v: Vec<f64> = of(n).iter().filter(|r| r.top.is_some()).map(|r| r.ms).collect();
        v.sort_by(f64::total_cmp);
        v.get(v.len() / 2).copied().unwrap_or(0.0)
    };
    let _ = writeln!(out, "\n## What was left out\n\n* {void}");
    let _ = writeln!(out, "* {short} of {} planted stalls not counted (void round, or shorter than 100 ms)", rows.len());
    let medians: Vec<String> = names.iter().map(|n| format!("{n} {:.0} ms", lengths(n))).collect();
    let _ = writeln!(out, "* Middle length of the counted stalls: {}", medians.join(", "));
    let troubles: BTreeSet<String> = rounds
        .iter()
        .filter(|r| !r.trouble.is_empty())
        .map(|r| format!("* {} in {} {}: {}", r.contestant, r.cause.key(), r.seed, r.trouble.replace(['\n', '\r', '|'], " ").chars().take(300).collect::<String>()))
        .collect();
    if !troubles.is_empty() {
        let _ = writeln!(out, "\n## Trouble\n\n{}", troubles.into_iter().take(40).collect::<Vec<_>>().join("\n"));
    }
    out
}

fn median(v: &mut [f64]) -> f64 {
    v.sort_by(f64::total_cmp);
    match v.len() {
        0 => f64::NAN,
        n if n % 2 == 1 => v[n / 2],
        n => (v[n / 2 - 1] + v[n / 2]) / 2.0,
    }
}

/// `blocks`: one line per measured block: rep, contestant, job_ms, seconds, cpu_ms, memory_mb,
/// written_mb, buffers_mb. The blocks named "nobody" are the yardstick of their rep.
pub fn cost(files: &[Vec<Json>]) -> String {
    let mut per: BTreeMap<String, Vec<(f64, &Json)>> = BTreeMap::new();
    for blocks in files {
        let reps: BTreeSet<i64> = blocks.iter().map(|b| b.get("rep").int()).collect();
        for rep in reps {
            let here: Vec<&Json> = blocks.iter().filter(|b| b.get("rep").int() == rep && b.get("trouble").is_null()).collect();
            let mut plain: Vec<f64> = here.iter().filter(|b| b.get("contestant").str() == "nobody").map(|b| b.get("job_ms").num()).collect();
            if plain.is_empty() {
                continue;
            }
            let plain = plain.iter_mut().map(|x| *x).sum::<f64>() / plain.len() as f64;
            for b in here {
                let slower = 100.0 * (b.get("job_ms").num() / plain.max(0.001) - 1.0);
                per.entry(b.get("contestant").str().to_string()).or_default().push((slower, b));
            }
        }
    }
    let mut out = String::from(
        "# What it costs while running\n\nRules: docs/CONTEST.md. Middle values over all blocks; slowdown compares with blocks without any recorder.\n\n\
         | | blocks | processor time, % of one core | own memory | kernel buffers | written | slowdown of a fixed job (middle half of the blocks) |\n|---|---:|---:|---:|---:|---:|---:|\n",
    );
    let mut cpu_of: BTreeMap<String, (f64, f64)> = BTreeMap::new();
    for (name, v) in &mut per {
        let take = |f: &dyn Fn(&Json) -> f64| median(&mut v.iter().map(|(_, b)| f(b)).collect::<Vec<_>>());
        let cpu = take(&|b| b.get("cpu_ms").num() / (10.0 * b.get("seconds").num().max(0.001)));
        let memory = take(&|b| b.get("memory_mb").num());
        let buffers = take(&|b| b.get("buffers_mb").num());
        let written = take(&|b| b.get("written_mb").num() * 60.0 / b.get("seconds").num().max(0.001));
        let mut slow: Vec<f64> = v.iter().map(|(s, _)| *s).collect();
        let middle = median(&mut slow);
        let at = |q: f64| slow[((slow.len() - 1) as f64 * q).round() as usize];
        cpu_of.insert(name.clone(), (cpu, middle));
        let _ = writeln!(
            out,
            "| {name} | {} | {cpu:.2} | {memory:.0} MB | {buffers:.0} MB | {written:.2} MB per minute | {middle:+.2}% ({:+.2} to {:+.2}) |",
            v.len(),
            at(0.25),
            at(0.75)
        );
    }
    if let Some(us) = cpu_of.get("lagcam") {
        for rival in ["wtfis-default", "stut-default"] {
            if let Some(them) = cpu_of.get(rival) {
                let says = match (us.0 < them.0, us.1 < them.1) {
                    (true, true) => "LagCam cheaper in both",
                    (true, false) => "LagCam cheaper in processor time, not in slowdown",
                    (false, true) => "LagCam cheaper in slowdown, not in processor time",
                    _ => "LagCam not cheaper",
                };
                let _ = writeln!(out, "\n* R2 against **{rival}**: {says} ({:.2}% against {:.2}% of a core; {:+.2}% against {:+.2}% slowdown)", us.0, them.0, us.1, them.1);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(seed: i64, contestant: &str, cause: Cause, top: Outcome) -> Row {
        Row { seed, cause, contestant: contestant.into(), stall: 0, ms: 500.0, top: Some(top), anywhere: false, said: String::new() }
    }

    #[test]
    fn every_cause_weighs_the_same() {
        let mut v: Vec<Row> = (0..9).map(|i| row(i, "a", Cause::Hog, Outcome::Right)).collect();
        v.push(row(0, "a", Cause::Mutex, Outcome::Nothing));
        assert_eq!(share(&v.iter().collect::<Vec<_>>(), right), Some(0.5));
        v.iter_mut().for_each(|r| r.top = None);
        assert_eq!(share(&v.iter().collect::<Vec<_>>(), right), None);
    }

    #[test]
    fn a_lead_comes_with_an_honest_interval() {
        // Always better: no doubt at all.
        let sure: Vec<Row> =
            (0..10).flat_map(|i| [row(i, "a", Cause::Hog, Outcome::Right), row(i, "b", Cause::Hog, Outcome::Nothing)]).collect();
        assert_eq!(lead(&sure, "a", "b", &Cause::ALL), Some((100.0, 100.0, 100.0)));
        // Equally good on average: the interval must contain zero and be wide.
        let even: Vec<Row> = (0..10)
            .flat_map(|i| {
                let (x, y) = if i % 2 == 0 { (Outcome::Right, Outcome::Nothing) } else { (Outcome::Nothing, Outcome::Right) };
                [row(i, "a", Cause::Hog, x), row(i, "b", Cause::Hog, y)]
            })
            .collect();
        let (d, lo, hi) = lead(&even, "a", "b", &Cause::ALL).unwrap();
        assert!(d == 0.0 && lo < -20.0 && hi > 20.0, "{d} {lo} {hi}");
        assert_eq!(lead(&even, "a", "nobody else", &Cause::ALL), None);
    }

    #[test]
    fn cost_compares_within_the_same_rep() {
        let block = |rep: i64, who: &str, job: f64, cpu: f64| {
            Json::obj([
                ("rep", rep.into()),
                ("contestant", who.into()),
                ("job_ms", job.into()),
                ("seconds", 10.0.into()),
                ("cpu_ms", cpu.into()),
                ("memory_mb", 5.0.into()),
                ("trouble", Json::Null),
            ])
        };
        // The second rep ran on a computer that was twice as slow; that is not the contestant's doing.
        let blocks = vec![
            block(0, "nobody", 1000.0, 0.0),
            block(0, "lagcam", 1010.0, 5.0),
            block(0, "wtfis-default", 1100.0, 500.0),
            block(1, "nobody", 2000.0, 0.0),
            block(1, "lagcam", 2020.0, 5.0),
            block(1, "wtfis-default", 2200.0, 500.0),
        ];
        let text = cost(&[blocks]);
        assert!(text.contains("| lagcam | 2 | 0.05 | 5 MB | 0 MB | 0.00 MB per minute | +1.00%"), "{text}");
        assert!(text.contains("| wtfis-default | 2 | 5.00 |") && text.contains("+10.00%"), "{text}");
        assert!(text.contains("R2 against **wtfis-default**: LagCam cheaper in both"), "{text}");
    }
}
