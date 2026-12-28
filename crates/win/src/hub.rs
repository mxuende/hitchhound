//! The running program: recorder, detector and what happens after a hiccup.
//!
//! Threads: the window thread (tray, one-shot input alarm), the watch thread (heartbeat while somebody is there,
//! decisions), and Windows' delay-report reader. All three sleep without a timer when nobody uses the computer.
use crate::closer::Closer;
use crate::etw::{self, Session, Stats, BELL, QUEUE};
use crate::logic::*;
use crate::setup::{Folder, Room};
use crate::sys::*;
use crate::tables;
use lagcam_face::{Hiccup, Unrecorded, NO_MEMORY, PRODUCT};
use std::collections::VecDeque;
use std::fs::File;
use std::io::Write;
use std::os::windows::io::AsRawHandle;
use std::os::windows::process::CommandExt;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::SystemInformation::GetTickCount;
use windows_sys::Win32::System::Threading::*;
use windows_sys::Win32::UI::Input::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

/// Window class of the hidden window; a second start finds the first one by it.
pub fn class() -> String {
    format!("{PRODUCT}Hub")
}
/// Wait for the next input again (sent by the watch thread when the computer falls quiet).
const WM_ARM: u32 = WM_APP + 1;
/// A verdict is ready (tray only); the hiccups are in `FRESH`.
pub const WM_FRESH: u32 = WM_APP + 2;
pub const WM_TRAY: u32 = WM_APP + 3;
pub static FRESH: Mutex<Vec<Fresh>> = Mutex::new(Vec::new());
/// An answer, and how to tell it: see `Found`.
pub struct Fresh {
    pub hiccup: Hiccup,
    pub starting: bool,
    pub again: bool,
}
/// Programs that came back after we had looked at them while they hung: name and whole length in ms.
pub static GREW: Mutex<Vec<(String, u64)>> = Mutex::new(Vec::new());

const BEAT_MS: u64 = 100;
/// No input for this long: stop the heartbeat. Longer than the 5 s after which Windows calls a window hung.
/// Who waits for a slow program does not touch the mouse either. With 6 s, 5 freezes of 0.9 to 1.3 s went unnoticed that
/// began 8 to 10 s after we had gone to rest (seen on real Windows).
const QUIET_MS: u64 = 30_000;

/// What a program waited for is proven by what ends the wait. So we look when it is back, and before that only if it
/// hangs this long: perhaps it never comes back.
const HUNG_MS: u64 = 30_000;

/// A window that has not answered for so long gets a closer look while it still hangs. In effect 0.3 s: we only see it at a
/// heartbeat, the third one comes a trifle before 300 ms, and the fourth would lose another 100 ms.
const CLOSER_MS: u64 = 250;

/// How closely we watch. Only `Busy` has a timer of ours.
#[derive(Clone, Copy, Debug, PartialEq)]
enum State {
    /// Somebody uses the computer: ten heartbeats a second.
    Busy,
    /// No input for `QUIET_MS`, perhaps reading: no heartbeat and no questions, but Windows still
    /// hands over its freeze reports once a second. We sleep until there is one.
    Quiet,
    /// No input for `AWAY_MS`, or paused: nothing at all until the next input.
    Away,
}

pub struct Cfg {
    pub sessions: [String; 3],
    /// The mutex we hold: as long as it exists, the sessions are ours.
    pub one: String,
    pub log: Option<Mutex<File>>,
    /// Behave as if somebody used the computer all the time (tests without a screen).
    pub always: bool,
    pub no_limit: bool,
    /// Test only: look at every freeze a second time so many ms later, to see whether a later recording knows more.
    pub twice_ms: u64,
    pub win32k: bool,
    pub heartbeat: bool,
    pub ask: bool,
    pub ring: Ring,
    /// Test only: use this recording instead of the ring.
    pub fake: Option<String>,
}

impl Cfg {
    pub fn log(&self, line: &str) {
        if let Some(l) = &self.log {
            let mut l = l.lock().unwrap_or_else(|e| e.into_inner());
            let _ = l.write_all(format!("{line}\n").as_bytes()).and_then(|_| l.flush());
        }
    }
}

struct Shared {
    quit: Handle,
    wake: Handle,
    bell: Handle,
    /// Time to ask the window in front.
    ask: Handle,
    paused: AtomicBool,
    /// Another user has the screen. His own program records then: Windows has room for few recordings, and ours have one name.
    switched: AtomicBool,
    /// So many looks go on: saved, but not answered yet.
    busy: AtomicU64,
    /// awake_clock_ms at the last resume from sleep, 0 = never.
    resumed: AtomicU64,
    /// How long the computer has slept since it was started, as far as we noticed.
    slept: AtomicU64,
    /// From the start of the last look to its answer, in ms.
    pace: AtomicU64,
    /// The last trouble we told.
    trouble: Mutex<String>,
    /// Room on the disk for one recording.
    room: Room,
    /// The question that waits for an answer: since when, and which process and thread. 0 = none.
    asking: Mutex<(u64, u32, u32)>,
}

#[derive(Clone)]
pub struct Hub {
    s: Arc<Shared>,
    pub cfg: Arc<Cfg>,
}

/// Stopped by whoever drops it: sessions first, then the thread.
pub struct Running {
    hub: Hub,
    thread: Option<JoinHandle<()>>,
}

