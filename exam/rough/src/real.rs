//! The rule about holes on a real recording with a freeze whose cause we know.
use crate::holes::{self, Tally};
use crate::rng::Rng;
use lagcam_core::{explain, model::*};
use lagcam_etl::{read_with, Driver, Known};

/// The names the program puts next to a recording.
pub fn known(text: &str) -> Known {
    let mut k = Known::default();
    for l in text.lines() {
        let f: Vec<&str> = l.split('\t').collect();
        let n = |i: usize| f.get(i).and_then(|s| s.parse::<u64>().ok()).unwrap_or(0);
        match f[0] {
            "p" if f.len() > 4 => k.processes.push((n(1) as u32, Process { name: f[3].into(), path: Some(f[4].to_string()).filter(|p| !p.is_empty()), parent: n(2) as u32 })),
            "t" => k.threads.push((n(1) as u32, n(2) as u32)),
            "d" if f.len() > 3 => k.drivers.push(Driver { base: n(1), size: n(2), name: f[3].into() }),
            _ => {}
        }
    }
    k
}

/// Cuts `rounds` different holes into the recording; returns a line of numbers and what became of the answers.
pub fn holes(file: &str, victim: Tid, from: u64, to: u64, truth: &str, rounds: u64) -> Result<(String, Tally), String> {
    let bytes = std::fs::read(file).map_err(|e| format!("{file}: {e}"))?;
    let names = std::fs::read_to_string(format!("{file}.names")).unwrap_or_default();
    let r = read_with(&bytes, &known(&names)).map_err(|e| e.to_string())?;
    let s = Stall { victim: r.thread_at(victim, r.ns(to)), from: r.ns(from), to: r.ns(to) };
    let good = |n: &str| n.eq_ignore_ascii_case(truth);
    let full = explain(&r.trace, &s);
    let mut sum = Tally::default();
    let mut examples = vec![];
    for n in 0..rounds {
        let k = n as usize % holes::KINDS.len();
        // Windows tells what it lost, but not what the ring overwrote or who is who
        let honest = !matches!(k, 3 | 4 | 5 | 12);
        let t = holes::cut(&r.trace, &s, k, honest, &mut Rng::new(n));
        let v = std::panic::catch_unwind(|| explain(&t, &s)).map_err(|_| format!("crash, round {n}"))?;
        if sum.add(&good, &full, &v) && examples.len() < 3 {
            examples.push(format!("{} round {n}: {} {:?} {:?}", holes::KINDS[k], holes::name(&v.culprit), v.how, v.sure));
        }
    }
    Ok((format!("events={} lost={} full={} {:?} | {rounds} holes: right={} unsure={} WRONG={} {}", r.trace.events.len(), r.trace.lost, holes::name(&full.culprit), full.sure, sum.right, sum.unsure, sum.wrong + sum.wrong_before, examples.join("; ")), sum))
}
