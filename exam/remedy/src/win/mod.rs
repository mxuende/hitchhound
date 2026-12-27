//! Plays a scene again and again: before the remedy, with it, after undoing it.
mod act;
mod facts;
mod scenes;
mod sys;
mod window;
use crate::judge::{judge, median};
use scenes::{Remedy, Scene, Victim};
use std::os::windows::io::AsRawHandle;
use std::path::PathBuf;
use std::process::Child;
use std::ptr::{null, null_mut};
use sys::*;
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::System::Threading::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

pub struct Ctx {
    pub dir: PathBuf,
    pub seed: std::cell::Cell<u64>,
}
impl Ctx {
    pub fn next(&self, a: u64, b: u64) -> u64 {
        let mut x = self.seed.get();
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.seed.set(x);
        a + x % (b - a + 1)
    }
}

pub fn main(a: &[String]) -> i32 {
    let opt = |k: &str, d: &str| a.iter().position(|x| x == k).and_then(|i| a.get(i + 1)).cloned().unwrap_or_else(|| d.into());
    match a.first().map(String::as_str) {
        Some("window") => window::main(a.get(1).map_or("cpu|50", String::as_str)),
        Some("gentle") => {
            let r = act::apply(&[&opt("--name", "none.exe")], act::EFFICIENCY);
            println!("{} processes, {}", r.0.len(), r.1);
            0
        }
        Some("facts") => facts::main(&PathBuf::from(opt("--dir", r"D:\rem"))),
        Some("run") => {
            let dir = PathBuf::from(opt("--dir", r"D:\rem"));
            let _ = std::fs::create_dir_all(&dir);
            println!("{}", act::like_home());
            unsafe {
                SetPriorityClass(GetCurrentProcess(), HIGH_PRIORITY_CLASS);
                SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_TIME_CRITICAL);
            }
            privilege("SeDebugPrivilege");
            privilege("SeProfileSingleProcessPrivilege");
            let c = Ctx { dir, seed: std::cell::Cell::new(opt("--seed", "1").parse::<u64>().unwrap_or(1).max(1) * 2_654_435_761) };
            let reps: usize = opt("--reps", "6").parse().unwrap_or(6);
            let only = opt("--only", "all");
            let names: Vec<&String> = (1..a.len()).filter(|i| !a[*i].starts_with("--") && !a[*i - 1].starts_with("--")).map(|i| &a[i]).collect();
            let mut bad = 0;
            for n in names {
                if let Err(e) = scenes::scene(n, &c).and_then(|s| play(n, s, &c, reps, &only)) {
                    println!("SCENE {n} could not be played: {e}");
                    bad += 1;
                }
            }
            i32::from(bad > 0)
        }
        _ => {
            println!("remedy.exe run SCENE... [--dir D:\\rem] [--reps 6] [--seed 1] [--only REMEDY] | facts | scenes: {}", scenes::ALL.join(" "));
            2
        }
    }
}

