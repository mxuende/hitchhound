//! The program under test, the cast, and how an answer is judged.
use super::os::*;
use std::collections::HashSet;
use std::io::{BufRead, BufReader, Write};
use std::os::windows::process::CommandExt;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{channel, Receiver};
use std::time::{Duration, Instant};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

const NO_WINDOW: u32 = 0x0800_0000;

/// Prints one line per check. A check that could not be made is a failure of its own kind.
pub struct Report {
    pub passed: u32,
    pub failed: u32,
    pub started: Instant,
}

impl Report {
    pub fn step(&self, what: &str) {
        println!("[{:4} s] {what}", self.started.elapsed().as_secs());
        let _ = std::io::stdout().flush();
    }
    pub fn check(&mut self, name: &str, good: bool, numbers: String) {
        if good { self.passed += 1 } else { self.failed += 1 }
        println!("CHECK {name} {} {numbers}", if good { "PASS" } else { "FAIL" });
        let _ = std::io::stdout().flush();
    }
}

/// A process of ours whose lines we read. Ends with us.
pub struct Player {
    pub child: Child,
    pub pid: u32,
    lines: Receiver<String>,
    /// Lines somebody waited past; kept for the report.
    passed: std::cell::RefCell<Vec<String>>,
    input: Option<ChildStdin>,
}

impl Player {
    pub fn start(path: &str, args: &[&str]) -> Result<Player, String> {
        let mut c = Command::new(path);
        c.args(args).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).creation_flags(NO_WINDOW);
        let mut child = c.spawn().map_err(|e| format!("cannot start {path}: {e}"))?;
        let (to, lines) = channel();
        let other = to.clone();
        let (out, err) = (child.stdout.take(), child.stderr.take());
        std::thread::spawn(move || {
            for l in out.into_iter().flat_map(|o| BufReader::new(o).split(b'\n').map_while(Result::ok)) {
                let _ = to.send(String::from_utf8_lossy(&l).trim_end().to_string());
            }
        });
        std::thread::spawn(move || {
            for l in err.into_iter().flat_map(|o| BufReader::new(o).split(b'\n').map_while(Result::ok)) {
                let _ = other.send(String::from_utf8_lossy(&l).trim_end().to_string());
            }
        });
        Ok(Player { pid: child.id(), input: child.stdin.take(), child, lines, passed: Default::default() })
    }
    pub fn line(&self, start: &str, limit: u64) -> Option<String> {
        let end = Instant::now() + Duration::from_millis(limit);
        while let Ok(l) = self.lines.recv_timeout(end.saturating_duration_since(Instant::now())) {
            if l.starts_with(start) {
                return Some(l);
            }
            self.passed.borrow_mut().push(l);
        }
        None
    }
    pub fn rest(&self) -> String {
        let before = std::mem::take(&mut *self.passed.borrow_mut());
        before.into_iter().chain(std::iter::from_fn(|| self.lines.recv_timeout(Duration::from_millis(300)).ok())).collect::<Vec<_>>().join(" | ")
    }
    pub fn tell(&mut self, l: &str) {
        if let Some(i) = &mut self.input {
            let _ = i.write_all(format!("{l}\n").as_bytes()).and_then(|_| i.flush());
        }
    }
    /// The exit code, if it ends within `limit` ms.
    pub fn ended(&mut self, limit: u64) -> Option<i32> {
        let end = Instant::now() + Duration::from_millis(limit);
        loop {
            if let Ok(Some(s)) = self.child.try_wait() {
                return Some(s.code().unwrap_or(-1));
            }
            if Instant::now() >= end {
                return None;
            }
            sleep(10);
        }
    }
    pub fn kill(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        self.kill();
    }
}

/// The value behind `"key":` in one of the program's own lines, searched after `from`.
pub fn value(line: &str, from: &str, key: &str) -> Option<String> {
    let rest = &line[line.find(from)? + if from.is_empty() { 0 } else { from.len() }..];
    let key = format!("\"{key}\":");
    let rest = &rest[rest.find(&key)? + key.len()..];
    if let Some(s) = rest.strip_prefix('"') {
        let (mut out, mut esc) = (String::new(), false);
        for c in s.chars() {
            match (esc, c) {
                (false, '\\') => esc = true,
                (false, '"') => return Some(out),
                _ => {
                    esc = false;
                    out.push(c);
                }
            }
        }
        return None;
    }
    Some(rest.split([',', '}']).next()?.trim().to_string())
}
pub fn number(line: &str, from: &str, key: &str) -> u64 {
    value(line, from, key).and_then(|v| v.parse::<f64>().ok()).unwrap_or(0.0) as u64
}

