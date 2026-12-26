//! Measuring ourselves: what the running program uses, and how much the recording slows other work down.
use crate::etw::{names, stats, Session, Stats};
use crate::logic::{option, slowdown};
use crate::setup::find_running;
use crate::sys::*;
use crate::tables::switches;
use std::mem::zeroed;
use std::process::{Command, Stdio};
use std::sync::mpsc::sync_channel;
use std::time::Duration;
use windows_sys::Win32::System::ProcessStatus::*;
use windows_sys::Win32::System::Threading::*;
use windows_sys::Win32::System::WindowsProgramming::QueryProcessCycleTime;
use windows_sys::Win32::UI::WindowsAndMessaging::GetWindowThreadProcessId;

struct Sample {
    qpc: u64,
    tsc: u64,
    cycles: u64,
    booked: u64,
    io: IO_COUNTERS,
    switches: u64,
}

fn sample(h: &Handle, pid: u32) -> Sample {
    unsafe {
        let mut s = Sample { qpc: qpc(), tsc: tsc(), cycles: 0, booked: process_cpu(h), io: zeroed(), switches: switches(pid).unwrap_or(0) };
        QueryProcessCycleTime(h.0, &mut s.cycles);
        GetProcessIoCounters(h.0, &mut s.io);
        s
    }
}

/// QueryProcessCycleTime counts in units of the processor's time stamp counter.
fn tsc() -> u64 {
    #[cfg(target_arch = "x86_64")]
    return unsafe { core::arch::x86_64::_rdtsc() };
    #[cfg(not(target_arch = "x86_64"))]
    return qpc();
}

/// `cost --seconds N [--always]`: measures the installed program if it runs, else a `watch` started for the purpose.
pub fn cost(args: &[String]) -> Result<Vec<String>, String> {
    let seconds: u64 = option(args, "--seconds").and_then(|s| s.parse().ok()).unwrap_or(60);
    let real = find_running();
    let mut child = None;
    let pid = if real.is_null() {
        let mut c = Command::new(std::env::current_exe().map_err(|e| e.to_string())?);
        c.args(["watch", "--seconds", &(seconds + 20).to_string()]);
        if args.iter().any(|a| a == "--always") {
            c.arg("--always");
        }
        let c = c.stdin(Stdio::null()).stdout(Stdio::null()).spawn().map_err(|e| e.to_string())?;
        let id = c.id();
        child = Some(c);
        std::thread::sleep(Duration::from_secs(12)); // start-up and the way to the first quiet moment do not count
        id
    } else {
        let mut pid = 0;
        unsafe { GetWindowThreadProcessId(real, &mut pid) };
        pid
    };
    let h = open_process(pid, PROCESS_QUERY_INFORMATION | PROCESS_VM_READ).ok_or("cannot look at the running program")?;
    let a = sample(&h, pid);
    std::thread::sleep(Duration::from_secs(seconds));
    let b = sample(&h, pid);
    let mut m: PROCESS_MEMORY_COUNTERS_EX = unsafe { zeroed() };
    unsafe { K32GetProcessMemoryInfo(h.0, &mut m as *mut _ as *mut PROCESS_MEMORY_COUNTERS, size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32) };
    let [ring, delays] = names(!real.is_null()).map(|n| stats(&n));
    if let Some(mut c) = child {
        if c.try_wait().ok().flatten().is_some() {
            return Err("the measured program ended early; run `check` to see why".into());
        }
        let _ = c.wait();
    }
    let mb = |n: usize| n as f64 / 1_048_576.0;
    let kb = |s: Option<Stats>| s.map_or(0, |s| s.buffers * s.buffer_kb);
    let pass = |ok: bool| if ok { "pass" } else { "FAIL" };
    let elapsed = (b.qpc - a.qpc) as f64 / freq() as f64;
    let cpu = b.cycles.saturating_sub(a.cycles) as f64 / (b.tsc - a.tsc).max(1) as f64 * 100.0;
    let buffers = (kb(ring) + kb(delays)) as f64 / 1024.0;
    let exe = mb(std::env::current_exe().and_then(std::fs::metadata).map_or(0, |m| m.len()) as usize);
    let written = b.io.WriteTransferCount - a.io.WriteTransferCount;
    let wakes = b.switches.saturating_sub(a.switches);
    let memory = mb(m.PrivateUsage.max(m.WorkingSetSize));
    Ok(vec![
        format!(
            "{{\"seconds\":{elapsed:.1},\"cpu_percent_of_one_core\":{cpu:.4},\"cpu_booked_ms\":{:.1},\"thread_switches\":{wakes},\"working_set_mb\":{:.2},\"private_mb\":{:.2},\"written_bytes\":{written},\"buffers_mb\":{buffers:.2},\"ring_kb\":{},\"delays_kb\":{},\"lost\":{},\"exe_mb\":{exe:.2}}}",
            (b.booked - a.booked) as f64 / 10_000.0,
            mb(m.WorkingSetSize),
            mb(m.PrivateUsage),
            kb(ring),
            kb(delays),
            ring.map_or(0, |s| s.lost)
        ),
        format!("C1 under 0.1 % of one core: {cpu:.4} % {}", pass(cpu < 0.1)),
        format!("C3 at most 10 MB, buffers at most 32 MB: {memory:.2} MB, {buffers:.2} MB {}", pass(memory <= 10.0 && buffers > 0.0 && buffers <= 32.0)),
        format!("C4 nothing written, .exe at most 3 MB: {written} bytes, {exe:.2} MB {}", pass(written == 0 && exe <= 3.0)),
        format!("C5 wake-ups of our threads: {wakes} (must be 0 when nobody touches the computer and --always is not given)"),
    ])
}

