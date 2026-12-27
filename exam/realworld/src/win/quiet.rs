//! Busy use without a freeze: our program must say nothing. The front window is asked fifty times a second whether it answers;
//! what our program reports while the window did answer is a false alarm.
use super::stage::*;
use super::sys::*;
use super::victim::ACT;
use crate::judge::answer;
use crate::json::Json;
use std::path::Path;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

const ZIP: &str = r#""C:\Program Files\7-Zip\7z.exe""#;

struct App<'a> {
    c: &'a Ctx,
    job: Job,
}
impl App<'_> {
    /// Opens a program, does something in its window, closes it like a person.
    fn with(&self, o: Opened, seconds: u32, act: impl Fn(&Window, u32)) {
        match o.open(self.c, &self.job) {
            Err(e) => say(&e),
            Ok((w, _)) => {
                to_front(&w);
                sleep(1_500);
                let end = qpc() + i64::from(seconds) * freq();
                let mut i = 0;
                while qpc() < end {
                    act(&w, i);
                    i += 1;
                }
                unsafe { PostMessageW(w.hwnd as _, WM_CLOSE, 0, 0) };
                sleep(1_200);
            }
        }
    }
}

fn one(name: &str, a: &App) -> Result<(), String> {
    let c = a.c;
    let d = c.dir.display().to_string();
    let small = c.letter("note.txt", 0)?;
    let person = |k: u16| {
        press(&[k]);
        sleep(60 + c.rng(0, 120) as u32);
    };
    let view = |w: &str| Opened::view(w, "rest|1");
    match name {
        "write a letter" => a.with(Opened::app("notepad.exe", &format!("notepad.exe {small}"), "Notepad"), 25, |_, i| {
            typing(["Dear reader, ", "this is ", "a letter ", "about nothing. "][i as usize % 4]);
            person(VK_RETURN);
            if i % 6 == 5 {
                press(&[VK_CONTROL, b'S' as u16]);
                sleep(400);
            }
        }),
        "look into folders" => a.with(Opened::app("explorer.exe", r"explorer.exe C:\Windows\System32", "CabinetWClass"), 25, |_, i| person([VK_DOWN, VK_DOWN, VK_NEXT, VK_UP][i as usize % 4])),
        "read a web page" => {
            let page = c.dir.join("page.html");
            std::fs::write(&page, format!("<h1>A long page</h1>{}", "<p>The quick brown fox jumps over the lazy dog.</p>".repeat(3000))).map_err(|e| e.to_string())?;
            let line = format!(r#""C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe" --no-first-run --no-default-browser-check --user-data-dir={d}\edge file:///{}"#, page.display().to_string().replace('\\', "/"));
            a.with(Opened::app("msedge.exe", &line, "Chrome_WidgetWin_1"), 30, |_, i| person(if i % 9 == 8 { VK_HOME } else { VK_NEXT }))
        }
        "look at a picture" => {
            let p = c.picture("small.bmp", 900)?;
            a.with(Opened::app("mspaint.exe", &format!("mspaint.exe {p}"), "MSPaintApp"), 15, |_, _| person(VK_NEXT))
        }
        "look at services" => a.with(Opened::app("mmc.exe", "mmc.exe services.msc", "MMCMainFrame"), 20, |_, _| person(VK_DOWN)),
        "task manager" => a.with(Opened::app("taskmgr.exe", "taskmgr.exe", "TaskManagerWindow"), 20, |_, _| person(VK_DOWN)),
        "registry" => a.with(Opened::app("regedit.exe", "regedit.exe /m", "RegEdit_RegEdit"), 15, |_, _| person(VK_DOWN)),
        "change windows" => a.with(Opened::app("notepad.exe", &format!("notepad.exe {small}"), "Notepad"), 12, |w, _| {
            a.with(view("cpu|20"), 3, |v, _| {
                post(v, ACT, 0);
                sleep(400);
            });
            to_front(w);
        }),
        // All processors busy, and yet the window in front answers.
        "archive behind a quiet window" | "archive behind a working window" => {
            let work = load(1, format!("{ZIP} a -mx9 -mmt4 {d}\\#.7z {}", c.corpus()?), NORMAL)(c);
            let ms = if name.contains("working") { 25 } else { 0 };
            a.with(view(&format!("cpu|{ms}")), 40, |v, _| {
                post(v, ACT, 0);
                sleep(700);
            });
            drop(work);
        }
        "copy behind a letter" => {
            let work = load(1, format!("robocopy.exe {} {d}\\copy# /E /IS /IT /MT:8", c.corpus()?), NORMAL)(c);
            a.with(Opened::app("notepad.exe", &format!("notepad.exe {small}"), "Notepad"), 25, |_, _| {
                typing("copying meanwhile ");
                sleep(300);
            });
            drop(work);
        }
        "virus scan behind a letter" => {
            let work = load(1, format!(r#""C:\Program Files\Windows Defender\MpCmdRun.exe" -Scan -ScanType 3 -DisableRemediation -File {}"#, c.corpus()?), NORMAL)(c);
            a.with(Opened::app("notepad.exe", &format!("notepad.exe {small}"), "Notepad"), 30, |_, _| {
                typing("scanning meanwhile ");
                sleep(300);
            });
            drop(work);
        }
        "nobody there" => a.with(view("cpu|1"), 25, |_, _| sleep(1_000)),
        x => return Err(format!("no activity {x}")),
    }
    Ok(())
}

const ACTIVITIES: &[&str] = &[
    "write a letter", "look into folders", "read a web page", "look at a picture", "look at services", "task manager", "registry", "change windows",
    "archive behind a quiet window", "archive behind a working window", "copy behind a letter", "virus scan behind a letter", "nobody there",
];

pub fn run(exe: &Path, root: &Path, seed: u64, minutes: u32) -> i32 {
    match play(exe, root, seed, minutes) {
        Ok(()) => 0,
        Err(e) => {
            println!("::error::{e}");
            1
        }
    }
}

fn play(exe: &Path, root: &Path, seed: u64, minutes: u32) -> Result<(), String> {
    println!("== quiet use, seed {seed}, {minutes} minutes");
    let c = Ctx::new(root, "quiet", seed)?;
    c.corpus()?;
    let watcher = Watcher::start(exe, &c.dir)?;
    let probe = Prober::new(true);
    let start = qpc();
    let mut diary: Vec<(i64, &str)> = vec![];
    let mut order: Vec<&str> = vec![];
    while ms(qpc() - start) < f64::from(minutes) * 60_000.0 {
        if order.is_empty() {
            order = ACTIVITIES.to_vec();
            for i in (1..order.len()).rev() {
                order.swap(i, c.rng(0, i as u64) as usize);
            }
        }
        let name = order.pop().unwrap_or_default();
        step(name, 150);
        diary.push((qpc(), name));
        let hand = (name != "nobody there").then(|| Hand::new(c.rng(1, 1 << 40)));
        if let Err(e) = one(name, &App { c: &c, job: Job::new() }) {
            say(&e);
        }
        drop(hand);
    }
    let end = qpc();
    let log = watcher.stop();
    let _ = std::fs::remove_dir_all(&c.dir);
    let gaps = probe.gaps(start, end);
    let real: Vec<&Gap> = gaps.iter().filter(|g| g.ms() >= 200.0).collect();
    let doing = |t: i64| diary.iter().rev().find(|d| d.0 <= t).map_or("", |d| d.1);
    println!("  played {} activities in {:.1} minutes; the window in front was silent for 200 ms or more {} times", diary.len(), ms(end - start) / 60_000.0, real.len());
    let (mut false_alarms, mut notes, mut true_ones, mut unsure) = (0, 0, 0, 0);
    for j in log.iter().filter(|j| j.get("t").str() == "stall") {
        let (a, b, pid) = (j.get("from_qpc").int(), j.get("to_qpc").int(), j.get("victim").get("pid").int());
        let x = answer(j);
        let g = gaps.iter().filter(|g| g.from < b && g.to > a && (i64::from(g.w.pid) == pid || j.get("desktop").bool())).map(Gap::ms).fold(0.0, f64::max);
        let is_real = g >= 150.0;
        let quiet = x.sure == "Unsure" || x.who == "unknown";
        if is_real {
            true_ones += 1;
            unsure += usize::from(quiet);
        } else {
            false_alarms += 1;
            notes += usize::from(!quiet && x.took_ms >= 400.0);
        }
        println!(
            "  {{\"quiet\":\"{}\",\"victim\":\"{}\",\"desktop\":{},\"silence_ms\":{g:.0},\"false_alarm\":{},\"answer\":\"{}\",\"sure\":\"{}\",\"how\":\"{}\",\"took_ms\":{:.0},\"chain\":\"{}\",\"shares\":\"{}\",\"by\":\"{}\",\"event\":{}}}",
            doing(a), j.get("victim").get("name").str(), j.get("desktop").bool(), !is_real, x.who, x.sure, x.how, x.took_ms, x.chain, x.shares, x.by, j.get("event")
        );
    }
    let mut why: std::collections::BTreeMap<String, usize> = Default::default();
    for j in log.iter().filter(|j| j.get("t").str() == "skip") {
        *why.entry(format!("{}: {}", j.get("victim").get("name").str(), j.get("why").str())).or_default() += 1;
    }
    println!("  not looked at: {why:?}");
    for g in real.iter().take(40) {
        println!("  silent {:.0} ms: {} during '{}'", g.ms(), name_of(g.w.pid), doing(g.from));
    }
    log.iter().filter(|j| j.get("t").str() == "error").for_each(|j| println!("  ::error::our program: {}", j.get("text")));
    println!("== quiet: {:.1} minutes, {false_alarms} false alarms ({notes} of them would have been shown), {true_ones} real freezes answered, {unsure} of them with not sure", ms(end - start) / 60_000.0);
    let _: Option<Json> = None;
    Ok(())
}
