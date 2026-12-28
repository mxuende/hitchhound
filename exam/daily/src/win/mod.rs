mod act;
mod crew;
mod disk;
mod evidence;
mod fault;
mod game;
mod play;
mod stage;
mod sys;
mod view;
mod web;
use crate::day::Person;
use crate::life::Life;
use crate::smaller;
use windows_sys::Win32::System::Threading::*;

pub fn run(args: &[String]) -> i32 {
    let option = |n: &str| args.iter().position(|a| a == n).and_then(|i| args.get(i + 1)).cloned();
    let number = |n: &str, or: u64| option(n).and_then(|v| v.parse().ok()).unwrap_or(or);
    let word = |i: usize| args.get(i).cloned().unwrap_or_default();
    fault::guard();
    sys::keep_our_output();
    match args.first().map(String::as_str) {
        Some("chains") => return fault::chains(&word(1)),
        Some("act") => act::run(&args[1..]),
        Some("view") => view::run(&args[1..]),
        Some("web") => web::run(),
        Some("game") => game::run(&word(1)),
        Some("as") => return crew::as_other(&args[1..]),
        Some("noise") => act::noise(word(1).parse().unwrap_or(1), &word(2)),
        Some("blink") => act::spin_until(sys::qpc() + sys::freq() / 100),
        Some("balloon") => stage::balloon(word(1).parse().unwrap_or(0)),
        Some(what @ ("day" | "smaller")) => {
            // Short work, but it must not wait behind the load it starts.
            unsafe { SetPriorityClass(GetCurrentProcess(), HIGH_PRIORITY_CLASS) };
            // And it must stay in memory when somebody eats all of it, or the watcher is blind just then.
            unsafe { windows_sys::Win32::System::Memory::SetProcessWorkingSetSizeEx(GetCurrentProcess(), 96 << 20, 512 << 20, windows_sys::Win32::System::Memory::QUOTA_LIMITS_HARDWS_MIN_ENABLE) };
            let (seed, minutes) = (number("--seed", 1), number("--minutes", 12));
            let life = match (option("--life"), option("--person")) {
                (Some(t), _) => Life::parse(&t, minutes),
                (_, Some(p)) => Person::parse(&p).map(|p| Life::fixed(p, seed, minutes)).ok_or(format!("nobody is called {p}")),
                _ => Ok(Life::drawn(seed, minutes)),
            };
            let (life, Some(program), Some(root)) = (life, option("--program"), option("--root")) else {
                println!("which --program and --root?");
                return 2;
            };
            let life = match life {
                Ok(l) => l,
                Err(e) => {
                    println!("::error::{e}");
                    return 2;
                }
            };
            if what == "smaller" {
                return make_smaller(&life, &option("--symptom").unwrap_or_default(), &program, &root, number("--limit", 100));
            }
            let day = stage::Day { life, program: program.into(), root: root.into(), no_limit: args.iter().any(|a| a == "--no-limit") };
            return match day.play() {
                Ok(v) if !v.broken.is_empty() => 4,
                Ok(v) if !v.wrong.is_empty() => 5,
                Ok(_) => 0,
                Err(e) => {
                    println!("::error::{e}");
                    1
                }
            };
        }
        _ => {
            println!("daily day ..., see main.rs");
            return 2;
        }
    }
    0
}

/// Plays smaller and smaller people, each in a process of its own, for at most `limit` minutes.
fn make_smaller(life: &Life, symptom: &str, program: &str, root: &str, limit: u64) -> i32 {
    let end = sys::qpc() + limit as i64 * 60 * sys::freq();
    let Ok(me) = std::env::current_exe() else { return 1 };
    let small = smaller::smaller(life, symptom, |l| {
        if sys::qpc() > end {
            return false;
        }
        let o = std::process::Command::new(&me).args(["day", "--program", program, "--root", root, "--life", &l.text()]).args(std::env::args().find(|a| a == "--no-limit")).output();
        let text = o.map(|o| String::from_utf8_lossy(&o.stdout).into_owned()).unwrap_or_default();
        let found: Vec<String> = text.lines().filter_map(smaller::symptom).collect();
        let shows = found.iter().any(|f| f == symptom);
        println!("{} {} | {}", if shows { "SHOWS" } else { "not  " }, l.text(), found.join(", "));
        if shows {
            // The freeze itself, with everything known about it.
            let mut lines = text.lines().skip_while(|l| !l.contains(": Innocent") && !l.contains(": WrongKind") && !l.starts_with("BROKEN"));
            (0..4).for_each(|_| println!("      {}", lines.next().unwrap_or("").chars().take(600).collect::<String>()));
        }
        shows
    });
    match small {
        Some(l) => {
            println!("SMALL {}\nSMALL {} | {symptom}", l.words(), l.text());
            0
        }
        None => {
            println!("SMALL nobody: it did not happen again");
            6
        }
    }
}
