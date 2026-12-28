//! A freeze lasts: now it is worth looking closer. For a few seconds Windows also records whose code every thread is in,
//! and which files are refused to the frozen one. Nobody is paused, nothing is read out of anybody's work.
//! What it costs and how it was checked: docs/ETL.md.
use crate::etw::{self, control, props};
use crate::setup::Folder;
use crate::sys::*;
use lagcam_core::model::{Kind, Off, PartOf, Pid, Refused, Tid, Trace};
use lagcam_etl::{strangers, swap_files_in, whose, Facts, Held, Inside, Loaded, Proof, Recording, Watch};
use std::collections::HashMap;
use std::ffi::c_void;
use std::io::{Read, Write};
use std::mem::{size_of, zeroed};
use std::os::windows::process::CommandExt;
use std::process::{Child, Command, Stdio};
use std::ptr::{null, null_mut};
use std::sync::{mpsc, Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};
use windows_sys::core::GUID;
use windows_sys::Win32::Foundation::{FILETIME, HANDLE, INVALID_HANDLE_VALUE};
use windows_sys::Win32::Security::{GetFileSecurityW, OWNER_SECURITY_INFORMATION};
use windows_sys::Win32::Storage::FileSystem::*;
use windows_sys::Win32::System::Diagnostics::Etw::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::ProcessStatus::{K32GetMappedFileNameW, K32GetProcessImageFileNameW};
use windows_sys::Win32::System::Threading::*;
use windows_sys::Win32::System::WindowsProgramming::DRIVE_FIXED;
use windows_sys::Win32::UI::Shell::CSIDL_WINDOWS;

/// Every stack costs 0.02 to 0.05 ms. With so many a second that would be felt, so we do not even begin. For four processors;
/// more of them share the cost.
const TOO_BUSY: u64 = 20_000;
/// So many stacks at most (0.4 KB each): the ring must still hold the beginning of the freeze.
const MOST: u64 = 20_000;
/// The same for a long freeze. At 1600 a second, as on a computer that nobody uses, that is 25 seconds.
const MOST_IF_LONG: u64 = 40_000;
/// After this time only the stacks that help. The samples of all processors alone are 4000 a second on four of them: with
/// them the limit was reached after 3 seconds of a freeze of 22, and its end was not seen.
const NARROW: Duration = Duration::from_secs(1);
/// After this time we look at the files only seldom, and may have more stacks. A folder on a computer that does not
/// answer keeps a program for 20 seconds in one single wait, and only the end of the wait tells what it was.
const LONG: Duration = Duration::from_secs(5);
/// So often we look again whether a computer on which too much is going on has become quiet.
const AGAIN: Duration = Duration::from_millis(500);
/// So often the stacks are switched on again after a burst.
const PAUSES: u32 = 10;
/// Whatever happens, after this time everything is off.
const LONGEST: Duration = Duration::from_secs(60);
/// The recording of opened files ends when it is this large.
const FILES_MB: u32 = 32;
/// How often we look whether it is getting too much, and at the refused files. The recording of these is read from the start
/// every time: with a large one more seldom, so that we are at work for a tenth of the time at most.
const STEP: Duration = Duration::from_millis(50);
const FILES_STEP: Duration = Duration::from_millis(50);
/// Its stack is written when a thread is back in its own code.
const SETTLE: Duration = Duration::from_millis(20);

const RECORDER: usize = 0;
const FILES: usize = 2;

/// One freeze we looked at.
struct Look {
    pid: Pid,
    tid: Tid,
    began: Instant,
    inside: Inside,
    exe: String,
    locked: Option<Proof>,
    /// What we did and when, for the log.
    note: String,
}

#[derive(Default)]
struct State {
    /// Threads of ours that are still at it.
    busy: u32,
    over: bool,
    /// The last few, newest at the end.
    looks: Vec<Look>,
    /// The files Windows swaps memory to, once we know them: they stay the same until the computer is switched off.
    swap: Vec<(u64, String)>,
}

struct Shared {
    /// Recorder, delays, files.
    names: [String; 3],
    one: String,
    state: Mutex<State>,
    bell: Condvar,
    guard: Mutex<Option<Child>>,
    /// Whoever uses the recording of files holds this.
    filing: Mutex<()>,
}

pub struct Closer(Arc<Shared>);

/// Says that a thread of ours is through, also after a panic.
struct Done(Arc<Shared>);

impl Drop for Done {
    fn drop(&mut self) {
        self.0.state().busy -= 1;
        self.0.bell.notify_all();
    }
}

impl Shared {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Waits for the end of the freeze. True = it is over or has lasted too long.
    fn rest(&self, began: Instant, step: Duration) -> bool {
        let left = LONGEST.saturating_sub(began.elapsed()).min(step);
        let (s, _) = self.bell.wait_timeout_while(self.state(), left, |s| !s.over).unwrap_or_else(|e| e.into_inner());
        s.over || began.elapsed() >= LONGEST
    }

    fn change(&self, f: impl FnOnce(&mut Look)) {
        if let Some(l) = self.state().looks.last_mut() {
            f(l);
        }
    }

    fn note(&self, began: Instant, what: &str) {
        self.change(|l| l.note += &format!("{what} {} ms; ", began.elapsed().as_millis()));
    }

    /// Makes sure that somebody cleans up after us, whatever happens to us.
    fn protect(&self) -> Result<(), String> {
        let mut g = self.guard.lock().unwrap_or_else(|e| e.into_inner());
        if g.as_mut().is_some_and(|c| matches!(c.try_wait(), Ok(None))) {
            return Ok(());
        }
        let mut c = Command::new(std::env::current_exe().map_err(|e| e.to_string())?);
        c.arg("guard").arg(&self.one).args(&self.names).creation_flags(CREATE_NO_WINDOW);
        *g = Some(c.stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().map_err(|e| e.to_string())?);
        Ok(())
    }
}

impl Closer {
    /// `names`: the sessions of the recorder, of the delays and of the files. `one`: the mutex that says there is only one of us.
    pub fn new(names: [String; 3], one: &str) -> Closer {
        etw::stop(&names[FILES]); // left over from a crash
        let shared = Arc::new(Shared { names, one: one.into(), state: Mutex::default(), bell: Condvar::new(), guard: Mutex::default(), filing: Mutex::default() });
        // Or the pages that come out of the swap file during the first freeze have no name. If it cannot be done now, the
        // first look asks again.
        let s = shared.clone();
        let _ = std::thread::Builder::new().stack_size(256 * 1024).spawn(move || swap_at_start(&s));
        Closer(shared)
    }

