//! Starting, watching and stopping other programs, and the recording sessions they open.

use super::sys::*;
use std::io::{BufRead, Write};
use std::mem::{size_of, zeroed};
use std::os::windows::io::AsRawHandle;
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::ptr::{null, null_mut};
use std::sync::mpsc::{channel, Receiver};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::System::Console::*;
use windows_sys::Win32::System::Diagnostics::Etw::*;
use windows_sys::Win32::System::JobObjects::*;
use windows_sys::Win32::System::Threading::*;

/// A box around programs: counts what they use, and nothing in it outlives it.
pub struct Job(Handle);

#[derive(Clone, Copy, Default)]
pub struct Usage {
    pub cpu_ms: f64,
    pub peak_memory_mb: f64,
    pub written_mb: f64,
}

impl Job {
    pub fn new() -> Result<Job, String> {
        let h = Handle::new(unsafe { CreateJobObjectW(null(), null()) }, "CreateJobObject")?;
        unsafe {
            let mut l: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = zeroed();
            l.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            let size = size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32;
            if SetInformationJobObject(h.0, JobObjectExtendedLimitInformation, (&raw const l).cast(), size) == 0 {
                return Err(last_error("SetInformationJobObject"));
            }
        }
        Ok(Job(h))
    }

    fn take(&self, c: &Child) -> Result<(), String> {
        let ok = unsafe { AssignProcessToJobObject(self.0 .0, c.as_raw_handle()) };
        (ok != 0).then_some(()).ok_or_else(|| last_error("AssignProcessToJobObject"))
    }

    pub fn usage(&self) -> Usage {
        unsafe {
            let mut a: JOBOBJECT_BASIC_AND_IO_ACCOUNTING_INFORMATION = zeroed();
            let mut l: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = zeroed();
            let (sa, sl) = (size_of_val(&a) as u32, size_of_val(&l) as u32);
            QueryInformationJobObject(self.0 .0, JobObjectBasicAndIoAccountingInformation, (&raw mut a).cast(), sa, null_mut());
            QueryInformationJobObject(self.0 .0, JobObjectExtendedLimitInformation, (&raw mut l).cast(), sl, null_mut());
            Usage {
                cpu_ms: (a.BasicInfo.TotalUserTime + a.BasicInfo.TotalKernelTime) as f64 / 10_000.0,
                peak_memory_mb: l.PeakJobMemoryUsed as f64 / 1_048_576.0,
                written_mb: a.IoInfo.WriteTransferCount as f64 / 1_048_576.0,
            }
        }
    }
}

/// A started program whose input we write and whose output lines we get.
pub struct Program {
    child: Child,
    input: Option<ChildStdin>,
    pub lines: Receiver<String>,
}

impl Program {
    /// Everything it prints is also kept in `log`, if given.
    pub fn start(job: &Job, exe: &Path, args: &[String], cwd: &Path, log: Option<&Path>) -> Result<Program, String> {
        let mut child = Command::new(exe)
            .args(args)
            .current_dir(cwd)
            .creation_flags(CREATE_NEW_PROCESS_GROUP)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| format!("{} did not start: {e}", exe.display()))?;
        if let Err(e) = job.take(&child) {
            let _ = child.kill();
            return Err(e);
        }
        let (tx, lines) = channel();
        let file = log.and_then(|p| std::fs::File::create(p).ok()).map(std::sync::Mutex::new).map(std::sync::Arc::new);
        let streams: [Option<Box<dyn std::io::Read + Send>>; 2] =
            [child.stdout.take().map(|s| Box::new(s) as _), child.stderr.take().map(|s| Box::new(s) as _)];
        for s in streams.into_iter().flatten() {
            let (tx, file) = (tx.clone(), file.clone());
            std::thread::spawn(move || {
                for l in std::io::BufReader::new(s).split(b'\n').map_while(Result::ok) {
                    let l = String::from_utf8_lossy(&l).trim_end().to_string();
                    if let Some(f) = &file {
                        let _ = writeln!(f.lock().unwrap(), "{l}");
                    }
                    let _ = tx.send(l);
                }
            });
        }
        let input = child.stdin.take();
        Ok(Program { child, input, lines })
    }

    pub fn pid(&self) -> u32 {
        self.child.id()
    }

    pub fn tell(&mut self, line: &str) {
        if let Some(i) = &mut self.input {
            let _ = i.write_all(format!("{line}\n").as_bytes()).and_then(|()| i.flush());
        }
    }

    /// Waits for a line that contains `word`; what came before it is returned with it.
    pub fn wait_for(&mut self, word: &str, seconds: f64) -> Result<Vec<String>, String> {
        let until = qpc() + ticks(seconds * 1000.0);
        let mut seen = Vec::new();
        loop {
            let left = ms(until - qpc());
            if left <= 0.0 {
                return Err(format!("did not say '{word}' within {seconds} s; it said: {}", seen.join(" | ")));
            }
            match self.lines.recv_timeout(std::time::Duration::from_secs_f64(left / 1000.0)) {
                Ok(l) => {
                    let done = l.contains(word);
                    seen.push(l);
                    if done {
                        return Ok(seen);
                    }
                }
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
                Err(_) => return Err(format!("ended early; it said: {}", seen.join(" | "))),
            }
        }
    }

    pub fn ended(&mut self) -> Option<i32> {
        self.child.try_wait().ok().flatten().map(|s| s.code().unwrap_or(-1))
    }

    /// Asks it to stop, as Ctrl+Break in its window would; forces it after `seconds`.
    /// Says how it ended: its exit code, or None if it had to be forced.
    pub fn stop(&mut self, seconds: f64) -> Option<i32> {
        unsafe { GenerateConsoleCtrlEvent(CTRL_BREAK_EVENT, self.pid()) };
        self.finish(seconds)
    }

    pub fn finish(&mut self, seconds: f64) -> Option<i32> {
        let until = qpc() + ticks(seconds * 1000.0);
        while qpc() < until {
            if let Some(c) = self.ended() {
                return Some(c);
            }
            sleep_ms(50);
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
        None
    }

    /// Closes its input, which ends a program of the cast.
    pub fn dismiss(&mut self) {
        self.input = None;
    }
}

