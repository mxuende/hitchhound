mod quiet;
mod scenes;
mod stage;
mod sys;
mod victim;
use std::path::PathBuf;
use windows_sys::Win32::System::Threading::*;

pub fn run(args: &[String]) -> i32 {
    let option = |n: &str| args.iter().position(|a| a == n).and_then(|i| args.get(i + 1)).cloned();
    let number = |n: &str, or: u64| option(n).and_then(|v| v.parse().ok()).unwrap_or(or);
    match args.first().map(String::as_str) {
        Some("view") => {
            victim::run(&args[1..]);
            0
        }
        Some("list") => {
            println!("{}", scenes::ALL.join(" "));
            0
        }
        Some(what @ ("play" | "quiet")) => {
            sys::need_console();
            // Short work, but it must not wait behind the load it starts.
            unsafe { SetPriorityClass(GetCurrentProcess(), HIGH_PRIORITY_CLASS) };
            let exe = PathBuf::from(option("--program").unwrap_or("lagcam.exe".into()));
            let root = PathBuf::from(option("--root").unwrap_or(r"D:\rw".into()));
            let seed = number("--seed", 1);
            if let Err(e) = std::fs::create_dir_all(&root) {
                println!("::error::{}: {e}", root.display());
                return 1;
            }
            if what == "quiet" {
                return quiet::run(&exe, &root, seed, number("--minutes", 10) as u32);
            }
            let names: Vec<String> = args.iter().skip(1).filter(|a| a.contains('-') && !a.starts_with("--") && scenes::ALL.contains(&a.as_str())).cloned().collect();
            let end = sys::qpc() + number("--minutes", 300) as i64 * 60 * sys::freq();
            let mut all = vec![];
            for n in &names {
                if sys::qpc() > end {
                    println!("::warning::no time left for {n}");
                    continue;
                }
                match stage::play(n, seed, number("--reps", 5) as u32, &exe, &root) {
                    Ok(t) => all.push(t),
                    Err(e) => {
                        println!("::error::{n} could not be played: {e}");
                        all.push(stage::Tally { name: n.clone(), trouble: format!(" NOT PLAYED: {e}"), ..Default::default() });
                    }
                }
            }
            stage::table(&all);
            0
        }
        _ => {
            println!("realworld play|quiet|list, see main.rs");
            2
        }
    }
}
