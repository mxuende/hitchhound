//! waits <list.txt> [rounds]: waits on purpose, in ways whose cause is known, one kind after the
//! other, each in a thread of its own. Writes when each wait began and ended, so that
//! `etlinfo x.etl --rounds=list.txt` can show what the reader made of it. Windows only.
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
    use std::net::{TcpListener, TcpStream, ToSocketAddrs};
    use std::os::windows::fs::OpenOptionsExt;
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
    /// An event that resets itself; a name makes it visible to the other process.
    fn event(name: &str) -> isize {
        let wide: Vec<u16> = name.encode_utf16().chain([0]).collect();
        let h = unsafe { CreateEventW(0, 0, 0, if name.is_empty() { std::ptr::null() } else { wide.as_ptr() }) };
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

    pub fn main() {
        let args: Vec<String> = std::env::args().skip(1).collect();
        if args.first().is_some_and(|a| a == "--other-process") {
            let (ask, answer) = (event(ASK), event(ANSWER));
            set(answer);
            while wait(ask, 20_000) == 0 {
                unsafe { Sleep(5) };
                set(answer);
            }
            return;
        }
        let Some(out) = args.first() else { return eprintln!("waits <list.txt> [rounds]") };
        let mut r = Runs { rounds: args.get(1).and_then(|n| n.parse().ok()).unwrap_or(20), list: String::new() };
        let some = |_| Some(());

        r.kind("thread::sleep", some, |_| std::thread::sleep(Duration::from_millis(15)));
        r.kind("Sleep", some, |_| unsafe { Sleep(15) });
        let nobody = event("");
        r.kind("WaitForSingleObject, time limit", some, |_| {
            wait(nobody, 15);
        });
        r.kind("SleepConditionVariable, time limit", some, |_| {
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

        // Two controls: another thread of this program ends the wait.
        let (ask, answer) = (event(""), event(""));
        std::thread::spawn(move || {
            while wait(ask, 20_000) == 0 {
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
            while wait(take, 20_000) == 0 {
                let _guard = held.lock();
                set(taken);
                unsafe { Sleep(5) };
            }
        });
        r.kind("lock held by own thread", |_| {
            set(take);
            (wait(taken, 1000) == 0).then_some(())
        }, |_| drop(lock.lock()));

        let (ask, answer) = (event(ASK), event(ANSWER));
        let child = std::env::current_exe().and_then(|me| std::process::Command::new(me).arg("--other-process").spawn());
        if child.is_ok() && wait(answer, 10_000) == 0 {
            r.kind("event from another process", some, |_| {
                set(ask);
                wait(answer, 1000);
            });
        }
        drop(child.map(|mut c| c.kill()));

        let server = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = server.local_addr().unwrap();
        std::thread::spawn(move || {
            let mut c = server.accept().unwrap().0;
            while c.read_exact(&mut [0]).is_ok() {
                unsafe { Sleep(5) };
                let _ = c.write_all(&[1]);
            }
        });
        let mut c = TcpStream::connect(address).unwrap();
        let _ = c.set_nodelay(true);
        r.kind("reply from localhost", some, |_| {
            let _ = c.write_all(&[1]);
            let _ = c.read_exact(&mut [0]);
        });

        let far = "github.com:80".to_socket_addrs().ok().and_then(|mut a| a.next());
        r.kind("reply from github.com", |_| {
            let mut c = TcpStream::connect_timeout(&far?, Duration::from_millis(500)).ok()?;
            c.set_read_timeout(Some(Duration::from_secs(2))).ok()?;
            c.write_all(b"HEAD / HTTP/1.1\r\nHost: github.com\r\nConnection: close\r\n\r\n").ok()?;
            Some(c)
        }, |mut c| drop(c.read(&mut [0; 512])));

        const PART: usize = 256 << 10;
        let path = std::env::temp_dir().join("lagcam-waits.bin");
        let _ = std::fs::write(&path, vec![7u8; PART * 64]);
        // Past the cache: the memory must start at a multiple of the sector size.
        let mut memory = vec![0u8; PART + 4096];
        let start = memory.as_ptr().align_offset(4096);
        const FILE_FLAG_NO_BUFFERING: u32 = 0x2000_0000;
        if let Ok(f) = std::fs::File::options().read(true).custom_flags(FILE_FLAG_NO_BUFFERING).open(&path) {
            r.kind("disk read past the cache", |i| (&f).seek(SeekFrom::Start(i as u64 * 37 % 64 * PART as u64)).ok(), |_| {
                (&f).read_exact(&mut memory[start..start + PART]).unwrap();
            });
        }
        let _ = std::fs::remove_file(&path);
        std::fs::write(out, r.list).unwrap();
    }
}