    /// This thread has not looked at its messages for a while. Returns at once.
    pub fn look(&self, pid: Pid, tid: Tid) {
        let mut s = self.0.state();
        if s.busy > 0 || pid == std::process::id() {
            return;
        }
        let began = Instant::now();
        s.over = false;
        s.looks.retain(|l| l.began.elapsed() < Duration::from_secs(120));
        if s.looks.len() > 2 {
            s.looks.remove(0);
        }
        s.looks.push(Look { pid, tid, began, inside: Inside::default(), exe: String::new(), locked: None, note: String::new() });
        for work in [stacks as fn(&Shared, Pid, Tid, Instant) -> Result<(), String>, files] {
            let shared = self.0.clone();
            s.busy += 1;
            let spawned = std::thread::Builder::new().stack_size(256 * 1024).spawn(move || {
                let done = Done(shared);
                // Very little work, but at once: with every processor busy it began half a second late.
                unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_HIGHEST) };
                if let Err(e) = work(&done.0, pid, tid, began) {
                    done.0.note(began, &e);
                }
            });
            if spawned.is_err() {
                s.busy -= 1;
            }
        }
    }

    /// It answers again, or is gone. Returns at once.
    pub fn over(&self) {
        self.0.state().over = true;
        self.0.bell.notify_all();
    }

    /// Writes what we saw beside the recording `etl`. Waits for the rest of it, but not longer than `most`.
    pub fn hand_over(&self, etl: &str, most: Duration) {
        let s = self.0.state();
        let (s, _) = self.0.bell.wait_timeout_while(s, most, |s| s.over && s.busy > 0).unwrap_or_else(|e| e.into_inner());
        let mut text: String = s.swap.iter().map(|f| format!("swap\t{}\t{}\n", f.0, f.1)).collect();
        for l in &s.looks {
            text += &format!("look\t{}\t{}\t{}\t{}\nnote\t{}\n", l.pid, l.tid, l.inside.at, l.exe, l.note.trim_end_matches("; "));
            l.inside.loaded.iter().for_each(|f| text += &format!("file\t{}\t{}\t{}\n", f.from, f.to, f.file));
            if let Some(p) = &l.locked {
                text += &format!("held\t{}\t{}\t{}\t{}\n", p.from, p.to, p.holder, p.file);
            }
        }
        drop(s);
        if !text.is_empty() {
            if let Err(e) = std::fs::write(beside(etl), text) {
                note!("no closer look: {e}");
            }
        }
    }
}

/// There is nothing to clean up.
fn goodbye(guard: Option<Child>) {
    let Some(mut g) = guard else { return };
    if let Some(mut pipe) = g.stdin.take() {
        let _ = pipe.write_all(GOODBYE);
    }
    for _ in 0..50 {
        if !matches!(g.try_wait(), Ok(None)) {
            return;
        }
        std::thread::sleep(STEP / 5);
    }
    let _ = g.kill();
}

impl Drop for Closer {
    fn drop(&mut self) {
        self.over();
        let s = self.0.state();
        drop(self.0.bell.wait_timeout_while(s, Duration::from_secs(2), |s| s.busy > 0));
        let guard = self.0.guard.lock().unwrap_or_else(|e| e.into_inner()).take();
        goodbye(guard);
    }
}

// ---- somebody who stays when we are gone

const GOODBYE: &[u8] = b"goodbye";

/// A second process of ours. It sleeps until the recording one says goodbye, or is gone without a word: then Windows would go
/// on recording for nobody, so it stops our sessions and removes our temporary files. Arguments: the mutex of the recording one, its sessions.
pub fn guard(args: &[String]) -> Result<Vec<String>, String> {
    let (one, names) = args.split_first().ok_or("guard: whom?")?;
    trim();
    let mut word = [0; 16];
    let n = std::io::stdin().read(&mut word).unwrap_or(0); // the pipe breaks when the other side is gone
    if n > 0 {
        return Ok(vec![]);
    }
    // A new one may start at any moment, with sessions of the same names. Only what is running now is ours to stop.
    let old: Vec<_> = names.iter().filter_map(|n| running(n)).collect();
    // Is a new one there already? It has cleaned up itself.
    for _ in 0..20 {
        let m = unsafe { OpenMutexW(SYNCHRONIZATION_SYNCHRONIZE, 0, wide(one).as_ptr()) };
        if m.is_null() {
            for (name, writer, session) in old {
                if running(name).is_some_and(|r| r.1 == writer) {
                    // By its number: another one with the same name that starts just now is not meant.
                    unsafe { ControlTraceW(session, null(), &mut props().p, EVENT_TRACE_CONTROL_STOP) };
                }
            }
            // What it had saved names the files of the user. A helper of it may still have one open for a moment.
            for wait in [0, 300, 600] {
                std::thread::sleep(Duration::from_millis(wait));
                crate::setup::sweep();
            }
            break;
        }
        drop(Handle(m));
        std::thread::sleep(STEP);
    }
    Ok(vec![])
}

/// A session, the thread of Windows that writes for it, and its number. The number is used again, the thread is a new one.
fn running(name: &str) -> Option<(&str, usize, CONTROLTRACE_HANDLE)> {
    let mut x = props();
    (control(name, &mut x, EVENT_TRACE_CONTROL_QUERY) == 0)
        .then(|| (name, x.p.LoggerThreadId as usize, CONTROLTRACE_HANDLE { Value: unsafe { x.p.Wnode.Anonymous1.HistoricalContext } }))
}

// ---- whose code

/// CLASSIC_EVENT_ID of "a thread comes to a processor" and "the clock asks who is running".
const SWITCH: CLASSIC_EVENT_ID = CLASSIC_EVENT_ID { EventGuid: GUID::from_u128(0x3d6fa8d1_fe05_11d0_9dda_00c04fd7ba7c), Type: 36, Reserved: [0; 7] };
const SAMPLE: CLASSIC_EVENT_ID = CLASSIC_EVENT_ID { EventGuid: GUID::from_u128(0xce1dbfb4_137e_4da6_87b0_3f59aa102cbc), Type: 46, Reserved: [0; 7] };

