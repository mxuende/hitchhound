//! Small wrappers around Windows calls used in several places.
use std::ffi::c_void;
use std::mem::{size_of, zeroed};
use std::ptr::{null, null_mut};
use std::sync::OnceLock;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Security::Authorization::ConvertSidToStringSidW;
use windows_sys::Win32::Security::*;
use windows_sys::Win32::System::Console::*;
use windows_sys::Win32::System::Diagnostics::Debug::CheckRemoteDebuggerPresent;
use windows_sys::Win32::System::Power::{CallNtPowerInformation, SystemExecutionState, ES_DISPLAY_REQUIRED};
use windows_sys::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};
use windows_sys::Win32::System::LibraryLoader::GetModuleFileNameW;
use windows_sys::core::GUID;
use windows_sys::Win32::Storage::FileSystem::*;
use windows_sys::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED};
use windows_sys::Win32::System::Ioctl::IOCTL_STORAGE_QUERY_PROPERTY;
use windows_sys::Win32::System::IO::DeviceIoControl;
use windows_sys::Win32::System::Memory::*;
use windows_sys::Win32::System::RemoteDesktop::ProcessIdToSessionId;
use windows_sys::Win32::System::ProcessStatus::*;
use windows_sys::Win32::System::SystemInformation::{GetSystemTimeAsFileTime, GetTickCount, GetTickCount64, GlobalMemoryStatusEx, MEMORYSTATUSEX};
use windows_sys::Win32::System::Threading::*;
use windows_sys::Win32::System::WindowsProgramming::QueryUnbiasedInterruptTime;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};

/// To the error output, if there is one. (eprintln! panics when nobody listens.)
#[macro_export]
macro_rules! note {
    ($($a:tt)*) => {{
        use std::io::Write as _;
        let _ = writeln!(std::io::stderr(), $($a)*);
    }};
}

pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

pub fn qpc() -> u64 {
    let mut n = 0;
    unsafe { QueryPerformanceCounter(&mut n) };
    n as u64
}

pub fn freq() -> u64 {
    static F: OnceLock<u64> = OnceLock::new();
    *F.get_or_init(|| {
        let mut n = 0;
        unsafe { QueryPerformanceFrequency(&mut n) };
        n as u64
    })
}

/// Milliseconds since boot, standing still while the computer sleeps.
pub fn awake_clock_ms() -> u64 {
    let mut n = 0;
    unsafe { QueryUnbiasedInterruptTime(&mut n) };
    n / 10_000
}

/// How long the computer has slept since boot: `GetTickCount64` goes on while it sleeps.
pub fn slept_ms() -> u64 {
    unsafe { GetTickCount64() }.saturating_sub(awake_clock_ms())
}

/// Milliseconds since the last mouse or keyboard input of this log-on session.
pub fn input_ago_ms() -> u64 {
    unsafe {
        let mut l = LASTINPUTINFO { cbSize: size_of::<LASTINPUTINFO>() as u32, dwTime: 0 };
        if GetLastInputInfo(&mut l) == 0 {
            return u64::MAX;
        }
        GetTickCount().wrapping_sub(l.dwTime) as u64
    }
}

/// Memory that programs could have at once, and all the computer has, in bytes.
pub fn free_memory() -> (u64, u64) {
    unsafe {
        let mut m: MEMORYSTATUSEX = zeroed();
        m.dwLength = size_of::<MEMORYSTATUSEX>() as u32;
        if GlobalMemoryStatusEx(&mut m) == 0 {
            return (0, 0);
        }
        (m.ullAvailPhys, m.ullTotalPhys)
    }
}

/// Like `input_ago_ms`, but 0 while a program keeps the screen on: a film, a call, a game played with a controller. Somebody is
/// watching then, although Windows sees no input.
pub fn nobody_for_ms() -> u64 {
    let mut state = 0u32;
    let rc = unsafe { CallNtPowerInformation(SystemExecutionState, null(), 0, &mut state as *mut u32 as *mut _, 4) };
    if rc == 0 && state & ES_DISPLAY_REQUIRED != 0 {
        0
    } else {
        input_ago_ms()
    }
}

