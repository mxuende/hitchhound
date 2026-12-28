//! One round: raise the cast, start one contestant, play, take everything down, keep the raw facts.

use super::cast::Orders;
use super::proc::*;
use super::sys::*;
use crate::contestants::*;
use crate::json::Json;
use crate::plan::*;
use crate::rng::Rng;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use windows_sys::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_TIME_CRITICAL};
use windows_sys::Win32::Foundation::POINT;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::WindowsAndMessaging::{GetCursorPos, SetCursorPos};

/// The programs of one round, on stage and waiting for the start.
pub struct Cast {
    programs: Vec<(Role, Program)>,
    dir: PathBuf,
    pub picture: Json,
    /// What the programs wrote before they were ready.
    early: Vec<Json>,
    _job: Job,
}

impl Cast {
    pub fn raise(plan: &Plan, silent: bool, work: &Path, memory_cap_mb: u64) -> Result<Cast, String> {
        std::fs::create_dir_all(work).map_err(|e| format!("{}: {e}", work.display()))?;
        let me = std::env::current_exe().map_err(|e| e.to_string())?;
        let job = Job::new()?;
        let mut cast = Cast { programs: Vec::new(), dir: work.to_path_buf(), picture: Json::Null, early: Vec::new(), _job: job };
        let mut roles = plan.cast();
        if plan.cause.has_child() {
            std::fs::copy(&me, work.join(format!("{}.exe", plan.exe(Role::Child)))).map_err(|e| e.to_string())?;
        }
        for role in roles.drain(..) {
            let exe = work.join(format!("{}.exe", plan.exe(role)));
            std::fs::copy(&me, &exe).map_err(|e| format!("{}: {e}", exe.display()))?;
            let mut p = Program::start(&cast._job, &exe, &[], work, None)?;
            let orders = Orders { plan: plan.clone(), role, silent, dir: work.display().to_string(), memory_cap_mb };
            p.tell(&orders.to_json().to_string());
            let said = p.wait_for("ready", 90.0).map_err(|e| format!("{}: {e}", role.key()))?;
            let mut said: Vec<Json> = said.iter().filter_map(|l| Json::parse(l).ok()).collect();
            if let Some(i) = said.iter().position(|j| !j.get("picture").is_null()) {
                cast.picture = said.remove(i);
            }
            cast.early.append(&mut said);
            cast.programs.push((role, p));
        }
        Ok(cast)
    }

    pub fn start(&mut self, t0: i64) {
        self.programs.iter_mut().for_each(|(_, p)| p.tell(&t0.to_string()));
    }

    fn list(&self, plan: &Plan, said: &[Json]) -> Json {
        let one = |(role, p): &(Role, Program)| {
            Json::obj([
                ("role", role.key().into()),
                ("part", plan.part(*role).into()),
                ("name", plan.exe(*role).into()),
                ("pid", i64::from(p.pid()).into()),
            ])
        };
        let mut v: Vec<Json> = self.programs.iter().map(one).collect();
        if plan.cause.has_child() {
            // The short-lived ones: all under one name, their numbers as whoever started them noted them.
            let pids = said.iter().flat_map(|j| j.get("children").arr().to_vec()).collect();
            v.push(Json::obj([
                ("role", "child".into()),
                ("part", plan.part(Role::Child).into()),
                ("name", plan.exe(Role::Child).into()),
                ("pids", Json::Arr(pids)),
            ]));
        }
        Json::Arr(v)
    }

    fn said(&self, role: Role) -> Vec<String> {
        self.programs.iter().filter(|(r, _)| *r == role).flat_map(|(_, p)| p.lines.try_iter()).collect()
    }

    /// Programs of the cast that are gone although nobody dismissed them.
    fn lost(&mut self) -> Vec<String> {
        self.programs.iter_mut().filter_map(|(r, p)| p.ended().map(|c| format!("{} ended with {c}", r.key()))).collect()
    }
}

impl Drop for Cast {
    fn drop(&mut self) {
        self.programs.iter_mut().for_each(|(_, p)| p.dismiss());
        self.programs.iter_mut().for_each(|(_, p)| drop(p.finish(5.0)));
        // Windows lets go of a program's file a moment after its end.
        for _ in 0..20 {
            if std::fs::remove_dir_all(&self.dir).is_ok() || !self.dir.exists() {
                return;
            }
            sleep_ms(100);
        }
    }
}

/// One contestant at work.
pub struct Running {
    pub program: Program,
    pub job: Job,
    before: Vec<(String, f64)>,
}

