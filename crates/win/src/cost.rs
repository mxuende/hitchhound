//! Measuring ourselves: what the running program uses, and how much the recording slows other work down.
use crate::etw::{control, names, props, stats, Session, Stats};
use crate::logic::{option, ring, slowdown, Ring};
use crate::setup::find_running;
use crate::sys::*;
use crate::tables::switches;
use std::mem::zeroed;
use std::process::{Command, Stdio};
use std::ptr::{null, null_mut};
use std::os::windows::process::CommandExt;
use std::os::windows::fs::{FileExt, OpenOptionsExt};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use windows_sys::Win32::Storage::FileSystem::*;
use windows_sys::Win32::System::Ioctl::{DISK_PERFORMANCE, IOCTL_DISK_PERFORMANCE};
use windows_sys::Win32::System::Diagnostics::Etw::EVENT_TRACE_CONTROL_FLUSH;
use windows_sys::Win32::System::IO::DeviceIoControl;
use windows_sys::Win32::System::ProcessStatus::*;
use windows_sys::Win32::System::Threading::*;
use windows_sys::Win32::System::WindowsProgramming::{QueryProcessCycleTime, QueryThreadCycleTime};
use windows_sys::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};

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

/// What the parts of one heartbeat cost, each after a real pause: right after another call everything would still lie in the
/// processor's own memory, and look cheaper than it is.
fn parts(delays: &str) -> String {
    let ghz = {
        let (q, t) = (qpc(), tsc());
        std::thread::sleep(Duration::from_millis(50));
        (tsc() - t) as f64 / ((qpc() - q) as f64 / freq() as f64)
    };
    let own = || {
        let mut c = 0;
        unsafe { QueryThreadCycleTime(GetCurrentThread(), &mut c) };
        c
    };
    let me = open_thread(unsafe { GetCurrentThreadId() });
    let front = || unsafe { GetWindowThreadProcessId(GetForegroundWindow(), null_mut()) };
    let all: [(&str, &dyn Fn()); 8] = [
        ("nothing", &|| {}),
        ("clock", &|| { awake_clock_ms(); }),
        ("window in front", &|| { front(); }),
        ("free memory", &|| { free_memory(); }),
        ("processor time of a thread", &|| { me.as_ref().and_then(thread_cpu_ms); }),
        ("anybody there", &|| { nobody_for_ms(); }),
        ("hand over the reports", &|| { control(delays, &mut props(), EVENT_TRACE_CONTROL_FLUSH); }),
        ("list of programs", &|| { crate::tables::memory(false); }),
    ];
    let mut text = vec![];
    for (name, f) in all {
        let (mut sum, begin, n) = (0, own(), if name == "list of programs" { 10 } else { 60 });
        for _ in 0..n {
            std::thread::sleep(Duration::from_millis(20));
            let t = own();
            f();
            sum += own() - t;
        }
        let us = |c: u64| c as f64 / ghz * 1e6 / n as f64;
        text.push(format!("\"{name}\":[{:.1},{:.1}]", us(sum), us(own() - begin)));
    }
    let cpu = std::env::var("PROCESSOR_IDENTIFIER").unwrap_or_default();
    format!("{{\"us_alone_and_with_waking_up\":{{{}}},\"processor\":\"{cpu}, {:.2} GHz\"}}", text.join(","), ghz / 1e9)
}