/// The window under test, however it was opened.
struct Stage {
    window: HWND,
    message: u32,
    child: Child,
    _job: Job,
}
fn open(v: &Victim, c: &Ctx) -> Result<Stage, String> {
    let job = Job::new();
    let me = std::env::current_exe().map_err(|e| e.to_string())?;
    let line = match v {
        Victim::Window(work) => format!("\"{}\" window \"{work}\"", me.display()),
        Victim::Form(script) => {
            let f = c.dir.join("form.ps1");
            std::fs::write(&f, FORM.replace("SCRIPT", script)).map_err(|e| e.to_string())?;
            format!("powershell.exe -NoProfile -STA -ExecutionPolicy Bypass -File {}", f.display())
        }
    };
    let child = start(&line, &c.dir)?;
    job.take(&child);
    for _ in 0..300 {
        sleep(200);
        unsafe {
            let w = match v {
                Victim::Window(_) => FindWindowW(wide(window::CLASS).as_ptr(), null()),
                Victim::Form(_) => FindWindowW(null(), wide("remedy form").as_ptr()),
            };
            let mut p = 0;
            GetWindowThreadProcessId(w, &mut p);
            if !w.is_null() && p == child.id() {
                sleep(1500);
                if !window::to_front(w) {
                    println!("  note: the window did not come to the front");
                }
                return Ok(match v {
                    Victim::Window(_) => Stage { window: w, message: window::ACT, child, _job: job },
                    Victim::Form(_) => Stage { window: FindWindowExW(w, null_mut(), null(), wide("Go").as_ptr()), message: BM_CLICK, child, _job: job },
                });
            }
        }
    }
    Err("the window never opened".into())
}
const FORM: &str = r#"Add-Type -AssemblyName System.Windows.Forms, System.Drawing
$f = New-Object Windows.Forms.Form; $f.Text = 'remedy form'
$b = New-Object Windows.Forms.Button; $b.Text = 'Go'; $f.Controls.Add($b)
$b.Add_Click({ SCRIPT })
[Windows.Forms.Application]::Run($f)"#;

/// One click; how long the window was silent in ms.
fn click(s: &Stage, turn: u64) -> f64 {
    let mut r = 0;
    let t = qpc();
    // No answer in two minutes counts as two minutes; a closed window answers at once and shows up as 0.
    unsafe { SendMessageTimeoutW(s.window, s.message, turn as usize, 0, SMTO_NORMAL, 120_000, &mut r) };
    ms(qpc() - t)
}

/// The culprit at work.
struct Load {
    job: Job,
    children: Vec<Child>,
}
impl Load {
    fn alive(&mut self) -> usize {
        self.children.iter_mut().map(|c| usize::from(matches!(c.try_wait(), Ok(None)))).sum()
    }
}
fn begin(s: &Scene, c: &Ctx, turn: u64) -> Result<Load, String> {
    let job = Job::new();
    let mut children = vec![];
    for (i, l) in s.culprit.iter().enumerate() {
        let k = start(&l.replace('@', &format!("{turn}-{i}")), &c.dir)?;
        job.take(&k);
        children.push(k);
    }
    sleep(s.lead);
    Ok(Load { job, children })
}
fn end(s: &Scene, l: Option<Load>) {
    let had = l.is_some();
    if let Some(l) = l {
        l.job.kill();
    }
    (s.stop)();
    // Some work goes on after its starter is gone: wait until the culprit is quiet, at most 25 s.
    for _ in 0..if had { 25 } else { 0 } {
        let sum = || act::use_of(s.names).iter().map(|u| u.1).sum::<f64>();
        let a = sum();
        sleep(1000);
        if sum() - a < 100.0 {
            break;
        }
    }
}

#[derive(Default)]
struct Phase {
    freeze: Vec<f64>,
    cores: Vec<f64>,
    disk: Vec<f64>,
}
fn measure(s: &Scene, w: &Stage, turn: &mut u64, p: &mut Phase, c: &Ctx) {
    let (t, before) = (qpc(), act::use_of(s.names));
    let mut v = vec![];
    for _ in 0..s.clicks {
        sleep(s.rest + c.next(0, 200) as u32);
        *turn += 1;
        v.push(click(w, *turn));
    }
    let (d, after) = (ms(qpc() - t), act::use_of(s.names));
    let sum = |f: &dyn Fn(&(u32, f64, f64)) -> f64| after.iter().map(|a| f(a) - before.iter().find(|b| b.0 == a.0).map_or(0.0, f)).sum::<f64>();
    p.cores.push(sum(&|u| u.1) / d);
    p.disk.push(sum(&|u| u.2) / 1000.0 / d);
    p.freeze.push(median(&v));
}

