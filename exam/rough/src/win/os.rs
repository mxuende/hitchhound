//! Small wrappers around Windows calls.
use std::ffi::c_void;
use std::mem::{size_of, zeroed};
use std::ptr::{null, null_mut};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Security::*;
use windows_sys::Win32::Storage::FileSystem::*;
use windows_sys::Win32::System::Diagnostics::Etw::*;
use windows_sys::Win32::System::Diagnostics::ToolHelp::*;
use windows_sys::Win32::System::Performance::*;
use windows_sys::Win32::System::ProcessStatus::*;
use windows_sys::Win32::System::Threading::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}
pub fn text(w: &[u16]) -> String {
    String::from_utf16_lossy(&w[..w.iter().position(|c| *c == 0).unwrap_or(w.len())])
}
pub fn qpc() -> u64 {
    let mut n = 0;
    unsafe { QueryPerformanceCounter(&mut n) };
    n as u64
}
pub fn freq() -> u64 {
    let mut n = 0;
    unsafe { QueryPerformanceFrequency(&mut n) };
    n as u64
}
pub fn ms(ticks: u64) -> u64 {
    (ticks as u128 * 1000 / freq() as u128) as u64
}
pub fn sleep(ms: u64) {
    std::thread::sleep(std::time::Duration::from_millis(ms));
}
pub fn error() -> u32 {
    unsafe { GetLastError() }
}

pub struct Handle(pub HANDLE);
unsafe impl Send for Handle {}
unsafe impl Sync for Handle {}
impl Drop for Handle {
    fn drop(&mut self) {
        unsafe { CloseHandle(self.0) };
    }
}

#[derive(Clone, Debug)]
pub struct Proc {
    pub pid: u32,
    pub parent: u32,
    pub name: String,
}

pub fn processes() -> Vec<Proc> {
    let mut out = vec![];
    unsafe {
        let snap = Handle(CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0));
        let mut p: PROCESSENTRY32W = zeroed();
        p.dwSize = size_of::<PROCESSENTRY32W>() as u32;
        let mut more = Process32FirstW(snap.0, &mut p);
        while more != 0 {
            out.push(Proc { pid: p.th32ProcessID, parent: p.th32ParentProcessID, name: text(&p.szExeFile) });
            more = Process32NextW(snap.0, &mut p);
        }
    }
    out
}

/// Every thread number of every process.
pub fn threads() -> Vec<(u32, u32)> {
    let mut out = vec![];
    unsafe {
        let snap = Handle(CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0));
        let mut t: THREADENTRY32 = zeroed();
        t.dwSize = size_of::<THREADENTRY32>() as u32;
        let mut more = Thread32First(snap.0, &mut t);
        while more != 0 {
            out.push((t.th32ThreadID, t.th32OwnerProcessID));
            more = Thread32Next(snap.0, &mut t);
        }
    }
    out
}

pub fn kill(pid: u32) -> bool {
    unsafe {
        let h = OpenProcess(PROCESS_TERMINATE | PROCESS_SYNCHRONIZE, 0, pid);
        if h.is_null() {
            return false;
        }
        let h = Handle(h);
        let ok = TerminateProcess(h.0, 0xDEAD) != 0;
        WaitForSingleObject(h.0, 5000);
        ok
    }
}

/// What a process uses at this moment.
#[derive(Clone, Copy, Debug, Default)]
pub struct Use {
    pub private_kb: u64,
    pub working_kb: u64,
    pub handles: u32,
    pub gdi: u32,
    pub user: u32,
    pub threads: u32,
    pub cpu_ms: u64,
}

