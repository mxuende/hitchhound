//! Measuring ourselves: what the running program uses, and how much the recording slows other work down.
use crate::etw::{control, names, props, stats, Session, Stats};
use crate::logic::{option, ring, slowdown, Ring};
use crate::setup::find_running;
use crate::sys::*;
use crate::tables::switches;
use lagcam_core::model::Kind;
use std::mem::zeroed;
use std::process::{Command, Stdio};
use std::ptr::{null, null_mut};
use std::os::windows::fs::{FileExt, OpenOptionsExt};
use std::os::windows::process::CommandExt;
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
        ("list of programs", &|| { crate::tables::memory(false, &[]); }),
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
    type Job<'a> = dyn Fn(u32, u32) -> (f64, u64) + 'a;
    // `--parts`: which event costs most. `--run "program and arguments"`: what a real program loses.
    let line = option(args, "--run").unwrap_or_default();
    let real = |_, _| {
        let start = qpc();
        let went = Command::new("cmd.exe").raw_arg(format!("/d /s /c \"{line}\"")).stdout(Stdio::null()).stderr(Stdio::null()).status();
        assert!(went.is_ok_and(|s| s.success()), "it does not run: {line}");
        ((qpc() - start) as f64 / freq() as f64, 1)
    };
    let mut jobs: Vec<(&str, u32, usize, u8, &Job<'_>)> = vec![
        ("busy computer", BUSY, pairs, 0, &job),
        ("busy computer, without clock and network events", BUSY, pairs, 1, &job),
        ("worst case, nothing but hand-overs", 100, few, 0, &job),
    ];
    if !line.is_empty() {
        jobs = vec![(line, 0, pairs, 0, &real)];
    } else if args.iter().any(|a| a == "--parts") {
        jobs = vec![
            ("busy computer with four times as many hand-overs", BUSY / 4, pairs, 0, &job),
            ("only hand-overs, thread switches", 100, pairs, 3, &job),
            ("only hand-overs, and wake-ups", 100, pairs, 2, &job),
            ("only hand-overs, and disk and drivers", 100, pairs, 1, &job),
            ("only hand-overs, and clock and network: all", 100, pairs, 0, &job),
        ];
    }
    #[cfg(feature = "network-job")]
    jobs.push(("worst case, nothing but short network messages", 0, few, 0, &|rounds, _| talk(rounds)));
    for (name, spin, pairs, less, job) in jobs {
        let ring = Ring { less, ..ring(cpus(), &[]) };
        let mut rounds = 50;
        while line.is_empty() && job(rounds, spin).0 < 0.4 {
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
        let decides = spin == BUSY && less == 0;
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

/// `disk --looks N`: where the time of a look goes, on a quiet disk and on one that somebody floods; and what others feel of
/// it: small readings, and how fast the flood runs, before a look and for as long during it.
pub fn disk(args: &[String]) -> Result<Vec<String>, String> {
    let looks: usize = option(args, "--looks").and_then(|s| s.parse().ok()).unwrap_or(5);
    let folder = crate::setup::Folder::new()?;
    let small = folder.file("small.etl");
    let traffic = Arc::new(Traffic::default());
    traffic.begin(small.rsplit_once('\\').map_or("", |x| x.0))?;
    for piece in [ring(cpus(), args).buffer_kb] {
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
    traffic.stop.store(true, Relaxed);
    std::thread::sleep(Duration::from_millis(300)); // so that the folder can go
    Ok(vec![])
}

/// The two others of `squeeze`: `hog MB [SECONDS]` walks through so much memory for ever, or so long and then only keeps it; `victim` needs 400 MB for its pictures, 60 a second,
/// and tells every one that was late: when it should have come and by how many ms.
pub fn squeeze_part(args: &[String]) -> Result<Vec<String>, String> {
    let mb: usize = args.get(1).and_then(|s| s.parse().ok()).unwrap_or(400);
    let mut mine = vec![1u8; mb << 20];
    let mut x = 88_172_645_463_325_252u64;
    let mut touch = |n: usize| {
        for _ in 0..n {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            let i = x as usize % mine.len();
            mine[i] = mine[i].wrapping_add(1);
        }
    };
    if args.first().is_some_and(|a| a == "hog") {
        let (began, long) = (Instant::now(), args.get(2).and_then(|s| s.parse().ok()).map_or(Duration::MAX, Duration::from_secs));
        while began.elapsed() < long {
            touch(2_000);
            std::thread::sleep(Duration::from_millis(1));
        }
        std::thread::sleep(Duration::from_secs(3_600));
    }
    loop {
        let t = qpc();
        touch(64);
        let ms = (qpc() - t) * 1_000 / freq();
        if ms >= 30 {
            tell(format!("{t} {ms}"));
        }
        std::thread::sleep(Duration::from_millis(16));
    }
}

/// Does our saving hold up others who need the disk? A victim reads 64 KB somewhere on the disk again and again, past Windows' file
/// cache. In turn: nothing, a save as always, a save by a thread whose requests come after those of all others. Alone and beside
/// four others who read and write.
pub fn gently(args: &[String]) -> Result<Vec<String>, String> {
    #[link(name = "ntdll")]
    extern "system" {
        fn NtSetInformationThread(thread: *mut std::ffi::c_void, class: i32, value: *const u32, len: u32) -> i32;
    }
    // ThreadIoPriority: 0 very low, 1 low, 2 normal.
    let priority = |n: u32| unsafe { NtSetInformationThread(GetCurrentThread(), 22, &n, 4) };
    let rounds: usize = option(args, "--rounds").and_then(|s| s.parse().ok()).unwrap_or(12);
    let folder = crate::setup::Folder::new()?;
    let big = folder.file("others");
    std::fs::write(&big, vec![7u8; 1 << 30]).map_err(|e| e.to_string())?;
    let s = Session::recorder(&names(false)[0], ring(cpus(), args))?;
    let end = Arc::new(AtomicBool::new(false));
    // Something to record, so that the memory is full: threads in pairs that wake each other.
    for i in 0..cpus() as u64 {
        let ((a, b), (c, d)) = (std::sync::mpsc::channel::<()>(), std::sync::mpsc::channel::<()>());
        let end = end.clone();
        std::thread::spawn(move || while !end.load(Relaxed) && a.send(()).is_ok() && d.recv().is_ok() { std::thread::sleep(Duration::from_micros(200 + i)) });
        std::thread::spawn(move || while b.recv().is_ok() && c.send(()).is_ok() {});
    }
    type Times = Arc<Mutex<Vec<u64>>>;
    // Reads, or also writes, `size` bytes at random places until told to stop, and says how many microseconds each took.
    let worker = |seed: u64, size: usize, go: Arc<AtomicBool>, times: Times| {
        let big = big.clone();
        std::thread::spawn(move || {
            let Ok(f) = std::fs::OpenOptions::new().read(true).write(true).custom_flags(FILE_FLAG_NO_BUFFERING | FILE_FLAG_WRITE_THROUGH).open(big) else { return };
            let mut room = vec![0u8; size + 4096];
            let from = room.as_ptr().align_offset(4096);
            let mut x = 88_172_645_463_325_252u64 + seed;
            while go.load(Relaxed) {
                x ^= x << 13;
                x ^= x >> 7;
                x ^= x << 17;
                let (at, part, t) = ((x % 1023) << 20, &mut room[from..from + size], qpc());
                let _ = if seed > 0 && x >> 40 & 1 == 0 { f.seek_write(part, at) } else { f.seek_read(part, at) };
                if seed == 0 {
                    times.lock().unwrap_or_else(|e| e.into_inner()).push((qpc() - t) * 1_000_000 / freq());
                    std::thread::sleep(Duration::from_millis(5));
                }
            }
        })
    };
    std::thread::sleep(Duration::from_secs(12));
    for others in [0u64, 4] {
        let (go, times) = (Arc::new(AtomicBool::new(true)), Times::default());
        let threads: Vec<_> = (0..=others).map(|i| worker(i, if i == 0 { 64 << 10 } else { 1 << 20 }, go.clone(), times.clone())).collect();
        std::thread::sleep(Duration::from_secs(2));
        let ways = ["nothing", "as always", "after all others"];
        let mut all = vec![[Vec::new(), Vec::new(), Vec::new()]; 3];
        let mut said = 0;
        for round in 0..rounds {
            for k in 0..3 {
                let which = (k + round) % 3;
                let look = crate::setup::Folder::new()?;
                times.lock().unwrap_or_else(|e| e.into_inner()).clear();
                let from = qpc();
                if which > 0 {
                    if which == 2 {
                        said = priority(1);
                    }
                    let saved = s.save(&look.file("look.etl"));
                    priority(2);
                    saved.map_err(|e| e.text)?;
                    all[which][0].push((qpc() - from) * 1_000 / freq());
                }
                std::thread::sleep(Duration::from_millis(2_500));
                let mine = std::mem::take(&mut *times.lock().unwrap_or_else(|e| e.into_inner()));
                all[which][1].push(mine.iter().max().unwrap_or(&0) / 1_000);
                // A program that needs twenty such pieces one after the other: how long at worst?
                all[which][2].push(mine.windows(20).map(|w| w.iter().sum::<u64>() / 1_000).max().unwrap_or(0));
            }
        }
        go.store(false, Relaxed);
        for t in threads {
            let _ = t.join();
        }
        for (way, [save, one, twenty]) in ways.iter().zip(&mut all) {
            [&mut *save, &mut *one, &mut *twenty].into_iter().for_each(|v| v.sort_unstable());
            tell(format!("{{\"others\":{others},\"saving\":\"{way}\",\"windows_said\":{said},\"save_ms\":{save:?},\"longest_read_ms\":{one:?},\"twenty_reads_ms\":{twenty:?}}}"));
        }
    }
    end.store(true, Relaxed);
    std::thread::sleep(Duration::from_millis(300));
    Ok(vec![])
}

/// How long does it take to read our own file back while the disk is full of other requests? In turn as one file and in parts at once,
/// each time a fresh recording, because Windows may still have the last one in memory.
pub fn readback(args: &[String]) -> Result<Vec<String>, String> {
    let rounds: usize = option(args, "--rounds").and_then(|s| s.parse().ok()).unwrap_or(12);
    static END: AtomicBool = AtomicBool::new(false);
    let folder = crate::setup::Folder::new()?;
    let big = folder.file("others");
    std::fs::write(&big, vec![7u8; 1 << 30]).map_err(|e| e.to_string())?;
    let s = Session::recorder(&names(false)[0], ring(cpus(), args))?;
    for i in 0..cpus() as u64 {
        let ((a, b), (c, d)) = (std::sync::mpsc::channel::<()>(), std::sync::mpsc::channel::<()>());
        std::thread::spawn(move || while !END.load(Relaxed) && a.send(()).is_ok() && d.recv().is_ok() { std::thread::sleep(Duration::from_micros(200 + i)) });
        std::thread::spawn(move || while b.recv().is_ok() && c.send(()).is_ok() {});
    }
    std::thread::sleep(Duration::from_secs(12));
    let mut all = [[Vec::new(), Vec::new()], [Vec::new(), Vec::new()]];
    for (k, load) in [(0, 0), (1, 32)] {
        let go = Arc::new(AtomicBool::new(true));
        let others: Vec<_> = (0..load).map(|i| {
            let (go, big) = (go.clone(), big.clone());
            std::thread::spawn(move || {
                let Ok(f) = std::fs::OpenOptions::new().read(true).write(true).custom_flags(FILE_FLAG_NO_BUFFERING | FILE_FLAG_WRITE_THROUGH).open(big) else { return };
                let mut room = vec![0u8; (1 << 20) + 4096];
                let from = room.as_ptr().align_offset(4096);
                let mut x = 88_172_645_463_325_252u64 + i;
                while go.load(Relaxed) {
                    x ^= x << 13;
                    x ^= x >> 7;
                    x ^= x << 17;
                    let (at, part) = ((x % 1023) << 20, &mut room[from..from + (1 << 20)]);
                    let _ = if x >> 40 & 1 == 0 { f.seek_read(part, at) } else { f.seek_write(part, at) };
                }
            })
        }).collect();
        std::thread::sleep(Duration::from_secs(2));
        for round in 0..rounds {
            let part = crate::setup::Folder::new()?;
            let file = part.file("look.etl");
            s.save(&file).map_err(|e| e.text)?;
            let t = Instant::now();
            let n = if round % 2 == 0 { std::fs::read(&file) } else { crate::setup::read_all(&file) }.map_err(|e| e.to_string())?;
            all[k][round % 2].push(t.elapsed().as_millis());
            if round % 2 == 1 && std::fs::read(&file).ok() != Some(n) {
                return Err("the parts do not make the file".into());
            }
        }
        go.store(false, Relaxed);
        others.into_iter().for_each(|o| drop(o.join()));
    }
    END.store(true, Relaxed);
    Ok(vec![format!("{{\"readback\":\"ms, disk idle then full; [one after the other], [all parts at once]\",\"idle\":{:?},\"full\":{:?}}}", all[0], all[1])])
}

/// Can we stop the recording in the bad moment and save it a minute later? A thread notes when it wakes up, every 10 ms. Three times:
/// saved at once; events off, a minute of work by others, then saved; and the same minute with the events on, where nothing of it may
/// be left (otherwise the second one proves nothing).
pub fn hold(args: &[String]) -> Result<Vec<String>, String> {
    let wait: u64 = option(args, "--seconds").and_then(|s| s.parse().ok()).unwrap_or(60);
    static END: AtomicBool = AtomicBool::new(false);
    let marks = Arc::new(Mutex::new(Vec::<u64>::new()));
    let (m, (tid_to, tid)) = (marks.clone(), std::sync::mpsc::channel());
    std::thread::spawn(move || {
        let _ = tid_to.send(unsafe { GetCurrentThreadId() });
        while !END.load(Relaxed) {
            std::thread::sleep(Duration::from_millis(10));
            m.lock().unwrap_or_else(|e| e.into_inner()).push(qpc());
        }
    });
    let tid = tid.recv().map_err(|e| e.to_string())?;
    // Work of others: pairs of threads that wake each other all the time, so that the ring goes round in a few seconds.
    for _ in 0..cpus() {
        let ((a, b), (c, d)) = (std::sync::mpsc::channel::<()>(), std::sync::mpsc::channel::<()>());
        std::thread::spawn(move || while !END.load(Relaxed) && a.send(()).is_ok() && d.recv().is_ok() {});
        std::thread::spawn(move || while b.recv().is_ok() && c.send(()).is_ok() {});
    }
    for (what, off, seconds) in [("saved at once", false, 0), ("off, saved later", true, wait), ("on, saved later", false, wait)] {
        let s = Session::recorder(&names(false)[0], ring(cpus(), args))?;
        std::thread::sleep(Duration::from_secs(4));
        let before = s.events().map_err(why)?;
        let (free, at) = (free_memory().0, qpc());
        if off {
            s.set_events(&[0; 8]).map_err(why)?;
        }
        let done = qpc();
        std::thread::sleep(Duration::from_secs(seconds));
        let free_after = free_memory().0;
        let folder = crate::setup::Folder::new()?;
        let file = folder.file("look.etl");
        let until = now_file_time();
        let saved = s.save(&file).map_err(|e| e.text)?;
        let bytes = std::fs::read(&file).map_err(|e| e.to_string())?;
        let r = crate::explain::open(&bytes, &crate::tables::known(until), [0, saved.stats.lost], None)?.r;
        let t = |q: u64| r.ns(q) as f64 / 1e6;
        let woke: Vec<f64> = r.trace.events.iter().filter_map(|e| matches!(e.kind, Kind::Switch { next, .. } if next == tid).then_some(e.t as f64 / 1e6)).collect();
        let marks = marks.lock().unwrap_or_else(|e| e.into_inner());
        // The last second before the end of the recording, as it was planned.
        let mine: Vec<f64> = marks.iter().filter(|m| **m < at && **m + freq() > at).map(|m| t(*m)).collect();
        let mut apart: Vec<f64> = mine.iter().map(|m| woke.iter().map(|w| m - w).filter(|d| *d >= 0.0).fold(f64::MAX, f64::min)).collect();
        apart.sort_by(f64::total_cmp);
        let found = apart.iter().filter(|d| **d < 1.0).count();
        let after = r.trace.events.iter().filter(|e| e.t as f64 / 1e6 > t(done)).count();
        let ends = |e: Option<&lagcam_core::model::Event>| e.map_or(0.0, |e| e.t as f64 / 1e6 - t(at));
        // And does it go on afterwards?
        let again = if off { s.set_events(&before).map_err(why)?; std::thread::sleep(Duration::from_secs(1)); s.events().map_err(why)? == before } else { true };
        tell(format!(
            "{{\"hold\":\"{what}\",\"seconds\":{seconds},\"call_us\":{},\"marks\":{},\"found\":{found},\"apart_ms\":{:.3?},\"first_ms\":{:.0},\"last_ms\":{:.0},\"events\":{},\"events_after\":{after},\"mb\":{},\"lost\":{},\"free_mb\":{:?},\"events_on_again\":{again}}}",
            (done - at) * 1_000_000 / freq(), mine.len(), [apart.first(), apart.get(apart.len() / 2), apart.last()], ends(r.trace.events.first()), ends(r.trace.events.last()), r.trace.events.len(), saved.bytes >> 20, r.trace.lost, [free >> 20, free_after >> 20]
        ));
    }
    END.store(true, Relaxed);
    Ok(vec![])
}

/// What the victim of `squeeze` tells: when a picture should have come, and by how many ms it was late.
fn lateness(victim: &mut std::process::Child) -> Arc<Mutex<Vec<(u64, u64)>>> {
    let late = Arc::new(Mutex::new(Vec::new()));
    if let Some(o) = victim.stdout.take() {
        let late = late.clone();
        std::thread::spawn(move || {
            for l in std::io::BufRead::lines(std::io::BufReader::new(o)).map_while(Result::ok) {
                if let Some((Ok(t), Ok(ms))) = l.split_once(' ').map(|(t, ms)| (t.parse(), ms.parse())) {
                    late.lock().unwrap_or_else(|e| e.into_inner()).push((t, ms));
                }
            }
        });
    }
    late
}

/// Memory was short and is no longer: is it too early to look? A big program fills the memory for 30 s; then it ends, or stops
/// and keeps what it has. The next 30 s count, in turn without a look, with one as soon as our rule allows it, and with one after 20 s.
fn squeeze_after(args: &[String], rounds: usize, mb: u64) -> Result<Vec<String>, String> {
    const FULL_S: u64 = 30;
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let part = |a: &[&str]| Command::new(&exe).arg("squeeze-part").args(a).stdin(Stdio::null()).stdout(Stdio::piped()).spawn().map_err(|e| e.to_string());
    let mut victim = part(&["victim"])?;
    let late = lateness(&mut victim);
    let s = Session::recorder(&names(false)[0], ring(cpus(), args))?;
    let events = s.events().map_err(why)?;
    let ways = ["no look", "by the rule", "after 20 s"];
    for round in 0..rounds {
        for k in 0..if args.iter().any(|a| a == "--ends") { 3 } else { 6 } {
            let (way, ends) = (ways[(k + round) % 3], k < 3);
            let mut shortage = crate::logic::Shortage::default();
            let mut short = |t: Instant| {
                let (free, total) = free_memory();
                shortage.add(t.elapsed().as_millis() as u64, crate::tables::written_out(), free, total)
            };
            let mut hog = part(&["hog", &mb.to_string(), &FULL_S.to_string()])?;
            let began = Instant::now();
            // While it goes on the rule must not say that all is well.
            let (mut said, mut signs) = (Vec::new(), Vec::new());
            let mut written = crate::tables::written_out();
            for n in 1..=FULL_S {
                std::thread::sleep((began + Duration::from_secs(n)).saturating_duration_since(Instant::now()));
                said.push(short(began));
                let now = crate::tables::written_out();
                signs.push((free_memory().0 >> 20, now.wrapping_sub(std::mem::replace(&mut written, now)), *said.last().unwrap_or(&true) as u8));
            }
            tell(format!("{{\"free_mb_and_pages_written_and_short\":\"{}\"}}", signs.iter().map(|s| format!("{} {} {}", s.0, s.1, s.2)).collect::<Vec<_>>().join(", ")));
            let calm = said.iter().skip_while(|s| !**s).filter(|s| !**s).count();
            let full = free_memory().0 >> 20;
            s.set_events(&[0; 8]).map_err(why)?;
            if ends {
                let _ = (hog.kill(), hog.wait());
            }
            let from = qpc();
            let (mut looked, mut save_ms, mut free) = (None, 0, Vec::new());
            for n in 0..30 {
                std::thread::sleep(Duration::from_millis((n * 1_000u64).saturating_sub((qpc() - from) * 1_000 / freq())));
                let still = short(began);
                free.push(free_memory().0 >> 20);
                if looked.is_none() && (way == ways[1] && !still || way == ways[2] && n >= 20) {
                    looked = Some(n);
                    let folder = crate::setup::Folder::new()?;
                    let (file, t) = (folder.file("look.etl"), qpc());
                    s.save(&file).map_err(|e| e.text)?;
                    save_ms = (qpc() - t) * 1_000 / freq();
                    let _ = Command::new(&exe).args(["explain", &file]).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status();
                }
            }
            let to = from + 30 * freq();
            std::thread::sleep(Duration::from_millis(500));
            let at = |t: u64| t.saturating_sub(from) * 1_000 / freq();
            let mine: Vec<_> = late.lock().unwrap_or_else(|e| e.into_inner()).iter().filter(|l| l.0 >= from && l.0 < to).map(|l| (at(l.0), l.1)).collect();
            tell(format!(
                "{{\"after\":\"{way}\",\"it\":\"{}\",\"looked_after_s\":{},\"save_ms\":{save_ms},\"calm_while_full\":{calm},\"free_mb_full_and_after_1_5_29_s\":{:?},\"late_ms\":{},\"freezes_at_and_ms\":{:?}}}",
                if ends { "ends" } else { "keeps it" },
                looked.map_or("null".into(), |n| n.to_string()),
                [full, free[1], free[5], free[29]],
                mine.iter().map(|l| l.1).sum::<u64>(),
                mine.iter().filter(|l| l.1 >= 200).collect::<Vec<_>>()
            ));
            s.set_events(&events).map_err(why)?;
            let _ = (hog.kill(), hog.wait());
            std::thread::sleep(Duration::from_secs(3));
        }
    }
    let _ = (victim.kill(), victim.wait());
    Ok(vec![])
}

/// Does a look cause the next freeze when memory is short? Blocks of 20 s in turn: no look; looks as they were allowed in a row of
/// freezes (three close together, then one in 5 s); and one look, as it is now when memory is short. With `--parts`: what of a look
/// costs most? Every 5 s only the saving, only the helper (it reads one and the same old file), or both.
pub fn squeeze(args: &[String]) -> Result<Vec<String>, String> {
    let rounds: usize = option(args, "--rounds").and_then(|s| s.parse().ok()).unwrap_or(12);
    let left: u64 = option(args, "--left-mb").and_then(|s| s.parse().ok()).unwrap_or(700);
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let total = free_memory().1 >> 20;
    let part = |a: &[&str]| Command::new(&exe).arg("squeeze-part").args(a).stdin(Stdio::null()).stdout(Stdio::piped()).spawn().map_err(|e| e.to_string());
    if args.iter().any(|a| a == "--after") {
        return squeeze_after(args, rounds, total - left);
    }
    let mut victim = part(&["victim"])?;
    let late = lateness(&mut victim);
    let s = Session::recorder(&names(false)[0], ring(cpus(), args))?;
    std::thread::sleep(Duration::from_secs(5));
    // By which sign do we know that memory is short? First as it is with room for all, and while a big program reads its files.
    let sign = |what: &str| {
        let a = crate::tables::pressure();
        std::thread::sleep(Duration::from_secs(10));
        let b = crate::tables::pressure();
        tell(format!("{{\"sign\":\"{what}\",\"total_mb\":{total},\"available_mb\":{},\"promised_mb\":{},\"pages_read_per_s\":{},\"pages_written_out_per_s\":{}}}", b[0], b[1], b[2].wrapping_sub(a[2]) / 10, b[3].wrapping_sub(a[3]) / 10));
    };
    sign("nothing going on");
    let mut busy = Command::new("cmd").args(["/c", "dir", "/s", "/b", "C:\\Program Files"]).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().map_err(|e| e.to_string())?;
    let compiler = Command::new("rustc").arg("--version").stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status();
    sign(if compiler.is_ok() { "files listed, a compiler started" } else { "files listed" });
    let _ = (busy.kill(), busy.wait());
    let mut hog = part(&["hog", &(total - left).to_string()])?;
    sign("memory fills up");
    std::thread::sleep(Duration::from_secs(30)); // until the memory is full
    sign("memory is full");
    let old = crate::setup::Folder::new()?;
    let old_file = old.file("old.etl");
    s.save(&old_file).map_err(|e| e.text)?;
    let look = |saves: &mut Vec<u64>, save: bool, help: bool| -> Result<(), String> {
        let folder = crate::setup::Folder::new()?;
        let (file, t) = (folder.file("look.etl"), qpc());
        if save {
            s.save(&file).map_err(|e| e.text)?;
            saves.push((qpc() - t) * 1_000 / freq());
        }
        if help {
            let _ = Command::new(&exe).args(["explain", if save { &file } else { &old_file }]).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status();
        }
        Ok(())
    };
    type Plan = (&'static str, &'static [u64], bool, bool);
    const HELD: &str = "events off, nothing saved";
    let events = s.events().map_err(why)?;
    let every: &[u64] = &[0, 5_000, 10_000, 15_000];
    let rows: [Plan; 4] = [("no look", &[], true, true), (HELD, &[0], false, false), ("three close together, then one in 5 s", &[0, 1_500, 3_000, 5_000, 10_000, 15_000], true, true), ("one", &[0], true, true)];
    let parts: [Plan; 4] = [("no look", &[], true, true), ("only saving", every, true, false), ("only the helper", every, false, true), ("both", every, true, true)];
    let plans: &[Plan] = if args.iter().any(|a| a == "--parts") { &parts } else { &rows };
    let mut all = vec![Vec::<[f64; 3]>::new(); plans.len()];
    let (mut saves, mut soon, mut free, mut held_ms) = (Vec::new(), [0u64; 2], Vec::new(), Vec::new());
    for round in 0..rounds {
        for i in 0..plans.len() {
            let which = (i + round) % plans.len();
            let (from, mut looks) = (qpc(), vec![]);
            for at in plans[which].1 {
                let gone = (qpc() - from) * 1_000 / freq();
                std::thread::sleep(Duration::from_millis(at.saturating_sub(gone)));
                looks.push(qpc());
                if plans[which].0 == HELD {
                    s.set_events(&[0; 8]).map_err(why)?;
                    let kept = (crate::tables::memory(true, &[]), crate::logic::known_text(&crate::tables::known(now_file_time())));
                    std::hint::black_box(&kept);
                    held_ms.push((qpc() - looks[0]) * 1_000 / freq());
                    continue;
                }
                look(&mut saves, plans[which].2, plans[which].3)?;
            }
            let gone = (qpc() - from) * 1_000 / freq();
            std::thread::sleep(Duration::from_millis(20_000u64.saturating_sub(gone)));
            free.push(free_memory().0 >> 20);
            if plans[which].0 == HELD {
                s.set_events(&events).map_err(why)?; // the real program does this when memory is back
            }
            let to = from + 20 * freq();
            let mine: Vec<_> = late.lock().unwrap_or_else(|e| e.into_inner()).iter().copied().filter(|l| l.0 >= from && l.0 < to).collect();
            let long = mine.iter().filter(|l| l.1 >= 200);
            for l in long.clone() {
                soon[looks.iter().any(|k| l.0 + l.1 * freq() / 1_000 > *k && l.0 < k + freq()) as usize] += 1;
            }
            all[which].push([long.count() as f64, mine.iter().map(|l| l.1).sum::<u64>() as f64, mine.iter().map(|l| l.1).max().unwrap_or(0) as f64]);
        }
    }
    let _ = (hog.kill(), victim.kill(), hog.wait(), victim.wait());
    drop(s);
    std::thread::sleep(Duration::from_secs(2));
    sign("the big one is gone");
    let sum = |v: &[f64]| (v.iter().sum::<f64>() / v.len() as f64, crate::logic::spread(v));
    for (which, blocks) in all.iter().enumerate() {
        let of = |k: usize| blocks.iter().map(|b| b[k]).collect::<Vec<_>>();
        let more = |k: usize| sum(&blocks.iter().zip(&all[0]).map(|(b, none)| b[k] - none[k]).collect::<Vec<_>>());
        tell(format!(
            "{{\"plan\":\"{}\",\"blocks\":{},\"freezes_a_minute\":{:.2},\"freezes_in_each_block\":{:?},\"late_ms_together\":{:.0},\"longest_ms\":{:.0},\"more_freezes_than_without\":{:.2?},\"more_ms_than_without\":{:.0?}}}",
            plans[which].0, blocks.len(), 3.0 * sum(&of(0)).0, of(0), sum(&of(1)).0, of(2).iter().copied().fold(0.0, f64::max), more(0), more(1)
        ));
    }
    saves.sort_unstable();
    free.sort_unstable();
    tell(format!("{{\"held_ms\":{held_ms:?}}}"));
    tell(format!("{{\"freezes_away_from_a_look_and_within_1_s_of_it\":{soon:?},\"save_ms\":{:?},\"free_mb\":{:?}}}", [saves.first(), saves.get(saves.len() / 2), saves.last()], [free.first(), free.last()]));
    Ok(vec![])
}