impl Running {
    pub fn start(c: &Contestant, exe: &Path, dir: &Path, victim: &str, seconds: u32) -> Result<Running, String> {
        let before = sessions();
        let job = Job::new()?;
        let mut program = Program::start(&job, exe, &c.args(victim, seconds), dir, Some(&dir.join("output.txt")))?;
        match c.ready {
            Some(word) => drop(program.wait_for(word, 60.0)?),
            None => sleep_ms(5_000),
        }
        if let Some(code) = program.ended() {
            return Err(format!("ended with {code} before the start"));
        }
        Ok(Running { program, job, before })
    }

    /// Buffer memory of the recordings it opened.
    pub fn buffers_mb(&self) -> f64 {
        sessions().iter().filter(|(n, _)| !self.before.iter().any(|(b, _)| b == n)).map(|(_, mb)| mb).sum()
    }

    /// Asks it to finish. Returns how that went, and the recordings it left behind (now stopped).
    pub fn stop(mut self) -> (Option<i32>, Vec<String>) {
        let code = self.program.stop(40.0);
        let left: Vec<String> = sessions().into_iter().map(|(n, _)| n).filter(|n| !self.before.iter().any(|(b, _)| b == n)).collect();
        // Only what appeared together with this contestant and carries its name is ours to stop.
        let own = |n: &String| ["wtfis", "stuttometer", "lagcam", "hitchhound"].iter().any(|w| n.to_lowercase().contains(w));
        let left: Vec<String> = left.into_iter().filter(own).collect();
        left.iter().for_each(|n| stop_session(n));
        (code, left)
    }
}

/// How a round is played.
pub struct Round<'a> {
    pub plan: &'a Plan,
    pub contestant: Contestant,
    pub exe: Option<&'a Path>,
    /// Where the raw results of this round go.
    pub out: &'a Path,
    pub work: &'a Path,
    pub settle_ms: u32,
    pub memory_cap_mb: u64,
}

/// Local time in milliseconds since midnight, for reading the clock times in WTFIsStalling's log.
fn time_of_day() -> i64 {
    let mut t = unsafe { std::mem::zeroed() };
    unsafe { windows_sys::Win32::System::SystemInformation::GetLocalTime(&mut t) };
    ((i64::from(t.wHour) * 60 + i64::from(t.wMinute)) * 60 + i64::from(t.wSecond)) * 1000 + i64::from(t.wMilliseconds)
}

/// Somebody moves the mouse over the victim's window, a little and often, until `end`.
/// Returns when it did so.
pub fn hand(seed: u64, end: i64) -> Arc<Mutex<Vec<i64>>> {
    let moved = Arc::new(Mutex::new(Vec::new()));
    let note = moved.clone();
    std::thread::spawn(move || {
        // A real mouse does not wait for a free processor.
        unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_TIME_CRITICAL) };
        let mut r = Rng::new(seed ^ 99);
        while qpc() < end {
            sleep_ms(r.range(40, 120));
            nudge(&mut r);
            note.lock().unwrap_or_else(|e| e.into_inner()).push(qpc());
        }
    });
    moved
}

fn nudge(r: &mut Rng) {
    // Where the victim is, see `window` in victim.rs. Elsewhere other windows get the input.
    let mut p = POINT { x: 0, y: 0 };
    let there = unsafe { GetCursorPos(&mut p) } != 0 && (200..440).contains(&p.x) && (150..310).contains(&p.y);
    if !there {
        unsafe { SetCursorPos(320, 230) };
    }
    let mut i: INPUT = unsafe { std::mem::zeroed() };
    i.r#type = INPUT_MOUSE;
    i.Anonymous.mi.dx = r.range(0, 6) as i32 - 3;
    i.Anonymous.mi.dy = r.range(0, 6) as i32 - 3;
    i.Anonymous.mi.dwFlags = MOUSEEVENTF_MOVE;
    unsafe { SendInput(1, &i, std::mem::size_of::<INPUT>() as i32) };
}

/// A key no program here listens to.
fn key() {
    let mut keys: [INPUT; 2] = unsafe { std::mem::zeroed() };
    for (n, i) in keys.iter_mut().enumerate() {
        i.r#type = INPUT_KEYBOARD;
        i.Anonymous.ki.wVk = VK_F24;
        i.Anonymous.ki.dwFlags = if n == 0 { 0 } else { KEYEVENTF_KEYUP };
    }
    unsafe { SendInput(2, keys.as_ptr(), std::mem::size_of::<INPUT>() as i32) };
}

