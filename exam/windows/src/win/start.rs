//! Programs that have just been opened. Whoever starts reads its own files from the disk, page by
//! page, and that looks like memory coming back after a shortage although nothing was short.

use super::cast::{from_start, note, Orders, Play};
use super::sys::*;
use super::victim::{pump, rest, to_front, window};
use crate::json::Json;
use crate::plan::*;
use windows_sys::Win32::UI::WindowsAndMessaging::GetForegroundWindow;

/// Size of the file a starting program reads, in MB: enough for more than a second on a fast disk.
const LIBRARY_MB: usize = 256;
/// The same for each of the two that start beside it.
const BESIDE_MB: usize = 128;
/// Where 64 pages come sooner than this, those two pause after each 64. At full speed on such a disk
/// they made the third one's start 1.7 times as long, with a pause of 5 ms still 1.4 to 1.6 times, and
/// then it was not its own fault any more.
const QUICK_MS: f64 = 4.0;
const PAUSE_MS: u32 = 15;
const PAGE: usize = 4096;
/// The new window stays this long after its first answer.
const STAY_MS: f64 = 5_000.0;
/// How many files the scanner goes through, and how large each is.
const SCANNED: u32 = 600;
const SCANNED_BYTES: usize = 64 << 10;

/// A program library with nothing but noise in it, as Windows accepts it. Written past the file
/// cache, so that nothing of it is in memory yet.
fn make_library(path: &str, size_mb: usize) -> Result<(), String> {
    let f = open(path, Open::Direct)?;
    let mut b = Block::new(1 << 20).ok_or("no memory")?;
    let mut r = crate::rng::Rng::new(7);
    b.bytes().chunks_mut(8).for_each(|c| c.copy_from_slice(&r.next().to_le_bytes()));
    for mb in 1..size_mb as u64 {
        if !write_at(&f, mb << 20, b.bytes()) {
            return Err(last_error("a library could not be written"));
        }
    }
    b.bytes()[..PAGE].copy_from_slice(&head(((size_mb << 20) - PAGE) as u32));
    write_at(&f, 0, b.bytes()).then_some(()).ok_or_else(|| last_error("a library could not be written"))
}

/// The first page of a 64-bit library with one section of `size` bytes right behind it.
fn head(size: u32) -> [u8; PAGE] {
    let mut h = [0u8; PAGE];
    let mut put = |at: usize, bytes: &[u8]| h[at..at + bytes.len()].copy_from_slice(bytes);
    put(0, b"MZ");
    put(0x3C, &0x80u32.to_le_bytes());
    put(0x80, b"PE\0\0");
    put(0x84, &(if cfg!(target_arch = "aarch64") { 0xAA64u16 } else { 0x8664 }).to_le_bytes());
    put(0x86, &1u16.to_le_bytes()); // one section
    put(0x94, &240u16.to_le_bytes()); // length of the next part
    put(0x96, &0x2022u16.to_le_bytes()); // a library
    let next = 0x98;
    put(next, &0x20Bu16.to_le_bytes());
    put(next + 4, &size.to_le_bytes());
    put(next + 20, &(PAGE as u32).to_le_bytes());
    put(next + 24, &0x1_8000_0000u64.to_le_bytes());
    put(next + 32, &(PAGE as u32).to_le_bytes());
    put(next + 36, &(PAGE as u32).to_le_bytes());
    // Windows on ARM takes only what is made for 6.2 or later and may be put anywhere in memory.
    let arm = cfg!(target_arch = "aarch64");
    for version in [next + 40, next + 48] {
        put(version, &6u16.to_le_bytes());
        put(version + 2, &(if arm { 2u16 } else { 0 }).to_le_bytes());
    }
    put(next + 56, &(size + PAGE as u32).to_le_bytes());
    put(next + 60, &(PAGE as u32).to_le_bytes());
    put(next + 68, &2u16.to_le_bytes());
    put(next + 70, &(if arm { 0x160u16 } else { 0x100 }).to_le_bytes());
    put(next + 72, &(1u64 << 20).to_le_bytes());
    put(next + 80, &4096u64.to_le_bytes());
    put(next + 88, &(1u64 << 20).to_le_bytes());
    put(next + 96, &4096u64.to_le_bytes());
    put(next + 108, &16u32.to_le_bytes());
    let section = next + 240;
    put(section, b".text\0\0\0");
    for (n, x) in [size, PAGE as u32, size, PAGE as u32].into_iter().enumerate() {
        put(section + 8 + 4 * n, &x.to_le_bytes());
    }
    put(section + 36, &0x6000_0020u32.to_le_bytes());
    h
}