pub fn usage(pid: u32) -> Option<Use> {
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_INFORMATION | PROCESS_VM_READ, 0, pid);
        if h.is_null() {
            return None;
        }
        let h = Handle(h);
        let mut m: PROCESS_MEMORY_COUNTERS_EX = zeroed();
        K32GetProcessMemoryInfo(h.0, &mut m as *mut _ as *mut PROCESS_MEMORY_COUNTERS, size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32);
        let mut handles = 0;
        GetProcessHandleCount(h.0, &mut handles);
        let (mut a, mut b, mut k, mut u): (FILETIME, FILETIME, FILETIME, FILETIME) = zeroed();
        GetProcessTimes(h.0, &mut a, &mut b, &mut k, &mut u);
        let t = |f: FILETIME| ((f.dwHighDateTime as u64) << 32 | f.dwLowDateTime as u64) / 10_000;
        Some(Use {
            private_kb: m.PrivateUsage as u64 / 1024,
            working_kb: m.WorkingSetSize as u64 / 1024,
            handles,
            gdi: GetGuiResources(h.0, 0),
            user: GetGuiResources(h.0, 1),
            threads: threads().iter().filter(|t| t.1 == pid).count() as u32,
            cpu_ms: t(k) + t(u),
        })
    }
}

#[repr(C)]
struct Props {
    p: EVENT_TRACE_PROPERTIES,
    name: [u16; 256],
    file: [u16; 1024],
}

fn props() -> Props {
    unsafe {
        let mut x: Props = zeroed();
        x.p.Wnode.BufferSize = size_of::<Props>() as u32;
        x.p.Wnode.Flags = WNODE_FLAG_TRACED_GUID;
        x.p.Wnode.ClientContext = 1;
        x.p.LoggerNameOffset = size_of::<EVENT_TRACE_PROPERTIES>() as u32;
        x.p.LogFileNameOffset = (size_of::<EVENT_TRACE_PROPERTIES>() + 512) as u32;
        x
    }
}

#[derive(Clone, Debug)]
pub struct Sess {
    pub name: String,
    pub lost: u32,
    pub kb: u32,
    /// The thread of Windows that writes it; a new one after every start.
    pub writer: u64,
}

/// Every recording that runs on this computer.
pub fn sessions() -> Vec<Sess> {
    let mut all: Vec<Props> = (0..64).map(|_| props()).collect();
    let mut p: Vec<*mut EVENT_TRACE_PROPERTIES> = all.iter_mut().map(|x| &mut x.p as *mut _).collect();
    let mut n = 0;
    let rc = unsafe { QueryAllTracesW(p.as_mut_ptr(), 64, &mut n) };
    if rc != 0 && rc != 234 {
        println!("  QueryAllTracesW returned {rc}");
    }
    all.iter().take(n as usize).map(|x| Sess { name: text(&x.name), lost: x.p.EventsLost, kb: x.p.NumberOfBuffers * x.p.BufferSize, writer: x.p.LoggerThreadId as u64 }).collect()
}

pub fn stop_session(name: &str) -> u32 {
    let mut x = props();
    unsafe { ControlTraceW(CONTROLTRACE_HANDLE { Value: 0 }, wide(name).as_ptr(), &mut x.p, EVENT_TRACE_CONTROL_STOP) }
}

/// Writes what a ring holds into a file, as the program does it; the recording goes on.
pub fn save_session(name: &str, file: &str) -> u32 {
    let mut x = props();
    let to = wide(file);
    unsafe {
        let at = (&mut x as *mut Props as *mut u8).add(x.p.LogFileNameOffset as usize) as *mut u16;
        std::ptr::copy_nonoverlapping(to.as_ptr(), at, to.len().min(250));
        ControlTraceW(CONTROLTRACE_HANDLE { Value: 0 }, wide(name).as_ptr(), &mut x.p, EVENT_TRACE_CONTROL_FLUSH)
    }
}

/// Starts a recording of ours that takes a place. `kernel` = one of the eight that may record the whole system.
pub fn start_session(name: &str, kernel: bool) -> u32 {
    let mut x = props();
    x.p.LogFileMode = EVENT_TRACE_BUFFERING_MODE | if kernel { EVENT_TRACE_SYSTEM_LOGGER_MODE } else { 0 };
    x.p.LogFileNameOffset = 0;
    x.p.BufferSize = 4;
    x.p.MinimumBuffers = 4;
    x.p.MaximumBuffers = 8;
    if kernel {
        x.p.EnableFlags = EVENT_TRACE_FLAG_PROCESS;
    }
    let mut h = CONTROLTRACE_HANDLE { Value: 0 };
    unsafe { StartTraceW(&mut h, wide(name).as_ptr(), &mut x.p) }
}

