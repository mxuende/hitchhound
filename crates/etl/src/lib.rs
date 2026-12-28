//! Reader for Windows .etl recordings (Event Tracing for Windows). See docs/ETL.md.
//!
//! `read` gives the `Trace` for the engine, `read_with` also takes what the caller knows
//! about programs and drivers, `summary` counts what is in a file.
#![forbid(unsafe_code)]
mod file;
mod kernel;
mod refused;
mod stacks;
mod summary;
mod whose;
mod xpress;

pub use kernel::{Info, DEV_UNKNOWN};
pub use refused::{refusals, Held, Proof, Refusal, Watch};
pub use stacks::{Inside, Loaded};
pub use summary::{summary, Count, Summary};
pub use whose::{strangers, whose, Facts};

use lagcam_core::model::{Ns, Pid, Process, Tid, Trace};
use std::collections::HashMap;
use std::fmt;

/// Why a file could not be read at all. Damage inside an otherwise readable file is not an
/// error: the damaged part is left out and counted in `Trace::lost`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Error {
    /// No readable recording buffer in it.
    NotEtl,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::NotEtl => f.write_str("this is not a Windows .etl recording, or it is empty"),
        }
    }
}
impl std::error::Error for Error {}

/// A loaded driver (kernel module), as an address range.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Driver {
    pub base: u64,
    /// 0 = up to the next higher base.
    pub size: u64,
    pub name: String,
}

/// What the caller already knows about the machine, for recordings whose start-up list of
/// programs, threads and drivers has been overwritten. Events in the file win.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Known {
    pub processes: Vec<(Pid, Process)>,
    pub threads: Vec<(Tid, Pid)>,
    pub drivers: Vec<Driver>,
    /// When programs that still live were started, on the clock of the recording (QueryPerformanceCounter); 0 = before that
    /// clock began. It may be up to 20 ms too early: Windows notes it with a coarse clock.
    pub born: Vec<(Pid, u64)>,
    /// Files that stay open as long as the computer runs, by the key they have in recordings: those Windows swaps memory to.
    /// Without them nobody can tell whether a page was fetched because memory had been short.
    pub files: Vec<(u64, String)>,
}

#[derive(Clone, Debug, Default)]
pub struct Recording {
    pub trace: Trace,
    /// Clock ticks per second.
    pub qpc_freq: u64,
    /// The clock value that is `Ns` 0.
    pub qpc_zero: u64,
    /// Before this moment some processors may be missing: Windows had already used their part of the
    /// ring again. That is no loss, but nothing before it can be judged. 0 = whole from the start.
    pub whole_from: Ns,
    /// Bytes of the file that were damaged and left out.
    pub skipped_bytes: u64,
    /// What the file says about itself.
    pub info: Info,
    /// For threads whose number was given to a new thread: until when, and their number in the trace.
    earlier: HashMap<Tid, Vec<(Ns, Tid)>>,
    /// Programs likewise.
    earlier_processes: HashMap<Pid, Vec<(Ns, Pid)>>,
    /// Where the drivers are in memory.
    drivers: kernel::Drivers,
}

impl Recording {
    /// Clock value (QueryPerformanceCounter) to time in the trace. Values before the start give 0.
    pub fn ns(&self, qpc: u64) -> Ns {
        to_ns(qpc, self.qpc_zero, self.qpc_freq)
    }

    /// The number that thread `tid` of Windows has in the trace, if we mean the one that lived at
    /// time `t`. Windows gives the number of an ended thread to a new one; in the trace the newest
    /// keeps it and the ones before get numbers above 0x8000_0000. Programs likewise.
    pub fn thread_at(&self, tid: Tid, t: Ns) -> Tid {
        self.earlier.get(&tid).and_then(|l| l.iter().find(|l| t < l.0)).map_or(tid, |l| l.1)
    }

    /// The same for the number of a program. The trace may know nothing about an earlier one.
    pub fn process_at(&self, pid: Pid, t: Ns) -> Pid {
        self.earlier_processes.get(&pid).and_then(|l| l.iter().find(|l| t < l.0)).map_or(pid, |l| l.1)
    }
}

/// A kernel event as it is in the file, for looking at things the reader does not use.
#[derive(Clone, Copy, Debug)]
pub struct Raw<'a> {
    /// Clock value.
    pub ts: u64,
    pub cpu: u16,
    /// Group in the high byte, type in the low byte.
    pub hook: u16,
    pub data: &'a [u8],
}

/// All kernel events, oldest first.
pub fn raw(bytes: &[u8], mut f: impl FnMut(Raw<'_>)) -> Result<(), Error> {
    let mut file = file::File::open(bytes).ok_or(Error::NotEtl)?;
    file.each(|e, _| {
        if e.hook != file::NO_HOOK {
            f(Raw { ts: e.ts, cpu: e.cpu, hook: e.hook, data: e.data });
        }
    });
    Ok(())
}

/// The files Windows swaps memory to, by their key: for `Known::files`. From a recording with file names. The key stays the
/// same until the computer is switched off.
///
/// "swapfile.sys" is another one than "pagefile.sys": apps from the store are put there even if memory is not short.
pub fn swap_files(bytes: &[u8]) -> Vec<(u64, String)> {
    swap_files_in(&mut std::io::Cursor::new(bytes)).unwrap_or_default()
}

/// The same from a file, of which never more than a piece is in memory.
pub fn swap_files_in(file: &mut (impl std::io::Read + std::io::Seek)) -> std::io::Result<Vec<(u64, String)>> {
    let mut all: Vec<(u64, String)> = vec![];
    refused::pieces(file, 0, |b| learn(b, &mut all))?;
    Ok(all)
}

fn learn(bytes: &[u8], all: &mut Vec<(u64, String)>) {
    let _ = raw(bytes, |e| {
        let Some(key) = e.data.get(..8).and_then(|b| b.try_into().ok()).map(u64::from_le_bytes) else { return };
        if !matches!(e.hook, 0x0400 | 0x0420 | 0x0423 | 0x0424) {
            return;
        }
        all.retain(|f| f.0 != key);
        let name = kernel::wide_text(&e.data[8..]);
        // At the top of a disk: \Device\HarddiskVolume3\pagefile.sys. A copy in some folder is a file like any other.
        let parts: Vec<&str> = name.split('\\').collect();
        let swap = parts.len() == 4 && parts[0].is_empty() && ["pagefile.sys", "swapfile.sys"].iter().any(|s| s.eq_ignore_ascii_case(parts[3]));
        if swap && e.hook != 0x0423 {
            all.push((key, name));
        }
    });
}

/// Two years. A later time can only be damage; whoever adds up times must not overflow because of it.
const LATEST: Ns = 1 << 56;

fn to_ns(ticks: u64, zero: u64, freq: u64) -> Ns {
    let d = ticks.saturating_sub(zero);
    if freq == 10_000_000 {
        return d.saturating_mul(100).min(LATEST); // nearly every machine since 2019
    }
    let freq = freq.max(1);
    let part = (d % freq) as u128 * 1_000_000_000 / freq as u128;
    (d / freq).saturating_mul(1_000_000_000).saturating_add(part as u64).min(LATEST)
}

pub fn read(bytes: &[u8]) -> Result<Trace, Error> {
    read_with(bytes, &Known::default()).map(|r| r.trace)
}

pub fn read_with(bytes: &[u8], known: &Known) -> Result<Recording, Error> {
    let mut file = file::File::open(bytes).ok_or(Error::NotEtl)?;
    Ok(kernel::build(&mut file, known))
}