pub fn why(code: u32) -> String {
    format!("{} ({code})", std::io::Error::from_raw_os_error(code as i32).to_string().split(" (os error").next().unwrap_or("").trim())
}

pub fn last_error() -> u32 {
    unsafe { GetLastError() }
}

/// A Windows handle that closes itself.
pub struct Handle(pub HANDLE);
unsafe impl Send for Handle {}
unsafe impl Sync for Handle {}
impl Drop for Handle {
    fn drop(&mut self) {
        unsafe { CloseHandle(self.0) };
    }
}

/// Stays set for everybody who waits or will wait.
pub fn new_signal() -> Handle {
    Handle(unsafe { CreateEventW(null(), 1, 0, null()) })
}
pub fn new_event() -> Handle {
    Handle(unsafe { CreateEventW(null(), 0, 0, null()) })
}

fn token(access: u32) -> Option<Handle> {
    unsafe {
        let mut t = null_mut();
        (OpenProcessToken(GetCurrentProcess(), access, &mut t) != 0).then_some(Handle(t))
    }
}

pub fn elevated() -> bool {
    let Some(t) = token(TOKEN_QUERY) else { return false };
    unsafe {
        let mut e: TOKEN_ELEVATION = zeroed();
        let mut n = 0;
        GetTokenInformation(t.0, TokenElevation, &mut e as *mut _ as *mut c_void, size_of::<TOKEN_ELEVATION>() as u32, &mut n) != 0 && e.TokenIsElevated != 0
    }
}

/// Has this account administrator rights, now or after Windows has asked?
pub fn may_be_admin() -> bool {
    let Some(t) = token(TOKEN_QUERY) else { return false };
    let (mut kind, mut n) = (TokenElevationTypeDefault, 0);
    unsafe { GetTokenInformation(t.0, TokenElevationType, &mut kind as *mut _ as *mut c_void, size_of_val(&kind) as u32, &mut n) };
    elevated() || kind == TokenElevationTypeLimited
}

/// Does this program run on the screen of another user? Not if it has already ended: nobody knows then.
pub fn of_another_user(pid: u32) -> bool {
    let screen = |pid| {
        let mut n = 0;
        unsafe { (ProcessIdToSessionId(pid, &mut n) != 0).then_some(n) }
    };
    screen(pid).is_some_and(|s| Some(s) != screen(std::process::id()))
}

/// "0.1.0", from the version information of a program.
pub fn file_version(file: &std::path::Path) -> Option<String> {
    let name = wide(&file.to_string_lossy());
    unsafe {
        let size = GetFileVersionInfoSizeW(name.as_ptr(), null_mut());
        let mut b = vec![0u8; size as usize];
        let (mut at, mut len) = (null_mut(), 0);
        let found = size > 0 && GetFileVersionInfoW(name.as_ptr(), 0, size, b.as_mut_ptr().cast()) != 0 && VerQueryValueW(b.as_ptr().cast(), wide("\\").as_ptr(), &mut at, &mut len) != 0;
        if !found || (len as usize) < size_of::<VS_FIXEDFILEINFO>() {
            return None;
        }
        let v = at.cast::<VS_FIXEDFILEINFO>().read_unaligned();
        Some(format!("{}.{}.{}", v.dwFileVersionMS >> 16, v.dwFileVersionMS & 0xFFFF, v.dwFileVersionLS >> 16))
    }
}

