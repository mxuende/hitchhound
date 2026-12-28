//! Runs the contest: the same rounds for everybody, one after the other.

use super::proc::{like_at_home, need_console};
use super::stage::{play, Round};
use super::sys::*;
use crate::contestants::*;
use crate::json::Json;
use crate::options::Options;
use crate::plan::*;
use crate::rng::Rng;
use std::path::{Path, PathBuf};

/// Long enough that the victim is no longer a program that has only just been started: LagCam
/// forgives those everything in their first ten seconds.
const SETTLE_MS: u32 = 9_000;

/// The program files given on the command line. `--lagcam x.exe --wtfis y.exe --stut z.exe`
pub fn programs(o: &Options) -> Result<Vec<(Family, PathBuf)>, String> {
    let mut v = Vec::new();
    for (family, option) in [(Family::Lagcam, "lagcam"), (Family::Wtfis, "wtfis"), (Family::Stut, "stut")] {
        if let Some(p) = o.text(option) {
            let full = std::path::absolute(p).map_err(|e| format!("{p}: {e}"))?;
            if !full.is_file() {
                return Err(format!("--{option}: there is no file {}", full.display()));
            }
            v.push((family, full));
        }
    }
    Ok(v)
}

pub fn exe_of<'a>(programs: &'a [(Family, PathBuf)], c: &Contestant) -> Option<&'a Path> {
    programs.iter().find(|(f, _)| *f == c.family).map(|(_, p)| p.as_path())
}

pub fn run(o: &Options) -> Result<(), String> {
    need_console();
    println!("priorities we were started with: {}", like_at_home()?);
    let out = std::path::absolute(o.text("out").ok_or("--out DIR is missing")?).map_err(|e| e.to_string())?;
    let programs = programs(o)?;
    let seeds = o.seeds("seeds")?;
    let causes: Vec<Cause> = match o.text("causes") {
        // The later causes have no part in the comparison (docs/CONTEST.md, "Changes").
        None => Cause::ALL.into_iter().filter(|c| c.compared() || programs.iter().all(|(f, _)| *f == Family::Lagcam)).collect(),
        Some(t) => t.split(',').map(|c| Cause::parse(c).ok_or(format!("unknown cause {c}"))).collect::<Result<_, _>>()?,
    };
    let stalls = o.number("stalls", 2)? as usize;
    let settle_ms = o.number("settle-ms", SETTLE_MS.into())? as u32;
    let memory_cap_mb = o.number("mem-cap", 1 << 20)?;
    let until = qpc() + ticks(o.number("minutes", 600)? as f64 * 60_000.0);
    let only = o.text("only").map(|t| t.split(',').collect::<Vec<_>>());
    let mut players: Vec<Contestant> = vec![CONTROL];
    players.extend(CONTEST.into_iter().filter(|c| exe_of(&programs, c).is_some()));
    if o.has("nobody") {
        players.push(NOBODY);
    }
    players.retain(|p| p.name == CONTROL.name || only.as_ref().is_none_or(|t| t.contains(&p.name)));
    println!("players: {}", players.iter().map(|p| p.name).collect::<Vec<_>>().join(", "));

    let work = std::env::temp_dir().join(format!("arena-{}", std::process::id()));
    let mut broken_in_a_row = 0;
    for seed in seeds {
        let mut r = Rng::new(seed ^ 0xA5A5);
        let mut causes = causes.clone();
        r.shuffle(&mut causes);
        for cause in causes {
            // Only whole groups count, so none is begun that could not be finished.
            if qpc() > until {
                println!("time is up: {} {seed} and later not played", cause.key());
                return Ok(());
            }
            r.shuffle(&mut players);
            for c in &players {
                let plan = Plan::new(seed, cause, stalls);
                let out = out.join(format!("{seed}-{}-{}", cause.key(), c.name));
                let round = Round {
                    plan: &plan,
                    contestant: *c,
                    exe: exe_of(&programs, c),
                    out: &out,
                    work: &work.join(format!("{seed}-{}-{}", cause as u32, c.name)),
                    settle_ms,
                    memory_cap_mb,
                };
                let began = qpc();
                step(&format!("round {seed} {} {}", cause.key(), c.name), 420.0);
                match play(&round) {
                    Ok(j) => {
                        broken_in_a_row = 0;
                        let silences: Vec<String> = j.get("silences").arr().iter().map(line).collect();
                        let mut notes = String::new();
                        ["trouble", "ended", "sessions_left", "cast_lost", "notes"]
                            .iter()
                            .filter(|k| !matches!(j.get(k), Json::Null | Json::Int(0)) && j.get(k) != &Json::Arr(vec![]))
                            .for_each(|k| notes += &format!("; {k}: {}", j.get(k)));
                        println!("{seed} {:<12} {:<11} {:>3.0} s  froze {}{notes}", cause.key(), c.name, ms(qpc() - began) / 1000.0, silences.join(", "));
                        if c.family != Family::Nobody {
                            case(&plan, &out);
                        }
                    }
                    Err(e) => {
                        broken_in_a_row += 1;
                        println!("::warning::{seed} {} {}: the stage broke: {e}", cause.key(), c.name);
                        if broken_in_a_row >= 4 {
                            return Err("four rounds in a row broke; stopping".into());
                        }
                    }
                }
            }
        }
    }
    let _ = std::fs::remove_dir_all(&work);
    Ok(())
}

