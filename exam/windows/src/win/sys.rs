//! Thin wrappers around the Windows functions the arena needs.

use std::ptr::{null, null_mut};
use std::sync::OnceLock;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Storage::FileSystem::*;
use windows_sys::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};
use windows_sys::Win32::System::Pipes::*;
use windows_sys::Win32::System::Threading::*;
use windows_sys::Win32::System::IO::OVERLAPPED;

pub fn qpc() -> i64 {
    let mut t = 0;
    unsafe { QueryPerformanceCounter(&mut t) };
    t
}

pub fn freq() -> i64 {
    static F: OnceLock<i64> = OnceLock::new();
    *F.get_or_init(|| {
        let mut f = 0;
        unsafe { QueryPerformanceFrequency(&mut f) };
        f.max(1)
    })
}

pub fn ms(ticks: i64) -> f64 {
    ticks as f64 * 1000.0 / freq() as f64
}

pub fn ticks(ms: f64) -> i64 {
    (ms * freq() as f64 / 1000.0) as i64
}

pub fn sleep_ms(n: u32) {
    unsafe { Sleep(n) }
}

/// Sleeps (never spins) until the clock shows `t`.
pub fn sleep_until(t: i64) {
    loop {
        let left = ms(t - qpc());
        if left <= 0.0 {
            return;
        }
        sleep_ms(left.ceil().min(1e9) as u32);
    }
}

pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

pub fn last_error(what: &str) -> String {
    format!("{what}: {}", std::io::Error::last_os_error())
}

/// Keeps the processor busy until the clock shows `t`.
/// What this program is doing right now, and until when it may take. (words, seconds, deadline)
static STEP: std::sync::Mutex<(String, f64, i64)> = std::sync::Mutex::new((String::new(), 0.0, i64::MAX));
/// The message the window is working on, for the watchdog's last words.
pub static MESSAGE: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

/// Says where we are. Whoever stays longer than `seconds` is ended, with a line that says where.
pub fn step(words: &str, seconds: f64) {
    static WATCHDOG: OnceLock<()> = OnceLock::new();
    *STEP.lock().unwrap_or_else(|e| e.into_inner()) = (words.to_string(), seconds, qpc() + ticks(seconds * 1000.0));
    WATCHDOG.get_or_init(|| {
        std::thread::spawn(|| loop {
            sleep_ms(200);
            let s = STEP.lock().unwrap_or_else(|e| e.into_inner());
            if qpc() > s.2 {
                let m = MESSAGE.load(std::sync::atomic::Ordering::Relaxed);
                println!("::error::stuck for more than {} s at: {} (last window message {m:#x})", s.1, s.0);
                std::process::exit(3);
            }
        });
    });
}

/// Nothing to watch any more.
pub fn step_done() {
    STEP.lock().unwrap_or_else(|e| e.into_inner()).2 = i64::MAX;
}

pub fn spin_until(t: i64) {
    while qpc() < t {
        rounds(2_000);
    }
}

/// A fixed amount of calculation, in units of about one undisturbed millisecond.
pub fn work(milliseconds: f64) {
    static PER_MS: OnceLock<f64> = OnceLock::new();
    let per_ms = *PER_MS.get_or_init(|| {
        let best = (0..9)
            .map(|_| {
                let t = qpc();
                rounds(200_000);
                ms(qpc() - t)
            })
            .fold(f64::MAX, f64::min);
        200_000.0 / best.max(0.001)
    });
    rounds((per_ms * milliseconds) as u64);
}

fn rounds(n: u64) {
    let mut x = 88172645463325252u64;
    for _ in 0..n {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
    }
    std::hint::black_box(x);
}

/// A handle that closes itself. Zero and INVALID_HANDLE_VALUE both mean "none".
pub struct Handle(pub HANDLE);
unsafe impl Send for Handle {}
unsafe impl Sync for Handle {}