/// Is this disk ("D:\\") part of the computer? Disks on a USB cable call themselves "fixed" too, but they can be pulled out.
pub fn built_in(root: &str) -> bool {
    unsafe {
        let device = wide(&format!("\\\\.\\{}", root.trim_end_matches('\\')));
        let h = Handle(CreateFileW(device.as_ptr(), 0, FILE_SHARE_READ | FILE_SHARE_WRITE, null(), OPEN_EXISTING, 0, null_mut()));
        let question = [0u32; 3]; // STORAGE_PROPERTY_QUERY: about the device, the usual answer
        let mut b = [0u32; 256]; // STORAGE_DEVICE_DESCRIPTOR: the kind of cable at 28
        let mut n = 0;
        let ok = DeviceIoControl(h.0, IOCTL_STORAGE_QUERY_PROPERTY, question.as_ptr().cast(), 12, b.as_mut_ptr().cast(), size_of_val(&b) as u32, &mut n, null_mut());
        // SCSI, ATA, RAID, SAS, SATA, virtual machines, storage spaces, NVMe, memory chips on the board
        ok != 0 && n >= 32 && matches!(b[7], 1 | 3 | 8 | 10 | 11 | 14 | 16 | 17 | 18 | 19)
    }
}

/// A link to a program, for the Start menu. `IShellLinkW` and `IPersistFile`, called by their places in the tables.
pub fn shortcut(to: &str, file: &str) -> bool {
    type Table = *const *const [*const c_void; 21];
    const LINK: GUID = GUID::from_u128(0x00021401_0000_0000_c000_000000000046);
    const SHELL_LINK: GUID = GUID::from_u128(0x000214f9_0000_0000_c000_000000000046);
    const PERSIST_FILE: GUID = GUID::from_u128(0x0000010b_0000_0000_c000_000000000046);
    unsafe {
        CoInitializeEx(null(), COINIT_APARTMENTTHREADED as u32);
        let mut link: *mut c_void = null_mut();
        if CoCreateInstance(&LINK, null_mut(), CLSCTX_INPROC_SERVER, &SHELL_LINK, &mut link) < 0 {
            return false;
        }
        let call = |o: *mut c_void, place: usize| (**(o as Table))[place];
        let set_path: unsafe extern "system" fn(*mut c_void, *const u16) -> i32 = std::mem::transmute(call(link, 20));
        let ask: unsafe extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> i32 = std::mem::transmute(call(link, 0));
        let mut f = null_mut();
        let mut ok = set_path(link, wide(to).as_ptr()) >= 0 && ask(link, &PERSIST_FILE, &mut f) >= 0;
        if ok {
            let save: unsafe extern "system" fn(*mut c_void, *const u16, i32) -> i32 = std::mem::transmute(call(f, 6));
            ok = save(f, wide(file).as_ptr(), 1) >= 0;
            release(f);
        }
        release(link);
        ok
    }
}

unsafe fn release(o: *mut c_void) {
    let f: unsafe extern "system" fn(*mut c_void) -> u32 = std::mem::transmute((**(o as *const *const [*const c_void; 3]))[2]);
    f(o);
}

/// The number of this user, as text. Unlike his name it does not come from an environment variable, which every program can change.
pub fn user_sid() -> Option<String> {
    let t = token(TOKEN_QUERY)?;
    unsafe {
        let mut b = [0u64; 32];
        let mut n = 0;
        if GetTokenInformation(t.0, TokenUser, b.as_mut_ptr().cast(), size_of_val(&b) as u32, &mut n) == 0 {
            return None;
        }
        let mut text = null_mut();
        if ConvertSidToStringSidW((*b.as_ptr().cast::<TOKEN_USER>()).User.Sid, &mut text) == 0 {
            return None;
        }
        let len = (0..200).take_while(|i| *text.add(*i) != 0).count();
        let s = String::from_utf16_lossy(std::slice::from_raw_parts(text, len));
        LocalFree(text.cast());
        Some(s)
    }
}

/// Libraries in our process that do not come from the folder of Windows. There must be none.
pub fn strange_libraries(windows: &str) -> Vec<String> {
    unsafe {
        let mut all = [null_mut(); 256];
        let mut n = 0;
        if K32EnumProcessModules(GetCurrentProcess(), all.as_mut_ptr(), size_of_val(&all) as u32, &mut n) == 0 {
            return vec!["unknown".into()];
        }
        let path = |m: HMODULE| {
            let mut b = [0u16; 1024];
            let n = GetModuleFileNameW(m, b.as_mut_ptr(), 1024) as usize;
            String::from_utf16_lossy(&b[..n])
        };
        let home = windows.to_lowercase() + "\\";
        all[..(n as usize / size_of::<HMODULE>()).min(256)].iter().skip(1).map(|m| path(*m)).filter(|p| !p.to_lowercase().starts_with(&home)).collect()
    }
}

