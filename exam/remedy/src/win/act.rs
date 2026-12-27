//! What a program could do to a culprit with one click, and undo with one click.
//! Everything here lasts only until the culprit ends: Windows forgets it with the process.
use super::sys::*;
use std::ffi::c_void;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::System::ProcessStatus::*;
use windows_sys::Win32::System::Threading::*;

#[link(name = "ntdll")]
extern "system" {
    fn NtSetInformationProcess(h: HANDLE, class: u32, p: *const c_void, n: u32) -> i32;
    fn NtQueryInformationProcess(h: HANDLE, class: u32, p: *mut c_void, n: u32, got: *mut u32) -> i32;
    fn NtSetSystemInformation(class: u32, p: *const c_void, n: u32) -> i32;
}
const IO_PRIORITY: u32 = 33;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Do {
    /// Priority class, as in Task Manager > Details > Set priority.
    Class(u32),
    /// EcoQoS: the processor may run this at low speed or on its small cores.
    Eco,
    /// 0 = very low, 1 = low, 2 = normal. Task Manager's efficiency mode does not touch this.
    Io(u32),
    /// 1 = very low ... 5 = normal: whose memory Windows takes back first.
    Memory(u32),
    /// Takes the memory out of the culprit's hands once; it gets back what it really uses.
    Trim,
    /// Only the first half of the processors.
    Half,
}
pub const EFFICIENCY: &[Do] = &[Do::Class(IDLE_PRIORITY_CLASS), Do::Eco];

#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct State {
    pub class: u32,
    pub eco: (u32, u32),
    pub io: u32,
    pub memory: u32,
    pub cores: usize,
}
pub struct Was {
    pid: u32,
    born: u64,
    state: State,
}

fn born(h: HANDLE) -> u64 {
    let mut t = [FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 }; 4];
    let [a, b, c, d] = &mut t;
    unsafe { GetProcessTimes(h, a, b, c, d) };
    u64::from(t[0].dwHighDateTime) << 32 | u64::from(t[0].dwLowDateTime)
}
fn info<T: Default>(h: HANDLE, class: PROCESS_INFORMATION_CLASS) -> T {
    let mut v = T::default();
    unsafe { GetProcessInformation(h, class, (&raw mut v).cast(), size_of::<T>() as u32) };
    v
}
fn eco(control: u32, state: u32) -> PROCESS_POWER_THROTTLING_STATE {
    PROCESS_POWER_THROTTLING_STATE { Version: PROCESS_POWER_THROTTLING_CURRENT_VERSION, ControlMask: control, StateMask: state }
}
pub fn state(h: HANDLE) -> State {
    unsafe {
        let mut e = eco(0, 0);
        GetProcessInformation(h, ProcessPowerThrottling, (&raw mut e).cast(), size_of_val(&e) as u32);
        let (mut io, mut got, mut mine, mut all) = (9u32, 0, 0, 0);
        NtQueryInformationProcess(h, IO_PRIORITY, (&raw mut io).cast(), 4, &mut got);
        GetProcessAffinityMask(h, &mut mine, &mut all);
        let m: MEMORY_PRIORITY_INFORMATION = info(h, ProcessMemoryPriority);
        State { class: GetPriorityClass(h), eco: (e.ControlMask, e.StateMask), io, memory: m.MemoryPriority, cores: mine }
    }
}
/// What went wrong, in Windows' own numbers; empty = everything worked.
fn set(h: HANDLE, d: Do, old: State) -> Option<String> {
    let win = |what: &str, ok: i32| (ok == 0).then(|| format!("{what}: error {}", unsafe { GetLastError() }));
    unsafe {
        match d {
            Do::Class(c) => win("priority", SetPriorityClass(h, c)),
            Do::Eco => {
                let e = eco(PROCESS_POWER_THROTTLING_EXECUTION_SPEED, PROCESS_POWER_THROTTLING_EXECUTION_SPEED);
                win("eco", SetProcessInformation(h, ProcessPowerThrottling, (&raw const e).cast(), size_of_val(&e) as u32))
            }
            Do::Io(p) => {
                let r = NtSetInformationProcess(h, IO_PRIORITY, (&raw const p).cast(), 4);
                (r < 0).then(|| format!("disk priority: {r:#x}"))
            }
            Do::Memory(p) => {
                let m = MEMORY_PRIORITY_INFORMATION { MemoryPriority: p };
                win("memory priority", SetProcessInformation(h, ProcessMemoryPriority, (&raw const m).cast(), size_of_val(&m) as u32))
            }
            Do::Trim => win("trim", K32EmptyWorkingSet(h)),
            Do::Half => win("cores", SetProcessAffinityMask(h, old.cores & ((1 << old.cores.count_ones().div_ceil(2)) - 1))),
        }
    }
}
pub fn open(pid: u32, rights: u32) -> Result<Handle, u32> {
    unsafe { Handle::new(OpenProcess(rights, 0, pid)).ok_or_else(|| GetLastError()) }
}
pub const CHANGE: u32 = PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SET_INFORMATION | PROCESS_SET_QUOTA;