/// Stacks are recorded while this lives. With them, what the recorder recorded before.
struct On(CONTROLTRACE_HANDLE, Option<[u32; 8]>);

impl On {
    fn new(session: &str) -> Result<On, String> {
        let mut on = On(running(session).ok_or("the recording is not running")?.2, None);
        let rc = on.stacks_with(&[SWITCH, SAMPLE]);
        if rc != 0 {
            return Err(why(rc));
        }
        // Without samples we still know what a thread waits in.
        let mut mask = [0; 8];
        let size = size_of_val(&mask) as u32;
        let rc = unsafe { TraceQueryInformation(on.0, TraceSystemTraceEnableFlagsInfo, mask.as_mut_ptr() as *mut c_void, size, null_mut()) };
        if rc == 0 && privilege("SeSystemProfilePrivilege") {
            on.1 = Some(mask);
            mask[0] |= EVENT_TRACE_FLAG_PROFILE;
            on.record(&mask);
        }
        Ok(on)
    }

    /// Only what is wanted comes with a stack from now on, and the rest is as it was before.
    fn only(&self, what: Want) {
        let (switch, sample) = ([SWITCH], [SAMPLE]);
        self.stacks_with(if what == Want::Waits { &switch } else { &sample });
        if let (Want::Waits, Some(m)) = (what, &self.1) {
            self.record(m);
        } else if let Some(m) = &self.1 {
            let mut m = *m;
            m[0] |= EVENT_TRACE_FLAG_PROFILE;
            self.record(&m);
        }
    }

    /// Which events come with a stack.
    fn stacks_with(&self, events: &[CLASSIC_EVENT_ID]) -> u32 {
        unsafe { TraceSetInformation(self.0, TraceStackTracingInfo, events.as_ptr() as *const c_void, size_of_val(events) as u32) }
    }

    fn record(&self, mask: &[u32; 8]) -> u32 {
        unsafe { TraceSetInformation(self.0, TraceSystemTraceEnableFlagsInfo, mask.as_ptr() as *const c_void, size_of_val(mask) as u32) }
    }
}

impl Drop for On {
    fn drop(&mut self) {
        // As it was before: Windows sets a second mark for the samples, which would stay if only ours went.
        let rc = (self.stacks_with(&[]), self.1.as_ref().map_or(0, |m| self.record(m)));
        if rc != (0, 0) {
            note!("the stacks could not be switched off: {}, {}", why(rc.0), why(rc.1));
        }
    }
}

#[link(name = "ntdll")]
extern "system" {
    fn NtQuerySystemInformation(class: i32, buffer: *mut c_void, size: u32, needed: *mut u32) -> i32;
    fn NtQueryInformationFile(file: HANDLE, status: *mut [usize; 2], to: *mut c_void, size: u32, class: i32) -> i32;
}

/// Windows cannot write the stacks of a single thread only. But one that waits needs none of the samples, and one that computes
/// none of the switches: on a busy computer we leave out what does not help.
#[derive(Clone, Copy, PartialEq)]
enum Want {
    Both,
    Waits,
    Computing,
}

/// What makes Windows write stacks: thread switches of the whole computer, and a thousand samples a second for every
/// processor at work.
#[derive(Clone, Copy)]
pub struct Load {
    at: Instant,
    pub switches: u32,
    busy_ms: u64,
    /// So long has the frozen thread computed, in steps of 16 ms.
    thread_ms: Option<u64>,
}

impl Load {
    pub fn now(thread: &Option<Handle>) -> Load {
        // SYSTEM_PERFORMANCE_INFORMATION: the switches so far at 296
        let mut b = [0u32; 256];
        let (mut idle, mut kernel, mut user): (FILETIME, FILETIME, FILETIME) = unsafe { zeroed() };
        unsafe {
            NtQuerySystemInformation(2, b.as_mut_ptr() as *mut c_void, size_of_val(&b) as u32, null_mut());
            GetSystemTimes(&mut idle, &mut kernel, &mut user);
        }
        let ms = |f: FILETIME| ((f.dwHighDateTime as u64) << 32 | f.dwLowDateTime as u64) / 10_000;
        Load { at: Instant::now(), switches: b[74], busy_ms: (ms(kernel) + ms(user)).saturating_sub(ms(idle)), thread_ms: thread.as_ref().and_then(thread_cpu_ms) }
    }

    /// Stacks since then.
    fn since(&self, then: &Load, want: Want) -> u64 {
        let (switches, samples) = (self.switches.wrapping_sub(then.switches) as u64, self.busy_ms.saturating_sub(then.busy_ms));
        match want {
            Want::Both => switches + samples,
            Want::Waits => switches,
            Want::Computing => samples,
        }
    }

    fn too_much(&self, then: &Load, want: Want) -> bool {
        let limit = TOO_BUSY * std::thread::available_parallelism().map_or(4, |n| n.get() as u64).max(4) / 4;
        self.since(then, want) * 1000 / (self.at - then.at).as_millis().max(1) as u64 > limit
    }

    /// What helps with this thread: did it compute most of the time?
    fn needed(&self, then: &Load) -> Want {
        match self.thread_ms.zip(then.thread_ms) {
            Some((now, before)) if 2 * now.saturating_sub(before) > (self.at - then.at).as_millis() as u64 => Want::Computing,
            _ => Want::Waits,
        }
    }
}

/// One of our own programs, whatever its file is called.
fn is_ours(p: &Handle) -> bool {
    let me = std::env::current_exe().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    process_path(p).is_none_or(|p| p.to_lowercase() == me)
}

/// Waits until no more is going on than we may record of this thread. Nothing if the freeze ends before.
fn calm(s: &Shared, began: Instant, thread: &Option<Handle>) -> Option<(Load, Want)> {
    let mut before = Load::now(thread);
    while !s.rest(began, AGAIN) {
        let now = Load::now(thread);
        let needed = now.needed(&before);
        if !now.too_much(&before, needed) {
            return Some((now, needed));
        }
        before = now;
    }
    None
}