impl Drop for Running {
    fn drop(&mut self) {
        self.hub.quit();
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

struct Sessions {
    rec: Session,
    delays: Option<Session>,
    reader: Option<JoinHandle<()>>,
}

impl Sessions {
    fn start(cfg: &Cfg) -> Result<Sessions, String> {
        let mut s = Sessions { rec: Session::recorder(&cfg.sessions[0], cfg.ring)?, delays: None, reader: None };
        if cfg.win32k {
            s.start_delays(cfg)?;
        }
        Ok(s)
    }

    fn start_delays(&mut self, cfg: &Cfg) -> Result<(), String> {
        self.delays = None; // ends the reader
        if let Some(r) = self.reader.take() {
            let _ = r.join();
        }
        let d = Session::delays(&cfg.sessions[1])?;
        self.reader = Some(etw::listen(&cfg.sessions[1])?);
        self.delays = Some(d);
        Ok(())
    }

    /// Other tools can end our sessions. Starts again what is missing; says what that was.
    fn revive(&mut self, cfg: &Cfg) -> Result<[bool; 2], String> {
        let gone = [etw::stats(&cfg.sessions[0]).is_none(), cfg.win32k && etw::stats(&cfg.sessions[1]).is_none()];
        // Two users with a screen each, on a server: the program that came later has put its own reports in the place of ours.
        // Ending those would begin a fight without end, so we read along.
        if !gone[1] && self.reader.as_ref().is_some_and(|r| r.is_finished()) {
            self.reader = Some(etw::listen(&cfg.sessions[1])?);
        }
        if gone[0] {
            let new = Session::recorder(&cfg.sessions[0], cfg.ring)?;
            // Dropping the old one would end the new one: they have the same name.
            std::mem::forget(std::mem::replace(&mut self.rec, new));
        }
        if gone[1] {
            self.start_delays(cfg)?;
        }
        Ok(gone)
    }
}

impl Sessions {
    /// Begins the recording anew, with an empty ring.
    fn renew(&mut self, cfg: &Cfg) -> Result<(), String> {
        etw::stop(&cfg.sessions[0]);
        let new = Session::recorder(&cfg.sessions[0], cfg.ring)?;
        std::mem::forget(std::mem::replace(&mut self.rec, new)); // they have the same name
        Ok(())
    }
}

impl Drop for Sessions {
    fn drop(&mut self) {
        self.delays = None; // ends the reader
        if let Some(r) = self.reader.take() {
            let _ = r.join();
        }
    }
}

impl Hub {
    pub fn new(cfg: Cfg) -> Hub {
        let s = Shared {
            quit: new_signal(), // two threads wait for it
            wake: new_event(),
            bell: new_event(),
            ask: new_event(),
            paused: AtomicBool::new(false),
            switched: AtomicBool::new(false),
            busy: AtomicU64::new(0),
            pace: AtomicU64::new(0),
            resumed: AtomicU64::new(0),
            slept: AtomicU64::new(slept_ms()),
            trouble: Mutex::new(String::new()),
            room: Room::new(cfg.ring.kb as u64 * 1024),
            asking: Mutex::default(),
        };
        BELL.store(s.bell.0, Relaxed);
        Hub { s: Arc::new(s), cfg: Arc::new(cfg) }
    }

    /// Starts recording and watching. `hwnd` is the hidden window that catches the input alarm.
    pub fn run(&self, hwnd: HWND) -> Result<Running, String> {
        let sessions = if self.s.paused.load(Relaxed) { None } else { Some(Sessions::start(&self.cfg)?) };
        let hub = self.clone();
        let hwnd = hwnd as isize;
        let thread = std::thread::Builder::new()
            .stack_size(256 * 1024)
            .spawn(move || Watch::new(hub, hwnd, sessions).run())
            .map_err(|e| e.to_string())?;
        if self.cfg.ask {
            let hub = self.clone();
            std::thread::Builder::new().stack_size(128 * 1024).spawn(move || ask(hub)).map_err(|e| e.to_string())?;
        }
        unsafe { SetEvent(self.s.wake.0) };
        Ok(Running { hub: self.clone(), thread: Some(thread) })
    }

    /// Ends the watch thread, which ends the recording. For the moment when Windows goes down and nobody can wait.
    pub fn quit(&self) {
        unsafe { SetEvent(self.s.quit.0) };
    }
    /// Says what is wrong, once: a full disk would otherwise be reported with every freeze.
    fn trouble(&self, text: &str) {
        let mut last = self.s.trouble.lock().unwrap_or_else(|e| e.into_inner());
        if *last != text {
            self.cfg.log(&format!("{{\"t\":\"error\",\"text\":{}}}", quote(text)));
            *last = text.into();
        }
    }
    pub fn pause(&self, on: bool) {
        self.s.paused.store(on, Relaxed);
        unsafe { SetEvent(self.s.wake.0) };
    }
    /// The screen now belongs to another user, or is ours again.
    pub fn switched(&self, away: bool) {
        self.s.switched.store(away, Relaxed);
        unsafe { SetEvent(self.s.wake.0) };
    }
    /// A test gives back the room it kept. The installed program keeps it, the disk may be full at the next start.
    pub fn forget_room(&self) {
        self.s.room.drop_it();
    }
    /// Queued without ringing: decided a beat or two later, together with what Windows reports until then.
    fn push(&self, f: Found) {
        QUEUE.lock().unwrap_or_else(|e| e.into_inner()).push(f);
    }
    /// Paused, or the screen belongs to somebody else.
    fn resting(&self) -> bool {
        self.paused() || self.s.switched.load(Relaxed)
    }
    pub fn paused(&self) -> bool {
        self.s.paused.load(Relaxed)
    }

    /// Messages of the hidden window that belong to us. Some(result) = handled.
    pub fn message(&self, hwnd: HWND, msg: u32, w: WPARAM) -> Option<LRESULT> {
        match msg {
            // We never look at what was typed or moved: the message itself is the news, and when it was written. One is enough.
            WM_INPUT => {
                let late = late_ms(unsafe { GetMessageTime() } as u32, unsafe { GetTickCount() });
                urgent(false);
                arm(hwnd, false);
                if let Some(late) = late.filter(|_| self.cfg.heartbeat && !self.resting()) {
                    self.push(late_heartbeat(late));
                }
                unsafe { SetEvent(self.s.wake.0) };
                None // DefWindowProc must clean up
            }
            WM_ARM => {
                urgent(true);
                arm(hwnd, true);
                if input_ago_ms() < 500 {
                    unsafe { SetEvent(self.s.wake.0) }; // somebody came back while we were arming
                }
                Some(0)
            }
            WM_POWERBROADCAST if w as u32 == PBT_APMRESUMEAUTOMATIC => {
                self.s.resumed.store(awake_clock_ms().max(1), Relaxed);
                self.s.slept.store(slept_ms(), Relaxed);
                Some(1)
            }
            // An answer to write down, or our icon: that is work, and nobody else shall wait for it.
            WM_FRESH | WM_TRAY => {
                urgent(false);
                None
            }
            _ => None,
        }
    }
}

/// While this thread waits for somebody to come back it stands as far in front as the heartbeat does otherwise.
fn urgent(on: bool) {
    unsafe { SetThreadPriority(GetCurrentThread(), if on { THREAD_PRIORITY_HIGHEST } else { THREAD_PRIORITY_NORMAL }) };
}

/// This thread wanted to run and could not for so long, until now.
fn late_heartbeat(late: u64) -> Found {
    let to = qpc();
    Found {
        pid: unsafe { GetCurrentProcessId() },
        tid: unsafe { GetCurrentThreadId() },
        from: to.saturating_sub(ms_qpc(late, freq())),
        to,
        by: By::Heartbeat,
        front: true,
        name: String::new(),
        raw: String::new(),
        asker: 0,
        starting: false,
        again: false,
        own_ms: 0,
    }
}

/// Asks Windows for one message when the mouse, keyboard, touch screen or pen is used, whoever is in front.
fn arm(hwnd: HWND, on: bool) {
    let device = |page, usage| RAWINPUTDEVICE {
        usUsagePage: page,
        usUsage: usage,
        dwFlags: if on { RIDEV_INPUTSINK } else { RIDEV_REMOVE },
        hwndTarget: if on { hwnd } else { null_mut() },
    };
    let all = [device(1, 2), device(1, 6), device(13, 4), device(13, 2)];
    unsafe { RegisterRawInputDevices(all.as_ptr(), all.len() as u32, size_of::<RAWINPUTDEVICE>() as u32) };
}

/// The hidden window every mode needs. `on_message` gets what the hub does not handle.
pub fn window(proc: WNDPROC) -> HWND {
    unsafe {
        let class = wide(&class());
        let me = GetModuleHandleW(null());
        let c = WNDCLASSW { lpfnWndProc: proc, hInstance: me, lpszClassName: class.as_ptr(), ..std::mem::zeroed() };
        RegisterClassW(&c);
        // A real (never shown) top-level window: message-only windows do not hear about sleep and log-off.
        CreateWindowExW(0, class.as_ptr(), class.as_ptr(), WS_POPUP, 0, 0, 0, 0, null_mut(), null_mut(), me, null())
    }
}

#[derive(Clone, Copy)]
struct Front {
    since: u64,
    tid: u32,
    pid: u32,
}

/// Memory is short, and saving would take some from everybody. So the recording was stopped, which leaves everything in the ring that
/// we own anyway, and is saved when memory is back. What will not wait that long was noted at once.
struct Held {
    found: Vec<Found>,
    what: &'static str,
    /// When the events went off: on the clock, as file time, and on the clock of the watch.
    at: u64,
    until: u64,
    since: u64,
    memory: String,
    names: String,
}

struct Watch {
    hub: Hub,
    hwnd: isize,
    /// Stands before the sessions: it ends first.
    closer: Option<Arc<Closer>>,
    /// The question (its beginning) that the closer looks at now. 0 = none.
    looking: u64,
    /// The file that keeps room has given up its place for the look that goes on now. So much was free before.
    gave: Option<u64>,
    sessions: Option<Sessions>,
    state: State,
    last: u64,
    beats: u64,
    /// The last few owners of the front window, newest at the end.
    fronts: Vec<Front>,
    /// Something was found; for so many beats we have waited for the other reports about it.
    asked: u32,
    /// Freezes already dealt with: thread, end, and whether it was still going on.
    done: Vec<Done>,
    /// Found, but we may not look yet.
    waiting: Vec<Found>,
    limits: Limits,
    shortage: Shortage,
    held: Option<Held>,
    /// Test only: what is looked at a second time, and when.
    second: Option<(Vec<Found>, u64)>,
    /// Who had how much memory, the last two notes, and how long the last one took.
    notes: Vec<Note>,
    /// Clock and free memory at each heartbeat of the last minute.
    free: VecDeque<(u64, u64)>,
    note_us: u64,
    /// The thread that hangs right now and since when.
    hung: Option<(u32, u64)>,
    /// What Windows had lost when we last looked.
    lost: Losses,
    /// When we last made sure that both sessions still run.
    checked: Option<u64>,
}

impl Watch {
    fn new(hub: Hub, hwnd: isize, sessions: Option<Sessions>) -> Watch {
        let mut limits = Limits::default();
        limits.off = hub.cfg.no_limit;
        let closer = sessions.as_ref().and_then(|_| closer(&hub.cfg));
        Watch { hub, hwnd, closer, looking: 0, gave: None, sessions, state: State::Away, last: 0, beats: 0, fronts: vec![], asked: 0, done: vec![], waiting: vec![], limits, shortage: Shortage::default(), held: None, second: None, notes: vec![], free: VecDeque::new(), note_us: 0, hung: None, lost: Losses::default(), checked: None }
    }

    fn run(mut self) {
        let s = self.hub.s.clone();
        let timer = Handle(unsafe { CreateWaitableTimerExW(null(), null(), 0, TIMER_ALL_ACCESS) });
        // As urgent as the thread of the window in front: if we wait, the user waits.
        unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_HIGHEST) };
        let handles = [s.quit.0, s.wake.0, s.bell.0, timer.0];
        trim();
        loop {
            let before = self.state;
            match unsafe { WaitForMultipleObjects(4, handles.as_ptr(), 0, INFINITE) } {
                1 => {
                    self.follow_pause();
                    self.state = if self.sessions.is_some() { State::Busy } else { State::Away };
                }
                2 => {
                    self.look_closer();
                    self.check();
                    if self.state == State::Busy {
                        self.proceed(); // new reports are decided at the next heartbeats, all together
                    } else {
                        self.consider();
                    }
                }
                3 if self.state == State::Busy => self.beat(),
                3 if nobody_for_ms() < QUIET_MS => self.state = State::Busy, // a film has started meanwhile
                3 => self.state = State::Away,
                _ => break,
            }
            if self.state != before {
                if self.state == State::Busy {
                    self.check();
                }
                self.enter(timer.0);
            }
        }
        self.give_up_all("stopped before we could look");
    }

