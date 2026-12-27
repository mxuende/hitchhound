//! Playing a scene: open the window, let our program watch, play with and without the suspect, compare, judge.
use super::sys::*;
use super::victim::{ACT, ACT2};
use crate::json::Json;
use crate::judge::*;
use std::cell::{Cell, RefCell};
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};
use std::process::Child;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::Arc;
use windows_sys::Win32::System::Console::*;
use windows_sys::Win32::System::Threading::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

pub struct Ctx {
    pub root: PathBuf,
    pub dir: PathBuf,
    state: Cell<u64>,
    windows: RefCell<Vec<Window>>,
    from: Cell<i64>,
    pub view: String,
}

pub fn say(s: &str) {
    println!("  # {}", s.replace(['\r', '\n'], " ").chars().take(300).collect::<String>());
    let _ = std::io::stdout().flush();
}

/// First file that fits a path with one `*` in it.
pub fn find(pattern: &str) -> Result<String, String> {
    let (a, b) = pattern.split_once('*').ok_or("no star")?;
    let mut all: Vec<String> = std::fs::read_dir(a).map_err(|e| format!("{a}: {e}"))?.flatten().map(|e| format!("{a}{}{b}", e.file_name().to_string_lossy())).filter(|p| Path::new(p).exists()).collect();
    all.sort();
    all.pop().ok_or(format!("nothing fits {pattern}"))
}

/// Makes Windows drop what it has cached of a file, as if the computer had just been started.
pub fn forget(path: &Path) {
    use std::os::windows::fs::OpenOptionsExt;
    drop(std::fs::OpenOptions::new().read(true).custom_flags(0x2000_0000).open(path));
}

