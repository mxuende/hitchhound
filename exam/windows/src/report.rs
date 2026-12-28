//! From scored rounds to the tables of the summary. Everything that counts is computed here, on any
//! computer, from the raw results.

use crate::contestants::{Contestant, Family, CONTROL};
use crate::json::Json;
use crate::plan::{Cause, PLANTED_MS, STALL_MS};
use crate::rng::Rng;
use crate::score::{Outcome, Round, Row};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write;

/// The causes WTFIsStalling is built for.
const SHARED: [Cause; 5] = [Cause::Hog, Cause::HighBurst, Cause::ChildSwarm, Cause::DiskFlood, Cause::Memory];

/// Share of `good` rows among the valid ones, every cause with the same weight. None without data.
/// Causes added after the first results move no comparison: they have no part here.
fn share(rows: &[&Row], good: impl Fn(&Row) -> bool) -> Option<f64> {
    let mut causes: BTreeMap<Cause, (f64, f64)> = BTreeMap::new();
    for r in rows.iter().filter(|r| r.top.is_some() && r.cause.compared()) {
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
        let smooth = ran && !(0..r.planned).any(|i| r.froze(i, STALL_MS));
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

/// The pass lines of docs/DESIGN.md, counted over all stalls that are not void.
fn lines_of_design(rows: &[&Row], out: &mut String) {
    let real: Vec<&&Row> = rows.iter().filter(|r| r.top.is_some()).collect();
    let count = |f: &dyn Fn(&Row) -> bool| real.iter().filter(|r| f(r)).count();
    // A wrong answer is wrong whoever is there; only for silence it matters.
    let (total, all) = (real.len(), count(&|r| !r.alone));
    let named = count(&|r| r.top != Some(Outcome::Nothing));
    let wrong = count(&|r| r.result() == "WRONG");
    let innocent = count(&|r| r.top == Some(Outcome::Innocent));
    // Void excuses a freeze that did not work, never a false accusation.
    let in_void = rows.iter().filter(|r| r.top.is_none() && !r.accused.is_empty()).count();
    let unsure = count(&|r| r.top == Some(Outcome::Nothing) && !r.alone);
    let unsure_total = count(&|r| r.top == Some(Outcome::Nothing));
    let missed = count(&|r| r.result() == "not noticed" && !r.alone);
    let left = count(&|r| r.result() == "left alone" && !r.alone);
    let missed_total = count(&|r| r.result() == "not noticed");
    let own = count(&|r| r.cause.own_fault() && !r.alone);
    let own_right = count(&|r| r.cause.own_fault() && !r.alone && right(r));
    let own_wrong = count(&|r| r.cause.own_fault() && r.result() == "WRONG");
    let mut after: Vec<f64> = real.iter().filter_map(|r| r.after_ms).collect();
    after.sort_by(f64::total_cmp);
    let share = |n: usize, of: usize| if of == 0 { "-".into() } else { format!("{:.1}%", 100.0 * n as f64 / of as f64) };
    // The freezes of one round are alike, so they are one case together.
    let separate = |c: Cause| real.iter().filter(|r| r.cause == c && (!r.alone || c.lonely())).map(|r| r.seed).collect::<BTreeSet<_>>().len();
    let fewest = Cause::ALL.into_iter().map(separate).min().unwrap_or(0);
    let says = |ok: bool| if ok { "holds" } else { "**FAILS**" };
    let _ = writeln!(out, "## LagCam against the lines of docs/DESIGN.md\n");
    let _ = writeln!(out, "| line | result | |\n|---|---|---|");
    let _ = writeln!(out, "| A1 a named cause is right: at least 99% | {} of {named} right or right in kind, {wrong} wrong | {} |", named - wrong, says(named > 0 && wrong * 100 <= named));
    let _ = writeln!(out, "| A2 innocent programs named: 0 | {innocent}, and in {in_void} void freezes | {} |", says(innocent + in_void == 0));
    let _ = writeln!(out, "| A3 no answer: at most 20% | {unsure} of {all} ({}), of these not even noticed: {missed}, seen but not looked into: {left}; with nobody there as well: {unsure_total} of {total} ({}), not noticed {missed_total} | {} |", share(unsure, all), share(unsure_total, total), says(unsure * 5 <= all));
    let _ = writeln!(out, "| A4 own fault said so: at least 95%, never somebody else | {own_right} of {own} ({}), {own_wrong} wrong | {} |", share(own_right, own), says(own > 0 && own_wrong == 0 && own_right * 100 >= own * 95));
    if let Some(last) = after.last() {
        let middle = after[after.len() / 2];
        let _ = writeln!(out, "| A5 verdict at most 2 s after the freeze | middle {middle:.0} ms, longest {last:.0} ms | {} |", says(*last <= 2_000.0));
    }
    let ours: Vec<f64> = real.iter().map(|r| r.ours_ms).filter(|x| *x > 0.0).collect();
    let _ = writeln!(out, "| no time booked on our own program | {} of {total}, the most {:.0} ms | {} |", ours.len(), ours.iter().fold(0.0, |a: f64, b| a.max(*b)), says(ours.is_empty()));
    let _ = writeln!(out, "| separate cases per cause: at least 10 | {fewest} for the rarest | {} |\n", says(fewest >= 10));
    let _ = writeln!(out, "| cause | right | kind only | not sure | left alone | not noticed | WRONG | of these innocent | nobody there: right / not sure / left alone / not noticed / WRONG | all together | separate cases | void | verdict after, middle and longest ms |\n|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|");
    for c in Cause::ALL {
        let mine: Vec<&&Row> = rows.iter().filter(|r| r.cause == c).collect();
        if mine.is_empty() {
            continue;
        }
        let _ = write!(out, "| {} |", c.key());
        let mut after: Vec<f64> = mine.iter().filter(|r| r.top.is_some()).filter_map(|r| r.after_ms).collect();
        after.sort_by(f64::total_cmp);
        for word in ["right", "kind only", "not sure", "left alone", "not noticed", "WRONG", "innocent"] {
            let is = |r: &&&&Row| !r.alone && (r.result() == word || word == "innocent" && r.top == Some(Outcome::Innocent));
            let _ = write!(out, " {} |", mine.iter().filter(is).count());
        }
        let alone = |word: &str| mine.iter().filter(|r| r.alone && r.result() == word).count();
        let _ = write!(out, " {} / {} / {} / {} / {} |", alone("right") + alone("kind only"), alone("not sure"), alone("left alone"), alone("not noticed"), alone("WRONG"));
        let void = mine.iter().filter(|r| r.top.is_none()).count();
        let _ = write!(out, " {} | {} | {void} |", mine.len() - void, separate(c));
        let _ = write!(out, " {:.0}, {:.0} |", after.get(after.len() / 2).unwrap_or(&0.0), after.last().unwrap_or(&0.0));
        out.push('\n');
    }
    out.push('\n');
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

    if names.contains(&"lagcam") {
        lines_of_design(&of("lagcam"), &mut out);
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
    let _ = writeln!(out, "* {short} of {} planted stalls not counted (void round, or shorter than {PLANTED_MS:.0} ms)", rows.len());
    for (void, title) in [(true, "Innocent programs named in void freezes (they count against A2)"), (false, "Innocent programs named for another piece of a counted freeze (to be looked at, not counted)")] {
        let mut all = rows.iter().filter(|r| r.top.is_none() == void).flat_map(|r| r.accused.iter().map(move |a| (r, a))).peekable();
        let none = if all.peek().is_none() { " none" } else { "" };
        let _ = writeln!(out, "* {title}:{none}");
        for (r, a) in all {
            let _ = writeln!(out, "  * {} {} {} freeze {}, {:.0} ms: {}", r.contestant, r.seed, r.cause.key(), r.stall + 1, r.ms, a.replace(['\n', '\r', '|'], " "));
        }
    }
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
        Row { seed, cause, contestant: contestant.into(), stall: 0, ms: 500.0, top: Some(top), anywhere: false, said: String::new(), hand: true, noticed: true, left_alone: false, after_ms: None, alone: false, ours_ms: 0.0, accused: vec![] }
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
    fn the_design_lines_can_fail() {
        let table = |v: Vec<Row>| {
            let mut s = String::new();
            lines_of_design(&v.iter().collect::<Vec<_>>(), &mut s);
            s
        };
        let good = |c| (0..10).map(move |i| row(i, "lagcam", c, Outcome::Right));
        let all: Vec<Row> = Cause::ALL.into_iter().flat_map(good).collect();
        assert!(!table(all.clone()).contains("FAILS"), "{}", table(all));
        let mut one_wrong = all.clone();
        one_wrong[0].top = Some(Outcome::Innocent);
        let t = table(one_wrong);
        assert_eq!(t.matches("FAILS").count(), 1, "{t}"); // 1 in 150 is under 1%, but an innocent never passes
        // Silence with nobody there is no failure, but it is shown and stays in the total. A wrong
        // answer with nobody there is a failure like any other.
        let mut alone = all.clone();
        alone.extend((10..40).map(|i| Row { alone: true, noticed: false, ..row(i, "lagcam", Cause::Hog, Outcome::Nothing) }));
        let t = table(alone.clone());
        assert!(!t.contains("FAILS") && t.contains("| 0 / 0 / 0 / 30 / 0 | 40 | 10 | 0 |") && t.contains("not noticed 30 |"), "{t}");
        alone.last_mut().unwrap().top = Some(Outcome::Innocent);
        assert!(table(alone).contains("innocent programs named: 0 | 1, and in 0 void freezes | **FAILS**"));
        // A void freeze is no excuse for a false accusation.
        let mut void = all.clone();
        void.push(Row { top: None, accused: vec!["decoy".into()], ..row(99, "lagcam", Cause::Hog, Outcome::Nothing) });
        let t = table(void);
        assert!(t.contains("named: 0 | 0, and in 1 void freezes | **FAILS**") && t.matches("FAILS").count() == 1, "{t}");
        let mut booked = all.clone();
        booked[3].ours_ms = 32.0;
        assert!(table(booked).contains(&format!("our own program | 1 of {}, the most 32 ms | **FAILS**", all.len())));
        // Seen but not looked into: no answer either, and it counts as such.
        let mut left = all.clone();
        left.iter_mut().step_by(3).for_each(|r| (r.top, r.noticed, r.left_alone) = (Some(Outcome::Nothing), false, true));
        let t = table(left);
        assert!(t.contains("not even noticed: 0, seen but not looked into: 110;") && t.contains("| A3 no answer: at most 20% | 110 of 330 (33.3%)"), "{t}");
        // The two freezes of a round are one case.
        let mut pairs = all.clone();
        pairs.iter_mut().for_each(|r| (r.seed, r.stall) = (r.seed / 2, r.seed as usize % 2));
        assert!(table(pairs).contains("5 for the rarest | **FAILS**"));
        let mut few = all;
        few.retain(|r| r.cause != Cause::Mutex || r.seed == 0);
        assert!(table(few).contains("1 for the rarest | **FAILS**"));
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