    fn enter(&mut self, timer: HANDLE) {
        let wait = |ms: u64, again: u64| unsafe { SetWaitableTimer(timer, &(-(ms as i64) * 10_000), again as i32, None, null(), 0) };
        let flush = |s: u32| self.sessions.iter().filter_map(|x| x.delays.as_ref()).for_each(|d| d.flush_every(s));
        match self.state {
            State::Busy => {
                self.beats = 0;
                flush(1); // `check` has made sure that there is something to flush
                wait(BEAT_MS, BEAT_MS);
            }
            State::Quiet => {
                wait(AWAY_MS - QUIET_MS, 0);
                unsafe { PostMessageW(self.hwnd as HWND, WM_ARM, 0, 0) };
            }
            State::Away => {
                unsafe { CancelWaitableTimer(timer) };
                flush(etw::AWAY_FLUSH_S);
            }
        }
        self.hub.cfg.log(&format!("{{\"t\":\"state\",\"state\":\"{:?}\",\"qpc\":{}}}", self.state, qpc()));
        self.last = awake_clock_ms();
    }

    fn follow_pause(&mut self) {
        match (self.hub.resting(), self.sessions.is_some()) {
            (true, true) => {
                self.give_up_all("paused before we could look");
                (self.closer, self.looking) = (None, 0);
                self.sessions = None;
            }
            (false, false) => match Sessions::start(&self.hub.cfg) {
                Ok(s) => {
                    (self.sessions, self.lost) = (Some(s), Losses::default());
                    if self.closer.is_none() {
                        self.closer = closer(&self.hub.cfg);
                    }
                }
                Err(e) => self.hub.cfg.log(&format!("{{\"t\":\"error\",\"text\":{}}}", quote(&e))),
            },
            _ => {}
        }
    }

