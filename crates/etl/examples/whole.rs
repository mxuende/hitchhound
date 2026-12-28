//! The whole program against freezes whose cause we know: add-ons, slow parts of Windows, .NET, saving, locked files.
//!
//! whole <hitchhound.exe> <folder of the planted DLLs> <folder of other programs> <rounds> [scene,scene...]
//!
//! This file is copied under several names: app.exe freezes, holder.exe, reader.exe and switcher.exe are the others.
//! Every freeze is one line, then a table: right / inside / not sure / missed / WRONG.
//! "inside": the program said that the trouble came from inside the frozen program, although we know a name.
//! The log also says which DLL may be named at all ("only here"); one that only passes calls on never may.
#[cfg(not(windows))]
fn main() {
    println!("only on Windows");
}

#[cfg(windows)]
fn main() {
    windows::main();
}

#[cfg(windows)]
mod windows {
    use std::collections::HashMap;
    use std::ffi::c_void;
    use std::io::{BufRead, BufReader, Write};
    use std::process::{Child, ChildStdin, Command, Stdio};
    use std::sync::atomic::{AtomicBool, AtomicI64, AtomicUsize, Ordering::Relaxed};
    use std::sync::mpsc::{channel, Receiver};
    use std::sync::OnceLock;
    use std::time::{Duration, Instant};

    type Back = extern "C" fn(u32);
    type Work = extern "C" fn(u32, u32, Back, isize) -> u32;

    #[repr(C)]
    struct Class {
        style: u32,
        f: extern "system" fn(isize, u32, usize, isize) -> isize,
        extra: [i32; 2],
        handles: [isize; 4],
        menu: *const u16,
        name: *const u16,
    }
    /// 40 bytes, or Windows takes no notice of it.
    #[repr(C, align(8))]
    struct Mouse {
        kind: u32,
        gap: u32,
        x: i32,
        y: i32,
        data: u32,
        flags: u32,
        time: u32,
        extra: usize,
    }

    const _: () = assert!(size_of::<Mouse>() == 40);

