//! Measuring ourselves: what the running program uses, and how much the recording slows other work down.
use crate::etw::{names, stats, Session, Stats};
use crate::logic::{option, ring, slowdown, Ring};
use crate::setup::find_running;
use crate::sys::*;
use crate::tables::switches;
use std::mem::zeroed;
use std::process::{Command, Stdio};
use std::ptr::{null, null_mut};
use std::sync::Arc;
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::{GENERIC_READ, GENERIC_WRITE};
use windows_sys::Win32::Storage::FileSystem::*;
use windows_sys::Win32::System::Ioctl::{DISK_PERFORMANCE, FSCTL_SET_COMPRESSION, IOCTL_DISK_PERFORMANCE};
use windows_sys::Win32::System::IO::DeviceIoControl;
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

/// `cost --seconds N [--always] [--load]`: measures the installed program if it runs, else a `watch` started for the purpose.
pub fn cost(args: &[String]) -> Result<Vec<String>, String> {
    let seconds: u64 = option(args, "--seconds").and_then(|s| s.parse().ok()).unwrap_or(60);
    let real = find_running();
    let mut child = None;
    let pid = if real.is_null() {
        let mut c = Command::new(std::env::current_exe().map_err(|e| e.to_string())?);
        c.args(["watch", "--seconds", &(seconds + 50).to_string()]);
        if args.iter().any(|a| a == "--always") {
            c.arg("--always");
        }
        let c = c.stdin(Stdio::null()).stdout(Stdio::null()).spawn().map_err(|e| e.to_string())?;
        let id = c.id();
        child = Some(c);
        std::thread::sleep(Duration::from_secs(36)); // start-up and the way to the first quiet moment (30 s without input) do not count
        id
    } else {
        let mut pid = 0;
        unsafe { GetWindowThreadProcessId(real, &mut pid) };
        pid
    };
    let h = open_process(pid, PROCESS_QUERY_INFORMATION | PROCESS_VM_READ).ok_or("cannot look at the running program")?;
    let a = sample(&h, pid);
    wait(args, Duration::from_secs(seconds));
    let b = sample(&h, pid);
    let mut m: PROCESS_MEMORY_COUNTERS_EX = unsafe { zeroed() };
    unsafe { K32GetProcessMemoryInfo(h.0, &mut m as *mut _ as *mut PROCESS_MEMORY_COUNTERS, size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32) };
    let [ring, delays, _] = names(!real.is_null()).map(|n| stats(&n));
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

/// A fixed amount of work: two threads per processor, in couples that compute a little and then hand over to each
/// other. As many threads want to run as there are processors, and every hand-over goes through Windows (a Rust
/// channel would mostly spin and never get there). Returns seconds and hand-overs.
fn job(rounds: u32, spin: u32) -> (f64, u64) {
    let couples = std::thread::available_parallelism().map_or(2, |n| n.get());
    let start = qpc();
    let all: Vec<_> = (0..couples)
        .flat_map(|_| {
            let (a, b) = (Arc::new(new_event()), Arc::new(new_event()));
            [(a.clone(), b.clone(), true), (b, a, false)]
        })
        .map(|(mine, other, first)| {
            std::thread::spawn(move || {
                let mut x = 1u64;
                for i in 0..rounds {
                    if i > 0 || !first {
                        unsafe { WaitForSingleObject(mine.0, INFINITE) };
                    }
                    for _ in 0..spin {
                        x = std::hint::black_box(x.wrapping_mul(6364136223846793005).wrapping_add(1));
                    }
                    unsafe { SetEvent(other.0) };
                }
            })
        })
        .collect();
    all.into_iter().for_each(|t| drop(t.join()));
    ((qpc() - start) as f64 / freq() as f64, couples as u64 * rounds as u64 * 2)
}

/// Only with `--features network-job`: the program itself must not even know the parts of Windows that go online.
/// The same with couples that send each other single bytes over the computer's own network.
/// Every answer is waited for with a time limit, as real programs do, so clock and network events come as well.
#[cfg(feature = "network-job")]
fn talk(rounds: u32) -> (f64, u64) {
    use std::io::{Read, Write};
    use std::net::{TcpListener, TcpStream};
    let couples = cpus();
    let start = qpc();
    let all: Vec<_> = (0..couples)
        .filter_map(|_| {
            let l = TcpListener::bind("127.0.0.1:0").ok()?;
            let a = TcpStream::connect(l.local_addr().ok()?).ok()?;
            Some([(a, true), (l.accept().ok()?.0, false)])
        })
        .flatten()
        .map(|(mut s, first)| {
            std::thread::spawn(move || {
                let _ = (s.set_nodelay(true), s.set_read_timeout(Some(Duration::from_secs(5))));
                let mut b = [0u8];
                for _ in 0..rounds {
                    if (first && s.write_all(&b).is_err()) || s.read_exact(&mut b).is_err() || (!first && s.write_all(&b).is_err()) {
                        break;
                    }
                }
            })
        })
        .collect();
    all.into_iter().for_each(|t| drop(t.join()));
    ((qpc() - start) as f64 / freq() as f64, couples as u64 * rounds as u64 * 2)
}

const BUSY: u32 = 100_000;

/// Sleeps, or with `--load` keeps every processor busy with short pieces of work that wait for each other.
pub fn wait(args: &[String], time: Duration) {
    if !args.iter().any(|a| a == "--load") {
        return std::thread::sleep(time);
    }
    let end = Instant::now() + time;
    while Instant::now() < end {
        job(200, BUSY);
    }
}

/// `slowdown --pairs N`: the same work without and with the recording, in the order AB BA AB ...
/// Pieces of half a second: measured on real Windows, shorter ones are much noisier (spread of one pair 8.7 % with
/// 0.12 s, 1.8 % with 0.49 s). Every pair counts, none is thrown out. The worst case is for information and gets a quarter of the pairs.
pub fn slow(args: &[String]) -> Result<Vec<String>, String> {
    let pairs: usize = option(args, "--pairs").and_then(|s| s.parse().ok()).unwrap_or(100).max(2);
    unsafe { SetPriorityClass(GetCurrentProcess(), HIGH_PRIORITY_CLASS) };
    let mut out = Vec::new();
    let few = pairs.div_ceil(4).max(2);
    type Job = dyn Fn(u32, u32) -> (f64, u64);
    #[cfg_attr(not(feature = "network-job"), allow(unused_mut))]
    let mut jobs: Vec<(&str, u32, usize, bool, &Job)> = vec![
        ("busy computer", BUSY, pairs, false, &job),
        ("busy computer, without clock and network events", BUSY, pairs, true, &job),
        ("worst case, nothing but hand-overs", 100, few, false, &job),
    ];
    #[cfg(feature = "network-job")]
    jobs.push(("worst case, nothing but short network messages", 0, few, false, &|rounds, _| talk(rounds)));
    for (name, spin, pairs, plain, job) in jobs {
        let ring = Ring { plain, ..ring(cpus(), &[]) };
        let mut rounds = 50;
        while job(rounds, spin).0 < 0.4 {
            rounds += rounds / 2;
        }
        let began = Instant::now();
        let run = |with: bool| -> Result<f64, String> {
            let s = if with { Some(Session::recorder(&names(false)[0], ring)?) } else { None };
            std::thread::sleep(Duration::from_millis(20));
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
        let took = began.elapsed().as_secs();
        let (t, handovers) = job(rounds, spin);
        let extra = t * mean / 100.0 / handovers as f64 * 1e9;
        out.push(format!("{{\"job\":\"{name}\",\"pairs\":{pairs},\"seconds\":{t:.3},\"handovers_per_second\":{:.0},\"slowdown_percent\":{mean:.3},\"standard_error\":{err:.3},\"extra_ns_per_handover\":{extra:.0},\"measured_for_s\":{took}}}", handovers as f64 / t));
        if spin == BUSY && !plain {
            let verdict = if 2.0 * err >= 0.5 { "NOT MEASURED WELL ENOUGH" } else if mean < 1.0 { "pass" } else { "FAIL" };
            out.push(format!("C2 slowdown under 1 %, 2 x standard error under 0.5: {mean:.3} %, {:.3} {verdict}", 2.0 * err));
        }
    }
    Ok(out)
}

/// Everything the system disk has written since Windows started.
fn disk_written() -> Option<(u64, u32)> {
    unsafe {
        let drive = format!(r"\\.\{}", std::env::var("SystemDrive").unwrap_or("C:".into()));
        let h = Handle(CreateFileW(wide(&drive).as_ptr(), 0, FILE_SHARE_READ | FILE_SHARE_WRITE, null(), OPEN_EXISTING, 0, null_mut()));
        let mut p: DISK_PERFORMANCE = zeroed();
        let mut n = 0;
        let ok = DeviceIoControl(h.0, IOCTL_DISK_PERFORMANCE, null(), 0, &mut p as *mut _ as *mut _, size_of::<DISK_PERFORMANCE>() as u32, &mut n, null_mut());
        (ok != 0).then_some((p.BytesWritten as u64, p.WriteCount))
    }
}

/// How the file of a look can be made, to find out which way keeps most of it off the disk.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Way {
    Nothing,
    Plain,
    /// The file is there before, marked as short-lived.
    Temporary,
    /// The folder is marked as compressed, the file inherits it.
    Compressed,
}

fn prepare(way: Way, folder: &str, file: &str) {
    unsafe {
        match way {
            Way::Temporary => drop(Handle(CreateFileW(wide(file).as_ptr(), GENERIC_WRITE, 0, null(), CREATE_ALWAYS, FILE_ATTRIBUTE_TEMPORARY, null_mut()))),
            Way::Compressed => {
                let access = GENERIC_READ | GENERIC_WRITE;
                let h = Handle(CreateFileW(wide(folder).as_ptr(), access, FILE_SHARE_READ | FILE_SHARE_WRITE, null(), OPEN_EXISTING, FILE_FLAG_BACKUP_SEMANTICS, null_mut()));
                let (format, mut n) = (COMPRESSION_FORMAT_DEFAULT, 0);
                DeviceIoControl(h.0, FSCTL_SET_COMPRESSION, &format as *const _ as *const _, 2, null_mut(), 0, &mut n, null_mut());
            }
            _ => {}
        }
    }
}

/// `disk --looks N`: how much of a recording that is saved, read and deleted reaches the disk.
pub fn disk(args: &[String]) -> Result<Vec<String>, String> {
    let looks: u32 = option(args, "--looks").and_then(|s| s.parse().ok()).unwrap_or(5);
    let s = Session::recorder(&names(false)[0], ring(cpus(), args))?;
    wait(&["--load".into()], Duration::from_secs(20)); // fills the ring
    let mut out = Vec::new();
    for way in [Way::Nothing, Way::Plain, Way::Temporary, Way::Compressed, Way::Nothing, Way::Plain, Way::Temporary, Way::Compressed] {
        std::thread::sleep(Duration::from_secs(3));
        let before = disk_written().ok_or("Windows does not say what the disk has written")?;
        let (mut bytes, mut save_ms, mut read_ms, mut attributes) = (0, 0, 0, 0);
        for _ in 0..looks {
            if way != Way::Nothing {
                let folder = crate::setup::Folder::new()?;
                let file = folder.file("look.etl");
                prepare(way, file.rsplit_once('\\').map_or("", |x| x.0), &file);
                let t = Instant::now();
                bytes += s.save(&file).map_err(|e| e.text)?.bytes;
                save_ms += t.elapsed().as_millis();
                attributes = unsafe { GetFileAttributesW(wide(&file).as_ptr()) };
                let t = Instant::now();
                let read = std::fs::read(&file).map_err(|e| e.to_string())?;
                read_ms += t.elapsed().as_millis();
                drop(read);
            }
            std::thread::sleep(Duration::from_secs(1));
        }
        std::thread::sleep(Duration::from_secs(3));
        let after = disk_written().ok_or("Windows does not say what the disk has written")?;
        let mb = |n: u64| n as f64 / 1_048_576.0;
        out.push(format!(
            "{{\"way\":\"{way:?}\",\"looks\":{looks},\"files_mb\":{:.1},\"disk_mb\":{:.1},\"disk_writes\":{},\"save_ms\":{save_ms},\"read_ms\":{read_ms},\"attributes\":{attributes}}}",
            mb(bytes),
            mb(after.0.saturating_sub(before.0)),
            after.1.wrapping_sub(before.1)
        ));
    }
    Ok(out)
}