impl Ctx {
    pub fn new(root: &Path, name: &str, seed: u64) -> Result<Ctx, String> {
        let dir = root.join(format!("{name}-{seed}"));
        std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        let mix = name.bytes().fold(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1, |h, b| (h ^ u64::from(b)).wrapping_mul(0x100_0000_01B3));
        let c = Ctx { root: root.into(), dir, state: Cell::new(mix | 1), windows: RefCell::new(vec![]), from: Cell::new(0), view: String::new() };
        let names = ["photoalbum", "cashbook", "recipes", "timetable", "sketcher", "invoices", "songlist", "mailbox"];
        let view = names[c.rng(0, names.len() as u64 - 1) as usize].to_string();
        Ok(Ctx { view, ..c })
    }
    /// A number from `a` to `b`, the same for the same seed.
    pub fn rng(&self, a: u64, b: u64) -> u64 {
        let mut x = self.state.get();
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.state.set(x);
        a + x.wrapping_mul(0x2545_F491_4F6C_DD1D) % (b - a + 1)
    }
    pub fn window(&self, i: usize) -> Window {
        self.windows.borrow()[i]
    }
    /// The click happens now (for scenes that have to prepare something first).
    pub fn now(&self) {
        self.from.set(qpc());
    }
    fn random_file(&self, path: &Path, mb: u64) -> Result<(), String> {
        if path.metadata().is_ok_and(|m| m.len() == mb << 20) {
            return Ok(());
        }
        let mut f = std::fs::File::create(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let mut x = self.rng(1, u64::MAX / 2) | 1;
        let mut b = vec![0u8; 4 << 20];
        for _ in 0..mb.div_ceil(4) {
            for w in b.chunks_exact_mut(8) {
                x ^= x << 13;
                x ^= x >> 7;
                x ^= x << 17;
                w.copy_from_slice(&x.to_le_bytes());
            }
            f.write_all(&b).map_err(|e| e.to_string())?;
        }
        f.set_len(mb << 20).and_then(|()| f.sync_all()).map_err(|e| e.to_string())?;
        drop(f);
        forget(path);
        Ok(())
    }
    pub fn blob(&self, name: &str, mb: u64) -> Result<String, String> {
        step(&format!("making {name}"), 240);
        let p = self.dir.join(name);
        self.random_file(&p, mb)?;
        Ok(p.display().to_string())
    }
    pub fn blobs(&self, name: &str, n: u64, mb: u64) -> Result<String, String> {
        step(&format!("making {name}"), 400);
        let p = self.dir.join(name);
        std::fs::create_dir_all(&p).map_err(|e| e.to_string())?;
        (0..n).try_for_each(|i| self.random_file(&p.join(format!("film{i}.bin")), mb))?;
        Ok(p.display().to_string())
    }
    /// Many real files of a real program: Git for Windows, about 400 MB.
    pub fn corpus(&self) -> Result<String, String> {
        let p = self.root.join("corpus");
        if !p.join("done").exists() {
            step("copying the corpus", 300);
            let mut c = start(&format!(r#"robocopy.exe "C:\Program Files\Git" {} /E /MT:16"#, p.display()), &self.root, NORMAL)?;
            let _ = c.wait();
            std::fs::write(p.join("done"), "").map_err(|e| e.to_string())?;
        }
        Ok(p.display().to_string())
    }
    /// A text without line breaks for as long as a paragraph, `mb` big (0 = a few lines).
    pub fn letter(&self, name: &str, mb: u64) -> Result<String, String> {
        let p = self.dir.join(name);
        let line = format!("{}\r\n", "The quick brown fox jumps over the lazy dog and then goes home for dinner. ".repeat(8));
        std::fs::write(&p, line.repeat((((mb << 20) as usize) / line.len()).max(5))).map_err(|e| e.to_string())?;
        forget(&p);
        Ok(p.display().to_string())
    }
    pub fn picture(&self, name: &str, side: u32) -> Result<String, String> {
        let p = self.dir.join(name);
        let row = (side * 3).div_ceil(4) * 4;
        let mut b = Vec::with_capacity((row * side + 54) as usize);
        b.extend_from_slice(b"BM");
        for v in [row * side + 54, 0, 54, 40, side, side, 1 | 24 << 16, 0, row * side, 2835, 2835, 0, 0] {
            b.extend_from_slice(&v.to_le_bytes());
        }
        b.extend((0..row * side).map(|i| (i / row / 7 + i % row / 5) as u8));
        std::fs::write(&p, b).map_err(|e| e.to_string())?;
        Ok(p.display().to_string())
    }
}

/// The virus scanner leaves the scene's folder alone, or not.
pub fn exclude(c: &Ctx, on: bool) -> Result<(), String> {
    let r = ps(&format!("{}-MpPreference -ExclusionPath '{}'; (Get-MpPreference).ExclusionPath -join ','", if on { "Add" } else { "Remove" }, c.dir.display()));
    if r.to_lowercase().contains(&c.dir.display().to_string().to_lowercase()) != on {
        return Err(format!("the exclusion did not change: {r}"));
    }
    sleep(2_500);
    Ok(())
}

pub fn post(w: &Window, m: u32, a: usize) {
    unsafe { PostMessageW(w.hwnd as _, m, a, 0) };
}
/// Lets a file fall into a window, as if dragged there from a folder.
pub fn drop_file(w: &Window, path: &str) {
    use windows_sys::Win32::System::Memory::*;
    let name: Vec<u16> = path.encode_utf16().chain([0, 0]).collect();
    unsafe {
        let h = GlobalAlloc(GHND, 20 + name.len() * 2);
        let p = GlobalLock(h) as *mut u32;
        // DROPFILES: where the names begin, a point, not the frame, wide letters
        for (i, v) in [20, 40, 40, 0, 1].into_iter().enumerate() {
            p.add(i).write(v);
        }
        std::ptr::copy_nonoverlapping(name.as_ptr(), p.add(5).cast(), name.len());
        GlobalUnlock(h);
        if PostMessageW(w.hwnd as _, WM_DROPFILES, h as usize, 0) == 0 {
            say("the window does not take the file");
        }
    }
}
/// What a .NET form wrote into its label.
pub fn label(w: &Window) -> String {
    child(w, "WindowsForms10.STATIC").map_or(String::new(), |h| title_of(h as _))
}
pub fn press_button(w: &Window, n: usize) {
    if let Some(b) = children(w).into_iter().filter(|h| class_of(*h as _).to_uppercase().contains("BUTTON")).nth(n) {
        unsafe { PostMessageW(b as _, BM_CLICK, 0, 0) };
    } else {
        say("no button to press");
    }
}

// ---- suspects --------------------------------------------------------------------------

/// Programs at work until dropped.
pub struct Suspect {
    stop: Arc<AtomicBool>,
    job: Arc<Job>,
    threads: Vec<std::thread::JoinHandle<()>>,
    line: String,
}
pub type Begin = Box<dyn Fn(&Ctx) -> Option<Suspect>>;

pub fn nobody() -> Begin {
    Box::new(|_| None)
}
fn begin(n: usize, line: String, flags: u32, again: bool) -> Begin {
    Box::new(move |c| {
        let (stop, job) = (Arc::new(AtomicBool::new(false)), Arc::new(Job::new()));
        let turn = qpc();
        let threads = (0..n)
            .map(|i| {
                let (stop, job, dir) = (stop.clone(), job.clone(), c.dir.clone());
                let line = line.replace('#', &i.to_string()).replace('@', &turn.to_string());
                let _ = std::fs::create_dir_all(dir.join(format!("o{i}")));
                std::thread::spawn(move || loop {
                    match start(&line, &dir, flags) {
                        Ok(mut child) => {
                            job.take(&child);
                            let _ = child.wait();
                        }
                        Err(e) => return say(&e),
                    }
                    let _ = std::fs::remove_file(dir.join(format!("{i}.7z")));
                    if stop.load(Relaxed) || !again {
                        return;
                    }
                })
            })
            .collect();
        Some(Suspect { stop, job, threads, line: line.clone() })
    })
}
/// `n` of them at a time, started again whenever one ends. `#` in the line is the number of the copy.
pub fn load(n: usize, line: String, flags: u32) -> Begin {
    begin(n, line, flags, true)
}
/// Started once per turn; `@` is different every time.
pub fn once(line: String, flags: u32) -> Begin {
    begin(1, line, flags, false)
}
impl Suspect {
    /// All of them are still there?
    fn alive(&self) -> usize {
        self.threads.iter().filter(|t| !t.is_finished()).count()
    }
}
impl Drop for Suspect {
    fn drop(&mut self) {
        self.stop.store(true, Relaxed);
        for _ in 0..20 {
            self.job.kill();
            sleep(50);
            if self.alive() == 0 {
                break;
            }
        }
        if self.line.contains("MpCmdRun") {
            ps("& 'C:\\Program Files\\Windows Defender\\MpCmdRun.exe' -Scan -Cancel");
        }
    }
}

// ---- windows ---------------------------------------------------------------------------

pub struct Opened {
    line: String,
    class: &'static str,
    exe: &'static str,
    works: Vec<String>,
}
impl Opened {
    pub fn view(one: &str, two: &str) -> Opened {
        Opened { line: String::new(), class: "RealworldView", exe: "", works: vec![one.into(), two.into()] }
    }
    pub fn form(one: &str, two: &str) -> Opened {
        Opened { line: String::new(), class: "WindowsForms10", exe: "powershell.exe", works: vec![one.into(), two.into()] }
    }
    pub fn app(exe: &'static str, line: &str, class: &'static str) -> Opened {
        Opened { line: line.into(), class, exe, works: vec![] }
    }
    pub fn open(&self, c: &Ctx, job: &Job) -> Result<(Window, Option<std::sync::mpsc::Receiver<String>>), String> {
        use std::os::windows::process::CommandExt;
        use std::process::{Command, Stdio};
        step(&format!("opening {} {}", self.exe, self.class), 90);
        let before = windows();
        let mut lines = None;
        if self.exe.is_empty() {
            let exe = c.dir.join(format!("{}.exe", c.view));
            if !exe.exists() {
                std::fs::copy(std::env::current_exe().map_err(|e| e.to_string())?, &exe).map_err(|e| e.to_string())?;
            }
            let mut p = Command::new(&exe).arg("view").args(&self.works).current_dir(&c.dir).creation_flags(CREATE_NO_WINDOW).stdin(Stdio::null()).stdout(Stdio::piped()).spawn().map_err(|e| e.to_string())?;
            job.take(&p);
            let out = p.stdout.take().ok_or("no output")?;
            let (tx, rx) = std::sync::mpsc::channel();
            std::thread::spawn(move || {
                for l in std::io::BufReader::new(out).lines().map_while(Result::ok) {
                    let _ = tx.send(l);
                }
                let _ = p.wait();
            });
            lines = Some(rx);
        } else if self.line.is_empty() {
            let form = std::env::current_dir().map_err(|e| e.to_string())?.join(r"exam\realworld\form.ps1");
            let p = Command::new(self.exe)
                .args(["-NoProfile", "-STA", "-ExecutionPolicy", "Bypass", "-File"])
                .arg(form)
                .args(&self.works)
                .creation_flags(CREATE_NO_WINDOW)
                .stdin(Stdio::null())
                .spawn()
                .map_err(|e| e.to_string())?;
            job.take(&p);
        } else {
            job.take(&start(&self.line, &c.dir, 0)?);
        }
        let exe = if self.exe.is_empty() { format!("{}.exe", c.view) } else { self.exe.to_string() };
        let w = new_window(&before, |w| class_of(w.hwnd as _).starts_with(self.class) && name_of(w.pid) == exe, 60).ok_or(format!("{exe}: no window appeared"))?;
        Ok((w, lines))
    }
}

type Hook<T> = Box<dyn Fn(&Ctx) -> T>;
type Go = Box<dyn Fn(&Ctx, &Window, bool, u32)>;
pub struct Scene {
    pub windows: Vec<Opened>,
    /// Once, before anything is opened.
    pub prepare: Hook<Result<(), String>>,
    /// Once, when the windows are open.
    pub opened: Box<dyn Fn(&Ctx, &Window)>,
    /// Before every turn: true = with the suspect.
    pub before: Box<dyn Fn(&Ctx, bool) -> Result<(), String>>,
    pub suspect: Begin,
    /// The click: window, with the suspect?, number of the turn.
    pub go: Go,
    pub tidy: Hook<()>,
    pub after: Hook<()>,
    /// How long the suspect works before the click, and the rest after a turn, in ms.
    pub lead: u32,
    pub rest: u32,
    pub cast: Cast,
    /// The control uses the second window (a program with a small document instead of a huge one).
    pub by_window: bool,
}
impl Default for Scene {
    fn default() -> Scene {
        Scene {
            windows: vec![],
            prepare: Box::new(|_| Ok(())),
            opened: Box::new(|_, _| ()),
            before: Box::new(|_, _| Ok(())),
            suspect: nobody(),
            go: Box::new(|_, w, with, _| post(w, if with { ACT } else { ACT2 }, 0)),
            tidy: Box::new(|_| ()),
            after: Box::new(|_| ()),
            lead: 3_000,
            rest: 5_000,
            cast: Cast::default(),
            by_window: false,
        }
    }
}

// ---- our program -----------------------------------------------------------------------

pub struct Watcher {
    child: Child,
    pub log: PathBuf,
}
impl Watcher {
    pub fn start(exe: &Path, dir: &Path, seed: u64) -> Result<Watcher, String> {
        use std::os::windows::process::CommandExt;
        use std::process::{Command, Stdio};
        step("starting our program", 60);
        let log = dir.join("answers.jsonl");
        let mut child = Command::new(exe)
            // even seeds: exactly as it is installed; odd seeds: with the third way of noticing, for comparison
            .args(["watch", "--no-limit", "--detector", if seed % 2 == 0 { "both" } else { "all" }, "--log"])
            .arg(&log)
            .creation_flags(CREATE_NEW_PROCESS_GROUP)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .map_err(|e| format!("{}: {e}", exe.display()))?;
        let mut line = String::new();
        std::io::BufReader::new(child.stdout.take().ok_or("no output")?).read_line(&mut line).map_err(|e| e.to_string())?;
        if line.trim() != "ready" {
            return Err(format!("our program said '{}' instead of ready", line.trim()));
        }
        Ok(Watcher { child, log })
    }
    /// Ends it as a closed console would; returns its log.
    pub fn stop(mut self) -> Vec<Json> {
        self.end();
        std::fs::read_to_string(&self.log).unwrap_or_default().lines().filter_map(|l| Json::parse(l).ok()).collect()
    }
    fn end(&mut self) {
        if matches!(self.child.try_wait(), Ok(Some(_))) {
            return;
        }
        step("stopping our program", 60);
        unsafe { GenerateConsoleCtrlEvent(CTRL_BREAK_EVENT, self.child.id()) };
        for i in 0..300 {
            if let Ok(Some(s)) = self.child.try_wait() {
                if !s.success() {
                    println!("::error::our program ended with {s}");
                }
                break;
            }
            if i == 299 {
                println!("::error::our program did not stop within 30 s");
                let _ = self.child.kill();
                ps("logman query -ets | select-string 'Test' | % { logman stop ($_.Line -split '  ')[0] -ets }");
            }
            sleep(100);
        }
    }
}
impl Drop for Watcher {
    fn drop(&mut self) {
        self.end();
    }
}

/// Somebody at the mouse.
pub struct Hand(Arc<AtomicBool>);
impl Hand {
    pub fn new(mut x: u64) -> Hand {
        let stop = Arc::new(AtomicBool::new(false));
        let s = stop.clone();
        std::thread::spawn(move || {
            unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_HIGHEST) };
            while !s.load(Relaxed) {
                x = x.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
                nudge((x >> 40) as i32 % 5 - 2, (x >> 50) as i32 % 5 - 2);
                sleep(120 + (x >> 33) as u32 % 700);
            }
        });
        Hand(stop)
    }
}
impl Drop for Hand {
    fn drop(&mut self) {
        self.0.store(true, Relaxed);
    }
}

// ---- the play --------------------------------------------------------------------------

struct Turn {
    rep: u32,
    with: bool,
    w: Window,
    from: i64,
    to: i64,
    freeze: f64,
    gaps: String,
}

#[derive(Default)]
pub struct Tally {
    pub name: String,
    pub truth: String,
    pub with: f64,
    pub without: f64,
    pub marks: Vec<Mark>,
    pub extra_bad: usize,
    pub extra: usize,
    pub trouble: String,
}

/// Waits until the window has answered without a pause for a while.
fn settled(p: &Prober, from: i64, limit_s: u32) -> bool {
    let mut calm = qpc();
    loop {
        sleep(20);
        if p.silent() > 40.0 {
            calm = qpc();
        }
        if ms(qpc() - from) > 1_300.0 && ms(qpc() - calm) > 900.0 {
            return true;
        }
        if ms(qpc() - from) > f64::from(limit_s) * 1000.0 {
            return false;
        }
    }
}

pub fn play(name: &str, seed: u64, reps: u32, exe: &Path, root: &Path) -> Result<Tally, String> {
    let started = qpc();
    println!("== {name}, seed {seed}");
    let c = Ctx::new(root, name, seed)?;
    let s = super::scenes::scene(name, &c)?;
    step(&format!("{name}: prepare"), 300);
    (s.prepare)(&c)?;
    let watcher = Watcher::start(exe, &c.dir, seed)?;
    let job = Job::new();
    let mut lines = None;
    for o in &s.windows {
        let (w, l) = o.open(&c, &job)?;
        c.windows.borrow_mut().push(w);
        lines = lines.or(l);
    }
    // Our own window keeps its own time. Asking it from outside would disturb it: a window that waits for another
    // window is woken by every question, and answers although it is frozen.
    let own = lines.is_some() && s.windows[0].exe.is_empty();
    let main = c.window(0);
    let opened = qpc();
    step(&format!("{name}: settling"), 120);
    to_front(&main);
    (s.opened)(&c, &main);
    let hand = Hand::new(seed);
    let probe = Prober::new(false);
    while ms(qpc() - opened) < 12_500.0 {
        sleep(100);
    }
    let mut turns: Vec<Turn> = vec![];
    let mut odd = None;
    if let (true, Some(l)) = (own, &lines) {
        l.try_iter().for_each(drop); // the line with its window number
    }
    for rep in 0..reps {
        let first = c.rng(0, 1) == 0;
        for with in [first, !first] {
            let at = format!("{name}: turn {rep} {}", if with { "with" } else { "without" });
            step(&at, 60);
            (s.before)(&c, with)?;
            let w = if s.by_window && !with { c.window(1) } else { main };
            if !own {
                probe.aim(&w);
            }
            if !to_front(&w) {
                let f = front();
                say(&format!("not in front; {} {} '{}' is", name_of(f.pid), class_of(f.hwnd as _), title_of(f.hwnd as _)));
            }
            let suspect = if with { (s.suspect)(&c) } else { None };
            step(&at, 30 + s.lead / 1000);
            sleep(if suspect.is_some() { s.lead } else { 1_000 });
            if suspect.is_some() && !to_front(&w) {
                say("the suspect took the front");
            }
            let alive = suspect.as_ref().map(Suspect::alive);
            step(&at, 130);
            c.now();
            (s.go)(&c, &w, with, turns.len() as u32);
            let from = c.from.get();
            let mut told = None;
            if let (true, Some(l)) = (own, &lines) {
                told = l.recv_timeout(std::time::Duration::from_secs(100)).ok().and_then(|l| Json::parse(&l).ok());
                match &told {
                    Some(j) if !j.get("said").str().starts_with("done") => odd = Some(j.get("said").str().to_string()),
                    Some(_) => {}
                    None => say("still frozen after 100 s"),
                }
                sleep(400);
            } else if !settled(&probe, from, 100) {
                say("still frozen after 100 s");
            }
            let to = qpc();
            step(&format!("{at}, cleaning up"), 90);
            let ended = suspect.as_ref().map(Suspect::alive);
            drop(suspect);
            (s.tidy)(&c);
            (s.after)(&c);
            if class_of(w.hwnd as _).starts_with("WindowsForms10") && turns.len() < 2 {
                say(&format!("the form says '{}'", label(&w)));
            }
            let gaps = probe.gaps(from, to);
            let freeze = if own { ms(told.as_ref().map_or(to, |j| j.get("to").int()) - from) } else { gaps.iter().map(Gap::ms).fold(0.0, f64::max) };
            if with && alive.is_some_and(|a| a == 0) {
                say(&format!("turn {rep}: the suspect was gone before the click"));
            }
            let _ = ended;
            let gaps = gaps.iter().take(6).map(|g| format!("{:.0}+{:.0}", ms(g.from - from), g.ms())).collect::<Vec<_>>().join(" ");
            turns.push(Turn { rep, with, w, from, to, freeze, gaps });
            sleep(s.rest);
        }
    }
    drop(hand);
    let log = watcher.stop();
    if let Some(l) = odd {
        say(&format!("the window said {l}"));
    }
    // Some programs hand their window over to a copy that was there before; close politely, then end what is ours.
    c.windows.borrow().iter().for_each(|w| post(w, WM_CLOSE, 0));
    sleep(500);
    drop(job);
    step("removing the scene", 120);
    sleep(500);
    let _ = std::fs::remove_dir_all(&c.dir);
    let t = report(name, seed, &s.cast, &turns, &log);
    say(&format!("{name} took {:.0} s", ms(qpc() - started) / 1000.0));
    Ok(t)
}

fn report(name: &str, seed: u64, cast: &Cast, turns: &[Turn], log: &[Json]) -> Tally {
    let of = |with: bool| turns.iter().filter(|t| t.with == with).map(|t| t.freeze).collect::<Vec<_>>();
    let (with, without) = (of(true), of(false));
    let t = truth(&with, &without);
    let mut tally = Tally { name: name.into(), truth: format!("{t:?}: {}", list(cast, t)), with: median(&with), without: median(&without), ..Tally::default() };
    println!("  truth: {} (longest silence with the suspect {:?}, without {:?})", tally.truth, with.iter().map(|x| x.round() as i64).collect::<Vec<_>>(), without.iter().map(|x| x.round() as i64).collect::<Vec<_>>());
    let stalls: Vec<&Json> = log.iter().filter(|j| j.get("t").str() == "stall").collect();
    let overlaps = |j: &Json, a: i64, b: i64| j.get("from_qpc").int() < b && j.get("to_qpc").int() > a;
    let mut used = vec![false; stalls.len()];
    for x in turns {
        let victim = name_of_log(log, x.w.pid);
        let mut mine: Vec<(usize, Answer)> = vec![];
        for (i, j) in stalls.iter().enumerate() {
            if j.get("victim").get("pid").int() == i64::from(x.w.pid) && !j.get("desktop").bool() && overlaps(j, x.from, x.to) {
                used[i] = true;
                mine.push((i, answer(j)));
            }
        }
        let e = expected(t, x.with, x.freeze, tally.without, !mine.is_empty());
        let mark_of = |a: Option<&Answer>| mark(cast, e, a, &victim);
        // Every verdict would be shown to the user: a wrong one counts even if an earlier one was right.
        let a = mine.iter().map(|m| &m.1).find(|a| mark_of(Some(a)).bad()).or(mine.first().map(|m| &m.1));
        let m = mark_of(a);
        if e == Truth::NoFreeze && !m.bad() {
            println!("  {{\"scene\":\"{name}\",\"rep\":{},\"with\":{},\"freeze_ms\":{:.0},\"answer\":\"{}\"}}", x.rep, x.with, x.freeze, a.map_or("silence".into(), |a| format!("{} ({}) {}", a.who, a.sure, a.chain)));
            continue;
        }
        tally.marks.push(m);
        let skipped: Vec<String> = log
            .iter()
            .filter(|j| j.get("t").str() == "skip" && j.get("victim").get("pid").int() == i64::from(x.w.pid) && overlaps(j, x.from, x.to))
            .map(|j| format!("{} ({:.0} ms, {})", j.get("why").str(), ms(j.get("to_qpc").int() - j.get("from_qpc").int()), j.get("by").str()))
            .collect();
        let none = Answer::default();
        let y = a.unwrap_or(&none);
        let o = Json::obj([
            ("scene", name.into()),
            ("seed", seed.into()),
            ("rep", x.rep.into()),
            ("with", x.with.into()),
            ("freeze_ms", x.freeze.round().into()),
            ("silences", x.gaps.clone().into()),
            ("expected", list(cast, e).into()),
            ("answer", (if a.is_some() { y.who.as_str() } else { "" }).into()),
            ("sure", y.sure.clone().into()),
            ("how", y.how.clone().into()),
            ("took_ms", y.took_ms.round().into()),
            ("chain", y.chain.clone().into()),
            ("shares", y.shares.clone().into()),
            ("noticed_by", y.by.clone().into()),
            ("after_ms", y.after_ms.into()),
            ("answers", mine.len().into()),
            ("skipped", skipped.join("; ").into()),
            ("result", format!("{m:?}").into()),
        ]);
        println!("  {o}");
    }
    for (i, j) in stalls.iter().enumerate().filter(|(i, _)| !used[*i]) {
        let a = answer(j);
        let turn = turns.iter().find(|x| overlaps(j, x.from - freq() * 3, x.to));
        let known = turn.is_some_and(|x| x.with) && mark(cast, Truth::Suspect, Some(&a), "") == Mark::Right;
        let quiet = a.sure == "Unsure" || a.who == "unknown";
        tally.extra += 1;
        // Outside our clicks we do not know the truth; naming the program that really was at work is no scandal.
        let bad = !quiet && !known;
        tally.extra_bad += usize::from(bad);
        println!(
            "  {{\"extra\":{i},\"scene\":\"{name}\",\"victim\":\"{}\",\"desktop\":{},\"answer\":\"{}\",\"sure\":\"{}\",\"how\":\"{}\",\"took_ms\":{:.0},\"chain\":\"{}\",\"shares\":\"{}\",\"by\":\"{}\",\"during\":\"{}\",\"unexplained\":{bad}}}",
            j.get("victim").get("name").str(), j.get("desktop").bool(), a.who, a.sure, a.how, a.took_ms, a.chain, a.shares, a.by,
            turn.map_or("between".into(), |x| format!("turn {} {}", x.rep, if x.with { "with" } else { "without" }))
        );
    }
    for j in log.iter().filter(|j| j.get("t").str() == "error") {
        println!("  ::error::our program: {}", j.get("text").str());
    }
    tally
}

/// The program's own file name as our program saw it.
fn name_of_log(log: &[Json], pid: u32) -> String {
    log.iter().filter(|j| j.get("victim").get("pid").int() == i64::from(pid)).map(|j| j.get("victim").get("name").str().to_lowercase()).find(|n| !n.is_empty()).unwrap_or_default()
}

pub fn table(all: &[Tally]) {
    println!("== table");
    println!("{:<20}|{:>7}|{:>7}|{:>4}|{:>5}|{:>6}|{:>6}|{:>4}|{:>4}|{:>5}|{:>6}| truth", "scene", "with", "without", "n", "right", "unsure", "missed", "half", "kind", "WRONG", "extra");
    let count = |t: &Tally, f: &dyn Fn(Mark) -> bool| t.marks.iter().filter(|m| f(**m)).count();
    let mut sum = [0usize; 8];
    for t in all {
        let v = [
            t.marks.len(),
            count(t, &|m| m == Mark::Right),
            count(t, &|m| m == Mark::Unsure),
            count(t, &|m| m == Mark::Missed),
            count(t, &|m| m == Mark::Half),
            count(t, &|m| m == Mark::KindOnly),
            count(t, &Mark::bad),
            t.extra_bad,
        ];
        sum.iter_mut().zip(v).for_each(|(s, v)| *s += v);
        println!("{:<20}|{:>7.0}|{:>7.0}|{:>4}|{:>5}|{:>6}|{:>6}|{:>4}|{:>4}|{:>5}|{:>3}/{:<2}| {}{}", t.name, t.with, t.without, v[0], v[1], v[2], v[3], v[4], v[5], v[6], v[7], t.extra, t.truth, t.trouble);
    }
    println!("{:<20}|{:>7}|{:>7}|{:>4}|{:>5}|{:>6}|{:>6}|{:>4}|{:>4}|{:>5}|{:>6}|", "sum", "", "", sum[0], sum[1], sum[2], sum[3], sum[4], sum[5], sum[6], sum[7]);
}