/// Somebody comes back at each of these moments and moves the mouse, or types, for a while.
/// Returns when it was touched.
fn come_back(seed: u64, moments: Vec<i64>) -> Arc<Mutex<Vec<i64>>> {
    let touched = Arc::new(Mutex::new(Vec::new()));
    let note = touched.clone();
    std::thread::spawn(move || {
        unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_TIME_CRITICAL) };
        let mut r = Rng::new(seed ^ 77);
        for (n, t) in moments.into_iter().enumerate() {
            let types = (seed + n as u64) % 3 == 0;
            sleep_until(t);
            while qpc() < t + ticks(f64::from(TOUCH_MS)) {
                note.lock().unwrap_or_else(|e| e.into_inner()).push(qpc());
                if types {
                    key();
                } else {
                    nudge(&mut r);
                }
                sleep_ms(r.range(40, 120));
            }
        }
    });
    touched
}

pub fn play(r: &Round) -> Result<Json, String> {
    let plan = r.plan;
    std::fs::create_dir_all(r.out).map_err(|e| format!("{}: {e}", r.out.display()))?;
    let silent = r.contestant.name == CONTROL.name;
    let mut cast = Cast::raise(plan, silent, r.work, r.memory_cap_mb)?;
    // LagCam looks at most once in ten seconds and judges a freeze in between at the next look.
    // When memory is short it keeps the recording for up to 120 s before it looks at it.
    let tail_ms = if plan.cause.plain() == Cause::Memory && !silent { 135_000 } else { 15_000 };
    let mut trouble = Json::Null;
    let mut running = None;
    if let Some(exe) = r.exe {
        let victim = format!("{}.exe", plan.exe(Role::Victim));
        let seconds = (r.settle_ms + plan.length_ms() + tail_ms) / 1000 + 60;
        match Running::start(&r.contestant, exe, r.out, &victim, seconds) {
            Ok(x) => running = Some(x),
            Err(e) => trouble = e.into(),
        }
    }
    sleep_ms(r.settle_ms);
    let t0 = qpc() + ticks(200.0);
    let clock = Json::obj([("qpc", qpc().into()), ("ms_of_day", time_of_day().into())]);
    cast.start(t0);
    let mut moved = Arc::default();
    if plan.hand {
        moved = hand(plan.seed, t0 + ticks(f64::from(plan.length_ms())));
    }
    if plan.cause.back() {
        moved = come_back(plan.seed, plan.returns().iter().map(|b| t0 + ticks(f64::from(*b))).collect());
    }
    for s in &plan.stalls {
        sleep_until(t0 + ticks(f64::from(s.at_ms + 2 * LEAD_MS + s.hold_ms) + 500.0));
        if let (Family::Wtfis, Some(x)) = (r.contestant.family, &mut running) {
            x.program.tell(""); // "I felt it"
        }
    }
    sleep_until(t0 + ticks(f64::from(plan.length_ms() + tail_ms)));
    let (mut ended, mut left) = (Json::Null, Vec::new());
    if let Some(mut x) = running {
        if let Some(code) = x.program.ended() {
            trouble = format!("ended with {code} during the round").into();
        }
        let (code, l) = x.stop();
        ended = code.map_or("had to be forced".into(), |c| i64::from(c).into());
        left = l;
    }
    let lost = cast.lost();
    let said: Vec<Json> = [Role::Victim, Role::Culprit, Role::Beside, Role::Scanner, Role::Asker].iter().flat_map(|r| cast.said(*r)).filter_map(|l| Json::parse(&l).ok()).collect();
    let programs = cast.list(plan, &said);
    let notes = cast.early.iter().chain(&said).map(|j| j.get("note").str().to_string()).filter(|n| !n.is_empty()).collect();
    let silences: Vec<Json> = said.into_iter().filter(|j| !j.get("from_qpc").is_null()).collect();
    let texts = |v: Vec<String>| Json::Arr(v.into_iter().map(Json::from).collect());
    let round = Json::obj([
        ("seed", (plan.seed as i64).into()),
        ("cause", plan.cause.key().into()),
        ("contestant", r.contestant.name.into()),
        ("stalls", plan.stalls.len().into()),
        ("hand", plan.hand.into()),
        ("busy", plan.busy.into()),
        ("decoy", format!("{:?}", plan.decoy).into()),
        ("freq", freq().into()),
        ("start_qpc", t0.into()),
        ("clock", clock),
        ("victim", cast.picture.clone()),
        ("cast", programs),
        ("silences", Json::Arr(silences)),
        ("mouse_qpc", Json::Arr(moved.lock().unwrap_or_else(|e| e.into_inner()).iter().map(|t| Json::from(*t)).collect())),
        ("trouble", trouble),
        ("ended", ended),
        ("sessions_left", texts(left)),
        ("cast_lost", texts(lost)),
        ("notes", texts(notes)),
    ]);
    std::fs::write(r.out.join("round.json"), round.to_string()).map_err(|e| e.to_string())?;
    Ok(round)
}