impl Handle {
    pub fn new(h: HANDLE, what: &str) -> Result<Handle, String> {
        if h.is_null() || h == INVALID_HANDLE_VALUE {
            Err(last_error(what))
        } else {
            Ok(Handle(h))
        }
    }
}
impl Drop for Handle {
    fn drop(&mut self) {
        unsafe { CloseHandle(self.0) };
    }
}

/// A named lock (mutex) shared between programs.
pub fn mutex(name: &str) -> Result<Handle, String> {
    let n = wide(&format!("Local\\{name}"));
    Handle::new(unsafe { CreateMutexW(null(), 0, n.as_ptr()) }, "CreateMutex")
}

pub fn lock(m: &Handle) {
    unsafe { WaitForSingleObject(m.0, 10_000) };
}

pub fn unlock(m: &Handle) {
    unsafe { ReleaseMutex(m.0) };
}

pub enum Open {
    Shared,
    /// Nobody else may open the file while this handle lives.
    Alone,
    /// Past the file cache, straight to the disk.
    Direct,
}

pub fn open(path: &str, how: Open) -> Result<Handle, String> {
    let (share, flags) = match how {
        Open::Shared => (FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE, FILE_ATTRIBUTE_NORMAL),
        Open::Alone => (0, FILE_ATTRIBUTE_NORMAL),
        Open::Direct => (FILE_SHARE_READ | FILE_SHARE_WRITE, FILE_FLAG_NO_BUFFERING | FILE_FLAG_WRITE_THROUGH),
    };
    let p = wide(path);
    let h = unsafe { CreateFileW(p.as_ptr(), GENERIC_READ | GENERIC_WRITE, share, null(), OPEN_ALWAYS, flags, null_mut()) };
    Handle::new(h, path)
}

/// For somebody who only reads, wherever the file is.
pub fn open_to_read(path: &str) -> Result<Handle, String> {
    let p = wide(path);
    let share = FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE;
    let h = unsafe { CreateFileW(p.as_ptr(), GENERIC_READ, share, null(), OPEN_EXISTING, FILE_ATTRIBUTE_NORMAL, null_mut()) };
    Handle::new(h, path)
}

/// Memory at an address the disk accepts for direct reads and writes.
pub struct Block {
    ptr: *mut u8,
    len: usize,
}
unsafe impl Send for Block {}
impl Block {
    pub fn new(len: usize) -> Option<Block> {
        use windows_sys::Win32::System::Memory::*;
        let ptr = unsafe { VirtualAlloc(null(), len, MEM_COMMIT | MEM_RESERVE, PAGE_READWRITE) } as *mut u8;
        (!ptr.is_null()).then_some(Block { ptr, len })
    }
    pub fn bytes(&mut self) -> &mut [u8] {
        unsafe { std::slice::from_raw_parts_mut(self.ptr, self.len) }
    }
}
impl Drop for Block {
    fn drop(&mut self) {
        use windows_sys::Win32::System::Memory::*;
        unsafe { VirtualFree(self.ptr.cast(), 0, MEM_RELEASE) };
    }
}

/// A file seen as memory, as Windows shows every program's own code to it. Windows takes such
/// pages away first when memory is short, because it can read them again.
pub struct Mapped {
    ptr: *const u8,
    len: usize,
}
unsafe impl Send for Mapped {}
impl Mapped {
    pub fn new(f: &Handle, len: usize) -> Result<Mapped, String> {
        Mapped::with(f, len, 0)
    }
    /// As Windows maps programs and their libraries.
    pub fn program(f: &Handle, len: usize) -> Result<Mapped, String> {
        Mapped::with(f, len, windows_sys::Win32::System::Memory::SEC_IMAGE)
    }
    fn with(f: &Handle, len: usize, kind: u32) -> Result<Mapped, String> {
        use windows_sys::Win32::System::Memory::*;
        let m = Handle::new(unsafe { CreateFileMappingW(f.0, null(), PAGE_READONLY | kind, 0, 0, null()) }, "CreateFileMapping")?;
        let ptr = unsafe { MapViewOfFile(m.0, FILE_MAP_READ, 0, 0, if kind == 0 { len } else { 0 }) }.Value as *const u8;
        // The view stays until the program ends.
        (!ptr.is_null()).then_some(Mapped { ptr, len }).ok_or_else(|| last_error("MapViewOfFile"))
    }
    pub fn bytes(&self) -> &[u8] {
        unsafe { std::slice::from_raw_parts(self.ptr, self.len) }
    }
}