fn stacks(s: &Shared, pid: Pid, tid: Tid, began: Instant) -> Result<(), String> {
    let Some(p) = open_process(pid, PROCESS_QUERY_INFORMATION | PROCESS_VM_READ).filter(|p| !is_ours(p)) else { return Ok(()) };
    let thread = open_thread(tid);
    let begin = Load::now(&thread);
    let mut now = begin;
    let mut want = Want::Both;
    s.protect()?;
    // A burst passes, often only after a second: starting a program makes one. Whoever gives up at once sees nothing of a
    // freeze of 20 seconds. As long as it is too much we only look twice a second whether it still is.
    for i in 1.. {
        let over = s.rest(began, if i <= 10 { SETTLE } else { AGAIN });
        if over {
            return Err("too much is going on".into());
        }
        let before = std::mem::replace(&mut now, Load::now(&thread));
        if !now.too_much(&before, want) {
            break;
        }
        let since = if i <= 10 { begin } else { before };
        if i >= 4 && !now.too_much(&since, now.needed(&since)) {
            want = now.needed(&since);
            break;
        }
        if i == 10 {
            s.note(began, "too much is going on, waiting");
        }
    }
    s.note(began, "quiet enough");
    let on = On::new(&s.names[RECORDER])?;
    if want != Want::Both {
        on.only(want);
    }
    s.note(began, ["stacks on", "stacks on, only of waits", "stacks on, only of computing"][want as usize]);
    let first = loaded(&p);
    s.note(began, &format!("{} files in memory", first.len()));
    s.change(|l| {
        l.inside = Inside { pid, tid, at: qpc(), loaded: first, calls: vec![] };
        l.exe = file_of(&p);
    });
    let mut seen = vec![now];
    let (mut last, mut written, mut changes, mut pauses) = (now, 0, 0, 0);
    let mut on = Some(on);
    while !s.rest(began, STEP) {
        now = Load::now(&thread);
        written += now.since(&last, want);
        last = now;
        // Measured over a quarter of a second.
        if let Some(before) = seen.len().checked_sub(5).map(|i| seen[i]) {
            let needed = now.needed(&before);
            let too_much = now.too_much(&before, want);
            if (too_much || want != Want::Both || began.elapsed() > NARROW) && needed != want && changes < 3 && !now.too_much(&before, needed) {
                (want, changes, seen) = (needed, changes + 1, vec![]);
                if let Some(on) = &mut on {
                    on.only(want);
                }
                s.note(began, if want == Want::Waits { "only of waits" } else { "only of computing" });
            } else if too_much {
                on = None;
                s.note(began, "too much is going on, stacks off");
                pauses += 1;
                let Some((load, needed)) = (if pauses <= PAUSES { calm(s, began, &thread) } else { None }) else { break };
                let again = On::new(&s.names[RECORDER])?;
                again.only(needed);
                on = Some(again);
                s.note(began, "stacks on again");
                (now, last, want, seen) = (load, load, needed, vec![]);
            }
        }
        if written > if began.elapsed() > LONG { MOST_IF_LONG } else { MOST } {
            s.note(began, "enough");
            break;
        }
        seen.push(now);
    }
    std::thread::sleep(SETTLE);
    s.note(began, &format!("about {written} stacks"));
    drop(on);
    s.note(began, "stacks off");
    let more = loaded(&p); // it may have loaded something meanwhile
    s.change(|l| {
        l.inside.loaded.extend(more);
        l.inside.loaded.sort();
        l.inside.loaded.dedup();
    });
    Ok(())
}

#[repr(C)]
#[derive(Clone, Copy)]
struct Region {
    base: usize,
    allocation: usize,
    first_protection: [u32; 2],
    size: usize,
    state: u32,
    protection: u32,
    kind: u32,
}
const MEM_IMAGE: u32 = 0x100_0000;

#[link(name = "kernel32")]
extern "system" {
    fn VirtualQueryEx(process: HANDLE, at: usize, to: *mut Region, size: usize) -> usize;
}

/// Every program file in the memory of a process. Windows keeps the list, nothing is read from the process.
fn loaded(p: &Handle) -> Vec<Loaded> {
    let mut all: Vec<Loaded> = vec![];
    let (mut at, mut r): (usize, Region) = (0, unsafe { zeroed() });
    while unsafe { VirtualQueryEx(p.0, at, &mut r, size_of::<Region>()) } != 0 {
        let end = r.base.saturating_add(r.size);
        if r.kind == MEM_IMAGE {
            match all.last_mut() {
                Some(l) if l.from == r.allocation as u64 => l.to = end as u64,
                _ => all.push(Loaded { from: r.allocation as u64, to: end as u64, file: String::new() }),
            }
        }
        if end <= at {
            break;
        }
        at = end;
    }
    let letters = letters();
    for l in &mut all {
        let mut name = [0u16; 1024];
        let n = unsafe { K32GetMappedFileNameW(p.0, l.from as *const c_void, name.as_mut_ptr(), 1024) };
        l.file = with_letter(&String::from_utf16_lossy(&name[..n as usize]), &letters);
    }
    all.retain(|l| !l.file.is_empty());
    all
}

fn file_of(p: &Handle) -> String {
    let mut name = [0u16; 1024];
    let n = unsafe { K32GetProcessImageFileNameW(p.0, name.as_mut_ptr(), 1024) };
    with_letter(&String::from_utf16_lossy(&name[..n as usize]), &letters())
}

/// `\Device\HarddiskVolume3` and `C:` of every drive.
fn letters() -> Vec<(String, String)> {
    let device = |drive: &String| {
        let mut to = [0u16; 512];
        let n = unsafe { QueryDosDeviceW(wide(drive).as_ptr(), to.as_mut_ptr(), 512) } as usize;
        String::from_utf16_lossy(to[..n].split(|c| *c == 0).next().unwrap_or(&[]))
    };
    (b'A'..=b'Z').map(|c| format!("{}:", c as char)).map(|d| (device(&d), d)).filter(|x| x.0.starts_with("\\Device\\Harddisk")).collect()
}

/// As people write it, if the disk has a letter.
fn with_letter(path: &str, letters: &[(String, String)]) -> String {
    let found = letters.iter().find_map(|(device, drive)| Some(format!("{drive}{}", path.strip_prefix(device.as_str()).filter(|r| r.starts_with('\\'))?)));
    found.unwrap_or_else(|| path.into())
}

// ---- which file, and who has it

/// Another recording, only of files that are opened. Switching that on in our recorder would stop the whole computer for a
/// moment (up to 0.2 s).
struct Opens<'a>(&'a str);