/// Applies `what` to every process with one of these names. Returns what is needed to undo it, and every refusal.
pub fn apply(names: &[&str], what: &[Do]) -> (Vec<Was>, String) {
    let (mut undo, mut bad) = (vec![], vec![]);
    for pid in named(names) {
        match open(pid, CHANGE) {
            Err(e) => bad.push(format!("open: error {e}")),
            Ok(h) => {
                let old = state(h.0);
                undo.push(Was { pid, born: born(h.0), state: old });
                bad.extend(what.iter().filter_map(|d| set(h.0, *d, old)));
            }
        }
    }
    bad.sort();
    bad.dedup();
    (undo, bad.join(", "))
}
/// Puts everything back that is still the same process. Returns how many are not as they were.
pub fn undo(was: &[Was]) -> usize {
    let mut left = 0;
    for w in was {
        let Ok(h) = open(w.pid, CHANGE) else { continue };
        if born(h.0) != w.born {
            continue;
        }
        let s = w.state;
        unsafe {
            SetPriorityClass(h.0, s.class);
            let e = eco(s.eco.0, s.eco.1);
            SetProcessInformation(h.0, ProcessPowerThrottling, (&raw const e).cast(), size_of_val(&e) as u32);
            NtSetInformationProcess(h.0, IO_PRIORITY, (&raw const s.io).cast(), 4);
            let m = MEMORY_PRIORITY_INFORMATION { MemoryPriority: s.memory };
            SetProcessInformation(h.0, ProcessMemoryPriority, (&raw const m).cast(), size_of_val(&m) as u32);
            SetProcessAffinityMask(h.0, s.cores);
        }
        left += usize::from(state(h.0) != s);
    }
    left
}

/// GitHub starts everything with low disk and memory priority and below normal; whatever we start inherits that.
/// At home a program starts with normal values, so take those first.
pub fn like_home() -> String {
    let h = unsafe { GetCurrentProcess() };
    let was = state(h);
    let bad: Vec<String> = [Do::Class(NORMAL_PRIORITY_CLASS), Do::Io(2), Do::Memory(5)].into_iter().filter_map(|d| set(h, d, was)).collect();
    format!("started with {was:?}, now {:?} {}", state(h), bad.join(", "))
}

/// What "memory cleaner" programs do: take the memory from everybody and throw away what Windows kept ready.
pub fn cleaner() -> String {
    let mut n = 0;
    let me = std::process::id();
    let mut pids = [0u32; 4096];
    let mut got = 0;
    unsafe { K32EnumProcesses(pids.as_mut_ptr(), size_of_val(&pids) as u32, &mut got) };
    for pid in pids.iter().take(got as usize / 4).filter(|p| **p != me) {
        if let Ok(h) = open(*pid, CHANGE) {
            n += unsafe { K32EmptyWorkingSet(h.0) };
        }
    }
    let purge = 4u32; // MemoryPurgeStandbyList of SystemMemoryListInformation
    let r = unsafe { NtSetSystemInformation(80, (&raw const purge).cast(), 4) };
    format!("{n} programs emptied, purge {r:#x}")
}

/// Processor time in ms and bytes read and written so far, by process.
pub fn use_of(names: &[&str]) -> Vec<(u32, f64, f64)> {
    let look = |pid| {
        let h = open(pid, PROCESS_QUERY_LIMITED_INFORMATION).ok()?;
        let mut t = [FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 }; 4];
        let [a, b, c, d] = &mut t;
        let mut io = IO_COUNTERS::default();
        unsafe {
            GetProcessTimes(h.0, a, b, c, d);
            GetProcessIoCounters(h.0, &mut io);
        }
        let v = |f: FILETIME| (u64::from(f.dwHighDateTime) << 32 | u64::from(f.dwLowDateTime)) as f64 / 10_000.0;
        Some((pid, v(t[2]) + v(t[3]), (io.ReadTransferCount + io.WriteTransferCount) as f64))
    };
    named(names).into_iter().filter_map(look).collect()
}
