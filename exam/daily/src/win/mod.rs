mod act;
mod crew;
mod evidence;
mod play;
mod stage;
mod sys;
mod view;
mod web;
use crate::day::Person;
use windows_sys::Win32::System::Threading::*;

pub fn run(args: &[String]) -> i32 {
    let option = |n: &str| args.iter().position(|a| a == n).and_then(|i| args.get(i + 1)).cloned();
    let number = |n: &str, or: u64| option(n).and_then(|v| v.parse().ok()).unwrap_or(or);
    let word = |i: usize| args.get(i).cloned().unwrap_or_default();
    match args.first().map(String::as_str) {
        Some("act") => act::run(&args[1..]),
        Some("view") => view::run(&args[1..]),
        Some("web") => web::run(),
        Some("noise") => act::noise(word(1).parse().unwrap_or(1), &word(2)),
        Some("blink") => act::spin_until(sys::qpc() + sys::freq() / 100),
        Some("balloon") => stage::balloon(word(1).parse().unwrap_or(0)),
        Some("day") => {
            // Short work, but it must not wait behind the load it starts.
            unsafe { SetPriorityClass(GetCurrentProcess(), HIGH_PRIORITY_CLASS) };
            let person = Person::parse(&option("--person").unwrap_or_default());
            let (Some(person), Some(program), Some(root)) = (person, option("--program"), option("--root")) else {
                println!("which --person, --program and --root?");
                return 2;
            };
            let day = stage::Day { person, seed: number("--seed", 1), minutes: number("--minutes", 45), hours: number("--hours", 8), program: program.into(), root: root.into() };
            if let Err(e) = day.play() {
                println!("::error::{e}");
                return 1;
            }
        }
        _ => {
            println!("daily day ..., see main.rs");
            return 2;
        }
    }
    0
}