    /// Do our sessions still run? At most every 10 s, so that a fight with another tool stays cheap.
    fn check(&mut self) {
        let now = awake_clock_ms();
        if self.hub.cfg.fake.is_some() || self.checked.is_some_and(|t| now.saturating_sub(t) < 10_000) {
            return;
        }
        let Some(s) = &mut self.sessions else { return };
        self.checked = Some(now);
        let revived = s.revive(&self.hub.cfg);
        if matches!(revived, Ok([true, _])) {
            self.give_up_held();
            self.lost = Losses::default();
        }
        let Some(s) = &self.sessions else { return };
        let text = match revived {
            Ok([false, false]) => return,
            Ok([rec, delays]) => {
                if let (true, Some(d)) = (delays, &s.delays) {
                    d.flush_every(if self.state == State::Away { etw::AWAY_FLUSH_S } else { 1 });
                }
                format!("somebody ended our recording (recorder: {rec}, reports: {delays}); started again")
            }
            Err(e) => format!("somebody ended our recording and it does not start again: {e}"),
        };
        self.hub.cfg.log(&format!("{{\"t\":\"error\",\"text\":{}}}", quote(&text)));
    }

    /// While a window owes us an answer, more is recorded about it. Returns at once.
    fn look_closer(&mut self) {
        let Some(c) = &self.closer else { return };
        if self.held.is_some() {
            return; // what it saw last belongs to the recording that waits
        }
        let (since, pid, tid) = *self.hub.s.asking.lock().unwrap_or_else(|e| e.into_inner());
        if self.looking != 0 && self.looking != since {
            self.looking = 0;
            c.over();
        }
        if since != 0 && self.looking == 0 && qpc_ms(qpc().saturating_sub(since), freq()) >= CLOSER_MS {
            self.looking = since;
            c.look(pid, tid);
        }
    }

    /// How long the window in front has owed us an answer.
    fn owed_ms(&self) -> u64 {
        let since = self.hub.s.asking.lock().unwrap_or_else(|e| e.into_inner()).0;
        if since == 0 { 0 } else { qpc_ms(qpc().saturating_sub(since), freq()) }
    }

    fn beat(&mut self) {
        let now = awake_clock_ms();
        let late = now.saturating_sub(self.last + BEAT_MS);
        self.last = now;
        self.notice_sleep();
        self.look_at_front();
        self.look_closer();
        // Something may be going on. Otherwise once a second must do: these two were a fifth of what we cost.
        let uneasy = late >= BEAT_MS / 2 || self.owed_ms() >= BEAT_MS / 2;
        if uneasy || self.beats % 10 == 0 {
            let (free, total) = free_memory();
            if self.shortage.due(now) {
                if !self.shortage.add(now, tables::written_out(), free, total) {
                    self.limits.memory_is_back();
                    self.look_at_held();
                } else if self.held.as_ref().is_some_and(|h| now - h.since >= HELD_MS) {
                    self.look_at_held();
                }
            }
            self.free.push_back((qpc(), free));
            self.free.drain(..self.free.len().saturating_sub(600));
        }
        // Windows' report has the true beginning, and the front window has a side of its own when everything stood
        // still. So ask for the reports first and decide a little later.
        let patience = {
            let q = QUEUE.lock().unwrap_or_else(|e| e.into_inner());
            (!q.is_empty()).then(|| patience(&q))
        };
        if patience.is_some_and(|p| self.asked >= p) {
            self.consider();
        } else if patience.is_some() {
            self.asked += 1;
            self.flush();
        }
        if late >= MIN_MS && self.hub.cfg.heartbeat {
            self.hub.push(late_heartbeat(late));
        }
        self.beats += 1;
        if self.beats % 2 == 0 {
            unsafe { SetEvent(self.hub.s.ask.0) };
        }
        if uneasy && self.beats % 2 == 0 {
            self.flush(); // Windows itself hands over its reports only once a second
        }
        self.proceed(); // nothing waits most of the time, and then this costs nothing
        if self.beats % 10 != 0 {
            return;
        }
        self.check();
        self.remember_memory();
        let hung = self.look_for_hung();
        if !hung && self.waiting.is_empty() && self.second.is_none() && self.held.is_none() && !self.hub.cfg.always && nobody_for_ms() > QUIET_MS {
            self.state = State::Quiet;
        }
    }

    /// Once a minute while somebody is there. Without it a freeze for lack of memory could not say who took it.
    fn remember_memory(&mut self) {
        let t = qpc();
        if self.notes.last().is_some_and(|n| qpc_ms(t - n.qpc, freq()) < 60_000) {
            return;
        }
        self.keep_room(); // costs nothing while it is there
        let front: Vec<u32> = self.fronts.last().iter().map(|f| f.tid).collect();
        self.notes.push(tables::memory(false, &front).0);
        self.notes.drain(..self.notes.len().saturating_sub(2));
        self.note_us = (qpc() - t) * 1_000_000 / freq();
    }

    /// Room for a recording, in case the disk fills up.
    fn keep_room(&self) {
        if self.hub.cfg.fake.is_none() && self.gave.is_none() && self.hub.s.busy.load(Relaxed) == 0 {
            self.hub.s.room.keep();
        }
    }

    fn flush(&self) {
        if let Some(d) = self.sessions.as_ref().and_then(|s| s.delays.as_ref()) {
            d.flush();
        }
    }

    fn look_at_front(&mut self) {
        let mut pid = 0;
        let tid = unsafe { GetWindowThreadProcessId(GetForegroundWindow(), &mut pid) };
        if tid != 0 && self.fronts.last().is_none_or(|f| f.tid != tid) {
            self.fronts.push(Front { since: qpc(), tid, pid });
            if self.fronts.len() > 8 {
                self.fronts.remove(0);
            }
        }
    }

    fn was_front(&self, f: &Found) -> bool {
        self.fronts.iter().enumerate().any(|(i, x)| x.tid == f.tid && x.since <= f.to && self.fronts.get(i + 1).is_none_or(|n| n.since >= f.from))
    }

