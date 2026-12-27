//! waits <list.txt> [rounds] [--record=x.etl] [--more[=mask]] [--load]
//!
//! Waits on purpose, in ways whose cause is known, one kind after the
//! other, each in a thread of its own. Writes when each wait began and ended, so that
//! `etlinfo x.etl --rounds=list.txt` can show what the reader made of it. Windows only.
//!
//! --record: also records it (administrators only), --more: with the kernel's timer and network
//! events (the groups in the hexadecimal mask, 20000 = timers), --load: while twice as many threads as processors are computing.
#[cfg(not(windows))]
fn main() {
    eprintln!("this program only does something on Windows");
}

#[cfg(windows)]
fn main() {
    real::main()
}

#[cfg(windows)]
mod real {
    use std::io::{Read, Seek, SeekFrom, Write};
    use std::net::{TcpListener, TcpStream, ToSocketAddrs, UdpSocket};
    use std::os::windows::{fs::OpenOptionsExt, io::AsRawHandle, io::AsRawSocket};
    use std::process::{Command, Stdio};
    use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    #[link(name = "kernel32")]
    extern "system" {
        fn QueryPerformanceCounter(t: *mut i64) -> i32;
        fn GetCurrentThreadId() -> u32;
        fn Sleep(ms: u32);
        fn CreateEventW(security: usize, manual: i32, set: i32, name: *const u16) -> isize;
        fn SetEvent(h: isize) -> i32;
        fn WaitForSingleObject(h: isize, ms: u32) -> u32;
        fn AcquireSRWLockExclusive(lock: *mut usize);
        fn ReleaseSRWLockExclusive(lock: *mut usize);
        fn SleepConditionVariableSRW(cond: *mut usize, lock: *mut usize, ms: u32, flags: u32) -> i32;
    }
    /// OVERLAPPED on 64-bit Windows: two results, the offset, an event.
    type Overlapped = [u64; 4];
    #[link(name = "kernel32")]
    extern "system" {
        fn CreateIoCompletionPort(file: isize, port: isize, key: usize, threads: u32) -> isize;
        fn GetQueuedCompletionStatus(port: isize, bytes: *mut u32, key: *mut usize, o: *mut usize, ms: u32) -> i32;
        fn ReadFile(file: isize, to: *mut u8, len: u32, read: *mut u32, o: *mut Overlapped) -> i32;
    }
    #[link(name = "winhttp")]
    extern "system" {
        fn WinHttpOpen(agent: *const u16, access: u32, proxy: usize, bypass: usize, flags: u32) -> isize;
        fn WinHttpConnect(h: isize, host: *const u16, port: u16, zero: u32) -> isize;
        fn WinHttpOpenRequest(h: isize, verb: *const u16, path: *const u16, version: usize, referrer: usize, types: usize, flags: u32) -> isize;
        fn WinHttpSendRequest(h: isize, headers: usize, n: u32, more: usize, m: u32, total: u32, context: usize) -> i32;
        fn WinHttpReceiveResponse(h: isize, zero: usize) -> i32;
        fn WinHttpCloseHandle(h: isize) -> i32;
    }
    #[link(name = "advapi32")]
    extern "system" {
        fn StartTraceW(session: *mut u64, name: *const u16, p: *mut Properties) -> u32;
        fn ControlTraceW(session: u64, name: *const u16, p: *mut Properties, code: u32) -> u32;
        fn TraceSetInformation(session: u64, class: u32, mask: *const [u32; 8], len: u32) -> u32;
        fn TraceQueryInformation(session: u64, class: u32, mask: *mut [u32; 8], len: u32, got: *mut u32) -> u32;
    }