/// `cost --seconds N [--always] [--load]`: measures the installed program if it runs, else a `watch` started for the purpose.
pub fn cost(args: &[String]) -> Result<Vec<String>, String> {
    let seconds: u64 = option(args, "--seconds").and_then(|s| s.parse().ok()).unwrap_or(60);
    let real = find_running();
    let mut child = None;
    let always = args.iter().any(|a| a == "--always");
    let folder = crate::setup::Folder::new()?;
    let log = folder.file("log.txt");
    let pid = if real.is_null() {
        let mut c = Command::new(std::env::current_exe().map_err(|e| e.to_string())?);
        c.args(["watch", "--seconds", &(seconds + 50).to_string(), "--log", &log]);
        if always {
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
    let (nobody, a) = (nobody_for_ms(), sample(&h, pid));
    wait(args, Duration::from_secs(seconds));
    let (b, nobody) = (sample(&h, pid), [nobody, nobody_for_ms()]);
    let mut m: PROCESS_MEMORY_COUNTERS_EX = unsafe { zeroed() };
    unsafe { K32GetProcessMemoryInfo(h.0, &mut m as *mut _ as *mut PROCESS_MEMORY_COUNTERS, size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32) };
    let [ring, delays, _] = names(!real.is_null()).map(|n| stats(&n));
    let parts = if always { parts(&names(!real.is_null())[1]) } else { String::new() };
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
    let rests = if always { "not asked: --always" } else { pass(wakes == 0) };
    let mut out = vec![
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
        format!("C5 no wake-ups of ours when nobody touches the computer: {wakes} {rests}; no input for {nobody:?} ms at the start and the end"),
    ];
    if always {
        out.push(parts);
    }
    if wakes > 0 && !always {
        out.push(format!("measured from {} to {}; what the program wrote down until it ended:", a.qpc, b.qpc));
        out.extend(std::fs::read_to_string(&log).unwrap_or_default().lines().map(|l| l.chars().take(300).collect()));
    }
    Ok(out)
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
        // The one that decides gets three times as many. How many is fixed beforehand: who stops when he likes the number
        // measures nothing.
        let decides = spin == BUSY && !plain;
        for i in 0..if decides { 3 * pairs } else { pairs } {
            let first = run(i % 2 == 1)?;
            let second = run(i % 2 == 0)?;
            all.push(if i % 2 == 0 { (first, second) } else { (second, first) });
        }
        let (mean, err) = slowdown(&all);
        let took = began.elapsed().as_secs();
        let (t, handovers) = job(rounds, spin);
        let extra = t * mean / 100.0 / handovers as f64 * 1e9;
        tell(format!("{{\"job\":\"{name}\",\"pairs\":{},\"seconds\":{t:.3},\"handovers_per_second\":{:.0},\"slowdown_percent\":{mean:.3},\"standard_error\":{err:.3},\"extra_ns_per_handover\":{extra:.0},\"measured_for_s\":{took}}}", all.len(), handovers as f64 / t));
        if decides {
            let verdict = if 2.0 * err >= 0.5 { "NOT MEASURED WELL ENOUGH" } else if mean < 1.0 { "pass" } else { "FAIL" };
            tell(format!("C2 slowdown under 1 %, 2 x standard error under 0.5: {mean:.3} %, {:.3} {verdict}", 2.0 * err));
        }
    }
    Ok(vec![])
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

/// Unbuffered reading and writing needs memory that begins at a multiple of 4096.
#[repr(align(4096))]
struct Page([u8; 1 << 20]);

/// A disk that somebody else floods, and how long small readings of others take meanwhile.
#[derive(Default)]
struct Traffic {
    stop: AtomicBool,
    flood: AtomicBool,
    flooded: AtomicU64,
    /// When a small reading was done, and how long it took in microseconds.
    small: Mutex<Vec<(Instant, u64)>>,
}

impl Traffic {
    fn begin(self: &Arc<Self>, folder: &str) -> Result<(), String> {
        let open = |name: &str| {
            let flags = FILE_FLAG_NO_BUFFERING | FILE_FLAG_WRITE_THROUGH;
            std::fs::OpenOptions::new().read(true).write(true).create(true).truncate(false).custom_flags(flags).open(format!("{folder}\\{name}.etl")).map_err(|e| e.to_string())
        };
        let page = || vec![Page([7; 1 << 20])];
        let small = open("small")?;
        for i in 0..64 {
            small.seek_write(&page()[0].0, i << 20).map_err(|e| e.to_string())?;
        }
        for n in 0..2 {
            let (me, f, page) = (self.clone(), open(&format!("flood{n}"))?, page());
            std::thread::spawn(move || {
                for i in 0.. {
                    if me.stop.load(Relaxed) {
                        break;
                    }
                    match me.flood.load(Relaxed) {
                        true if f.seek_write(&page[0].0, (i % 64) << 20).is_ok() => me.flooded.fetch_add(1 << 20, Relaxed),
                        _ => (std::thread::sleep(Duration::from_millis(5)), 0).1,
                    };
                }
            });
        }
        let (me, mut page) = (self.clone(), page());
        std::thread::spawn(move || {
            let mut at = 1u64;
            while !me.stop.load(Relaxed) {
                at = at.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
                let t = Instant::now();
                if small.seek_read(&mut page[0].0[..4096], (at >> 50) * 4096).is_ok() {
                    me.small.lock().unwrap_or_else(|e| e.into_inner()).push((Instant::now(), t.elapsed().as_micros() as u64));
                }
                std::thread::sleep(Duration::from_millis(5));
            }
        });
        Ok(())
    }

    /// Small readings that ended in this time, sorted, in microseconds.
    fn small_between(&self, from: Instant, to: Instant) -> Vec<u64> {
        let all = self.small.lock().unwrap_or_else(|e| e.into_inner());
        let mut v: Vec<u64> = all.iter().filter(|x| x.0 >= from && x.0 <= to).map(|x| x.1).collect();
        v.sort_unstable();
        v
    }
}

/// At once, so that what we know already is not lost if we are stopped.
fn tell(line: String) {
    use std::io::Write;
    println!("{line}");
    let _ = std::io::stdout().flush();
}

/// A program that draws 60 pictures a second and works 4 ms for each. When was each one done?
fn pictures(stop: Arc<AtomicBool>) -> std::thread::JoinHandle<Vec<Instant>> {
    std::thread::spawn(move || {
        let (mut next, mut done) = (Instant::now(), vec![]);
        while !stop.load(Relaxed) {
            next = (next + Duration::from_micros(16_667)).max(Instant::now());
            std::thread::sleep(next.saturating_duration_since(Instant::now()));
            let t = Instant::now();
            while t.elapsed() < Duration::from_millis(4) {
                std::hint::spin_loop();
            }
            done.push(Instant::now());
        }
        done
    })
}

/// What ten freezes in a row (0.5 s each, 0.3 s apart) cost others through our looks: small readings and pictures, in the 12 s
/// from the first freeze on. `at`: when we look, in ms.
fn row(s: &Session, kb: u32, at: &[u64], traffic: &Traffic) -> Result<String, String> {
    let stop = Arc::new(AtomicBool::new(false));
    let screen = pictures(stop.clone());
    let begin = Instant::now();
    for ms in at {
        std::thread::sleep(Duration::from_millis(*ms).saturating_sub(begin.elapsed()));
        let mine = crate::setup::Folder::new()?;
        let file = mine.file("look.etl");
        let until = now_file_time();
        s.save(&file).map_err(|e| e.text)?;
        let to = qpc();
        let mut c = std::process::Command::new(std::env::current_exe().map_err(|e| e.to_string())?);
        c.args(["analyze", &file, "0", "0", &kb.to_string(), &until.to_string(), &std::process::id().to_string()]);
        c.arg(format!("{}:{}:{}:{to}:0:0:x", std::process::id(), unsafe { GetCurrentThreadId() }, to.saturating_sub(freq() / 2)));
        c.stdin(std::process::Stdio::null()).creation_flags(CREATE_NO_WINDOW | BELOW_NORMAL_PRIORITY_CLASS);
        let done = c.output().map_err(|e| e.to_string())?;
        if !done.status.success() || !done.stdout.starts_with(b"J") {
            return Err(format!("a look failed: {} {}", String::from_utf8_lossy(&done.stdout), String::from_utf8_lossy(&done.stderr)));
        }
    }
    std::thread::sleep(Duration::from_secs(12).saturating_sub(begin.elapsed()));
    let small = traffic.small_between(begin, Instant::now());
    stop.store(true, Relaxed);
    let done = screen.join().map_err(|_| "pictures")?;
    let gaps: Vec<u128> = done.windows(2).map(|w| (w[1] - w[0]).as_millis()).collect();
    let slow: Vec<u64> = small.iter().copied().filter(|us| *us > 20_000).collect();
    Ok(format!(
        "\"looks\":{},\"small_readings\":{},\"over_20_ms\":{},\"those_waited_ms\":{},\"longest_ms\":{},\"pictures\":{},\"pictures_late\":{},\"longest_gap_ms\":{}",
        at.len(),
        small.len(),
        slow.len(),
        slow.iter().sum::<u64>() / 1000,
        small.last().unwrap_or(&0) / 1000,
        done.len(),
        gaps.iter().filter(|g| **g > 33).count(),
        gaps.iter().max().unwrap_or(&0)
    ))
}

/// Before: pieces of 128 KB, two looks, then one in 10 s. Now: 1024 KB, three looks, then one in 5 s. In turns, so that a
/// change of the computer meanwhile hits both.
fn rows(traffic: &Traffic) -> Result<(), String> {
    let kb = ring(cpus(), &[]).kb;
    let session = |i: usize, buffer_kb| Session::recorder(&names(false)[i], Ring { buffer_kb, ..ring(cpus(), &[]) });
    let (old, new) = (session(0, 128)?, session(2, 1024)?);
    wait(&["--load".into()], Duration::from_secs(10)); // fills both
    let (before, now): (&[u64], &[u64]) = (&[900, 2_600, 10_900], &[900, 2_900, 4_500, 6_100, 10_900]);
    for flood in [false, true] {
        traffic.flood.store(flood, Relaxed);
        std::thread::sleep(Duration::from_millis(1_500));
        for (name, s, at) in [("nobody looks", &new, &[][..]), ("before", &old, before), ("now", &new, now), ("now", &new, now), ("before", &old, before)] {
            tell(format!("{{\"row_of_ten\":\"{name}\",\"flood\":{flood},{}}}", row(s, kb, at, traffic)?));
        }
    }
    traffic.flood.store(false, Relaxed);
    Ok(())
}

/// `disk --looks N`: where the time of a look goes, for two sizes of the pieces in which Windows writes the ring, on a
/// quiet disk and on one that somebody floods; and what others feel of it: small readings, and how fast the flood runs,
/// before a look and for as long during it. Then the same for a row of freezes.
pub fn disk(args: &[String]) -> Result<Vec<String>, String> {
    let looks: usize = option(args, "--looks").and_then(|s| s.parse().ok()).unwrap_or(5);
    let folder = crate::setup::Folder::new()?;
    let small = folder.file("small.etl");
    let traffic = Arc::new(Traffic::default());
    traffic.begin(small.rsplit_once('\\').map_or("", |x| x.0))?;
    for piece in [128, 1024] {
        let s = Session::recorder(&names(false)[0], Ring { buffer_kb: piece, ..ring(cpus(), args) })?;
        wait(&["--load".into()], Duration::from_secs(10)); // fills the ring
        for flood in [false, true] {
            traffic.flood.store(flood, Relaxed);
            std::thread::sleep(Duration::from_millis(1500));
            let (mut save, mut read, mut bytes, mut writes) = (vec![], vec![], 0, 0);
            let (mut before, mut during, mut mb_s) = (vec![], vec![], [0.0; 2]);
            for _ in 0..looks {
                let mine = crate::setup::Folder::new()?;
                let file = mine.file("look.etl");
                let (disk, flooded, t) = (disk_written(), traffic.flooded.load(Relaxed), Instant::now());
                bytes += s.save(&file).map_err(|e| e.text)?.bytes;
                save.push(t.elapsed().as_millis() as u64);
                writes += disk_written().zip(disk).map_or(0, |(b, a)| b.1.wrapping_sub(a.1));
                let r = Instant::now();
                let content = std::fs::read(&file).map_err(|e| e.to_string())?;
                read.push(r.elapsed().as_millis() as u64);
                drop(content);
                let took = t.elapsed();
                mb_s[1] += (traffic.flooded.load(Relaxed) - flooded) as f64 / 1_048_576.0 / took.as_secs_f64();
                during.extend(traffic.small_between(t, t + took));
                drop(mine);
                std::thread::sleep(Duration::from_millis(700)); // what we left in the queues is gone
                let (flooded, t) = (traffic.flooded.load(Relaxed), Instant::now());
                std::thread::sleep(took);
                mb_s[0] += (traffic.flooded.load(Relaxed) - flooded) as f64 / 1_048_576.0 / t.elapsed().as_secs_f64();
                before.extend(traffic.small_between(t, t + took));
            }
            let mid = |v: &mut Vec<u64>| {
                v.sort_unstable();
                [v.get(v.len() / 2), v.get(v.len() * 95 / 100), v.last()].map(|x| x.copied().unwrap_or(0))
            };
            let [save, read, before, during] = [&mut save, &mut read, &mut before, &mut during].map(mid);
            let each = |n: f64| n / looks.max(1) as f64;
            tell(format!(
                "{{\"piece_kb\":{piece},\"flood\":{flood},\"looks\":{looks},\"mb\":{:.1},\"writes_of_the_disk\":{:.0},\"save_ms\":{:?},\"read_ms\":{:?},\"small_us_without\":{before:?},\"small_us_with\":{during:?},\"flood_mb_s\":[{:.0},{:.0}]}}",
                each(bytes as f64 / 1_048_576.0),
                each(writes as f64),
                [save[0], save[2]],
                [read[0], read[2]],
                each(mb_s[0]),
                each(mb_s[1]),
            ));
        }
        traffic.flood.store(false, Relaxed);
    }
    let result = rows(&traffic);
    traffic.stop.store(true, Relaxed);
    std::thread::sleep(Duration::from_millis(300)); // so that the folder can go
    result.map(|()| vec![])
}
