//! Watches one program and speaks up only when it froze.
//!
//! While all is well: one tiny read of the kernel's own counters for one thread, ten times a second,
//! or once a second when the program is idle. The recording itself is not looked at.
use crate::explain;
use crate::rec::{Rec, Setup};
use crate::sys;
use lagcam_core::model::*;
use std::os::unix::fs::FileExt;

pub struct Options<'a> {
    pub setup: Setup<'a>,
    pub min_ms: u32,
    pub save: Option<&'a str>,
    pub json: bool,
    /// Stop after so many seconds (tests, measurements).
    pub secs: u32,
}

const FAST_MS: i32 = 100;
const SLOW_MS: i32 = 1000;
/// Nobody wants to hear about the same trouble again and again; also the ceiling for our own work.
const PAUSE_MS: i32 = 3000;

/// A number is a process id; anything else is looked up among the running programs.
pub fn find(who: &str) -> Result<Pid, String> {
    if let Ok(p) = who.parse() {
        return Ok(p);
    }
    let mut found: Vec<Pid> = std::fs::read_dir("/proc")
        .map_err(|e| e.to_string())?
        .flatten()
        .filter_map(|d| d.file_name().to_str()?.parse().ok())
        .filter(|p| std::fs::read_to_string(format!("/proc/{p}/comm")).is_ok_and(|c| c.trim_end() == who))
        .collect();
    found.sort_unstable();
    found.first().copied().ok_or_else(|| format!("no running program called {who}"))
}

/// The kernel's running totals for a thread: (time waited for a processor in ns, times it ran).
fn counters(f: &std::fs::File) -> Option<(u64, u64)> {
    let mut b = [0; 96];
    let n = f.read_at(&mut b, 0).ok()?;
    let mut p = std::str::from_utf8(&b[..n]).ok()?.split_whitespace().skip(1);
    Some((p.next()?.parse().ok()?, p.next()?.parse().ok()?))
}

/// Decides from the counters alone whether it is worth looking.
#[derive(Default)]
pub struct Gut {
    last: Option<(u64, u64)>,
    /// How often the thread ran in each of the last 20 normal looks.
    normal: Vec<u64>,
    quiet: u32,
    /// Looks since the trouble began.
    trouble: u32,
}

impl Gut {
    /// One look, `FAST_MS` after the last. True: something was wrong and is over now (or goes on too long).
    pub fn look(&mut self, c: (u64, u64)) -> bool {
        let Some(l) = self.last.replace(c) else { return false };
        let (delay, ran) = (c.0.saturating_sub(l.0), c.1.saturating_sub(l.1));
        self.quiet = if ran == 0 { self.quiet + 1 } else { 0 };
        let mut s = self.normal.clone();
        s.sort_unstable();
        let usual = if s.len() < 5 { 0 } else { s[s.len() / 2] };
        // needs a thread that normally runs at least 20 times a second
        let bad = usual >= 2 && ran * 3 < usual || delay > 60_000_000;
        if bad {
            self.trouble += 1;
            // still stuck after five seconds: say so now, before the beginning is overwritten
            return self.trouble == 50;
        }
        let was = std::mem::take(&mut self.trouble);
        if self.normal.len() == 20 {
            self.normal.remove(0);
        }
        self.normal.push(ran);
        (1..50).contains(&was)
    }
    fn idle(&self) -> bool {
        self.quiet >= 50
    }
    fn wait(&mut self) {
        self.last = None;
        self.trouble = 0;
    }
}

