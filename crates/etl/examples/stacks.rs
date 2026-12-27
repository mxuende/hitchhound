//! Which DLL inside a frozen program holds it up? An experiment on real Windows (administrator):
//! DLLs are planted in a program with a window, and once a freeze has lasted 300 ms, several ways
//! to learn where the window's thread is are compared. See docs/ETL.md.
//!
//! stacks <folder of the planted DLLs> [rounds] [--load] [--victim=other.exe]   what each way says about each cause
//!     `--victim`: a 32-bit copy of this program, with 32-bit DLLs
//! stacks --cost                                             what each way costs while it is on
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
    use std::io::{BufRead, BufReader};
    use std::process::{Command, Stdio};
    use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
    use std::sync::OnceLock;
    use std::time::{Duration, Instant};

    type Back = extern "C" fn(u32);
    type Work = extern "C" fn(u32, u32, Back, isize) -> u32;

    #[link(name = "kernel32")]
    extern "system" {
        fn QueryPerformanceCounter(t: *mut i64) -> i32;
        fn QueryPerformanceFrequency(t: *mut i64) -> i32;
        fn GetCurrentThreadId() -> u32;
        fn GetCurrentProcess() -> isize;
        fn Sleep(ms: u32);
        fn CreateEventW(security: usize, manual: i32, set: i32, name: *const u16) -> isize;
        fn SetEvent(h: isize) -> i32;
        fn CloseHandle(h: isize) -> i32;
        fn WaitForSingleObject(h: isize, ms: u32) -> u32;
        fn LoadLibraryW(name: *const u16) -> isize;
        fn GetProcAddress(module: isize, name: *const u8) -> *const c_void;
        fn OpenProcess(rights: u32, inherit: i32, pid: u32) -> isize;
        fn K32GetProcessImageFileNameW(process: isize, name: *mut u16, len: u32) -> u32;
        fn K32GetMappedFileNameW(process: isize, at: usize, name: *mut u16, len: u32) -> u32;
        fn CreateNamedPipeW(name: *const u16, open: u32, mode: u32, max: u32, out: u32, inp: u32, ms: u32, security: usize) -> isize;
        fn ConnectNamedPipe(h: isize, o: usize) -> i32;
        fn DisconnectNamedPipe(h: isize) -> i32;
        fn ReadFile(file: isize, to: *mut u8, len: u32, read: *mut u32, o: usize) -> i32;
        fn WriteFile(file: isize, from: *const u8, len: u32, written: *mut u32, o: usize) -> i32;
    }
    #[link(name = "user32")]
    extern "system" {
        fn RegisterClassW(c: *const Class) -> u16;
        fn CreateWindowExW(ex: u32, class: *const u16, title: *const u16, style: u32, x: i32, y: i32, w: i32, h: i32, parent: isize, menu: isize, module: isize, p: usize) -> isize;
        fn DefWindowProcW(h: isize, msg: u32, w: usize, l: isize) -> isize;
        fn GetMessageW(msg: *mut [u64; 6], window: isize, first: u32, last: u32) -> i32;
        fn DispatchMessageW(msg: *const [u64; 6]) -> isize;
        fn PostMessageW(h: isize, msg: u32, w: usize, l: isize) -> i32;
        fn SendMessageTimeoutW(h: isize, msg: u32, w: usize, l: isize, flags: u32, ms: u32, out: *mut usize) -> isize;
        fn SetWindowsHookExW(kind: i32, f: *const c_void, module: isize, tid: u32) -> isize;
    }
    #[link(name = "advapi32")]
    extern "system" {
        fn StartTraceW(session: *mut u64, name: *const u16, p: *mut Properties) -> u32;
        fn ControlTraceW(session: u64, name: *const u16, p: *mut Properties, code: u32) -> u32;
        fn TraceSetInformation(session: u64, class: u32, what: *const c_void, len: u32) -> u32;
        fn TraceQueryInformation(session: u64, class: u32, what: *mut c_void, len: u32, got: *mut u32) -> u32;
        fn OpenProcessToken(process: isize, rights: u32, token: *mut isize) -> i32;
        fn LookupPrivilegeValueW(system: usize, name: *const u16, luid: *mut u64) -> i32;
        fn AdjustTokenPrivileges(token: isize, off: i32, new: *const [u32; 4], len: u32, old: usize, got: usize) -> i32;
        fn GetFileSecurityW(file: *const u16, what: u32, to: *mut u8, len: u32, need: *mut u32) -> i32;
    }

    /// WNDCLASSW
    #[repr(C)]
    struct Class {
        style: u32,
        f: extern "system" fn(isize, u32, usize, isize) -> isize,
        extra: [i32; 2],
        handles: [isize; 4],
        menu: *const u16,
        name: *const u16,
    }
    /// EVENT_TRACE_PROPERTIES with room for the two names behind it.
    #[repr(C, align(8))]
    struct Properties {
        n: [u32; 30],
        names: [u16; 1024],
    }
    const SESSION: &str = "Hitchhound stacks";
    fn properties(file: &str) -> Properties {
        let mut p = Properties { n: [0; 30], names: [0; 1024] };
        p.n[0] = std::mem::size_of::<Properties>() as u32;
        p.n[6..10].copy_from_slice(&[0x6c1a9a5e, 0x4d2b7f10, 0x9f3e21b4, 0x57c8d06b]);
        p.n[10] = 1; // performance counter
        p.n[11] = 0x2_0000;
        p.n[12] = 256; // KB per buffer
        p.n[13] = 64;
        p.n[14] = 512;
        p.n[16] = 0x0200_0001; // system logger, one file from start to end
        // As our recorder: processes, threads, switches, routines, interrupts, disk, wake-ups, page faults, network
        p.n[18] = 0x1 | 0x2 | 0x10 | 0x20 | 0x40 | 0x100 | 0x400 | 0x800 | 0x2000 | 0x1_0000;
        p.n[28] = 120 + 1024;
        p.n[29] = 120;
        p.names[512..512 + file.len()].copy_from_slice(&file.encode_utf16().collect::<Vec<_>>());
        p
    }
    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain([0]).collect()
    }
    fn now() -> i64 {
        let mut t = 0;
        unsafe { QueryPerformanceCounter(&mut t) };
        t
    }

    // ---- the ways to switch on and off

    const SWITCH: u32 = 1; // stack of every thread that comes to a processor
    const READY: u32 = 2; // stack of every thread that wakes another
    const FILES: u32 = 8; // every file that is opened, and what came of it
    const PROFILE: u32 = 4; // stack of what runs, 1000 times a second on each processor

    struct Session(u64);
    impl Session {
        fn start(file: &str) -> Session {
            stop();
            let mut h = 0;
            let rc = unsafe { StartTraceW(&mut h, wide(SESSION).as_ptr(), &mut properties(file)) };
            if rc != 0 {
                println!("StartTrace: {rc}, so only the look from outside means something");
            }
            Session(h)
        }
        /// Says what Windows answered: to the list of events with a stack, and to the profile.
        fn set(&self, ways: u32) -> (u32, u32) {
            if self.0 == 0 || self.0 == 0xcafe_4242 {
                return (1, 1); // not recording, or wine's stand-in
            }
            // CLASSIC_EVENT_ID: the group's GUID, the type, seven bytes of nothing
            let id = |guid: [u32; 4], kind: u32| [guid[0], guid[1], guid[2], guid[3], kind, 0];
            let thread = [0x3d6f_a8d1, 0x11d0_fe05, 0xc000_da9d, 0x7cba_d74f];
            let perf = [0xce1d_bfb4, 0x4da6_137e, 0x593f_b087, 0xbc2c_10aa];
            let all = [(SWITCH, id(thread, 36)), (READY, id(thread, 50)), (PROFILE, id(perf, 46))];
            let ids: Vec<[u32; 6]> = all.iter().filter(|a| ways & a.0 != 0).map(|a| a.1).collect();
            unsafe {
                let a = TraceSetInformation(self.0, 3, ids.as_ptr() as *const c_void, 24 * ids.len() as u32);
                let mut mask = [0u32; 8];
                let q = TraceQueryInformation(self.0, 4, mask.as_mut_ptr() as *mut c_void, 32, std::ptr::null_mut());
                let before = mask;
                mask[0] = mask[0] & !0x700_0000 | if ways & PROFILE != 0 { 0x100_0000 } else { 0 } | if ways & FILES != 0 { 0x600_0000 } else { 0 };
                let b = if q != 0 || before == mask { q } else { TraceSetInformation(self.0, 4, mask.as_ptr() as *const c_void, 32) };
                (a, b)
            }
        }
        /// KB written so far, events lost.
        fn size(&self) -> (u64, u32) {
            let mut p = properties("");
            unsafe { ControlTraceW(self.0, std::ptr::null(), &mut p, 3) }; // FLUSH
            unsafe { ControlTraceW(self.0, std::ptr::null(), &mut p, 0) }; // QUERY
            (p.n[23] as u64 * p.n[12] as u64, p.n[22])
        }
    }
    fn stop() -> u32 {
        unsafe { ControlTraceW(0, wide(SESSION).as_ptr(), &mut properties(""), 1) }
    }
    /// The profile needs it.
    fn privilege(name: &str) -> bool {
        unsafe {
            let (mut token, mut luid) = (0, 0u64);
            let ok = OpenProcessToken(GetCurrentProcess(), 0x28, &mut token) != 0 && LookupPrivilegeValueW(0, wide(name).as_ptr(), &mut luid) != 0;
            ok && AdjustTokenPrivileges(token, 0, &[1, luid as u32, (luid >> 32) as u32, 2], 0, 0, 0) != 0
        }
    }

    // ---- the program that freezes

    /// What happens, and which file is to blame ("" = the program itself).
    const CASES: [(&str, &str); 21] = [
        ("sleeper.dll sleeps", "sleeper.dll"),
        ("cruncher.dll computes", "cruncher.dll"),
        ("asker.dll waits for a server", "asker.dll"),
        ("sleeper.dll sleeps in many short pieces", "sleeper.dll"),
        ("a thread of cruncher.dll computes, the window waits", "cruncher.dll"),
        ("hook.dll, brought in by another program, sleeps", "hook.dll"),
        ("a foreign file in System32 sleeps", "hhplant.ime"),
        ("the program sleeps", ""),
        ("the program computes", ""),
        ("the program sleeps, called by through.dll", ""),
        ("the program computes, called by through.dll", ""),
        ("a thread of the program computes, asker.dll waits for it", ""),
        ("own.dll from the program's folder sleeps", ""),
        ("the program waits for a server", ""),
        ("60% the program, 40% sleeper.dll", ""),
        // Pairs that look alike in the switches: does the stack tell them apart?
        ("recv from a server that never answers, with a limit", ""),
        ("connect to a dead address, with a limit", ""),
        ("opens a locked file again and again, 50 ms between", ""),
        ("pauses of 50 ms, nothing else", ""),
        ("a helper computes on the program's own order", ""),
        ("a helper is busy for somebody else first", ""),
    ];
    /// So many of them are about DLLs.
    const DLL_CASES: usize = 15;
    const HOOKED: usize = 5;

    fn compute(ms: u32) {
        let end = Instant::now() + Duration::from_millis(ms as u64);
        let mut x = 1u64;
        while Instant::now() < end {
            (0..1000).for_each(|_| x = std::hint::black_box(x.wrapping_mul(0x9e37_79b9_7f4a_7c15).rotate_left(7)));
        }
    }
    extern "C" fn sleeps(ms: u32) {
        unsafe { Sleep(ms) };
        std::hint::black_box(ms);
    }
    extern "C" fn computes(ms: u32) {
        compute(ms);
        std::hint::black_box(ms);
    }
    static DLLS: OnceLock<HashMap<&'static str, Work>> = OnceLock::new();

    fn act(case: usize, ms: u32) {
        let dll = |name: &str, how: u32, ms: u32, back: Back, h: isize| {
            if let Some(f) = DLLS.get().and_then(|d| d.get(name)) {
                f(how, ms, back, h);
            }
        };
        match case {
            0 => dll("sleeper.dll", 1, ms, sleeps, 0),
            1 => dll("cruncher.dll", 2, ms, sleeps, 0),
            2 => dll("asker.dll", 3, ms, sleeps, 0),
            3 => dll("sleeper.dll", 4, ms, sleeps, 0),
            4 => dll("cruncher.dll", 6, ms, sleeps, 0),
            6 => dll("hhplant.ime", 1, ms, sleeps, 0),
            7 => sleeps(ms),
            8 => computes(ms),
            9 => dll("through.dll", 5, ms, sleeps, 0),
            10 => dll("through.dll", 5, ms, computes, 0),
            11 => {
                let h = unsafe { CreateEventW(0, 0, 0, std::ptr::null()) };
                let t = std::thread::spawn(move || {
                    compute(ms);
                    unsafe { SetEvent(h) };
                });
                dll("asker.dll", 7, ms, sleeps, h);
                let _ = t.join();
                unsafe { CloseHandle(h) };
            }
            12 => dll("own.dll", 1, ms, sleeps, 0),
            13 => {
                use std::io::{Read, Write};
                let _ = std::fs::OpenOptions::new().read(true).write(true).open(r"\\.\pipe\hitchhound-planted").and_then(|mut p| {
                    p.write_all(&ms.to_le_bytes())?;
                    p.read_exact(&mut [0])
                });
            }
            15 => {
                use std::io::Read;
                let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
                let mut c = std::net::TcpStream::connect(l.local_addr().unwrap()).unwrap();
                c.set_read_timeout(Some(Duration::from_millis(ms as u64))).unwrap();
                let _ = c.read(&mut [0]);
            }
            // An address for documentation: nobody answers there.
            16 => drop(std::net::TcpStream::connect_timeout(&"192.0.2.1:9".parse().unwrap(), Duration::from_millis(ms as u64))),
            17 => (0..ms / 50).for_each(|_| {
                drop(std::fs::File::open("locked.txt"));
                unsafe { Sleep(50) };
            }),
            18 => (0..ms / 50).for_each(|_| unsafe { Sleep(50) }),
            19 => order(ms),
            20 => order(1),
            14 => {
                sleeps(ms * 6 / 10);
                dll("sleeper.dll", 1, ms * 4 / 10, sleeps, 0);
            }
            _ => {}
        }
    }
    /// Lets the helper compute and waits for its answer.
    fn order(ms: u32) {
        use std::io::{Read, Write};
        let _ = std::fs::OpenOptions::new().read(true).write(true).open(r"\\.\pipe\hitchhound-planted").and_then(|mut p| {
            p.write_all(&(ms | COMPUTE).to_le_bytes())?;
            p.read_exact(&mut [0])
        });
    }
    const COMPUTE: u32 = 1 << 31;
    static BEGAN: AtomicU64 = AtomicU64::new(0);
    extern "system" fn window(h: isize, msg: u32, w: usize, l: isize) -> isize {
        match msg {
            0x8001 => {
                let from = now();
                act(w, l as u32);
                println!("{from} {}", now());
                0
            }
            // The hook has slept before this one came through; the message before it told us when.
            0x8002 => {
                BEGAN.store(now() as u64, Relaxed);
                0
            }
            0x804d => {
                println!("{} {}", BEGAN.load(Relaxed), now());
                0
            }
            _ => unsafe { DefWindowProcW(h, msg, w, l) },
        }
    }
    fn victim(folder: &str) {
        let own = std::env::current_exe().unwrap().parent().unwrap().join("own.dll").display().to_string();
        let mut all = HashMap::new();
        for name in ["sleeper.dll", "cruncher.dll", "asker.dll", "through.dll", "innocent.dll", "own.dll", "hhplant.ime"] {
            let path = match name {
                "own.dll" => own.clone(),
                "hhplant.ime" => r"C:\Windows\System32\hhplant.ime".into(),
                _ => format!("{folder}\\{name}"),
            };
            let f = unsafe { GetProcAddress(LoadLibraryW(wide(&path).as_ptr()), b"work\0".as_ptr()) };
            if f.is_null() {
                eprintln!("no {path}");
            } else {
                all.insert(name, unsafe { std::mem::transmute::<*const c_void, Work>(f) });
            }
        }
        let _ = DLLS.set(all);
        unsafe {
            let name = wide("Hitchhound planted");
            RegisterClassW(&Class { style: 0, f: window, extra: [0; 2], handles: [0; 4], menu: std::ptr::null(), name: name.as_ptr() });
            let h = CreateWindowExW(0, name.as_ptr(), name.as_ptr(), 0, 0, 0, 0, 0, -3, 0, 0, 0);
            println!("{h} {} {}", GetCurrentThreadId(), std::process::id());
            let mut msg = [0; 6];
            while GetMessageW(&mut msg, 0, 0, 0) > 0 {
                DispatchMessageW(&msg);
            }
        }
    }
    /// Answers every question after as many milliseconds as it asks for. One order after the other is computed.
    fn server() {
        static WORK: std::sync::Mutex<()> = std::sync::Mutex::new(());
        let h = unsafe { CreateNamedPipeW(wide(r"\\.\pipe\hitchhound-planted").as_ptr(), 3, 0, 4, 64, 64, 0, 0) };
        let (mut ms, mut n) = ([0u8; 4], 0);
        loop {
            unsafe {
                ConnectNamedPipe(h, 0);
                if ReadFile(h, ms.as_mut_ptr(), 4, &mut n, 0) != 0 {
                    let order = u32::from_le_bytes(ms);
                    if order & COMPUTE != 0 {
                        let _one = WORK.lock();
                        compute(order & !COMPUTE);
                    } else {
                        Sleep(order);
                    }
                    WriteFile(h, ms.as_ptr(), 1, &mut n, 0);
                    ReadFile(h, ms.as_mut_ptr(), 1, &mut n, 0); // until the other side is gone
                }
                DisconnectNamedPipe(h);
            }
        }
    }

    // ---- reading the thread's stack from outside

    #[cfg(target_arch = "x86_64")]
    mod outside {
        use std::ffi::c_void;
        #[link(name = "kernel32")]
        extern "system" {
            fn OpenThread(rights: u32, inherit: i32, tid: u32) -> isize;
            fn SuspendThread(h: isize) -> u32;
            fn ResumeThread(h: isize) -> u32;
            fn GetThreadContext(h: isize, c: *mut Context) -> i32;
            fn ReadProcessMemory(process: isize, at: u64, to: *mut c_void, len: usize, got: *mut usize) -> i32;
        }
        #[link(name = "dbghelp")]
        extern "system" {
            fn SymInitializeW(process: isize, path: usize, invade: i32) -> i32;
            fn SymSetOptions(o: u32) -> u32;
            fn SymFunctionTableAccess64(process: isize, at: u64) -> *mut c_void;
            fn SymGetModuleBase64(process: isize, at: u64) -> u64;
            #[allow(clippy::type_complexity)]
            fn StackWalk64(
                machine: u32, process: isize, thread: isize, frame: *mut [u64; 48], c: *mut Context,
                read: extern "system" fn(isize, u64, *mut c_void, u32, *mut u32) -> i32,
                table: unsafe extern "system" fn(isize, u64) -> *mut c_void,
                base: unsafe extern "system" fn(isize, u64) -> u64, translate: usize,
            ) -> i32;
        }
        #[repr(C, align(16))]
        struct Context([u64; 154]);
        static COPY: std::sync::Mutex<(u64, Vec<u8>)> = std::sync::Mutex::new((0, vec![]));

        /// Stack from the copy, everything else (code, tables) from the program.
        extern "system" fn read(process: isize, at: u64, to: *mut c_void, len: u32, got: *mut u32) -> i32 {
            let copy = COPY.lock().unwrap();
            let from = at.wrapping_sub(copy.0) as usize;
            if at >= copy.0 && from + len as usize <= copy.1.len() {
                unsafe {
                    std::ptr::copy_nonoverlapping(copy.1.as_ptr().add(from), to as *mut u8, len as usize);
                    *got = len;
                }
                return 1;
            }
            let mut n = 0;
            let ok = unsafe { ReadProcessMemory(process, at, to, len as usize, &mut n) };
            unsafe { *got = n as u32 };
            ok
        }
        pub fn prepare(process: isize) -> bool {
            unsafe {
                SymSetOptions(0x4 | 0x200); // load late, no message boxes
                SymInitializeW(process, 0, 1) != 0
            }
        }
        /// The return addresses, and how long the thread was held (microseconds).
        pub fn stack(process: isize, tid: u32) -> Option<(Vec<u64>, f64)> {
            unsafe {
                let h = OpenThread(0x2 | 0x8 | 0x40, 0, tid);
                let mut c = Context([0; 154]);
                c.0[6] = 0x10_000b; // flags: control, integer, floating point
                let mut bytes = vec![0u8; 64 << 10];
                let start = std::time::Instant::now();
                if h == 0 || SuspendThread(h) == u32::MAX {
                    return None;
                }
                let ok = GetThreadContext(h, &mut c);
                let sp = c.0[0x98 / 8];
                let mut len = 0;
                while ok != 0 && len < bytes.len() {
                    let part = 4096 - ((sp as usize + len) & 4095);
                    let part = part.min(bytes.len() - len);
                    if ReadProcessMemory(process, sp + len as u64, bytes[len..].as_mut_ptr() as *mut c_void, part, &mut 0) == 0 {
                        break;
                    }
                    len += part;
                }
                ResumeThread(h);
                let held = start.elapsed().as_secs_f64() * 1e6;
                bytes.truncate(len);
                *COPY.lock().unwrap() = (sp, bytes);
                let mut f = [0u64; 48];
                (f[0], f[4], f[6]) = (c.0[0xf8 / 8], c.0[0xa0 / 8], sp);
                (f[1], f[5], f[7]) = (3 << 32, 3 << 32, 3 << 32);
                let mut out = vec![];
                while out.len() < 100 && StackWalk64(0x8664, process, h, &mut f, &mut c, read, SymFunctionTableAccess64, SymGetModuleBase64, 0) != 0 && f[0] != 0 {
                    out.push(f[0]);
                }
                super::CloseHandle(h);
                Some((out, held))
            }
        }
    }
    #[cfg(not(target_arch = "x86_64"))]
    mod outside {
        pub fn prepare(_: isize) -> bool {
            false
        }
        pub fn stack(_: isize, _: u32) -> Option<(Vec<u64>, f64)> {
            None
        }
    }

    // ---- from an address to a file

    struct Modules {
        process: isize,
        exe: String,
        pages: HashMap<u64, String>,
        kinds: HashMap<String, String>,
        asked: Duration,
        /// Where Windows' own entry points begin (ntdll.dll, at the same place in every 64-bit program).
        calls: Vec<(u64, String)>,
        /// `inner` tells the call instead of the file.
        by_call: bool,
    }
    /// The exported functions of our ntdll.dll.
    fn calls() -> Vec<(u64, String)> {
        #[link(name = "kernel32")]
        extern "system" {
            fn GetModuleHandleW(name: *const u16) -> u64;
        }
        let mut all = vec![];
        unsafe {
            let base = GetModuleHandleW(wide("ntdll.dll").as_ptr());
            let u = |at: u64| ((base + at) as *const u32).read_unaligned() as u64;
            let dir = u(u(0x3c) + if cfg!(target_pointer_width = "64") { 24 + 112 } else { 24 + 96 });
            for i in 0..u(dir + 24) {
                let name = std::ffi::CStr::from_ptr((base + u(u(dir + 32) + 4 * i)) as *const _).to_string_lossy().into_owned();
                let n = ((base + u(dir + 36) + 2 * i) as *const u16).read_unaligned() as u64;
                if !name.starts_with("Zw") {
                    all.push((base + u(u(dir + 28) + 4 * n), name));
                }
            }
        }
        all.sort();
        all
    }
    impl Modules {
        /// The file that is mapped at this address, as Windows names it.
        fn file(&mut self, at: u64) -> String {
            let p = self.process;
            let asked = &mut self.asked;
            self.pages
                .entry(at >> 12)
                .or_insert_with(|| {
                    let t = Instant::now();
                    let mut name = [0u16; 1024];
                    let n = unsafe { K32GetMappedFileNameW(p, at as usize, name.as_mut_ptr(), 1024) };
                    *asked += t.elapsed();
                    String::from_utf16_lossy(&name[..n as usize])
                })
                .clone()
        }
        /// "windows" if it is a part of Windows, "" if it belongs to the program, else its name.
        fn kind(&mut self, path: &str) -> String {
            if let Some(k) = self.kinds.get(path) {
                return k.clone();
            }
            let folder = |p: &str| p.rsplit_once('\\').map_or("", |f| f.0).to_lowercase();
            let name = path.rsplit('\\').next().unwrap_or("").to_string();
            let k = if format!("{}\\", folder(path)).starts_with(&format!("{}\\", folder(&self.exe))) {
                String::new()
            } else if path.to_lowercase().contains("\\windows\\") && by_windows(path) {
                "windows".into()
            } else {
                name
            };
            self.kinds.insert(path.into(), k.clone());
            k
        }
        /// The innermost file that is no part of Windows: it is the one that called Windows, or computes itself.
        /// "?" for code that is in no file, such as what a runtime compiles.
        fn inner(&mut self, stack: &[u64]) -> Option<String> {
            if self.by_call {
                return Some(self.call(stack)).filter(|c| !c.is_empty());
            }
            stack.iter().filter(|a| **a < 1 << 47).find_map(|&a| {
                let f = self.file(a);
                Some(if f.is_empty() { "?".into() } else { self.kind(&f) }).filter(|k| k != "windows")
            })
        }
        /// The call into Windows, and through which of its files.
        fn call(&mut self, stack: &[u64]) -> String {
            let mut out: Vec<String> = vec![];
            for (i, a) in stack.iter().copied().filter(|a| *a < 1 << 47).enumerate() {
                let f = self.file(a);
                if f.is_empty() || self.kind(&f) != "windows" {
                    if i == 0 {
                        out.push("computes".into());
                    }
                    break;
                }
                let name = f.rsplit('\\').next().unwrap_or("").to_lowercase();
                if i == 0 && name == "ntdll.dll" {
                    out.push(self.calls.partition_point(|c| c.0 <= a).checked_sub(1).map_or("?".into(), |k| self.calls[k].1.clone()));
                } else if name != "ntdll.dll" && out.last() != Some(&name) {
                    out.push(name);
                }
            }
            out.join(" < ")
        }
        fn show(&mut self, stack: &[u64]) -> String {
            let mut names: Vec<String> = stack.iter().filter(|a| **a < 1 << 47).map(|&a| self.file(a).rsplit('\\').next().unwrap_or("").to_string()).collect();
            names.dedup();
            names.join(" < ")
        }
    }
    /// Files of Windows belong to its installer; a file that somebody else put into System32 does not.
    fn by_windows(path: &str) -> bool {
        let mut b = [0u8; 512];
        let ok = unsafe { GetFileSecurityW(wide(&format!(r"\\?\GLOBALROOT{path}")).as_ptr(), 1, b.as_mut_ptr(), 512, &mut 0) };
        let at = u32::from_le_bytes([b[4], b[5], b[6], b[7]]) as usize;
        // S-1-5-80-956008885-...: the service "TrustedInstaller"
        ok != 0 && b.get(at..at + 16).is_some_and(|s| s[..8] == [1, 6, 0, 0, 0, 0, 0, 5] && s[8..12] == 80u32.to_le_bytes() && s[12..16] == 956_008_885u32.to_le_bytes())
    }

    // ---- the experiment

    struct Round {
        case: usize,
        from: u64,
        to: u64,
        /// 0 recorded, 1 looked at from outside, 2 both at once
        how: usize,
        /// Stacks read from outside.
        seen: Vec<Vec<u64>>,
    }
    #[derive(Default)]
    struct Tape {
        /// time, new thread, old thread
        switches: Vec<(u64, u32, u32)>,
        /// time, woken thread, by which (0 = interrupt)
        wakes: Vec<(u64, u32, u32)>,
        stacks: HashMap<(u64, u32), Vec<u64>>,
        samples: Vec<(u64, u32)>,
        /// whose thread it is, from when on: Windows gives the numbers of ended threads to new ones
        owner: HashMap<u32, Vec<(u64, u32)>>,
        /// files that could not be opened: time, thread, Windows' answer, name
        refused: Vec<(u64, u32, u32, String)>,
        /// how many events with a stack, and their bytes
        size: (u64, u64),
    }
    fn tape(bytes: &[u8]) -> Tape {
        let mut t = Tape::default();
        let mut running: HashMap<u16, u32> = HashMap::new();
        let u = |d: &[u8], at: usize| d.get(at..at + 4).map_or(0, |b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]));
        let q = |d: &[u8], at: usize| u(d, at) as u64 | (u(d, at + 4) as u64) << 32;
        let mut opening = HashMap::new();
        lagcam_etl::raw(bytes, |e| match e.hook {
            0x0440 => {
                let name: Vec<u16> = e.data.get(32..).unwrap_or_default().chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).take_while(|c| *c != 0).collect();
                opening.insert(q(e.data, 0), (u(e.data, 16), String::from_utf16_lossy(&name)));
            }
            0x044c => {
                if let Some((tid, name)) = opening.remove(&q(e.data, 0)).filter(|_| u(e.data, 16) >> 30 == 3) {
                    t.refused.push((e.ts, tid, u(e.data, 16), name));
                }
            }
            0x0524 => {
                t.switches.push((e.ts, u(e.data, 0), u(e.data, 4)));
                running.insert(e.cpu, u(e.data, 0));
            }
            0x0532 => {
                let by = if e.data.get(6).is_some_and(|f| f & 1 != 0) { 0 } else { running.get(&e.cpu).copied().unwrap_or(0) };
                t.wakes.push((e.ts, u(e.data, 0), by));
            }
            0x0501 | 0x0503 => t.owner.entry(u(e.data, 4)).or_default().push((e.ts, u(e.data, 0))),
            0x0f2e => t.samples.push((e.ts, u(e.data, 8))),
            0x1820 => {
                t.size = (t.size.0 + 1, t.size.1 + e.data.len() as u64 + 16);
                t.stacks.entry((q(e.data, 0), u(e.data, 12))).or_default().extend((16..e.data.len().saturating_sub(7)).step_by(8).map(|at| q(e.data, at)));
            }
            _ => {}
        })
        .unwrap_or_default();
        t
    }

    impl Tape {
        fn owner_at(&self, tid: u32, ts: u64) -> Option<u32> {
            self.owner.get(&tid)?.iter().rev().find(|o| o.0 <= ts).map(|o| o.1)
        }
    }

    /// Who ended the wait of `tid` that began at `start` and ended before `end`? 0 = no thread.
    fn woken_by(t: &Tape, tid: u32, start: u64, end: u64) -> u32 {
        let w = &t.wakes[t.wakes.partition_point(|w| w.0 < start)..];
        w.iter().take_while(|w| w.0 <= end).find(|w| w.1 == tid).map_or(0, |w| w.2)
    }

    /// Who had thread `tid` between two moments? Adds up times per file. A wait is known by the
    /// stack with which the thread comes back, the time on a processor by samples.
    #[allow(clippy::too_many_arguments)]
    fn blame(t: &Tape, m: &mut Modules, pid: u32, tid: u32, from: u64, to: u64, ways: u32, deep: u32, sum: &mut HashMap<String, f64>) {
        // From switch to switch: when, until when, away from the processor?
        let mut parts: Vec<(u64, u64, bool)> = vec![];
        let mut last = None;
        for &(ts, new, old) in &t.switches[t.switches.partition_point(|s| s.0 < from.saturating_sub(1 << 24))..] {
            if new != tid && old != tid {
                continue;
            }
            if let Some((start, away)) = last.replace((ts, old == tid)) {
                parts.push((start, ts, away));
            }
            if ts > to + (1 << 21) {
                break;
            }
        }
        for (i, &(start, end, away)) in parts.iter().enumerate().filter(|p| p.1 .0 < to && p.1 .1 > from) {
            let (x, y) = (from.max(start), to.min(end));
            let len = (y - x) as f64;
            if away {
                let by = woken_by(t, tid, start, end);
                if by != 0 && by != tid && deep > 0 && t.owner_at(by, end) == Some(pid) {
                    // A thread of the same program: what was that one doing?
                    blame(t, m, pid, by, x, y, ways, deep - 1, sum);
                } else if ways & SWITCH != 0 {
                    // Windows writes the program's part of a stack when the thread returns to the program. If it only
                    // came back for a moment inside Windows, that part is missing here, and the next one is the same.
                    let mut k = None;
                    for j in (i..parts.len().min(i + 64)).step_by(2) {
                        let Some(s) = t.stacks.get(&(parts[j].1, tid)) else { break };
                        k = m.inner(s);
                        if k.is_some() || s.iter().any(|a| *a < 1 << 47) || parts.get(j + 1).is_none_or(|p| p.2 || p.1 - p.0 > 1000) {
                            break;
                        }
                    }
                    if let Some(k) = k {
                        *sum.entry(k).or_default() += len;
                    }
                }
            } else if ways & PROFILE != 0 {
                let s = &t.samples[t.samples.partition_point(|s| s.0 < x)..];
                let known: Vec<String> = s.iter().take_while(|s| s.0 <= y).filter(|s| s.1 == tid).filter_map(|s| m.inner(t.stacks.get(&(s.0, tid))?)).collect();
                for k in &known {
                    *sum.entry(k.clone()).or_default() += len / known.len() as f64;
                }
            }
        }
    }
    /// Who ended the last wait of the thread, and whose thread is that?
    fn last_waker(t: &Tape, tid: u32, from: u64, to: u64) -> (u32, Option<u32>) {
        let mut last = from;
        let mut by = (0, None);
        for &(ts, new, old) in &t.switches[t.switches.partition_point(|s| s.0 < from)..] {
            if ts > to {
                break;
            }
            if old == tid {
                last = ts;
            } else if new == tid {
                let w = woken_by(t, tid, last, ts);
                by = (w, t.owner_at(w, ts));
            }
        }
        by
    }
    /// Right, not sure or wrong? `None` = not sure.
    fn verdict(sum: &HashMap<String, f64>, all: f64) -> Option<String> {
        sum.iter().find(|s| s.0 != "?" && *s.1 >= 0.6 * all).map(|s| s.0.clone())
    }

    pub fn main() {
        let args: Vec<String> = std::env::args().skip(1).collect();
        match args.first().map(String::as_str) {
            Some("--victim") => return victim(&args[1]),
            Some("--cost") => return cost(),
            _ => {}
        }
        let folder = args.first().expect("folder of the planted DLLs").clone();
        let rounds: usize = args.get(1).and_then(|a| a.parse().ok()).unwrap_or(10);
        let busy = args.iter().any(|a| a == "--load");
        println!("privilege for the profile: {}", privilege("SeSystemProfilePrivilege"));
        (0..2).for_each(|_| drop(std::thread::spawn(server)));
        let _locked = {
            use std::os::windows::fs::OpenOptionsExt;
            std::fs::OpenOptions::new().write(true).create(true).truncate(true).share_mode(0).open("locked.txt").unwrap()
        };
        if busy {
            (0..std::thread::available_parallelism().map_or(4, |n| n.get())).for_each(|_| drop(std::thread::spawn(|| loop { compute(1000) })));
        }
        let other = args.iter().find_map(|a| a.strip_prefix("--victim="));
        let mut child = Command::new(other.map_or(std::env::current_exe().unwrap(), Into::into)).args(["--victim", &folder]).stdout(Stdio::piped()).spawn().unwrap();
        let mut lines = BufReader::new(child.stdout.take().unwrap()).lines().map_while(Result::ok);
        let first: Vec<u64> = lines.next().unwrap().split(' ').filter_map(|x| x.parse().ok()).collect();
        let (hwnd, tid, pid) = (first[0] as isize, first[1] as u32, first[2] as u32);
        let hooked = other.is_none() && unsafe {
            let module = LoadLibraryW(wide(&format!("{folder}\\hook.dll")).as_ptr());
            SetWindowsHookExW(3, GetProcAddress(module, b"hook\0".as_ptr()), module, tid) != 0
        };
        println!("hook set: {hooked}");
        let process = unsafe { OpenProcess(0x410, 0, pid) };
        let t = Instant::now();
        let looks = other.is_none() && outside::prepare(process);
        println!("reading from outside: prepared {looks} in {:.1} ms", t.elapsed().as_secs_f64() * 1e3);
        let answers = |ms| unsafe { SendMessageTimeoutW(hwnd, 0, 0, 0, 0, ms, &mut 0) != 0 };

        let file = std::env::current_dir().unwrap().join("stacks.etl").display().to_string();
        let session = Session::start(&file);
        let (mut on, mut files, mut off, mut held, mut walked) = (vec![], vec![], vec![], vec![], vec![]);
        let mut done: Vec<Round> = vec![];
        let plan = (0..rounds).flat_map(|_| (0..if looks { 3 } else { 1 }).flat_map(|how| (0..if how == 0 { CASES.len() } else { DLL_CASES }).map(move |case| (how, case))));
        for (how, case) in plan.filter(|p| p.1 != HOOKED || hooked) {
            let sent = Instant::now();
            if case == 20 {
                std::thread::spawn(|| order(1200));
                unsafe { Sleep(5) };
            }
            unsafe {
                if case == HOOKED {
                    PostMessageW(hwnd, 0x8002, 0, 0);
                    PostMessageW(hwnd, 0x804d, 1200, 0);
                } else {
                    PostMessageW(hwnd, 0x8001, case, 1200);
                }
            }
            unsafe { Sleep(20) }; // or it answers before it has begun
            let (mut seen, mut is_on) = (vec![], false);
            while !answers(50) {
                if sent.elapsed() < Duration::from_millis(300) {
                    continue;
                }
                if !is_on && how != 1 {
                    let t = Instant::now();
                    on.push((session.set(SWITCH | PROFILE), t.elapsed()));
                    if case >= DLL_CASES {
                        let t = Instant::now();
                        files.push((session.set(SWITCH | PROFILE | FILES), t.elapsed()));
                    }
                    is_on = true;
                }
                if how == 0 {
                    continue;
                }
                let t = Instant::now();
                if let Some((s, us)) = outside::stack(process, tid) {
                    held.push(us);
                    walked.push(t.elapsed().as_secs_f64() * 1e6);
                    seen.push(s);
                }
            }
            unsafe { Sleep(20) }; // its stack is written when it is back in its own code
            if is_on {
                let t = Instant::now();
                off.push((session.set(0), t.elapsed()));
            }
            let l: Vec<u64> = lines.next().unwrap().split(' ').filter_map(|x| x.parse().ok()).collect();
            done.push(Round { case, from: l[0], to: l[1], how, seen });
            unsafe { Sleep(30) };
        }
        let (_, lost) = session.size();
        println!("stopped: {}, events lost: {lost}", stop());
        let ms = |v: &[((u32, u32), Duration)]| {
            let mut a: Vec<f64> = v.iter().map(|x| x.1.as_secs_f64() * 1e3).collect();
            a.sort_by(f64::total_cmp);
            format!("{:.2} ms, longest {:.2} ms, answers {:?}", a.get(a.len() / 2).unwrap_or(&0.0), a.last().unwrap_or(&0.0), v.first().map(|x| x.0))
        };
        println!("switching on: {}\nand files as well: {}\nswitching off: {}", ms(&on), ms(&files), ms(&off));
        held.sort_by(f64::total_cmp);
        walked.sort_by(f64::total_cmp);
        if let Some(most) = held.last() {
            println!("from outside: thread held {:.0} us, longest {most:.0} us; whole look {:.0} us; {} looks", held[held.len() / 2], walked[walked.len() / 2], held.len());
        }

        let bytes = std::fs::read(&file).unwrap_or_default();
        let t = tape(&bytes);
        let mut m = Modules { process, exe: String::new(), pages: HashMap::new(), kinds: HashMap::new(), asked: Duration::ZERO, calls: calls(), by_call: false };
        let mut name = [0u16; 1024];
        let n = unsafe { K32GetProcessImageFileNameW(process, name.as_mut_ptr(), 1024) };
        m.exe = String::from_utf16_lossy(&name[..n as usize]);
        println!("{} switches, {} samples, {} stacks with {} KB in {:.1} s of freezes", t.switches.len(), t.samples.len(), t.size.0, t.size.1 >> 10, on.len() as f64 * 0.95);
        // Name, which stacks, in which rounds.
        let ways = [("both", SWITCH | PROFILE, 0), ("switches", SWITCH, 0), ("profile", PROFILE, 0), ("outside", 0, 1), ("outside+", 0, 1), ("both, held", SWITCH | PROFILE, 2)];
        println!("both = stacks at switches and profile; outside+ = outside, but no name if a thread of the program ended the wait;\nboth, held = recorded while also looked at from outside");
        println!("\nright / not sure / wrong of {rounds}\n{:58}{}", "", ways.map(|w| format!("{:>11}", w.0)).concat());
        let mut notes = String::new();
        let mut total = [[0; 3]; 6];
        let (mut short, mut f) = (0, 0);
        unsafe { QueryPerformanceFrequency(&mut f) };
        let hz = f as f64;
        for (case, (name, right)) in CASES.iter().enumerate() {
            print!("{name:58}");
            for (w, (_, way, how)) in ways.iter().enumerate() {
                let mut n = [0; 3];
                if case >= DLL_CASES && *how != 0 {
                    continue;
                }
                for r in done.iter().filter(|r| r.case == case && r.how == *how) {
                    let mut sum = HashMap::new();
                    let all = if *way == 0 {
                        r.seen.iter().filter_map(|s| m.inner(s)).for_each(|k| *sum.entry(k).or_default() += 1.0);
                        r.seen.len().max(1) as f64
                    } else {
                        blame(&t, &mut m, pid, tid, r.from, r.to, *way, 2, &mut sum);
                        (r.to - r.from) as f64
                    };
                    let v = verdict(&sum, all).filter(|_| w != 4 || last_waker(&t, tid, r.from, r.to).1 != Some(pid));
                    if (r.to - r.from) as f64 / hz < 0.5 {
                        short += (w == 0) as u32;
                        continue;
                    }
                    let i = match &v {
                        None => 1,
                        Some(k) if k == right => 0,
                        Some(_) => 2,
                    };
                    n[i] += 1;
                    if (w == 0 || w == 3 || w == 5) && (i != 0 && n[i] == 1 || n == [1, 0, 0]) {
                        let shares: Vec<String> = sum.iter().map(|s| format!("{} {:.0}%", if s.0.is_empty() { "itself" } else { s.0 }, s.1 / all * 100.0)).collect();
                        let some = t.stacks.iter().filter(|s| s.0 .1 == tid && s.0 .0 >= r.from && s.0 .0 <= r.to + 100_000).max_by_key(|s| s.1.len()).map(|s| s.1.clone());
                        let some = if *how == 1 { r.seen.first().cloned() } else { some };
                        let by = if i == 2 { format!("last woken by {:?}, the program is {pid} | ", last_waker(&t, tid, r.from, r.to)) } else { String::new() };
                        notes += &format!("{name} [{}] {}: {} | {by}{}\n", ways[w].0, ["right", "not sure", "WRONG"][i], shares.join(", "), some.map_or(String::new(), |s| m.show(&s)));
                    }
                }
                (0..3).for_each(|i| total[w][i] += n[i]);
                print!("{:>11}", format!("{}/{}/{}", n[0], n[1], n[2]));
            }
            println!();
        }
        println!("{:58}{}", "all", total.map(|n| format!("{:>11}", format!("{}/{}/{}", n[0], n[1], n[2]))).concat());
        println!("rounds that did not freeze: {short}");
        // A whole stack ends where every thread begins.
        let mut whole = [0; 4];
        for s in t.stacks.iter().filter(|s| s.0 .1 == tid).map(|s| s.1) {
            let user: Vec<u64> = s.iter().copied().filter(|a| *a < 1 << 47).collect();
            let begin = user.last().is_some_and(|a| m.file(*a).to_lowercase().ends_with("ntdll.dll"));
            whole[if user.is_empty() { 1 } else if !begin { 2 } else { 0 }] += 1;
            whole[3] = whole[3].max(s.len());
        }
        println!("\nstacks of the window's thread: {} whole, {} without the program's part, {} cut off, longest {} frames", whole[0], whole[1], whole[2], whole[3]);
        println!("\nthe call in which the window's thread was, by share of the freeze; files it could not open");
        m.by_call = true;
        for (case, (name, _)) in CASES.iter().enumerate() {
            let (mut sum, mut all, mut refused) = (HashMap::new(), 0.0, HashMap::new());
            for r in done.iter().filter(|r| r.case == case && r.how == 0) {
                blame(&t, &mut m, pid, tid, r.from, r.to, SWITCH | PROFILE, 0, &mut sum);
                all += (r.to - r.from) as f64;
                t.refused.iter().filter(|f| f.1 == tid && f.0 >= r.from && f.0 <= r.to).for_each(|f| *refused.entry(format!("{:x} {}", f.2, f.3.rsplit('\\').next().unwrap_or(""))).or_insert(0) += 1);
            }
            let mut sum: Vec<_> = sum.into_iter().collect();
            sum.sort_by(|a, b| b.1.total_cmp(&a.1));
            let calls: Vec<String> = sum.iter().take(3).map(|s| format!("{:.0}% {}", s.1 / all * 100.0, s.0)).collect();
            println!("{name:58} {} {}", calls.join("; "), if refused.is_empty() { String::new() } else { format!("| refused {refused:?}") });
        }
        println!("\n{notes}\nfiles asked for: {} pages in {:.2} ms", m.pages.len(), m.asked.as_secs_f64() * 1e3);
        for (path, kind) in &m.kinds {
            println!("  {:12} {path}", if kind.is_empty() { "itself" } else { kind });
        }
        let _ = child.kill();
    }
    // ---- what it costs

    /// Pairs of threads that wake each other as fast as they can: the worst case for stacks at
    /// switches. And threads that only compute: the worst case for the profile.
    fn cost() {
        println!("privilege for the profile: {}", privilege("SeSystemProfilePrivilege"));
        static GO: AtomicBool = AtomicBool::new(true);
        static TRIPS: AtomicU64 = AtomicU64::new(0);
        static LOOPS: AtomicU64 = AtomicU64::new(0);
        let cpus = std::thread::available_parallelism().map_or(4, |n| n.get());
        let file = std::env::current_dir().unwrap().join("cost.etl").display().to_string();
        let session = Session::start(&file);
        for talk in [true, false] {
            GO.store(true, Relaxed);
            let threads: Vec<_> = (0..cpus)
                .flat_map(|_| {
                    let (a, b) = unsafe { (CreateEventW(0, 0, 0, std::ptr::null()), CreateEventW(0, 0, 0, std::ptr::null())) };
                    let run = move |mine, other, first: bool| {
                        while GO.load(Relaxed) {
                            if talk {
                                unsafe {
                                    if first {
                                        SetEvent(other);
                                        WaitForSingleObject(mine, 100);
                                        TRIPS.fetch_add(1, Relaxed);
                                    } else {
                                        WaitForSingleObject(mine, 100);
                                        SetEvent(other);
                                    }
                                }
                            } else if first {
                                let mut x = 1u64;
                                (0..10_000).for_each(|_| x = std::hint::black_box(x.wrapping_mul(0x9e37_79b9_7f4a_7c15).rotate_left(7)));
                                LOOPS.fetch_add(1, Relaxed);
                            } else {
                                unsafe { Sleep(50) };
                            }
                        }
                    };
                    [std::thread::spawn(move || run(a, b, true)), std::thread::spawn(move || run(b, a, false))]
                })
                .collect();
            println!("{}", if talk { "threads that wake each other (two switches per round):" } else { "threads that only compute:" });
            let ways = [("nothing more", 0), ("stacks at switches", SWITCH), ("stacks at wake-ups", READY), ("profile", PROFILE), ("switches and profile", SWITCH | PROFILE), ("files", FILES)];
            let mut n = [[0u64; 2]; 6];
            for _ in 0..5 {
                for (i, w) in ways.iter().enumerate() {
                    session.set(w.1);
                    let (kb, _) = session.size();
                    let (a, t) = (if talk { &TRIPS } else { &LOOPS }, Instant::now());
                    let from = a.load(Relaxed);
                    std::thread::sleep(Duration::from_millis(400));
                    let per_s = (a.load(Relaxed) - from) as f64 / t.elapsed().as_secs_f64();
                    n[i][0] += per_s as u64 / 5;
                    n[i][1] += ((session.size().0 - kb) as f64 / t.elapsed().as_secs_f64()) as u64 / 5;
                }
            }
            session.set(0);
            for (i, w) in ways.iter().enumerate() {
                let per = (cpus as f64 * 1e6 / n[i][0].max(1) as f64 - cpus as f64 * 1e6 / n[0][0].max(1) as f64) / 2.0;
                let more = if talk { format!(", {per:.2} us more per switch") } else { String::new() };
                println!("  {:22} {:>9} rounds/s ({:+.1}%){more}, {} KB/s written", w.0, n[i][0], (n[i][0] as f64 / n[0][0].max(1) as f64 - 1.0) * 100.0, n[i][1]);
            }
            GO.store(false, Relaxed);
            threads.into_iter().for_each(|t| drop(t.join()));
        }
        println!("events lost: {}", session.size().1);
        // An ordinary computer: how many switches a second when nothing special goes on?
        let mut hz = 0;
        unsafe { QueryPerformanceFrequency(&mut hz) };
        let from = now() as u64;
        std::thread::sleep(Duration::from_secs(3));
        let to = now() as u64;
        stop();
        let mut n = 0;
        let _ = lagcam_etl::raw(&std::fs::read(&file).unwrap_or_default(), |e| n += (e.hook == 0x0524 && e.ts >= from && e.ts <= to) as u64);
        println!("this computer at rest: {:.0} switches/s", n as f64 / ((to - from) as f64 / hz as f64));
        let _ = std::fs::remove_file(&file);
    }
}