/// A fixed amount of work: pairs of threads that compute a little and then hand over to each other.
/// Returns seconds and hand-overs.
fn job(rounds: u32, spin: u32) -> (f64, u64) {
    let pairs = std::thread::available_parallelism().map_or(2, |n| n.get()).div_ceil(2);
    let work = move |mut x: u64| {
        for _ in 0..spin {
            x = std::hint::black_box(x.wrapping_mul(6364136223846793005).wrapping_add(1));
        }
        x
    };
    let start = qpc();
    let mut all = Vec::new();
    for _ in 0..pairs {
        let (to_b, b) = sync_channel::<u64>(0);
        let (to_a, a) = sync_channel::<u64>(0);
        all.push(std::thread::spawn(move || {
            let mut x = 1;
            for _ in 0..rounds {
                let _ = to_b.send(work(x));
                x = a.recv().unwrap_or(1);
            }
        }));
        all.push(std::thread::spawn(move || {
            while let Ok(x) = b.recv() {
                let _ = to_a.send(work(x));
            }
        }));
    }
    all.into_iter().for_each(|t| drop(t.join()));
    ((qpc() - start) as f64 / freq() as f64, pairs as u64 * rounds as u64 * 2)
}

/// For `record --load`: the worst case for a recorder, nothing but hand-overs, until `end`.
pub fn load(end: std::time::Instant) {
    while std::time::Instant::now() < end {
        job(2_000, 100);
    }
}

/// `slowdown --pairs N`: the same work without and with the recording, in the order AB BA AB ...
pub fn slow(args: &[String]) -> Result<Vec<String>, String> {
    let pairs: usize = option(args, "--pairs").and_then(|s| s.parse().ok()).unwrap_or(40);
    unsafe { SetPriorityClass(GetCurrentProcess(), HIGH_PRIORITY_CLASS) };
    let mut out = Vec::new();
    for (name, spin) in [("busy computer", 100_000u32), ("worst case, nothing but hand-overs", 100)] {
        let mut rounds = 200;
        while job(rounds, spin).0 < 0.3 {
            rounds *= 2;
        }
        let run = |with: bool| -> Result<f64, String> {
            let s = if with { Some(Session::recorder(&names(false)[0])?) } else { None };
            std::thread::sleep(Duration::from_millis(100));
            let t = job(rounds, spin).0;
            drop(s);
            Ok(t)
        };
        let mut all = Vec::new();
        for i in 0..pairs {
            let first = run(i % 2 == 1)?;
            let second = run(i % 2 == 0)?;
            all.push(if i % 2 == 0 { (first, second) } else { (second, first) });
        }
        let (mean, err) = slowdown(&all);
        let (t, handovers) = job(rounds, spin);
        out.push(format!("{{\"job\":\"{name}\",\"pairs\":{pairs},\"seconds\":{t:.3},\"handovers_per_second\":{:.0},\"slowdown_percent\":{mean:.3},\"standard_error\":{err:.3}}}", handovers as f64 / t));
    }
    out.push("C2 passes when the first line shows a slowdown under 1 and 2 x standard_error under 0.5".into());
    Ok(out)
}
