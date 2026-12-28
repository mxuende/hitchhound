//! The person: opens programs, types, reads, looks out of the window, comes back. Programs stay open all day, as they do.
use super::crew::Crew;
use super::evidence::Watch;
use super::sys::*;
use super::{view, web};
use crate::day::{self, Person, Plant};
use crate::life::Life;
use crate::judge::Truth;
use crate::rng::Rng;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::sync::Mutex;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

#[path = "wild.rs"]
pub mod wild;

/// 0 = no, 1 = film, 2 = presentation fill the screen.
pub static FULL: AtomicU32 = AtomicU32::new(0);
pub static DOING: Mutex<String> = Mutex::new(String::new());

/// A freeze we caused: whose window (none = whatever is in front) and in which time.
pub struct Planted {
    /// Its number in the day of this person.
    pub index: usize,
    pub hold_ms: u64,
    pub truth: Truth,
    pub pid: Option<u32>,
    pub from: i64,
    pub to: i64,
}

pub struct Player {
    pub life: Life,
    pub r: Rng,
    pub dir: PathBuf,
    pub crew: Crew,
    pub job: Job,
    /// Work in the background, started now and then.
    pub side: Job,
    windows: HashMap<String, (Window, i64)>,
    pub planted: Vec<Planted>,
    pub diary: Vec<(i64, String)>,
    pub trouble: Vec<String>,
    office: Option<String>,
    n: u64,
}

pub fn say(s: &str) {
    println!("  # {}", s.replace(['\r', '\n'], " ").chars().take(300).collect::<String>());
}

const EDGE: &str = r"C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe";
const CHROME: &str = r"C:\Program Files\Google\Chrome\Application\chrome.exe";
const ZIP: &str = r#""C:\Program Files\7-Zip\7z.exe""#;
const SAYINGS: &[&str] = &[
    "Dear all, thank you for the quick answer. ", "We should talk about this on Monday. ", "The numbers in the table are not final yet. ", "Please find the list below. ", "I will be a little late today. ",
    "Buy milk, bread and coffee. ", "This chapter is about the history of the town. ", "Remember to call the dentist. ", "fn main() { println!(\"hello\"); }\n", "Best regards\n",
];

impl Player {
    pub fn new(life: Life, dir: &Path, crew: Crew, job: Job) -> Player {
        let office = [r"C:\Program Files\LibreOffice\program\soffice.exe"].into_iter().find(|p| Path::new(p).exists()).map(str::to_string);
        Player { r: Rng::new(life.seed, "person"), life, dir: dir.into(), crew, job, side: Job::new(), windows: HashMap::new(), planted: vec![], diary: vec![], trouble: vec![], office, n: 0 }
    }
    fn path(&self, f: &str) -> String {
        self.dir.join(f).display().to_string()
    }
    fn browser(&self) -> (&'static str, &'static str) {
        let edge = match (self.life.fixed, self.life.level("browser")) {
            (Some(p), _) => matches!(p, Person::Office | Person::Parent),
            (None, 2) => self.n % 2 == 0,
            (None, b) => b == 0,
        };
        if edge { (EDGE, "msedge.exe") } else { (CHROME, "chrome.exe") }
    }

    // ---- hands and eyes ----------------------------------------------------------------

    /// Reads, thinks, looks around: some movement of the mouse, sometimes none for a while.
    pub fn think(&mut self, a: u64, b: u64) {
        let pace = [100, 35, 180][usize::from(self.life.level("pace"))];
        let until = qpc() + (self.r.skewed(a, b) * pace / 100) as i64 * freq() / 1000;
        while qpc() < until {
            if self.mouse() && self.r.chance(30) {
                nudge(self.r.range(0, 60) as i32 - 30, self.r.range(0, 40) as i32 - 20);
            }
            let left = ms((until - qpc()).max(0)) as u64 + 1;
            sleep(self.r.range(150, 900).min(left) as u32);
        }
    }
    fn mouse(&self) -> bool {
        self.life.level("keys") == 0
    }
    fn write(&mut self, sentences: u64) {
        for _ in 0..sentences {
            let s = *self.r.pick(SAYINGS);
            human_typing(s, &mut self.r);
            self.think(200, 1500);
        }
    }
    fn look_around(&mut self, w: &Window, turns: u64) {
        for _ in 0..turns {
            if !self.mouse() {
                for _ in 0..self.r.range(1, 4) {
                    press(&[*self.r.pick(&[VK_NEXT, VK_NEXT, VK_DOWN, VK_UP, VK_PRIOR])]);
                    self.think(300, 2_500);
                }
                continue;
            }
            let (x, y) = (self.r.range(25, 70) as f64 / 100.0, self.r.range(35, 75) as f64 / 100.0);
            point_at(w, x, y);
            for _ in 0..self.r.range(1, 6) {
                wheel(if self.r.chance(80) { -1 } else { 1 });
                sleep(self.r.range(30, 160) as u32);
            }
            self.think(500, 5_000);
        }
    }

