//! Which reason does Windows give for a wait, in which situation, and who ends it? Workflow `waits`, job `reasons`.
//! reasons [seconds]
//! reasons --folder: what does Windows record about a folder on a computer that does not answer?
//! reasons --given-up: how long before the end of such a wait does Windows give up its connection? And with folders that answer?
//! reasons --born: does Windows' own number for the start of a program fit the start in the recording?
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
    use lagcam_core::model::*;
    use lagcam_etl::{read_with, Known};
    use std::collections::{BTreeMap, HashMap};
    use std::io::Write;
    use std::os::windows::fs::OpenOptionsExt;
    use std::os::windows::io::AsRawHandle;
    use std::process::{Child, Command, Stdio};
    use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
    use std::time::{Duration, Instant};

    #[link(name = "kernel32")]
    extern "system" {
        fn CreateEventW(security: usize, manual: i32, set: i32, name: usize) -> isize;
        fn SetEvent(h: isize) -> i32;
        fn WaitForSingleObject(h: isize, ms: u32) -> u32;
        fn GetCurrentThreadId() -> u32;
        fn GetModuleHandleW(name: usize) -> isize;
        fn CreateJobObjectW(security: usize, name: usize) -> isize;
        fn SetInformationJobObject(job: isize, class: i32, data: *const [u32; 2], len: u32) -> i32;
        fn AssignProcessToJobObject(job: isize, process: *mut std::ffi::c_void) -> i32;
        fn GlobalMemoryStatusEx(to: *mut [u64; 8]) -> i32;
        fn VirtualAlloc(at: usize, len: usize, how: u32, protect: u32) -> *mut u8;
        fn OpenProcess(access: u32, inherit: i32, pid: u32) -> isize;
        fn CloseHandle(h: isize) -> i32;
        fn DeviceIoControl(h: *mut std::ffi::c_void, code: u32, a: usize, b: u32, c: usize, d: u32, got: usize, late: *mut usize) -> i32;
        fn K32EnumProcesses(to: *mut u32, bytes: u32, got: *mut u32) -> i32;
        fn QueryPerformanceCounter(t: *mut i64) -> i32;
        fn QueryPerformanceFrequency(t: *mut i64) -> i32;
    }
    #[link(name = "ntdll")]
    extern "system" {
        fn NtQueryInformationProcess(h: isize, class: i32, to: *mut u64, bytes: u32, got: *mut u32) -> i32;
    }
    #[link(name = "api-ms-win-core-realtime-l1-1-1", kind = "raw-dylib")]
    extern "system" {
        fn QueryInterruptTimePrecise(t: *mut u64);
    }
    #[link(name = "advapi32")]
    extern "system" {
        fn StartTraceW(session: *mut u64, name: *const u16, p: *mut Properties) -> u32;
        fn ControlTraceW(session: u64, name: *const u16, p: *mut Properties, code: u32) -> u32;
        fn OpenSCManagerW(machine: usize, database: usize, access: u32) -> isize;
        fn OpenServiceW(manager: isize, name: *const u16, access: u32) -> isize;
        fn QueryServiceStatus(service: isize, to: *mut [u32; 7]) -> i32;
        fn CloseServiceHandle(h: isize) -> i32;
    }
    #[link(name = "user32")]
    extern "system" {
        fn RegisterClassW(c: *const Class) -> u16;
        fn CreateWindowExW(ex: u32, class: *const u16, title: *const u16, style: u32, x: i32, y: i32, w: i32, h: i32, parent: isize, menu: isize, module: isize, extra: usize) -> isize;
        fn DefWindowProcW(h: isize, msg: u32, w: usize, l: isize) -> isize;
        fn GetMessageW(msg: *mut [u64; 6], window: isize, first: u32, last: u32) -> i32;
        fn DispatchMessageW(msg: *const [u64; 6]) -> isize;
        fn SendMessageW(h: isize, msg: u32, w: usize, l: isize) -> isize;
        fn FindWindowW(class: *const u16, title: *const u16) -> isize;
    }
    #[link(name = "winhttp")]
    extern "system" {
        fn WinHttpOpen(agent: *const u16, proxy: u32, a: usize, b: usize, flags: u32) -> isize;
        fn WinHttpConnect(h: isize, server: *const u16, port: u16, zero: u32) -> isize;
        fn WinHttpOpenRequest(h: isize, verb: *const u16, what: *const u16, a: usize, b: usize, c: usize, flags: u32) -> isize;
        fn WinHttpSendRequest(h: isize, a: usize, b: u32, c: usize, d: u32, e: u32, f: usize) -> i32;
        fn WinHttpReceiveResponse(h: isize, zero: usize) -> i32;
        fn WinHttpReadData(h: isize, to: *mut u8, len: u32, got: *mut u32) -> i32;
    }
    #[repr(C)]
    struct Class {
        style: u32,
        f: extern "system" fn(isize, u32, usize, isize) -> isize,
        extra: [i32; 2],
        module: isize,
        rest: [usize; 4],
        name: *const u16,
    }

    /// EVENT_TRACE_PROPERTIES with room for the two names behind it.
    #[repr(C, align(8))]
    struct Properties {
        n: [u32; 30],
        names: [u16; 1024],
    }
    const SESSION: &str = "Hitchhound reasons";
    fn properties(file: &str) -> Properties {
        let mut p = Properties { n: [0; 30], names: [0; 1024] };
        p.n[0] = size_of::<Properties>() as u32;
        p.n[6..10].copy_from_slice(&[0x2d5b81c3, 0x4e177a90, 0x83c0d4af, 0x91be3a72]);
        p.n[10] = 1; // performance counter
        p.n[11] = 0x2_0000;
        p.n[12] = 512; // KB per buffer
        p.n[13] = 16;
        p.n[14] = 128;
        p.n[16] = 0x0200_0001; // system logger, one file from start to end
        // programs, threads, switches, wake-ups, routines, interrupts, disk with its beginnings, network, page reads
        p.n[18] = 1 | 2 | 0x10 | 0x800 | 0x20 | 0x40 | 0x100 | 0x400 | 0x1_0000 | 0x2000;
        p.n[28] = 120 + 1024;
        p.n[29] = 120;
        p.names[512..512 + file.len()].copy_from_slice(&file.encode_utf16().collect::<Vec<_>>());
        p
    }
    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain([0]).collect()
    }
    fn stop() -> u32 {
        unsafe { ControlTraceW(0, wide(SESSION).as_ptr(), &mut properties(""), 1) }
    }

    // ---- what the other programs do, for so many seconds

    static SPINS: AtomicU64 = AtomicU64::new(0);
    extern "system" fn window(h: isize, msg: u32, w: usize, l: isize) -> isize {
        if msg == 0x8001 {
            std::thread::sleep(Duration::from_millis(w as u64));
            return 0;
        }
        unsafe { DefWindowProcW(h, msg, w, l) }
    }
    fn show(name: &str) {
        unsafe {
            let c = Class { style: 0, f: window, extra: [0; 2], module: GetModuleHandleW(0), rest: [0; 4], name: wide(name).leak().as_ptr() };
            RegisterClassW(&c);
            CreateWindowExW(0, c.name, c.name, 0x10cf_0000, 10, 10, 200, 100, 0, 0, c.module, 0);
            let mut m = [0; 6];
            while GetMessageW(&mut m, 0, 0, 0) > 0 {
                DispatchMessageW(&m);
            }
        }
    }
    fn free_mb() -> u64 {
        let mut m = [64u64, 0, 0, 0, 0, 0, 0, 0];
        unsafe { GlobalMemoryStatusEx(&mut m) };
        m[2] >> 20
    }
    /// Reads past the memory Windows keeps for files, so that every read is one of the disk.
    fn from_disk() -> impl FnMut() {
        let name = format!("disk-{}.bin", std::process::id());
        std::fs::write(&name, vec![7u8; 64 << 20]).unwrap();
        let f = std::fs::OpenOptions::new().read(true).custom_flags(0x2000_0000).open(&name).unwrap();
        let _ = std::fs::remove_file(&name);
        let page = unsafe { VirtualAlloc(0, 4096, 0x3000, 4) };
        let mut n = 0u64;
        move || {
            use std::os::windows::fs::FileExt;
            n = n * 6_364_136_223 + 1_442_695;
            let _ = f.seek_read(unsafe { std::slice::from_raw_parts_mut(page, 4096) }, (n >> 8) % (16 << 10) * 4096);
        }
    }
    fn child(what: &str, seconds: u64) {
        let end = Instant::now() + Duration::from_secs(seconds);
        let on = move || Instant::now() < end;
        println!("{}", unsafe { GetCurrentThreadId() });
        std::io::stdout().flush().unwrap();
        let event = || unsafe { CreateEventW(0, 0, 0, 0) };
        match what {
            "compute" => {
                while on() {
                    SPINS.fetch_add(1, Relaxed);
                }
            }
            "eat" => {
                let mut all: Vec<usize> = vec![];
                while on() {
                    let p = unsafe { VirtualAlloc(0, 64 << 20, 0x3000, 4) };
                    if p.is_null() {
                        break;
                    }
                    (0..64 << 20).step_by(4096).for_each(|i| unsafe { p.add(i).write_volatile(i as u8 | 1) });
                    all.push(p as usize);
                }
                eprintln!("  the eater has {} MB, {} MB are free, {:?} left", all.len() * 64, free_mb(), end.saturating_duration_since(Instant::now()));
                std::thread::scope(|s| {
                    for k in 0..4 {
                        let all = &all;
                        s.spawn(move || {
                            let mut n = k as u64;
                            while on() && !all.is_empty() {
                                n = n.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695);
                                let p = (all[(n >> 40) as usize % all.len()] + (n >> 20) as usize % (64 << 20)) as *mut u8;
                                unsafe { p.write_volatile(p.read_volatile() | 1) };
                                let _ = std::hint::black_box(vec![1u8; 300_000]);
                            }
                        });
                    }
                });
            }
            "files" => std::thread::scope(|s| {
                for k in 0..8 {
                    s.spawn(move || {
                        while on() {
                            let f = format!("many-{k}.txt");
                            let _ = std::fs::write(&f, "x");
                            let _ = std::fs::rename(&f, format!("many-{}.old", k % 3));
                            let _ = std::fs::read_dir(".").map(|d| d.count());
                        }
                    });
                }
            }),
            "window" => show("HitchhoundSlow"),
            "messages" => {
                std::thread::spawn(move || {
                    std::thread::sleep(Duration::from_secs(seconds));
                    std::process::exit(0);
                });
                show("HitchhoundIdle")
            }
            "services" => unsafe {
                let m = OpenSCManagerW(0, 0, 1);
                while on() {
                    let s = OpenServiceW(m, wide("EventLog").as_ptr(), 4);
                    QueryServiceStatus(s, &mut [0; 7]);
                    CloseServiceHandle(s);
                    std::thread::sleep(Duration::from_millis(1));
                }
            },
            // Data arrives without end, and the first thread waits for something else.
            _ => {
                if what.starts_with("load ") {
                    std::thread::spawn(move || unsafe {
                        let h = WinHttpOpen(wide("test").as_ptr(), 0, 0, 0, 0);
                        let c = WinHttpConnect(h, wide("static.rust-lang.org").as_ptr(), 443, 0);
                        let (mut all, mut buffer) = (0u64, vec![0u8; 1 << 16]);
                        while on() {
                            let r = WinHttpOpenRequest(c, wide("GET").as_ptr(), wide("/dist/rust-1.80.0-x86_64-pc-windows-msvc.tar.gz").as_ptr(), 0, 0, 0, 0x80_0000);
                            if WinHttpSendRequest(r, 0, 0, 0, 0, 0, 0) == 0 || WinHttpReceiveResponse(r, 0) == 0 {
                                break;
                            }
                            let mut n = 0;
                            while on() && WinHttpReadData(r, buffer.as_mut_ptr(), buffer.len() as u32, &mut n) != 0 && n > 0 {
                                all += n as u64;
                            }
                        }
                        eprintln!("  loaded {} MB", all >> 20);
                    });
                    std::thread::sleep(Duration::from_millis(500));
                }
                match what.rsplit(' ').next().unwrap() {
                    "lock" => {
                        let (a, b) = (event(), event());
                        std::thread::spawn(move || loop {
                            unsafe { WaitForSingleObject(a, 1000) };
                            std::thread::sleep(Duration::from_millis(2));
                            unsafe { SetEvent(b) };
                        });
                        while on() {
                            unsafe { SetEvent(a) };
                            unsafe { WaitForSingleObject(b, 1000) };
                        }
                    }
                    "send" => {
                        let mut h = 0;
                        while on() && h == 0 {
                            std::thread::sleep(Duration::from_millis(20));
                            h = unsafe { FindWindowW(wide("HitchhoundSlow").as_ptr(), std::ptr::null()) };
                        }
                        while on() {
                            unsafe { SendMessageW(h, 0x8001, 30, 0) };
                        }
                    }
                    "disk" => {
                        let mut read = from_disk();
                        while on() {
                            read();
                        }
                    }
                    // The first thread itself asks a server far away, or one next door.
                    "server" => {
                        use std::io::Read;
                        use std::net::{TcpStream, ToSocketAddrs};
                        let Some(to) = "github.com:80".to_socket_addrs().ok().and_then(|mut a| a.next()) else { return };
                        while on() {
                            let Ok(mut c) = TcpStream::connect_timeout(&to, Duration::from_secs(1)) else { continue };
                            let _ = c.set_read_timeout(Some(Duration::from_secs(2)));
                            let _ = c.write_all(b"HEAD / HTTP/1.1\r\nHost: github.com\r\nConnection: close\r\n\r\n");
                            while c.read(&mut [0; 4096]).is_ok_and(|n| n > 0) {}
                        }
                    }
                    "clock" => {
                        let e = event();
                        while on() {
                            unsafe { WaitForSingleObject(e, 3) };
                        }
                    }
                    _ => {
                        while on() {
                            std::thread::sleep(Duration::from_millis(3));
                        }
                    }
                }
            }
        }
    }

    // ---- a folder on another computer

    fn folder() {
        let log = std::env::current_dir().unwrap().join("folder.etl").display().to_string();
        for path in [r"\\192.0.2.91\one\two.txt", r"\\192.0.2.92@8080\one\two.txt", r"\\wsl.localhost\nothing\two.txt", r"\\localhost\nothing\two.txt"] {
            stop();
            unsafe { StartTraceW(&mut 0, wide(SESSION).as_ptr(), &mut properties(&log)) };
            std::thread::sleep(Duration::from_millis(300));
            let mut q = [0; 2];
            unsafe { QueryPerformanceCounter(&mut q[0]) };
            let r = std::fs::File::open(path).map(drop).map_err(|e| e.raw_os_error());
            unsafe { QueryPerformanceCounter(&mut q[1]) };
            stop();
            let mut f = 0;
            unsafe { QueryPerformanceFrequency(&mut f) };
            let ms = |t: i64| (t - q[0]) as f64 * 1e3 / f as f64;
            println!("== {path}: {r:?} after {:.0} ms", ms(q[1]));
            let mut n = 0;
            let _ = lagcam_etl::raw(&std::fs::read(&log).unwrap_or_default(), |e| {
                if !matches!(e.hook >> 8, 6 | 8) || e.data.len() < 20 || !(q[0]..=q[1] + f / 10).contains(&(e.ts as i64)) {
                    return;
                }
                let long = e.hook >> 4 & 15 >= 1;
                let at = if long { 40 } else { 16 };
                if e.data.len() < at + 4 {
                    n += 1;
                    if n <= 40 {
                        println!("{:>9.1} ms {:04x} {:x?}", ms(e.ts as i64), e.hook, e.data);
                    }
                    return;
                }
                let port = |i: usize| e.data.get(i..i + 2).map_or(0, |b| u16::from_be_bytes([b[0], b[1]]));
                let to = &e.data[8..at.min(e.data.len()) / 2 + 4];
                let there = if to.starts_with(&[192, 0, 2]) { "there" } else if to.iter().all(|b| *b == 0) || to[0] == 127 { "here" } else { "elsewhere" };
                let pid = u32::from_le_bytes([e.data[0], e.data[1], e.data[2], e.data[3]]);
                if there == "there" || pid == 4 {
                    n += 1;
                    if n <= 40 {
                        println!("{:>9.1} ms {:04x} program {pid} {there} port {} from {}, {} bytes: {:x?}", ms(e.ts as i64), e.hook, port(at), port(at + 2), e.data.len(), &e.data[at..e.data.len().min(at + 24)]);
                    }
                }
            });
            println!("{n} such events");
        }
        let _ = std::fs::remove_file(&log);
    }

    // ---- does a given-up connection say that a wait was one for another computer?

    /// Opens `path` again and again, each time as if nothing were known about it. When each wait began and ended.
    fn waits(path: impl Fn(u32) -> String, times: u32, pause: u64) -> Vec<(i64, i64, bool)> {
        (0..times)
            .map(|i| {
                std::thread::sleep(Duration::from_millis(pause));
                let mut q = [0; 2];
                unsafe { QueryPerformanceCounter(&mut q[0]) };
                let ok = std::fs::File::open(path(i)).is_ok();
                unsafe { QueryPerformanceCounter(&mut q[1]) };
                (q[0], q[1], ok)
            })
            .collect()
    }
    /// Somebody has the file so that Windows must ask him before it lets others in, and he takes his time.
    fn slow_holder(file: &str, on: impl Fn() -> bool) {
        let mut n = 0u64;
        while on() {
            let Ok(f) = std::fs::OpenOptions::new().read(true).write(true).share_mode(7).custom_flags(0x4000_0000).open(file) else { continue };
            // FSCTL_REQUEST_BATCH_OPLOCK
            let (mut late, e) = ([0usize; 4], unsafe { CreateEventW(0, 1, 0, 0) });
            late[3] = e as usize;
            unsafe {
                DeviceIoControl(f.as_raw_handle(), 0x9_0008, 0, 0, 0, 0, 0, late.as_mut_ptr());
                WaitForSingleObject(e, 5000); // somebody has come
            }
            n = n * 7 % 11 + 1;
            std::thread::sleep(Duration::from_millis(300 + 170 * n));
            drop(f);
            std::thread::sleep(Duration::from_millis(5));
            unsafe { CloseHandle(e) };
        }
    }
    fn given_up() {
        let folder = std::env::current_dir().unwrap().join("shared");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("quick.txt"), "x").unwrap();
        std::fs::write(folder.join("slow.txt"), "x").unwrap();
        let share = Command::new("net").args(["share", &format!("hhtest={}", folder.display()), "/grant:everyone,full"]).output();
        println!("share: {:?}", share.map(|o| o.status.code()));
        // The address under which this computer would speak to others; nothing is sent.
        let own = std::net::UdpSocket::bind("0.0.0.0:0").and_then(|s| s.connect("192.0.2.1:9").and_then(|_| s.local_addr())).map_or("127.0.0.1".into(), |a| a.ip().to_string());
        let log = std::env::current_dir().unwrap().join("folder.etl").display().to_string();
        stop();
        let rc = unsafe { StartTraceW(&mut 0, wide(SESSION).as_ptr(), &mut properties(&log)) };
        let end = Instant::now() + Duration::from_secs(80);
        let on = move || Instant::now() < end;
        let slow = folder.join("slow.txt").display().to_string();
        let mut all: Vec<(&str, Vec<(i64, i64, bool)>)> = vec![];
        std::thread::scope(|s| {
            s.spawn(|| slow_holder(&slow, on));
            let own = &own;
            let dead: Vec<_> = (0..8u32).map(|k| s.spawn(move || waits(|i| format!(r"\\192.0.2.{}\one\two.txt", 10 + 10 * k + i), 3, 130 * k as u64 + 50))).collect();
            let quick = s.spawn(move || {
                let mut v = vec![];
                while on() {
                    v.extend(waits(|_| format!(r"\\{own}\hhtest\quick.txt"), 20, 10));
                }
                v
            });
            let slow = s.spawn(move || {
                let mut v = vec![];
                while on() {
                    v.extend(waits(|_| format!(r"\\{own}\hhtest\slow.txt"), 1, 20));
                }
                v
            });
            all.push(("a dead folder", dead.into_iter().flat_map(|d| d.join().unwrap()).collect()));
            all.push(("a living folder", quick.join().unwrap()));
            all.push(("a slow folder", slow.join().unwrap()));
        });
        println!("recording {rc}, {}", stop());
        let mut f = 0;
        unsafe { QueryPerformanceFrequency(&mut f) };
        // Connections of Windows itself to the folders of others: tried again, then given up, never made.
        let (mut again, mut ends): (HashMap<Vec<u8>, (i64, u32)>, Vec<(i64, u32, i64)>) = Default::default();
        let mut kinds: BTreeMap<u16, u32> = BTreeMap::new();
        let _ = lagcam_etl::raw(&std::fs::read(&log).unwrap_or_default(), |e| {
            let at = if e.hook & 0x10 != 0 && e.hook != 0x0610 || e.hook == 0x0620 { 40 } else { 16 };
            let (Some(both), Some(port)) = (e.data.get(8..at + 4), e.data.get(at..at + 2)) else { return };
            let (to, from) = both[..at - 8].split_at((at - 8) / 2);
            if e.hook >> 8 != 6 || e.data[..4] != [4, 0, 0, 0] || ![445, 139].contains(&u16::from_be_bytes([port[0], port[1]])) || to == from {
                return;
            }
            *kinds.entry(e.hook).or_default() += 1;
            match e.hook {
                0x0610 | 0x0620 => again.entry(both.to_vec()).or_insert((e.ts as i64, 0)).1 += 1,
                0x060d | 0x061d => ends.extend(again.remove(both).map(|n| (e.ts as i64, n.1, n.0))),
                0x060c | 0x061c => drop(again.remove(both)),
                _ => {}
            }
        });
        ends.sort_unstable();
        println!("connections given up: {}, tries before that {:?}; events by kind {kinds:x?}", ends.len(), ends.iter().map(|x| x.1).collect::<Vec<_>>());
        let ms = |t: i64| t as f64 * 1e3 / f as f64;
        for (what, v) in &all {
            for long in [false, true] {
                let of: Vec<_> = v.iter().filter(|w| (ms(w.1 - w.0) >= 200.0) == long).collect();
                // the last one given up during this wait
                let mut before: Vec<f64> = of.iter().filter_map(|w| ends.iter().rev().find(|x| x.0 <= w.1 && x.0 > w.0).map(|x| ms(w.1 - x.0))).collect();
                before.sort_by(f64::total_cmp);
                // the same, but only if all the tries were made during this wait, the first one at least half a second after it began
                let strict = |w: &&&(i64, i64, bool)| ends.iter().any(|x| x.0 <= w.1 && ms(w.1 - x.0) <= 2.0 && x.1 >= 2 && ms(x.2 - w.0) >= 500.0);
                let strict = of.iter().filter(strict).count();
                let took: Vec<f64> = of.iter().map(|w| ms(w.1 - w.0)).collect();
                let near = [1.0, 2.0, 5.0, 20.0].map(|n| before.iter().filter(|b| **b <= n).count());
                println!(
                    "{what}, {}: {} waits, {} opened, {:.0} to {:.0} ms; one was given up at most 1, 2, 5, 20 ms before the end: {near:?}; all its tries in this wait: {strict}; all: {:.1?}",
                    if long { "0.2 s or more" } else { "shorter" },
                    of.len(),
                    of.iter().filter(|w| w.2).count(),
                    took.iter().copied().fold(f64::MAX, f64::min).min(1e9),
                    took.iter().copied().fold(0.0, f64::max),
                    &before[..before.len().min(30)]
                );
            }
        }
        let _ = Command::new("net").args(["share", "hhtest", "/delete", "/y"]).output();
        let _ = std::fs::remove_file(&log);
    }

    // ---- when was a program started?

    /// Interrupt time and counter of now. The first does not change when somebody sets the clock.
    fn both() -> (u64, i64) {
        let (mut a, mut q, mut b) = (0, 0, 0);
        unsafe {
            QueryInterruptTimePrecise(&mut a);
            QueryPerformanceCounter(&mut q);
            QueryInterruptTimePrecise(&mut b);
        }
        (a / 2 + b / 2, q)
    }
    /// The start of a program as a value of the counter; or why not.
    fn started(pid: u32) -> Result<(i64, [u64; 7]), String> {
        unsafe {
            let h = OpenProcess(0x1000, 0, pid);
            if h == 0 {
                return Err(format!("cannot be opened: {}", std::io::Error::last_os_error().raw_os_error().unwrap_or(0)));
            }
            let (mut b, mut got, mut f) = ([0u64; 128], 0, 0);
            let rc = NtQueryInformationProcess(h, 64, b.as_mut_ptr(), 1024, &mut got);
            CloseHandle(h);
            if rc < 0 {
                return Err(format!("no answer: {rc:08x}, wants {got}"));
            }
            QueryPerformanceFrequency(&mut f);
            let (i, q) = both();
            let first = [b[0], b[1], b[2], b[3], b[4], b[5], i];
            Ok((q - ((i as i64 - b[3] as i64) as i128 * f as i128 / 10_000_000) as i64, first))
        }
    }
    fn born() {
        let log = std::env::current_dir().unwrap().join("born.etl").display().to_string();
        stop();
        println!("the recording starts: {}", unsafe { StartTraceW(&mut 0, wide(SESSION).as_ptr(), &mut properties(&log)) });
        let mut f = 0;
        unsafe { QueryPerformanceFrequency(&mut f) };
        let ms = |t: i64| t as f64 * 1e3 / f as f64;
        let mut all: Vec<(u32, i64, i64, Child)> = vec![];
        for i in 0..40 {
            let before = both().1;
            let c = start("clock", 60);
            all.push((c.id(), before, both().1, c));
            std::thread::sleep(Duration::from_millis(37 + i));
        }
        // Asked now and once more later: does it stay the same?
        let ask = || all.iter().map(|a| started(a.0)).collect::<Vec<_>>();
        let now = ask();
        std::thread::sleep(Duration::from_secs(10));
        let later = ask();
        let mut pids = [0u32; 4096];
        let mut got = 0;
        unsafe { K32EnumProcesses(pids.as_mut_ptr(), 16384, &mut got) };
        let everybody: Vec<_> = pids[..got as usize / 4].iter().map(|p| (*p, started(*p))).collect();
        stop();
        let bytes = std::fs::read(&log).unwrap_or_default();
        let mut in_file = HashMap::new();
        let _ = lagcam_etl::raw(&bytes, |e| {
            if e.hook == 0x0301 && e.data.len() > 12 {
                in_file.insert(u32::from_le_bytes([e.data[8], e.data[9], e.data[10], e.data[11]]), e.ts as i64);
            }
        });
        let (mut errors, mut drift) = (vec![], 0f64);
        for ((a, now), later) in all.iter().zip(&now).zip(&later) {
            let Some(real) = in_file.get(&a.0) else {
                println!("{} is not in the recording", a.0);
                continue;
            };
            match (now, later) {
                (Ok(n), Ok(l)) => {
                    errors.push(ms(n.0 - real));
                    drift = drift.max(ms(l.0 - n.0).abs());
                    if errors.len() < 4 {
                        println!("{}: started {:.2} to {:.2} ms around the event, Windows says {:+.2}; fields {:x?}", a.0, ms(a.1 - real), ms(a.2 - real), ms(n.0 - real), n.1);
                    }
                }
                (n, _) => println!("{}: {n:?}", a.0),
            }
        }
        errors.sort_by(f64::total_cmp);
        println!("{} programs: Windows' number minus the event: {:.2} to {:.2} ms, middle {:.2}; asked 10 s later it differs by {drift:.3} ms", errors.len(), errors.first().unwrap_or(&0.0), errors.last().unwrap_or(&0.0), errors.get(errors.len() / 2).unwrap_or(&0.0));
        let bad: Vec<_> = everybody.iter().filter_map(|(p, r)| r.as_ref().err().map(|e| format!("{p} {e}"))).collect();
        println!("all {} programs: {} without an answer: {bad:?}", everybody.len(), bad.len());
        let mut old: Vec<i64> = everybody.iter().filter_map(|(_, r)| r.as_ref().ok().map(|r| r.0)).collect();
        old.sort();
        println!("the oldest, in seconds after the counter began: {:?}", old.iter().take(6).map(|t| (ms(*t) / 10.0).round() / 100.0).collect::<Vec<_>>());
        all.iter_mut().for_each(|a| drop((a.3.kill(), a.3.wait())));
        let _ = std::fs::remove_file(&log);
    }

    // ---- the recording

    fn start(what: &str, seconds: u64) -> Child {
        Command::new(std::env::current_exe().unwrap()).args(["--child", what, &seconds.to_string()]).stdout(Stdio::null()).stdin(Stdio::null()).spawn().unwrap()
    }
    #[derive(Default)]
    struct Sum {
        n: u32,
        ms: f64,
        longest: f64,
        by: BTreeMap<String, u32>,
    }
    const NAMES: [(u8, &str); 14] = [
        (0, "Executive"), (1, "FreePage"), (4, "Delay"), (6, "UserRequest"), (8, "WrFreePage"), (13, "WrUserRequest"), (15, "WrQueue"), (16, "WrLpcReceive"),
        (17, "WrLpcReply"), (24, "WrCpuRateControl"), (27, "WrResource"), (28, "WrPushLock"), (34, "WrFastMutex"), (35, "WrGuardedMutex"),
    ];
    /// The waits of the first threads of these programs or, without programs, of the whole computer. `most`: so many lines.
    fn table(bytes: &[u8], pids: &[u32], first: bool, only: &[u8]) {
        let Ok(r) = read_with(bytes, &Known::default()) else { return println!("  cannot be read") };
        let mut reasons = HashMap::new();
        // How Windows raises the woken thread's priority: why, and by how much.
        let mut raised = HashMap::new();
        let mut opened = HashMap::new();
        let _ = lagcam_etl::raw(bytes, |e| {
            if e.hook == 0x0524 && e.data.len() > 14 {
                reasons.insert((e.cpu, r.ns(e.ts)), (e.data[12], e.data[14]));
            }
            if e.hook == 0x0532 && e.data.len() > 5 {
                raised.insert((u32::from_le_bytes([e.data[0], e.data[1], e.data[2], e.data[3]]), r.ns(e.ts)), (e.data[4], e.data[5] as i8));
            }
            if matches!(e.hook, 0x0501 | 0x0503) && e.data.len() > 8 {
                let u = |i: usize| u32::from_le_bytes([e.data[i], e.data[i + 1], e.data[i + 2], e.data[i + 3]]);
                opened.entry(u(0)).or_insert(u(4));
            }
        });
        let t = &r.trace;
        let ours = |tid: Tid| {
            t.threads.get(&tid).is_some_and(|x| pids.is_empty() && x.pid != 0 || pids.contains(&x.pid) && (!first || opened.get(&x.pid) == Some(&tid)))
        };
        let mut off: HashMap<Tid, (Ns, (u8, u8), Option<String>)> = HashMap::new();
        let mut sums: BTreeMap<(u8, u8), Sum> = BTreeMap::new();
        let mut of_system = BTreeMap::<u8, (u32, f64)>::new();
        let mut ran = 0;
        for e in &t.events {
            match e.kind {
                Kind::Switch { cpu, prev, next, .. } => {
                    let (reason, state) = reasons.get(&(cpu, e.t)).copied().unwrap_or((255, 0));
                    if let Some((since, reason, by)) = off.remove(&next) {
                        let s = sums.entry(reason).or_default();
                        let ms = (e.t - since) as f64 / 1e6;
                        s.n += 1;
                        s.ms += ms;
                        s.longest = s.longest.max(ms);
                        if t.threads.get(&next).is_some_and(|x| x.pid == 4) {
                            let s = of_system.entry(reason.0).or_default();
                            *s = (s.0 + 1, s.1 + ms);
                        }
                        *s.by.entry(by.unwrap_or("nobody".into())).or_default() += 1;
                    }
                    if prev != 0 && ours(prev) {
                        off.insert(prev, (e.t, (reason, state), None));
                    }
                    ran += ours(next) as u32;
                }
                Kind::Wake { target, by } => {
                    if let Some(o) = off.get_mut(&target) {
                        let more = raised.get(&(target, e.t)).map_or(String::new(), |r| format!(" {}/{}", r.0, r.1));
                        o.2.get_or_insert_with(|| match by {
                            Waker::Thread(w) if t.threads.get(&w).is_some_and(|x| x.pid == 4) => "System's thread".into(),
                            Waker::Thread(_) => "thread".into(),
                            Waker::Driver(d) => t.strings[d as usize].clone(),
                            x => format!("{x:?}"),
                        } + &more);
                    }
                }
                _ => {}
            }
        }
        println!("  {} events, {} lost; they ran {ran} times", t.events.len(), t.lost);
        for ((reason, state), s) in sums.iter().filter(|s| only.is_empty() || only.contains(&s.0 .0)) {
            let name = NAMES.iter().find(|n| n.0 == *reason).map_or("", |n| n.1);
            let mut by: Vec<_> = s.by.iter().collect();
            by.sort_by_key(|b| std::cmp::Reverse(*b.1));
            let by: Vec<_> = by.iter().take(9).map(|b| format!("{} {}", b.1, b.0)).collect();
            let state = ["", " (ready)", " (runs)", "", "", "", "", " (nearly ready)"].get(*state as usize).copied().unwrap_or(" (other)");
            let system = of_system.get(reason).filter(|_| !only.is_empty()).map_or(String::new(), |s| format!(" ({} times {:.0} ms of System)", s.0, s.1));
            println!("  {reason:>3} {name:16}{state} {:>7} times {:>9.0} ms{system}, longest {:>8.2}; ended by {}", s.n, s.ms, s.longest, by.join(", "));
        }
    }
    const RARE: [u8; 8] = [1, 8, 24, 27, 28, 29, 34, 35];

    pub fn main() {
        let args: Vec<String> = std::env::args().skip(1).collect();
        if args.first().is_some_and(|a| a == "--child") {
            return child(&args[1], args[2].parse().unwrap());
        }
        if args.first().is_some_and(|a| a == "--folder") {
            return folder();
        }
        if args.first().is_some_and(|a| a == "--given-up") {
            return given_up();
        }
        if args.first().is_some_and(|a| a == "--born") {
            return born();
        }
        let seconds: u64 = args.first().and_then(|a| a.parse().ok()).unwrap_or(4);
        let log = std::env::current_dir().unwrap().join("reasons.etl").display().to_string();
        // what is said about it, who takes part (the first one is looked at), only the first thread, a job's limit
        let scenes: [(&str, &[&str], bool, Option<[u32; 2]>); 20] = [
            ("nothing", &[], false, None),
            ("computes", &["compute"], true, None),
            ("computes, may use 10% of the computer (hard limit)", &["compute"], true, Some([1 | 4, 1000])),
            ("computes, a job with a weight only", &["compute"], true, Some([1 | 2, 2])),
            ("computes with a weight only, all processors wanted", &["compute", "compute", "compute", "compute", "compute", "compute"], true, Some([1 | 2, 1])),
            ("eight threads work with the same files", &["files"], false, None),
            ("SendMessage to the window of another program", &["send", "window"], true, None),
            ("GetMessage", &["messages"], true, None),
            ("asks the service manager", &["services"], true, None),
            ("waits for a lock", &["lock"], true, None),
            ("waits for a lock, data arrives", &["load lock"], true, None),
            ("waits for the disk", &["disk"], true, None),
            ("waits for the disk, data arrives", &["load disk"], true, None),
            ("waits with a time limit, data arrives", &["load clock"], true, None),
            ("sleeps, data arrives", &["load sleep"], true, None),
            ("the window of another program, data arrives", &["load send", "window"], true, None),
            ("asks a server", &["server"], true, None),
            ("asks a server, data arrives", &["load server"], true, None),
            ("eats all memory", &["eat"], false, None),
            ("nothing, afterwards", &[], false, None),
        ];
        for (name, who, first, limit) in scenes {
            let time = if who.contains(&"eat") { 25 } else { seconds };
            stop();
            let rc = unsafe { StartTraceW(&mut 0, wide(SESSION).as_ptr(), &mut properties(&log)) };
            println!("== {name}{}", if rc == 0 { String::new() } else { format!(": the recording does not start, {rc}") });
            let mut all: Vec<Child> = who.iter().map(|w| start(w, time)).collect();
            if let Some(l) = limit {
                unsafe {
                    let job = CreateJobObjectW(0, 0);
                    let ok = [SetInformationJobObject(job, 15, &l, 8), AssignProcessToJobObject(job, all[0].as_raw_handle())];
                    println!("  the job: {ok:?}");
                }
            }
            if who.is_empty() {
                std::thread::sleep(Duration::from_secs(time));
            }
            let pids: Vec<u32> = all.iter().map(Child::id).collect();
            for (c, w) in all.iter_mut().zip(who) {
                if *w != "window" {
                    let _ = c.wait();
                }
            }
            stop();
            all.iter_mut().for_each(|c| drop((c.kill(), c.wait())));
            let bytes = std::fs::read(&log).unwrap_or_default();
            if !pids.is_empty() {
                table(&bytes, &pids[..1], first, &[]);
            }
            println!("  the whole computer:");
            table(&bytes, &[], false, &RARE);
        }
        let _ = std::fs::remove_file(&log);
    }
}