/// When did this thread really freeze? A thread with a rhythm (it goes to sleep by a timer again and
/// again) froze when one stretch between two sleeps was far longer than usual. A thread without a
/// rhythm froze when it was kept from the processor or stuck in the kernel; a long plain wait may
/// simply mean that nobody wanted anything from it, so that is never called a freeze.
pub fn stalls(t: &Trace, victim: Tid, min: Ns) -> Vec<Stall> {
    // (went off, reason, was woken, ran again)
    let mut waits: Vec<(Ns, Off, Option<Ns>, Ns)> = vec![];
    let mut open: Option<(Ns, Off, Option<Ns>)> = None;
    for e in &t.events {
        match e.kind {
            Kind::Switch { prev, off, .. } if prev == victim => open = Some((e.t, off, None)),
            Kind::Switch { next, .. } if next == victim => {
                if let Some((from, off, woken)) = open.take() {
                    waits.push((from, off, woken, e.t));
                }
            }
            Kind::Wake { target, .. } if target == victim => {
                if let Some(o) = &mut open {
                    o.2.get_or_insert(e.t);
                }
            }
            _ => {}
        }
    }
    let sleeps: Vec<_> = waits.iter().filter(|w| w.1 == Off::Wait(Why::Sleep)).collect();
    let mut found = vec![];
    if sleeps.len() >= 8 {
        // the working stretch from the timer's wake-up to the next sleep
        let work: Vec<(Ns, Ns)> = sleeps.windows(2).map(|w| (w[0].2.unwrap_or(w[0].3), w[1].0)).collect();
        let mut len: Vec<Ns> = work.iter().map(|(a, b)| b.saturating_sub(*a)).collect();
        len.sort_unstable();
        let usual = len[len.len() / 2];
        found.extend(work.iter().filter(|(a, b)| b.saturating_sub(*a) >= min.max(usual * 4)).map(|(from, to)| Stall { victim, from: *from, to: *to }));
    } else {
        for w in &waits {
            let from = match w.1 {
                Off::Wait(Why::Io | Why::PageIn) | Off::Runnable => w.0,
                _ => w.2.unwrap_or(w.3),
            };
            if w.3 - from >= min {
                found.push(Stall { victim, from, to: w.3 });
            }
        }
    }
    found
}

/// One plain sentence.
pub fn say(who: &str, v: &Verdict) -> String {
    let (_, name) = explain::parts(&v.culprit);
    let by = match &v.culprit {
        Culprit::Itself => return format!("{who} froze for {:.1} s. It did this to itself.", v.took as f64 / 1e9),
        Culprit::Unknown => return format!("{who} froze for {:.1} s. Not sure who did it.", v.took as f64 / 1e9),
        Culprit::Program { .. } => name,
        Culprit::AddOn { .. } => format!("the add-on {name}"),
        Culprit::Driver { .. } => format!("the driver {name}"),
        Culprit::SlowDisk { .. } => format!("the disk ({name})"),
        Culprit::Memory { biggest: Some(b) } => format!("a lack of memory (biggest user: {b})"),
        Culprit::Memory { biggest: None } => "a lack of memory".into(),
        Culprit::Network => "something outside this computer".into(),
        Culprit::System => "Linux itself".into(),
    };
    let how = match v.how {
        How::TookProcessor => "it took the processor",
        How::FloodedDisk => "it flooded the disk",
        How::HeldLock => "it held something the program needed",
        How::KeptHelperBusy => "it kept a helper program busy",
        How::SlowAnswer => "it answered slowly",
        How::AteMemory => "it ate the memory",
        How::DriverHeldCpu => "it blocked a processor",
        How::OwnWork | How::OwnWait | How::Unknown => "how is not clear",
    };
    let sure = match v.sure { Sure::Certain => "certain", Sure::Likely => "likely", Sure::Unsure => "not sure" };
    format!("{who} froze for {:.1} s because of {by}: {how} ({sure}).", v.took as f64 / 1e9)
}