/// Uses the pages of a library here and there, as a program does that starts. `after` hears after
/// every 64th page how many it were and says whether to go on.
fn use_library(path: &str, mut after: impl FnMut(usize) -> bool) -> Result<(), String> {
    let size = std::fs::metadata(path).map_err(|e| e.to_string())?.len() as usize;
    let all = Mapped::program(&open_to_read(path)?, size)?;
    let pages = size / PAGE;
    let mut sum = 0u8;
    // 7919 is prime.
    for n in 0..pages {
        if n % 64 == 0 && !after(n) {
            break;
        }
        sum = sum.wrapping_add(all.bytes()[n * 7919 % pages * PAGE]);
    }
    std::hint::black_box(sum);
    Ok(())
}

/// `start WHAT ...`: what a program does that has just been opened.
pub fn run(args: &[String]) {
    let arg = |n: usize| args.get(n).map_or("", String::as_str);
    let number = |n: usize| arg(n).parse::<i64>().unwrap_or(0);
    let done = match arg(0) {
        // One without a window: reads its library until `end`.
        "beside" => {
            let mut last = qpc();
            use_library(arg(1), |n| {
                if n > 0 && ms(qpc() - last) < QUICK_MS {
                    sleep_ms(PAUSE_MS);
                }
                last = qpc();
                last < number(2)
            })
        }
        // One with a window that does not answer while it reads `pages` pages.
        "window" => in_a_window(arg(1), || use_library(arg(2), |n| (n as i64) < number(3))),
        // One with a window that does not answer while it waits for a file in a network folder.
        "folder" => in_a_window(arg(1), || if number(3) == 0 { Ok(()) } else { ask_folder(arg(2)) }),
        _ => Err("unknown".into()),
    };
    if let Err(e) = done {
        // Nobody reads its output; whoever started it looks here.
        let _ = std::fs::write(format!("{}.trouble", arg(1)), e);
    }
}

/// Shows a window, does something for too long in its only thread, and writes to `out` from when
/// to when it did not answer.
fn in_a_window(out: &str, act: impl FnOnce() -> Result<(), String>) -> Result<(), String> {
    let w = window("arena start", "ArenaStart", true)?;
    to_front(w);
    let shown = qpc();
    while ms(qpc() - shown) < 60.0 {
        pump();
        rest(10.0);
    }
    pump();
    let front = unsafe { GetForegroundWindow() } == w;
    let from = qpc();
    let done = act();
    pump();
    let to = qpc();
    std::fs::write(out, format!("{from} {to} {}", i64::from(front))).map_err(|e| e.to_string())?;
    while ms(qpc() - to) < STAY_MS {
        pump();
        rest(16.0);
    }
    done
}

/// Asks for a file in a folder on a computer that does not exist, and waits until Windows gives up.
/// Nothing here may end the wait earlier: then the program would really have waited for itself.
fn ask_folder(path: &str) -> Result<(), String> {
    if open_to_read(path).is_ok() {
        return Err("the dead folder answered".into());
    }
    Ok(())
}

fn exe() -> Result<String, String> {
    Ok(std::env::current_exe().map_err(|e| e.to_string())?.display().to_string())
}

