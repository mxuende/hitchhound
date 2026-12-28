//! What each command does.
use crate::etw::{self, names, Session};
use crate::explain;
use crate::hub::{self, Cfg, Hub};
use crate::logic::{file_name, known_read, known_text, option, quote, recording_of, ring, verdict_json, Asked, Ring};
use crate::setup::Folder;
use crate::sys::*;
use crate::{closer, cost, logic, setup, tables, tray};
use lagcam_core::model::Kind;
use lagcam_face::{Hiccup, Unrecorded, PRODUCT};
use std::io::Write;
use std::sync::atomic::{AtomicIsize, Ordering::Relaxed};
use std::sync::Mutex;
use std::time::{Duration, Instant};
use windows_sys::core::BOOL;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::System::Console::*;
use windows_sys::Win32::System::Threading::{CreateMutexW, GetCurrentThreadId};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

const HELP: &str = "\
(no arguments)                        start the program; asks for administrator rights the first time
uninstall                             remove it together with its history
For tests, from an administrator prompt:
check                                 can this computer record? exit code 0 = yes
watch [--log f.jsonl] [--seconds N]   the whole program without windows; prints \"ready\"
      [--always] [--no-limit] [--twice MS] [--detector win32k|heartbeat|ask|both|all]
record --seconds N --out x.etl        save what the memory ring holds after N seconds; names go to x.etl.names
       [--load]                       meanwhile keep all processors busy with short work that waits for each other
       [--ring-kb N] [--buffer-kb N]  record, watch: another size of the memory, to lose events on purpose;
                                      give explain the same --ring-kb
explain x.etl [--stalls s.json]       one JSON line per stall; without stalls: what the recording holds
cost --seconds N [--always] [--load]  what the program itself uses, with --load on a busy computer
slowdown --pairs N                    how much the recording slows other work down
disk --looks N                        where the time of a look goes, and what others feel of it";

pub fn run(args: &[String]) -> Result<Vec<String>, String> {
    setup::trust_only_windows();
    // Never leave a recording behind, whatever goes wrong here. (After a kill, the next start cleans up.)
    if let Some(real) = recording_of(args.first().map(String::as_str)) {
        let before = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |i| {
            before(i);
            for n in names(real) {
                etw::stop(&n);
            }
        }));
    }
    let Some((command, rest)) = args.split_first() else { return shown(tray::started_by_hand()) };
    if !matches!(command.as_str(), "tray" | "install" | "uninstall" | "analyze" | "guard") {
        attach_console();
    }
    match command.as_str() {
        "tray" => shown(settings(rest, true).and_then(tray::run)),
        "install" => shown(setup::install()),
        "uninstall" if !elevated() => {
            setup::run_elevated("uninstall");
            Ok(vec![])
        }
        "uninstall" => shown(setup::uninstall()),
        "analyze" => analyze(rest),
        "guard" => closer::guard(rest),
        "explain" => explain::command(rest),
        "record" => alone().and_then(|_m| record(rest)),
        "watch" => alone().and_then(|_m| watch(rest)),
        "check" => alone().and_then(|_m| check()),
        "disk" => alone().and_then(|_m| cost::disk(rest)),
        "squeeze" => alone().and_then(|_m| cost::squeeze(rest)),
        "hold" => alone().and_then(|_m| cost::hold(rest)),
        "readback" => alone().and_then(|_m| cost::readback(rest)),
        "gently" => alone().and_then(|_m| cost::gently(rest)),
        "squeeze-part" => cost::squeeze_part(rest),
        "slowdown" => alone().and_then(|_m| cost::slow(rest)),
        "cost" => cost::cost(rest),
        _ => Ok(vec![format!("{PRODUCT}\n{HELP}")]),
    }
}

/// Commands without a console tell their trouble in a window.
fn shown(r: Result<(), String>) -> Result<Vec<String>, String> {
    if let Err(e) = r {
        tray::say(&e);
    }
    Ok(vec![])
}

/// The mutex that says that one of us is recording. The tray program holds the real one.
fn only_one(real: bool) -> String {
    format!("Local\\{PRODUCT}{}", if real { "" } else { ".Test" })
}

/// Test commands share one pair of session names, so only one of them may run.
fn alone() -> Result<Handle, String> {
    let m = Handle(unsafe { CreateMutexW(std::ptr::null(), 1, wide(&only_one(false)).as_ptr()) });
    if last_error() == ERROR_ALREADY_EXISTS {
        return Err("another test command is still running".into());
    }
    Ok(m)
}