fn play(name: &str, s: Scene, c: &Ctx, reps: usize, only: &str) -> Result<(), String> {
    step(&format!("{name}: prepare"), 420);
    (s.prepare)(c)?;
    let w = open(&s.victim, c)?;
    let (mut turn, mut alone) = (0, Phase::default());
    // No culprit to leave out: the click alone is the click with the remedy in place.
    let cured = s.remedies.first().filter(|_| s.culprit.is_empty());
    if let Some((_, Remedy::Setting { on, .. })) = cured {
        on();
        sleep(s.settle);
    }
    (0..3).for_each(|_| measure(&s, &w, &mut turn, &mut alone, c));
    let alone = median(&alone.freeze);
    println!("SCENE {name}: {}; the click alone takes {alone:.0} ms", s.words);
    for (label, r) in &s.remedies {
        if only != "all" && !only.split(',').any(|o| o == *label) {
            continue;
        }
        let mut ph: [Phase; 3] = Default::default();
        let (mut said, mut left, mut dead) = (vec![], 0, 0);
        let mut load: Option<Load> = None;
        if let Remedy::Setting { off, .. } = r {
            off();
        }
        let fresh = matches!(r, Remedy::Setting { restart: true, .. }) || s.each;
        for round in 0..reps {
            step(&format!("{name} / {label} / round {round}"), 400);
            if !fresh && !(s.keep && load.as_mut().is_some_and(|l| l.alive() > 0)) {
                end(&s, load.take());
                load = Some(begin(&s, c, turn)?);
            }
            let mut undo = vec![];
            for (i, p) in ph.iter_mut().enumerate() {
                if fresh {
                    end(&s, load.take());
                }
                if let Remedy::Setting { on, off, .. } = r {
                    said.push(match i { 1 => on(), 2 => off(), _ => String::new() });
                }
                if fresh {
                    load = Some(begin(&s, c, turn)?);
                }
                match (r, i) {
                    (Remedy::Culprit(names, what), 1) => {
                        let (u, bad) = act::apply(names, what);
                        if u.is_empty() || !bad.is_empty() {
                            said.push(format!("changed {} processes; {bad}", u.len()));
                        }
                        undo = u;
                    }
                    (Remedy::Culprit(..), 2) => left += act::undo(&undo),
                    (Remedy::Window(p), 1) => unsafe { SetPriorityClass(w.child.as_raw_handle(), *p); },
                    (Remedy::Window(_), 2) => unsafe { SetPriorityClass(w.child.as_raw_handle(), NORMAL_PRIORITY_CLASS); },
                    _ => {}
                }
                sleep(s.settle);
                measure(&s, &w, &mut turn, p, c);
            }
            dead += usize::from(!s.culprit.is_empty() && load.as_mut().is_some_and(|l| l.alive() == 0));
            if !s.keep {
                end(&s, load.take());
            }
        }
        end(&s, load.take());
        said.retain(|t| !t.is_empty());
        said.sort();
        said.dedup();
        let list = |v: &[f64]| v.iter().map(|x| format!("{x:.0}")).collect::<Vec<_>>().join(" ");
        let [b, i, u] = &ph;
        let row = |f: &dyn Fn(&Phase) -> f64, digits: usize| [b, i, u].map(|p| format!("{:.digits$}", f(p))).join(" ");
        println!(
            "R {name} | {label} | {:?} | alone {alone:.0} | before, with, undone: {} | culprit cores {} MB/s {} | rounds {} / {} / {}{}{}{}",
            judge(alone, &b.freeze, &i.freeze, &u.freeze),
            row(&|p| median(&p.freeze), 0), row(&|p| median(&p.cores), 2), row(&|p| median(&p.disk), 0),
            list(&b.freeze), list(&i.freeze), list(&u.freeze),
            if said.is_empty() { String::new() } else { format!(" | said: {}", said.join("; ").chars().take(400).collect::<String>()) },
            if left > 0 { format!(" | NOT PUT BACK: {left}") } else { String::new() },
            if dead > 0 { format!(" | culprit finished early in {dead} rounds") } else { String::new() },
        );
    }
    step(&format!("{name}: tidy up"), 120);
    (s.tidy)(c);
    Ok(())
}
