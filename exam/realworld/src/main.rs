//! Is the program right with real programs, where nobody designed the freeze for a test? docs/REALWORLD.md
//! realworld play --program lagcam.exe --root D:\rw [--seed N] [--reps N] SCENE...
//! realworld quiet --program lagcam.exe --root D:\rw [--seed N] [--minutes N]
//! realworld list
#![cfg_attr(not(windows), allow(dead_code))]
#[allow(dead_code)] // the contest's reader, unchanged
mod json;
mod judge;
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
