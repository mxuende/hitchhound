//! The Linux recorder and proving ground. See docs/COST.md for what it costs.
use lagcam_linux::{cost, explain, load, rec, sys, watch};

const HELP: &str = "lagcam-linux: who made this computer stutter?
  watch <program or number> [--ms N] [--mb N] [--save DIR] [--json]
                                                     speak up only when it froze for N ms (200)
  explain <ftrace-text> <stalls.json> [procs.json]   judge a saved recording
  dump <recording>                                   show what was understood
  record <file> [--secs N] [--mb N] [--drivers]      record until the time is up or Ctrl-C, then save";

/// The number after `--key`.
fn opt(a: &[&str], key: &str, or: u32) -> Result<u32, String> {
    match a.iter().position(|x| *x == key) {
        Some(i) => a.get(i + 1).and_then(|v| v.parse().ok()).ok_or_else(|| format!("{key} needs a number")),
        None => Ok(or),
    }
}

fn setup<'a>(a: &[&str]) -> Result<rec::Setup<'a>, String> {
    let mut s = rec::Setup { total_kb: opt(a, "--mb", 32)?.clamp(1, 32) * 1024, ..Default::default() };
    if a.contains(&"--drivers") {
        s.events.extend(rec::DRIVERS);
    }
    Ok(s)
}

fn record(file: &str, a: &[&str]) -> Result<String, String> {
    let secs = opt(a, "--secs", u32::MAX)?;
    sys::catch_signals();
    let mut r = rec::Rec::start(&setup(a)?)?;
    eprintln!("recording ({} KB of memory, nothing is written to disk) ... Ctrl-C to stop", r.memory_kb());
    let end = std::time::Instant::now() + std::time::Duration::from_secs(secs.into());
    while !sys::stopped() && std::time::Instant::now() < end {
        sys::sleep_ms(end.saturating_duration_since(std::time::Instant::now()).as_millis().min(i32::MAX as u128) as i32);
    }
    let t = std::time::Instant::now();
    let mut shot = r.freeze();
    let copied = t.elapsed();
    drop(r);
    let d = shot.name();
    let read = t.elapsed();
    shot.save(file).map_err(|e| format!("{file}: {e}"))?;
    let (a, b) = (d.raw.iter().map(|r| r.t).min().unwrap_or(0), d.raw.iter().map(|r| r.t).max().unwrap_or(0));
    Ok(format!("{} events, {:.1} s back (whole from {:.1} s back), copied out in {:.0} ms, understood in {:.0} ms, saved to {file}\n", d.raw.len(), (b - a) as f64 / 1e9, (b - a.max(d.complete_from)) as f64 / 1e9, copied.as_secs_f64() * 1e3, (read - copied).as_secs_f64() * 1e3))
}

/// Measurements for docs/COST.md. All but `quick` are for people who want to check our numbers.
fn measure(a: &[&str]) -> Result<String, String> {
    sys::catch_signals();
    let secs = f64::from(opt(a, "--secs", 20)?);
    let raw = a.iter().position(|x| *x == "--raw").and_then(|i| a.get(i + 1)).copied();
    match a {
        ["dial", rate, mode, ..] => cost::dial(rate.parse().map_err(|_| "rate: a number")?, mode, secs, opt(a, "--ms", 10)?.into(), raw),
        ["soak", load, mode, ..] => cost::soak(load, mode, secs, opt(a, "--ms", 25)?.max(10).into(), raw),
        ["job", mode, cmd, ..] => cost::job(mode, secs, cmd, raw),
        _ => Err(HELP.into()),
    }
}

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let a: Vec<&str> = a.iter().map(String::as_str).collect();
    let r = match a[..] {
        ["explain", t, s] => explain::run(t, s, None),
        ["explain", t, s, p] => explain::run(t, s, Some(p)),
        ["watch", who, ..] => (|| {
            let save = a.iter().position(|x| *x == "--save").and_then(|i| a.get(i + 1)).copied();
            watch::run(who, &watch::Options { setup: setup(&a)?, min_ms: opt(&a, "--ms", 200)?, save, json: a.contains(&"--json"), secs: opt(&a, "--secs", u32::MAX)? })
        })(),
        ["cost", ref rest @ ..] => measure(rest),
        ["record", f, ..] if !f.starts_with("--") => record(f, &a),
        ["dump", t] => std::fs::read(t).map_err(|e| format!("{t}: {e}")).map(|b| {
            let (t, from, bad) = load(&b);
            let mut o = String::new();
            for e in &t.events {
                o.push_str(&format!("{} {:?}\n", e.t, e.kind));
            }
            o + &format!("# events {} threads {} processes {} cpus {} lost {} complete_from {from} bad lines {bad}\n", t.events.len(), t.threads.len(), t.processes.len(), t.cpus, t.lost)
        }),
        _ => Err(HELP.into()),
    };
    match r {
        Ok(s) => {
            use std::io::Write;
            let _ = std::io::stdout().write_all(s.as_bytes());
        }
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(2);
        }
    }
}