pub fn windows_folder() -> String {
    std::env::var("SystemRoot").unwrap_or("C:\\Windows".into())
}
pub fn temp_folder() -> String {
    format!("{}\\Temp", windows_folder())
}

/// Files and folders the program has left in Windows' temporary folder, with their size.
pub fn leftovers() -> Vec<(String, u64)> {
    ours_in(&temp_folder())
}

/// The same in the roots of the other drives, with the whole path. When C: is full a recording may go there.
pub fn elsewhere() -> Vec<(String, u64)> {
    ["D:", "E:", "F:"].iter().flat_map(|d| ours_in(&format!("{d}\\")).into_iter().map(move |(f, n)| (format!("{d}\\{f}"), n))).collect()
}

fn ours_in(folder: &str) -> Vec<(String, u64)> {
    let mut out = vec![];
    for d in std::fs::read_dir(folder).into_iter().flatten().flatten() {
        let name = d.file_name().to_string_lossy().into_owned();
        if name.to_lowercase().starts_with("lagcam-") || name.to_lowercase().starts_with("hitchhound-") {
            out.push((name.clone(), 0));
            for f in std::fs::read_dir(d.path()).into_iter().flatten().flatten() {
                out.push((format!("{name}\\{}", f.file_name().to_string_lossy()), f.metadata().map_or(0, |m| m.len())));
            }
        }
    }
    out
}

/// Free bytes on the drive of `path`.
pub fn free(path: &str) -> u64 {
    let mut n = 0;
    unsafe { GetDiskFreeSpaceExW(wide(path).as_ptr(), &mut n, null_mut(), null_mut()) };
    n
}

/// Takes all but `keep` bytes of the drive C:. The free space moves a little by itself, so it tries a few times.
pub fn fill(path: &str, keep: u64) -> Result<(), String> {
    let mut last = Err(String::new());
    for i in 0..8u64 {
        last = ballast(path, free("C:\\").saturating_sub(keep + (i << 17)));
        if last.is_ok() {
            break;
        }
    }
    last
}

/// A file that takes `bytes` on the disk without writing them.
pub fn ballast(path: &str, bytes: u64) -> Result<(), String> {
    unsafe {
        let h = CreateFileW(wide(path).as_ptr(), GENERIC_WRITE, 0, null(), CREATE_ALWAYS, 0, null_mut());
        if h == INVALID_HANDLE_VALUE {
            return Err(format!("cannot create {path}: {}", error()));
        }
        let h = Handle(h);
        let size = FILE_ALLOCATION_INFO { AllocationSize: bytes as i64 };
        if SetFileInformationByHandle(h.0, FileAllocationInfo, &size as *const _ as *const c_void, size_of::<FILE_ALLOCATION_INFO>() as u32) == 0 {
            return Err(format!("cannot reserve {bytes} bytes: {}", error()));
        }
        // Space behind the end of a file is given back when it is closed, so the end has to move too.
        let end = FILE_END_OF_FILE_INFO { EndOfFile: bytes as i64 };
        if SetFileInformationByHandle(h.0, FileEndOfFileInfo, &end as *const _ as *const c_void, size_of::<FILE_END_OF_FILE_INFO>() as u32) == 0 {
            return Err(format!("cannot take {bytes} bytes: {}", error()));
        }
    }
    Ok(())
}

pub fn elevated() -> bool {
    unsafe {
        let (mut sid, mut size) = ([0u8; 68], 68);
        CreateWellKnownSid(WinBuiltinAdministratorsSid, null_mut(), sid.as_mut_ptr() as *mut c_void, &mut size);
        let mut yes = 0;
        CheckTokenMembership(null_mut(), sid.as_mut_ptr() as *mut c_void, &mut yes);
        yes != 0
    }
}

/// Some shells switch on every right an administrator can have, and their children inherit that. Off again: people
/// start programs from the desktop.
pub fn no_privileges() {
    unsafe {
        let mut t = null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_ADJUST_PRIVILEGES | TOKEN_QUERY, &mut t) != 0 {
            let t = Handle(t);
            AdjustTokenPrivileges(t.0, 1, null(), 0, null_mut(), null_mut());
        }
    }
    // these three are on from the start
    for p in ["SeChangeNotifyPrivilege", "SeImpersonatePrivilege", "SeCreateGlobalPrivilege"] {
        privilege(p);
    }
}