    /// EVENT_TRACE_PROPERTIES of 64-bit Windows, with room for the two names behind it.
    #[repr(C, align(8))]
    struct Properties {
        n: [u32; 30],
        names: [u16; 1024],
    }
    fn properties(file: &str) -> Properties {
        let mut p = Properties { n: [0; 30], names: [0; 1024] };
        p.n[0] = std::mem::size_of::<Properties>() as u32;
        p.n[6..10].copy_from_slice(&[0x6c1a9a5e, 0x4d2b7f10, 0x9f3e21b4, 0x57c8d06a]);
        p.n[10] = 1; // performance counter
        p.n[11] = 0x2_0000; // WNODE_FLAG_TRACED_GUID
        p.n[12] = 256; // KB per buffer
        p.n[13] = 64;
        p.n[14] = 256;
        p.n[16] = 0x0200_0001; // system logger, one file from start to end
        // Processes, threads, drivers, switches, routines, interrupts, disk (with starts), wake-ups, page faults
        p.n[18] = 0x1 | 0x2 | 0x4 | 0x10 | 0x20 | 0x40 | 0x100 | 0x400 | 0x800 | 0x2000;
        p.n[28] = 120 + 1024;
        p.n[29] = 120;
        p.names[512..512 + file.len()].copy_from_slice(&file.encode_utf16().collect::<Vec<_>>());
        p
    }
    const SESSION: &str = "Hitchhound known waits";

    /// Starts a recording into `file`; `more` = with timer and network events.
    fn record(file: &str, more: Option<u32>) -> Result<(), String> {
        stop();
        let (mut h, mut p) = (0, properties(file));
        p.n[18] |= if more.is_some() { 0x1_0000 } else { 0 }; // EVENT_TRACE_FLAG_NETWORK_TCPIP
        let rc = unsafe { StartTraceW(&mut h, wide(SESSION).as_ptr(), &mut p) };
        if rc != 0 {
            return Err(format!("StartTrace: {rc}"));
        }
        if let Some(more) = more {
            // The kernel's extra groups: PERF_TIMER 20000, PERF_CLOCK_INTERRUPT 40000, PERF_CLOCK_TIMER 100000.
            let mut mask = [0u32; 8];
            let q = unsafe { TraceQueryInformation(h, 4, &mut mask, 32, std::ptr::null_mut()) };
            let before = mask;
            mask[2] |= more;
            let s = unsafe { TraceSetInformation(h, 4, &mask, 32) };
            println!("extra events: query {q}, set {s}, mask was {before:x?}");
        }
        Ok(())
    }
    fn stop() -> u32 {
        unsafe { ControlTraceW(0, wide(SESSION).as_ptr(), &mut properties(""), 1) }
    }

    #[link(name = "user32")]
    extern "system" {
        fn SetTimer(window: isize, id: usize, ms: u32, f: usize) -> usize;
        /// `msg`: 48 bytes on 64-bit Windows, 28 on 32-bit.
        fn GetMessageW(msg: *mut [u64; 6], window: isize, first: u32, last: u32) -> i32;
    }