pub fn run(who: &str, o: &Options) -> Result<String, String> {
    let pid = find(who)?;
    let name = std::fs::read_to_string(format!("/proc/{pid}/comm")).map_err(|_| format!("no program with number {pid}"))?.trim_end().to_string();
    let f = std::fs::File::open(format!("/proc/{pid}/task/{pid}/schedstat")).map_err(|e| format!("{pid}: {e}"))?;
    counters(&f).ok_or("this kernel does not count waiting times (CONFIG_SCHED_INFO)")?;
    sys::catch_signals();
    let mut r = Rec::start(&o.setup)?;
    eprintln!("watching {name} ({pid}); {} KB of memory for the recording, nothing goes to disk. Ctrl-C to stop", r.memory_kb());
    let end = sys::now() + u64::from(o.secs) * 1_000_000_000;
    let mut gut = Gut::default();
    let mut n = 0;
    while !sys::stopped() && sys::now() < end {
        sys::sleep_ms(if gut.idle() { SLOW_MS } else { FAST_MS });
        let Some(c) = counters(&f) else { return Ok(format!("{name} has ended\n")) };
        if !gut.look(c) {
            continue;
        }
        let began = sys::now();
        let mut shot = r.freeze();
        let copied = sys::now();
        let d = shot.name();
        let whole = d.complete_from;
        let mut t = crate::build::build(d.raw, d.names, d.lost);
        let lost = t.lost;
        let found = stalls(&t, pid, u64::from(o.min_ms) * 1_000_000);
        for (i, s) in found.iter().enumerate() {
            t.lost = lost + u64::from(s.from < whole);
            let v = lagcam_core::explain(&t, s);
            println!("{}", if o.json { explain::line(n + i, &v) } else { say(&name, &v) });
        }
        if !found.is_empty() {
            n += found.len();
            eprintln!("  (copied {:.0} ms, judged after {:.0} ms)", (copied - began) as f64 / 1e6, (sys::now() - began) as f64 / 1e6);
            if let Some(dir) = o.save {
                let p = format!("{dir}/{name}-{}.lag", began / 1_000_000);
                shot.save(&p).map_err(|e| format!("{p}: {e}"))?;
            }
        }
        drop((t, shot));
        sys::give_back_memory();
        sys::sleep_ms(PAUSE_MS);
        gut.wait();
    }
    Ok(String::new())
}

#[cfg(test)]
mod tests {
    use super::*;
    const MS: Ns = 1_000_000;

    /// 30 frames of 16 ms; frame 20 takes `long` ms because of a wait of kind `why`.
    fn frames(long: Ns, why: Why, rhythm: Why) -> Trace {
        let mut t = Trace::default();
        let mut at = MS;
        let mut push = |t0: Ns, kind| t.events.push(Event { t: t0, kind });
        for i in 0..30 {
            let w = if i == 20 { long * MS } else { 2 * MS };
            push(at, Kind::Switch { cpu: 0, prev: 7, next: 0, off: Off::Wait(why), next_prio: 0 });
            push(at + w, Kind::Wake { target: 7, by: Waker::Thread(9) });
            push(at + w, Kind::Switch { cpu: 0, prev: 0, next: 7, off: Off::Runnable, next_prio: 0 });
            push(at + w + MS, Kind::Switch { cpu: 0, prev: 7, next: 0, off: Off::Wait(rhythm), next_prio: 0 });
            at += w + 13 * MS;
            push(at, Kind::Wake { target: 7, by: Waker::Interrupt });
            push(at, Kind::Switch { cpu: 0, prev: 0, next: 7, off: Off::Runnable, next_prio: 0 });
            at += MS;
        }
        t
    }
    #[test]
    fn a_rhythm_that_breaks_is_a_freeze() {
        let s = stalls(&frames(300, Why::Object, Why::Sleep), 7, 200 * MS);
        assert_eq!(s.len(), 1);
        assert!((300 * MS..310 * MS).contains(&(s[0].to - s[0].from)));
        assert!(stalls(&frames(150, Why::Object, Why::Sleep), 7, 200 * MS).is_empty());
    }
    #[test]
    fn without_a_rhythm_a_plain_wait_is_no_freeze_but_a_disk_wait_is() {
        assert!(stalls(&frames(300, Why::Object, Why::Object), 7, 200 * MS).is_empty());
        assert_eq!(stalls(&frames(300, Why::Io, Why::Object), 7, 200 * MS).len(), 1);
    }
    #[test]
    fn gut_feeling() {
        let mut g = Gut::default();
        let (mut ran, mut any) = (0, false);
        for _ in 0..30 { ran += 6; any |= g.look((0, ran)); }
        assert!(!any);
        assert!(!g.look((0, ran)) && !g.look((0, ran)));
        assert!(g.look((0, ran + 6)), "trouble over: look now");
        // an idle program never causes work
        let mut g = Gut::default();
        assert!((0..500).all(|i| !g.look((0, i / 10))));
        assert!((0..60).all(|_| !g.look((0, 50))) && g.idle());
    }
}