pub fn privilege(name: &str) -> bool {
    unsafe {
        let mut t = null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_ADJUST_PRIVILEGES | TOKEN_QUERY, &mut t) == 0 {
            return false;
        }
        let t = Handle(t);
        let mut p: TOKEN_PRIVILEGES = zeroed();
        p.PrivilegeCount = 1;
        p.Privileges[0].Attributes = SE_PRIVILEGE_ENABLED;
        LookupPrivilegeValueW(null(), wide(name).as_ptr(), &mut p.Privileges[0].Luid);
        AdjustTokenPrivileges(t.0, 0, &p, 0, null_mut(), null_mut()) != 0 && error() == 0
    }
}

/// Runs a command line as an ordinary user would: without administrator rights. Output goes to `out`.
/// Gives the exit code, None = still running after `limit` ms (then it was ended).
pub fn run_limited(line: &str, out: &str, limit: u32) -> Result<Option<u32>, String> {
    unsafe {
        let mut t = null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_ALL_ACCESS, &mut t) == 0 {
            return Err(format!("OpenProcessToken: {}", error()));
        }
        let t = Handle(t);
        let mut low = null_mut();
        // the same way Windows makes the everyday half of an administrator: LUA_TOKEN
        if CreateRestrictedToken(t.0, LUA_TOKEN, 0, null(), 0, null(), 0, null(), &mut low) == 0 {
            return Err(format!("CreateRestrictedToken: {}", error()));
        }
        let low = Handle(low);
        let (mut sid, mut size) = ([0u8; 68], 68);
        CreateWellKnownSid(WinMediumLabelSid, null_mut(), sid.as_mut_ptr() as *mut c_void, &mut size);
        let label = TOKEN_MANDATORY_LABEL { Label: SID_AND_ATTRIBUTES { Sid: sid.as_mut_ptr() as *mut c_void, Attributes: 0x20 } };
        SetTokenInformation(low.0, TokenIntegrityLevel, &label as *const _ as *const c_void, size_of::<TOKEN_MANDATORY_LABEL>() as u32 + size);
        let share = SECURITY_ATTRIBUTES { nLength: size_of::<SECURITY_ATTRIBUTES>() as u32, lpSecurityDescriptor: null_mut(), bInheritHandle: 1 };
        let f = CreateFileW(wide(out).as_ptr(), GENERIC_WRITE, FILE_SHARE_READ, &share, CREATE_ALWAYS, 0, null_mut());
        if f == INVALID_HANDLE_VALUE {
            return Err(format!("{out}: {}", error()));
        }
        let f = Handle(f);
        let mut s: STARTUPINFOW = zeroed();
        s.cb = size_of::<STARTUPINFOW>() as u32;
        s.dwFlags = STARTF_USESTDHANDLES;
        s.hStdOutput = f.0;
        s.hStdError = f.0;
        let mut p: PROCESS_INFORMATION = zeroed();
        let mut l = wide(line);
        if CreateProcessAsUserW(low.0, null(), l.as_mut_ptr(), null(), null(), 1, CREATE_NO_WINDOW, null(), null(), &s, &mut p) == 0 {
            return Err(format!("CreateProcessAsUserW: {}", error()));
        }
        let (h, _t) = (Handle(p.hProcess), Handle(p.hThread));
        if WaitForSingleObject(h.0, limit) != 0 {
            TerminateProcess(h.0, 0xDEAD);
            return Ok(None);
        }
        let mut code = 0;
        GetExitCodeProcess(h.0, &mut code);
        Ok(Some(code))
    }
}

/// The hidden window of the running program with this process number.
pub fn hub_window(pid: u32) -> HWND {
    unsafe extern "system" fn each(w: HWND, l: LPARAM) -> i32 {
        let x = &mut *(l as *mut (u32, HWND));
        let mut pid = 0;
        GetWindowThreadProcessId(w, &mut pid);
        let mut c = [0u16; 64];
        GetClassNameW(w, c.as_mut_ptr(), 64);
        if pid == x.0 && text(&c).ends_with("Hub") {
            x.1 = w;
            return 0;
        }
        1
    }
    let mut x: (u32, HWND) = (pid, null_mut());
    unsafe { EnumWindows(Some(each), &mut x as *mut _ as LPARAM) };
    x.1
}

