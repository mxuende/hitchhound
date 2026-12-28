//! Reads what a contestant wrote and sorts it into the boxes of docs/CONTEST.md. No Windows in
//! here, so all of it is tested on any computer, and old results can be scored again.

use crate::contestants::{Contestant, Family};
use crate::json::Json;
use crate::plan::{Cause, ALONE_MS, PLANTED_MS, STALL_MS};
use std::path::Path;

/// Where the top finding ends up. Order matters: the best one of several counts.
#[derive(Clone, Copy, PartialEq, Eq, Debug, PartialOrd, Ord)]
pub enum Outcome {
    Right,
    Middle,
    Kind,
    Other,
    Nothing,
    VictimBlamed,
    Innocent,
}
use Outcome::*;

impl Outcome {
    pub const ALL: [Outcome; 7] = [Right, Middle, Kind, Innocent, VictimBlamed, Other, Nothing];
    pub fn text(self) -> &'static str {
        match self {
            Right => "right",
            Middle => "middleman",
            Kind => "kind only",
            Innocent => "innocent",
            VictimBlamed => "victim wrongly blamed",
            Other => "other cause",
            Nothing => "nothing",
        }
    }
}

struct Member {
    role: String,
    part: String,
    name: String,
    pids: Vec<i64>,
}

/// One planted stall and what the contestant made of it.
#[derive(Clone, Debug)]
pub struct Row {
    pub seed: i64,
    pub cause: Cause,
    pub contestant: String,
    pub stall: usize,
    pub ms: f64,
    /// The top finding; None if the stall is void.
    pub top: Option<Outcome>,
    pub anywhere: bool,
    /// The answer in the contestant's own words, shortened.
    pub said: String,
    /// Somebody was moving the mouse.
    pub hand: bool,
    /// Nobody had touched the computer for `ALONE_MS` before, and nobody did until the end.
    pub alone: bool,
    /// How much of the lost time the contestant books on itself.
    pub ours_ms: f64,
    /// The contestant wrote anything at all about this stall.
    pub noticed: bool,
    /// It says that it saw the stall and why it did not look into it.
    pub left_alone: bool,
    /// From the end of the stall to the verdict, if the contestant says so.
    pub after_ms: Option<f64>,
    /// Innocent programs it named for any piece of this stall, without the answer that is scored. In a
    /// void stall nothing is scored, so there they are all here.
    pub accused: Vec<String>,
}

impl Row {
    /// In one word, for sorting the misses.
    pub fn result(&self) -> &'static str {
        match self.top {
            None => "void",
            Some(Right) => "right",
            Some(Kind) => "kind only",
            Some(Nothing) if self.left_alone => "left alone",
            Some(Nothing) if !self.noticed => "not noticed",
            Some(Nothing) => "not sure",
            Some(_) => "WRONG",
        }
    }
}

struct Answer {
    top: Outcome,
    anywhere: bool,
    said: String,
    noticed: bool,
    left_alone: bool,
    after_ms: Option<f64>,
    ours_ms: f64,
    /// Every verdict on any piece of the stall that names an innocent program, the scored one included.
    accused: Vec<String>,
}

/// How LagCam's reasons for this begin.
const LEFT_ALONE: &str = "seen, not looked into:";

fn silent() -> Answer {
    Answer { top: Nothing, anywhere: false, said: String::new(), noticed: false, left_alone: false, after_ms: None, ours_ms: 0.0, accused: Vec::new() }
}

fn short(s: &str) -> String {
    let one_line = s.split_whitespace().collect::<Vec<_>>().join(" ");
    one_line.chars().take(4_000).collect()
}

/// One round as it was recorded, with the contestant's own files.
pub struct Round {
    pub seed: i64,
    pub cause: Cause,
    pub contestant: String,
    pub trouble: String,
    pub planned: usize,
    pub hand: bool,
    /// When somebody touched mouse or keyboard.
    touched: Vec<i64>,
    freq: f64,
    pub silences: Vec<Silence>,
    /// Accusations of innocent programs outside every silence of the victim.
    pub false_alarms: usize,
    answers: Vec<Answer>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Silence {
    pub planned: Option<usize>,
    pub from: i64,
    pub to: i64,
    pub ms: f64,
    /// How long the same would have taken undisturbed, if that is known. Else 0.
    alone_ms: f64,
    /// A window of somebody else, not of a contestant, was in front of the victim when it began.
    behind: bool,
}

struct Scene<'a> {
    cause: Cause,
    freq: f64,
    clock: (i64, i64),
    cast: Vec<Member>,
    silences: &'a [Silence],
}

impl Scene<'_> {
    /// Which parts of the play a text names. The invented names occur nowhere else.
    fn named<'a>(&'a self, text: &str) -> Vec<&'a str> {
        let text = text.to_lowercase();
        self.cast.iter().filter(|m| text.contains(&m.name)).map(|m| m.part.as_str()).collect()
    }
    /// The text with every invented name followed by its role in the play.
    fn explained(&self, text: &str) -> String {
        self.cast.iter().fold(text.to_string(), |t, m| t.replace(&m.name, &format!("{}[{}]", m.name, m.role)))
    }
    fn names_culprit(&self, text: &str) -> bool {
        self.named(text).contains(&"culprit")
    }
    fn part_of(&self, name: &str, pid: i64) -> Option<&str> {
        let by_name = self.named(name).first().copied();
        by_name.or_else(|| self.cast.iter().find(|m| pid > 0 && m.pids.contains(&pid)).map(|m| m.part.as_str()))
    }
    fn after(&self, t: i64, ms: f64) -> i64 {
        t + (ms * self.freq / 1000.0) as i64
    }
    /// Nothing planted or real was going on in the victim around this time.
    fn quiet(&self, from: i64, to: i64) -> bool {
        !self.silences.iter().any(|s| from <= self.after(s.to, 500.0) && to >= self.after(s.from, -200.0))
    }
    /// The part under which the frozen program itself is listed.
    fn frozen(&self) -> &'static str {
        if self.cause.own_fault() {
            "culprit"
        } else {
            "victim"
        }
    }
    fn takes_processors(&self) -> bool {
        matches!(self.cause.plain(), Cause::Hog | Cause::HighBurst | Cause::ChildSwarm)
    }
}