    /// A window that is still frozen has not told Windows anything yet. This asks Windows, not the window.
    fn look_for_hung(&mut self) -> bool {
        unsafe {
            let w = GetForegroundWindow();
            if w.is_null() || IsHungAppWindow(w) == 0 {
                self.hung = None;
                return false;
            }
            // Windows puts a "Ghost" window of its own in front of a hung one; then the previous owner is the one.
            let mut class = [0u16; 8];
            let n = GetClassNameW(w, class.as_mut_ptr(), 8).max(0) as usize;
            let ghost = String::from_utf16_lossy(&class[..n]) == "Ghost";
            let owner = if ghost { self.fronts.iter().rev().nth(1) } else { self.fronts.last() };
            let Some(Front { tid, pid, .. }) = owner.copied() else { return false };
            let to = qpc();
            let from = self.hung.filter(|h| h.0 == tid).map_or(to.saturating_sub(ms_qpc(5_000, freq())), |h| h.1);
            self.hung = Some((tid, from));
            if qpc_ms(to - from, freq()) >= HUNG_MS && !self.done.iter().any(|(t, end, _)| *t == tid && *end >= from) {
                self.hub.push(Found { pid, tid, from, to, by: By::Hung, front: true, name: String::new(), raw: String::new(), asker: 0, starting: false, again: false, own_ms: 0 });
            }
            true
        }
    }

    /// Windows tells us in a message that the computer woke up, but that can take its time, and the first freeze may be over by then.
    /// Its clocks know at once: one goes on during sleep, the other does not.
    fn notice_sleep(&self) {
        let slept = slept_ms();
        if slept > self.hub.s.slept.swap(slept, Relaxed) + 1_000 {
            self.hub.s.resumed.store(awake_clock_ms().max(1), Relaxed);
        }
    }

    fn facts(&self, f: &Found) -> Facts {
        self.notice_sleep();
        let since = qpc_ms(qpc().saturating_sub(f.to), freq());
        let process = open_process(f.pid, PROCESS_QUERY_INFORMATION).or_else(|| open_process(f.pid, PROCESS_QUERY_LIMITED_INFORMATION));
        let resumed = self.hub.s.resumed.load(Relaxed);
        Facts {
            was_front: self.was_front(f),
            age_ms: process.as_ref().and_then(process_age_ms).map(|a| a.saturating_sub(since + f.ms(freq()))),
            debugged: process.as_ref().is_some_and(debugged),
            others: !f.desktop() && of_another_user(f.pid),
            input_ago_ms: if self.hub.cfg.always { 0 } else { nobody_for_ms().saturating_sub(since) },
            awake_ms: (resumed != 0).then(|| awake_clock_ms().checked_sub(resumed + since)).flatten(),
        }
    }

    fn consider(&mut self) {
        self.asked = 0;
        let all = std::mem::take(&mut *QUEUE.lock().unwrap_or_else(|e| e.into_inner()));
        if self.hub.resting() {
            return; // a question from before the pause was answered now, or an old message came
        }
        let keep = self.felt_ones(all);
        self.wait(keep);
        self.proceed();
    }

    fn wait(&mut self, new: Vec<Found>) {
        for f in queue(&mut self.waiting, new) {
            self.skip(&f, "too many at once, longer ones come first");
        }
    }

    /// Those that somebody felt and that are new.
    fn felt_ones(&mut self, all: Vec<Found>) -> Vec<Found> {
        let mut keep = Vec::new();
        for mut f in merge(all) {
            let what = seen(&mut self.done, &f, freq());
            let facts = self.facts(&f);
            after_sleep(&mut f, facts.awake_ms, freq());
            let verdict = if what == Seen::Known { Err("already reported") } else { felt(&f, &facts, freq()) };
            f.starting = !f.desktop() && facts.age_ms.is_some_and(|a| a < STARTING_MS);
            f.again = what == Seen::CameBack;
            if f.name.is_empty() && !f.desktop() {
                f.name = open_process(f.pid, PROCESS_QUERY_LIMITED_INFORMATION).and_then(|h| process_path(&h)).map(|p| file_name(&p).to_string()).unwrap_or_default();
            }
            if what == Seen::CameBack {
                // Now we can see what it waited for, so it is looked at once more. The length is right in any case.
                self.hub.cfg.log(&format!("{{\"t\":\"came back\",{}}}", found_json(&f)));
                GREW.lock().unwrap_or_else(|e| e.into_inner()).push((f.name.clone(), f.ms(freq())));
                unsafe { PostMessageW(self.hwnd as HWND, WM_FRESH, 0, 0) };
            }
            match verdict {
                Ok(()) => keep.push(f),
                Err(why) => {
                    self.skip(&f, why);
                    if let Some(x) = spared(&f, why) {
                        self.done.push((f.tid, f.to, f.by == By::Hung));
                        tell(self.hwnd, vec![x]);
                    }
                }
            }
        }
        self.done.extend(keep.iter().map(|f| (f.tid, f.to, f.by == By::Hung)));
        let n = self.done.len();
        self.done.drain(..n.saturating_sub(16));
        keep
    }

    /// Looks at what waits, if we may by now.
    fn proceed(&mut self) {
        if self.hub.s.busy.load(Relaxed) == 0 {
            if let Some((found, _)) = self.second.take_if(|s| awake_clock_ms() >= s.1) {
                self.look(found, "second look");
            }
        }
        if let Some(h) = &mut self.held {
            // What ended before is in the recording that waits, though it was reported only now.
            let (mine, rest): (Vec<_>, Vec<_>) = std::mem::take(&mut self.waiting).into_iter().partition(|f| f.to <= h.at && f.by != By::Heartbeat);
            self.waiting = rest;
            if !mine.is_empty() {
                let mine = promised(self.hwnd, mine);
                self.hub.cfg.log(&format!("{{\"t\":\"held too\",\"found\":[{}]}}", found_list(&mine)));
                self.waiting.extend(queue(&mut h.found, mine));
            }
        }
        let Some(longest) = self.waiting.iter().map(|f| f.ms(freq())).max() else { return };
        let first = self.waiting.iter().map(|f| f.to).min().unwrap_or(0);
        let waits = qpc_ms(qpc().saturating_sub(first), freq());
        let pace = self.hub.s.pace.load(Relaxed);
        // Memory is back, but the recording that waits is not saved yet: that is a matter of a second.
        let soon = self.held.is_some() && !self.shortage.short(awake_clock_ms());
        let short = self.shortage.short(awake_clock_ms());
        // To stop the recording costs nothing, whoever is still at work.
        let holds = short && self.held.is_none() && !self.limits.off;
        let no = if soon || !holds && !may_overlap(self.hub.s.busy.load(Relaxed), waits, short) { Err(No::Later) } else { self.limits.allow(awake_clock_ms(), longest, waits, pace) };
        match no {
            Ok(()) => {
                let found = std::mem::take(&mut self.waiting);
                self.second = (self.hub.cfg.twice_ms > 0).then(|| (found.clone(), awake_clock_ms() + self.hub.cfg.twice_ms));
                self.look(found, "stall");
                self.last = awake_clock_ms(); // saving took time; that was us, not a hiccup
                if self.held.is_some() {
                    self.state = State::Busy; // only the heartbeat notices that memory is back, so it goes on, also if nobody is there
                }
            }
            Err(No::Later) => self.state = State::Busy, // the heartbeat asks again; it stops when nothing waits any more
            Err(No::Never(why)) => {
                let left = std::mem::take(&mut self.waiting);
                self.spare(&left, why);
            }
        }
    }

