//! Who else runs on this computer: the small programs of every household, some of which will cause trouble today.
use super::sys::*;
use crate::judge::Truth;
use crate::rng::Rng;
use std::collections::HashMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};

/// Names nobody can guess the role from. They are dealt anew for every day.
const NAMES: &[&str] = &[
    "CloudSync", "DriverHelper", "GameLauncher", "PhotoBackup", "ChatNow", "MusicBox", "PdfAssistant", "MousePanel", "SoundCenter", "VpnClient", "WeatherBar", "PrinterMonitor", "ScreenGrab", "FontManager",
    "ClipboardPlus", "TorrentBox", "BatteryCare", "KeyboardLights", "StoreUpdater", "MailNotifier",
];
const BOOKS: &[&str] = &["Cashbook", "Recipes", "Timetable", "Invoices", "SongList", "StampAlbum"];

pub struct Crew {
    pub dir: PathBuf,
    names: HashMap<&'static str, String>,
    children: HashMap<&'static str, Child>,
    pub book: String,
    /// Names of locks, pipes and windows, new for every day.
    tag: String,
}

/// Roles: `one` and `two` do whatever is ordered, the others serve.
const ROLES: &[&str] = &["one", "two", "three", "helper", "relay", "single", "neighbour", "child", "noise1", "noise2", "noise3", "noise4", "web"];

impl Crew {
    pub fn start(dir: &Path, seed: u64, job: &Job) -> Result<Crew, String> {
        let mut r = Rng::new(seed, "crew");
        let mut names = NAMES.to_vec();
        r.shuffle(&mut names);
        let names: HashMap<_, _> = ROLES.iter().zip(&names).map(|(r, n)| (*r, n.to_string())).collect();
        let mut c = Crew { dir: dir.into(), names, children: HashMap::new(), book: r.pick(BOOKS).to_string(), tag: format!("{:x}", r.next() >> 40) };
        let (book, child) = (c.book.clone(), c.names["child"].clone());
        c.place(&book)?;
        c.place(&child)?;
        for role in ROLES.iter().filter(|r| **r != "child") {
            let exe = c.place(&c.names[role])?;
            let args: Vec<String> = match *role {
                "web" => vec!["web".into()],
                "helper" => vec!["act".into(), format!("pipe={}", c.pipe("helper"))],
                "single" => vec!["act".into(), format!("single={}", c.pipe("single"))],
                "relay" => vec!["act".into(), format!("relay={},{}", c.pipe("relay"), c.lock(2))],
                "neighbour" => vec!["act".into(), format!("window={}", c.title())],
                n if n.starts_with("noise") => vec!["noise".into(), r.range(1, 1 << 30).to_string(), dir.display().to_string()],
                _ => vec!["act".into()],
            };
            let p = Command::new(&exe).args(args).current_dir(dir).stdin(Stdio::piped()).stdout(Stdio::null()).spawn().map_err(|e| format!("{}: {e}", exe.display()))?;
            job.take(&p);
            c.children.insert(role, p);
        }
        Ok(c)
    }
    /// A copy of ourselves under its own name in its own folder, like an installed program.
    fn place(&self, name: &str) -> Result<PathBuf, String> {
        let d = self.dir.join("Programs").join(name);
        std::fs::create_dir_all(&d).map_err(|e| e.to_string())?;
        let to = d.join(format!("{name}.exe"));
        std::fs::copy(std::env::current_exe().map_err(|e| e.to_string())?, &to).map_err(|e| format!("{}: {e}", to.display()))?;
        Ok(to)
    }
    pub fn exe(&self, name: &str) -> String {
        self.dir.join("Programs").join(name).join(format!("{name}.exe")).display().to_string()
    }
    pub fn child(&self) -> String {
        self.exe(&self.names["child"])
    }
    pub fn pipe(&self, role: &str) -> String {
        format!("{}.{}", self.names[role], self.tag)
    }
    pub fn lock(&self, n: u32) -> String {
        format!("Shared.{}.{n}", self.tag)
    }
    pub fn title(&self) -> String {
        format!("{} {}", self.names["neighbour"], self.tag)
    }
    pub fn name(&self, role: &str) -> String {
        format!("{}.exe", self.names[role]).to_lowercase()
    }
    pub fn truth(&self, kind: &str, right: &[&str], through: &[&str]) -> Truth {
        let f = |l: &[&str]| l.iter().map(|r| if self.names.contains_key(r) { self.name(r) } else { r.to_string() }).collect();
        Truth { kind: kind.into(), right: f(right), through: f(through) }
    }
    /// Tells a program what to do from when to when. Always well in advance.
    pub fn order(&mut self, role: &str, verb: &str, from: i64, to: i64, busy: bool, word: &str) {
        if let Some(i) = self.children.get_mut(role).and_then(|c| c.stdin.as_mut()) {
            let _ = writeln!(i, "{verb} {from} {to} {} {word}", i32::from(busy)).and_then(|()| i.flush());
        }
    }
    pub fn gone(&mut self) -> Vec<String> {
        let names = &self.names;
        self.children.iter_mut().filter_map(|(r, c)| c.try_wait().is_ok_and(|s| s.is_some()).then(|| names[r].clone())).collect()
    }
    pub fn list(&self) -> String {
        let mut v: Vec<_> = self.names.iter().map(|(r, n)| format!("{r}={n}")).collect();
        v.sort();
        v.join(" ")
    }
}