fn by_part(part: &str) -> Outcome {
    match part {
        "culprit" => Right,
        "middle" => Middle,
        "victim" => VictimBlamed,
        _ => Innocent,
    }
}

pub fn read_round(dir: &Path) -> Result<Round, String> {
    let text = std::fs::read_to_string(dir.join("round.json")).map_err(|e| format!("{}: {e}", dir.display()))?;
    let j = Json::parse(&text)?;
    let name = j.get("contestant").str();
    let files = Contestant::parse(name).ok_or_else(|| format!("unknown contestant {name}"))?.answer_files(dir);
    score(&j, &files)
}

type Answers = (Vec<Answer>, usize);
type Found = dyn Fn(usize) -> Option<Silence>;

/// `files`: what the contestant wrote, one text per file.
pub fn score(j: &Json, files: &[String]) -> Result<Round, String> {
    let cause = Cause::parse(j.get("cause").str()).ok_or("unknown cause")?;
    let contestant = j.get("contestant").str().to_string();
    let family = Contestant::parse(&contestant).ok_or("unknown contestant")?.family;
    let silence = |s: &Json| Silence {
        planned: (!s.get("planned").is_null()).then(|| s.get("planned").int() as usize),
        from: s.get("from_qpc").int(),
        to: s.get("to_qpc").int(),
        ms: s.get("ms").num(),
        alone_ms: s.get("alone_ms").num(),
        behind: s.get("behind").bool(),
    };
    let silences: Vec<Silence> = j.get("silences").arr().iter().map(silence).collect();
    let member = |m: &Json| Member {
        role: m.get("role").str().into(),
        part: m.get("part").str().into(),
        name: m.get("name").str().to_lowercase(),
        pids: m.get("pids").arr().iter().map(Json::int).chain([m.get("pid").int()]).filter(|p| *p > 0).collect(),
    };
    let scene = Scene {
        cause,
        freq: j.get("freq").num().max(1.0),
        clock: (j.get("clock").get("qpc").int(), j.get("clock").get("ms_of_day").int()),
        cast: j.get("cast").arr().iter().map(member).filter(|m| !m.name.is_empty()).collect(),
        silences: &silences,
    };
    let planned = j.get("stalls").int().clamp(0, 1000) as usize;
    let list = silences.clone();
    // One planned stall can come in pieces; the longest is the one that is asked about.
    let of = move |i: usize| longest(&list, i);
    let (answers, false_alarms) = match family {
        Family::Lagcam => lagcam(&scene, files, planned, &of),
        Family::Stut => stuttometer(&scene, files, planned, &of),
        Family::Wtfis => wtfis(&scene, files, planned, &of),
        Family::Nobody => ((0..planned).map(|_| silent()).collect(), 0),
    };
    let trouble = j.get("trouble").str().to_string();
    // The round begins with one move of the mouse, see `to_front` in victim.rs.
    let touched = ["start_qpc", "mouse_qpc"].iter().flat_map(|k| match j.get(k) { Json::Arr(v) => v.clone(), Json::Null => vec![], one => vec![one.clone()] }).map(|t| t.int()).collect();
    Ok(Round { seed: j.get("seed").int(), cause, contestant, trouble, planned, hand: j.get("hand").bool(), touched, freq: j.get("freq").num().max(1.0), silences, false_alarms, answers })
}

fn lagcam(s: &Scene, files: &[String], planned: usize, of: &Found) -> Answers {
    let (lines, others): (Vec<Json>, Vec<Json>) =
        files.iter().flat_map(|f| f.lines()).filter_map(|l| Json::parse(l).ok()).partition(|j| j.get("t").str() == "stall");
    let times = |j: &Json| (j.get("from_qpc").int(), j.get("to_qpc").int());
    let judge = |j: &Json| {
        let top = match j.get("culprit").str() {
            _ if j.get("sure").str() == "Unsure" => Nothing,
            "itself" if s.part_of("", j.get("victim").get("pid").int()) != Some(s.frozen()) => Innocent,
            "itself" => by_part(s.frozen()),
            // A program that is not even in the play is innocent.
            "program" => s.part_of(j.get("name").str(), j.get("pid").int()).map_or(Innocent, by_part),
            "network" if s.cause.plain() == Cause::SlowNet || s.cause == Cause::DeadFolder => Right,
            "system" if s.cause == Cause::DeadFolder => Kind,
            // It may say who took the most. Then that has to be the culprit.
            "memory" if s.cause.plain() == Cause::Memory => match j.get("name").str() {
                // Whoever took it is gone when the victim freezes.
                "" if s.cause.after_shortage() => Right,
                "" => Kind,
                name => s.part_of(name, 0).map_or(Innocent, by_part),
            },
            // Whoever starts does wait for the disk; only it reads for itself.
            "slow_disk" if matches!(s.cause, Cause::DiskFlood | Cause::ColdStart | Cause::ColdStartScan) => Kind,
            "unknown" | "" => Nothing,
            // No scene has an add-on, a slow driver or anything else we may not know yet.
            _ => Other,
        };
        let mut all = String::new();
        ["name", "chain", "shares"].iter().for_each(|k| j.get(k).all_text(&mut all));
        // In its own fault the victim is the start of every chain; being listed there is no answer.
        Answer { top, anywhere: top == Right || !s.cause.own_fault() && s.names_culprit(&all), said: short(&s.explained(&in_words(j))), noticed: true, left_alone: false, after_ms: Some(j.get("verdict_after_ms").num()), ours_ms: ours(j), accused: Vec::new() }
    };
    let answer = |i: usize| {
        let Some(gap) = of(i) else { return silent() };
        let mine = |j: &&Json| {
            let (from, to) = times(j);
            from < gap.to && to > gap.from && s.part_of("", j.get("victim").get("pid").int()) == Some(s.frozen())
        };
        // Why it passed something over, if it says so.
        let passed_over = || -> String {
            let near = |j: &&Json| times(j).0 < s.after(gap.to, 500.0) && times(j).1 > gap.from;
            others.iter().filter(near).map(|j| format!("{}: {}{} ", j.get("t").str(), j.get("why").str(), j.get("text").str())).collect()
        };
        // No word about the victim, but about another window that stood still at the same time: the
        // reader sees that verdict, so it counts. "Itself" then blames that other program.
        let another = |j: &&Json| times(j).0 < gap.to && times(j).1 > gap.from;
        let left_alone = others.iter().filter(mine).any(|j| j.get("why").str().starts_with(LEFT_ALONE));
        // A stall can come in pieces, and each may have got its own verdict.
        let any_piece = |j: &&Json| s.silences.iter().any(|p| p.planned == Some(i) && times(j).0 < p.to && times(j).1 > p.from);
        let accused = lines.iter().filter(any_piece).map(judge).filter(|a| a.top == Innocent).map(|a| a.said).collect();
        let top = lines.iter().find(mine).or_else(|| lines.iter().find(another)).map_or_else(|| Answer { said: short(&passed_over()), left_alone, ..silent() }, judge);
        Answer { accused, ..top }
    };
    let alarms = lines.iter().filter(|j| s.quiet(times(j).0, times(j).1) && judge(j).top == Innocent).count();
    ((0..planned).map(answer).collect(), alarms)
}