/// The long-running program that opens the others: not frozen itself. What it says about a freeze
/// is what the opened program measured.
pub fn launcher(o: &Orders) -> Result<Box<dyn FnMut(usize, i64)>, String> {
    let o = o.clone();
    let child = format!("{}\\{}.exe", o.dir, o.plan.exe(Role::Child));
    let library = |n: usize| format!("{}\\{}{n}.dll", o.dir, o.plan.object(5));
    let folder = o.plan.cause == Cause::DeadFolder;
    let mut jobs = Vec::new();
    if folder {
        // 192.0.2.x belongs to nobody, by agreement (RFC 5737). Every time another one: Windows
        // remembers for a while who did not answer.
        let first = o.plan.seed % 97;
        jobs.extend((0..o.plan.stalls.len() as u64).map(|n| {
            let path = format!("\\\\192.0.2.{}\\{}\\{}.txt", 20 + first * 2 + n, o.plan.object(6), o.plan.object(7));
            (format!("folder \"{{}}\" \"{path}\" {}", i64::from(!o.silent)), 0.0)
        }));
    } else {
        // How long an undisturbed start takes for how many pages, on this disk.
        let trial = library(99);
        make_library(&trial, LIBRARY_MB)?;
        let mut times = Vec::new();
        let t = qpc();
        use_library(&trial, |_| {
            times.push(ms(qpc() - t));
            ms(qpc() - t) < 1_600.0
        })?;
        note(&format!("undisturbed: {} pages in {:.0} ms", (times.len() - 1) * 64, times.last().unwrap_or(&0.0)));
        for (n, s) in o.plan.stalls.iter().enumerate() {
            make_library(&library(n), LIBRARY_MB)?;
            let steps = times.iter().position(|t| *t >= f64::from(s.hold_ms)).unwrap_or(times.len() - 1);
            jobs.push((format!("window \"{{}}\" \"{}\" {}", library(n), if o.silent { 0 } else { steps * 64 }), times[steps]));
        }
    }
    Ok(Box::new(move |i, _| {
        let Some((words, alone)) = jobs.get(i).cloned() else { return };
        let (out, child, silent) = (o.file(&format!("{}{i}", o.plan.object(8))), child.clone(), o.silent);
        std::thread::spawn(move || {
            let pid = run_program(&child, &format!("start {}", words.replace("{}", &out)), 0, 60_000);
            println!("{}", Json::obj([("children", Json::Arr(pid.iter().map(|p| i64::from(*p).into()).collect()))]));
            if let Ok(e) = std::fs::read_to_string(format!("{out}.trouble")) {
                note(&format!("start {}: {e}", i + 1));
            }
            let text = std::fs::read_to_string(&out).unwrap_or_default();
            let mut times = text.split(' ').filter_map(|t| t.parse::<i64>().ok());
            let (Some(from), Some(to)) = (times.next(), times.next()) else {
                return note(&format!("start {} did not come to its end", i + 1));
            };
            let took = ms(to - from);
            let alone = if silent { 0.0 } else { alone };
            if alone > 0.0 {
                note(&format!("start {}: {took:.0} ms, undisturbed {alone:.0}", i + 1));
            }
            println!("{}", Json::obj([("planned", i.into()), ("from_qpc", from.into()), ("to_qpc", to.into()), ("ms", took.into()), ("in_front", (times.next() == Some(1)).into()), ("alone_ms", alone.into())]));
        });
    }))
}

/// Opens itself twice at every planned moment; both read their own library until the freeze is over.
pub fn beside(o: Orders) -> Result<Play, String> {
    let library = |n: usize| format!("{}\\{}{n}.dll", o.dir, o.plan.object(9));
    for n in 0..2 * o.plan.stalls.len() {
        make_library(&library(n), BESIDE_MB)?;
    }
    let files: Vec<String> = (0..2 * o.plan.stalls.len()).map(library).collect();
    let exe = exe()?;
    Ok(from_start(move |start| {
        for (s, two) in o.plan.stalls.iter().zip(files.chunks(2)) {
            sleep_until(start + ticks(f64::from(s.at_ms)));
            // A dead folder takes much longer than a start.
            let end = start + ticks(f64::from(s.at_ms + 2 * LEAD_MS + s.hold_ms.min(1_400)) + 200.0);
            let open = |f: &String| {
                let (exe, words) = (exe.clone(), format!("start beside \"{f}\" {end}"));
                std::thread::spawn(move || drop(run_program(&exe, &words, 0, 10_000)))
            };
            let opened: Vec<_> = two.iter().map(open).collect();
            // The proof for or against a shortage.
            let mut least = u64::MAX;
            while qpc() < end {
                least = least.min(memory_mb().1);
                sleep_ms(20);
            }
            opened.into_iter().for_each(|t| drop(t.join()));
            note(&format!("free at least {least} of {} MB", memory_mb().0));
        }
    }))
}

/// Reads one file after the other, as a scanner does, around every planned moment.
pub fn scanner(o: Orders) -> Result<Play, String> {
    let file = |n: u32| format!("{}\\{}{n}.dat", o.dir, o.plan.object(10));
    let mut b = Block::new(SCANNED_BYTES).ok_or("no memory")?;
    for n in 0..SCANNED {
        b.bytes().fill(n as u8);
        write_at(&open(&file(n), Open::Direct)?, 0, b.bytes());
    }
    let files: Vec<String> = (0..SCANNED).map(file).collect();
    Ok(from_start(move |start| {
        for s in &o.plan.stalls {
            sleep_until(start + ticks(f64::from(s.at_ms) - 500.0));
            let end = start + ticks(f64::from(s.at_ms + 2 * LEAD_MS + s.hold_ms) + 200.0);
            let (began, mut n) = (qpc(), 0u32);
            for f in files.iter().cycle() {
                if qpc() >= end {
                    break;
                }
                if let Ok(f) = open(f, Open::Direct) {
                    read_at(&f, 0, b.bytes());
                }
                std::hint::black_box(b.bytes().iter().fold(0u8, |a, x| a.wrapping_mul(31) ^ x));
                n += 1;
                // It leaves the disk to others now and then, as scanners do.
                sleep_ms(2);
            }
            note(&format!("scanned {:.0} files a second", f64::from(n) / ms(qpc() - began) * 1000.0));
        }
    }))
}