fn line(s: &Json) -> String {
    let what = if s.get("planned").is_null() { "unplanned ".into() } else { format!("#{} ", s.get("planned").int() + 1) };
    format!("{what}{:.0} ms{}", s.get("ms").num(), if s.get("behind").bool() { " (behind)" } else if s.get("in_front").bool() { "" } else { " (behind at its end)" })
}

/// One line per planted stall for the job log: the truth, the answer, the score. Whether the round
/// is void is only known at the end, from the control round.
fn case(plan: &Plan, dir: &Path) {
    let mut unnoticed = false;
    match crate::score::read_round(dir) {
        Err(e) => println!("::warning::{}: {e}", dir.display()),
        Ok(r) => r.rows(true).into_iter().for_each(|w| {
            unnoticed |= w.result() == "not noticed" && w.contestant == "lagcam";
            let line = Json::obj([
                ("case", (w.seed).into()),
                ("cause", w.cause.key().into()),
                ("who", w.contestant.as_str().into()),
                ("stall", (w.stall + 1).into()),
                ("froze_ms", (w.ms.round() as i64).into()),
                ("truth", plan.truth().into()),
                ("victim", plan.exe(plan.frozen()).into()),
                ("mouse", w.hand.into()),
                ("nobody", w.alone.into()),
                ("ours_ms", w.ours_ms.into()),
                ("result", w.result().into()),
                ("score", w.top.map_or("no stall", |t| t.text()).into()),
                ("anywhere", w.anywhere.into()),
                ("after_ms", w.after_ms.map_or(Json::Null, |x| x.into())),
                ("said", w.said.as_str().into()),
                ("innocents_named_besides", Json::Arr(w.accused.iter().map(|a| a.as_str().into()).collect())),
            ]);
            println!("{line}");
        }),
    }
    if unnoticed {
        // Everything it wrote in this round and when the silences were, for finding out why.
        let read = |f: &str| std::fs::read_to_string(dir.join(f)).unwrap_or_default();
        let round = Json::parse(&read("round.json")).unwrap_or(Json::Null);
        for s in round.get("silences").arr() {
            let (from, to) = (s.get("from_qpc").int(), s.get("to_qpc").int());
            let moves: Vec<i64> = round.get("mouse_qpc").arr().iter().map(Json::int).filter(|t| (from..to).contains(t)).collect();
            println!("  silent {from} to {to}, {:.0} ms; mouse moved at {moves:?}", s.get("ms").num());
        }
        read("answer.jsonl").lines().take(12).for_each(|l| println!("  raw {}", l.chars().take(1_200).collect::<String>()));
    }
}