/// Runs in the helper process started by `hub`: file, lost events, size of the ring, time, the process that recorded,
/// then one word per freeze, `pid:tid:from:to:desktop:asker:name`.
/// J lines go to the log, H lines to the history.
fn analyze(args: &[String]) -> Result<Vec<String>, String> {
    let until = args.get(4).and_then(|s| s.parse().ok()).unwrap_or(u64::MAX);
    let began = Instant::now();
    let mut steps = Vec::new(); // when each step was done, to see where the time goes on a busy computer
    let mut step = || steps.push(began.elapsed().as_millis());
    let file = args.first().ok_or("no file")?;
    let names = std::fs::read_to_string(std::path::Path::new(file).with_file_name("names.txt")); // the recording had to wait
    let mut known = names.map_or_else(|_| tables::known(until), |n| known_read(&n)); // first, before more programs end
    step();
    let lost = [1, 2].map(|i| args.get(i).and_then(|s| s.parse().ok()).unwrap_or(0));
    let bytes = crate::setup::read_all(file).map_err(|e| format!("{file}: {e}"))?;
    let size = bytes.len();
    step();
    known.files = crate::closer::swapped_to(file); // or a page read from the swap file has no name
    let mut r = explain::open(&bytes, &known, lost, args.get(3).and_then(|s| s.parse().ok()))?;
    let closer = closer::fill(&mut r.r, &bytes, file);
    let closer = if closer.is_empty() { closer } else { format!(",\"closer\":{}", quote(&closer)) };
    drop(bytes);
    let memory = std::path::Path::new(file).with_file_name("memory.txt");
    let memory = std::fs::read_to_string(memory).unwrap_or_default();
    let (free, memory) = memory.split_once('\n').unwrap_or_default();
    let (total, free) = logic::free_read(free);
    let (all, memory) = logic::memory_read(memory);
    r.r.trace.memory = all;
    step();
    let mut out = Vec::new();
    let mut asked = Vec::new();
    for (n, spec) in args.iter().skip(6).enumerate() {
        let f: Vec<&str> = spec.splitn(7, ':').collect();
        let num = |i: usize| f.get(i).and_then(|s| s.parse::<u64>().ok()).unwrap_or(0);
        let mut a = Asked { pid: num(0) as u32, tid: num(1) as u32, from: num(2), to: num(3) };
        let desktop = num(4) == 1;
        if desktop && !explain::everybody_stopped(&r, &a) {
            out.push(format!("S\t{n}\tonly our own thread was held up"));
            continue;
        }
        if num(5) != 0 {
            let Some(to) = explain::answered(&r, &a, num(5) as u32) else {
                out.push(format!("S\t{n}\tthe window answered in time, only we were held up"));
                continue;
            };
            a.to = to;
        }
        asked.push((n, desktop, f.get(6).unwrap_or(&"").to_string(), a));
    }
    // `answered` needed our questions, nobody else may see them.
    let us = args.get(5).and_then(|s| s.parse().ok()).unwrap_or(0);
    let ours = explain::our_threads(&r.r.trace, us);
    let q = explain::without_us(&mut r.r.trace, &ours);
    let mut all = Vec::new();
    for (n, desktop, name, a) in asked {
        r.r.trace.free = logic::least_free(&free, a.from, a.to, freq()).filter(|_| total > 0).map(|least| (least, total));
        let mb = |n: Option<u64>| n.map_or("null".into(), |n| (n >> 20).to_string());
        let (least, whole) = r.r.trace.free.unzip();
        let page_reads = explain::page_reads(&r.r.trace, r.r.ns(a.from), r.r.ns(a.to));
        let free = format!("{{\"least_mb\":{},\"all_mb\":{},\"page_reads\":{page_reads:?}}}", mb(least), mb(whole));
        let x = explain::answer(&r, &a, us);
        all.push(explain::Told { n, desktop, name, a, x, free, ms: began.elapsed().as_millis() });
    }
    let parent = tables::parent();
    for t in &all {
        if let Some(why) = explain::twice(t, &all) {
            out.push(format!("S\t{}\t{why}", t.n));
            continue;
        }
        let (n, a, x) = (t.n, &t.a, &t.x);
        out.push(format!("J\t{n}\t{},\"complete\":{},\"file_bytes\":{size},\"helper_peak_mb\":{:.0},\"helper_ms\":{},\"steps_ms\":{steps:?},\"helper_cpu_ms\":{},\"threads_handles_kb\":{:?},\"questions_removed\":{},\"questions_kept\":{:?},\"memory\":{{{memory}}},\"free\":{},\"why\":{}{closer},\"recording\":{{{}}}", verdict_json(&x.verdict), x.complete, peak_mb(), t.ms, my_cpu_ms(), parent, q.removed, [q.shared, q.busy, q.long], t.free, quote(&x.notes), explain::summary(&r)));
        // An empty name means the whole computer. A program that has ended is still in the recording.
        let named = || r.r.trace.processes.get(&a.pid).map_or("?".to_string(), |p| p.name.clone());
        let victim = match (t.desktop, t.name.as_str()) {
            (true, _) => String::new(),
            (_, "") => named(),
            (_, name) => name.into(),
        };
        let ago = qpc().saturating_sub(a.to) / freq();
        let h = Hiccup { at: local_now() - ago as i64, victim, verdict: x.verdict.clone(), complete: x.complete, unrecorded: Unrecorded::from_log(&x.notes) };
        out.push(format!("H\t{n}\t{}", h.to_line()));
    }
    Ok(out)
}

