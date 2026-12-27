//! Does a remedy really make the freeze go away, and does the freeze come back when the remedy is undone?
//! The method and all results: docs/REMEDIES.md.
#[cfg_attr(not(windows), allow(dead_code))]
mod judge;
#[cfg(windows)]
mod win;

#[cfg(windows)]
fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    std::process::exit(win::main(&a));
}
#[cfg(not(windows))]
fn main() {
    eprintln!("This test only runs on Windows; the rules in judge.rs are tested everywhere.");
}