/// Switches on a right that administrators have but that is off by default.
pub fn privilege(name: &str) -> bool {
    let Some(t) = token(TOKEN_ADJUST_PRIVILEGES | TOKEN_QUERY) else { return false };
    unsafe {
        let mut luid: LUID = zeroed();
        if LookupPrivilegeValueW(null(), wide(name).as_ptr(), &mut luid) == 0 {
            return false;
        }
        let p = TOKEN_PRIVILEGES { PrivilegeCount: 1, Privileges: [LUID_AND_ATTRIBUTES { Luid: luid, Attributes: SE_PRIVILEGE_ENABLED }] };
        AdjustTokenPrivileges(t.0, 0, &p, 0, null_mut(), null_mut()) != 0 && GetLastError() == 0
    }
}

/// The most memory this process ever had, in MB.
pub fn peak_mb() -> f64 {
    use windows_sys::Win32::System::ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
    unsafe {
        let mut m: PROCESS_MEMORY_COUNTERS = zeroed();
        K32GetProcessMemoryInfo(GetCurrentProcess(), &mut m, size_of::<PROCESS_MEMORY_COUNTERS>() as u32);
        m.PeakPagefileUsage.max(m.PeakWorkingSetSize) as f64 / 1_048_576.0
    }
}

pub fn cpus() -> u32 {
    std::thread::available_parallelism().map_or(8, |n| n.get() as u32)
}

/// Free space on the disk where `file` lies.
pub fn free_bytes(file: &str) -> Option<u64> {
    let folder = file.rsplit_once('\\')?.0;
    let mut n = 0;
    (unsafe { windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW(wide(folder).as_ptr(), &mut n, null_mut(), null_mut()) } != 0).then_some(n)
}

pub fn open_process(pid: u32, access: u32) -> Option<Handle> {
    let h = unsafe { OpenProcess(access, 0, pid) };
    (!h.is_null()).then_some(Handle(h))
}

/// How many handles we hold.
pub fn own_handles() -> u32 {
    let mut n = 0;
    unsafe { GetProcessHandleCount(GetCurrentProcess(), &mut n) };
    n
}

/// KB of our own memory: all of it, what the heap holds, and what of that is in use.
pub fn own_memory_kb() -> [u64; 3] {
    unsafe {
        let mut c: PROCESS_MEMORY_COUNTERS_EX = zeroed();
        K32GetProcessMemoryInfo(GetCurrentProcess(), &mut c as *mut _ as *mut _, size_of_val(&c) as u32);
        let (mut held, mut used) = (0u64, 0u64);
        let heap = GetProcessHeap();
        if HeapLock(heap) != 0 {
            let mut e: PROCESS_HEAP_ENTRY = zeroed();
            for _ in 0..200_000 {
                if HeapWalk(heap, &mut e) == 0 {
                    break;
                }
                if e.wFlags & 1 != 0 {
                    held += e.Anonymous.Region.dwCommittedSize as u64; // PROCESS_HEAP_REGION
                } else if e.wFlags & 4 != 0 {
                    used += e.cbData as u64 + e.cbOverhead as u64; // PROCESS_HEAP_ENTRY_BUSY
                }
            }
            HeapUnlock(heap);
        }
        [c.PrivateUsage as u64, held, used].map(|b| b >> 10)
    }
}

/// Windows keeps freed memory for us in case we want it again soon. We do not.
pub fn give_back() {
    let how = [1u32, 0]; // HEAP_OPTIMIZE_RESOURCES_INFORMATION: version, flags
    unsafe {
        HeapSetInformation(null_mut(), HeapOptimizeResources, how.as_ptr() as *const c_void, size_of_val(&how));
        HeapCompact(GetProcessHeap(), 0);
    }
}