/// Time that LagCam books on itself. It must cost nothing, so any is a finding.
fn ours(j: &Json) -> f64 {
    let ours = |l: &&Json| ["lagcam", "hitchhound"].iter().any(|n| l.get("name").str().to_lowercase().starts_with(n));
    j.get("shares").arr().iter().filter(ours).fold(0.0, |a, l| a + l.get("ms").num())
}

/// A line of LagCam's log in short: culprit, certainty, chain, shares.
fn in_words(j: &Json) -> String {
    let link = |l: &Json| format!("{} -{} {:.0}-> {}", l.get("who").str(), l.get("how").str(), l.get("took_ms").num(), l.get("on").str());
    let share = |l: &Json| format!("{} {} {:.0}", l.get("kind").str(), l.get("name").str(), l.get("ms").num());
    let list = |k: &str, f: &dyn Fn(&Json) -> String| j.get(k).arr().iter().take(8).map(f).collect::<Vec<_>>().join(", ");
    format!(
        "[{}] {} {}, {}, {} | chain: {} | shares: {} | by {}, {:.0} ms, lost {}, {}",
        j.get("victim").get("name").str(),
        j.get("culprit").str(),
        j.get("name").str(),
        j.get("sure").str(),
        j.get("how").str(),
        list("chain", &link),
        list("shares", &share),
        j.get("by").str(),
        j.get("took_ms").num(),
        j.get("recording").get("lost").int(),
        ["look_after_ms", "saved_ms", "helper_ms", "helper_cpu_ms", "steps_ms", "questions_removed", "questions_kept", "free", "memory", "closer", "why"]
            .iter()
            .filter(|k| !j.get(k).is_null())
            .map(|k| format!("{k} {}", j.get(k).to_string().chars().take(if *k == "why" { 2_000 } else { 200 }).collect::<String>()))
            .collect::<Vec<_>>()
            .join(" ")
    )
}

fn stuttometer(s: &Scene, files: &[String], planned: usize, of: &Found) -> Answers {
    let reports: Vec<Json> = files.iter().filter_map(|f| Json::parse(f).ok()).filter(|j| !j.get("trigger").is_null()).collect();
    let time = |j: &Json| j.get("trigger").get("trigger_timestamp_qpc").int();
    // For its own fault the victim's presence in the evidence proves nothing; only blame counts.
    let in_evidence = |j: &Json| {
        let (mut text, mut pids) = (String::new(), Vec::new());
        j.all_text(&mut text);
        j.all_pids(&mut pids);
        !s.cause.own_fault() && (s.names_culprit(&text) || pids.iter().any(|p| s.part_of("", i64::from(*p)) == Some("culprit")))
    };
    let judge = |j: &Json| {
        let a = j.get("attribution");
        let first = j.get("diagnoses").arr().iter().min_by_key(|d| d.get("rank").int()).unwrap_or(&Json::Null);
        let guess = first.get("hypothesis").str();
        let part = s.part_of(a.get("process").str(), a.get("pid").int());
        let top = match (guess, part) {
            ("insufficient_evidence" | "", _) if part != Some("culprit") || s.cause.own_fault() => Nothing,
            (_, Some("culprit")) => Right,
            _ if in_evidence(first) => Right,
            ("disk_io_stall", _) if s.cause == Cause::DiskFlood => Kind,
            ("page_fault_stall" | "low_memory_working_set_trim_stall" | "virtual_memory_allocation_stall", _)
                if s.cause.plain() == Cause::Memory =>
            {
                Kind
            }
            (_, Some(p)) => by_part(p),
            ("context_switch_interference", None) if a.get("pid").int() > 4 => Innocent,
            ("context_switch_interference", None) if s.takes_processors() => Kind,
            _ => Other,
        };
        let said = format!("{} pid {}: {guess}, {}", a.get("process").str(), a.get("pid").int(), first.get("summary").str());
        Answer { top, anywhere: top == Right || in_evidence(j.get("diagnoses")), said: short(&said), noticed: true, left_alone: false, after_ms: None, ours_ms: 0.0, accused: Vec::new() }
    };
    let answer = |i: usize| {
        let Some(gap) = of(i) else { return silent() };
        let near = |j: &&Json| time(j) >= s.after(gap.from, -50.0) && time(j) <= s.after(gap.to, 500.0);
        let found: Vec<Answer> = reports.iter().filter(near).map(judge).collect();
        let anywhere = found.iter().any(|f| f.anywhere);
        found.into_iter().min_by_key(|f| f.top).map_or_else(silent, |f| Answer { anywhere, ..f })
    };
    let alarms = reports.iter().filter(|j| s.quiet(time(j), time(j)) && judge(j).top == Innocent).count();
    ((0..planned).map(answer).collect(), alarms)
}

