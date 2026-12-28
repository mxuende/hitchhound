//! Can a page that came out of the swap file be told from all others? Workflow `waits`, job `pages`.
//! pages [rounds]
//! pages --rest [minutes]: programs that rest for a long time while others work and nobody is short of memory: what is gone then?
//! pages --squeezed [rounds]: how does memory look that Windows only compressed? Against everything else that keeps a program busy.
//!
//! The truth comes from the address, not from a name: memory that a program allocated for itself can only come back from the
//! swap file (or from compressed memory), a page of a mapped file only from that file.
#[cfg(not(windows))]
fn main() {
    println!("Windows only");
}

#[cfg(windows)]
fn main() {
    real::main()
}

#[cfg(windows)]
mod real {
    use lagcam_core::model::{Kind, Off, Waker};
    use std::collections::{BTreeMap, HashMap, HashSet};
    use std::io::{BufRead, BufReader, Write};
    use std::os::windows::io::{AsRawHandle, FromRawHandle};
    use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
    use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
    use std::time::{Duration, Instant};

    #[link(name = "kernel32")]
    extern "system" {
        fn GetCurrentThreadId() -> u32;
        fn GlobalMemoryStatusEx(to: *mut [u64; 8]) -> i32;
        fn VirtualAlloc(at: usize, len: usize, how: u32, protect: u32) -> *mut u8;
        fn CreateFileMappingW(file: *mut std::ffi::c_void, security: usize, protect: u32, high: u32, low: u32, name: usize) -> isize;
        fn MapViewOfFile(map: isize, access: u32, high: u32, low: u32, len: usize) -> *mut u8;
        fn VirtualFree(at: *mut u8, len: usize, how: u32) -> i32;
        fn UnmapViewOfFile(at: *mut u8) -> i32;
        fn K32EmptyWorkingSet(process: isize) -> i32;
    }
    #[link(name = "user32")]
    extern "system" {
        fn CreateWindowExW(ex: u32, class: *const u16, title: *const u16, style: u32, x: i32, y: i32, w: i32, h: i32, parent: isize, menu: isize, module: isize, extra: usize) -> isize;
        fn ShowWindow(h: isize, how: i32) -> i32;
        fn IsIconic(h: isize) -> i32;
        fn GetMessageW(msg: *mut [u64; 6], window: isize, first: u32, last: u32) -> i32;
        fn DispatchMessageW(msg: *const [u64; 6]) -> isize;
    }
    #[link(name = "ntdll")]
    extern "system" {
        fn NtQuerySystemInformation(class: i32, to: *mut u64, bytes: u32, needed: *mut u32) -> i32;
        fn NtSetSystemInformation(class: i32, from: *const u32, bytes: u32) -> i32;
        fn RtlAdjustPrivilege(which: u32, on: u8, thread: u8, was: *mut u8) -> i32;
    }
    #[link(name = "advapi32")]
    extern "system" {
        fn StartTraceW(session: *mut u64, name: *const u16, p: *mut Properties) -> u32;
        fn ControlTraceW(session: u64, name: *const u16, p: *mut Properties, code: u32) -> u32;
    }

