//! What is in a file, counted without interpreting it: for checking the reader.
use crate::file::{File, NO_HOOK};
use crate::kernel::hook;
use crate::{Error, Info};
use std::collections::BTreeMap;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Count {
    /// "Windows Kernel", or the GUID of the provider.
    pub provider: String,
    /// Name for the kernel events this reader uses, otherwise numbers.
    pub event: String,
    /// Kernel: group << 8 | type. Others: event id or opcode.
    pub id: u16,
    pub count: u64,
    pub bytes: u64,
}

#[derive(Clone, Debug, Default)]
pub struct Summary {
    pub info: Info,
    pub buffers: u32,
    pub packed_buffers: u32,
    pub damaged: u64,
    pub skipped_bytes: u64,
    /// Events by TRACE_HEADER_TYPE.
    pub headers: BTreeMap<u8, u64>,
    pub counts: Vec<Count>,
    /// Running number, processor and first clock value of each buffer, by time.
    pub numbers: Vec<(u64, u16, u64)>,
}

fn name(h: u16) -> Option<&'static str> {
    use hook::*;
    Some(match h {
        HEADER => "EventTrace",
        DISK_READ => "DiskIO/Read",
        DISK_WRITE => "DiskIO/Write",
        DISK_READ_INIT => "DiskIO/ReadInit",
        DISK_WRITE_INIT => "DiskIO/WriteInit",
        DISK_FLUSH => "DiskIO/FlushBuffers",
        DISK_FLUSH_INIT => "DiskIO/FlushInit",
        HARD_FAULT => "Memory/HardFault",
        PROCESS_START => "Process/Start",
        PROCESS_END => "Process/Stop",
        PROCESS_DC_START => "Process/DCStart",
        PROCESS_DC_END => "Process/DCStop",
        FILE_NAME => "FileIO/Name",
        FILE_CREATE => "FileIO/FileCreate",
        FILE_DELETE => "FileIO/FileDelete",
        FILE_RUNDOWN => "FileIO/FileRundown",
        FILE_OPEN => "FileIO/Create",
        THREAD_START => "Thread/Start",
        THREAD_END => "Thread/Stop",
        THREAD_DC_START => "Thread/DCStart",
        THREAD_DC_END => "Thread/DCStop",
        CSWITCH => "Thread/CSwitch",
        READY_THREAD => "Dispatcher/ReadyThread",
        THREAD_NAME => "Thread/SetName",
        ISR | ISR_MSI => "PerfInfo/ISR",
        DPC => "PerfInfo/DPC",
        DPC_TIMER => "PerfInfo/TimerDPC",
        DPC_THREADED => "PerfInfo/ThreadedDPC",
        0x0f2e => "PerfInfo/Sample",
        0x1820 => "StackWalk/Stack",
        IMAGE_LOAD | IMAGE_LOAD_OLD => "Image/Load",
        IMAGE_UNLOAD => "Image/Unload",
        IMAGE_DC_START => "Image/DCStart",
        IMAGE_DC_END => "Image/DCStop",
        _ => return None,
    })
}

fn guid(g: &[u8; 16]) -> String {
    let d = |r: std::ops::Range<usize>| g[r].iter().rev().map(|b| format!("{b:02x}")).collect::<String>();
    let tail: String = g[10..].iter().map(|b| format!("{b:02x}")).collect();
    format!("{}-{}-{}-{:02x}{:02x}-{tail}", d(0..4), d(4..6), d(6..8), g[8], g[9])
}

pub fn summary(bytes: &[u8]) -> Result<Summary, Error> {
    let mut file = File::open(bytes).ok_or(Error::NotEtl)?;
    let mut s = Summary { buffers: file.buffers.len() as u32, packed_buffers: file.packed, ..Default::default() };
    s.numbers = file.buffers.iter().map(|b| (b.number, b.cpu, b.first)).collect();
    file.first_header(|e| s.info = Info::parse(e.data).unwrap_or_default());
    let mut counts: BTreeMap<(Option<[u8; 16]>, u16, bool), (u64, u64)> = BTreeMap::new();
    file.each(|e, _| {
        *s.headers.entry(e.header).or_default() += 1;
        let kernel = e.hook != NO_HOOK;
        let key = if kernel { (None, e.hook, true) } else { (e.provider, e.id, false) };
        let c = counts.entry(key).or_default();
        c.0 += 1;
        c.1 += e.data.len() as u64;
    });
    (s.damaged, s.skipped_bytes) = (file.damaged, file.skipped);
    s.counts = counts
        .into_iter()
        .map(|((g, id, kernel), (count, bytes))| Count {
            provider: match g {
                _ if kernel => "Windows Kernel".into(),
                Some(g) => guid(&g),
                None => "other".into(),
            },
            event: match name(id) {
                Some(n) if kernel => n.into(),
                _ if kernel => format!("group {:#04x} type {}", id >> 8, id & 255),
                _ => format!("{id}"),
            },
            id,
            count,
            bytes,
        })
        .collect();
    Ok(s)
}