/// A freeze we made: who, when, and whose fault it was ("itself" or a file name).
#[derive(Clone, Debug, Default)]
pub struct Truth {
    pub pid: u32,
    pub tid: u32,
    pub from: u64,
    pub to: u64,
    pub who: String,
    pub front: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Said {
    Right,
    Unsure,
    Wrong(String),
    /// Nothing within the time limit, or a reason why it kept quiet.
    Silent(String),
    /// It saw the freeze, left the computer alone on purpose and said so.
    Left,
}

pub fn judge(line: &str, who: &str) -> Said {
    let kind = value(line, "", "culprit").unwrap_or_default();
    let name = value(line, "\"culprit\":", "name").unwrap_or_default();
    let said = if kind == "program" { name.clone() } else { kind.clone() };
    match value(line, "", "sure").as_deref() {
        Some("Likely" | "Certain") if said.to_lowercase() == who.to_lowercase() => Said::Right,
        Some("Likely" | "Certain") => Said::Wrong(format!("{kind} {name} {} {}, truth {who}", value(line, "\"culprit\":", "how").unwrap_or_default(), value(line, "", "sure").unwrap_or_default())),
        Some(_) => Said::Unsure,
        None => Said::Silent("no certainty in the line".into()),
    }
}

/// Counts of answers.
#[derive(Default, Clone, Debug)]
pub struct Sum {
    pub right: u32,
    pub unsure: u32,
    pub wrong: u32,
    pub silent: u32,
    pub left: u32,
    /// Freezes of a second or more in the window in front without any answer: people would feel that.
    pub missed: u32,
    pub slowest: u64,
    pub notes: Vec<String>,
}

impl Sum {
    pub fn add(&mut self, s: &Said, what: &str) {
        match s {
            Said::Right => self.right += 1,
            Said::Unsure => self.unsure += 1,
            Said::Left => self.left += 1,
            Said::Wrong(w) => {
                self.wrong += 1;
                self.notes.push(format!("{what}: {w}"));
            }
            Said::Silent(w) => {
                self.silent += 1;
                self.notes.push(format!("{what}: silent, {w}"));
            }
        }
    }
    pub fn join(&mut self, x: Sum) {
        self.right += x.right;
        self.unsure += x.unsure;
        self.wrong += x.wrong;
        self.silent += x.silent;
        self.left += x.left;
        self.missed += x.missed;
        self.slowest = self.slowest.max(x.slowest);
        self.notes.extend(x.notes);
    }
    pub fn answered(&self) -> u32 {
        self.right + self.unsure + self.wrong
    }
    pub fn text(&self) -> String {
        let notes = self.notes.iter().take(6).cloned().collect::<Vec<_>>().join("; ");
        format!("right={} unsure={} WRONG={} silent={} left_alone={} missed={} slowest_ms={} {notes}", self.right, self.unsure, self.wrong, self.silent, self.left, self.missed, self.slowest)
    }
}

pub struct Stage {
    pub dir: String,
    pub lagcam: String,
    me: String,
    pub count: u32,
    /// Tells the program not to rest when nobody touches keys or mouse, as is the case on a test machine.
    pub always: bool,
    /// Lets it look as often as it wants. The installed program limits itself.
    pub no_limit: bool,
    /// How long the program took the last time from its start until it watched.
    pub ready_ms: u64,
}

impl Stage {
    pub fn new(lagcam: &str) -> Stage {
        // short, because names of 200 characters have to fit behind it
        let dir = format!("{}\\r", std::env::var("SystemDrive").unwrap_or("C:".into()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let to = format!("{dir}\\lagcam.exe");
        std::fs::copy(lagcam, &to).unwrap_or_else(|e| panic!("{lagcam}: {e}"));
        Stage { dir, lagcam: to, me: std::env::current_exe().unwrap().to_string_lossy().into_owned(), count: 0, always: true, no_limit: true, ready_ms: 0 }
    }
    /// The same stage once more, for a helper that needs one of its own.
    pub fn borrow(s: &Stage) -> Stage {
        Stage { dir: s.dir.clone(), lagcam: s.lagcam.clone(), me: s.me.clone(), count: s.count + 1000, always: s.always, no_limit: s.no_limit, ready_ms: 0 }
    }
    /// Ourselves under another file name.
    pub fn actor(&self, name: &str) -> String {
        let to = format!("{}\\{name}", self.dir);
        if !std::path::Path::new(&to).exists() {
            if let Err(e) = std::fs::copy(&self.me, &to) {
                println!("  cannot make {to}: {e}");
            }
        }
        to
    }
    pub fn victim(&self, name: &str) -> Victim {
        let p = Player::start(&self.actor(name), &["act", "victim"]).unwrap();
        let hello = p.line("window", 15_000);
        println!("  {name}: {}", hello.as_deref().unwrap_or("NO WINDOW"));
        let tid = hello.as_ref().and_then(|h| h.split(' ').nth(1)?.parse().ok()).unwrap_or(0);
        if !hello.is_some_and(|h| h.ends_with("true")) {
            screen();
        }
        Victim { p, tid, born: Instant::now() }
    }
    pub fn watch(&mut self, more: &[&str]) -> Result<Watch, String> {
        self.program("watch", more)
    }
    pub fn program(&mut self, how: &str, more: &[&str]) -> Result<Watch, String> {
        self.count += 1;
        let log = format!("{}\\log{}.jsonl", self.dir, self.count);
        let mut args = vec![how, "--log", &log];
        if self.no_limit {
            args.push("--no-limit");
        }
        if self.always {
            args.push("--always");
        }
        args.extend(more);
        let begun = Instant::now();
        let mut p = Player::start(&self.lagcam, &args)?;
        // the installed program says nothing; its log starts when it is ready
        let ready = if how == "watch" { p.line("ready", 20_000).is_some() } else { (0..200).any(|_| std::fs::read_to_string(&log).is_ok_and(|t| t.contains("\"state\"")) || { sleep(100); false }) };
        if ready {
            self.ready_ms = begun.elapsed().as_millis() as u64;
            return Ok(Watch { p, log });
        }
        let code = p.ended(100);
        Err(format!("not ready, exit code {code:?}, said: {}", p.rest()))
    }
    /// Is anything of the program still there? Empty = clean.
    pub fn left(&self) -> String {
        let mut out = vec![];
        for s in sessions().into_iter().filter(|s| ours(&s.name)) {
            out.push(format!("recording \"{}\"", s.name));
        }
        for (f, n) in leftovers().into_iter().chain(elsewhere()) {
            out.push(format!("file {f} ({} KB)", n / 1024));
        }
        for p in processes().into_iter().filter(|p| p.name.eq_ignore_ascii_case("lagcam.exe")) {
            out.push(format!("process {}", p.pid));
        }
        out.join(", ")
    }
    /// Between two checks, so that one failure does not cause the next.
    pub fn sweep(&self) {
        for p in processes().into_iter().filter(|p| p.name.eq_ignore_ascii_case("lagcam.exe")) {
            kill(p.pid);
        }
        for s in sessions().into_iter().filter(|s| ours(&s.name) || s.name.starts_with("rough ")) {
            stop_session(&s.name);
        }
        for (f, _) in leftovers().into_iter().map(|(f, n)| (format!("{}\\{f}", temp_folder()), n)).chain(elsewhere()) {
            let p = f.clone();
            let _ = if std::path::Path::new(&p).is_dir() { std::fs::remove_dir_all(&p) } else { std::fs::remove_file(&p) };
        }
    }

    /// One freeze with a known cause; gives the truth. `after` = how long the culprit lives on.
    /// At extreme load a troublemaker can be over before the window even asks for something. Then nothing froze and
    /// there is nothing to notice: play it again.
    pub fn freeze(&mut self, v: &mut Victim, cause: &str, long: u64, culprit: &str, after: u64) -> Truth {
        for _ in 0..3 {
            let t = self.once(v, cause, long, culprit, after);
            let was = ms(t.to.saturating_sub(t.from));
            if was >= long / 2 {
                return t;
            }
            println!("  TEST: {cause} should have lasted {long} ms and lasted {was} ms; again");
        }
        self.once(v, cause, long, culprit, after)
    }
    fn once(&mut self, v: &mut Victim, cause: &str, ms: u64, culprit: &str, after: u64) -> Truth {
        self.count += 1;
        let life = after.to_string();
        let (mut other, job) = match cause {
            "held" | "held-spin" => {
                let m = format!("rough{}", self.count);
                let how = if cause == "held" { "sleep" } else { "spin" };
                let p = Player::start(&self.actor(culprit), &["act", "holder", &m, &ms.to_string(), how, &life]);
                (p.ok(), format!("lock {m}"))
            }
            "hog" => (Player::start(&self.actor(culprit), &["act", "hog", &ms.to_string(), &life]).ok(), "work 40".to_string()),
            c => (None, format!("{c} {ms}")),
        };
        if let Some(o) = &other {
            if o.line("held", 15_000).is_none() {
                println!("  {culprit} did not get to play");
            }
        }
        v.ready();
        v.p.tell(&job);
        let mut t = v.truth(ms + 20_000);
        if !t.front {
            // then the program is right to keep quiet, and the check proves nothing
            println!("  TEST: {cause} was played without being in front");
            screen();
        }
        t.who = if other.is_some() { culprit.into() } else { "itself".into() };
        if let Some(mut o) = other.take() {
            let from = o.line("free", 20_000);
            if from.is_none() {
                println!("  {culprit} never let go");
            }
            // it leaves by itself, at its own time
            std::thread::spawn(move || drop(o.ended(60_000)));
        }
        t
    }
}

pub fn ours(session: &str) -> bool {
    let s = session.to_lowercase();
    (s.starts_with("lagcam") || s.starts_with("hitchhound")) && ["recorder", "delays", "files"].iter().any(|e| s.ends_with(e))
}

pub struct Victim {
    pub p: Player,
    pub tid: u32,
    pub born: Instant,
}

impl Victim {
    /// Programs younger than 10 s are left alone by design.
    pub fn grow_up(&self) {
        sleep(11_000u64.saturating_sub(self.born.elapsed().as_millis() as u64));
    }
    pub fn truth(&self, limit: u64) -> Truth {
        let Some(l) = self.p.line("{", limit) else { return Truth::default() };
        Truth {
            pid: number(&l, "", "pid") as u32,
            tid: number(&l, "", "tid") as u32,
            from: number(&l, "", "from_qpc"),
            to: number(&l, "", "to_qpc"),
            who: "itself".into(),
            front: value(&l, "", "front").as_deref() == Some("true"),
        }
    }
    pub fn front(&mut self) -> bool {
        self.p.tell("front");
        self.truth(5000).front
    }
    /// Other windows pop up on these machines at any time. Whoever is behind one cannot test anything.
    pub fn ready(&mut self) {
        if in_front() != self.p.pid {
            let who = window_in_front();
            println!("  {who} had taken the front; back again: {}", self.front());
            sleep(300);
        }
    }
}

pub struct Watch {
    pub p: Player,
    pub log: String,
}

impl Watch {
    pub fn lines(&self) -> Vec<String> {
        String::from_utf8_lossy(&std::fs::read(&self.log).unwrap_or_default()).lines().map(String::from).collect()
    }
    /// Its line about this freeze: a verdict, a skip or an error after it.
    pub fn answer(&self, t: &Truth, limit: u64) -> Option<String> {
        let end = Instant::now() + Duration::from_millis(limit);
        let mut second = None;
        loop {
            for l in self.lines() {
                let (from, to) = (number(&l, "", "from_qpc"), number(&l, "", "to_qpc"));
                let desktop = value(&l, "", "desktop").as_deref() == Some("true") && t.who != "itself";
                let about = from < t.to && to > t.from && (number(&l, "\"victim\":", "tid") as u32 == t.tid || desktop);
                if l.contains("\"t\":\"stall\"") && about {
                    return Some(l);
                }
                if l.contains("\"t\":\"skip\"") && about {
                    second = Some(l);
                }
            }
            if Instant::now() >= end {
                return second;
            }
            sleep(50);
        }
    }
    pub fn said(&self, t: &Truth, limit: u64, sum: &mut Sum, what: &str) -> Said {
        let s = match self.answer(t, limit) {
            Some(l) if value(&l, "", "why").is_some_and(|w| l.contains("\"t\":\"skip\"") && w.starts_with("seen, not looked into")) => Said::Left,
            Some(l) if l.contains("\"t\":\"skip\"") => Said::Silent(value(&l, "", "why").unwrap_or_default()),
            Some(l) => {
                let after = number(&l, "", "verdict_after_ms");
                sum.slowest = sum.slowest.max(after);
                if after > 2000 {
                    // where the time went: a list such as [12,30,80] is cut out as it stands
                    let steps = l.find("\"steps_ms\":").map_or("", |a| &l[a + 11..a + 11 + l[a + 11..].find(']').map_or(0, |n| n + 1)]);
                    let n = |k: &str| number(&l, "", k);
                    println!("  slow {what}: {after} ms; noticed by {}, looked after {} ms, saved in {} ms, helper {} ms (processor {} ms, who/read/parse {steps}, only opening it {} ms), file {} KB", value(&l, "", "by").unwrap_or_default(), n("look_after_ms"), n("saved_ms"), n("helper_ms"), n("helper_cpu_ms"), n("open_ms"), n("file_bytes") >> 10);
                }
                judge(&l, &t.who)
            }
            None => Said::Silent(self.lines().iter().rev().find(|l| l.contains("\"t\":\"error\"")).cloned().unwrap_or("no line at all".into())),
        };
        if matches!(s, Said::Wrong(_)) {
            println!("  WRONG {what}: {}", self.answer(t, 0).unwrap_or_default().chars().take(1500).collect::<String>());
        }
        if let Said::Silent(why) = &s {
            let long = ms(t.to.saturating_sub(t.from));
            println!("  SILENT {what}: the freeze lasted {long} ms, in front: {}, {}", t.front, why.chars().take(120).collect::<String>());
            sum.missed += (long >= 1000 && t.front) as u32;
        }
        if s == Said::Unsure {
            // why it did not dare; the engine's author needs this
            let l = self.answer(t, 0).unwrap_or_default();
            let part = |k: &str| l.find(&format!("\"{k}\":[")).map_or("", |a| &l[a..a + l[a..].find(']').unwrap_or(0)]).to_string();
            println!("  why unsure: {}", value(&l, "", "why").unwrap_or_default().chars().take(300).collect::<String>());
            println!("  unsure {what}, truth {}: {} {} complete={} {} {}", t.who, value(&l, "", "culprit").unwrap_or_default(), value(&l, "\"culprit\":", "name").unwrap_or_default(), value(&l, "", "complete").unwrap_or_default(), part("chain").chars().take(260).collect::<String>(), part("shares").chars().take(260).collect::<String>());
        }
        sum.add(&s, what);
        s
    }
    /// The last lines of its log, shortened, for a check that failed.
    pub fn digest(&self, n: usize) {
        let all = self.lines();
        for l in all.iter().skip(all.len().saturating_sub(n)) {
            let get = |k: &str| value(l, "", k).unwrap_or_default();
            let took = ms(number(l, "", "to_qpc").saturating_sub(number(l, "", "from_qpc")));
            println!("    log: {} {} {} tid={} {took} ms by {} {} {}", get("t"), get("why"), get("text").chars().take(90).collect::<String>(), number(l, "\"victim\":", "tid"), get("by"), get("sure"), get("state"));
        }
    }
    pub fn alive(&mut self) -> bool {
        matches!(self.p.child.try_wait(), Ok(None))
    }
    /// The polite way out: what Windows sends when somebody closes a program.
    pub fn quit(mut self) -> Option<i32> {
        let w = hub_window(self.p.pid);
        if w.is_null() {
            println!("  no hidden window found");
        }
        unsafe { PostMessageW(w, WM_CLOSE, 0, 0) };
        self.p.ended(15_000)
    }
    fn children(&self, guard: bool) -> HashSet<u32> {
        processes().into_iter().filter(|p| p.parent == self.p.pid && p.name.eq_ignore_ascii_case("lagcam.exe") && command_line(p.pid).contains(" guard ") == guard).map(|p| p.pid).collect()
    }
    /// Its processes that read a recording right now.
    pub fn helpers(&self) -> HashSet<u32> {
        self.children(false)
    }
    /// Its process that cleans up when the program is gone. It is there from the first long freeze on.
    pub fn guards(&self) -> HashSet<u32> {
        self.children(true)
    }
}
