//! A program tries a locked file again and again. Who holds the file? An experiment on real
//! Windows (administrator). 300 ms after the freeze began, a small recording of file events alone
//! runs for a quarter of a second; it says which file the frozen thread is refused, and Windows
//! says who has it open. Then the recording goes on for a moment: only if the thread is refused
//! again after the question, the one who has the file open is the one in the way. See docs/ETL.md.
//!
//! locked [rounds]     each case, by the Restart Manager and by asking the file system
//! locked --cost       what the recording costs others
#[cfg(not(windows))]
fn main() {
    eprintln!("only on Windows");
}

#[cfg(windows)]
fn main() {
    real::main();
}

#[cfg(windows)]
mod real {
    use std::collections::HashMap;
    use std::ffi::c_void;
    use std::fs::OpenOptions;
    use std::io::{BufRead, BufReader, Write};
    use std::os::windows::fs::OpenOptionsExt;
    use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
    use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
    use std::time::{Duration, Instant};

    #[link(name = "kernel32")]
    extern "system" {
        fn GetCurrentThreadId() -> u32;
        fn QueryPerformanceCounter(t: *mut u64) -> i32;
        fn CloseHandle(h: isize) -> i32;
        fn CreateFileW(name: *const u16, access: u32, share: u32, security: usize, how: u32, flags: u32, template: isize) -> isize;
        fn ReplaceFileW(old: *const u16, new: *const u16, backup: usize, flags: u32, a: usize, b: usize) -> i32;
        fn QueryDosDeviceW(drive: *const u16, to: *mut u16, len: u32) -> u32;
    }
    #[link(name = "advapi32")]
    extern "system" {
        fn StartTraceW(session: *mut u64, name: *const u16, p: *mut Properties) -> u32;
        fn ControlTraceW(session: u64, name: *const u16, p: *mut Properties, code: u32) -> u32;
    }
    #[link(name = "ntdll")]
    extern "system" {
        fn NtQueryInformationFile(file: isize, status: *mut [usize; 2], to: *mut c_void, len: u32, class: u32) -> i32;
    }
    #[link(name = "rstrtmgr")]
    extern "system" {
        fn RmStartSession(h: *mut u32, flags: u32, key: *mut u16) -> u32;
        fn RmRegisterResources(h: u32, files: u32, names: *const *const u16, a: u32, b: usize, c: u32, d: usize) -> u32;
        fn RmGetList(h: u32, need: *mut u32, have: *mut u32, to: *mut Info, reasons: *mut u32) -> u32;
        fn RmEndSession(h: u32) -> u32;
    }
    /// RM_PROCESS_INFO
    #[repr(C)]
    #[derive(Clone, Copy)]
    struct Info {
        pid: u32,
        start: [u32; 2],
        name: [u16; 256],
        service: [u16; 64],
        rest: [u32; 4],
    }