    #[link(name = "kernel32")]
    extern "system" {
        fn QueryPerformanceCounter(t: *mut i64) -> i32;
        fn QueryPerformanceFrequency(t: *mut i64) -> i32;
        fn GetCurrentThreadId() -> u32;
        fn GetCurrentProcess() -> isize;
        fn GetCurrentThread() -> isize;
        fn SetPriorityClass(process: isize, class: u32) -> i32;
        fn SetThreadPriority(thread: isize, priority: i32) -> i32;
        fn SetProcessInformation(process: isize, class: i32, what: *const u32, len: u32) -> i32;
        fn Sleep(ms: u32);
        fn CreateEventW(security: usize, manual: i32, set: i32, name: *const u16) -> isize;
        fn SetEvent(h: isize) -> i32;
        fn WaitForSingleObject(h: isize, ms: u32) -> u32;
        fn SignalObjectAndWait(signal: isize, wait: isize, ms: u32, alertable: i32) -> u32;
        fn LoadLibraryW(name: *const u16) -> isize;
        fn GetProcAddress(module: isize, name: *const u8) -> *const c_void;
        fn CreateFileW(name: *const u16, access: u32, share: u32, security: usize, how: u32, flags: u32, template: isize) -> isize;
        fn SetFilePointerEx(h: isize, to: i64, new: usize, from: u32) -> i32;
        fn ReadFile(h: isize, to: *mut u8, n: u32, got: *mut u32, overlapped: usize) -> i32;
        fn CloseHandle(h: isize) -> i32;
        fn ReplaceFileW(old: *const u16, new: *const u16, backup: *const u16, flags: u32, a: usize, b: usize) -> i32;
        fn MoveFileExW(from: *const u16, to: *const u16, flags: u32) -> i32;
    }
    #[link(name = "ntdll")]
    extern "system" {
        fn NtSetInformationProcess(process: isize, class: i32, what: *const u32, len: u32) -> i32;
    }
    #[link(name = "bcrypt")]
    extern "system" {
        fn BCryptOpenAlgorithmProvider(h: *mut isize, name: *const u16, by: *const u16, flags: u32) -> i32;
        fn BCryptDeriveKeyPBKDF2(h: isize, word: *const u8, words: u32, salt: *const u8, salts: u32, rounds: u64, out: *mut u8, outs: u32, flags: u32) -> i32;
    }
    #[link(name = "winhttp")]
    extern "system" {
        fn WinHttpOpen(agent: *const u16, proxy: u32, a: usize, b: usize, flags: u32) -> isize;
        fn WinHttpSetTimeouts(h: isize, find: i32, connect: i32, send: i32, receive: i32) -> i32;
        fn WinHttpConnect(h: isize, server: *const u16, port: u16, zero: u32) -> isize;
        fn WinHttpOpenRequest(h: isize, verb: *const u16, what: *const u16, a: usize, b: usize, c: usize, flags: u32) -> isize;
        fn WinHttpSendRequest(h: isize, a: usize, b: u32, c: usize, d: u32, e: u32, f: usize) -> i32;
        fn WinHttpReceiveResponse(h: isize, zero: usize) -> i32;
        fn WinHttpCloseHandle(h: isize) -> i32;
    }
    #[link(name = "user32")]
    extern "system" {
        fn RegisterClassW(c: *const Class) -> u16;
        fn CreateWindowExW(ex: u32, class: *const u16, title: *const u16, style: u32, x: i32, y: i32, w: i32, h: i32, parent: isize, menu: isize, module: isize, extra: usize) -> isize;
        fn DefWindowProcW(h: isize, msg: u32, w: usize, l: isize) -> isize;
        fn GetMessageW(msg: *mut [u64; 6], window: isize, first: u32, last: u32) -> i32;
        fn DispatchMessageW(msg: *const [u64; 6]) -> isize;
        fn PostMessageW(h: isize, msg: u32, w: usize, l: isize) -> i32;
        fn SendInput(n: u32, what: *const Mouse, size: i32) -> u32;
        fn SetCursorPos(x: i32, y: i32) -> i32;
        fn SetWindowPos(h: isize, after: isize, x: i32, y: i32, w: i32, height: i32, flags: u32) -> i32;
        fn SetForegroundWindow(h: isize) -> i32;
        fn keybd_event(key: u8, scan: u8, flags: u32, extra: usize);
        fn PeekMessageW(msg: *mut [u64; 6], window: isize, first: u32, last: u32, remove: u32) -> i32;
        fn GetForegroundWindow() -> isize;
        fn GetWindowThreadProcessId(h: isize, pid: *mut u32) -> u32;
        fn AttachThreadInput(one: u32, other: u32, on: i32) -> i32;
        fn BringWindowToTop(h: isize) -> i32;
        fn ShowWindowAsync(h: isize, how: i32) -> i32;
        fn GetClassNameW(h: isize, name: *mut u16, len: i32) -> i32;
        fn GetWindowTextW(h: isize, name: *mut u16, len: i32) -> i32;
        fn SetWindowsHookExW(kind: i32, f: *const c_void, module: isize, tid: u32) -> isize;
        fn UnhookWindowsHookEx(h: isize) -> i32;
    }

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain([0]).collect()
    }
    fn now() -> i64 {
        let mut t = 0;
        unsafe { QueryPerformanceCounter(&mut t) };
        t
    }
    fn compute(ms: u32) {
        let end = Instant::now() + Duration::from_millis(ms as u64);
        let mut x = 1u64;
        while Instant::now() < end {
            (0..1000).for_each(|_| x = std::hint::black_box(x.wrapping_mul(0x9e37_79b9_7f4a_7c15).rotate_left(7)));
        }
    }
    /// Where to find Sleep, CreateFileW and WaitForSingleObject, if not where Windows has them.
    static THROUGH: [AtomicUsize; 3] = [const { AtomicUsize::new(0) }; 3];
    unsafe fn nap(ms: u32) {
        match THROUGH[0].load(Relaxed) {
            0 => Sleep(ms),
            f => std::mem::transmute::<usize, unsafe extern "system" fn(u32)>(f)(ms),
        }
    }
    unsafe fn open_to_read() -> isize {
        let name = wide(FILE);
        match THROUGH[1].load(Relaxed) {
            0 => CreateFileW(name.as_ptr(), 0x8000_0000, 7, 0, 3, 0, 0),
            f => std::mem::transmute::<usize, unsafe extern "system" fn(*const u16, u32, u32, usize, u32, u32, isize) -> isize>(f)(name.as_ptr(), 0x8000_0000, 7, 0, 3, 0, 0),
        }
    }
    unsafe fn wait_for(h: isize) -> u32 {
        match THROUGH[2].load(Relaxed) {
            0 => WaitForSingleObject(h, u32::MAX),
            f => std::mem::transmute::<usize, unsafe extern "system" fn(isize, u32) -> u32>(f)(h, u32::MAX),
        }
    }
    extern "C" fn sleeps(ms: u32) {
        unsafe { nap(ms) };
        std::hint::black_box(ms);
    }
    extern "C" fn computes(ms: u32) {
        compute(ms);
        std::hint::black_box(ms);
    }
    /// Nobody moves the mouse at the moment.
    static QUIET: AtomicBool = AtomicBool::new(false);

    /// Moves the mouse a little to the side.
    fn nudge(x: i32) {
        let m = Mouse { kind: 0, gap: 0, x, y: 0, data: 0, flags: 1, time: 0, extra: 0 };
        let sent = unsafe { SendInput(1, &m, size_of::<Mouse>() as i32) };
        assert_eq!(sent, 1, "the mouse cannot be moved: {}", std::io::Error::last_os_error());
    }

    /// Windows lets only the one that made the last input change the window in front, and Windows 11 sometimes shows a window of
    /// its own ("Microsoft account") that does not give way at once. All ways one after the other, as in exam/rough.
    fn to_front(h: isize) {
        for i in 0..12 {
            unsafe {
                let other = GetForegroundWindow();
                if other == h {
                    return;
                }
                let (me, them) = (GetCurrentThreadId(), GetWindowThreadProcessId(other, std::ptr::null_mut()));
                // above all others, without moving it (1 | 2) but shown (0x40)
                SetWindowPos(h, -1, 0, 0, 0, 0, 0x43);
                match i % 4 {
                    // a click into our own window
                    0 => {
                        SetCursorPos(200, 250);
                        for flags in [2, 4] {
                            SendInput(1, &Mouse { kind: 0, gap: 0, x: 0, y: 0, data: 0, flags, time: 0, extra: 0 }, size_of::<Mouse>() as i32);
                        }
                    }
                    1 if them != 0 && them != me => {
                        AttachThreadInput(me, them, 1);
                        BringWindowToTop(h);
                        SetForegroundWindow(h);
                        AttachThreadInput(me, them, 0);
                    }
                    2 if other != 0 && i > 4 => {
                        ShowWindowAsync(other, 6);
                    }
                    // a key without a meaning
                    _ => {
                        keybd_event(0xe8, 0, 0, 0);
                        keybd_event(0xe8, 0, 2, 0);
                    }
                }
                SetForegroundWindow(h);
                // The click has to be read by this very thread.
                let mut m = [0; 6];
                while PeekMessageW(&mut m, 0, 0, 0, 1) != 0 {
                    DispatchMessageW(&m);
                }
                Sleep(60);
            }
        }
    }

    // ---- the program that freezes

    static DLLS: OnceLock<HashMap<&'static str, Work>> = OnceLock::new();
    /// In the working folder of all of them.
    const FILE: &str = "letter.txt";
    const NEW: &str = "letter.new";

    fn act(case: usize, ms: u32) {
        let dll = |name: &str, how: u32, back: Back| {
            if let Some(f) = DLLS.get().and_then(|d| d.get(name)) {
                f(how, ms, back, 0);
            }
        };
        let until = |ms: u32| Instant::now() + Duration::from_millis(ms as u64);
        // Tries again and again until it works, as programs do.
        let again = |f: &dyn Fn() -> bool| {
            let end = until(ms * 4);
            while !f() && Instant::now() < end {
                unsafe { nap(50) };
            }
        };
        let write = |text: &str| {
            if let Ok(mut f) = std::fs::File::create(NEW) {
                let _ = f.write_all(text.as_bytes()).and_then(|_| f.sync_all());
            }
        };
        let read = || {
            let h = unsafe { open_to_read() };
            h != -1 && unsafe { CloseHandle(h) } != 0
        };
        let rename = || unsafe { MoveFileExW(wide(NEW).as_ptr(), wide(FILE).as_ptr(), 1) != 0 };
        match case {
            0 => dll("sleeper.dll", 1, sleeps),
            1 => dll("cruncher.dll", 2, sleeps),
            2 => dll("hhplant.ime", 1, sleeps),
            3 => dll("sleeper.dll", 4, sleeps),
            4 => dll("cruncher.dll", 6, sleeps),
            5 => dll("own.dll", 1, sleeps),
            6 => dll("through.dll", 5, sleeps),
            7 => dll("through.dll", 5, computes),
            8 => unsafe {
                let (mut h, mut key) = (0, [0; 32]);
                BCryptOpenAlgorithmProvider(&mut h, wide("SHA256").as_ptr(), std::ptr::null(), 8);
                let end = until(ms);
                while Instant::now() < end {
                    BCryptDeriveKeyPBKDF2(h, b"word".as_ptr(), 4, b"saltsalt".as_ptr(), 8, 200_000, key.as_mut_ptr(), 32, 0);
                }
            },
            9 => unsafe {
                // A part of Windows waits, in its own code, for a server (in this program) that never answers.
                let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
                let h = WinHttpOpen(wide("test").as_ptr(), 1, 0, 0, 0);
                WinHttpSetTimeouts(h, 0, 0, 0, ms as i32);
                let c = WinHttpConnect(h, wide("127.0.0.1").as_ptr(), l.local_addr().unwrap().port(), 0);
                let r = WinHttpOpenRequest(c, wide("GET").as_ptr(), wide("/").as_ptr(), 0, 0, 0, 0);
                if WinHttpSendRequest(r, 0, 0, 0, 0, 0, 0) != 0 {
                    WinHttpReceiveResponse(r, 0);
                }
                for h in [r, c, h] {
                    WinHttpCloseHandle(h);
                }
            },
            10 => {
                write("new");
                again(&|| unsafe { ReplaceFileW(wide(FILE).as_ptr(), wide(NEW).as_ptr(), std::ptr::null(), 0, 0, 0) != 0 });
            }
            11 => {
                write("new");
                again(&rename);
            }
            12 => {
                let end = until(ms);
                while Instant::now() < end {
                    write("again and again");
                    rename();
                }
            }
            13 => again(&read),
            14 => {
                // Another thread of its own has the file.
                let h = unsafe { CreateFileW(wide(FILE).as_ptr(), 0xc000_0000, 0, 0, 3, 0, 0) };
                let t = std::thread::spawn(move || unsafe {
                    Sleep(ms);
                    CloseHandle(h);
                });
                again(&read);
                let _ = t.join();
            }
            15 => sleeps(ms),
            16 => computes(ms),
            17 => {
                // Another thread of its own holds a lock.
                let h = unsafe { CreateEventW(0, 0, 0, std::ptr::null()) };
                let t = std::thread::spawn(move || unsafe {
                    Sleep(ms);
                    SetEvent(h);
                });
                unsafe { wait_for(h) };
                let _ = t.join();
                unsafe { CloseHandle(h) };
            }
            18 => dll("wrapper", 1, sleeps),
            // This address belongs to nobody. Windows gives up after about 21 seconds. A new one each time, or it remembers.
            19 => drop(std::fs::File::open(format!(r"\\192.0.2.{}\folder\file.txt", 20 + std::time::UNIX_EPOCH.elapsed().map_or(0, |t| t.as_secs() % 200)))),
            // The same way through Windows, but the computer is this one, and its disk is busy.
            20 => {
                let here = std::env::current_dir().unwrap().join(BIG).display().to_string();
                let path = format!(r"\\localhost\{}", here.replacen(':', "$", 1));
                let mut read = from_disk(&path);
                let end = until(ms);
                while Instant::now() < end {
                    read();
                }
            }
            _ => {}
        }
    }

    const BIG: &str = "big.bin";
    /// Reads 64 KB somewhere in the file, past the memory Windows keeps for files.
    fn from_disk(path: &str) -> impl FnMut() {
        let h = unsafe { CreateFileW(wide(path).as_ptr(), 0x8000_0000, 7, 0, 3, 0x2000_0000, 0) };
        if h == -1 {
            eprintln!("{path}: {}", std::io::Error::last_os_error());
        }
        let mut memory = vec![0u8; (64 << 10) + 4096];
        let to = (memory.as_mut_ptr() as usize).next_multiple_of(4096);
        let mut n = std::process::id() as u64;
        move || {
            let _ = &mut memory;
            n = n.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            let at = (n >> 33) % (BIG_MB * 16) * (64 << 10);
            unsafe {
                SetFilePointerEx(h, at as i64, 0, 0);
                ReadFile(h, to as *mut u8, 64 << 10, &mut 0, 0);
            }
        }
    }
    const BIG_MB: u64 = 512;
    /// Keeps the disk busy.
    fn flood() {
        println!("ok");
        std::thread::scope(|s| {
            for _ in 0..32 {
                s.spawn(|| {
                    let mut read = from_disk(BIG);
                    loop {
                        read();
                    }
                });
            }
        });
    }

    extern "system" fn window(h: isize, msg: u32, w: usize, l: isize) -> isize {
        static BEGAN: AtomicI64 = AtomicI64::new(0);
        match msg {
            0x8001 => {
                let from = now();
                act(w % 100, l as u32);
                println!("{from} {}", now());
            }
            // The hook sleeps before 0x804d comes through; the message before it tells us when.
            0x8002 => BEGAN.store(now(), Relaxed),
            0x804d => println!("{} {}", BEGAN.load(Relaxed), now()),
            0x8003 => to_front(h),
            // Alt opens no menu.
            0x112 if w & 0xfff0 == 0xf100 => {}
            _ => return unsafe { DefWindowProcW(h, msg, w, l) },
        }
        0
    }

    /// `wrapper`: a DLL that stands between this program and Windows, or nothing. `how`: 0 = this program asks it for the
    /// functions, 1 = it changes this program's table of addresses, 2 = it changes Windows' code.
    fn app(folder: &str, wrapper: &str, how: u32) {
        let own = std::env::current_exe().unwrap().parent().unwrap().join("own.dll").display().to_string();
        let mut all = HashMap::new();
        for name in ["sleeper.dll", "cruncher.dll", "through.dll", "own.dll", "hhplant.ime"] {
            let path = match name {
                "own.dll" => own.clone(),
                "hhplant.ime" => r"C:\Windows\System32\hhplant.ime".into(),
                _ => format!("{folder}\\{name}"),
            };
            let f = unsafe { GetProcAddress(LoadLibraryW(wide(&path).as_ptr()), b"work\0".as_ptr()) };
            assert!(!f.is_null(), "no {path}");
            all.insert(name, unsafe { std::mem::transmute::<*const c_void, Work>(f) });
        }
        let mut wrapped = 0;
        if !wrapper.is_empty() {
            unsafe {
                let m = LoadLibraryW(wide(wrapper).as_ptr());
                let f = |name: &[u8]| Some(GetProcAddress(m, name.as_ptr())).filter(|f| !f.is_null()).expect(wrapper);
                all.insert("wrapper", std::mem::transmute::<*const c_void, Work>(f(b"work\0")));
                let wrap = std::mem::transmute::<*const c_void, extern "C" fn(u32) -> u32>(f(b"wrap\0"));
                let through = std::mem::transmute::<*const c_void, extern "C" fn(usize) -> usize>(f(b"through\0"));
                match how {
                    0 => THROUGH.iter().enumerate().for_each(|(i, t)| t.store(through(i), Relaxed)),
                    _ => wrapped = Some(wrap(how)).filter(|n| *n > 0).unwrap_or_else(|| wrap(1)), // 2 works on Intel only
                }
            }
        }
        let _ = DLLS.set(all);
        unsafe {
            let name = wide("Hitchhound whole");
            RegisterClassW(&Class { style: 0, f: window, extra: [0; 2], handles: [0, 0, 0, 6], menu: std::ptr::null(), name: name.as_ptr() });
            let h = CreateWindowExW(0, name.as_ptr(), name.as_ptr(), 0x10cf_0000, 60, 60, 600, 400, 0, 0, 0, 0);
            println!("{h} {} {} {wrapped}", GetCurrentThreadId(), std::process::id());
            let mut msg = [0; 6];
            while GetMessageW(&mut msg, 0, 0, 0) > 0 {
                DispatchMessageW(&msg);
            }
        }
    }

    // ---- the others

    /// "sharing milliseconds": opens the file and keeps it for so long. Says "ok" when it has it, "end" when not any more.
    fn holder() {
        for l in std::io::stdin().lines().map_while(Result::ok) {
            let n: Vec<u32> = l.split(' ').filter_map(|x| x.parse().ok()).collect();
            let h = unsafe { CreateFileW(wide(FILE).as_ptr(), 0x8000_0000, n[0], 0, 3, 0, 0) };
            println!("{}", if h == -1 { "not opened" } else { "ok" });
            unsafe {
                Sleep(n[1]);
                CloseHandle(h);
            }
            println!("end");
        }
    }
    /// Two threads that wake each other without end, on every processor.
    fn switcher() {
        for _ in 0..std::thread::available_parallelism().map_or(4, |n| n.get()) {
            let (a, b) = unsafe { (CreateEventW(0, 0, 0, std::ptr::null()), CreateEventW(0, 0, 0, std::ptr::null())) };
            for (mine, other) in [(a, b), (b, a)] {
                std::thread::spawn(move || loop {
                    unsafe { SignalObjectAndWait(other, mine, 1000, 0) };
                });
            }
        }
        println!("ok");
        std::thread::sleep(Duration::from_secs(60));
    }

    // ---- the one that directs and judges

    /// Class and title of the window in front.
    fn front() -> String {
        let (mut a, mut b) = ([0; 200], [0; 200]);
        unsafe {
            GetClassNameW(GetForegroundWindow(), a.as_mut_ptr(), 200);
            GetWindowTextW(GetForegroundWindow(), b.as_mut_ptr(), 200);
        }
        [a, b].map(|x| String::from_utf16_lossy(&x).trim_end_matches('\0').to_string()).join(": ")
    }

    struct Program {
        child: Child,
        to: ChildStdin,
        from: Receiver<String>,
    }
    impl Program {
        fn start(exe: &str, args: &[&str]) -> Program {
            let mut child = Command::new(exe).args(args).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().unwrap_or_else(|e| panic!("{exe}: {e}"));
            let (to, out) = (child.stdin.take().unwrap(), child.stdout.take().unwrap());
            let (send, from) = channel();
            std::thread::spawn(move || BufReader::new(out).lines().map_while(Result::ok).for_each(|l| drop(send.send(l))));
            Program { child, to, from }
        }
        fn line(&self, seconds: u64) -> String {
            self.from.recv_timeout(Duration::from_secs(seconds)).unwrap_or_default()
        }
    }
    impl Drop for Program {
        fn drop(&mut self) {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
    struct Frozen {
        p: Program,
        window: isize,
        tid: u32,
        pid: u32,
    }
    impl Frozen {
        fn start(exe: &str, args: &[&str]) -> Frozen {
            let p = Program::start(exe, args);
            let l = p.line(30);
            let n: Vec<i64> = l.split(' ').filter_map(|x| x.parse().ok()).collect();
            assert!(n.len() >= 3, "{exe} said {l:?}");
            println!("{exe}: {l}");
            Frozen { p, window: n[0] as isize, tid: n[1] as u32, pid: n[2] as u32 }
        }
        fn to_front(&self) -> bool {
            (0..4).any(|_| {
                QUIET.store(true, Relaxed); // the one that moves the mouse would be the one with the last input
                std::thread::sleep(Duration::from_millis(100));
                unsafe { PostMessageW(self.window, 0x8003, 0, 0) };
                let there = || unsafe { GetForegroundWindow() } == self.window;
                let until = Instant::now() + Duration::from_millis(1500);
                while !there() && Instant::now() < until {
                    std::thread::sleep(Duration::from_millis(50));
                }
                if !there() {
                    println!("{} is in front", front());
                }
                QUIET.store(false, Relaxed);
                there()
            })
        }
    }

    /// Who did it. `Inside`: nobody else, and no name is right.
    #[derive(Clone, Copy, PartialEq)]
    enum Truth {
        Inside,
        AddOn(&'static str),
        Program(&'static [&'static str]),
        Network,
    }
    use Truth::*;
    const HOLDER: &str = "holder.exe";
    const READER: &str = "reader.exe";

    #[derive(Clone, Copy, PartialEq)]
    enum Beside {
        Nothing,
        /// These have the file open, with this sharing (1 read, 2 write, 4 delete).
        Has(&'static [(&'static str, u32)]),
        Switches,
        Hook,
        /// This one reads from the disk without pause.
        Floods(&'static str),
    }
    use Beside::*;

    const SCENES: &[(&str, usize, Truth, Beside)] = &[
        ("an add-on sleeps", 0, AddOn("sleeper.dll"), Nothing),
        ("an add-on computes", 1, AddOn("cruncher.dll"), Nothing),
        ("an input method in System32 sleeps", 2, AddOn("hhplant.ime"), Nothing),
        ("an add-on sleeps in short pieces", 3, AddOn("sleeper.dll"), Nothing),
        ("a thread of an add-on computes, the window waits", 4, AddOn("cruncher.dll"), Nothing),
        ("somebody's hook sleeps", 0x4d, AddOn("hooker.dll"), Hook),
        ("a DLL from the program's folder sleeps", 5, Inside, Nothing),
        ("the program sleeps, called by an add-on", 6, Inside, Nothing),
        ("the program computes, called by an add-on", 7, Inside, Nothing),
        ("a DLL of Windows computes", 8, Inside, Nothing),
        ("a DLL of Windows waits", 9, Inside, Nothing),
        ("the program sleeps", 15, Inside, Nothing),
        ("the program computes", 16, Inside, Nothing),
        ("saves by ReplaceFile, somebody has the file", 10, Program(&[HOLDER]), Has(&[(HOLDER, 1)])),
        ("saves by MoveFileEx, somebody has the file", 11, Program(&[HOLDER]), Has(&[(HOLDER, 1)])),
        ("saves by ReplaceFile, two have the file", 10, Program(&[HOLDER, READER]), Has(&[(HOLDER, 1), (READER, 1)])),
        ("saves without end, a reader disturbs nobody", 12, Inside, Has(&[(READER, 7)])),
        ("wants to read, somebody has the file", 13, Program(&[HOLDER]), Has(&[(HOLDER, 0)])),
        ("wants to read, has the file itself", 14, Inside, Nothing),
        ("a file on a computer that does not answer", 19, Network, Nothing),
        ("a folder of this computer as if it were another, the disk is busy", 20, Program(&[READER]), Floods(READER)),
        ("an add-on sleeps, very many switches", 0, AddOn("sleeper.dll"), Switches),
        ("the program sleeps, very many switches", 15, Inside, Switches),
        (".NET sleeps", 100, Inside, Nothing),
        (".NET computes", 101, Inside, Nothing),
        (".NET cleans up its memory", 104, Inside, Nothing),
        (".NET, an add-on sleeps", 102, AddOn("sleeper.dll"), Nothing),
        (".NET, a .NET add-on sleeps", 103, AddOn("NetAddOn.dll"), Nothing),
        ("wrapped as others are: the program sleeps", 215, Inside, Nothing),
        ("wrapped as others are: waits for its own thread", 217, Inside, Nothing),
        ("wrapped as others are: somebody has the file", 213, Program(&[HOLDER]), Has(&[(HOLDER, 0)])),
        ("wrapped as others are: an add-on sleeps", 200, AddOn("sleeper.dll"), Nothing),
        ("wrapped as others are: the wrapper itself sleeps", 218, AddOn("wrapper.dll"), Nothing),
        ("wrapped alone: the program sleeps", 315, Inside, Nothing),
        ("wrapped alone: waits for its own thread", 317, Inside, Nothing),
        ("wrapped alone: somebody has the file", 313, Program(&[HOLDER]), Has(&[(HOLDER, 0)])),
        ("wrapped alone: the wrapper itself sleeps", 318, AddOn("overlay.dll"), Nothing),
    ];

    /// The value of a key that comes after `at`.
    fn value<'a>(line: &'a str, at: &str, key: &str) -> &'a str {
        let rest = line.find(at).map_or("", |i| &line[i..]);
        let key = format!("\"{key}\":");
        let Some(v) = rest.find(&key).map(|i| &rest[i + key.len()..]) else { return "" };
        match v.strip_prefix('"') {
            Some(v) => &v[..v.find('"').unwrap_or(v.len())],
            None => &v[..v.find([',', '}']).unwrap_or(v.len())],
        }
    }
    const VERDICT: &str = "\"culprit\"";

    fn judge(truth: Truth, line: &str) -> usize {
        let of = |key| value(line, VERDICT, key);
        let is = |n: &str| of("name").rsplit("\\\\").next().is_some_and(|x| x.eq_ignore_ascii_case(n));
        match (of("culprit"), truth) {
            (kind, _) if of("sure") == "Unsure" || kind == "unknown" => 2,
            ("add_on", AddOn(n)) if is(n) => 0,
            ("program", Program(n)) if n.iter().any(|n| is(n)) => 0,
            ("itself", Inside) => 0,
            ("network", Network) => 0,
            ("itself", _) => 1,
            _ => 4,
        }
    }

    pub fn main() {
        let a: Vec<String> = std::env::args().collect();
        let a = |i: usize| a.get(i).map(String::as_str).unwrap_or("");
        match a(1) {
            "app" => return app(a(2), a(3), a(4).parse().unwrap_or(0)),
            "bystander" => {
                println!("{}", unsafe { LoadLibraryW(wide(a(2)).as_ptr()) } != 0);
                std::io::stdin().lines().for_each(drop);
                return;
            }
            "holder" => return holder(),
            "switcher" => return switcher(),
            "flood" => return flood(),
            _ => {}
        }
        let (program, folder, others, rounds) = (a(1), a(2), a(3), a(4).parse::<usize>().unwrap_or(1));
        let only: Vec<usize> = a(5).split(',').filter_map(|x| x.parse().ok()).collect();
        unsafe {
            // GitHub starts everything as if it were unimportant.
            let me = GetCurrentProcess();
            SetPriorityClass(me, 0x20);
            NtSetInformationProcess(me, 33, &2, 4);
            SetProcessInformation(me, 0, &5, 4);
            SetCursorPos(300, 300);
        }
        std::fs::write(FILE, "old").unwrap();
        std::fs::write(BIG, vec![7u8; (BIG_MB << 20) as usize]).unwrap();
        // Somebody is there.
        std::thread::spawn(|| {
            unsafe { SetThreadPriority(GetCurrentThread(), 15) };
            for x in [3, -3].into_iter().cycle() {
                if !QUIET.load(Relaxed) {
                    nudge(x);
                }
                std::thread::sleep(Duration::from_millis(80));
            }
        });
        let exe = |n: &str| format!("{others}\\{n}");
        let mut hold: HashMap<&str, Program> = [HOLDER, READER].into_iter().map(|n| (n, Program::start(&exe(n), &["holder"]))).collect();
        let native = Frozen::start(&exe(r"app\app.exe"), &["app", folder]);
        let net = Frozen::start(&exe(r"netapp\netapp.exe"), &[folder]);
        // Two programs from elsewhere have wrapper.dll too, nobody has overlay.dll.
        let (wrapper, overlay) = (format!("{folder}\\wrapper.dll"), format!("{folder}\\overlay.dll"));
        let others_too = [r"C:\elsewhere\one\one.exe", r"C:\another\two.exe"].map(|e| Program::start(e, &["bystander", &wrapper]));
        println!("the others have it: {:?}", others_too.each_ref().map(|p| p.line(10)));
        let as_others = Frozen::start(&exe(r"wrapped\wrapped.exe"), &["app", folder, &wrapper, "0"]);
        let overlaid = |how| Frozen::start(&exe(r"alone\alone.exe"), &["app", folder, &overlay, how]);
        let mut alone = overlaid("2");
        let log = std::env::current_dir().unwrap().join("whole.jsonl").display().to_string();
        let _ = std::fs::remove_file(&log);
        let watch = Program::start(program, &["watch", "--always", "--no-limit", "--log", &log]);
        println!("{program}: {:?}", watch.line(60));
        std::thread::sleep(Duration::from_secs(9));
        if !native.to_front() {
            println!("{} stays in front: nothing would be noticed, so nothing is tested", front());
            std::process::exit(2);
        }

        let mut freq = 0;
        unsafe { QueryPerformanceFrequency(&mut freq) };
        let mut done = vec![];
        for round in 0..rounds {
            if round > 0 {
                alone = overlaid(["2", "1"][round % 2]);
            }
            for (i, &(what, case, _, beside)) in SCENES.iter().enumerate() {
                if !only.is_empty() && !only.contains(&i) {
                    continue;
                }
                let app = [&native, &net, &as_others, &alone][case / 100];
                let front = app.to_front();
                std::thread::sleep(Duration::from_millis(1000));
                let long = [900, 1300, 2100][round % 3];
                let (mut noise, mut hook) = (None, 0);
                match beside {
                    Has(who) => {
                        for (n, share) in who {
                            let h = hold.get_mut(n).unwrap();
                            let _ = writeln!(h.to, "{share} {}", if case == 12 { long + 500 } else { long });
                            let said = h.line(5);
                            if said != "ok" {
                                println!("{n}: {said:?}");
                            }
                        }
                    }
                    Floods(n) => {
                        let p = Program::start(&exe(n), &["flood"]);
                        p.line(5);
                        std::thread::sleep(Duration::from_millis(1500));
                        noise = Some(p);
                    }
                    Switches => {
                        let p = Program::start(&exe("switcher.exe"), &["switcher"]);
                        p.line(5);
                        std::thread::sleep(Duration::from_millis(1500));
                        noise = Some(p);
                    }
                    Hook => unsafe {
                        let m = LoadLibraryW(wide(&format!("{folder}\\hooker.dll")).as_ptr());
                        hook = SetWindowsHookExW(3, GetProcAddress(m, b"hook\0".as_ptr()), m, app.tid);
                        PostMessageW(app.window, 0x8002, 0, 0);
                        PostMessageW(app.window, 0x804d, long as usize, 0);
                    },
                    Nothing => {}
                }
                if beside != Hook {
                    unsafe { PostMessageW(app.window, 0x8001, case, long as isize) };
                }
                let l = app.p.line(40);
                drop(noise);
                if hook != 0 {
                    unsafe { UnhookWindowsHookEx(hook) };
                }
                if let Has(who) = beside {
                    who.iter().for_each(|(n, _)| drop(hold[n].line(10)));
                }
                match l.split_once(' ').and_then(|(a, b)| Some((a.parse::<i64>().ok()?, b.parse::<i64>().ok()?))) {
                    Some((from, to)) => done.push((i, app.pid, from, to, front)),
                    None => println!("{what}: no answer: {l:?}"),
                }
                std::thread::sleep(Duration::from_millis(4000));
            }
        }
        std::thread::sleep(Duration::from_secs(4));
        drop(watch);

        let text = std::fs::read_to_string(&log).unwrap_or_default();
        let lines: Vec<&str> = text.lines().filter(|l| l.contains(VERDICT)).collect();
        let mut sums = vec![[0; 5]; SCENES.len()];
        let mut nameable = 0;
        for &(i, pid, from, to, front) in &done {
            let num = |l: &str, k: &str| value(l, "\"victim\"", k).parse::<i64>().unwrap_or(0);
            let found: Vec<&&str> = lines.iter().filter(|l| num(l, "pid") == pid as i64 && 2 * (num(l, "to_qpc").min(to) - num(l, "from_qpc").max(from)) > to - from).collect();
            // Said twice, the worse one counts.
            let got = found.iter().map(|l| judge(SCENES[i].2, l)).max().unwrap_or(3);
            sums[i][got] += 1;
            let ms = (to - from) as f64 * 1000.0 / freq as f64;
            println!("{:9} {} ({ms:.0} ms{})", ["right", "inside", "not sure", "missed", "WRONG"][got], SCENES[i].0, if front { "" } else { ", not in front" });
            for l in found {
                let of = |key| value(l, VERDICT, key);
                // The DLL in between must not even be a candidate; the real add-on should be.
                let may = |n: &str| of("closer").contains(&format!("{n}: only here"));
                if SCENES[i].1 >= 200 && (may("wrapper.dll") || may("overlay.dll")) {
                    nameable += 1;
                    println!("          A DLL THAT PASSES CALLS ON COULD BE NAMED");
                }
                let list = |key: &str| l.split_once(&format!("\"{key}\":")).map_or("", |x| x.1.split(']').next().unwrap_or(""));
                println!("          {} {} {} {}; {} ms later; chain {}; shares {}; closer: {} why: {}", of("culprit"), of("name"), of("how"), of("sure"), value(l, "{", "verdict_after_ms"), list("chain"), list("shares"), of("closer"), of("why"));
            }
        }
        println!("\n{:52} right / inside / not sure / missed / WRONG", "");
        let mut all = [0; 5];
        for (s, n) in SCENES.iter().zip(&sums).filter(|(_, n)| n.iter().sum::<i32>() > 0) {
            println!("{:52} {:3} {:3} {:3} {:3} {:3}", s.0, n[0], n[1], n[2], n[3], n[4]);
            (0..5).for_each(|k| all[k] += n[k]);
        }
        println!("{:52} {:3} {:3} {:3} {:3} {:3}", "all", all[0], all[1], all[2], all[3], all[4]);
        println!("a DLL that only passes calls on could have been named: {nameable} times");
        std::process::exit((all[4] + nameable > 0) as i32);
    }
}