const EVENT_LOG: &str = "EVENT LOG (chronological)";

/// The paragraphs of WTFIsStalling's event log: time of day in ms, and text.
fn paragraphs(report: &str) -> Vec<(i64, String)> {
    let log = report.split_once(EVENT_LOG).map_or("", |x| x.1);
    let mut out: Vec<(i64, String)> = Vec::new();
    for l in log.lines() {
        let time = l.strip_prefix('[').and_then(|r| r.split_once(']')).and_then(|(t, _)| {
            let n: Vec<i64> = t.split([':', '.']).map(|x| x.parse::<u32>().ok().map(i64::from)).collect::<Option<_>>()?;
            (n.len() == 4).then(|| ((n[0] * 60 + n[1]) * 60 + n[2]) * 1000 + n[3])
        });
        match (time, out.last_mut()) {
            (Some(t), _) => out.push((t, l.to_string())),
            (None, Some((_, text))) => {
                text.push('\n');
                text.push_str(l);
            }
            _ => {}
        }
    }
    out
}

/// The first finding of the RESULT: weight (LOW, MEDIUM, HIGH), title, evidence.
fn first_finding(result: &str) -> Option<(String, String, String)> {
    let mut lines = result.lines().skip_while(|l| !l.trim_start().starts_with("1. ["));
    let (weight, title) = lines.next()?.trim_start().strip_prefix("1. [")?.split_once(']')?;
    let evidence: Vec<&str> = lines.take_while(|l| !l.trim_start().starts_with("What to try")).map(str::trim).collect();
    Some((weight.trim().into(), title.trim().into(), evidence.join(" ")))
}

/// What a paragraph says about causes: its verdict, who woke the waiting program, who had the
/// processor. Not whose waiting it describes.
fn blamed_in(paragraph: &str) -> String {
    let mut out = String::new();
    // Long lines are wrapped: what is indented deeper belongs to the line above.
    let mut whole: Vec<String> = Vec::new();
    for l in paragraph.lines() {
        let t = l.trim_start();
        match whole.last_mut() {
            Some(last) if l.len() - t.len() > 4 => {
                last.push(' ');
                last.push_str(t);
            }
            _ => whole.push(t.to_string()),
        }
    }
    for t in whole {
        if t.starts_with("VERDICT") {
            out.push_str(&t);
        } else if t.starts_with("Kept waiting") {
            out.push_str(["woken by ", " while "].iter().find_map(|w| t.split_once(w)).map_or("", |x| x.1));
        } else if t.contains("look inside the app") {
            out.push_str("look inside the app");
        }
        out.push('\n');
    }
    out
}

fn wtfis(s: &Scene, files: &[String], planned: usize, of: &Found) -> Answers {
    let report = files.concat().replace("\r\n", "\n");
    let log = paragraphs(&report);
    let result = report.split_once("\nRESULT").map_or("", |x| x.1).split(EVENT_LOG).next().unwrap_or("");
    let clock = |q: i64| s.clock.1 + ((q - s.clock.0) as f64 * 1000.0 / s.freq) as i64;
    let finding = first_finding(result);
    let title = finding.as_ref().map_or(String::new(), |(w, t, e)| format!("1. [{w}] {t}: {e}"));
    let first = match finding {
        None => Nothing,
        Some((weight, title, evidence)) => {
            // "X - was held up" describes a victim; only who woke it is a hint at a cause.
            let held_up = title.ends_with("was held up");
            let accuses = !held_up && weight != "LOW";
            let named = s.named(if held_up { &evidence } else { &title });
            let low = title.to_lowercase();
            if s.names_culprit(&if held_up { evidence.clone() } else { format!("{title} {evidence}") }) {
                Right
            } else if named.contains(&"middle") {
                Middle
            } else if !accuses {
                Nothing
            } else if named.contains(&"victim") {
                VictimBlamed
            } else if !named.is_empty() || low.contains(".exe") {
                Innocent
            } else if s.cause == Cause::DiskFlood && (low.contains("disk") || low.contains("drive"))
                || s.cause.plain() == Cause::Memory && (low.contains("memory") || low.contains("paging"))
            {
                Kind
            } else {
                Other
            }
        }
    };
    let answer = |i: usize| {
        let Some(gap) = of(i) else { return silent() };
        let (from, to) = (clock(gap.from), clock(gap.to));
        // The key is pressed half a second after the planned end; the stall itself may end later.
        let here = |(t, text): &&(i64, String)| {
            if text.contains("MARK #") {
                *t >= from && *t <= to + 1_500
            } else {
                *t >= from - 200 && *t <= to + 500
            }
        };
        let said: String = log.iter().filter(here).map(|(_, text)| blamed_in(text)).collect();
        let right = s.names_culprit(&said)
            || s.cause.own_fault() && said.contains("look inside the app")
            || s.cause.plain() == Cause::SlowNet && said.to_lowercase().contains("network");
        let top = match first {
            _ if right => Right,
            Nothing if s.named(&said).contains(&"middle") => Middle,
            Nothing if s.takes_processors() && said.contains("saturated") => Kind,
            b => b,
        };
        let whole: String = log.iter().filter(here).map(|(_, t)| t.as_str()).collect();
        Answer {
            top,
            anywhere: top == Right || !s.cause.own_fault() && (s.names_culprit(result) || s.names_culprit(&whole)),
            said: short(&format!("{title} | {said}")),
            noticed: !title.is_empty() || !said.is_empty(),
            left_alone: false,
            after_ms: None,
            ours_ms: 0.0, accused: Vec::new(),
        }
    };
    // Its own stall entries outside every silence of the victim that blame an innocent program.
    let alarm = |(t, text): &&(i64, String)| {
        let inside = s.silences.iter().any(|g| *t >= clock(g.from) - 200 && *t <= clock(g.to) + 500);
        text.contains("STALL #") && !inside && s.named(&blamed_in(text)).contains(&"innocent")
    };
    ((0..planned).map(answer).collect(), log.iter().filter(alarm).count())
}