fn seconds(args: &[String], or: u64) -> u64 {
    option(args, "--seconds").and_then(|s| s.parse().ok()).unwrap_or(or)
}

/// The recorder wants a full path to a file that does not exist yet.
fn full(path: &str) -> Result<String, String> {
    let _ = std::fs::remove_file(path);
    let p = std::path::absolute(path).map_err(|e| format!("{path}: {e}"))?;
    Ok(p.to_string_lossy().into_owned())
}

fn record(args: &[String]) -> Result<Vec<String>, String> {
    let out = full(option(args, "--out").ok_or("where to? record --seconds 10 --out x.etl")?)?;
    let s = Session::recorder(&names(false)[0], my_ring(args))?;
    let start = etw::stats(&names(false)[0]).unwrap_or_default();
    ready();
    let started = qpc();
    let time = Duration::from_secs(seconds(args, 10));
    cost::wait(args, time);
    let at = qpc();
    let until = now_file_time();
    let saved = s.save(&out);
    let took = (qpc() - at) as f64 * 1000.0 / freq() as f64;
    let known = tables::known(until);
    let stopped = s.stop();
    let saved = saved.map_err(|e| e.text)?;
    std::fs::write(format!("{out}.names"), known_text(&known)).map_err(|e| format!("{out}.names: {e}"))?;
    if stopped != 0 {
        note!("ControlTraceW(STOP) returned {}", why(stopped));
    }
    let st = saved.stats;
    Ok(vec![format!(
        "{{\"file\":{},\"bytes\":{},\"bytes_after_stop\":{},\"saved_by\":\"{}\",\"save_code\":{},\"stop_code\":{stopped},\"save_ms\":{took:.1},\"buffers\":{},\"buffer_kb\":{},\"buffers_written\":{},\"lost\":{},\"from_qpc\":{started},\"to_qpc\":{at},\"qpc_per_second\":{},\"processes\":{},\"started\":{},\"threads\":{},\"drivers\":{}}}",
        quote(file_name(&out)),
        saved.bytes,
        std::fs::metadata(&out).map_or(0, |m| m.len()),
        saved.how,
        saved.rc,
        start.buffers,
        start.buffer_kb,
        st.written,
        st.lost,
        freq(),
        known.processes.len(),
        known.born.len(),
        known.threads.len(),
        known.drivers.len()
    )])
}

fn check() -> Result<Vec<String>, String> {
    if !elevated() {
        return Err("Windows only lets administrators record: start this from an administrator prompt.".into());
    }
    let strange = strange_libraries(&setup::windows());
    if !strange.is_empty() {
        return Err(format!("libraries that do not come from Windows are in our process: {}", strange.join(", ")));
    }
    let [ring, delays, _] = names(false);
    let s = Session::recorder(&ring, my_ring(&[]))?;
    let d = Session::delays(&delays)?;
    let reader = etw::listen(&delays)?;
    for _ in 0..50 {
        std::thread::sleep(Duration::from_millis(10)); // each of these is a wait and a wake-up the recording must contain
    }
    let folder = Folder::new()?;
    let file = folder.file("check.etl");
    let until = now_file_time();
    let saved = s.save(&file).map_err(|e| e.text);
    drop((s, d));
    let _ = reader.join();
    let read = saved.and_then(|saved| {
        let bytes = std::fs::read(&file).map_err(|e| e.to_string())?;
        explain::open(&bytes, &tables::known(until), [0, saved.stats.lost], None)
    });
    drop(folder);
    let r = read?;
    let me = unsafe { GetCurrentThreadId() };
    let mine = r.r.trace.events.iter().filter(|e| matches!(e.kind, Kind::Switch { next, .. } if next == me)).count();
    let what = explain::summary(&r);
    if mine < 40 {
        return Err(format!("the recording works but shows only {mine} of 50 expected switches to our own thread: {{{what}}}"));
    }
    Ok(vec!["ok: this computer can record".into(), format!("{{{what}}}")])
}