const OPENED: u32 = EVENT_TRACE_FLAG_FILE_IO | EVENT_TRACE_FLAG_FILE_IO_INIT;
/// Also which file has which key. Windows 11 tells all of them at the end (0.05 s more), servers each one when it is used
/// for the first time; when memory is short, that is the swap file.
const NAMES: u32 = EVENT_TRACE_FLAG_DISK_IO | EVENT_TRACE_FLAG_DISK_FILE_IO;

impl<'a> Opens<'a> {
    fn start(name: &'a str, file: &str, flags: u32) -> Result<Opens<'a>, String> {
        let mut x = props();
        x.p.LogFileMode = EVENT_TRACE_FILE_MODE_SEQUENTIAL | EVENT_TRACE_SYSTEM_LOGGER_MODE | EVENT_TRACE_STOP_ON_HYBRID_SHUTDOWN;
        x.p.EnableFlags = flags;
        (x.p.BufferSize, x.p.MinimumBuffers, x.p.MaximumBuffers, x.p.MaximumFileSize) = (64, 16, 64, FILES_MB);
        x.p.LogFileNameOffset = std::mem::offset_of!(etw::Props, file) as u32;
        x.file.iter_mut().zip(wide(file)).for_each(|(to, c)| *to = c);
        match unsafe { StartTraceW(&mut zeroed(), wide(name).as_ptr(), &mut x.p) } {
            0 => Ok(Opens(name)),
            rc => Err(why(rc)),
        }
    }
}

impl Drop for Opens<'_> {
    fn drop(&mut self) {
        etw::stop(self.0);
    }
}

/// Asks which files Windows swaps memory to, before anything has frozen.
fn swap_at_start(s: &Shared) {
    let _mine = s.filing.lock().unwrap_or_else(|e| e.into_inner());
    let Ok(folder) = s.protect().and_then(|_| Folder::new()) else { return };
    let file = folder.file("names.etl");
    let Ok(opens) = Opens::start(&s.names[FILES], &file, NAMES) else { return };
    drop(opens);
    let swap = std::fs::File::open(&file).and_then(|mut f| swap_files_in(&mut f)).unwrap_or_default();
    drop(folder);
    // Until the first freeze nobody needs the second process.
    let mut state = s.state();
    state.swap = swap;
    let guard = if state.busy == 0 { s.guard.lock().unwrap_or_else(|e| e.into_inner()).take() } else { None };
    drop(state);
    goodbye(guard);
}

fn files(s: &Shared, pid: Pid, tid: Tid, began: Instant) -> Result<(), String> {
    if open_process(pid, PROCESS_QUERY_LIMITED_INFORMATION).is_none_or(|p| is_ours(&p)) {
        return Ok(());
    }
    s.protect()?;
    let folder = Folder::new()?;
    let file = folder.file("files.etl");
    if free_bytes(&file).is_some_and(|b| b < 4 * ((FILES_MB as u64) << 20)) {
        return Err("the system disk is nearly full".into());
    }
    let _mine = s.filing.lock().unwrap_or_else(|e| e.into_inner());
    let named = !s.state().swap.is_empty();
    let opens = Opens::start(&s.names[FILES], &file, if named { OPENED } else { OPENED | NAMES })?;
    s.note(began, if named { "files on, swap files known" } else { "files on" });
    let letters = letters();
    let mut held = Held::default();
    // The recording grows to many MB; in this program, which always runs, only a small piece of it is in memory at a time.
    let mut watch = Watch::new(tid);
    let mut step = FILES_STEP;
    loop {
        let last = s.rest(began, step);
        let start = Instant::now();
        control(&s.names[FILES], &mut props(), EVENT_TRACE_CONTROL_FLUSH);
        let _ = std::fs::File::open(&file).and_then(|mut f| watch.more(&mut f));
        let seen = &watch.seen;
        held.look(seen);
        s.change(|l| l.locked = held.proof().map(|p| Proof { file: with_letter(&p.file, &letters), ..p.clone() }));
        if last {
            break;
        }
        if let Some(f) = held.question(seen) {
            held.answer(f, &holders(&with_letter(f, &letters)), qpc());
        }
        // Once we know who it is, we only watch how long it goes on.
        let least = if held.proof().is_some() { FILES_STEP * 2 } else { FILES_STEP };
        step = (start.elapsed() * 9).clamp(least, FILES_STEP * 20);
        if began.elapsed() > LONG {
            step = (step * 5).max(FILES_STEP * 20);
        }
    }
    drop(opens); // or the folder cannot go
    s.note(began, &format!("files off, {} KB", std::fs::metadata(&file).map_or(0, |m| m.len()) >> 10));
    if !named {
        let swap = std::fs::File::open(&file).and_then(|mut f| swap_files_in(&mut f)).unwrap_or_default();
        s.note(began, &format!("{} swap files known", swap.len()));
        s.state().swap = swap;
    }
    drop(folder);
    Ok(())
}

/// Who has this file open?
fn holders(path: &str) -> Vec<Pid> {
    let all = users(path).unwrap_or_default();
    // Windows itself and we are no answer.
    if all.iter().any(|p| *p <= 4 || *p == std::process::id()) { vec![] } else { all }
}

/// Which programs have this file open, or its code in their memory? Opening it only to ask is never refused and stands in
/// nobody's way.
fn users(path: &str) -> Option<Vec<Pid>> {
    if drive(path) != DRIVE_FIXED {
        return None; // nothing is ever asked on a drive that may not answer
    }
    let mut ids = vec![0usize; 4096];
    unsafe {
        let share = FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE;
        let h = CreateFileW(wide(path).as_ptr(), FILE_READ_ATTRIBUTES, share, null(), OPEN_EXISTING, FILE_FLAG_BACKUP_SEMANTICS, null_mut());
        if h == INVALID_HANDLE_VALUE {
            return None;
        }
        let h = Handle(h);
        // FileProcessIdsUsingFileInformation: how many, then who
        if NtQueryInformationFile(h.0, &mut [0; 2], ids.as_mut_ptr() as *mut c_void, size_of_val(&ids[..]) as u32, 47) < 0 {
            return None;
        }
    }
    Some(ids[1..].iter().take(ids[0] as u32 as usize).map(|p| *p as u32).collect())
}