fn longest(silences: &[Silence], i: usize) -> Option<Silence> {
    silences.iter().filter(|s| s.planned == Some(i)).max_by(|a, b| a.ms.total_cmp(&b.ms)).copied()
}

impl Round {
    /// A program that starts is only to blame if it would have taken nearly as long without the
    /// others. If they held it up as well, nobody can say what the right answer is.
    fn own_doing(&self, i: usize) -> bool {
        longest(&self.silences, i).is_none_or(|s| s.alone_ms <= 0.0 || s.alone_ms >= 0.7 * s.ms)
    }

    /// Nobody waits for a window that somebody else's window covers. Void whatever was answered.
    fn behind(&self, i: usize) -> bool {
        let pieces = self.silences.iter().filter(|s| s.planned == Some(i) && s.ms >= STALL_MS);
        pieces.min_by_key(|s| s.from).is_some_and(|s| s.behind)
    }

    /// Did the victim freeze at planned moment `i`?
    pub fn froze(&self, i: usize, at_least: f64) -> bool {
        self.silences.iter().any(|s| s.planned == Some(i) && s.ms >= at_least)
    }
    /// Nobody near the computer: a program that sleeps then may miss the freeze. Unknown counts as
    /// somebody there.
    fn alone(&self, i: usize) -> bool {
        let Some(s) = longest(&self.silences, i) else { return false };
        let since = s.from - (f64::from(ALONE_MS) * self.freq / 1000.0) as i64;
        !self.touched.is_empty() && !self.touched.iter().any(|t| (since..=s.to).contains(t))
    }

