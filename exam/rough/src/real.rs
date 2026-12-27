//! The rule about holes on a real recording with a freeze whose cause we know.
use crate::holes::{self, Tally};
use crate::rng::Rng;
use lagcam_core::{explain, model::*};
use lagcam_etl::{read_with, Driver, Known, Recording};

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
fn open(file: &str) -> Result<Recording, String> {
    let bytes = std::fs::read(file).map_err(|e| format!("{file}: {e}"))?;
    let names = std::fs::read_to_string(format!("{file}.names")).unwrap_or_default();
    read_with(&bytes, &known(&names)).map_err(|e| e.to_string())
}

/// What the recording says about one thread between two moments, a line per event; the middle is left out.
pub fn story(file: &str, victim: Tid, from: u64, to: u64) {
    let Ok(r) = open(file) else { return };
    let v = r.thread_at(victim, r.ns(to));
    let name = |t: &Tid| r.trace.threads.get(t).and_then(|x| r.trace.processes.get(&x.pid)).map_or("?".to_string(), |p| format!("{}/{t}", p.name));
    let (from, to) = (r.ns(from).saturating_sub(20_000_000), r.ns(to) + 60_000_000);
    let lines: Vec<String> = r.trace.events.iter().filter(|e| e.t >= from && e.t <= to).filter_map(|e| {
        let what = match &e.kind {
            Kind::Switch { cpu, prev, next, off, .. } if *next == v => format!("on processor {cpu} after {} ({off:?})", name(prev)),
            Kind::Switch { cpu, prev, next, off, .. } if *prev == v => format!("off processor {cpu}, {off:?}, next {}", name(next)),
            Kind::Wake { target, by } if *target == v => match by {
                Waker::Thread(t) => format!("woken by {}", name(t)),
                Waker::Driver(d) => format!("woken by driver {}", r.trace.strings.get(*d as usize).map_or("?", |s| s)),
                b => format!("woken by {b:?}"),
            },
            Kind::IoStart { tid, .. } if *tid == v => "asks the disk".into(),
            Kind::HardFault { tid, took, .. } if *tid == v => format!("page came back after {} us", took / 1000),
            _ => return None,
        };
        Some(format!("    {:10.3} ms {what}", (e.t as f64 - from as f64) / 1e6 - 20.0))
    }).collect();
    println!("  the thread's story, {} events, whole from {:.1} ms:", lines.len(), (r.whole_from as f64 - from as f64) / 1e6 - 20.0);
    for (i, l) in lines.iter().enumerate() {
        if i < 12 || i + 14 > lines.len() {
            println!("{l}");
        }
    }
}

/// What the reader makes of one program, and the bytes Windows wrote about it.
pub fn who(file: &str, pid: u32, name: &str) {
    let Ok(r) = open(file) else { return println!("  {file} cannot be read") };
    println!("  the reader: {:?}", r.trace.processes.get(&pid).map(|p| (&p.name, &p.path, p.parent)));
    println!("  its threads: {:?}", r.trace.threads.iter().filter(|t| t.1.pid == pid).map(|t| t.0).collect::<Vec<_>>());
    println!("  the same name under other numbers: {:?}", r.trace.processes.iter().filter(|p| p.1.name == name && *p.0 != pid).map(|p| p.0).collect::<Vec<_>>());
    let bytes = std::fs::read(file).unwrap_or_default();
    // the command line is written as UTF-16; what stands before it is the short name
    let key: Vec<u8> = name.encode_utf16().take(6).flat_map(|u| u.to_le_bytes()).collect();
    for at in bytes.windows(key.len()).enumerate().filter(|w| w.1 == key).map(|w| w.0).take(4) {
        println!("    at {at}: {}", bytes[at.saturating_sub(64)..at + 12].iter().map(|b| if (0x21..0x7f).contains(b) { format!("{}", *b as char) } else { format!("<{b:02x}>") }).collect::<String>());
    }
}

/// The verdict about one freeze in a file, once for the whole recording and once for each recording that had ended
/// so many ms after the freeze.
pub fn verdicts(file: &str, victim: Tid, from: u64, to: u64, ends: &[u64]) -> Result<Vec<Verdict>, String> {
    let mut r = open(file)?;
    let s = Stall { victim: r.thread_at(victim, r.ns(to)), from: r.ns(from), to: r.ns(to) };
    let mut all = vec![explain(&r.trace, &s)];
    for ms in ends {
        r.trace.events.retain(|e| e.t <= s.to + ms * 1_000_000);
        all.push(explain(&r.trace, &s));
    }
    Ok(all)
}

pub fn holes(file: &str, victim: Tid, from: u64, to: u64, truth: &str, rounds: u64) -> Result<(String, Tally), String> {
    let r = open(file)?;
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
