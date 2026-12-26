//! From a saved recording to verdicts. Needs no Windows, so a recording from any machine can be examined anywhere.
use crate::logic::{known_read, option, read_stalls, verdict_json, Asked};
use lagcam_core::model::{Kind, Off, Stall, Verdict, Why};
use lagcam_etl::{read_with, Known, Recording};

pub struct Answer {
    pub verdict: Verdict,
    /// The recording covers the whole freeze and nothing was lost.
    pub complete: bool,
}

pub fn open(file: &[u8], known: &Known, lost: u64) -> Result<Recording, String> {
    let mut r = read_with(file, known).map_err(|e| e.to_string())?;
    r.trace.lost = r.trace.lost.max(lost);
    Ok(r)
}

pub fn answer(r: &Recording, a: &Asked) -> Answer {
    let stall = Stall { victim: a.tid, from: r.ns(a.from), to: r.ns(a.to) };
    let covered = a.from >= r.qpc_zero && r.trace.events.last().is_some_and(|e| e.t >= stall.to);
    Answer { verdict: lagcam_core::explain(&r.trace, &stall), complete: covered && r.trace.lost == 0 }
}

/// What is in a recording, for `check` and for people.
pub fn summary(r: &Recording) -> String {
    let (mut switches, mut wakes, mut io, mut faults, mut drivers, mut waits) = (0u64, 0u64, 0u64, 0u64, 0u64, 0u64);
    for e in &r.trace.events {
        match e.kind {
            Kind::Switch { off, .. } => {
                switches += 1;
                waits += matches!(off, Off::Wait(w) if w != Why::Unknown) as u64;
            }
            Kind::Wake { .. } => wakes += 1,
            Kind::IoStart { .. } => io += 1,
            Kind::HardFault { .. } => faults += 1,
            Kind::Driver { .. } => drivers += 1,
            Kind::IoDone { .. } => {}
        }
    }
    let span = r.trace.events.first().zip(r.trace.events.last()).map_or(0, |(a, b)| b.t - a.t);
    format!(
        "\"seconds\":{:.2},\"switches\":{switches},\"waits\":{waits},\"wakes\":{wakes},\"disk\":{io},\"hard_faults\":{faults},\"driver_routines\":{drivers},\"processes\":{},\"threads\":{},\"cpus\":{},\"lost\":{},\"skipped_bytes\":{}",
        span as f64 / 1e9,
        r.trace.processes.len(),
        r.trace.threads.len(),
        r.trace.cpus,
        r.trace.lost,
        r.skipped_bytes
    )
}

/// `explain x.etl [--stalls s.json] [--names x.etl.names]`: JSON lines, or a summary when no stalls are given.
pub fn command(args: &[String]) -> Result<Vec<String>, String> {
    let file = args.first().filter(|a| !a.starts_with("--")).ok_or("which recording? lagcam explain x.etl --stalls stalls.json")?;
    let bytes = std::fs::read(file).map_err(|e| format!("{file}: {e}"))?;
    let names = option(args, "--names").map_or(format!("{file}.names"), str::to_string);
    let known = std::fs::read_to_string(names).map(|t| known_read(&t)).unwrap_or_default();
    let r = open(&bytes, &known, 0)?;
    drop(bytes);
    let Some(s) = option(args, "--stalls") else { return Ok(vec![format!("{{{}}}", summary(&r))]) };
    let stalls = read_stalls(&std::fs::read_to_string(s).map_err(|e| format!("{s}: {e}"))?)?;
    Ok(stalls
        .iter()
        .enumerate()
        .map(|(i, a)| {
            let x = answer(&r, a);
            format!("{{\"stall\":{i},{},\"complete\":{}}}", verdict_json(&x.verdict), x.complete)
        })
        .collect())
}