    /// They are not looked into, and the history says why.
    fn spare(&self, left: &[Found], why: &str) {
        left.iter().for_each(|f| self.skip(f, why));
        tell(self.hwnd, left.iter().filter_map(|f| spared(f, why)).collect());
    }

    fn skip(&self, f: &Found, why: &str) {
        self.hub.cfg.log(&format!("{{\"t\":\"skip\",\"why\":{},{}}}", quote(why), found_json(f)));
    }

    /// Saves the ring and hands it to a helper.
    /// `what`: how the answers are called in the log.
    fn look(&mut self, found: Vec<Found>, what: &'static str) {
        crate::setup::sweep();
        let (started, until) = (qpc(), now_file_time());
        let tids: Vec<u32> = found.iter().map(|f| f.tid).collect();
        let (memory, names) = tables::memory(true, &tids); // now, because whoever took it may soon be gone
        for f in found.iter().filter(|f| !f.desktop() && self.hub.cfg.log.is_some()) {
            let before = self.notes.iter().filter(|n| n.qpc <= f.from).max_by_key(|n| n.qpc);
            let text = figures_text(f.pid, f.tid, before.map(|n| (&n.figures, qpc_ms(f.from - n.qpc, freq()))), &memory.figures);
            self.hub.cfg.log(&format!("{{\"t\":\"in memory\",\"tid\":{},\"from_qpc\":{},{text}}}", f.tid, f.from));
        }
        let first = found.iter().map(|f| f.from).min().unwrap_or(0);
        let (now, total) = free_memory();
        let short = self.shortage.add(awake_clock_ms(), tables::written_out(), now, total);
        self.free.push_back((qpc(), now));
        let since = first.saturating_sub(ms_qpc(2_000, freq()));
        let free: Vec<_> = self.free.iter().copied().filter(|f| f.0 >= since).collect();
        let memory = free_text(total, &free) + &memory_text(&memory, &names, note_before(&self.notes, first, freq()), freq());
        if short && !self.limits.off && self.hub.cfg.fake.is_none() && self.sessions.as_ref().is_some_and(|s| s.rec.set_events(&[0; 8]).is_ok()) {
            let (at, since) = (qpc(), awake_clock_ms());
            let names = known_text(&tables::known(until)); // later some of them may be gone
            let took = (qpc() - started) * 1_000_000 / freq();
            let found = promised(self.hwnd, found);
            self.hub.cfg.log(&format!("{{\"t\":\"held\",\"qpc\":{at},\"took_us\":{took},\"found\":[{}]}}", found_list(&found)));
            self.limits.burden(since, 0, true);
            if let Some(c) = &self.closer {
                c.over();
            }
            self.looking = 0;
            self.held = Some(Held { found, what, at, until, since, memory, names });
            return;
        }
        self.save_and_judge(found, what, (started, started, until), memory, String::new());
    }

    /// Memory is back, or we have waited long enough: now the recording that waits is saved and read.
    fn look_at_held(&mut self) {
        if self.hub.s.busy.load(Relaxed) > 0 {
            return; // at the next heartbeat
        }
        let Some(h) = self.held.take() else { return };
        let since = std::mem::take(&mut self.waiting); // `proceed` has given it what it can explain
        self.spare(&since, NO_MEMORY);
        self.save_and_judge(h.found, h.what, (qpc(), h.at, h.until), h.memory, h.names);
        // Between the end of that recording and the next one there is a hole. A new ring has none.
        let renewed = self.sessions.as_mut().map_or(Ok(()), |s| s.renew(&self.hub.cfg));
        self.lost = Losses::default();
        if let Err(e) = renewed {
            self.sessions = None;
            self.hub.cfg.log(&format!("{{\"t\":\"error\",\"text\":{}}}", quote(&e)));
            self.follow_pause();
        }
    }

    /// We stop here. Nothing that was seen may disappear without a word.
    fn give_up_all(&mut self, why: &str) {
        self.give_up_held();
        let new = std::mem::take(&mut *QUEUE.lock().unwrap_or_else(|e| e.into_inner()));
        let new = self.felt_ones(new);
        self.wait(new);
        self.asked = 0;
        self.second = None;
        std::mem::take(&mut self.waiting).iter().for_each(|f| self.skip(f, why));
    }

    /// The recording that waits is gone or will not be saved any more. The history says so already.
    fn give_up_held(&mut self) {
        if let Some(h) = self.held.take() {
            h.found.iter().for_each(|f| self.skip(f, NO_MEMORY));
        }
    }

