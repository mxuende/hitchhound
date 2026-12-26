//! Who is who right now. The ring has long overwritten Windows' own start-up list, so we ask when we need it.
use crate::logic::file_name;
use crate::sys::{last_error, open_process, privilege, process_path, why, Handle};
use lagcam_core::model::Process;
use lagcam_etl::{Driver, Known};
use std::ffi::c_void;
use std::mem::{size_of, zeroed};
use windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE;
use windows_sys::Win32::System::Diagnostics::ToolHelp::*;
use windows_sys::Win32::System::Threading::PROCESS_QUERY_LIMITED_INFORMATION;

#[link(name = "ntdll")]
extern "system" {
    fn NtQuerySystemInformation(class: i32, buffer: *mut c_void, size: u32, needed: *mut u32) -> i32;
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

pub fn known() -> Known {
    let mut k = Known { drivers: drivers(), ..Known::default() };
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS | TH32CS_SNAPTHREAD, 0);
        if snap == INVALID_HANDLE_VALUE {
            note!("CreateToolhelp32Snapshot failed: {}", why(last_error()));
            return k;
        }
        let snap = Handle(snap);
        let mut p: PROCESSENTRY32W = zeroed();
        p.dwSize = size_of::<PROCESSENTRY32W>() as u32;
        let mut more = Process32FirstW(snap.0, &mut p);
        while more != 0 {
            let n = p.szExeFile.iter().position(|c| *c == 0).unwrap_or(p.szExeFile.len());
            let name = if p.th32ProcessID == 0 { "Idle".into() } else { String::from_utf16_lossy(&p.szExeFile[..n]) };
            let path = open_process(p.th32ProcessID, PROCESS_QUERY_LIMITED_INFORMATION).and_then(|h| process_path(&h));
            k.processes.push((p.th32ProcessID, Process { name, path, parent: p.th32ParentProcessID }));
            more = Process32NextW(snap.0, &mut p);
        }
        let mut t: THREADENTRY32 = zeroed();
        t.dwSize = size_of::<THREADENTRY32>() as u32;
        let mut more = Thread32First(snap.0, &mut t);
        while more != 0 {
            k.threads.push((t.th32ThreadID, t.th32OwnerProcessID));
            more = Thread32Next(snap.0, &mut t);
        }
    }
    k
}

/// How often the threads of a process were put on a processor so far (living threads only).
/// SystemProcessInformation: process id at 80, thread count at 4, threads of 80 bytes from 256, their switch count at 64.
pub fn switches(pid: u32) -> Option<u64> {
    let b = system_info(5);
    let mut i = 0;
    loop {
        if u64_at(&b, i + 80) == pid as u64 {
            let threads = u32_at(&b, i + 4) as usize;
            return Some((0..threads).map(|t| u32_at(&b, i + 256 + 80 * t + 64) as u64).sum());
        }
        match u32_at(&b, i) {
            0 => return None,
            n => i += n as usize,
        }
    }
}