pub fn send(w: HWND, m: u32, a: usize, b: isize, limit: u32) -> bool {
    let mut r = 0;
    unsafe { SendMessageTimeoutW(w, m, a, b, SMTO_NORMAL, limit, &mut r) != 0 }
}

pub fn urgent() {
    unsafe {
        SetPriorityClass(GetCurrentProcess(), HIGH_PRIORITY_CLASS);
        SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_TIME_CRITICAL);
    }
}

pub fn processors() -> usize {
    std::thread::available_parallelism().map_or(4, |n| n.get())
}

fn describe(w: HWND) -> String {
    let (mut c, mut t, mut pid) = ([0u16; 80], [0u16; 80], 0);
    let mut r = RECT { left: 0, top: 0, right: 0, bottom: 0 };
    unsafe {
        GetClassNameW(w, c.as_mut_ptr(), 80);
        GetWindowTextW(w, t.as_mut_ptr(), 80);
        GetWindowThreadProcessId(w, &mut pid);
        GetWindowRect(w, &mut r);
    }
    let who = processes().into_iter().find(|p| p.pid == pid).map_or(String::new(), |p| p.name);
    format!("{who} [{}] \"{}\" {}x{}", text(&c), text(&t), r.right - r.left, r.bottom - r.top)
}

/// The process whose window is in front; 0 = nobody.
pub fn in_front() -> u32 {
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(GetForegroundWindow(), &mut pid) };
    pid
}

pub fn window_in_front() -> String {
    let f = unsafe { GetForegroundWindow() };
    if f.is_null() { "nobody".into() } else { describe(f) }
}

/// Which window is in front, and what else can be seen, topmost first. For a test that does not get to the front.
pub fn screen() {
    unsafe extern "system" fn each(w: HWND, l: LPARAM) -> i32 {
        let all = &mut *(l as *mut Vec<HWND>);
        if IsWindowVisible(w) != 0 {
            all.push(w);
        }
        (all.len() < 12) as i32
    }
    let mut all: Vec<HWND> = vec![];
    unsafe { EnumWindows(Some(each), &mut all as *mut _ as LPARAM) };
    println!("  in front: {}", window_in_front());
    all.into_iter().for_each(|w| println!("    seen: {}", describe(w)));
}

#[link(name = "ntdll")]
extern "system" {
    fn NtQueryInformationProcess(h: HANDLE, class: i32, out: *mut c_void, size: u32, needed: *mut u32) -> i32;
    fn NtSuspendProcess(h: HANDLE) -> i32;
    fn NtResumeProcess(h: HANDLE) -> i32;
}

/// How a process was started; empty when Windows does not tell.
pub fn command_line(pid: u32) -> String {
    let mut b = [0u64; 1024]; // a UNICODE_STRING, the text behind it
    unsafe {
        let h = Handle(OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid));
        if h.0.is_null() || NtQueryInformationProcess(h.0, 60, b.as_mut_ptr() as *mut c_void, size_of_val(&b) as u32, null_mut()) < 0 {
            return String::new();
        }
        let n = (b[0] as u16 / 2) as usize;
        String::from_utf16_lossy(std::slice::from_raw_parts(b.as_ptr().add(2) as *const u16, n.min(4000)))
    }
}

/// Everything stands still in this process, or goes on.
pub fn hold(pid: u32, still: bool) -> bool {
    unsafe {
        let h = Handle(OpenProcess(PROCESS_SUSPEND_RESUME, 0, pid));
        !h.0.is_null() && (if still { NtSuspendProcess(h.0) } else { NtResumeProcess(h.0) }) >= 0
    }
}