    /// When we began to save, where the recording ends (it may have had to wait), and the same as file time: programs that came later
    /// are not in it. `names`: who was there, if that was noted already.
    fn save_and_judge(&mut self, mut found: Vec<Found>, what: &'static str, (started, end, until): (u64, u64, u64), memory: String, names: String) {
        let saved = match &self.hub.cfg.fake {
            Some(f) => Ok((None, f.clone(), Stats::default())),
            None => self.save(),
        };
        let (folder, file, stats) = match saved {
            Ok(x) => x,
            Err(e) => {
                if let Some(before) = self.gave.take() {
                    self.hub.s.room.take_back(before);
                }
                if let Some(s) = etw::stats(&self.hub.cfg.sessions[0]) {
                    self.lost.failed(qpc(), s.unwritten);
                }
                return unexplained(&self.hub, self.hwnd, &found, &e);
            }
        };
        if let Some(f) = &folder {
            let _ = std::fs::write(f.file("memory.txt"), memory); // if it fails there is no list, and nobody is named
            if !names.is_empty() {
                let _ = std::fs::write(f.file("names.txt"), &names);
            }
        }
        let (saved, note_us) = ((started, qpc(), end), self.note_us);
        self.limits.burden(awake_clock_ms(), qpc_ms(saved.1.saturating_sub(started), freq()), self.shortage.short(awake_clock_ms()));
        // Freezes in a row: what ended before we began to save is in this recording as well, though it was reported only
        // now. A late heartbeat waits for the report of the window that belongs to it, as always.
        let new = std::mem::take(&mut *QUEUE.lock().unwrap_or_else(|e| e.into_inner()));
        let (new, later): (Vec<_>, Vec<_>) = new.into_iter().partition(|f| f.to <= end && f.by != By::Heartbeat);
        QUEUE.lock().unwrap_or_else(|e| e.into_inner()).extend(later);
        let new = self.felt_ones(new);
        self.wait(queue(&mut found, new));
        let first = found.iter().map(|f| f.from).min().unwrap_or(0);
        let lost = self.lost.saved(first, stats.lost, stats.unwritten);
        let (hub, hwnd, copy) = (self.hub.clone(), self.hwnd, found.clone());
        let gave = self.gave.take();
        let closer = self.closer.as_ref().map(Arc::downgrade); // it ends with the watch, not with a look
        self.hub.s.busy.fetch_add(1, Relaxed);
        let spawned = std::thread::Builder::new().stack_size(256 * 1024).spawn(move || {
            if let Some(c) = closer.and_then(|c| c.upgrade()) {
                c.hand_over(&file, Duration::from_millis(300));
            }
            helper(&hub, hwnd, &file, lost, until, saved, note_us, &found, what);
            drop(folder); // and the recording in it
            if let Some(before) = gave {
                hub.s.room.take_back(before);
            }
            hub.s.pace.store(qpc_ms(qpc().saturating_sub(saved.0), freq()), Relaxed);
            hub.s.busy.fetch_sub(1, Relaxed);
            unsafe { SetEvent(hub.s.bell.0) }; // others may be waiting
            let before = hub.cfg.log.is_some().then(own_memory_kb);
            give_back();
            if let Some(b) = before {
                hub.cfg.log(&format!("{{\"t\":\"own memory\",\"kb\":{b:?},\"after\":{:?},\"handles\":{}}}", own_memory_kb(), own_handles()));
            }
            trim();
        });
        if let Err(e) = spawned {
            self.hub.s.busy.fetch_sub(1, Relaxed);
            unexplained(&self.hub, hwnd, &copy, &e.to_string());
        }
    }

    fn save(&mut self) -> Result<(Option<Folder>, String, Stats), String> {
        let Some(s) = &self.sessions else { return Err("paused".into()) };
        let room = &self.hub.s.room;
        let folder = match room.ask() {
            Ok(gave) => {
                self.gave = gave;
                Folder::new()?
            }
            Err(full) => Folder::elsewhere(room.need).ok_or(full)?,
        };
        let file = folder.file("look.etl");
        let mut saved = s.rec.save(&file);
        // Somebody has filled the disk meanwhile.
        if self.gave.is_none() && saved.as_ref().is_err_and(|e| e.rc == ERROR_DISK_FULL) && room.drop_it() {
            self.gave = Some(0);
            saved = s.rec.save(&file);
        }
        match saved {
            Ok(saved) => Ok((Some(folder), file, saved.stats)),
            Err(e) => {
                if e.rc == ERROR_WMI_INSTANCE_NOT_FOUND {
                    self.sessions = None; // another tool stopped our session: begin again
                    self.follow_pause();
                }
                let full = matches!(e.rc, ERROR_DISK_FULL | ERROR_HANDLE_DISK_FULL);
                Err(if full { format!("{}: {}", crate::setup::FULL, e.text) } else { e.text })
            }
        }
    }
}

fn closer(cfg: &Cfg) -> Option<Arc<Closer>> {
    // Without our questions nobody knows that a window hangs before it is over.
    (cfg.ask && cfg.fake.is_none()).then(|| Arc::new(Closer::new(cfg.sessions.clone(), &cfg.one)))
}

fn found_json(f: &Found) -> String {
    let mut raw = if f.raw.is_empty() { String::new() } else { format!(",\"event\":{{{}}}", f.raw) };
    if f.starting {
        raw += ",\"starting\":true";
    }
    format!(
        "\"victim\":{{\"name\":{},\"pid\":{},\"tid\":{}}},\"desktop\":{},\"from_qpc\":{},\"to_qpc\":{},\"by\":\"{}\"{raw}",
        quote(&f.name),
        f.pid,
        f.tid,
        f.desktop(),
        f.from,
        f.to,
        f.by.text()
    )
}

/// The heavy part runs in a second process of our own, at low priority to begin with: it uses a few hundred MB for a second,
/// and when it ends Windows has every byte back. A damaged recording cannot take the main program down either.
fn helper(hub: &Hub, hwnd: isize, file: &str, lost: [u64; 2], until: u64, saved: (u64, u64, u64), note_us: u64, found: &[Found], what: &str) {
    let run = || -> Result<String, String> {
        let mut c = std::process::Command::new(std::env::current_exe().map_err(|e| e.to_string())?);
        c.arg("analyze").arg(file).args(lost.map(|n| n.to_string())).arg(hub.cfg.ring.kb.to_string()).arg(until.to_string()).arg(std::process::id().to_string());
        c.args(found.iter().map(|f| format!("{}:{}:{}:{}:{}:{}:{}", f.pid, f.tid, f.from, f.to, f.desktop() as u8, f.asker, f.name)));
        c.stdin(std::process::Stdio::null()).creation_flags(CREATE_NO_WINDOW | BELOW_NORMAL_PRIORITY_CLASS);
        c.stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped());
        let child = c.spawn().map_err(|e| e.to_string())?;
        // Usually it is done by now and nobody noticed. If every processor is busy it would wait for many seconds
        // (measured: 15 s); then it gets its fair share.
        unsafe {
            if WaitForSingleObject(child.as_raw_handle() as HANDLE, 300) == WAIT_TIMEOUT {
                SetPriorityClass(child.as_raw_handle() as HANDLE, NORMAL_PRIORITY_CLASS);
            }
        }
        let out = child.wait_with_output().map_err(|e| e.to_string())?;
        let text = String::from_utf8_lossy(&out.stdout).into_owned();
        if out.status.success() {
            Ok(text)
        } else {
            Err(format!("the helper failed: {} {}", out.status, String::from_utf8_lossy(&out.stderr).trim()))
        }
    };
    let text = match run() {
        Ok(t) => t,
        Err(e) => return unexplained(hub, hwnd, found, &e),
    };
    hub.s.trouble.lock().unwrap_or_else(|e| e.into_inner()).clear();
    let mut fresh = Vec::new();
    for line in text.lines() {
        match line.split_once('\t') {
            Some(("J", rest)) => {
                let Some((n, json)) = rest.split_once('\t') else { continue };
                let Some(f) = n.parse::<usize>().ok().and_then(|n| found.get(n)) else { continue };
                // The freeze ended, we decided to look, the recording was saved, the helper was done.
                let after = |t: u64| qpc_ms(t.saturating_sub(f.to), freq());
                let (look, saved_at, done) = (after(saved.0), after(saved.1), after(qpc()));
                let held = if saved.2 < saved.0 { format!("\"held_ms\":{},", qpc_ms(saved.0 - saved.2, freq())) } else { String::new() };
                hub.cfg.log(&format!("{{\"t\":\"{what}\",\"stall\":{n},\"verdict_after_ms\":{done},\"look_after_ms\":{look},{held}\"saved_ms\":{},\"note_us\":{note_us},{},{json}}}", saved_at - look, found_json(f)));
            }
            Some(("S", rest)) => {
                let Some((n, why)) = rest.split_once('\t') else { continue };
                if let Some(f) = n.parse::<usize>().ok().and_then(|n| found.get(n)) {
                    hub.cfg.log(&format!("{{\"t\":\"skip\",\"why\":{},{}}}", quote(why), found_json(f)));
                }
            }
            Some(("H", rest)) => {
                let Some((n, line)) = rest.split_once('\t') else { continue };
                if let (Some(f), Some(hiccup)) = (n.parse::<usize>().ok().and_then(|n| found.get(n)), Hiccup::from_line(line)) {
                    fresh.push(Fresh { hiccup, starting: f.starting, again: f.again });
                }
            }
            _ => {}
        }
    }
    if what == "stall" {
        tell(hwnd, fresh);
    }
}