fn my_ring(args: &[String]) -> Ring {
    ring(cpus(), args)
}

fn ready() {
    let mut o = std::io::stdout();
    let _ = o.write_all(b"ready\n").and_then(|_| o.flush());
}

static WINDOW: AtomicIsize = AtomicIsize::new(0);
static HUB: Mutex<Option<Hub>> = Mutex::new(None);

unsafe extern "system" fn proc(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    let hub = HUB.lock().unwrap_or_else(|e| e.into_inner()).clone();
    if let Some(r) = hub.and_then(|h| h.message(hwnd, msg, w)) {
        return r;
    }
    match msg {
        WM_TIMER => drop(DestroyWindow(hwnd)),
        WM_DESTROY => PostQuitMessage(0),
        // The log has them already; only the tray icon shows them. Otherwise they would pile up.
        hub::WM_FRESH => {
            hub::FRESH.lock().unwrap_or_else(|e| e.into_inner()).clear();
            hub::GREW.lock().unwrap_or_else(|e| e.into_inner()).clear();
        }
        _ => return DefWindowProcW(hwnd, msg, w, l),
    }
    0
}

/// Ctrl+C, Ctrl+Break, closed console, log-off: end the normal way, which stops the recording.
unsafe extern "system" fn on_ctrl(kind: u32) -> BOOL {
    PostMessageW(WINDOW.load(Relaxed) as HWND, WM_CLOSE, 0, 0);
    if kind != CTRL_C_EVENT && kind != CTRL_BREAK_EVENT {
        std::thread::sleep(Duration::from_secs(4)); // Windows ends us when this returns
    }
    1
}

/// The switches of `watch`. The installed program understands them too, for tests.
fn settings(args: &[String], real: bool) -> Result<Cfg, String> {
    let has = |n: &str| args.iter().any(|a| a == n);
    let which = option(args, "--detector").unwrap_or("all");
    if !["win32k", "heartbeat", "ask", "both", "all"].contains(&which) {
        return Err("--detector is one of win32k, heartbeat, ask, both (win32k + heartbeat), all".into());
    }
    let log = match option(args, "--log") {
        Some(f) => Some(Mutex::new(std::fs::File::create(f).map_err(|e| format!("{f}: {e}"))?)),
        None => None,
    };
    Ok(Cfg {
        sessions: names(real),
        one: only_one(real),
        log,
        always: has("--always"),
        no_limit: has("--no-limit"),
        twice_ms: option(args, "--twice").and_then(|s| s.parse().ok()).unwrap_or(0),
        win32k: matches!(which, "win32k" | "both" | "all"),
        heartbeat: matches!(which, "heartbeat" | "both" | "all"),
        ask: matches!(which, "ask" | "all"),
        ring: my_ring(args),
        fake: option(args, "--fake").map(str::to_string),
    })
}

fn watch(args: &[String]) -> Result<Vec<String>, String> {
    setup::sweep();
    setup::sweep_other_disks();
    let hub = Hub::new(settings(args, false)?);
    *HUB.lock().unwrap_or_else(|e| e.into_inner()) = Some(hub.clone());
    let hwnd = hub::window(Some(proc));
    WINDOW.store(hwnd as isize, Relaxed);
    unsafe { SetConsoleCtrlHandler(Some(on_ctrl), 1) };
    let running = hub.run(hwnd)?;
    if let Some(s) = option(args, "--seconds").and_then(|s| s.parse::<u32>().ok()) {
        unsafe { SetTimer(hwnd, 1, s.saturating_mul(1000), None) };
    }
    ready();
    tray::pump();
    drop(running);
    hub.forget_room();
    setup::farewell();
    Ok(vec![])
}