/// Ctrl+Break only reaches programs that share a console with us. Our own output stays where it was.
pub fn need_console() {
    unsafe {
        let mut n = 0;
        if GetConsoleProcessList(&mut n, 1) == 0 {
            let kinds = [STD_INPUT_HANDLE, STD_OUTPUT_HANDLE, STD_ERROR_HANDLE];
            let before = kinds.map(|k| GetStdHandle(k));
            AllocConsole();
            kinds.iter().zip(before).for_each(|(k, h)| drop(SetStdHandle(*k, h)));
        }
    }
}

/// Programs started by GitHub's runner get less of the processor, the disk and the memory than
/// programs somebody starts at home, and hand that on to everything they start. Gives this program
/// the usual values, before the cast and the contestants are started. Says what it was and is:
/// processor class (0x20 = normal), disk priority (2 = normal), memory priority (5 = normal).
pub fn like_at_home() -> Result<String, String> {
    #[link(name = "ntdll")]
    extern "system" {
        fn NtSetInformationProcess(process: HANDLE, class: i32, data: *const core::ffi::c_void, size: u32) -> i32;
        fn NtQueryInformationProcess(process: HANDLE, class: i32, data: *mut core::ffi::c_void, size: u32, got: *mut u32) -> i32;
    }
    const DISK: i32 = 33;
    unsafe {
        let me = GetCurrentProcess();
        let now = || {
            let (mut disk, mut memory) = (u32::MAX, MEMORY_PRIORITY_INFORMATION { MemoryPriority: u32::MAX });
            NtQueryInformationProcess(me, DISK, (&raw mut disk).cast(), 4, null_mut());
            GetProcessInformation(me, ProcessMemoryPriority, (&raw mut memory).cast(), 4);
            (GetPriorityClass(me), disk, memory.MemoryPriority)
        };
        let before = now();
        SetPriorityClass(me, NORMAL_PRIORITY_CLASS);
        let (disk, memory) = (2u32, 5u32);
        NtSetInformationProcess(me, DISK, (&raw const disk).cast(), 4);
        SetProcessInformation(me, ProcessMemoryPriority, (&raw const memory).cast(), 4);
        let after = now();
        let text = format!("processor {:#x}, disk {}, memory {}; now {:#x}, {}, {}", before.0, before.1, before.2, after.0, after.1, after.2);
        // Wine does not know the last two.
        let unknown = after.1 == u32::MAX && after.2 == u32::MAX;
        if after.0 == NORMAL_PRIORITY_CLASS && (unknown || (after.1, after.2) == (2, 5)) {
            Ok(text)
        } else {
            Err(format!("the usual priorities could not be set: {text}"))
        }
    }
}

/// Is this process allowed to start kernel recordings?
pub fn elevated() -> bool {
    use windows_sys::Win32::Security::*;
    unsafe {
        let mut t: HANDLE = null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut t) == 0 {
            return false;
        }
        let t = Handle(t);
        let mut e: TOKEN_ELEVATION = zeroed();
        let mut n = 0;
        GetTokenInformation(t.0, TokenElevation, (&raw mut e).cast(), size_of::<TOKEN_ELEVATION>() as u32, &mut n) != 0
            && e.TokenIsElevated != 0
    }
}

/// EVENT_TRACE_PROPERTIES with room for two names behind it.
#[repr(C)]
pub struct Properties {
    pub p: EVENT_TRACE_PROPERTIES,
    pub names: [u16; 2048],
}

impl Properties {
    pub fn new() -> Box<Properties> {
        let mut b: Box<Properties> = Box::new(unsafe { zeroed() });
        b.p.Wnode.BufferSize = size_of::<Properties>() as u32;
        b.p.LoggerNameOffset = size_of::<EVENT_TRACE_PROPERTIES>() as u32;
        b.p.LogFileNameOffset = b.p.LoggerNameOffset + 2048;
        b
    }
}

/// Recording sessions that exist now: name and buffer memory in MB.
pub fn sessions() -> Vec<(String, f64)> {
    let mut all: Vec<Box<Properties>> = (0..64).map(|_| Properties::new()).collect();
    let mut pointers: Vec<*mut EVENT_TRACE_PROPERTIES> = all.iter_mut().map(|b| (&raw mut **b).cast()).collect();
    let mut n = 0;
    if unsafe { QueryAllTracesW(pointers.as_mut_ptr(), 64, &mut n) } != 0 {
        return Vec::new();
    }
    let name = |b: &Properties| {
        let end = b.names.iter().position(|c| *c == 0).unwrap_or(0);
        String::from_utf16_lossy(&b.names[..end])
    };
    let mb = |b: &Properties| f64::from(b.p.NumberOfBuffers) * f64::from(b.p.BufferSize) / 1024.0;
    all.iter().take(n as usize).map(|b| (name(b), mb(b))).collect()
}

pub fn stop_session(name: &str) {
    let mut p = Properties::new();
    unsafe { ControlTraceW(CONTROLTRACE_HANDLE { Value: 0 }, wide(name).as_ptr(), (&raw mut *p).cast(), EVENT_TRACE_CONTROL_STOP) };
}