pub fn open_thread(tid: u32) -> Option<Handle> {
    let h = unsafe { OpenThread(THREAD_QUERY_LIMITED_INFORMATION, 0, tid) };
    (!h.is_null()).then_some(Handle(h))
}

/// How long this thread has been on a processor in its life. Windows counts in steps of about 15 ms.
pub fn thread_cpu_ms(h: &Handle) -> Option<u64> {
    unsafe {
        let mut t: [FILETIME; 4] = zeroed();
        let [a, b, kernel, user] = &mut t;
        let ms = |f: &FILETIME| (((f.dwHighDateTime as u64) << 32) | f.dwLowDateTime as u64) / 10_000;
        (GetThreadTimes(h.0, a, b, kernel, user) != 0).then(|| ms(kernel) + ms(user))
    }
}

pub fn process_path(h: &Handle) -> Option<String> {
    let mut b = [0u16; 1024];
    let mut n = b.len() as u32;
    (unsafe { QueryFullProcessImageNameW(h.0, 0, b.as_mut_ptr(), &mut n) } != 0).then(|| String::from_utf16_lossy(&b[..n as usize]))
}

fn file_time(f: FILETIME) -> u64 {
    (f.dwHighDateTime as u64) << 32 | f.dwLowDateTime as u64
}

/// Windows' file time, the clock of birthdays of processes and threads.
pub fn now_file_time() -> u64 {
    unsafe {
        let mut now = zeroed();
        GetSystemTimeAsFileTime(&mut now);
        file_time(now)
    }
}

pub fn process_age_ms(h: &Handle) -> Option<u64> {
    unsafe {
        let (mut c, mut e, mut k, mut u, mut now): (FILETIME, FILETIME, FILETIME, FILETIME, FILETIME) = zeroed();
        if GetProcessTimes(h.0, &mut c, &mut e, &mut k, &mut u) == 0 {
            return None;
        }
        GetSystemTimeAsFileTime(&mut now);
        crate::logic::age_ms(file_time(c), file_time(now))
    }
}

/// Processor time this program has used.
pub fn my_cpu_ms() -> u64 {
    open_process(unsafe { GetCurrentProcessId() }, PROCESS_QUERY_LIMITED_INFORMATION).map_or(0, |h| process_cpu(&h) / 10_000)
}

/// Processor time used so far, in 100 ns, as Windows books it.
pub fn process_cpu(h: &Handle) -> u64 {
    unsafe {
        let (mut c, mut e, mut k, mut u): (FILETIME, FILETIME, FILETIME, FILETIME) = zeroed();
        GetProcessTimes(h.0, &mut c, &mut e, &mut k, &mut u);
        file_time(k) + file_time(u)
    }
}

pub fn debugged(h: &Handle) -> bool {
    let mut b = 0;
    unsafe { CheckRemoteDebuggerPresent(h.0, &mut b) != 0 && b != 0 }
}

/// Seconds since 1970 on the user's wall clock.
pub fn local_now() -> i64 {
    use windows_sys::Win32::Storage::FileSystem::FileTimeToLocalFileTime;
    unsafe {
        let (mut now, mut local): (FILETIME, FILETIME) = zeroed();
        GetSystemTimeAsFileTime(&mut now);
        FileTimeToLocalFileTime(&now, &mut local);
        file_time(local) as i64 / 10_000_000 - 11_644_473_600
    }
}

/// Give back every page we do not need right now.
pub fn trim() {
    unsafe { K32EmptyWorkingSet(GetCurrentProcess()) };
}

/// This is a window program, so a command prompt does not connect to it by itself.
/// Redirected output stays redirected.
pub fn attach_console() {
    unsafe {
        let kinds = [STD_INPUT_HANDLE, STD_OUTPUT_HANDLE, STD_ERROR_HANDLE];
        let before = kinds.map(|k| GetStdHandle(k));
        if AttachConsole(ATTACH_PARENT_PROCESS) != 0 {
            for (k, h) in kinds.into_iter().zip(before) {
                if !h.is_null() && h != INVALID_HANDLE_VALUE {
                    SetStdHandle(k, h);
                }
            }
        }
    }
}