// ---- in the helper: what was seen, with the recording

fn beside(etl: &str) -> String {
    format!("{}\\closer.txt", etl.rsplit_once('\\').map_or(".", |p| p.0))
}

/// The files Windows swaps memory to, by their key, if a closer look has learned them: for `Known::files`, before the recording
/// `etl` is read. Only then can a page out of them be told from others.
pub fn swapped_to(etl: &str) -> Vec<(u64, String)> {
    let text = std::fs::read_to_string(beside(etl)).unwrap_or_default();
    let lines = text.lines().filter_map(|l| l.strip_prefix("swap\t")?.split_once('\t'));
    lines.filter_map(|(key, name)| Some((key.parse().ok()?, name.to_string()))).collect()
}

/// Puts what a closer look has seen into the recording `r`, read from `bytes`. Does nothing if there was none.
/// Says for the log what was done, and how long it took.
pub fn fill(r: &mut Recording, bytes: &[u8], etl: &str) -> String {
    let began = Instant::now();
    let text = std::fs::read_to_string(beside(etl)).unwrap_or_default();
    if !text.contains("look\t") {
        return String::new();
    }
    let mut notes = String::new();
    let mut programs: Vec<(Inside, &str)> = vec![];
    for look in text.split("look\t").skip(1) {
        let mut lines = look.lines().map(|l| l.splitn(5, '\t').collect::<Vec<_>>());
        let num = |s: &str| s.parse::<u64>().unwrap_or(0);
        let Some([pid, tid, at, exe]) = lines.next().and_then(|l| <[&str; 4]>::try_from(l).ok()) else { continue };
        let (pid, tid) = (num(pid) as Pid, num(tid) as Tid);
        // Several looks at the same program are one.
        let i = programs.iter().position(|p| p.0.pid == pid && p.1 == exe).unwrap_or_else(|| {
            programs.push((Inside { pid, tid, at: num(at), ..Default::default() }, exe));
            programs.len() - 1
        });
        for l in lines {
            match l[..] {
                ["note", text] => notes += &format!("{pid}: {text}. "),
                ["file", from, to, file] => programs[i].0.loaded.push(Loaded { from: num(from), to: num(to), file: file.into() }),
                ["held", from, to, holder, file] => {
                    let (from, to) = (r.ns(num(from)), r.ns(num(to)));
                    r.trace.strings.push(file.into());
                    let refused = Refused { tid: r.thread_at(tid, to), from, to, file: r.trace.strings.len() as u32 - 1, holder: r.process_at(num(holder) as Pid, to) };
                    notes += &format!("a file was held by {holder} for {} ms. ", to.saturating_sub(from) / 1_000_000);
                    r.trace.refused.push(refused);
                }
                _ => {}
            }
        }
    }
    let windows = crate::setup::folder(CSIDL_WINDOWS);
    let (mut left, mut unknown) = (ASKING, 0);
    for (mut inside, exe) in programs.into_iter().filter(|p| !p.0.loaded.is_empty()) {
        inside.calls = calls(&inside.loaded);
        let files = asker(inside.clone(), exe.into(), windows.clone());
        let mut said = String::new();
        let part_of = &mut |f: &str| {
            let mut needed = false;
            let known = whose(f, exe, &windows, &mut |_| {
                needed = true;
                None
            });
            if !needed {
                return known; // the paths say enough
            }
            let answer = files.ask(f, &mut left);
            unknown += answer.is_none() as u32;
            let (part_of, note) = answer?;
            said += &note;
            part_of
        };
        let n = r.add_stacks(bytes, &inside, part_of).unwrap_or(0);
        notes += &format!("{n} stacks of {}. {said}{}", inside.pid, last_wait(&r.trace, r.thread_at(inside.tid, u64::MAX)));
    }
    notes + &format!("fill {} ms, asking {} ms, {unknown} files not known. ", began.elapsed().as_millis(), (ASKING - left).as_millis())
}

/// So long may all questions about files take together. On a full disk each one waits in the queue: 105 seconds were
/// measured. Whose file it is stays unknown then, and nobody is blamed because of it.
const ASKING: Duration = Duration::from_millis(700);
/// Whose file it is, and what the log should know.
type Answer = (Option<PartOf>, String);

/// Somebody who answers questions about files on a thread of its own: nobody can end a question to a disk, but we can stop
/// waiting for it.
struct Asker<T> {
    questions: mpsc::Sender<String>,
    answers: mpsc::Receiver<T>,
}

impl<T: Send + 'static> Asker<T> {
    fn new(work: impl FnOnce(mpsc::Receiver<String>, mpsc::Sender<T>) + Send + 'static) -> Asker<T> {
        let ((questions, q), (a, answers)) = (mpsc::channel(), mpsc::channel());
        std::thread::spawn(move || work(q, a));
        Asker { questions, answers }
    }

    /// Nothing if the answer does not come in the time that is `left`. Then nothing is left, and nobody is asked again: the
    /// late answer would be taken for that of the next file.
    fn ask(&self, file: &str, left: &mut Duration) -> Option<T> {
        let began = Instant::now();
        let answer = (!left.is_zero() && self.questions.send(file.into()).is_ok()).then(|| self.answers.recv_timeout(*left).ok()).flatten();
        *left = if answer.is_some() { left.saturating_sub(began.elapsed()) } else { Duration::ZERO };
        answer
    }
}

/// Answers whose file it is.
fn asker(inside: Inside, exe: String, windows: String) -> Asker<Answer> {
    Asker::new(move |questions, answers| {
        let mut others = Others::new(&inside, &exe, &windows);
        for f in questions {
            let part_of = match whose(&f, &exe, &windows, &mut facts) {
                Some(PartOf::Others) if others.may_pass_on(&f) => Some(PartOf::Everywhere),
                p => p,
            };
            if answers.send((part_of, std::mem::take(&mut others.notes))).is_err() {
                break; // nobody waits any more
            }
        }
    })
}

/// What kind of disk a file is on; 0 without a letter. The disk itself is not touched.
fn drive(file: &str) -> u32 {
    let root = file.get(..3).filter(|r| r.ends_with(":\\"));
    root.map_or(0, |r| unsafe { GetDriveTypeW(wide(r).as_ptr()) })
}