fn at(offset: u64) -> OVERLAPPED {
    let mut o: OVERLAPPED = unsafe { std::mem::zeroed() };
    o.Anonymous.Anonymous.Offset = offset as u32;
    o.Anonymous.Anonymous.OffsetHigh = (offset >> 32) as u32;
    o
}

pub fn read_at(f: &Handle, offset: u64, buf: &mut [u8]) -> bool {
    let (mut o, mut n) = (at(offset), 0);
    unsafe { ReadFile(f.0, buf.as_mut_ptr().cast(), buf.len() as u32, &mut n, &mut o) != 0 }
}

pub fn write_at(f: &Handle, offset: u64, buf: &[u8]) -> bool {
    let (mut o, mut n) = (at(offset), 0);
    unsafe { WriteFile(f.0, buf.as_ptr().cast(), buf.len() as u32, &mut n, &mut o) != 0 }
}

/// Locks the first kilobyte of a file; waits, inside Windows, until it is free.
pub fn lock_file(f: &Handle) -> bool {
    let mut o = at(0);
    unsafe { LockFileEx(f.0, LOCKFILE_EXCLUSIVE_LOCK, 0, 1024, 0, &mut o) != 0 }
}

pub fn unlock_file(f: &Handle) {
    let mut o = at(0);
    unsafe { UnlockFileEx(f.0, 0, 1024, 0, &mut o) };
}

/// One request: eight bytes in, eight bytes out.
fn exchange(h: &Handle, read: bool, buf: &mut [u8; 8]) -> bool {
    let mut n = 0;
    let ok = unsafe {
        if read {
            ReadFile(h.0, buf.as_mut_ptr().cast(), 8, &mut n, null_mut())
        } else {
            WriteFile(h.0, buf.as_ptr().cast(), 8, &mut n, null_mut())
        }
    };
    ok != 0 && n == 8
}

/// Answers requests on a named pipe forever, one thread per caller, `answer` called with the number
/// that was sent. Returns once the first instance waits for callers.
pub fn serve(name: &str, answer: impl Fn(u64) + Send + Sync + 'static) -> Result<(), String> {
    let path = wide(&format!(r"\\.\pipe\{name}"));
    let answer = std::sync::Arc::new(answer);
    let create = move || {
        let mode = PIPE_TYPE_BYTE | PIPE_WAIT;
        let h = unsafe {
            CreateNamedPipeW(path.as_ptr(), PIPE_ACCESS_DUPLEX, mode, PIPE_UNLIMITED_INSTANCES, 4096, 4096, 0, null())
        };
        Handle::new(h, "CreateNamedPipe")
    };
    let first = create()?;
    std::thread::spawn(move || {
        let mut next = Some(first);
        while let Some(h) = next.take() {
            let joined = unsafe { ConnectNamedPipe(h.0, null_mut()) } != 0 || unsafe { GetLastError() } == ERROR_PIPE_CONNECTED;
            if joined {
                let answer = answer.clone();
                std::thread::spawn(move || {
                    let mut b = [0u8; 8];
                    while exchange(&h, true, &mut b) {
                        answer(u64::from_le_bytes(b));
                        if !exchange(&h, false, &mut b) {
                            return;
                        }
                    }
                });
            }
            next = create().ok();
        }
    });
    Ok(())
}

/// The calling side of `serve`.
pub struct Caller(Handle);

