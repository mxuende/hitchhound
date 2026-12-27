//! A person at the computer for a whole day, in a hurry: real programs, real input, freezes with a known cause mixed in,
//! and a watcher of our own that says when the window in front was silent. docs/DAILY.md
//! daily day --program lagcam.exe --root D:\day --person office|student|coder|parent [--seed N] [--minutes N] [--hours N]
//! daily act|view|web|noise|balloon ...   the other programs of the play; started by it under invented names
#![cfg_attr(not(windows), allow(dead_code))]
mod day;
#[allow(dead_code)] // the contest's reader, unchanged
mod json;
mod judge;
#[allow(dead_code)] // the program's own rules for notes, not a copy of them
#[path = "../../../crates/win/src/logic.rs"]
mod logic;
mod report;
mod rng;
#[cfg(windows)]
mod win;

#[cfg(not(windows))]
fn main() {
    eprintln!("only for Windows; the rules can be tested here with: cargo test");
}

#[cfg(windows)]
fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    std::process::exit(win::run(&args));
}
