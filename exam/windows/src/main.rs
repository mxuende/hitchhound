//! The contest between LagCam and its rivals on a real Windows computer. Rules: docs/CONTEST.md.

#![cfg_attr(not(windows), allow(dead_code))]
#![allow(dropping_copy_types)] // `drop(x)` as "never mind the result"

mod contestants;
mod json;
mod options;
mod plan;
mod report;
mod rng;
mod score;
#[cfg(windows)]
mod win;

use json::Json;
use options::Options;
use std::path::{Path, PathBuf};

const HELP: &str = "\
arena check                                   can the contest take place on this computer?
arena contest --out DIR --seeds 1-3 [--lagcam X.exe] [--wtfis Y.exe] [--stut Z.exe]
      [--causes hog,mutex] [--only lagcam,wtfis-full] [--nobody] [--stalls 2] [--minutes N] [--mem-cap MB]
arena cost --out DIR [--reps 8] [--seconds 10] [--lagcam X.exe] [--wtfis Y.exe] [--stut Z.exe]
arena summary --out DIR IN...                 scores raw results; works on every system
arena plan --seeds 1-3                        what is going to happen in these rounds";

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    #[cfg(windows)]
    match args.first() {
        // A program of the play: gets its orders on its input.
        None => {
            eprintln!("{}", win::cast::run());
            eprintln!("{HELP}");
            std::process::exit(1);
        }
        // A program that has just been opened.
        Some(s) if s == "start" => {
            win::start::run(&args[1..]);
            return;
        }
        // Eats the memory and ends.
        Some(s) if s == "eat" => {
            win::cast::eater(&args[1..]);
            return;
        }
        // One of the many short-lived children: works for that many milliseconds.
        Some(n) if n.parse::<u16>().is_ok() => {
            win::sys::spin_until(win::sys::qpc() + win::sys::ticks(n.parse::<f64>().unwrap_or(0.0)));
            return;
        }
        _ => {}
    }
    let o = Options(args.get(1..).unwrap_or(&[]).to_vec());
    let done = match args.first().map(String::as_str) {
        #[cfg(windows)]
        Some("check") => win::check::run(),
        #[cfg(windows)]
        Some("contest") => win::contest::run(&o),
        #[cfg(windows)]
        Some("cost") => win::cost::run(&o),
        #[cfg(not(windows))]
        Some("check" | "contest" | "cost") => Err("this needs Windows".into()),
        Some("summary") => summary(&o),
        Some("plan") => show_plans(&o),
        _ => Err(HELP.into()),
    };
    if let Err(e) = done {
        println!("::error::{e}");
        std::process::exit(1);
    }
}

fn find(dir: &Path, name: &str, out: &mut Vec<PathBuf>) {
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let p = e.path();
        if p.is_dir() {
            find(&p, name, out);
        } else if p.file_name().is_some_and(|n| n == name) {
            out.push(p);
        }
    }
    out.sort();
}

fn summary(o: &Options) -> Result<(), String> {
    let out = Path::new(o.text("out").ok_or("--out DIR is missing")?);
    std::fs::create_dir_all(out).map_err(|e| e.to_string())?;
    let (mut rounds, mut costs) = (Vec::new(), Vec::new());
    for dir in o.plain() {
        find(Path::new(dir), "round.json", &mut rounds);
        find(Path::new(dir), "cost.jsonl", &mut costs);
    }
    let write = |name: &str, text: &str| std::fs::write(out.join(name), text).map_err(|e| e.to_string());
    let mut text = String::new();
    if !rounds.is_empty() {
        let mut scored = Vec::new();
        for r in rounds.iter().filter_map(|p| p.parent()) {
            match score::read_round(r) {
                Ok(x) => scored.push(x),
                Err(e) => println!("::warning::{}: {e}", r.display()),
            }
        }
        let mut table = String::from("seed,cause,contestant,stall,froze_ms,top_finding,right_anywhere,said\n");
        for r in report::rows(&scored).0 {
            let top = r.top.map_or("void", |t| t.text());
            table += &format!("{},{},{},{},{:.0},{top},{},\"{}\"\n", r.seed, r.cause.key(), r.contestant, r.stall + 1, r.ms, r.anywhere, r.said.replace('"', "'"));
        }
        write("stalls.csv", &table)?;
        text += &report::contest(&scored);
        text.push('\n');
    }
    if !costs.is_empty() {
        let read = |p: &PathBuf| -> Vec<Json> {
            std::fs::read_to_string(p).unwrap_or_default().lines().filter_map(|l| Json::parse(l).ok()).collect()
        };
        text += &report::cost(&costs.iter().map(read).collect::<Vec<_>>());
    }
    if text.is_empty() {
        return Err("no results found in the given folders".into());
    }
    write("summary.md", &text)?;
    println!("{text}");
    Ok(())
}

fn show_plans(o: &Options) -> Result<(), String> {
    for seed in o.seeds("seeds")? {
        for cause in plan::Cause::ALL {
            let p = plan::Plan::new(seed, cause, 2);
            let when: Vec<String> = p.stalls.iter().map(|s| format!("{} ms at {:.1} s", s.hold_ms, f64::from(s.at_ms) / 1000.0)).collect();
            let who: Vec<String> = p.cast().into_iter().map(|r| format!("{} {}", p.part(r), p.exe(r))).collect();
            println!("{seed} {}: {}\n    {}; culprit works: {}; mouse moved: {}; decoy: {:?}\n    {}", cause.key(), cause.text(), when.join(", "), p.busy, p.hand, p.decoy, who.join(", "));
        }
    }
    Ok(())
}
