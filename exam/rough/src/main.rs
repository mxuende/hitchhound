//! Breaks the program on purpose. What and why: docs/ROUGH.md.
//!   rough fuzz --seconds N [--first N] [--jobs N] [--samples DIR]   damaged recordings
//!   rough case N [--samples DIR] [--keep FILE]                      one of them again
//!   rough run GROUP --lagcam FILE                                   one group of checks on Windows, as administrator
//!   rough soak --how watch|tray|home --minutes N --every SECONDS --lagcam FILE           the long run
//!   rough holes [--worlds N] [--seed N] [--cause NAME]              events missing: less certain, never wrong
//!   rough told-less [--worlds N] [--seed N]                         less said, or an older story: never a wrong name
mod fuzz;
mod holes;
mod memory;
mod real;
mod rng;
#[cfg(windows)]
mod win;
#[cfg(not(windows))]
mod worlds;

#[global_allocator]
static MEMORY: memory::Counting = memory::Counting;

pub fn option<'a>(args: &'a [String], name: &str) -> Option<&'a str> {
    args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).map(|s| s.as_str())
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let num = |n: &str, or: u64| option(&args, n).and_then(|s| s.parse().ok()).unwrap_or(or);
    let at = |i: usize| args.get(i).and_then(|s| s.parse::<u64>().ok()).unwrap_or(0);
    let dir = option(&args, "--samples").unwrap_or("");
    let good = match args.first().map(|s| s.as_str()) {
        Some("fuzz") => fuzz::run(num("--seconds", 60), num("--first", 1), num("--jobs", 2), dir),
        Some("worker") => {
            fuzz::worker(at(1), at(2).max(1), at(3), &fuzz::Samples::find(dir), option(&args, "--note").unwrap_or("note.txt"));
            true
        }
        Some("case") => {
            let c = fuzz::case(at(1), &fuzz::Samples::find(dir), option(&args, "--keep"));
            println!("{:?}", c.as_ref().map(|c| (c.ms, c.peak, c.events, c.verdicts)));
            c.is_ok()
        }
        #[cfg(not(windows))]
        Some("holes") => {
            std::panic::set_hook(Box::new(|_| ())); // crashes are counted by `fuzz`
            worlds::holes(num("--worlds", 4), num("--seed", 1), option(&args, "--cause"))
        }
        #[cfg(not(windows))]
        Some("told-less") => worlds::told_less(num("--worlds", 20), num("--seed", 1)),
        #[cfg(windows)]
        Some("act") => win::act::main(&args[1..]),
        #[cfg(windows)]
        Some("run") => win::checks::group(args.get(1).map_or("", |s| s), option(&args, "--lagcam").unwrap_or("lagcam.exe")),
        #[cfg(windows)]
        Some("soak") => win::soak::run(option(&args, "--lagcam").unwrap_or("lagcam.exe"), option(&args, "--how").unwrap_or("watch"), num("--minutes", 60) as usize, num("--every", 0)),
        _ => {
            println!("see the first lines of src/main.rs");
            false
        }
    };
    std::process::exit(!good as i32);
}