/// Is the icon beside the clock there? Every program of ours has exactly one, number 1 of its hidden window.
pub fn icon(pid: u32) -> bool {
    use windows_sys::Win32::UI::Shell::{Shell_NotifyIconGetRect, Shell_NotifyIconW, NIM_MODIFY, NOTIFYICONDATAW, NOTIFYICONIDENTIFIER};
    unsafe {
        let mut id: NOTIFYICONIDENTIFIER = zeroed();
        id.cbSize = size_of::<NOTIFYICONIDENTIFIER>() as u32;
        id.hWnd = hub_window(pid);
        id.uID = 1;
        let mut r = zeroed();
        // Windows 11 does not say where hidden icons are, but it refuses a change of an icon that is not there.
        let mut same: NOTIFYICONDATAW = zeroed();
        same.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
        same.hWnd = id.hWnd;
        same.uID = 1;
        !id.hWnd.is_null() && (Shell_NotifyIconGetRect(&id, &mut r) >= 0 || Shell_NotifyIconW(NIM_MODIFY, &same) != 0)
    }
}

pub fn taskbar() -> bool {
    !unsafe { FindWindowW(wide("Shell_TrayWnd").as_ptr(), null()) }.is_null()
}

/// Width, height and scale (96 = 100%) of the first screen.
pub fn screen_size() -> (i32, i32, u32) {
    use windows_sys::Win32::Graphics::Gdi::{MonitorFromPoint, MONITOR_DEFAULTTOPRIMARY};
    let (mut x, mut y) = (0, 0);
    unsafe {
        windows_sys::Win32::UI::HiDpi::GetDpiForMonitor(MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY), 0, &mut x, &mut y);
        (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN), x)
    }
}

/// Another size of the picture; true when Windows did it.
pub fn resize_screen(w: u32, h: u32) -> bool {
    use windows_sys::Win32::Graphics::Gdi::*;
    unsafe {
        let mut m: DEVMODEW = zeroed();
        m.dmSize = size_of::<DEVMODEW>() as u16;
        m.dmFields = DM_PELSWIDTH | DM_PELSHEIGHT;
        m.dmPelsWidth = w;
        m.dmPelsHeight = h;
        ChangeDisplaySettingsW(&m, 0) == DISP_CHANGE_SUCCESSFUL
    }
}

/// So many steps larger than Windows recommends, as with the slider in the settings.
pub fn scale_screen(steps: i32) -> bool {
    unsafe { SystemParametersInfoW(0x9f, steps as u32, null_mut(), 1) != 0 }
}

/// Is our log-on session at a screen (0), or has its user been switched away (4)?
pub fn session_state() -> i32 {
    use windows_sys::Win32::System::RemoteDesktop::*;
    unsafe {
        let (mut b, mut n) = (null_mut(), 0);
        if WTSQuerySessionInformationW(null_mut(), WTS_CURRENT_SESSION, WTSConnectState, &mut b, &mut n) == 0 {
            return -1;
        }
        let v = *(b as *const i32);
        WTSFreeMemory(b as *mut c_void);
        v
    }
}

/// What "switch user" does to the session of the one who leaves.
pub fn leave_screen() -> String {
    use windows_sys::Win32::System::RemoteDesktop::*;
    if unsafe { WTSDisconnectSession(null_mut(), WTS_CURRENT_SESSION, 0) } != 0 { "done".into() } else { format!("refused: {}", error()) }
}

/// Sends a message to every window of a process; how many took it.
pub fn tell_all(pid: u32, m: u32, a: usize) -> u32 {
    unsafe extern "system" fn each(w: HWND, l: LPARAM) -> i32 {
        let x = &mut *(l as *mut (u32, Vec<HWND>));
        let mut pid = 0;
        GetWindowThreadProcessId(w, &mut pid);
        if pid == x.0 {
            x.1.push(w);
        }
        1
    }
    let mut x: (u32, Vec<HWND>) = (pid, vec![]);
    unsafe { EnumWindows(Some(each), &mut x as *mut _ as LPARAM) };
    x.1.into_iter().filter(|w| send(*w, m, a, 0, 2000)).count() as u32
}

/// Chooses an entry in the menu of our icon by keyboard, as a user would.
pub fn menu(pid: u32, entry: usize) {
    let w = hub_window(pid);
    unsafe {
        PostMessageW(w, WM_APP + 3, 0, WM_RBUTTONUP as isize);
        std::thread::sleep(std::time::Duration::from_millis(900));
        for k in std::iter::repeat_n(0x28, entry).chain([0x0D]) {
            PostMessageW(w, WM_KEYDOWN, k, 0); // down, down ..., enter
            std::thread::sleep(std::time::Duration::from_millis(80));
        }
    }
}

