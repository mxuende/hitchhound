//! The Windows program. Without arguments: for people. With arguments: the same machinery for tests.
#![cfg_attr(windows, windows_subsystem = "windows")]
#[cfg_attr(not(windows), allow(dead_code))]
mod explain;
#[cfg_attr(not(windows), allow(dead_code))]
mod logic;

#[cfg(windows)]
#[macro_use]
mod sys;
#[cfg(windows)]
mod cli;
#[cfg(windows)]
mod closer;
#[cfg(windows)]
mod cost;
#[cfg(windows)]
mod etw;
#[cfg(windows)]
mod hub;
#[cfg(windows)]
mod setup;
#[cfg(windows)]
mod tables;
#[cfg(windows)]
mod tray;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    #[cfg(windows)]
    let result = cli::run(&args);
    #[cfg(not(windows))]
    let result = match args.split_first() {
        Some((c, rest)) if c == "explain" => explain::command(rest),
        _ => Err("Recording needs Windows. Here only: explain x.etl [--stalls stalls.json]".into()),
    };
    use std::io::Write;
    match result {
        Ok(lines) => {
            let mut o = std::io::stdout().lock();
            lines.iter().for_each(|l| drop(writeln!(o, "{l}")));
        }
        Err(e) => {
            let _ = writeln!(std::io::stderr(), "{e}");
            std::process::exit(1);
        }
    }
}