    fn now() -> i64 {
        let mut t = 0;
        unsafe { QueryPerformanceCounter(&mut t) };
        t
    }
    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain([0]).collect()
    }
    /// An event that resets itself; a name makes it visible to the other process.
    fn event(name: &str) -> isize {
        let w = wide(name);
        let h = unsafe { CreateEventW(0, 0, 0, if name.is_empty() { std::ptr::null() } else { w.as_ptr() }) };
        assert!(h != 0, "CreateEventW");
        h
    }
    fn set(h: isize) {
        unsafe { SetEvent(h) };
    }
    fn wait(h: isize, ms: u32) -> u32 {
        unsafe { WaitForSingleObject(h, ms) }
    }

    struct Runs {
        rounds: u32,
        list: String,
    }
    impl Runs {
        fn few<T>(&mut self, n: u32, name: &str, prepare: impl FnMut(u32) -> Option<T> + Send, round: impl FnMut(T) + Send) {
            let all = std::mem::replace(&mut self.rounds, n);
            self.kind(name, prepare, round);
            self.rounds = all;
        }
        /// `prepare` runs outside the measured part and gives something to `round`.
        fn kind<T>(&mut self, name: &str, mut prepare: impl FnMut(u32) -> Option<T> + Send, mut round: impl FnMut(T) + Send) {
            let n = self.rounds;
            let lines = std::thread::scope(|s| {
                let run = move || {
                    let tid = unsafe { GetCurrentThreadId() };
                    let mut lines = String::new();
                    for i in 0..n {
                        let Some(x) = prepare(i) else { continue };
                        let from = now();
                        round(x);
                        lines += &format!("{from} {} {tid} {name}\n", now());
                    }
                    lines
                };
                std::thread::Builder::new().name(name.into()).spawn_scoped(s, run).unwrap().join()
            });
            match lines {
                Ok(l) => self.list += &l,
                Err(_) => eprintln!("{name}: failed"),
            }
        }
    }

    const ASK: &str = "Local\\lagcam-waits-ask";
    const ANSWER: &str = "Local\\lagcam-waits-answer";

    /// A connection to a web server far away with the first part of a request already sent.
    fn far() -> Option<TcpStream> {
        let c = TcpStream::connect_timeout(&"github.com:80".to_socket_addrs().ok()?.next()?, Duration::from_millis(500)).ok()?;
        c.set_read_timeout(Some(Duration::from_secs(2))).ok()?;
        c.set_nodelay(true).ok()?;
        (&c).write_all(b"HEAD / HTTP/1.1\r\nHost: github.com\r\nConnection: close\r\n").ok()?;
        Some(c)
    }

    pub fn main() {
        let args: Vec<String> = std::env::args().skip(1).collect();
        if args.first().is_some_and(|a| a == "--other-process") {
            let (ask, answer) = (event(ASK), event(ANSWER));
            std::thread::spawn(|| {
                // Answers a byte on the pipe with a byte.
                while std::io::stdin().read_exact(&mut [0]).is_ok() {
                    unsafe { Sleep(5) };
                    let mut o = std::io::stdout();
                    let _ = o.write_all(&[1]).and_then(|_| o.flush());
                }
            });
            set(answer);
            while wait(ask, 60_000) == 0 {
                unsafe { Sleep(5) };
                set(answer);
            }
            return;
        }
        let (options, plain): (Vec<_>, Vec<_>) = args.iter().partition(|a| a.starts_with("--"));
        let has = |o: &str| options.iter().any(|a| *a == o);
        let Some(out) = plain.first() else { return eprintln!("waits <list.txt> [rounds] [--record=x.etl] [--more] [--load]") };
        let n = plain.get(1).and_then(|n| n.parse().ok()).unwrap_or(20);
        let etl = options.iter().find_map(|a| a.strip_prefix("--record="));
        let more = options.iter().find_map(|a| a.strip_prefix("--more")).map(|m| u32::from_str_radix(m.trim_start_matches('='), 16).unwrap_or(0x2_0000));
        if let Some(e) = etl.map(|f| record(f, more)).and_then(|r| r.err()) {
            eprintln!("{e}");
            std::process::exit(1);
        }
        let done = Arc::new(AtomicBool::new(false));
        if has("--load") {
            for _ in 0..2 * std::thread::available_parallelism().map_or(4, |n| n.get()) {
                let done = done.clone();
                std::thread::spawn(move || while !done.load(Relaxed) {});
            }
        }
        let list = all_kinds(n);
        done.store(true, Relaxed);
        if etl.is_some() {
            println!("recording stopped: {}", stop());
        }
        std::fs::write(out, list).unwrap();
    }

    fn all_kinds(n: u32) -> String {
        let mut r = Runs { rounds: n, list: String::new() };
        let some = |_| Some(());

        // The clock.
        r.kind("thread::sleep 15", some, |_| std::thread::sleep(Duration::from_millis(15)));
        r.kind("Sleep 15", some, |_| unsafe { Sleep(15) });
        let nobody = event("");
        for (ms, n) in [(1, n), (5, n), (15, n), (16, n), (50, n), (300, 5), (2000, 2)] {
            r.few(n, &format!("time limit {ms}"), some, |_| {
                wait(nobody, ms);
            });
        }
        r.kind("SleepConditionVariable 15", some, |_| {
            let (mut lock, mut cond) = (0, 0);
            unsafe {
                AcquireSRWLockExclusive(&mut lock);
                SleepConditionVariableSRW(&mut cond, &mut lock, 15, 0);
                ReleaseSRWLockExclusive(&mut lock);
            }
        });
        r.kind("GetMessage, SetTimer", |i| (i > 0 || unsafe { SetTimer(0, 0, 15, 0) } != 0).then_some(()), |_| unsafe {
            GetMessageW(&mut [0; 6], 0, 0, 0);
        });

        // Another thread of this program.
        let (ask, answer) = (event(""), event(""));
        std::thread::spawn(move || {
            while wait(ask, 60_000) == 0 {
                unsafe { Sleep(5) };
                set(answer);
            }
        });
        r.kind("event from own thread", some, |_| {
            set(ask);
            wait(answer, 1000);
        });
        let lock = Arc::new(Mutex::new(()));
        let held = lock.clone();
        let (take, taken) = (event(""), event(""));
        std::thread::spawn(move || {
            while wait(take, 60_000) == 0 {
                let _guard = held.lock();
                set(taken);
                unsafe { Sleep(5) };
            }
        });
        r.kind("lock held by own thread", |_| {
            set(take);
            (wait(taken, 1000) == 0).then_some(())
        }, |_| drop(lock.lock()));

        // Another process.
        let (ask, answer) = (event(ASK), event(ANSWER));
        let child = std::env::current_exe().and_then(|me| Command::new(me).arg("--other-process").stdin(Stdio::piped()).stdout(Stdio::piped()).spawn());
        if let Ok(mut c) = child {
            if wait(answer, 10_000) == 0 {
                r.kind("event from another process", some, |_| {
                    set(ask);
                    wait(answer, 1000);
                });
            }
            let (mut to, mut from) = (c.stdin.take().unwrap(), c.stdout.take().unwrap());
            r.kind("pipe from another process", some, |_| {
                let _ = to.write_all(&[1]);
                let _ = from.read_exact(&mut [0]);
            });
            let _ = c.kill();
        }

        // This computer's own network.
        for ms in [0, 5, 300] {
            let server = TcpListener::bind("127.0.0.1:0").unwrap();
            let address = server.local_addr().unwrap();
            std::thread::spawn(move || {
                let mut c = server.accept().unwrap().0;
                let _ = c.set_nodelay(true);
                while c.read_exact(&mut [0]).is_ok() {
                    if ms > 0 {
                        unsafe { Sleep(ms) };
                    }
                    let _ = c.write_all(&[1]);
                }
            });
            let mut c = TcpStream::connect(address).unwrap();
            let _ = c.set_nodelay(true);
            r.few(if ms == 300 { 5 } else { n }, &format!("localhost tcp after {ms}"), some, |_| {
                let _ = c.write_all(&[1]);
                let _ = c.read_exact(&mut [0]);
            });
        }
        let server = UdpSocket::bind("127.0.0.1:0").unwrap();
        let u = UdpSocket::bind("127.0.0.1:0").unwrap();
        let _ = (u.connect(server.local_addr().unwrap()), u.set_read_timeout(Some(Duration::from_secs(1))));
        std::thread::spawn(move || {
            while let Ok((_, who)) = server.recv_from(&mut [0; 9]) {
                unsafe { Sleep(5) };
                let _ = server.send_to(&[1], who);
            }
        });
        r.kind("localhost udp after 5", some, |_| {
            let _ = u.send(&[1]);
            let _ = u.recv(&mut [0; 9]);
        });

        // The real network.
        r.kind("github.com", |_| far(), |mut c| {
            let _ = c.write_all(b"\r\n");
            let _ = c.read(&mut [0; 512]);
        });
        r.few(5, "github.com after 300", |_| far(), |mut c| {
            // The request is completed by somebody else while we wait.
            let mut other = c.try_clone().unwrap();
            std::thread::spawn(move || {
                unsafe { Sleep(300) };
                let _ = other.write_all(b"\r\n");
            });
            let _ = c.read(&mut [0; 512]);
        });
        r.kind("github.com, completion port", |_| far(), |mut c| unsafe {
            let port = CreateIoCompletionPort(c.as_raw_socket() as isize, 0, 0, 1);
            let (mut to, mut o, mut n, mut key, mut which) = ([0u8; 512], Overlapped::default(), 0, 0, 0);
            ReadFile(c.as_raw_socket() as isize, to.as_mut_ptr(), 512, std::ptr::null_mut(), &mut o);
            let _ = c.write_all(b"\r\n");
            GetQueuedCompletionStatus(port, &mut n, &mut key, &mut which, 60_000);
        });
        let u = UdpSocket::bind("0.0.0.0:0").unwrap();
        let _ = u.set_read_timeout(Some(Duration::from_millis(500)));
        // The name server of Microsoft's cloud, or a public one.
        let query = b"\x12\x34\x01\x00\x00\x01\x00\x00\x00\x00\x00\x00\x06github\x03com\x00\x00\x01\x00\x01";
        for server in ["168.63.129.16:53", "1.1.1.1:53"] {
            let _ = u.send_to(query, server);
            if u.recv(&mut [0; 512]).is_ok() {
                r.kind(if server.starts_with('1') && server.len() == 10 { "udp name answer (public)" } else { "udp name answer" }, some, |_| {
                    let _ = u.send_to(query, server);
                    let _ = u.recv(&mut [0; 512]);
                });
                break;
            }
        }
        unsafe {
            let h = WinHttpOpen(wide("waits").as_ptr(), 0, 0, 0, 0);
            let c = WinHttpConnect(h, wide("github.com").as_ptr(), 443, 0);
            r.kind("https by WinHTTP", |_| Some(WinHttpOpenRequest(c, wide("HEAD").as_ptr(), wide("/robots.txt").as_ptr(), 0, 0, 0, 0x80_0000)), |q| {
                WinHttpSendRequest(q, 0, 0, 0, 0, 0, 0);
                WinHttpReceiveResponse(q, 0);
                WinHttpCloseHandle(q);
            });
        }

        // The disk.
        const PART: usize = 256 << 10;
        let path = std::env::temp_dir().join("hitchhound-waits.bin");
        let _ = std::fs::write(&path, vec![7u8; PART * 64]);
        // Past the cache: the memory must start at a multiple of the sector size.
        let mut memory = vec![0u8; PART + 4096];
        let start = memory.as_ptr().align_offset(4096);
        const NO_BUFFERING: u32 = 0x2000_0000;
        const OVERLAPPED: u32 = 0x4000_0000;
        let place = |i: u32| i as u64 * 37 % 64 * PART as u64;
        if let Ok(f) = std::fs::File::options().read(true).custom_flags(NO_BUFFERING).open(&path) {
            r.kind("disk read", |i| (&f).seek(SeekFrom::Start(place(i))).ok(), |_| {
                let _ = (&f).read_exact(&mut memory[start..start + PART]);
            });
        }
        if let Ok(f) = std::fs::File::options().read(true).custom_flags(NO_BUFFERING | OVERLAPPED).open(&path) {
            let file = f.as_raw_handle() as isize;
            let port = unsafe { CreateIoCompletionPort(file, 0, 0, 1) };
            r.kind("disk read, completion port", |i| Some(place(i)), |at| unsafe {
                let (mut o, mut n, mut key, mut which) = ([0, 0, at, 0], 0, 0, 0);
                ReadFile(file, memory[start..].as_mut_ptr(), PART as u32, std::ptr::null_mut(), &mut o);
                GetQueuedCompletionStatus(port, &mut n, &mut key, &mut which, 5000);
            });
        }
        if let Ok(f) = std::fs::File::options().write(true).open(&path) {
            r.kind("disk flush", |i| (&f).seek(SeekFrom::Start(place(i))).and_then(|_| (&f).write_all(&[i as u8; 4096])).ok(), |_| drop(f.sync_all()));
        }
        let _ = std::fs::remove_file(&path);
        r.list
    }
}