/// A network drive as Windows sets it up, to a server that does not exist. Whoever looks at it waits until Windows gives up.
pub fn dead_drive(letter: &str, on: bool) -> bool {
    let to = wide("\\Device\\Mup\\192.0.2.1\\files");
    unsafe { DefineDosDeviceW(if on { DDD_RAW_TARGET_PATH } else { DDD_REMOVE_DEFINITION | DDD_RAW_TARGET_PATH | DDD_EXACT_MATCH_ON_REMOVE }, wide(letter).as_ptr(), to.as_ptr()) != 0 }
}

/// Reads a whole file from the disk itself, not from memory.
pub fn read_uncached(path: &str) {
    use std::io::Read;
    use std::os::windows::fs::OpenOptionsExt;
    let buffer = &mut vec![0u8; (1 << 20) + 4096][..];
    let from = buffer.as_ptr().align_offset(4096);
    if let Ok(mut f) = std::fs::OpenOptions::new().read(true).custom_flags(FILE_FLAG_NO_BUFFERING | FILE_FLAG_SEQUENTIAL_SCAN).open(path) {
        while f.read(&mut buffer[from..from + (1 << 20)]).is_ok_and(|n| n > 0) {}
    }
}

/// Can this computer show icons at all? Adds one of our own: added, found by its place, found by a change.
pub fn own_icon() -> (bool, bool, bool) {
    use windows_sys::Win32::UI::Shell::{Shell_NotifyIconGetRect, Shell_NotifyIconW, NIF_ICON, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY, NOTIFYICONDATAW, NOTIFYICONIDENTIFIER};
    unsafe {
        let w = CreateWindowExW(0, wide("STATIC").as_ptr(), wide("icon").as_ptr(), WS_OVERLAPPED, 0, 0, 1, 1, null_mut(), null_mut(), null_mut(), null());
        let mut n: NOTIFYICONDATAW = zeroed();
        n.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
        n.hWnd = w;
        n.uID = 1;
        n.uFlags = NIF_ICON | NIF_TIP;
        n.hIcon = LoadIconW(null_mut(), IDI_APPLICATION);
        n.szTip[0] = 'x' as u16;
        let added = Shell_NotifyIconW(NIM_ADD, &n) != 0;
        sleep(500);
        let mut id: NOTIFYICONIDENTIFIER = zeroed();
        id.cbSize = size_of::<NOTIFYICONIDENTIFIER>() as u32;
        id.hWnd = w;
        id.uID = 1;
        let mut r = zeroed();
        let place = Shell_NotifyIconGetRect(&id, &mut r) >= 0;
        n.uFlags = 0;
        let change = Shell_NotifyIconW(NIM_MODIFY, &n) != 0;
        Shell_NotifyIconW(NIM_DELETE, &n);
        DestroyWindow(w);
        (added, place, change)
    }
}

/// Has this computer a battery, and is it in use?
pub fn power() -> String {
    use windows_sys::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
    unsafe {
        let mut p: SYSTEM_POWER_STATUS = zeroed();
        GetSystemPowerStatus(&mut p);
        format!("battery: {}, plugged in: {}, battery saver: {}", if p.BatteryFlag & 128 != 0 { "none" } else { "yes" }, p.ACLineStatus, p.SystemStatusFlag)
    }
}

/// The screens and connectors Windows knows; a star = in use.
pub fn screens() -> String {
    use windows_sys::Win32::Graphics::Gdi::{EnumDisplayDevicesW, DISPLAY_DEVICEW, DISPLAY_DEVICE_ATTACHED_TO_DESKTOP};
    let mut out = vec![];
    unsafe {
        for i in 0..16 {
            let mut d: DISPLAY_DEVICEW = zeroed();
            d.cb = size_of::<DISPLAY_DEVICEW>() as u32;
            if EnumDisplayDevicesW(null(), i, &mut d, 0) == 0 {
                break;
            }
            out.push(format!("{}{} ({})", if d.StateFlags & DISPLAY_DEVICE_ATTACHED_TO_DESKTOP != 0 { "*" } else { "" }, text(&d.DeviceName), text(&d.DeviceString)));
        }
    }
    out.join(", ")
}