/// The last long wait of this thread and whose code it was in, for the log.
fn last_wait(t: &Trace, tid: Tid) -> String {
    let (mut off, mut last) = (None, (0, 0));
    for e in &t.events {
        match e.kind {
            Kind::Switch { prev, off: Off::Wait(_), .. } if prev == tid => off = Some(e.t),
            Kind::Switch { next, .. } if next == tid => {
                last = off.take().map(|o| (e.t.saturating_sub(o), e.t)).filter(|w| w.0 >= 200_000_000).unwrap_or(last);
            }
            _ => {}
        }
    }
    let name = |s: u32| t.strings.get(s as usize).map_or("?", |f| f.rsplit('\\').next().unwrap_or(f));
    let stack = t.stacks.iter().find(|s| s.tid == tid && s.t == last.1).map_or("no stack".into(), |s| {
        let files: Vec<_> = s.modules.iter().take(12).map(|m| format!("{} {:?}", name(m.file), m.part_of)).collect();
        format!("{} from {}{}", name(s.call), files.join(", "), if s.complete { "" } else { ", then unknown" })
    });
    if last.0 == 0 { String::new() } else { format!("last long wait {} ms: {stack}. ", last.0 / 1_000_000) }
}

/// The files of others in the frozen program. Protection software, sandboxes and overlays put a DLL into programs that only
/// passes calls on; whatever the program waits for then looks like the DLL's own waiting. Such a one must never be blamed.
struct Others<'a> {
    inside: &'a Inside,
    exe: &'a str,
    windows: &'a str,
    /// Nothing if it is closed, or if we may not look.
    p: Option<Handle>,
    until: Instant,
    /// Somebody has changed Windows' code inside the program.
    changed: Option<Option<String>>,
    strange: HashMap<Pid, bool>,
    notes: String,
}

/// So long may all these questions take together. After that everybody may only pass calls on.
const QUESTIONS: Duration = Duration::from_millis(150);

