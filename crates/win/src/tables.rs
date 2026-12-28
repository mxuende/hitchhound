//! Who is who right now. The ring has long overwritten Windows' own start-up list, so we ask when we need it.
use crate::logic::{alive, born, file_name, figures, held, Note};
use crate::sys::{freq, last_error, now_file_time, open_process, privilege, process_path, qpc, why};
use lagcam_core::model::Process;
use lagcam_etl::{Driver, Known};
use std::ffi::c_void;
use windows_sys::Win32::System::ProcessStatus::{K32GetPerformanceInfo, PERFORMANCE_INFORMATION};
use windows_sys::Win32::Foundation::HANDLE;
use windows_sys::Win32::System::Threading::PROCESS_QUERY_LIMITED_INFORMATION;
use windows_sys::Win32::System::WindowsProgramming::QueryInterruptTimePrecise;

#[link(name = "ntdll")]
extern "system" {
    fn NtQuerySystemInformation(class: i32, buffer: *mut c_void, size: u32, needed: *mut u32) -> i32;
    fn NtQueryInformationProcess(process: HANDLE, class: i32, buffer: *mut c_void, size: u32, needed: *mut u32) -> i32;
}

/// The raw answer of NtQuerySystemInformation, in a buffer that is large enough.
fn system_info(class: i32) -> Vec<u8> {
    let mut b = vec![0u8; 256 * 1024];
    let mut rc = 0;
    for _ in 0..6 {
        let mut need = 0;
        rc = unsafe { NtQuerySystemInformation(class, b.as_mut_ptr() as *mut c_void, b.len() as u32, &mut need) };
        if rc >= 0 {
            b.truncate((need as usize).min(b.len()));
            return b;
        }
        b.resize((need as usize + 64 * 1024).max(b.len() * 2), 0);
    }
    note!("NtQuerySystemInformation({class}) failed: 0x{rc:08x}");
    Vec::new()
}

fn at<const N: usize>(b: &[u8], i: usize) -> [u8; N] {
    b.get(i..i + N).and_then(|s| s.try_into().ok()).unwrap_or([0; N])
}
fn u32_at(b: &[u8], i: usize) -> u32 {
    u32::from_le_bytes(at(b, i))
}
fn u64_at(b: &[u8], i: usize) -> u64 {
    u64::from_le_bytes(at(b, i))
}

/// SystemModuleInformation: a count, then entries of 296 bytes (base at 16, size at 24, path at 40).
/// Since Windows 11 24H2 the addresses are zero without the debug right.
fn drivers() -> Vec<Driver> {
    if !privilege("SeDebugPrivilege") {
        note!("AdjustTokenPrivileges(SeDebugPrivilege) failed: {}", why(last_error()));
    }
    let b = system_info(11);
    b.get(8..)
        .unwrap_or_default()
        .chunks_exact(296)
        .take(u32_at(&b, 0) as usize)
        .map(|e| {
            let path = &e[40..];
            let end = path.iter().position(|c| *c == 0).unwrap_or(path.len());
            Driver { base: u64_at(e, 16), size: u32_at(e, 24) as u64, name: file_name(&String::from_utf8_lossy(&path[..end])).to_string() }
        })
        .filter(|d| d.base != 0)
        .collect()
}

/// `until`: when the recording ended, in Windows' file time.
pub fn known(until: u64) -> Known {
    let b = system_info(5);
    let a = alive(&b, b.as_ptr() as u64, until, now_file_time());
    // When each was started, on the clock that counts since boot: nobody can set it. ProcessTelemetryIdInformation, at 24. The answer
    // also holds the command line. Whoever does not say it is left out.
    let mut room = vec![0u8; 70 * 1024];
    let mut started = Vec::new();
    let mut processes = Vec::new();
    for (pid, name, parent) in a.processes {
        let h = open_process(pid, PROCESS_QUERY_LIMITED_INFORMATION);
        if let Some(h) = &h {
            let mut n = 0;
            let rc = unsafe { NtQueryInformationProcess(h.0, 64, room.as_mut_ptr().cast(), room.len() as u32, &mut n) };
            started.extend(Some(u64_at(&room, 24)).filter(|at| rc >= 0 && n >= 32 && *at != 0).map(|at| (pid, at)));
        }
        processes.push((pid, Process { name, path: h.and_then(|h| process_path(&h)), parent }));
    }
    let mut now = 0;
    unsafe { QueryInterruptTimePrecise(&mut now) };
    let born = born(&started, now, qpc(), freq());
    Known { processes, threads: a.threads, drivers: drivers(), born, ..Known::default() }
}

/// The memory of all programs now. With names it takes a little longer; they are only needed when we look.
pub fn memory(with_names: bool, tids: &[u32]) -> (Note, Vec<(u32, String)>) {
    let b = system_info(5);
    let mut p: PERFORMANCE_INFORMATION = unsafe { std::mem::zeroed() };
    let size = std::mem::size_of::<PERFORMANCE_INFORMATION>() as u32;
    let ok = unsafe { K32GetPerformanceInfo(&mut p, size) } != 0;
    let used = if ok { p.CommitTotal as u64 * p.PageSize as u64 } else { 0 };
    let names = with_names.then(|| alive(&b, b.as_ptr() as u64, u64::MAX, 0).processes.into_iter().map(|(pid, name, _)| (pid, name)).collect());
    (Note { qpc: qpc(), used, list: held(&b), figures: figures(&b, tids) }, names.unwrap_or_default())
}

/// Where the program `pid` stands in the answer of SystemProcessInformation: process id at 80, its parent at 88, threads at 4,
/// handles at 96, private bytes at 200, then 80 bytes per thread from 256.
fn entry(b: &[u8], pid: u32) -> Option<&[u8]> {
    let mut i = 0;
    loop {
        if u64_at(b, i + 80) == pid as u64 {
            return b.get(i..);
        }
        match u32_at(b, i) {
            0 => return None,
            n => i += n as usize,
        }
    }
}

/// Pages of programs that Windows had to write out so far to make room for others (SystemPerformanceInformation, at 96).
pub fn written_out() -> u32 {
    let mut b = [0u64; 128];
    let ok = unsafe { NtQuerySystemInformation(2, b.as_mut_ptr().cast(), 1024, std::ptr::null_mut()) } >= 0;
    if ok { b[12] as u32 } else { 0 }
}

/// How short memory is: what programs could have at once and what all were promised, in MB; pages read back from the disk so far, and
/// pages of programs written out to make room. SystemPerformanceInformation: available at 44, promised at 48, read at 80, written at 96.
pub fn pressure() -> [u64; 4] {
    let b = system_info(2);
    let mb = |i| u32_at(&b, i) as u64 * 4096 >> 20;
    [mb(44), mb(48), u32_at(&b, 80) as u64, u32_at(&b, 96) as u64]
}

/// How often the threads of a process were put on a processor so far (living threads only).
pub fn switches(pid: u32) -> Option<u64> {
    let b = system_info(5);
    let e = entry(&b, pid)?;
    Some((0..u32_at(e, 4) as usize).map(|t| u32_at(e, 256 + 80 * t + 64) as u64).sum())
}

/// What the program that started us holds: threads, handles, private KB. In the log, so that a long run shows a leak.
pub fn parent() -> [u64; 3] {
    let b = system_info(5);
    let mine = entry(&b, std::process::id()).map_or(0, |e| u64_at(e, 88));
    entry(&b, mine as u32).map_or([0; 3], |e| [u32_at(e, 4) as u64, u32_at(e, 96) as u64, u64_at(e, 200) / 1024])
}
