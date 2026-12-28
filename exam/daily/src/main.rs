//! A person at the computer for a whole day, in a hurry: real programs, real input, freezes with a known cause mixed in,
//! and a watcher of our own that says when the window in front was silent. docs/DAILY.md
//! daily day --program lagcam.exe --root D:\day --person office|student|coder|parent [--seed N] [--minutes N]   the four of the first round
//! daily day --program lagcam.exe --root D:\day --seed N [--minutes N]          a person drawn by lot
//! daily day --program lagcam.exe --root D:\day --life "seed=N trait=level ..."  somebody written down
//!       with --no-limit our program looks at every freeze, which finds wrong names faster but is not how people have it
//! daily smaller ... --life "..." --symptom "WRONG Innocent lock 2"               what is needed for this mistake?
//! daily who --seeds "N N ..."                                                    who they are and what they cover
//! Ends with 0, or 4 when something that must always hold did not, or 5 when an answer was wrong.
//! daily act|view|web|noise|balloon ...   the other programs of the play; started by it under invented names
#![cfg_attr(not(windows), allow(dead_code))]
mod day;
#[allow(dead_code)] // the contest's reader, unchanged
mod json;
mod judge;
mod life;
#[allow(dead_code)] // the program's own rules for notes, not a copy of them
#[path = "../../../crates/win/src/logic.rs"]
mod logic;
mod report;
mod rng;
mod smaller;
#[cfg(windows)]
mod win;

/// Who are these people? Works on any system.
fn who(args: &[String]) -> bool {
    if args.first().is_none_or(|a| a != "who") {
        return false;
    }
    let seeds: Vec<u64> = args.iter().skip(1).flat_map(|a| a.split_whitespace()).filter_map(|n| n.parse().ok()).collect();
    for s in &seeds {
        let l = life::Life::drawn(*s, 12);
        println!("{s}: {}", l.words());
        println!("    {}", l.plants().iter().map(|(i, p)| format!("{i} {} {} ms{}{}", p.kind, p.hold_ms, p.also.map_or(String::new(), |a| format!(" with {a}")), if p.starting { " while starting" } else { "" })).collect::<Vec<_>>().join(", "));
    }
    let (n, all) = life::covered(&seeds);
    println!("{} people, {n} of {all} pairs of traits, {} of them need the office program", seeds.len(), seeds.iter().filter(|s| life::Life::drawn(**s, 12).level("office") > 0).count());
    true
}

#[cfg(not(windows))]
fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if !who(&args) {
        eprintln!("only for Windows; the rules can be tested here with: cargo test");
    }
}

#[cfg(windows)]
fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if !who(&args) {
        std::process::exit(win::run(&args));
    }
}