    /// EVENT_TRACE_PROPERTIES with room for the two names behind it.
    #[repr(C, align(8))]
    struct Properties {
        n: [u32; 30],
        names: [u16; 1024],
    }
    const SESSION: &str = "Hitchhound files";
    fn properties(file: &str) -> Properties {
        let mut p = Properties { n: [0; 30], names: [0; 1024] };
        p.n[0] = std::mem::size_of::<Properties>() as u32;
        p.n[6..10].copy_from_slice(&[0x6c1a9a5e, 0x4d2b7f10, 0x9f3e21b4, 0x57c8d06c]);
        p.n[10] = 1; // performance counter
        p.n[11] = 0x2_0000;
        p.n[12] = 64; // KB per buffer
        p.n[13] = 16;
        p.n[14] = 64;
        p.n[16] = 0x0200_0001; // system logger, one file from start to end
        p.n[18] = 0x0600_0000; // files: what is asked for, and what came of it
        p.n[28] = 120 + 1024;
        p.n[29] = 120;
        p.names[512..512 + file.len()].copy_from_slice(&file.encode_utf16().collect::<Vec<_>>());
        p
    }
    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain([0]).collect()
    }
    fn start(file: &str) -> u32 {
        stop();
        unsafe { StartTraceW(&mut 0, wide(SESSION).as_ptr(), &mut properties(file)) }
    }
    /// Writes what is in memory to the file. The recording goes on.
    fn flush() -> u32 {
        unsafe { ControlTraceW(0, wide(SESSION).as_ptr(), &mut properties(""), 3) }
    }
    fn stop() -> u32 {
        unsafe { ControlTraceW(0, wide(SESSION).as_ptr(), &mut properties(""), 1) }
    }

    // ---- the frozen program and those who hold files

    /// Reads orders from its input: `do <what> <ms> <file>`, `hold <r|w> <share> <file>`, `drop`.
    fn child() {
        let mut held = vec![];
        for line in std::io::stdin().lines().map_while(Result::ok) {
            let mut w = line.splitn(4, ' ');
            let (order, a, b, file) = (w.next().unwrap_or(""), w.next().unwrap_or(""), w.next().unwrap_or("0"), w.next().unwrap_or(""));
            let n: u32 = b.parse().unwrap_or(0);
            match order {
                "hold" => {
                    let f = OpenOptions::new().read(a != "w").write(a != "r").share_mode(n).open(file);
                    println!("{}", f.as_ref().err().map_or("held".into(), |e| e.to_string()));
                    held.extend(f);
                }
                "drop" => {
                    held.clear();
                    println!("dropped");
                }
                "do" => {
                    println!("{}", unsafe { GetCurrentThreadId() });
                    let end = Instant::now() + Duration::from_millis(n as u64);
                    let again = |mut f: Box<dyn FnMut() -> bool>| {
                        while Instant::now() < end && !f() {
                            std::thread::sleep(Duration::from_millis(50));
                        }
                    };
                    let file = file.to_string();
                    match a {
                        "read" => again(Box::new(move || std::fs::File::open(&file).is_ok())),
                        "write" => again(Box::new(move || OpenOptions::new().write(true).open(&file).is_ok())),
                        "writesleep" => {
                            while Instant::now() < end && OpenOptions::new().write(true).open(&file).is_err() {
                                std::thread::sleep(Duration::from_millis(50));
                            }
                            again(Box::new(|| false));
                        }
                        "delete" => again(Box::new(move || std::fs::remove_file(&file).is_ok())),
                        "replace" => again(Box::new(move || {
                            let new = format!("{file}.new");
                            std::fs::write(&new, "x").is_ok() && std::fs::rename(&new, &file).is_ok()
                        })),
                        "swap" => again(Box::new(move || {
                            let new = format!("{file}.new");
                            std::fs::write(&new, "x").is_ok() && unsafe { ReplaceFileW(wide(&file).as_ptr(), wide(&new).as_ptr(), 0, 0, 0, 0) != 0 }
                        })),
                        "once" => {
                            drop(std::fs::File::open(&file));
                            again(Box::new(|| false));
                        }
                        _ => again(Box::new(|| false)),
                    }
                    println!("done");
                }
                _ => {}
            }
        }
    }
    struct Helper {
        child: Child,
        to: ChildStdin,
        from: BufReader<ChildStdout>,
    }
    impl Helper {
        /// Runs a copy of ourselves under another name.
        fn new(name: &str) -> Helper {
            let me = std::env::current_exe().unwrap();
            let copy = me.with_file_name(name);
            std::fs::copy(&me, &copy).unwrap();
            let mut child = Command::new(copy).arg("--child").stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
            Helper { to: child.stdin.take().unwrap(), from: BufReader::new(child.stdout.take().unwrap()), child }
        }
        fn say(&mut self, order: &str) {
            writeln!(self.to, "{order}").unwrap();
            self.to.flush().unwrap();
        }
        fn hear(&mut self) -> String {
            let mut s = String::new();
            self.from.read_line(&mut s).unwrap();
            s.trim().into()
        }
        fn ask(&mut self, order: &str) -> String {
            self.say(order);
            self.hear()
        }
    }

    // ---- which file, and who has it

    /// Every refused request of a thread: Windows' answer, the file and the clock.
    fn refused(bytes: &[u8], tid: u32) -> (Vec<(u32, String, u64)>, u32) {
        let u = |d: &[u8], at: usize| d.get(at..at + 4).map_or(0, |b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]));
        let q = |d: &[u8], at: usize| u(d, at) as u64 | (u(d, at + 4) as u64) << 32;
        let (mut open, mut out, mut n) = (HashMap::new(), vec![], 0);
        let _ = lagcam_etl::raw(bytes, |e| {
            n += 1;
            match e.hook {
                0x0440 if u(e.data, 16) == tid => {
                    let name: Vec<u16> = e.data.get(32..).unwrap_or_default().chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).take_while(|c| *c != 0).collect();
                    open.insert(q(e.data, 0), String::from_utf16_lossy(&name));
                }
                0x044c => {
                    if let Some(name) = open.remove(&q(e.data, 0)).filter(|_| u(e.data, 16) >> 30 == 3) {
                        out.push((u(e.data, 16), name, e.ts));
                    }
                }
                _ => {}
            }
        });
        (out, n)
    }
    const SHARING_VIOLATION: u32 = 0xc000_0043;
    /// The file the thread was refused at least three times because somebody has it open.
    fn wanted(all: &[(u32, String, u64)]) -> Option<String> {
        let mut n: HashMap<&str, u32> = HashMap::new();
        all.iter().filter(|r| r.0 == SHARING_VIOLATION).for_each(|r| *n.entry(&r.1).or_default() += 1);
        n.into_iter().filter(|n| n.1 >= 3).max_by_key(|n| n.1).map(|n| n.0.to_string())
    }
    /// `\Device\HarddiskVolume3\a.txt` to `C:\a.txt`
    fn with_letter(path: &str) -> Option<String> {
        (b'A'..=b'Z').find_map(|c| {
            let drive = format!("{}:", c as char);
            let mut to = [0u16; 512];
            let n = unsafe { QueryDosDeviceW(wide(&drive).as_ptr(), to.as_mut_ptr(), 512) };
            let device = String::from_utf16_lossy(to[..n as usize].split(|c| *c == 0).next()?);
            let rest = path.strip_prefix(&device).filter(|r| n > 0 && r.starts_with('\\'))?;
            Some(drive + rest)
        })
    }
    fn restart_manager(path: &str) -> Result<Vec<u32>, u32> {
        let (mut h, mut key) = (0, [0u16; 64]);
        let ok = |rc: u32| if rc == 0 { Ok(()) } else { Err(rc) };
        unsafe {
            ok(RmStartSession(&mut h, 0, key.as_mut_ptr()))?;
            let name = wide(path);
            let r = ok(RmRegisterResources(h, 1, [name.as_ptr()].as_ptr(), 0, 0, 0, 0)).and_then(|_| {
                let mut all = vec![Info { pid: 0, start: [0; 2], name: [0; 256], service: [0; 64], rest: [0; 4] }; 32];
                let (mut need, mut have) = (0, 32);
                ok(RmGetList(h, &mut need, &mut have, all.as_mut_ptr(), &mut 0))?;
                Ok(all[..have as usize].iter().map(|i| i.pid).collect())
            });
            RmEndSession(h);
            r
        }
    }
    /// FileProcessIdsUsingFileInformation. Opening a file only to ask about it is never refused.
    fn file_system(path: &str) -> Result<Vec<u32>, u32> {
        unsafe {
            let h = CreateFileW(wide(path).as_ptr(), 0x80, 7, 0, 3, 0x0200_0000, 0);
            if h == -1 {
                return Err(std::io::Error::last_os_error().raw_os_error().unwrap_or(0) as u32);
            }
            let mut ids = [0usize; 256];
            let rc = NtQueryInformationFile(h, &mut [0; 2], ids.as_mut_ptr() as *mut c_void, std::mem::size_of_val(&ids) as u32, 47);
            CloseHandle(h);
            if rc < 0 {
                return Err(rc as u32);
            }
            Ok(ids[1..].iter().take(ids[0] as u32 as usize).map(|p| *p as u32).collect())
        }
    }

    // ---- the experiment

    /// A file on a computer that does not answer. The recording starts while the program already waits: what does the end look like?
    fn network() {
        let mut victim = Helper::new("victim.exe");
        let log = std::env::current_dir().unwrap().join("files.etl").display().to_string();
        let u = |d: &[u8], at: usize| d.get(at..at + 4).map_or(0, |b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]));
        for (path, before) in [(r"\\192.0.2.77\one\two.txt", false), (r"\\192.0.2.78\one\two.txt", true), (r"\\no-such-server-7\one\two.txt", false), (r"\\localhost\no-such-share\two.txt", true)] {
            if before {
                start(&log);
            }
            let t = Instant::now();
            let tid: u32 = victim.ask(&format!("do read 100 {path}")).parse().unwrap();
            if !before {
                std::thread::sleep(Duration::from_millis(300));
                start(&log);
            }
            let done = victim.hear();
            let mut now = 0u64;
            unsafe { QueryPerformanceCounter(&mut now) };
            println!("== {path}: {done} after {} ms, stopped {}", t.elapsed().as_millis(), stop());
            let mut n = 0;
            let _ = lagcam_etl::raw(&std::fs::read(&log).unwrap_or_default(), |e| {
                n += 1;
                let text = |at: usize| {
                    let c: Vec<u16> = e.data.get(at..).unwrap_or_default().chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).take_while(|c| *c != 0).collect();
                    String::from_utf16_lossy(&c)
                };
                let what = match e.hook {
                    0x0440 if u(e.data, 16) == tid || text(32).contains("Mup") => format!("open by {} {}", if u(e.data, 16) == tid { "victim" } else { "other" }, text(32)),
                    0x044c if e.ts + 20_000_000 > now && u(e.data, 16) >> 30 == 3 => format!("answer {:x}", u(e.data, 16)),
                    _ => return,
                };
                println!("{:>10.2} ms, processor {}, request {:x}: {what}", (e.ts as f64 - now as f64) / 1e4, e.cpu, u(e.data, 0) & 0xf_ffff);
            });
            println!("{n} events");
        }
    }

    /// What does Windows record when a file cannot be replaced because somebody has it open, and when it then can?
    fn replace() {
        let (mut victim, mut holder) = (Helper::new("victim.exe"), Helper::new("holder.exe"));
        let folder = std::env::current_dir().unwrap().join("files");
        let _ = std::fs::create_dir_all(&folder);
        let log = std::env::current_dir().unwrap().join("files.etl").display().to_string();
        let u = |d: &[u8], at: usize| d.get(at..at + 4).map_or(0, |b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]));
        // MoveFileEx is "replace". Sharing: 1 read, 3 and write, 7 and delete; 0 = nobody holds it, it is read-only.
        for (k, (what, share)) in [("replace", 1), ("replace", 3), ("replace", 7), ("replace", 0), ("swap", 1), ("swap", 7)].into_iter().enumerate() {
            let file = folder.join(format!("{k}.txt"));
            std::fs::write(&file, "x").unwrap();
            let read_only = |on: bool| {
                let mut p = std::fs::metadata(&file).unwrap().permissions();
                p.set_readonly(on);
                std::fs::set_permissions(&file, p).unwrap();
            };
            let name = file.display().to_string();
            if share == 0 { read_only(true) } else { holder.ask(&format!("hold r {share} {name}")); }
            println!("== {what}, sharing {share}: started {}", start(&log));
            let tid: u32 = victim.ask(&format!("do {what} 600 {name}")).parse().unwrap();
            std::thread::sleep(Duration::from_millis(130));
            let mut now = 0;
            unsafe { QueryPerformanceCounter(&mut now) };
            if share == 0 { read_only(false) } else { holder.ask("drop"); }
            println!("{}, {}", victim.hear(), stop());
            let (mut asked, mut lines): (HashMap<Vec<u8>, String>, _) = (HashMap::new(), vec![]);
            let _ = lagcam_etl::raw(&std::fs::read(&log).unwrap_or_default(), |e| {
                let part = |at: usize| u(e.data, at) & 0xf_ffff;
                let text = |at: usize| {
                    let c: Vec<u16> = e.data.get(at..).unwrap_or_default().chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).take_while(|c| *c != 0).collect();
                    let whole = String::from_utf16_lossy(&c);
                    if e.hook == 0x0450 { whole } else { whole.rsplit('\\').next().unwrap_or("").to_string() }
                };
                let irp = e.data.get(..8).unwrap_or_default().to_vec();
                let (thread, more) = match e.hook {
                    0x0440 => (u(e.data, 16), format!("open, sharing {} {}", u(e.data, 28), text(32))),
                    0x0441 | 0x0442 | 0x0449 => (u(e.data, 24), format!("key {:x}", part(16))),
                    0x0445..=0x0447 | 0x044a | 0x044b | 0x044f..=0x0452 => (u(e.data, 32), format!("key {:x} class {} {}", part(16), u(e.data, 36), text(40))),
                    0x044c => {
                        if let Some(l) = asked.remove(&irp) {
                            lines.push((e.ts, format!("{l} -> {:x}", u(e.data, 16))));
                        }
                        return;
                    }
                    _ => return,
                };
                let who = if thread == tid { "victim" } else { "other" };
                if thread == tid || more.contains(".txt") || [0x0441, 0x0442].contains(&e.hook) {
                    let l = format!("{:x} {who} object {:x} {more}", e.hook, part(8));
                    match e.hook {
                        0x0441 | 0x0442 => lines.push((e.ts, l)),
                        _ => drop(asked.insert(irp, l)),
                    }
                }
            });
            // The first try, and everything around the moment when it became free.
            let first = lines.first().map_or(0, |l| l.0);
            for (ts, l) in lines.iter().filter(|l| l.0 < first + 100_000 || l.0 > now.saturating_sub(500_000) && l.0 < now + 700_000) {
                println!("{:>8.2} {l}", (*ts as f64 - now as f64) / 1e4);
            }
        }
    }

    struct Case {
        name: &'static str,
        what: &'static str,
        file: &'static str,
        /// who holds it: number of the helper, access, sharing
        held: &'static [(usize, &'static str, u32)],
        /// the culprit: number of the helper, 0 = the program itself; None = nobody may be named
        right: Option<usize>,
    }
    const NAMES: [&str; 5] = ["victim.exe", "backup.exe", "微信 输入法.exe", "reader one.exe", "reader two.exe"];
    const CASES: [Case; 16] = [
        Case { name: "wants to read, backup.exe allows nobody", what: "read", file: "a.txt", held: &[(1, "rw", 0)], right: Some(1) },
        Case { name: "the same, Chinese and spaces in both names", what: "read", file: "我的 文件 (1).docx", held: &[(2, "rw", 0)], right: Some(2) },
        Case { name: "wants to write, a reader forbids it", what: "write", file: "b.txt", held: &[(3, "r", 1)], right: Some(3) },
        Case { name: "wants to delete, a reader has it open", what: "delete", file: "c.txt", held: &[(3, "r", 3)], right: Some(3) },
        Case { name: "wants to save by replacing, a reader has it open", what: "replace", file: "d.txt", held: &[(3, "r", 3)], right: Some(3) },
        Case { name: "the program itself has it open", what: "read", file: "e.txt", held: &[(0, "rw", 0)], right: Some(0) },
        Case { name: "two readers forbid writing", what: "write", file: "f.txt", held: &[(3, "r", 1), (4, "r", 1)], right: None },
        Case { name: "one reader forbids writing, another only has it open", what: "write", file: "g.txt", held: &[(4, "r", 3), (3, "r", 1)], right: None },
        Case { name: "the file does not exist", what: "read", file: "none.txt", held: &[], right: None },
        Case { name: "no right to write, a reader has it open", what: "write", file: "readonly.txt", held: &[(3, "r", 7)], right: None },
        Case { name: "refused once, then only sleeps", what: "once", file: "h.txt", held: &[(1, "rw", 0)], right: None },
        Case { name: "sleeps, while another program tries a locked file", what: "sleep", file: "i.txt", held: &[(1, "rw", 0)], right: None },
        Case { name: "only sleeps, its file is open elsewhere", what: "sleep", file: "j.txt", held: &[(3, "r", 7)], right: None },
        Case { name: "the holder has let go when we ask", what: "read", file: "k.txt", held: &[(1, "rw", 0)], right: None },
        Case { name: "the same, and a harmless reader still has it open", what: "write", file: "l.txt", held: &[(3, "r", 1), (4, "r", 3)], right: None },
        Case { name: "the same, and then the thread only sleeps", what: "writesleep", file: "m.txt", held: &[(3, "r", 1), (4, "r", 3)], right: None },
    ];

    pub fn main() {
        let args: Vec<String> = std::env::args().skip(1).collect();
        match args.first().map(String::as_str) {
            Some("--child") => return child(),
            Some("--cost") => return cost(),
            Some("--replace") => return replace(),
            Some("--network") => return network(),
            _ => {}
        }
        let rounds: usize = args.first().and_then(|a| a.parse().ok()).unwrap_or(10);
        let mut all: Vec<Helper> = NAMES.iter().map(|n| Helper::new(n)).collect();
        let mut other = Helper::new("other.exe");
        let folder = std::env::current_dir().unwrap().join("files");
        let _ = std::fs::create_dir_all(&folder);
        for c in CASES.iter().filter(|c| c.file != "none.txt" && !folder.join(c.file).exists()) {
            std::fs::write(folder.join(c.file), "x").unwrap();
        }
        let mut p = std::fs::metadata(folder.join("readonly.txt")).unwrap().permissions();
        p.set_readonly(true);
        std::fs::set_permissions(folder.join("readonly.txt"), p).unwrap();
        let log = std::env::current_dir().unwrap().join("files.etl").display().to_string();
        let pids: Vec<u32> = all.iter().map(|h| h.child.id()).collect();

        println!("right / nobody named / wrong of {rounds}; checked = refused again after we asked\n{:56}{:>16}{:>16}{:>16}{:>16}", "", "Restart Manager", "checked", "file system", "checked");
        let (mut total, mut times, mut notes) = ([[0; 3]; 4], vec![vec![]; 5], String::new());
        for (k, c) in CASES.iter().enumerate() {
            let file = folder.join(c.file).display().to_string();
            let mut n = [[0; 3]; 4];
            let mut note = String::new();
            for _ in 0..rounds {
                for (who, access, share) in c.held {
                    let said = all[*who].ask(&format!("hold {access} {share} {file}"));
                    assert_eq!(said, "held", "{}", c.name);
                }
                if c.what == "sleep" && k == 11 {
                    other.ask(&format!("do read 1700 {file}"));
                }
                let tid: u32 = all[0].ask(&format!("do {} 1500 {file}", c.what)).parse().unwrap();
                let mut took = vec![];
                let mut step = |t: Instant| took.push(t.elapsed().as_secs_f64() * 1e3);
                std::thread::sleep(Duration::from_millis(300));
                let t = Instant::now();
                let rc = start(&log);
                step(t);
                std::thread::sleep(Duration::from_millis(250));
                let t = Instant::now();
                let flushed = flush();
                step(t);
                let t = Instant::now();
                let bytes = std::fs::read(&log).unwrap_or_default();
                let (seen, events) = refused(&bytes, tid);
                let want = wanted(&seen);
                step(t);
                // In the last cases the one in the way lets go right now.
                if k >= 13 {
                    all[c.held[0].0].ask("drop");
                }
                let (mut said, mut asked) = (vec![], [0u64; 2]);
                for (i, ask) in [restart_manager as fn(&str) -> Result<Vec<u32>, u32>, file_system].iter().enumerate() {
                    let t = Instant::now();
                    let who = want.as_ref().map(|w| with_letter(w).ok_or(0).and_then(|w| ask(&w)));
                    if want.is_some() {
                        step(t);
                    }
                    unsafe { QueryPerformanceCounter(&mut asked[i]) };
                    said.push(who);
                }
                std::thread::sleep(Duration::from_millis(150));
                stop();
                let after = refused(&std::fs::read(&log).unwrap_or_default(), tid).0;
                for (i, who) in said.iter().enumerate() {
                    // Only a single holder is a proof.
                    let one = who.as_ref().and_then(|w| w.as_ref().ok()).filter(|w| w.len() == 1).map(|w| w[0]);
                    let again = after.iter().any(|a| a.0 == SHARING_VIOLATION && a.2 > asked[i] && Some(&a.1) == want.as_ref());
                    for (j, named) in [(2 * i, one), (2 * i + 1, one.filter(|_| again))] {
                        let v = match (named, c.right) {
                            (Some(p), Some(r)) if pids[r] == p => 0,
                            (None, None) => 0,
                            (None, _) => 1,
                            _ => 2,
                        };
                        n[j][v] += 1;
                    }
                }
                let said: Vec<_> = said.into_iter().map(|who| who.map(|w| w.map(|w| w.iter().map(|p| pids.iter().position(|q| q == p).map_or(format!("pid {p}"), |i| NAMES[i].into())).collect::<Vec<_>>()))).collect();
                took.into_iter().zip(&mut times).for_each(|(t, all)| all.push(t));
                if note.is_empty() {
                    let mut kinds: HashMap<u32, u32> = HashMap::new();
                    seen.iter().for_each(|s| *kinds.entry(s.0).or_default() += 1);
                    note = format!("{}: start {rc}, flush {flushed}, {events} events in {} KB, refused {kinds:x?}, said {said:?}\n", c.name, bytes.len() >> 10);
                }
                assert_eq!(all[0].hear(), "done");
                if k == 11 {
                    assert_eq!(other.hear(), "done");
                }
                let mut free: Vec<usize> = c.held.iter().skip((k >= 13) as usize).map(|h| h.0).collect();
                free.dedup();
                free.iter().for_each(|h| assert_eq!(all[*h].ask("drop"), "dropped"));
                if !folder.join(c.file).exists() && c.file != "none.txt" {
                    std::fs::write(folder.join(c.file), "x").unwrap();
                }
            }
            println!("{:56}{}", c.name, n.map(|n| format!("{:>16}", format!("{}/{}/{}", n[0], n[1], n[2]))).concat());
            (0..4).for_each(|i| (0..3).for_each(|v| total[i][v] += n[i][v]));
            notes += &note;
        }
        println!("{:56}{}\n\n{notes}", "all", total.map(|n| format!("{:>16}", format!("{}/{}/{}", n[0], n[1], n[2]))).concat());
        for (what, t) in ["start", "flush", "read", "Restart Manager", "file system"].iter().zip(&mut times) {
            t.sort_by(f64::total_cmp);
            println!("{what:16} {:.2} ms, longest {:.2} ms", t.get(t.len() / 2).unwrap_or(&0.0), t.last().unwrap_or(&0.0));
        }
        all.iter_mut().chain([&mut other]).for_each(|h| drop(h.child.kill()));
    }

    /// Threads that open files without pause, as an unpacker or a compiler does. How many opens a
    /// second, and the longest one, without the recording, while it is switched on, and while it runs?
    fn cost() {
        static NOW: AtomicU64 = AtomicU64::new(0);
        static GO: AtomicBool = AtomicBool::new(true);
        static N: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];
        static LONGEST: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];
        let log = std::env::current_dir().unwrap().join("cost.etl").display().to_string();
        std::fs::write("cost.txt", "x").unwrap();
        let cpus = std::thread::available_parallelism().map_or(4, |n| n.get());
        let threads: Vec<_> = (0..cpus)
            .map(|_| {
                std::thread::spawn(|| {
                    while GO.load(Relaxed) {
                        let (part, t) = (NOW.load(Relaxed) as usize, Instant::now());
                        drop(std::fs::File::open("cost.txt"));
                        N[part].fetch_add(1, Relaxed);
                        LONGEST[part].fetch_max(t.elapsed().as_micros() as u64, Relaxed);
                    }
                })
            })
            .collect();
        let mut time = [0.0; 4];
        let mut kb = 0;
        for _ in 0..10 {
            for part in 0..4 {
                NOW.store(part as u64, Relaxed);
                let t = Instant::now();
                match part {
                    1 => assert_eq!(start(&log), 0),
                    3 => drop(stop()),
                    _ => std::thread::sleep(Duration::from_millis(400)),
                }
                time[part] += t.elapsed().as_secs_f64();
            }
            kb += std::fs::metadata(&log).map_or(0, |m| m.len() >> 10);
        }
        GO.store(false, Relaxed);
        threads.into_iter().for_each(|t| drop(t.join()));
        for (i, what) in ["without", "while switching on", "while it runs", "while switching off"].iter().enumerate() {
            println!("{what:20} {:>9.0} opens/s, longest {:.1} ms, {:.0} ms each time", N[i].load(Relaxed) as f64 / time[i], LONGEST[i].load(Relaxed) as f64 / 1e3, time[i] * 100.0);
        }
        println!("written: {} KB each time", kb / 10);
    }
}