impl<'a> Others<'a> {
    fn new(inside: &'a Inside, exe: &'a str, windows: &'a str) -> Others<'a> {
        let p = open_process(inside.pid, PROCESS_QUERY_INFORMATION | PROCESS_VM_READ);
        let p = p.filter(|p| process_path(p).is_some_and(|x| x.eq_ignore_ascii_case(exe)));
        Others { inside, exe, windows, p, until: Instant::now() + QUESTIONS, changed: None, strange: HashMap::new(), notes: String::new() }
    }

    /// Everything speaks for it, or nobody could look. The reason goes to the log.
    fn may_pass_on(&mut self, file: &str) -> bool {
        let began = Instant::now();
        let why = self.why(file);
        let name = file.rsplit('\\').next().unwrap_or("");
        self.notes += &format!("{name}: {} ({} ms). ", why.as_deref().unwrap_or("only here"), began.elapsed().as_millis());
        why.is_some()
    }

    fn why(&mut self, file: &str) -> Option<String> {
        let Some(p) = &self.p else { return Some("the program is closed".into()) };
        if Instant::now() >= self.until {
            return Some("no time to look".into());
        }
        if let Some(who) = self.changed.get_or_insert_with(|| changed(p, self.inside, self.windows)) {
            return Some(format!("somebody has changed {who}"));
        }
        if let Some(who) = calls_into(p, self.inside, file) {
            return Some(format!("stands in front of what {who} calls"));
        }
        // It must know that the frozen program has it, or it does not know enough.
        let Some(all) = users(file).filter(|all| all.contains(&self.inside.pid)) else { return Some("nobody knows who has it".into()) };
        for pid in all.into_iter().filter(|p| *p != self.inside.pid) {
            if Instant::now() >= self.until {
                return Some("no time to look".into());
            }
            let (exe, windows) = (self.exe, self.windows);
            let path = open_process(pid, PROCESS_QUERY_LIMITED_INFORMATION).and_then(|p| process_path(&p));
            let strange = *self.strange.entry(pid).or_insert_with(|| path.as_ref().is_none_or(|x| strangers(exe, x, windows, &mut facts)));
            if strange {
                return Some(format!("also in {}", path.as_ref().map_or("?", |x| x.rsplit('\\').next().unwrap_or(""))));
            }
        }
        None
    }
}

/// The first file in Windows' folder whose code is not as on the disk in this program: Windows then gives the program pages
/// of its own. Nothing is read from the program.
fn changed(p: &Handle, inside: &Inside, windows: &str) -> Option<String> {
    #[repr(C)]
    #[derive(Clone, Copy)]
    struct Page {
        at: usize,
        state: usize,
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn K32QueryWorkingSetEx(process: HANDLE, pages: *mut Page, size: u32) -> i32;
    }
    const RUNS: u32 = 0xf0; // PAGE_EXECUTE and its variants
    let folders = ["system32", "syswow64"].map(|f| format!("{windows}\\{f}").to_lowercase());
    for l in &inside.loaded {
        let Some((folder, name)) = l.file.rsplit_once('\\') else { continue };
        if !folders.contains(&folder.to_lowercase()) {
            continue;
        }
        let mut pages = vec![];
        let (mut at, mut r): (usize, Region) = (l.from as usize, unsafe { zeroed() });
        while at < l.to as usize && unsafe { VirtualQueryEx(p.0, at, &mut r, size_of::<Region>()) } != 0 {
            let end = r.base.saturating_add(r.size).min(l.to as usize);
            if r.kind == MEM_IMAGE && r.protection & RUNS != 0 {
                pages.extend((at..end).step_by(4096).map(|at| Page { at, state: 0 }));
            }
            if end <= at {
                break;
            }
            at = end;
        }
        for some in pages.chunks_mut(4096) {
            if unsafe { K32QueryWorkingSetEx(p.0, some.as_mut_ptr(), size_of_val(some) as u32) } == 0 {
                return Some("we do not know what".into());
            }
            // Bit 0: it is in memory. Bit 15: it is the same for all programs.
            if some.iter().any(|p| p.state & 1 == 1 && p.state >> 15 & 1 == 0) {
                return Some(name.into());
            }
        }
    }
    None
}

/// A program file calls others through a table of addresses. Does one of these lead into `file`, and in whose table?
fn calls_into(p: &Handle, inside: &Inside, file: &str) -> Option<String> {
    #[link(name = "kernel32")]
    extern "system" {
        fn ReadProcessMemory(process: HANDLE, from: usize, to: *mut c_void, len: usize, got: *mut usize) -> i32;
    }
    let read = |at: u64, len: usize| {
        let mut b = vec![0u8; len];
        (unsafe { ReadProcessMemory(p.0, at as usize, b.as_mut_ptr() as *mut c_void, len, null_mut()) } != 0).then_some(b)
    };
    let to: Vec<_> = inside.loaded.iter().filter(|l| l.file == file).collect();
    let folder = |f: &str| f.rsplit_once('\\').map_or(String::new(), |f| f.0.to_lowercase());
    // An add-on may consist of several files beside each other.
    for l in inside.loaded.iter().filter(|l| folder(&l.file) != folder(file)) {
        let Some(head) = read(l.from, 4096) else { continue };
        let u = |at: usize| head.get(at..at + 4).map_or(0, |b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize);
        let new = u(0x3c) + 24;
        let (size, tables) = if u(new) as u16 == 0x20b { (8, new + 112) } else { (4, new + 96) };
        let (table, len) = (u(tables + 12 * 8), u(tables + 12 * 8 + 4).min(1 << 17));
        if table == 0 || len == 0 || table + len > (l.to - l.from) as usize {
            continue;
        }
        let Some(all) = read(l.from + table as u64, len) else { continue };
        let leads = |a: &[u8]| {
            let mut b = [0; 8];
            b[..size].copy_from_slice(a);
            let a = u64::from_le_bytes(b);
            to.iter().any(|t| t.from <= a && a < t.to)
        };
        if all.chunks_exact(size).any(leads) {
            return Some(l.file.rsplit('\\').next().unwrap_or("").into());
        }
    }
    None
}

/// Where the ways into Windows' core begin. The two files lie at the same place in every program.
fn calls(loaded: &[Loaded]) -> Vec<(u64, String)> {
    let mut all = vec![];
    for name in ["ntdll.dll", "win32u.dll"] {
        let base = unsafe { GetModuleHandleW(wide(name).as_ptr()) } as usize;
        let same = loaded.iter().any(|l| l.from == base as u64 && l.file.to_lowercase().ends_with(&format!("\\system32\\{name}")));
        if base == 0 || !same {
            continue;
        }
        unsafe {
            let u = |at: usize| ((base + at) as *const u32).read_unaligned() as usize;
            let table = u(u(0x3c) + 24 + 112);
            for i in 0..u(table + 24) {
                let name = std::ffi::CStr::from_ptr((base + u(u(table + 32) + 4 * i)) as *const _).to_string_lossy().into_owned();
                let n = ((base + u(table + 36) + 2 * i) as *const u16).read_unaligned() as usize;
                // Two names for the same: "Zw..." is the one the core uses.
                if !name.starts_with("Zw") {
                    all.push(((base + u(u(table + 28) + 4 * n)) as u64, name));
                }
            }
        }
    }
    all
}

/// Files of Windows belong to its installer; a file that somebody else put beside them does not. Nothing if we cannot look.
fn facts(file: &str) -> Option<Facts> {
    if drive(file) != DRIVE_FIXED {
        return None; // the computer behind it may not answer
    }
    let mut b = [0u8; 512];
    let ok = unsafe { GetFileSecurityW(wide(file).as_ptr(), OWNER_SECURITY_INFORMATION, b.as_mut_ptr() as *mut c_void, 512, &mut 0) } != 0;
    let at = u32::from_le_bytes([b[4], b[5], b[6], b[7]]) as usize;
    // S-1-5-80-956008885-...: the service "TrustedInstaller"
    let sid = [&[1u8, 6, 0, 0, 0, 0, 0, 5][..], &80u32.to_le_bytes(), &956_008_885u32.to_le_bytes()].concat();
    ok.then(|| Facts { by_windows: b.get(at..at + 16) == Some(&sid[..]), company: company(file).unwrap_or_default() })
}

fn company(file: &str) -> Option<String> {
    let name = wide(file);
    unsafe {
        let size = GetFileVersionInfoSizeW(name.as_ptr(), &mut 0);
        let mut b = vec![0u8; size as usize];
        if size == 0 || GetFileVersionInfoW(name.as_ptr(), 0, size, b.as_mut_ptr() as *mut c_void) == 0 {
            return None;
        }
        let ask = |what: &str| {
            let (mut at, mut n) = (null_mut(), 0u32);
            (VerQueryValueW(b.as_ptr() as *const c_void, wide(what).as_ptr(), &mut at, &mut n) != 0 && n > 0).then_some((at as *const u16, n as usize))
        };
        // language and code page, then the text for these
        let (l, _) = ask("\\VarFileInfo\\Translation").filter(|x| x.1 >= 4)?;
        let (text, n) = ask(&format!("\\StringFileInfo\\{:04x}{:04x}\\CompanyName", l.read_unaligned(), l.add(1).read_unaligned()))?;
        Some(String::from_utf16_lossy(std::slice::from_raw_parts(text, n)).trim_end_matches('\0').to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_disk_that_does_not_answer_is_left_alone() {
        let files = Asker::new(|questions, answers| {
            for f in questions {
                std::thread::sleep(Duration::from_millis(if f == "slow" { 400 } else { 0 }));
                let _ = answers.send(f);
            }
        });
        let (mut left, began) = (Duration::from_millis(200), Instant::now());
        assert_eq!(files.ask("a", &mut left).as_deref(), Some("a"));
        assert!(!left.is_zero());
        assert_eq!(files.ask("slow", &mut left), None);
        assert!(began.elapsed() < Duration::from_millis(390), "waited for it: {:?}", began.elapsed());
        // The answer about "slow" is there by now. It must not be taken for that about "b".
        std::thread::sleep(Duration::from_millis(400));
        assert_eq!(files.ask("b", &mut left), None);
    }

    #[test]
    fn files_on_other_computers_are_not_touched() {
        let ours = std::env::current_exe().unwrap();
        assert_eq!(drive(ours.to_str().unwrap()), DRIVE_FIXED);
        for f in [r"\\192.0.2.1\share\x.dll", r"\Device\Mup\server\share\x.dll", "", "C", "C:", "é:\\x"] {
            assert_eq!(drive(f), 0, "{f}");
            assert_eq!((facts(f), users(f)), (None, None), "{f}");
        }
    }
}