impl Caller {
    pub fn connect(name: &str) -> Result<Caller, String> {
        let path = wide(&format!(r"\\.\pipe\{name}"));
        let until = qpc() + ticks(10_000.0);
        loop {
            let h = unsafe { CreateFileW(path.as_ptr(), GENERIC_READ | GENERIC_WRITE, 0, null(), OPEN_EXISTING, 0, null_mut()) };
            if let Ok(h) = Handle::new(h, name) {
                return Ok(Caller(h));
            }
            if qpc() > until {
                return Err(last_error("no answer from the helper's pipe"));
            }
            sleep_ms(10);
        }
    }
    /// Sends a number and waits for the answer.
    pub fn ask(&self, n: u64) -> bool {
        let mut b = n.to_le_bytes();
        exchange(&self.0, false, &mut b) && exchange(&self.0, true, &mut b)
    }
}

pub fn processors() -> u32 {
    std::thread::available_parallelism().map_or(4, |n| n.get() as u32)
}

/// Starts a program without a console, straight through Windows: Rust's `Command` lets only one
/// thread at a time start something. Waits for its end. Returns its process number.
pub fn run_program(exe: &str, argument: &str, class: PROCESS_CREATION_FLAGS, at_most_ms: u32) -> Option<u32> {
    unsafe {
        let mut line = wide(&format!("\"{exe}\" {argument}"));
        let mut s: STARTUPINFOW = std::mem::zeroed();
        s.cb = std::mem::size_of::<STARTUPINFOW>() as u32;
        let mut p: PROCESS_INFORMATION = std::mem::zeroed();
        let flags = class | DETACHED_PROCESS;
        if CreateProcessW(wide(exe).as_ptr(), line.as_mut_ptr(), null(), null(), 0, flags, null(), null(), &s, &mut p) == 0 {
            return None;
        }
        let (process, _thread) = (Handle(p.hProcess), Handle(p.hThread));
        WaitForSingleObject(process.0, at_most_ms);
        Some(p.dwProcessId)
    }
}

/// What programs may still ask for: memory and swap file together.
pub fn promised_mb() -> u64 {
    use windows_sys::Win32::System::SystemInformation::*;
    let mut m: MEMORYSTATUSEX = unsafe { std::mem::zeroed() };
    m.dwLength = std::mem::size_of::<MEMORYSTATUSEX>() as u32;
    unsafe { GlobalMemoryStatusEx(&mut m) };
    m.ullAvailPageFile >> 20
}

/// (all, free) physical memory.
pub fn memory_mb() -> (u64, u64) {
    use windows_sys::Win32::System::SystemInformation::*;
    let mut m: MEMORYSTATUSEX = unsafe { std::mem::zeroed() };
    m.dwLength = std::mem::size_of::<MEMORYSTATUSEX>() as u32;
    unsafe { GlobalMemoryStatusEx(&mut m) };
    (m.ullTotalPhys >> 20, m.ullAvailPhys >> 20)
}

pub fn process_class(c: PROCESS_CREATION_FLAGS) {
    unsafe { SetPriorityClass(GetCurrentProcess(), c) };
}

/// Windows for people, not a server: there the program in front runs longer and at a higher priority.
pub fn for_people() -> bool {
    use windows_sys::Win32::System::SystemInformation::*;
    unsafe {
        let mut v: OSVERSIONINFOEXW = std::mem::zeroed();
        v.dwOSVersionInfoSize = std::mem::size_of::<OSVERSIONINFOEXW>() as u32;
        v.wProductType = 1; // VER_NT_WORKSTATION
        VerifyVersionInfoW(&mut v, VER_PRODUCT_TYPE, VerSetConditionMask(0, VER_PRODUCT_TYPE, 1)) != 0
    }
}

/// The build number of Windows: 20348 is Server 2022, 26100 Server 2025.
pub fn build() -> u32 {
    use windows_sys::Win32::System::SystemInformation::OSVERSIONINFOW;
    #[link(name = "ntdll")]
    extern "system" {
        fn RtlGetVersion(v: *mut OSVERSIONINFOW) -> i32;
    }
    unsafe {
        let mut v: OSVERSIONINFOW = std::mem::zeroed();
        v.dwOSVersionInfoSize = std::mem::size_of::<OSVERSIONINFOW>() as u32;
        RtlGetVersion(&mut v);
        v.dwBuildNumber
    }
}