/// Something went wrong on our side. The freeze was real, so it is told all the same, without a name.
fn unexplained(hub: &Hub, hwnd: isize, found: &[Found], why: &str) {
    hub.trouble(why);
    let mut fresh = Vec::new();
    for f in found {
        if f.desktop() {
            hub.cfg.log(&format!("{{\"t\":\"skip\",\"why\":\"a late heartbeat without a recording proves nothing\",{}}}", found_json(f)));
            continue;
        }
        let verdict = without_recording(f, freq());
        let after = qpc_ms(qpc().saturating_sub(f.to), freq());
        hub.cfg.log(&format!("{{\"t\":\"stall\",\"stall\":0,{},{},\"complete\":false,\"why\":{},\"verdict_after_ms\":{after}}}", found_json(f), verdict_json(&verdict), quote(why)));
        let victim = if f.name.is_empty() { "?".into() } else { f.name.clone() }; // empty would mean the whole computer
        let hiccup = Hiccup { at: local_now() - (after / 1000) as i64, victim, verdict, complete: false, unrecorded: Unrecorded::from_log(why) };
        fresh.push(Fresh { hiccup, starting: f.starting, again: f.again });
    }
    tell(hwnd, fresh);
}

/// For the history: we saw this freeze, but did not look into it. It names nobody, not even the frozen program: without a recording
/// its own work on the processor may as well be the search for memory. A late heartbeat proves nothing here either, and other reasons
/// not to look (nobody was there, not the window in front) are no news for anybody.
fn spared(f: &Found, why: &str) -> Option<Fresh> {
    let at = local_now() - (qpc_ms(qpc().saturating_sub(f.to), freq()) / 1000) as i64;
    let victim = if f.name.is_empty() { "?".into() } else { f.name.clone() };
    let hiccup = Hiccup { at, victim, verdict: nobody(f, freq()), complete: false, unrecorded: Unrecorded::from_log(why) };
    (!f.desktop() && hiccup.unrecorded.spared()).then_some(Fresh { hiccup, starting: f.starting, again: f.again })
}

/// These have to wait for their answer. The history says at once that they were seen and not looked into, and why: whatever happens
/// until then, they do not disappear. The answer takes the place of that.
fn promised(hwnd: isize, mut found: Vec<Found>) -> Vec<Found> {
    tell(hwnd, found.iter().filter_map(|f| spared(f, NO_MEMORY)).collect());
    found.iter_mut().filter(|f| !f.desktop()).for_each(|f| f.again = true);
    found
}

fn found_list(found: &[Found]) -> String {
    found.iter().map(|f| format!("{{{}}}", found_json(f))).collect::<Vec<_>>().join(",")
}

fn tell(hwnd: isize, fresh: Vec<Fresh>) {
    if !fresh.is_empty() {
        FRESH.lock().unwrap_or_else(|e| e.into_inner()).extend(fresh);
        unsafe { PostMessageW(hwnd as HWND, WM_FRESH, 0, 0) };
    }
}

/// Windows reports a thread that did not come back for its messages in time. It does not report one that waits for
/// messages, is woken and gets no processor (measured: a window was silent for 0.7 s, and no report), unless input was
/// waiting for it. So we ask as well: an empty message to the window in front, five times a second while somebody is
/// there. (Windows 10 and Server 2022 report nothing below about 0.5 s at all.) Without a timer of its own: the heartbeat
/// says when.
fn ask(hub: Hub) {
    unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_HIGHEST) };
    let me = unsafe { GetCurrentThreadId() };
    let handles = [hub.s.quit.0, hub.s.ask.0];
    let mut timed: Option<(u32, Handle)> = None; // the thread of the window in front
    while unsafe { WaitForMultipleObjects(2, handles.as_ptr(), 0, INFINITE) } == 1 {
        let mut pid = 0;
        let w = unsafe { GetForegroundWindow() };
        let tid = unsafe { GetWindowThreadProcessId(w, &mut pid) };
        if tid == 0 || hub.resting() {
            continue;
        }
        if timed.as_ref().is_none_or(|t| t.0 != tid) {
            timed = open_thread(tid).map(|h| (tid, h));
        }
        let own = || timed.as_ref().and_then(|t| thread_cpu_ms(&t.1));
        let own_before = own();
        let from = qpc();
        let asking = |since| *hub.s.asking.lock().unwrap_or_else(|e| e.into_inner()) = (since, pid, tid);
        asking(from);
        let answered = loop {
            let mut answer = 0;
            if unsafe { SendMessageTimeoutW(w, WM_NULL, 0, 0, SMTO_NORMAL, 5_000, &mut answer) } != 0 {
                break true;
            }
            // Out of time: it still hangs. Anything else: the window is gone, or does not listen to us.
            if last_error() != ERROR_TIMEOUT || unsafe { WaitForSingleObject(hub.s.quit.0, 0) } == WAIT_OBJECT_0 {
                break false;
            }
        };
        let to = qpc();
        asking(0);
        if answered && qpc_ms(to - from, freq()) >= MIN_MS {
            let own_ms = own().zip(own_before).map_or(0, |(b, a)| b.saturating_sub(a));
            hub.push(Found { pid, tid, from, to, by: By::Ask, front: true, name: String::new(), raw: String::new(), asker: me, starting: false, again: false, own_ms });
            unsafe { SetEvent(hub.s.bell.0) }; // there may be no heartbeat any more
        }
    }
}