    /// `proven`: the same round without the culprit's doing went smoothly.
    pub fn rows(&self, proven: bool) -> Vec<Row> {
        let counts = |i: usize| proven && self.froze(i, PLANTED_MS) && self.own_doing(i) && !self.behind(i);
        // The scored answer is not said twice. The other contestants have only that one.
        let accused = |i: usize| -> Vec<String> {
            let a = &self.answers[i];
            let mut all = a.accused.clone();
            let scored = a.top == Innocent;
            match all.iter().position(|x| scored && *x == a.said) {
                Some(n) if counts(i) => drop(all.remove(n)),
                None if scored && !counts(i) => all.push(a.said.clone()),
                _ => (),
            }
            all
        };
        let row = |i: usize| Row {
            seed: self.seed,
            cause: self.cause,
            contestant: self.contestant.clone(),
            stall: i,
            ms: longest(&self.silences, i).map_or(0.0, |s| s.ms),
            top: counts(i).then_some(self.answers[i].top),
            accused: accused(i),
            anywhere: self.answers[i].anywhere,
            said: self.answers[i].said.clone(),
            hand: self.hand,
            noticed: self.answers[i].noticed,
            left_alone: self.answers[i].left_alone,
            after_ms: self.answers[i].after_ms,
            alone: self.alone(i),
            ours_ms: self.answers[i].ours_ms,
        };
        (0..self.planned).map(row).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Clock: 10 ticks per ms; tick 0 is 12:00:00.000. The victim froze from second 10 to 11.
    fn round(cause: &str, contestant: &str) -> Json {
        let own = Cause::parse(cause).unwrap().own_fault();
        let (victim, culprit) = if own { ("culprit", "innocent") } else { ("victim", "culprit") };
        Json::parse(&format!(
            r#"{{"seed":1,"cause":"{cause}","contestant":"{contestant}","stalls":1,"freq":10000,"trouble":null,
            "clock":{{"qpc":0,"ms_of_day":43200000}},
            "silences":[{{"planned":0,"from_qpc":100000,"to_qpc":110000,"ms":999.5}}],
            "cast":[{{"part":"{victim}","name":"victimaa","pid":10}},{{"part":"{culprit}","name":"culpriba","pid":20}},
                    {{"part":"middle","name":"middlema","pid":30}},{{"part":"innocent","name":"decoyabc","pid":40}}]}}"#
        ))
        .unwrap()
    }
    fn top(cause: &str, contestant: &str, file: &str) -> (Outcome, bool) {
        let r = score(&round(cause, contestant), &[file.to_string()]).unwrap();
        let row = &r.rows(true)[0];
        (row.top.unwrap(), row.anywhere)
    }

    #[test]
    fn lagcam_is_judged_by_its_own_words() {
        let line = |culprit: &str, name: &str, pid: i64, sure: &str| {
            format!(
                r#"{{"t":"stall","victim":{{"name":"victimaa.exe","pid":10,"tid":1}},"from_qpc":100000,"to_qpc":110000,"culprit":"{culprit}","name":"{name}","pid":{pid},"sure":"{sure}","chain":[{{"who":"victimaa.exe","on":"middlema.exe"}}],"shares":[]}}"#
            )
        };
        let ask = |cause: &str, l: String| top(cause, "lagcam", &l);
        assert_eq!(ask("mutex", line("program", "culpriba.exe", 20, "Certain")), (Right, true));
        assert_eq!(ask("mutex", line("program", "culpriba.exe", 20, "Unsure")).0, Nothing);
        assert_eq!(ask("mutex", line("program", "decoyabc.exe", 40, "Likely")), (Innocent, false));
        assert_eq!(ask("mutex", line("program", "chrome.exe", 77, "Likely")).0, Innocent);
        assert_eq!(ask("chain-2", line("program", "middlema.exe", 30, "Likely")).0, Middle);
        assert_eq!(ask("mutex", line("itself", "victimaa.exe", 10, "Likely")).0, VictimBlamed);
        assert_eq!(ask("own-wait", line("itself", "victimaa.exe", 10, "Likely")).0, Right);
        assert_eq!(ask("own-wait", line("unknown", "", 0, "Likely")), (Nothing, false));
        assert_eq!(ask("slow-net", line("network", "", 0, "Likely")).0, Right);
        assert_eq!(ask("mutex", line("driver", "x.sys", 0, "Likely")).0, Other);
        assert_eq!(ask("mutex", String::new()), (Nothing, false));
        let result = |l: &str| score(&round("mutex", "lagcam"), &[l.to_string()]).unwrap().rows(true)[0].result();
        assert_eq!(result(""), "not noticed");
        assert_eq!(result(&line("unknown", "", 0, "Unsure")), "not sure");
        assert_eq!(result(&line("program", "culpriba.exe", 20, "Likely")), "right");
        for l in [line("program", "middlema.exe", 30, "Likely"), line("driver", "x.sys", 0, "Likely"), line("itself", "", 0, "Likely")] {
            assert_eq!(result(&l), "WRONG");
        }
        let r = score(&round("mutex", "lagcam"), &[line("program", "culpriba.exe", 20, "Likely")]).unwrap().rows(true).remove(0);
        assert!(r.said.contains("culpriba[]") && r.said.contains("middlema[]"), "{}", r.said);
        let skip = r#"{"t":"skip","why":"too young","from_qpc":100000,"to_qpc":110000}"#;
        let r = score(&round("mutex", "lagcam"), &[skip.into()]).unwrap().rows(true).remove(0);
        assert_eq!((r.result(), r.said.as_str()), ("not noticed", "skip: too young"));
        // It saw the freeze and says why it did not look: a box of its own, but only for this window.
        let seen = r#"{"t":"skip","why":"seen, not looked into: memory is nearly gone","victim":{"pid":10},"from_qpc":100000,"to_qpc":110000}"#;
        assert_eq!(result(seen), "left alone");
        assert_eq!(result(&seen.replace(":10}", ":77}")), "not noticed");
        assert_eq!(result(&[seen, &line("program", "culpriba.exe", 20, "Likely")].join("\n")), "right");
        let face = include_str!("../../../crates/face/src/lib.rs");
        assert!(face.matches(&format!("= \"{LEFT_ALONE} ")).count() >= 4, "our program words it differently now");
        // In pieces: the short click after the long silence is not the one that is asked about.
        let mut j = round("mutex", "lagcam").to_string();
        j = j.replace("\"silences\":[", "\"silences\":[{\"planned\":0,\"from_qpc\":120000,\"to_qpc\":120600,\"ms\":60.0},");
        let r = score(&Json::parse(&j).unwrap(), &[line("program", "culpriba.exe", 20, "Likely")]).unwrap().rows(true).remove(0);
        assert_eq!((r.result(), r.ms), ("right", 999.5));
        // The answer to another freeze, or about another window, does not count for this one.
        let l = line("program", "culpriba.exe", 20, "Certain");
        assert_eq!(ask("mutex", l.replace("100000", "80000").replace("110000", "90000")).0, Nothing);
        // Another window stood still at the same time: the reader sees that verdict too.
        assert_eq!(ask("mutex", l.replace("\"pid\":10", "\"pid\":77")).0, Right);
        assert_eq!(ask("mutex", line("itself", "", 0, "Likely").replace("\"pid\":10", "\"pid\":77")).0, Innocent);
        // The victim's own line goes first.
        let two = format!("{}\n{l}", line("program", "decoyabc.exe", 40, "Certain").replace("\"pid\":10", "\"pid\":77"));
        assert_eq!(ask("mutex", two).0, Right);
    }

    #[test]
    fn stuttometer_gets_the_benefit_of_the_doubt() {
        let ask = |cause: &str, guess: &str, process: &str, pid: i64, evidence: i64| {
            let report = format!(
                r#"{{"trigger":{{"trigger_timestamp_qpc":110100}},"attribution":{{"tag":"X","pid":{pid},"process":"{process}"}},
                "diagnoses":[{{"rank":1,"hypothesis":"{guess}","summary":"","evidence":[{{"pid":{evidence}}}]}}]}}"#
            );
            top(cause, "stut-full", &report).0
        };
        assert_eq!(ask("hog", "context_switch_interference", "culpriba.exe", 20, 10), Right);
        assert_eq!(ask("hog", "context_switch_interference", "decoyabc.exe", 40, 10), Innocent);
        assert_eq!(ask("disk-flood", "disk_io_stall", "victimaa.exe", 10, 20), Right);
        assert_eq!(ask("disk-flood", "disk_io_stall", "victimaa.exe", 10, 10), Kind);
        assert_eq!(ask("mutex", "gpu_pipeline_stall", "victimaa.exe", 10, 10), VictimBlamed);
        assert_eq!(ask("own-work", "gpu_pipeline_stall", "victimaa.exe", 10, 10), Right);
        assert_eq!(ask("own-work", "insufficient_evidence", "victimaa.exe", 10, 10), Nothing);
        assert_eq!(ask("mutex", "insufficient_evidence", "Unknown", 0, 0), Nothing);
    }

    fn report(title: &str, evidence: &str, paragraph: &str) -> String {
        format!("WTFIsStalling x\r\n====\r\nRESULT\r\n\r\n  >>> SUSPECT: something\r\n\r\n  WHAT THIS RUN FOUND\r\n\r\n  1. [MEDIUM] {title}\r\n       - {evidence}\r\n     What to try:\r\n       Close it.\r\n====\r\nDETAILS\r\n\r\nEVENT LOG (chronological)\r\n\r\n[12:00:11.500] MARK #1  you flagged a hitch; examining the 3 s before it\r\n{paragraph}\r\n")
    }
    const HINT: &str = "    -> If the hitch was real, look inside the app or at the GPU (frame pacing).";

    #[test]
    fn wtfis_is_right_in_the_title_the_evidence_or_the_paragraph() {
        let ask = |cause: &str, title: &str, evidence: &str, paragraph: &str| top(cause, "wtfis-full", &report(title, evidence, paragraph)).0;
        let held = "victimaa.exe  -  was held up";
        assert_eq!(ask("hog", "culpriba.exe  -  program", "Was occupying the CPU", HINT), Right);
        assert_eq!(ask("mutex", held, "It was woken by a thread in culpriba.exe.", HINT), Right);
        assert_eq!(ask("chain-2", held, "It was woken by a thread in middlema.exe.", HINT), Middle);
        // Both on one line and wrapped onto the next.
        let waits = "    Kept waiting: victimaa.exe, the program in front, was blocked for 700 ms (waiting for a lock),";
        assert_eq!(ask("mutex", "x.sys  -  a driver", "Blamed.", &format!("{waits} woken by culpriba.exe")), Right);
        assert_eq!(ask("mutex", "x.sys  -  a driver", "Blamed.", &format!("{waits}\r\n        woken by culpriba.exe")), Right);
        // Being held up is no accusation; a title is.
        assert_eq!(ask("mutex", "decoyabc.exe  -  was held up", "It was blocked.", HINT), Nothing);
        assert_eq!(ask("mutex", "decoyabc.exe  -  program", "Was occupying the CPU", HINT), Innocent);
        assert_eq!(ask("mutex", "x.sys  -  a driver", "Blamed.", HINT), Other);
        let verdict = "    VERDICT: CPUs were saturated (99% busy). Biggest consumer:\r\n             culpriba.exe (20) with 80% of all CPU time";
        let stall = report("a", "b", verdict).replace("MARK #1  you flagged a hitch", "STALL #1  CPU starvation").replace("12:00:11.500", "12:00:10.100");
        assert_eq!(top("hog", "wtfis-full", &stall).0, Right);
        // The same verdict half a minute earlier is about something else.
        assert_eq!(top("hog", "wtfis-full", &stall.replace("12:00:10.100", "11:59:40.100")).0, Other);
    }

    #[test]
    fn own_fault_needs_the_victim_or_the_hint() {
        let ask = |title: &str, evidence: &str, paragraph: &str| top("own-work", "wtfis-full", &report(title, evidence, paragraph)).0;
        assert_eq!(ask("a", "b", HINT), Right);
        assert_eq!(ask("victimaa.exe  -  was held up", "It was blocked for 700 ms.", ""), Nothing);
        assert_eq!(ask("victimaa.exe  -  program", "Was occupying the CPU", ""), Right);
        // For another program's fault the hint is no answer.
        assert_eq!(top("mutex", "wtfis-full", &report("a", "b", HINT)).0, Other);
    }

    #[test]
    fn a_stall_without_proof_or_too_short_is_void() {
        let j = round("mutex", "lagcam");
        assert!(score(&j, &[]).unwrap().rows(true)[0].top.is_some());
        assert!(score(&j, &[]).unwrap().rows(false)[0].top.is_none());
        let short = Json::parse(&j.to_string().replace("999.5", "299.0")).unwrap();
        assert!(score(&short, &[]).unwrap().rows(true)[0].top.is_none());
    }

    /// What went wrong in the first days of random people, and its opposite.
    #[test]
    fn a_cold_start_is_no_shortage_and_a_shortage_is() {
        let line = |culprit: &str, name: &str| format!(r#"{{"t":"stall","victim":{{"pid":10}},"from_qpc":100000,"to_qpc":110000,"culprit":"{culprit}","name":"{name}","sure":"Certain"}}"#);
        let says = |cause: &str, culprit: &str, name: &str| score(&round(cause, "lagcam"), &[line(culprit, name)]).unwrap().rows(true)[0].result();
        for cause in ["cold-start", "cold-start-scan", "dead-folder"] {
            assert_eq!(says(cause, "memory", ""), "WRONG");
            assert_eq!(says(cause, "program", "decoyabc.exe"), "WRONG");
        }
        assert_eq!(says("cold-start", "itself", ""), "right");
        assert_eq!(says("dead-folder", "network", ""), "right");
        assert_eq!(says("dead-folder", "itself", ""), "WRONG");
        assert_eq!(says("cold-start", "add_on", "x.dll"), "WRONG");
        assert_eq!(says("cold-start", "unknown", ""), "not sure");
        assert_eq!(says("memory-start", "memory", ""), "kind only");
        assert_eq!(says("memory-start", "memory", "culpriba.exe"), "right");
        assert_eq!(says("memory-start", "memory", "decoyabc.exe"), "WRONG");
        assert_eq!(says("memory-start", "program", "culpriba.exe"), "right");
        assert_eq!(says("memory-old", "memory", ""), "right");
        assert_eq!(says("memory-old", "memory", "culpriba.exe"), "right");
        assert_eq!(says("memory-old", "memory", "decoyabc.exe"), "WRONG");
        assert_eq!(says("memory-old", "itself", ""), "WRONG");
        assert_eq!(says("memory-old", "slow_disk", ""), "WRONG");
        assert_eq!(says("memory-old", "unknown", ""), "not sure");
        // The others made it much longer: no truth, no case.
        let slowed = round("cold-start", "lagcam").to_string().replace("\"ms\":999.5", "\"ms\":999.5,\"alone_ms\":600");
        assert!(slowed.contains("alone_ms"));
        assert_eq!(score(&Json::parse(&slowed).unwrap(), &[line("memory", "")]).unwrap().rows(true)[0].result(), "void");
    }

    #[test]
    fn a_window_that_was_covered_is_no_case_whatever_was_said() {
        let line = |culprit: &str, name: &str| format!(r#"{{"t":"stall","victim":{{"pid":10}},"from_qpc":100000,"to_qpc":110000,"culprit":"{culprit}","name":"{name}","sure":"Certain"}}"#);
        let with = |more: &str, said: &[String]| {
            let j = round("mutex", "lagcam").to_string().replace("\"ms\":999.5", &format!("\"ms\":999.5{more}"));
            assert!(j.contains(more));
            score(&Json::parse(&j).unwrap(), said).unwrap().rows(true)[0].result()
        };
        for said in [Vec::new(), vec![line("program", "culpriba.exe")], vec![line("program", "decoyabc.exe")]] {
            assert_eq!(with(",\"behind\":true", &said), "void");
            assert_ne!(with(",\"behind\":false", &said), "void");
            // Only the beginning counts: covered later is no excuse, and neither is what older logs do not say.
            assert_ne!(with(",\"in_front\":false", &said), "void");
        }
        // It began in front; that a later piece was covered changes nothing.
        let two = r#"{"planned":0,"from_qpc":90000,"to_qpc":95000,"ms":500,"behind":false},{"planned":0,"#;
        let j = round("mutex", "lagcam").to_string().replace("\"ms\":999.5", "\"ms\":999.5,\"behind\":true").replacen("{\"planned\":0,", two, 1);
        assert!(j.contains("90000"));
        assert_ne!(score(&Json::parse(&j).unwrap(), &[]).unwrap().rows(true)[0].result(), "void");
    }

    #[test]
    fn an_innocent_named_in_a_void_freeze_or_for_another_piece_is_never_lost() {
        let line = |culprit: &str, name: &str| format!(r#"{{"t":"stall","victim":{{"pid":10}},"from_qpc":100000,"to_qpc":110000,"culprit":"{culprit}","name":"{name}","sure":"Certain"}}"#);
        let rows = |more: &str, proven: bool, said: &[String]| {
            let j = round("mutex", "lagcam").to_string().replace("\"ms\":999.5", &format!("\"ms\":999.5{more}"));
            score(&Json::parse(&j).unwrap(), said).unwrap().rows(proven).remove(0)
        };
        let (bad, good) = ([line("program", "decoyabc.exe")], [line("program", "culpriba.exe")]);
        for (more, proven) in [(",\"behind\":true", true), ("", false)] {
            let r = rows(more, proven, &bad);
            assert_eq!((r.result(), r.accused.len()), ("void", 1));
            assert!(rows(more, proven, &good).accused.is_empty());
        }
        // Counted: the scored answer is not said twice.
        let r = rows("", true, &bad);
        assert_eq!((r.result(), r.accused.len()), ("WRONG", 0));
        // A shorter piece before the longest one has a verdict of its own.
        let first = bad[0].replace("\"from_qpc\":100000,\"to_qpc\":110000", "\"from_qpc\":90000,\"to_qpc\":95000");
        assert!(first.contains("95000"));
        let two = "{\"planned\":0,\"from_qpc\":90000,\"to_qpc\":95000,\"ms\":500},{\"planned\":0,";
        let j = round("mutex", "lagcam").to_string().replacen("{\"planned\":0,", two, 1);
        let r = score(&Json::parse(&j).unwrap(), &[first, good[0].clone()]).unwrap().rows(true).remove(0);
        assert_eq!((r.result(), r.accused.len()), ("right", 1));
    }

    #[test]
    fn nobody_there_only_without_any_touch() {
        // Frozen from second 10 to 11; the round began at second -21.
        let with = |touched: &str| {
            let j = round("mutex", "lagcam").to_string().replacen('{', &format!("{{\"start_qpc\":-210000,\"mouse_qpc\":[{touched}],"), 1);
            score(&Json::parse(&j).unwrap(), &[]).unwrap().rows(true)[0].alone
        };
        assert!(with(""));
        assert!(with("-201000, 110001"));
        assert!(!with("5000"));
        assert!(!with("105000"));
        // Not known when somebody touched it: no excuse for whoever missed it.
        assert!(!score(&round("mutex", "lagcam"), &[]).unwrap().rows(true)[0].alone);
    }

    #[test]
    fn time_booked_on_ourselves_is_found() {
        let line = |name: &str| format!(r#"{{"t":"stall","victim":{{"pid":10}},"from_qpc":100000,"to_qpc":110000,"culprit":"unknown","sure":"Unsure","shares":[{{"kind":"program","name":"{name}","ms":737.0}}]}}"#);
        let ours = |name: &str| score(&round("mutex", "lagcam"), &[line(name)]).unwrap().rows(true)[0].ours_ms;
        assert_eq!((ours("LagCam.exe"), ours("hitchhound.exe"), ours("culpriba.exe")), (737.0, 737.0, 0.0));
    }

    #[test]
    fn broken_answers_do_not_break_the_scorer() {
        for c in ["lagcam", "wtfis-full", "stut-full"] {
            for f in ["", "{", "[1,2", "\nRESULT\n  1. [", "EVENT LOG (chronological)\n[1:2] x\n[99:99:99.999", "{\"trigger\":{}}", "{\"t\":\"stall\"}"] {
                assert_eq!(top("mutex", c, f).0, Nothing, "{c} {f}");
            }
        }
    }
}