    /// EVENT_TRACE_PROPERTIES with room for the two names behind it.
    #[repr(C, align(8))]
    struct Properties {
        n: [u32; 30],
        names: [u16; 1024],
    }
    const PAGES: &str = "Hitchhound pages";
    const NAMES: &str = "Hitchhound names";
    fn properties(file: &str, flags: u32) -> Properties {
        let mut p = Properties { n: [0; 30], names: [0; 1024] };
        p.n[0] = size_of::<Properties>() as u32;
        p.n[10] = 1; // performance counter
        p.n[11] = 0x2_0000;
        p.n[12] = 512; // KB per buffer
        p.n[13] = 16;
        p.n[14] = 128;
        p.n[16] = 0x0200_0001; // system logger, one file from start to end
        p.n[18] = flags;
        p.n[28] = 120 + 1024;
        p.n[29] = 120;
        p.names[512..512 + file.len()].copy_from_slice(&file.encode_utf16().collect::<Vec<_>>());
        p
    }
    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain([0]).collect()
    }
    fn start(name: &str, file: &str, flags: u32) -> u32 {
        stop(name);
        unsafe { StartTraceW(&mut 0, wide(name).as_ptr(), &mut properties(file, flags)) }
    }
    fn stop(name: &str) -> u32 {
        unsafe { ControlTraceW(0, wide(name).as_ptr(), &mut properties("", 0), 1) }
    }
    fn free_mb() -> [u64; 3] {
        let mut m = [64u64, 0, 0, 0, 0, 0, 0, 0];
        unsafe { GlobalMemoryStatusEx(&mut m) };
        [m[1] >> 20, m[2] >> 20, m[3] >> 20]
    }
    /// 3: writes out what was changed, 4: throws away what is only kept in memory in case somebody wants it again.
    fn memory_list(what: u32) -> i32 {
        unsafe {
            RtlAdjustPrivilege(13, 1, 0, &mut 0);
            NtSetSystemInformation(80, &what, 4)
        }
    }

    /// Every open file and its key: a recording of file names only, switched on and off again at once.
    fn names() -> (HashMap<u64, String>, String) {
        names_with(0x100 | 0x200)
    }
    fn names_with(flags: u32) -> (HashMap<u64, String>, String) {
        // How long does anybody wait who opens a file meanwhile?
        let (done, longest) = (AtomicBool::new(false), AtomicU64::new(0));
        std::thread::scope(|s| {
            s.spawn(|| {
                while !done.load(Relaxed) {
                    let t = Instant::now();
                    let _ = std::fs::metadata("Cargo.toml");
                    longest.fetch_max(t.elapsed().as_micros() as u64, Relaxed);
                }
            });
            std::thread::sleep(Duration::from_millis(20));
            longest.store(0, Relaxed);
            let t = Instant::now();
            let rc = start(NAMES, "names.etl", flags);
            let on = t.elapsed();
            let end = stop(NAMES);
            let took = t.elapsed();
            done.store(true, Relaxed);
            let bytes = std::fs::read("names.etl").unwrap_or_default();
            let mut all = HashMap::new();
            let mut hooks: BTreeMap<u16, u32> = BTreeMap::new();
            let mut swap_hooks = vec![];
            let _ = lagcam_etl::raw(&bytes, |e| {
                if e.hook >> 8 == 4 && e.data.len() > 8 {
                    *hooks.entry(e.hook).or_default() += 1;
                    let text: Vec<u16> = e.data[8..].chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).take_while(|c| *c != 0).collect();
                    let name = String::from_utf16_lossy(&text);
                    if is_swap(&name) {
                        swap_hooks.push(e.hook);
                    }
                    all.insert(word(e.data, 0), name);
                }
            });
            let note = format!(
                "start {rc}, stop {end}: {:.1} ms on, {:.1} ms in all, {} KB, events {hooks:x?}, for swap files {swap_hooks:x?}, longest wait of somebody who asks about a file {:.1} ms",
                on.as_secs_f64() * 1e3,
                took.as_secs_f64() * 1e3,
                bytes.len() >> 10,
                longest.load(Relaxed) as f64 / 1e3
            );
            (all, note)
        })
    }
    fn word(d: &[u8], at: usize) -> u64 {
        d.get(at..at + 8).map_or(0, |b| u64::from_le_bytes(b.try_into().unwrap()))
    }
    fn is_swap(name: &str) -> bool {
        let name = name.to_lowercase();
        name.ends_with("\\pagefile.sys") || name.ends_with("\\swapfile.sys")
    }

    /// Reads and writes far more than there is memory, as when somebody copies very large files. Windows keeps what it has read.
    fn large_files() -> String {
        let t = Instant::now();
        let mut b = vec![3u8; 4 << 20];
        let one = "large.bin";
        let mut written = 0;
        if let Ok(mut f) = std::fs::File::create(one) {
            while written < 6 << 30 && t.elapsed().as_secs() < 30 && f.write_all(&b).is_ok() {
                written += b.len() as u64;
            }
        }
        let _ = std::fs::remove_file(one);
        // One without contents: it fills the memory for files just the same, and needs no room on the disk.
        let all = 3 * free_mb()[0] << 20;
        let _ = std::fs::write(one, "");
        let _ = Command::new("fsutil").args(["sparse", "setflag", one]).output();
        let mut read = 0;
        if std::fs::OpenOptions::new().write(true).open(one).and_then(|f| f.set_len(all)).is_ok() {
            if let Ok(mut f) = std::fs::File::open(one) {
                while t.elapsed().as_secs() < 60 {
                    match std::io::Read::read(&mut f, &mut b) {
                        Ok(n) if n > 0 => read += n as u64,
                        _ => break,
                    }
                }
            }
        }
        let note = format!("{} MB written, {} MB read, {} free", written >> 20, read >> 20, free_mb()[1]);
        let _ = std::fs::remove_file(one);
        note
    }

    // ---- the programs whose memory is taken away

    const MB: usize = 192;
    /// A window at the bottom of the screen, made small by its user.
    fn minimised() {
        let (ask, answer) = std::sync::mpsc::channel();
        std::thread::spawn(move || unsafe {
            let name = |s| wide(s);
            let h = CreateWindowExW(0, name("STATIC").as_ptr(), name("Hitchhound rests").as_ptr(), 0x10cf_0000, 10, 10, 300, 200, 0, 0, 0, 0);
            ShowWindow(h, 6);
            let _ = ask.send((h, IsIconic(h)));
            let mut m = [0; 6];
            while GetMessageW(&mut m, 0, 0, 0) > 0 {
                DispatchMessageW(&m);
            }
        });
        if !matches!(answer.recv(), Ok((h, 1)) if h != 0) {
            eprintln!("  no minimised window here");
        }
    }
    /// Programs that rest, and are woken one pair after another. Meanwhile somebody copies large files and starts programs.
    fn rest(minutes: u64) {
        println!("memory in MB [all, free, promised at most]: {:?}", free_mb());
        let began = Instant::now();
        let mut all: Vec<(&str, u64, Other)> = [1, 2, 3].iter().flat_map(|n| ["minimised", "without a window"].map(|w| (w, minutes * n / 3, Other::new(w)))).collect();
        let told: Vec<[u64; 3]> = all.iter_mut().map(|a| a.2.hears().map(|w| w.parse().unwrap_or(0))).collect();
        let mut least = u64::MAX;
        for (i, (what, wakes, victim)) in all.iter_mut().enumerate() {
            while began.elapsed().as_secs() < *wakes * 60 {
                let round = Instant::now();
                large_files();
                for p in [&["powershell", "-NoProfile", "-Command", "Get-Process | Out-Null"][..], &["cargo", "--version"], &["git", "--version"]] {
                    let _ = Command::new(p[0]).args(&p[1..]).stdout(Stdio::null()).stderr(Stdio::null()).stdin(Stdio::null()).status();
                }
                while round.elapsed().as_secs() < 180 && began.elapsed().as_secs() < *wakes * 60 {
                    least = least.min(free_mb()[1]);
                    std::thread::sleep(Duration::from_secs(5));
                }
            }
            let [tid, base, len] = told[i];
            let rc = start(PAGES, "pages.etl", 1 | 2 | 0x100 | 0x200 | 0x2000 | 0x1000_0000);
            let took = victim.does("back")[0].clone();
            let end = stop(PAGES);
            let (names, _) = names();
            let (faults, _, _, lost) = seen();
            let took_us = |f: &Fault| f.took_us as f64 / 1e3;
            let own: Vec<&Fault> = faults.iter().filter(|f| f.tid as u64 == tid && (base..base + len).contains(&f.address)).collect();
            let others = count(faults.iter().filter(|f| f.tid as u64 != tid), &names);
            println!(
                "rested {} min, {what}: {} page reads, {} KB of {}, {:.1} of {took} ms; everybody else {others:?}; free now {} MB, at least {least}; start {rc} stop {end} lost {lost}",
                began.elapsed().as_secs() / 60,
                own.len(),
                own.iter().map(|f| f.bytes as u64).sum::<u64>() >> 10,
                len >> 10,
                own.iter().map(|f| took_us(f)).sum::<f64>(),
                free_mb()[1],
            );
        }
        let _ = std::fs::remove_file("pages.etl");
    }
    /// Keeps the thread busy for a while, one way or the other. `memory`: 64 MB that are its own.
    fn busy(how: &str, memory: &mut [u64], file: &str) -> u64 {
        let end = Instant::now() + Duration::from_millis(400);
        let (mut sum, mut buffer) = (1u64, vec![0u8; 1 << 20]);
        let f = std::fs::File::open(file).unwrap();
        while Instant::now() < end {
            match how {
                "computes" => memory.iter_mut().step_by(7).for_each(|m| {
                    sum = sum.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(*m);
                    *m = sum;
                }),
                "new-memory" => unsafe {
                    let p = VirtualAlloc(0, 32 << 20, 0x3000, 4);
                    (0..32 << 20).step_by(4096).for_each(|i| (p.add(i) as *mut u64).write_volatile(sum));
                    VirtualFree(p, 0, 0x8000);
                },
                "keeps-new-memory" => unsafe {
                    let p = VirtualAlloc(0, 8 << 20, 0x3000, 4);
                    (0..8 << 20).step_by(4096).for_each(|i| (p.add(i) as *mut u64).write_volatile(sum));
                },
                "maps-files" => unsafe {
                    let map = CreateFileMappingW(f.as_raw_handle(), 0, 2, 0, 0, 0);
                    let p = MapViewOfFile(map, 4, 0, 0, 0);
                    (0..64 << 20).step_by(4096).for_each(|i| sum = sum.wrapping_add((p.add(i) as *const u64).read_volatile()));
                    UnmapViewOfFile(p);
                    drop(std::os::windows::io::OwnedHandle::from_raw_handle(map as _));
                },
                _ => {
                    use std::io::{Read, Seek};
                    let mut f = &f;
                    let _ = f.rewind();
                    (0..64).for_each(|_| sum = sum.wrapping_add(f.read(&mut buffer).unwrap_or(0) as u64));
                }
            }
        }
        sum
    }

    /// A program that gets busy when it is told to.
    fn busy_child() {
        let name = format!("mapped-{}.bin", std::process::id());
        std::fs::write(&name, vec![7u8; 64 << 20]).unwrap();
        let mut memory: Vec<u64> = (0..8 << 20).collect();
        println!("{} 0 0", unsafe { GetCurrentThreadId() });
        std::io::stdout().flush().unwrap();
        for line in std::io::stdin().lock().lines().map_while(Result::ok) {
            let t = Instant::now();
            let sum = busy(&line, &mut memory, &name);
            println!("{} {} 0", t.elapsed().as_millis(), sum % 10);
            std::io::stdout().flush().unwrap();
        }
    }

    /// What Windows' list of programs says about each: number, name, soft and hard page faults, memory in use, memory of
    /// its own, time in the core and in the program in 0.1 us.
    fn programs() -> Vec<(u32, String, [u64; 6])> {
        let mut b = vec![0u64; 1 << 18];
        while unsafe { NtQuerySystemInformation(5, b.as_mut_ptr(), (b.len() * 8) as u32, &mut 0) } != 0 && b.len() < 1 << 24 {
            b = vec![0; b.len() * 2];
        }
        let d: Vec<u8> = b.iter().flat_map(|w| w.to_le_bytes()).collect();
        let (mut at, mut all) = (0, vec![]);
        loop {
            let half = |i: usize| word(&d, at + i) & 0xffff_ffff;
            let text = (word(&d, at + 64) as usize).wrapping_sub(b.as_ptr() as usize);
            let name: Vec<u16> = d.get(text..text.wrapping_add(half(56) as usize & 0xffff)).unwrap_or(&[]).chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
            all.push((half(80) as u32, String::from_utf16_lossy(&name), [half(128), half(16), word(&d, at + 144), word(&d, at + 200), word(&d, at + 48), word(&d, at + 40)]));
            match half(0) {
                0 => return all,
                next => at += next as usize,
            }
        }
    }
    /// Page faults of the whole computer: all, from memory, new pages, those that read a disk.
    fn faults_of_all() -> [u64; 4] {
        let mut b = [0u64; 128];
        unsafe { NtQuerySystemInformation(2, b.as_mut_ptr(), 1024, &mut 0) };
        let half = |at: usize| b[at / 8] >> (at % 8 * 8) & 0xffff_ffff;
        [half(60), half(68), half(76), half(80)]
    }

    fn squeezed(rounds: u32) {
        println!("memory in MB [all, free, promised at most]: {:?}", free_mb());
        let store = |all: &[(u32, String, [u64; 6])]| all.iter().find(|p| p.1 == "MemCompression" || p.1 == "Memory Compression").map(|p| p.2[2] >> 20);
        println!("compressed memory at the start: {:?} MB (None: Windows does not compress here)", store(&programs()));
        println!("line: case | took ms | [soft faults, hard faults, memory in use MB, own memory MB, core ms, program ms] of the program | faults of the computer [all, from memory, new, page reads] | store MB before, after | waits ended by it: how many, us | all waits: how many, us | samples of the thread in the core, in the program | lost");
        let one = |what: &str, v: &mut Other, tid: u64, does: &str| {
            let rc = start(PAGES, "pages.etl", 1 | 2 | 0x10 | 0x100 | 0x200 | 0x2000 | 0x1100_0000);
            let (before, all_before) = (programs(), faults_of_all());
            let took = v.does(does)[0].clone();
            let (after, all_after) = (programs(), faults_of_all());
            stop(PAGES);
            let pid = v.0.id();
            let of = |all: &[(u32, String, [u64; 6])]| all.iter().find(|p| p.0 == pid).map_or([0; 6], |p| p.2);
            let (a, b) = (of(&before), of(&after));
            let mut d: [i64; 6] = std::array::from_fn(|i| b[i] as i64 - a[i] as i64);
            (d[2], d[3], d[4], d[5]) = (d[2] >> 20, d[3] >> 20, d[4] / 10_000, d[5] / 10_000);
            let whole: [u64; 4] = std::array::from_fn(|i| all_after[i].wrapping_sub(all_before[i]) & 0xffff_ffff);
            let bytes = std::fs::read("pages.etl").unwrap_or_default();
            let mut samples = [0u32; 2];
            let _ = lagcam_etl::raw(&bytes, |e| {
                if e.hook == 0x0f2e && word(e.data, 8) & 0xffff_ffff == tid {
                    samples[(word(e.data, 0) < 1 << 47) as usize] += 1;
                }
            });
            let (mut by_store, mut waits, mut lost) = ((0, 0), (0, 0), u64::MAX);
            if let Ok(r) = lagcam_etl::read(&bytes) {
                lost = r.lost;
                let stores = |t: u32| r.threads.get(&t).and_then(|t| r.processes.get(&t.pid)).is_some_and(|p| p.name.to_lowercase().replace(' ', "").contains("memcompression") || p.name.to_lowercase().contains("memory compression"));
                let (mut off, mut by) = (None, false);
                for e in &r.events {
                    match e.kind {
                        Kind::Switch { prev, off: Off::Wait(_), .. } if prev as u64 == tid => (off, by) = (Some(e.t), false),
                        Kind::Wake { target, by: b, .. } if target as u64 == tid => by = matches!(b, Waker::Thread(t) if stores(t)),
                        Kind::Switch { next, .. } if next as u64 == tid => {
                            if let Some(t) = off.take() {
                                let us = (e.t - t) / 1000;
                                waits = (waits.0 + 1, waits.1 + us);
                                if by {
                                    by_store = (by_store.0 + 1, by_store.1 + us);
                                }
                            }
                        }
                        _ => {}
                    }
                }
            }
            println!("line: {what} | {took} | {d:?} | {whole:?} | {:?} {:?} | {by_store:?} | {waits:?} | {samples:?} | {lost}{}", store(&before).unwrap_or(0), store(&after).unwrap_or(0), if rc != 0 { format!(" NOT RECORDED {rc}") } else { String::new() });
        };
        let kinds = ["computes", "new-memory", "keeps-new-memory", "maps-files", "reads-files"];
        for _ in 0..rounds {
            let mut v = Other::new("busy");
            let tid = v.hears()[0].parse().unwrap_or(0);
            for k in kinds {
                one(k, &mut v, tid, k);
            }
            drop(v);
            let mut v = Other::new("half");
            let tid = v.hears()[0].parse().unwrap_or(0);
            v.does("trim");
            one("trimmed, plenty free", &mut v, tid, "back");
        }
        for r in 0..rounds {
            let what = ["own, random", "half"][r as usize % 2];
            let mut v = Other::new(what);
            let tid = v.hears()[0].parse().unwrap_or(0);
            let mut near = Other::new("busy");
            let its = near.hears()[0].parse().unwrap_or(0);
            let mut eater = Other::new("eater");
            // While others are squeezed: does one that only computes look the same?
            for _ in 0..4 {
                std::thread::sleep(Duration::from_secs(4));
                one("computes, while others are squeezed", &mut near, its, "computes");
            }
            let [free, ate, _] = eater.hears();
            one(&format!("SQUEEZED {what}"), &mut v, tid, "back");
            one(&format!("the same again, {what}"), &mut v, tid, "back");
            println!("    {ate} MB eaten, {free} free");
        }
        let _ = std::fs::remove_file("pages.etl");
    }

    fn child(what: &str) {
        if what == "busy" {
            return busy_child();
        }
        // Enough for a freeze that can be felt.
        let len = if matches!(what, "half" | "own, random") { 768 } else { MB } << 20;
        let mut n = 88_172_645_463_325_252u64;
        let mut random = move || {
            n ^= n << 13;
            n ^= n >> 7;
            n ^= n << 17;
            n
        };
        let base = match what {
            "eater" => {
                let (mut mb, mut all) = (0, vec![]);
                // Until little is free, and then all that Windows promises, which must come from others.
                let mut more = 200;
                while more > 0 && mb < 3 * free_mb()[0] {
                    let p = unsafe { VirtualAlloc(0, 64 << 20, 0x3000, 4) };
                    if p.is_null() {
                        break;
                    }
                    (0..64 << 20).step_by(4096).for_each(|i| unsafe { (p.add(i) as *mut u64).write_volatile(random()) });
                    all.push(p as usize);
                    mb += 64;
                    more -= (free_mb()[1] < 300) as u32;
                }
                // It uses its memory all the time, so that others have to give theirs.
                let end = Instant::now() + Duration::from_secs(15);
                while Instant::now() < end && !all.is_empty() {
                    let n = random() as usize;
                    unsafe { ((all[n % all.len()] + (n >> 20) % (16 << 10) * 4096) as *mut u64).write_volatile(n as u64) };
                }
                println!("{} {mb} 0", free_mb()[1]);
                std::io::stdout().flush().unwrap();
                let _ = std::io::stdin().read_line(&mut String::new());
                return;
            }
            "own" | "own, by eating" | "own, large files" | "own, random" | "half" | "minimised" | "without a window" => unsafe { VirtualAlloc(0, len, 0x3000, 4) },
            _ => {
                let name = format!("mapped-{}.bin", std::process::id());
                std::fs::write(&name, vec![7u8; len]).unwrap();
                let f = std::fs::File::open(&name).unwrap();
                let copy = what == "copied";
                unsafe {
                    let map = CreateFileMappingW(f.as_raw_handle(), 0, if copy { 8 } else { 2 }, 0, 0, 0);
                    MapViewOfFile(map, if copy { 1 } else { 4 }, 0, 0, 0)
                }
            }
        };
        assert!(!base.is_null(), "{what}: no memory");
        let page = |i: usize| unsafe { base.add(i * 4096) as *mut u64 };
        let mut sum = 0u64;
        for i in 0..len / 4096 {
            match what {
                "mapped" => sum = sum.wrapping_add(unsafe { page(i).read_volatile() }),
                // As in most programs: most of it can be compressed.
                "half" => (0..512).for_each(|k| unsafe { page(i).add(k).write_volatile(if k % 4 == 0 { random() >> 32 } else { k as u64 / 16 }) }),
                // Every other page is changed: that one belongs to the program from now on, its neighbour to the file.
                "copied" if i % 2 == 1 => sum = sum.wrapping_add(unsafe { page(i).read_volatile() }),
                _ => (0..512).for_each(|k| unsafe { page(i).add(k).write_volatile(random()) }),
            }
        }
        if what == "minimised" {
            minimised();
        }
        println!("{} {} {len}", unsafe { GetCurrentThreadId() }, base as usize);
        std::io::stdout().flush().unwrap();
        for line in std::io::stdin().lock().lines().map_while(Result::ok) {
            match line.as_str() {
                "away" => {
                    let rc = unsafe { K32EmptyWorkingSet(-1) };
                    println!("{rc} {:x} {:x}", memory_list(3), memory_list(4));
                }
                "trim" => println!("{} 0 0", unsafe { K32EmptyWorkingSet(-1) }),
                "back" => {
                    let t = Instant::now();
                    for i in 0..len / 4096 {
                        sum = sum.wrapping_add(unsafe { page(i).read_volatile() });
                    }
                    println!("{} {} 0", t.elapsed().as_millis(), sum % 10);
                }
                _ => return,
            }
            std::io::stdout().flush().unwrap();
        }
    }

    struct Other(Child, ChildStdin, BufReader<ChildStdout>);
    impl Other {
        fn new(what: &str) -> Other {
            let mut c = Command::new(std::env::current_exe().unwrap()).args(["--child", what]).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
            let (i, o) = (c.stdin.take().unwrap(), BufReader::new(c.stdout.take().unwrap()));
            Other(c, i, o)
        }
        fn hears(&mut self) -> [String; 3] {
            let mut line = String::new();
            let _ = self.2.read_line(&mut line);
            let mut words = line.split_whitespace().map(String::from);
            std::array::from_fn(|_| words.next().unwrap_or_default())
        }
        fn does(&mut self, what: &str) -> [String; 3] {
            let _ = writeln!(self.1, "{what}");
            self.hears()
        }
    }
    impl Drop for Other {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
            let _ = std::fs::remove_file(format!("mapped-{}.bin", self.0.id()));
        }
    }

    // ---- counting

    struct Fault {
        tid: u32,
        address: u64,
        key: u64,
        bytes: u32,
        took_us: u64,
    }
    /// Page reads that went to a disk, the reads of the disk by key, and the threads of programs that were started meanwhile.
    fn seen() -> (Vec<Fault>, HashMap<u64, u32>, HashSet<u32>, u64) {
        let bytes = std::fs::read("pages.etl").unwrap_or_default();
        let (mut faults, mut reads, mut young, mut born) = (vec![], HashMap::new(), HashSet::new(), HashSet::new());
        let half = |d: &[u8], at: usize| word(d, at) as u32;
        let freq = lagcam_etl::read_with(&bytes, &Default::default()).map_or(10_000_000, |r| r.qpc_freq.max(1));
        let _ = lagcam_etl::raw(&bytes, |e| match e.hook {
            0x0220 if e.data.len() >= 40 => faults.push(Fault { address: word(e.data, 16), key: word(e.data, 24), tid: half(e.data, 32), bytes: (word(e.data, 32) >> 32) as u32, took_us: e.ts.saturating_sub(word(e.data, 0)) * 1_000_000 / freq }),
            0x010a if e.data.len() >= 40 => *reads.entry(word(e.data, 24)).or_default() += 1,
            0x0301 | 0x0501 => {
                // A program starts with a thread that its parent makes.
                if e.hook == 0x0501 {
                    let (pid, tid) = (half(e.data, 0), (word(e.data, 0) >> 32) as u32);
                    if born.contains(&pid) {
                        young.insert(tid);
                    }
                } else {
                    born.insert((word(e.data, 8)) as u32);
                }
            }
            _ => {}
        });
        let lost = lagcam_etl::read(&bytes).map_or(u64::MAX, |t| t.lost);
        (faults, reads, young, lost)
    }

    /// [pagefile.sys, swapfile.sys, another file with a name, a file without a name, without a key]
    fn count<'a>(faults: impl Iterator<Item = &'a Fault>, names: &HashMap<u64, String>) -> [u32; 5] {
        let mut n = [0; 5];
        for f in faults {
            n[match names.get(&f.key) {
                Some(name) if !is_swap(name) => 2,
                Some(name) if name.to_lowercase().ends_with("\\pagefile.sys") => 0,
                Some(_) => 1,
                None if f.key == 0 => 4,
                None => 3,
            }] += 1;
        }
        n
    }

    pub fn main() {
        let args: Vec<String> = std::env::args().skip(1).collect();
        if args.first().is_some_and(|a| a == "--child") {
            return child(&args[1]);
        }
        if args.first().is_some_and(|a| a == "--squeezed") {
            return squeezed(args.get(1).and_then(|a| a.parse().ok()).unwrap_or(20));
        }
        if args.first().is_some_and(|a| a == "--rest") {
            return rest(args.get(1).and_then(|a| a.parse().ok()).unwrap_or(75));
        }
        let rounds: u32 = args.first().and_then(|a| a.parse().ok()).unwrap_or(3);
        println!("memory in MB [all, free, promised at most]: {:?}", free_mb());
        for (what, flags) in [
            ("disk, names, no configuration", 0x1000_0300),
            ("names", 0x200),
            ("disk, names", 0x300),
            ("disk, names, page reads", 0x2300),
            ("names, files opened", 0x0200_0200),
            ("names, all about files", 0x0600_0300),
        ] {
            let (all, note) = names_with(flags);
            println!("names with [{what}]: {} files, {} to swap to; {note}", all.len(), all.values().filter(|n| is_swap(n)).count());
        }
        let (first, _) = names();
        let swap = |all: &HashMap<u64, String>| {
            let mut v: Vec<(u64, String)> = all.iter().filter(|x| is_swap(x.1)).map(|x| (*x.0, x.1.clone())).collect();
            v.sort();
            v
        };
        let before = swap(&first);
        println!("files to swap to: {before:x?}\n");
        println!("{:<34} page reads: pagefile.sys / swapfile.sys / other file / no name / no key", "");
        let mut wrong = 0;
        // Every page read of every program: which case, was it one of our program's, key, why its thread waited last.
        let mut all: Vec<(&str, bool, u64, String)> = vec![];
        let mut known: BTreeMap<u64, String> = first.iter().filter(|f| is_swap(f.1)).map(|f| (*f.0, f.1.clone())).collect();
        // Eating comes last: what others lose then they fetch back later.
        let healthy = ["own, large files", "programs start", "own", "mapped", "copied"].map(|w| (0..rounds).map(move |r| (r, w)));
        for (round, what) in healthy.into_iter().flatten().chain((0..rounds).map(|r| (r, "own, by eating"))) {
            {
                // A healthy computer throws nothing away.
                if !matches!(what, "own, large files" | "programs start") {
                    memory_list(3);
                    memory_list(4);
                }
                let mut victim = (what != "programs start").then(|| Other::new(what));
                let [tid, base, len] = victim.as_mut().map(|v| v.hears()).unwrap_or_default().map(|w| w.parse::<u64>().unwrap_or(0));
                let mut eater = None;
                let away = match &mut victim {
                    Some(_) if what == "own, large files" => large_files(),
                    Some(v) if what != "own, by eating" => v.does("away").join(" "),
                    Some(_) => {
                        let e = eater.insert(Other::new("eater"));
                        let [free, ate, _] = e.hears();
                        format!("{ate} MB eaten, {free} free")
                    }
                    None => String::new(),
                };
                let rc = start(PAGES, "pages.etl", 1 | 2 | 0x10 | 0x800 | 0x100 | 0x200 | 0x2000 | 0x1000_0000);
                let took = match &mut victim {
                    Some(v) => v.does("back")[0].clone(),
                    None => {
                        let t = Instant::now();
                        for p in [&["powershell", "-NoProfile", "-Command", "Get-Process | Out-Null"][..], &["cargo", "--version"], &["git", "--version"], &["cmd", "/c", "ver"]] {
                            let _ = Command::new(p[0]).args(&p[1..]).stdout(Stdio::null()).stderr(Stdio::null()).stdin(Stdio::null()).status();
                        }
                        t.elapsed().as_millis().to_string()
                    }
                };
                let end = stop(PAGES);
                let (mut now, _) = names(); // while the program still lives, or its file has no name any more
                let asked = now.values().filter(|n| is_swap(n)).count();
                now.extend(first.iter().filter(|f| is_swap(f.1)).map(|f| (*f.0, f.1.clone())));
                let mut told: BTreeMap<u16, u32> = BTreeMap::new();
                let _ = lagcam_etl::raw(&std::fs::read("pages.etl").unwrap_or_default(), |e| {
                    let text: Vec<u16> = e.data.get(8..).unwrap_or(&[]).chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).take_while(|c| *c != 0).collect();
                    if e.hook >> 8 == 4 && is_swap(&String::from_utf16_lossy(&text)) {
                        *told.entry(e.hook).or_default() += 1;
                    }
                });
                let (faults, reads, young, lost) = seen();
                let inside = |f: &&Fault| f.tid as u64 == tid && (base..base + len).contains(&f.address);
                let even = |f: &&Fault| (f.address - base) & 4096 == 0;
                let rest = |f: &&Fault| if what == "programs start" { young.contains(&f.tid) } else { false };
                let mut line = |who: &str, n: [u32; 5], from_swap: Option<bool>| {
                    let bad = from_swap.map_or(0, |s| if s { n[2] } else { n[0] + n[1] });
                    wrong += bad;
                    println!("{round} {:<32} {n:?}{}", format!("{what}{who}"), if bad > 0 { "  WRONG" } else { "" });
                };
                match what {
                    "own" | "own, by eating" | "own, large files" => line("", count(faults.iter().filter(inside), &now), Some(true)),
                    "mapped" => line("", count(faults.iter().filter(inside), &now), Some(false)),
                    "copied" => {
                        line(", changed pages", count(faults.iter().filter(inside).filter(even), &now), Some(true));
                        line(", the others", count(faults.iter().filter(inside).filter(|f| !even(f)), &now), Some(false));
                    }
                    _ => line("", count(faults.iter().filter(rest), &now), Some(false)),
                }
                let elsewhere = count(faults.iter().filter(|f| !inside(f) && !rest(f)), &now);
                let mine: Vec<&Fault> = faults.iter().filter(inside).collect();
                let kb = mine.iter().map(|f| f.bytes as u64).sum::<u64>() >> 10;
                let of_swap: u32 = reads.iter().filter(|r| now.get(r.0).is_some_and(|n| is_swap(n))).map(|r| r.1).sum();
                println!("    {took} ms, {kb} KB of {} read in; everybody else {elsewhere:?}; reads of the disk {} of them of the swap file {of_swap}; {away}; start {rc} stop {end} lost {lost}", len >> 10, reads.values().sum::<u32>());
                // Who else fetched pages out of the swap file, and who ended the long waits of our program?
                let Ok(r) = lagcam_etl::read(&std::fs::read("pages.etl").unwrap_or_default()) else { continue };
                let program = |tid: u32| {
                    let pid = r.threads.get(&tid).map_or(0, |t| t.pid);
                    r.processes.get(&pid).map_or(format!("program {pid}"), |p| p.name.clone())
                };
                known.extend(now.iter().filter(|f| is_swap(f.1)).map(|f| (*f.0, f.1.clone())));
                known.extend(lagcam_etl::swap_files(&std::fs::read("pages.etl").unwrap_or_default()));
                let mut last: HashMap<u32, (u64, String)> = HashMap::new();
                let mut whys = vec![];
                for e in &r.events {
                    match e.kind {
                        Kind::Switch { prev, off: Off::Wait(why), .. } => drop(last.insert(prev, (e.t, format!("{why:?}")))),
                        Kind::HardFault { tid, took, .. } => {
                            let w = last.get(&tid).filter(|w| w.0 + took >= e.t);
                            whys.push((tid, w.map_or("did not wait".into(), |w| w.1.clone())));
                        }
                        _ => {}
                    }
                }
                // Both lists hold the page reads in the same order.
                if whys.len() == faults.len() && whys.iter().zip(&faults).all(|(w, f)| w.0 == f.tid) {
                    all.extend(faults.iter().zip(whys).map(|(f, w)| (what, inside(&f) || rest(&f), f.key, w.1)));
                } else {
                    println!("    {} and {} page reads: not counted below", whys.len(), faults.len());
                }
                let mut who: BTreeMap<String, u32> = BTreeMap::new();
                faults.iter().filter(|f| now.get(&f.key).is_some_and(|n| is_swap(n))).for_each(|f| *who.entry(program(f.tid)).or_default() += 1);
                let mut who: Vec<_> = who.into_iter().collect();
                who.sort_by_key(|w| std::cmp::Reverse(w.1));
                let (mut off, mut by, mut waits) = (None, String::new(), BTreeMap::<String, (u32, u64)>::new());
                for e in &r.events {
                    match e.kind {
                        Kind::Switch { prev, off: Off::Wait(why), .. } if prev as u64 == tid => (off, by) = (Some((e.t, why)), "nobody seen".into()),
                        Kind::Wake { target, by: b, .. } if target as u64 == tid => {
                            by = match b {
                                Waker::Thread(t) => program(t),
                                other => format!("{other:?}").split('(').next().unwrap_or("").to_string(),
                            }
                        }
                        Kind::Switch { next, .. } if next as u64 == tid => {
                            if let Some((t, why)) = off.take() {
                                let w = waits.entry(format!("{why:?} ended by {by}")).or_default();
                                *w = (w.0 + 1, w.1 + e.t - t);
                            }
                        }
                        _ => {}
                    }
                }
                let mut waits: Vec<_> = waits.into_iter().map(|w| (w.0, w.1 .0, w.1 .1 / 1_000_000)).collect();
                waits.sort_by_key(|w| std::cmp::Reverse(w.2));
                println!("    out of the swap file by {:?}; its waits, how many, ms: {:?}", &who[..who.len().min(5)], &waits[..waits.len().min(4)]);
                let mut keys: BTreeMap<u64, u32> = BTreeMap::new();
                mine.iter().for_each(|f| *keys.entry(f.key).or_default() += 1);
                println!("    asked again: {asked} swap files; told in the recording itself {told:x?}; keys of its pages {:x?}", keys.iter().take(3).collect::<Vec<_>>());
                if swap(&now) != before {
                    println!("    the key has changed: {:x?}", swap(&now));
                }
            }
        }
        println!("\nwith what is known at the end: {known:x?}\ncase, whose pages, from a swap file or not, why the thread waited last: how many");
        let mut table: BTreeMap<(&str, bool, bool, &str), u32> = BTreeMap::new();
        all.iter().for_each(|a| *table.entry((a.0, a.1, known.contains_key(&a.2), &a.3)).or_default() += 1);
        for ((what, own, swap, why), n) in table {
            println!("count: {what}, {}, {}, {why}: {n}", if own { "the program's" } else { "others'" }, if swap { "SWAP" } else { "file" });
        }
        println!("\nname and address do not fit: {wrong} times");
        let (_, note) = names();
        println!("names once more: {note}");
        for f in ["names.etl", "pages.etl"] {
            let _ = std::fs::remove_file(f);
        }
    }
}