    // ---- windows -------------------------------------------------------------------------

    /// The window called `key`: brought to the front, or opened if it is not there (any more).
    fn window(&mut self, key: &str, line: &str, exe: &str, class: &str) -> Option<Window> {
        if let Some((w, _)) = self.windows.get(key).filter(|(w, _)| alive(w)) {
            let w = *w;
            to_front(&w);
            self.think(200, 900);
            return Some(w);
        }
        step(&format!("opening {key}"), 300); // a computer that starts and is scanned may need minutes for one window
        let before = windows();
        match start(line, &self.dir, 0) {
            Ok(c) => self.job.take(&c),
            Err(e) => {
                self.trouble.push(e);
                return None;
            }
        }
        let Some(w) = new_window(&before, |w| class_of(w.hwnd as _).starts_with(class) && (exe.is_empty() || name_of(w.pid) == exe), 45) else {
            self.trouble.push(format!("{key}: no window of {exe} ({class}) appeared; new: {}", windows().iter().filter(|w| !before.iter().any(|b| b.hwnd == w.hwnd)).map(|w| format!("{} {}", name_of(w.pid), class_of(w.hwnd as _))).collect::<Vec<_>>().join(", ")));
            return None;
        };
        self.arrange(&w);
        to_front(&w);
        self.windows.insert(key.into(), (w, qpc()));
        self.think(800, 3_000);
        self.tidy(key);
        Some(w)
    }
    fn arrange(&mut self, w: &Window) {
        unsafe {
            match self.life.level("layout") {
                1 => drop(ShowWindow(w.hwnd as _, SW_MAXIMIZE)),
                2 => {
                    let (sw, sh) = (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN) - 50);
                    SetWindowPos(w.hwnd as _, std::ptr::null_mut(), if self.windows.len() % 2 == 0 { 0 } else { sw / 2 }, 0, sw / 2, sh, SWP_NOZORDER | SWP_ASYNCWINDOWPOS);
                }
                _ => {}
            }
        }
    }
    /// Tidy people close what they do not need any more.
    fn tidy(&mut self, but: &str) {
        self.windows.retain(|_, (w, _)| alive(w));
        while self.life.fixed.is_none() && self.life.level("windows") == 0 && self.life.level("evening") == 0 && self.windows.len() > 4 {
            let Some(k) = self.windows.iter().filter(|(k, _)| *k != but && *k != "book").min_by_key(|(_, x)| x.1).map(|(k, _)| k.clone()) else { return };
            self.shut(&k);
        }
    }
    fn shut(&mut self, key: &str) {
        if let Some((w, _)) = self.windows.remove(key) {
            close(&w);
            sleep(700);
        }
    }
    /// Uses the window until it is `seconds` old: our program leaves out programs that are still starting.
    fn until_old(&mut self, key: &str, seconds: f64) {
        if self.life.fixed.is_none() {
            return;
        }
        while self.windows.get(key).is_some_and(|(_, t)| ms(qpc() - t) < seconds * 1000.0) {
            self.think(400, 1500);
        }
    }
    fn browse(&mut self, key: &str, urls: &[String]) -> Option<Window> {
        let (path, exe) = self.browser();
        let profile = self.path("browser");
        let line = format!("\"{path}\" --no-first-run --no-default-browser-check --disable-sync --autoplay-policy=no-user-gesture-required --user-data-dir={profile} --new-window {}", urls.join(" "));
        self.window(key, &line, exe, "Chrome_WidgetWin_1")
    }
    fn url(&mut self, kind: &str) -> String {
        format!("http://127.0.0.1:{}/{kind}/{}", web::PORT, self.r.range(1, 60))
    }
    fn tabs(&mut self) -> Option<Window> {
        let many: Vec<String> = ["mail", "news", "article", "sheet", "news", "article", "news", "sheet", "article", "news", "mail", "article"].iter().cycle().take(30).map(|k| self.url(k)).collect();
        let n = match (self.life.fixed, self.life.level("tabs")) {
            (None, _) if self.life.level("thirty") > 0 => 30,
            (Some(Person::Office), _) | (None, 2) => 12,
            (None, 1) => 1,
            _ => 7,
        };
        self.browse("tabs", &many[..n])
    }
    /// Types an address into the browser that is in front.
    fn go_to(&mut self, url: &str) {
        press(&[VK_CONTROL, b'L' as u16]);
        sleep(300);
        for c in url.chars() {
            typing(&c.to_string());
        }
        sleep(200);
        press(&[VK_RETURN]);
        self.think(800, 3_000);
    }
    fn book_line(&self) -> String {
        let name = self.crew.book.clone();
        let c = &self.crew;
        let (d, net) = (self.dir.display().to_string(), "192.0.2.#");
        let works = [
            "cpu|40".to_string(),
            format!(r"read|{d}\records.bin|12|64"),
            format!(r"save|{d}\book.sav|200"),
            format!(r"told|{d}\told.txt"),
            format!("lock|{}", c.lock(1)),
            format!(r"insist|{d}\shared.dat"),
            format!("ask|{}", c.pipe("helper")),
            format!("ask|{}", c.pipe("relay")),
            format!("tell|{}", c.title()),
            "rest|0".into(),
            format!("ask|{}", c.pipe("single")),
            format!(r"look|\\{net}\files\letter.txt"),
            format!("fetch|{net}|2500"),
            format!(r"insist|{d}\report.bin"),
        ];
        format!("\"{}\" view {name} {}", self.crew.exe(&name), works.iter().map(|w| format!("\"{w}\"")).collect::<Vec<_>>().join(" "))
    }
    pub fn book(&mut self) -> Option<Window> {
        let (line, exe) = (self.book_line(), format!("{}.exe", self.crew.book.to_lowercase()));
        self.window("book", &line, &exe, view::CLASS)
    }
    fn notes(&mut self) -> Option<Window> {
        let f = self.path("notes.txt");
        self.window("notes", &format!("notepad.exe {f}"), "notepad.exe", "Notepad")
    }

    /// Something that works in the background while the person does other things.
    fn aside(&mut self, line: &str, dir: Option<&Path>) {
        let d = dir.map(Path::to_path_buf).unwrap_or(self.dir.clone());
        match start(line, &d, NORMAL) {
            Ok(c) => self.side.take(&c),
            Err(e) => self.trouble.push(e),
        }
    }

    // ---- activities ------------------------------------------------------------------------

    pub fn activity(&mut self, name: &'static str) {
        self.n += 1;
        self.diary.push((qpc(), name.into()));
        *DOING.lock().unwrap_or_else(|e| e.into_inner()) = name.into();
        step(name, 420);
        let zip_dir = self.path(&format!("out{}", self.n));
        if self.life.level("together") == 1 && self.r.chance(45) {
            self.several();
        }
        match name {
            "tabs" => {
                let Some(w) = self.tabs() else { return };
                for _ in 0..self.r.range(3, 7) {
                    press(&[VK_CONTROL, VK_TAB]);
                    self.think(400, 2_500);
                    let turns = self.r.range(1, 2);
                    self.look_around(&w, turns);
                }
            }
            "mail" => {
                let Some(w) = self.tabs() else { return };
                let u = self.url("mail");
                self.go_to(&u);
                self.look_around(&w, 2);
                point_at(&w, 0.25, 0.27);
                click();
                self.write(4);
            }
            "read" => {
                if self.tabs().is_none() {
                    return;
                }
                let u = self.url("article");
                self.go_to(&u);
                for _ in 0..self.r.range(2, 4) {
                    sleep(self.r.range(4_000, 14_000) as u32);
                    press(&[VK_NEXT]);
                }
            }
            "video" | "video-full" => {
                let u = format!("http://127.0.0.1:{}/film/1", web::PORT);
                let Some(w) = self.browse("film", &[u]) else { return };
                point_at(&w, 0.5, 0.6);
                if name == "video-full" {
                    press(&[VK_F11]);
                    FULL.store(1, Relaxed);
                }
                sleep(self.r.range(15_000, 45_000) as u32);
                nudge(5, 3);
                sleep(self.r.range(2_000, 12_000) as u32);
                if name == "video-full" {
                    to_front(&w);
                    press(&[VK_F11]);
                    FULL.store(0, Relaxed);
                    sleep(1_000);
                }
            }
            // A game over the whole screen; now and then something else is looked up in between.
            "remote" => self.remote(),
            "ends-programs" => self.ends_programs(),
            "game" => {
                // Old games bring their own screen size; whoever changes to another window gets the usual one back.
                let own = if self.life.level("screen") == 2 { wild::other_size() } else { None };
                if own.is_some() {
                    say(&format!("the game wants {own:?}: {}", wild::screen(own)));
                }
                let line = format!("\"{}\" game {}", self.crew.child(), self.path("records.bin"));
                let exe = self.crew.name("child");
                let before = windows();
                match start(&line, &self.dir.clone(), 0) {
                    Ok(c) => self.job.take(&c),
                    Err(e) => return self.trouble.push(e),
                }
                let Some(w) = new_window(&before, |w| class_of(w.hwnd as _) == super::game::CLASS && name_of(w.pid) == exe, 20) else { return self.trouble.push("no game appeared".into()) };
                to_front(&w);
                for _ in 0..self.r.range(2, 4) {
                    FULL.store(3, Relaxed);
                    for _ in 0..self.r.range(25, 70) {
                        press(&[*self.r.pick(&[b'W' as u16, b'A' as u16, b'S' as u16, b'D' as u16, VK_SPACE])]);
                        sleep(self.r.range(80, 420) as u32);
                    }
                    press(&[VK_MENU, VK_TAB]);
                    if own.is_some() {
                        wild::screen(None);
                    }
                    sleep(400);
                    FULL.store(0, Relaxed);
                    self.think(1_500, 9_000);
                    press(&[VK_MENU, VK_TAB]);
                    if own.is_some() {
                        wild::screen(own);
                    }
                    sleep(300);
                }
                if own.is_some() {
                    wild::screen(None);
                }
                close(&w);
                sleep(800);
                if alive(&w) {
                    self.end(&w);
                }
            }
            // The call goes on in a window of its own while other work is done.
            "call" => {
                let u = format!("http://127.0.0.1:{}/call/1", web::PORT);
                if self.browse("call", &[u]).is_none() {
                    return;
                }
                sleep(self.r.range(4_000, 9_000) as u32);
                let what = *self.r.pick(&["office-table", "notes", "tabs", "folders", "small-app"]);
                self.activity_quietly(what);
                if self.r.chance(40) {
                    self.shut("call");
                }
            }
            "stick" => {
                self.folder("U:\\");
                self.aside(&format!("robocopy.exe {} U:\\copy{} /E /MT:4 /NFL /NDL /R:1 /W:1", self.path("many"), self.n), None);
                self.think(3_000, 9_000);
                say("the stick is pulled out");
                super::stage::stick(&self.dir, false);
                for _ in 0..3 {
                    press(&[VK_F5]);
                    self.think(500, 2_500);
                }
                self.shut(&format!("folder {}", self.n));
                super::stage::stick(&self.dir, true);
            }
            "print" => {
                if self.notes().is_none() {
                    return;
                }
                self.write(1);
                press(&[VK_CONTROL, b'P' as u16]);
                self.think(2_500, 6_000);
                press(&[VK_RETURN]);
                self.think(1_500, 5_000);
                self.write(2);
            }
            "presentation" => {
                let u = format!("http://127.0.0.1:{}/slides/1", web::PORT);
                let Some(w) = self.browse("slides", &[u]) else { return };
                press(&[VK_F11]);
                FULL.store(2, Relaxed);
                for _ in 0..self.r.range(8, 14) {
                    sleep(self.r.range(1_500, 6_000) as u32);
                    press(&[VK_NEXT]);
                }
                to_front(&w);
                press(&[VK_F11]);
                FULL.store(0, Relaxed);
                sleep(1_000);
                self.shut("slides");
            }
            "download" => {
                if self.tabs().is_none() {
                    return;
                }
                let u = format!("http://127.0.0.1:{}/dl/{}/{}/film{}", web::PORT, self.r.range(80, 350), self.r.range(8, 60), self.n);
                self.go_to(&u);
                self.think(3_000, 8_000);
            }
            "unpack" => {
                self.aside(&format!("{ZIP} x -y -o{zip_dir} {}", self.path("many.7z")), None);
                self.think(1_000, 3_000);
                self.folder(&zip_dir);
            }
            "zip-documents" => {
                let threads = self.r.range(1, 4);
                self.aside(&format!("{ZIP} a -mx5 -mmt{threads} {zip_dir}.7z {}", self.path("many")), None);
                self.activity_quietly("notes");
            }
            "writer" | "sheet" => {
                let Some(office) = self.office.clone() else { return self.activity_quietly("notes") };
                let f = self.path(if name == "writer" { "letter.odt" } else { "table.csv" });
                let Some(w) = self.window(name, &format!("\"{office}\" --norestore --nologo --nofirststartwizard {f}"), "soffice.bin", "SALFRAME") else { return };
                if name == "writer" {
                    self.look_around(&w, 1);
                    press(&[VK_CONTROL, VK_END]);
                    self.write(4);
                    press(&[VK_CONTROL, b'S' as u16]);
                    self.think(1_000, 3_000);
                } else {
                    for _ in 0..self.r.range(8, 20) {
                        press(&[*self.r.pick(&[VK_DOWN, VK_RIGHT, VK_NEXT, VK_UP])]);
                        let n = self.r.range(1, 9999).to_string();
                        human_typing(&n, &mut self.r);
                        press(&[VK_RETURN]);
                        self.think(200, 1_800);
                    }
                }
            }
            "notes" | "edit-code" => {
                let code = self.path(r"src\crates\core\src\blame.rs");
                let w = if name == "notes" { self.notes() } else { self.window("code", &format!("notepad.exe {code}"), "notepad.exe", "Notepad") };
                let Some(w) = w else { return };
                if self.r.chance(50) {
                    self.look_around(&w, 2);
                }
                let n = self.r.range(2, 6);
                self.write(n);
                press(&[VK_CONTROL, b'S' as u16]);
                self.think(500, 3_000);
            }
            "desktop" => {
                press(&[VK_LWIN, b'D' as u16]);
                self.think(600, 2_000);
                for _ in 0..self.r.range(4, 9) {
                    press(&[*self.r.pick(&[VK_F5, VK_DOWN, VK_RIGHT, VK_END, VK_HOME])]);
                    self.think(300, 2_500);
                }
            }
            "dead-links" => {
                let p = self.path("links");
                self.folder(&p);
            }
            "folders" => {
                let p = *self.r.pick(&[r"C:\Windows\System32", r"C:\Program Files", r"C:\Users", r"C:\Windows\WinSxS", ""]);
                let p = if p.is_empty() { self.path("many") } else { p.into() };
                self.folder(&p);
            }
            "picture" => {
                let f = self.path("photo.bmp");
                let Some(w) = self.window("picture", &format!("mspaint.exe {f}"), "mspaint.exe", "MSPaintApp") else { return };
                self.look_around(&w, 4);
                self.shut("picture");
            }
            "task-manager" => {
                if self.window("task-manager", "taskmgr.exe", "taskmgr.exe", "TaskManagerWindow").is_some() {
                    for _ in 0..8 {
                        press(&[VK_DOWN]);
                        self.think(300, 2_500);
                    }
                    self.shut("task-manager");
                }
            }
            "build" => {
                let t = self.path("target");
                let _ = std::fs::remove_dir_all(&t);
                self.aside(&format!("cargo.exe build --release --offline --manifest-path crates\\linux\\Cargo.toml --target-dir {t}"), Some(&self.dir.join("src").clone()));
                self.activity_quietly("edit-code");
            }
            "go-build" => {
                self.aside("go.exe build -a std", Some(&self.dir.join("src").clone()));
                self.activity_quietly("tabs");
            }
            "git" => {
                self.aside(&format!("git.exe clone -q --no-local {} {zip_dir}", self.path("src")), None);
                self.aside("git.exe log --stat --oneline -n 200", Some(&self.dir.join("src").clone()));
                self.activity_quietly("edit-code");
            }
            "history" => {
                let Some(w) = self.window("history", "\"C:\\Program Files\\Git\\cmd\\gitk.exe\" --all", "", "TkTopLevel") else { return };
                self.look_around(&w, 4);
                self.shut("history");
            }
            "shell" => {
                if self.window("shell", "conhost.exe powershell.exe -NoProfile", "", "ConsoleWindowClass").is_none() {
                    return;
                }
                for c in ["Get-ChildItem C:\\Windows\\System32 | Select-Object -First 400\n", "Get-Process | Sort-Object CPU | Format-Table Name, CPU\n", "git --version\n"] {
                    human_typing(c, &mut self.r);
                    self.think(1_500, 5_000);
                }
            }
            "small-app" => {
                if self.book().is_none() {
                    return;
                }
                self.until_old("book", 11.0);
                for _ in 0..self.r.range(4, 9) {
                    // Everything it can do; today nobody is in the way.
                    press(&[VK_F1 + *self.r.pick(&[0, 0, 1, 1, 2, 4, 5, 6, 7, 8, 10])]);
                    self.think(300, 1_500);
                    self.write(1);
                }
            }
            "long-break" => {
                sleep(325_000);
                nudge(20, 10);
            }
            "coffee" if self.life.fixed.is_none() => {
                sleep(self.r.range(12_000, 40_000) as u32);
                nudge(20, 10);
            }
            "coffee" => {
                // Nobody there. Once a day long enough for the program to stop watching.
                let long = self.r.chance(25);
                sleep(if long { 325_000 } else { self.r.range(25_000, 90_000) } as u32);
                nudge(20, 10);
            }
            x => self.trouble.push(format!("no activity {x}")),
        }
    }
    fn activity_quietly(&mut self, name: &'static str) {
        self.activity(name);
    }
    /// The virus scanner goes through everything.
    pub fn scan(&mut self) {
        let line = format!("\"C:\\Program Files\\Windows Defender\\MpCmdRun.exe\" -Scan -ScanType 3 -DisableRemediation -File {}", self.dir.display());
        self.aside(&line, None);
    }
    /// The computer is on, and everything is opened at once.
    pub fn everything(&mut self) {
        self.diary.push((qpc(), "morning rush".into()));
        *DOING.lock().unwrap_or_else(|e| e.into_inner()) = "morning rush".into();
        let (d, u) = (self.dir.display().to_string(), format!("http://127.0.0.1:{}", web::PORT));
        let mut all = vec![
            format!("\"{EDGE}\" --no-first-run --user-data-dir={d}\\morning1 --new-window {u}/mail/1 {u}/news/2 {u}/news/3 {u}/article/4"),
            format!("\"{CHROME}\" --no-first-run --no-default-browser-check --user-data-dir={d}\\morning2 --new-window {u}/sheet/1 {u}/news/5 {u}/film/1"),
            format!("notepad.exe {d}\\notes.txt"),
            format!("mspaint.exe {d}\\photo.bmp"),
            "taskmgr.exe".into(),
            "mmc.exe eventvwr.msc".into(),
            self.book_line(),
        ];
        let office = "C:\\Program Files\\LibreOffice\\program\\soffice.exe";
        if self.life.level("office") > 0 && Path::new(office).exists() {
            all.push(format!("\"{office}\" --norestore {d}\\letter.odt"));
        }
        self.r.shuffle(&mut all);
        for line in &all {
            match start(line, &self.dir.clone(), 0) {
                Ok(c) => self.job.take(&c),
                Err(e) => self.trouble.push(e),
            }
            sleep(self.r.range(100, 900) as u32);
        }
        // Clicks through what appears, as somebody does who wants to begin.
        for _ in 0..self.r.range(12, 25) {
            press(&[VK_MENU, VK_TAB]);
            self.think(500, 2_500);
        }
        for w in windows().into_iter().filter(|w| ["taskmgr.exe", "mmc.exe", "mspaint.exe"].contains(&name_of(w.pid).as_str())) {
            close(&w);
        }
    }
    /// Several things at the same moment, as after coming home or in a hurry.
    fn several(&mut self) {
        let (d, n) = (self.dir.display().to_string(), self.n);
        let mut all = vec![
            format!("{ZIP} a -mx3 {d}\\side{n}.7z {d}\\many"),
            format!("robocopy.exe {d}\\many {d}\\copy{n} /E /MT:8 /NFL /NDL"),
            format!("git.exe clone -q --no-local {d}\\src {d}\\clone{n}"),
            format!("\"C:\\Program Files\\Windows Defender\\MpCmdRun.exe\" -Scan -ScanType 3 -DisableRemediation -File {d}\\many"),
            format!("{ZIP} x -y -o{d}\\side{n} {d}\\many.7z"),
        ];
        self.r.shuffle(&mut all);
        // Not without end: what is still at work from before counts.
        for line in all.iter().take(self.r.range(2, 3) as usize) {
            if self.side.active() < 6 {
                self.aside(line, None);
            }
        }
    }
    /// Opens a folder as people do: Windows key and E, then the address. Explorer has been running since the morning.
    fn open_folder(&mut self, path: &str) -> Option<Window> {
        let before = windows();
        press(&[VK_LWIN, b'E' as u16]);
        let w = new_window(&before, |w| class_of(w.hwnd as _).starts_with("CabinetWClass"), 12)?;
        self.arrange(&w);
        to_front(&w);
        self.think(400, 1_200);
        press(&[VK_CONTROL, b'L' as u16]);
        sleep(400);
        typing(path);
        press(&[VK_RETURN]);
        self.windows.insert(format!("folder {}", self.n), (w, qpc()));
        self.think(500, 2_000);
        Some(w)
    }
    fn folder(&mut self, path: &str) {
        let key = format!("folder {}", self.n);
        let there = match self.life.fixed {
            Some(_) => self.window(&key, &format!("explorer.exe {path}"), "explorer.exe", "CabinetWClass"),
            None => self.open_folder(path).or_else(|| self.window(&key, &format!("explorer.exe {path}"), "explorer.exe", "CabinetWClass")),
        };
        if there.is_some() {
            for _ in 0..self.r.range(6, 16) {
                press(&[*self.r.pick(&[VK_DOWN, VK_DOWN, VK_NEXT, VK_UP, VK_END, VK_F5])]);
                self.think(150, 1_800);
            }
            if self.life.level("windows") == 0 {
                self.shut(&key);
            }
        }
    }

    // ---- known freezes -----------------------------------------------------------------------

    /// Lets it happen. `watch` tells when the window answers again.
    /// Waits until the window in front has answered for a while, so that a freeze from before is not taken for ours.
    fn settle(&mut self, watch: &Watch) {
        let start = qpc();
        let mut calm = qpc();
        while ms(qpc() - calm) < 1_200.0 && ms(qpc() - start) < 20_000.0 {
            if watch.silent() > 60.0 {
                calm = qpc();
            }
            sleep(40);
        }
    }
    pub fn trouble(&mut self, index: usize, p: &Plant, watch: &Watch) {
        let (index, hold_ms) = (index, p.hold_ms);
        self.diary.push((qpc(), format!("trouble: {}", p.kind)));
        *DOING.lock().unwrap_or_else(|e| e.into_inner()) = p.kind.into();
        step(p.kind, 300);
        let at = |t: i64, ms: u64| t + ms as i64 * freq() / 1000;
        let strong = *self.r.pick(&["one", "two", "three"]);
        if !day::needs_window(p.kind) {
            // Comes over whatever the person does next.
            let from = at(qpc(), self.r.range(1_500, 9_000));
            let to = at(from, p.hold_ms);
            let child = self.crew.child();
            self.crew.order(strong, p.kind, from, to, true, &child);
            let right: &[&str] = if p.kind == "swarm" { &[strong, "child"] } else { &[strong] };
            let truth = self.crew.truth(p.kind, right, &["csrss.exe", "conhost.exe"]);
            self.planted.push(Planted { index, hold_ms, truth, pid: None, from, to: at(to, 400) });
            return;
        }
        if matches!(p.kind, "notepad-wrap" | "paint-invert" | "share-gone") {
            return self.real_trouble(index, p, watch);
        }
        if p.kind == "memory" {
            let from = at(qpc(), 1_200);
            let to = at(from, 45_000);
            self.crew.order(strong, "memory", from, to, true, "150");
            let truth = self.crew.truth(p.kind, &[strong, "+memory"], &["system", "memcompression"]);
            self.planted.push(Planted { index, hold_ms, truth, pid: None, from, to: at(to, 3_000) });
            for a in ["tabs", "notes"] {
                self.activity(a);
            }
            return;
        }
        if p.starting {
            self.shut("book");
            sleep(500);
        }
        let Some(w) = self.book() else { return };
        self.until_old("book", 11.0);
        if !p.starting {
            self.write(1);
            self.settle(watch);
        }
        let told = self.path("told.txt");
        let from = at(qpc(), 1_300);
        let to = at(from, p.hold_ms + 60);
        let locks = [self.crew.lock(1), self.crew.lock(2)];
        let (key, mut truth) = match p.kind {
            "own-work" | "own-wait" => {
                let _ = std::fs::write(&told, format!("{} {}", if p.kind == "own-work" { "cpu" } else { "rest" }, p.hold_ms));
                (3, self.crew.truth(p.kind, &["itself"], &[]))
            }
            "lock" => {
                self.crew.order(strong, "lock", from, to, p.busy, &locks[0]);
                (4, self.crew.truth(p.kind, &[strong], &[]))
            }
            "file" => {
                let f = self.path("shared.dat");
                self.crew.order(strong, "file", from, to, p.busy, &f);
                (5, self.crew.truth(p.kind, &[strong], &[]))
            }
            "slow-answer" => {
                self.crew.order("helper", "slow", from, to, p.busy, "");
                (6, self.crew.truth(p.kind, &["helper"], &[]))
            }
            "chain" => {
                self.crew.order(strong, "lock", from, to, p.busy, &locks[1]);
                (7, self.crew.truth(p.kind, &[strong], &["relay"]))
            }
            "neighbour" => {
                self.crew.order("neighbour", "slow", from, to, p.busy, "");
                (8, self.crew.truth(p.kind, &["neighbour"], &[]))
            }
            "helper-flood" => {
                let pipe = self.crew.pipe("single");
                self.crew.order(strong, "flood", from, to, true, &pipe);
                (10, self.crew.truth(p.kind, &[strong], &["single"]))
            }
            "net-dead" => (if self.r.chance(50) { 11 } else { 12 }, self.crew.truth(p.kind, &["network"], &["system", "svchost.exe"])),
            "disk-flood" => {
                let f = self.path("flood.bin");
                self.crew.order(strong, "disk", from, at(to, 600), true, &f);
                (1, self.crew.truth(p.kind, &[strong], &["system"]))
            }
            "busy-file" => {
                let _ = std::fs::remove_file(self.path("backup.7z"));
                self.aside(&format!("{ZIP} a -mx1 -mmt4 {} {}", self.path("backup.7z"), self.path("report.bin")), None);
                (13, self.crew.truth(p.kind, &["7z.exe"], &[]))
            }
            x => return self.trouble.push(format!("no trouble {x}")),
        };
        truth.right.extend(self.second(p, from, to));
        let press_at = at(from, if matches!(p.kind, "disk-flood" | "helper-flood") { 250 } else { 60 });
        while qpc() < press_at {
            sleep(5);
        }
        if front().hwnd != w.hwnd {
            to_front(&w);
        }
        let from = qpc();
        press(&[VK_F1 + key]);
        self.awaits(watch, &w, Some(VK_F1 + key));
        self.planted.push(Planted { index, hold_ms, truth, pid: Some(w.pid), from, to: qpc() });
        let _ = std::fs::write(&told, "cpu 5");
        self.think(400, 2_000);
        if self.r.chance(60) {
            self.write(1); // back to work at once: a note now would be in the way
        }
    }

    /// A second trouble over the first one. Returns who did it.
    fn second(&mut self, p: &Plant, from: i64, to: i64) -> Option<String> {
        let (kind, role) = (p.also?, *self.r.pick(&["two", "three"]));
        let f = self.path("flood.bin");
        self.crew.order(role, if kind == "disk-flood" { "disk" } else { kind }, from, to, true, &f);
        Some(self.crew.name(role))
    }

    /// Waits until the window answers again, and does meanwhile what this person does when nothing happens.
    fn awaits(&mut self, watch: &Watch, w: &Window, key: Option<u16>) {
        let start = qpc();
        let mut calm = qpc();
        let patience = f64::from(self.r.range(500, 1_600) as u32);
        let mut reacted = false;
        while ms(qpc() - calm) < 600.0 && ms(qpc() - start) < 90_000.0 || ms(qpc() - start) < 900.0 {
            if watch.silent() > 60.0 {
                calm = qpc();
            }
            if self.mouse() && self.r.chance(15) {
                nudge(self.r.range(0, 30) as i32 - 15, self.r.range(0, 30) as i32 - 15);
            }
            if !reacted && watch.silent() > patience {
                reacted = true;
                self.react(w, key);
                calm = qpc();
            }
            sleep(50);
        }
        // What was opened three times is closed again.
        for x in windows().into_iter().filter(|x| class_of(x.hwnd as _) == view::CLASS && x.pid != w.pid) {
            close(&x);
        }
        self.windows.retain(|_, (w, _)| alive(w));
    }
    fn react(&mut self, w: &Window, key: Option<u16>) {
        match self.life.level("react") {
            1 => {
                for _ in 0..self.r.range(4, 12) {
                    match key {
                        Some(k) if self.r.chance(25) => press(&[k]),
                        _ if self.mouse() => {
                            point_at(w, 0.5, 0.5);
                            click();
                        }
                        _ => press(&[VK_SPACE]),
                    }
                    sleep(self.r.range(90, 300) as u32);
                }
            }
            2 => self.write(1),
            3 => {
                if let Some(o) = self.windows.values().map(|x| x.0).find(|o| o.hwnd != w.hwnd && alive(o)) {
                    to_front(&o);
                    self.think(700, 3_000);
                    to_front(w);
                }
            }
            4 => {
                let line = self.book_line();
                for _ in 0..3 {
                    if let Ok(c) = start(&line, &self.dir, 0) {
                        self.job.take(&c);
                    }
                    sleep(self.r.range(200, 700) as u32);
                }
            }
            5 => {
                sleep(1_800);
                self.end(w);
            }
            _ => {}
        }
    }

    fn real_trouble(&mut self, index: usize, p: &Plant, watch: &Watch) {
        let (key, line, exe, class) = match p.kind {
            "notepad-wrap" => ("huge", format!("notepad.exe {}", self.path("huge.txt")), "notepad.exe", "Notepad"),
            "paint-invert" => ("big picture", format!("mspaint.exe {}", self.path("big.bmp")), "mspaint.exe", "MSPaintApp"),
            _ => ("notes", format!("notepad.exe {}", self.path("notes.txt")), "notepad.exe", "Notepad"),
        };
        let Some(w) = self.window(key, &line, exe, class) else { return };
        self.until_old(key, 12.0);
        to_front(&w);
        self.settle(watch);
        let mut from = qpc();
        let second = self.second(p, from + freq() / 2, from + freq() / 2 + p.hold_ms as i64 * freq() / 1000);
        let mut truth = match p.kind {
            "notepad-wrap" => {
                unsafe { PostMessageW(w.hwnd as _, WM_COMMAND, 32, 0) };
                self.crew.truth(p.kind, &["itself"], &[])
            }
            "paint-invert" => {
                press(&[VK_CONTROL, VK_SHIFT, b'I' as u16]);
                self.crew.truth(p.kind, &["itself"], &[])
            }
            _ => {
                press(&[VK_CONTROL, b'O' as u16]);
                sleep(2_500);
                typing(&format!(r"\\192.0.2.{}\files\letter.txt", self.r.range(20, 220)));
                sleep(300);
                from = qpc();
                press(&[VK_RETURN]);
                self.crew.truth(p.kind, &["network"], &["system", "svchost.exe"])
            }
        };
        truth.right.extend(second);
        self.awaits(watch, &w, None);
        self.planted.push(Planted { index, hold_ms: p.hold_ms, truth, pid: Some(w.pid), from, to: qpc() });
        if p.kind == "share-gone" {
            for _ in 0..3 {
                press(&[VK_ESCAPE]);
                sleep(400);
            }
        } else {
            self.shut(key);
            // "Do you want to save?" - no.
            sleep(500);
            press(&[VK_MENU, b'N' as u16]);
            sleep(500);
            if alive(&w) {
                self.end(&w);
            }
        }
    }
    fn end(&mut self, w: &Window) {
        use windows_sys::Win32::System::Threading::*;
        if let Some(h) = Handle::new(unsafe { OpenProcess(PROCESS_TERMINATE, 0, w.pid) }) {
            unsafe { TerminateProcess(h.0, 0) };
        }
    }
}
