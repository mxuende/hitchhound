//! Damaged, shuffled and invented recordings: the reader and the engine must neither crash, hang nor eat all memory.
//! Every case follows from its number alone, so a bad one can be played again: `rough case N --samples DIR`.
use crate::holes::name;
use crate::memory;
use crate::rng::Rng;
use lagcam_core::{explain, model::*};
use lagcam_etl::{read_with, Driver, Known};
use std::collections::HashMap;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::PathBuf;
use std::time::Instant;

/// A sample recording: where its buffers are. Read piece by piece, some are large.
struct Sample {
    path: PathBuf,
    bufs: Vec<(u64, u32)>,
}

pub struct Samples(Vec<Sample>);

impl Samples {
    pub fn find(dir: &str) -> Samples {
        let mut all = vec![];
        let mut todo = vec![PathBuf::from(dir)];
        while let Some(d) = todo.pop() {
            for e in std::fs::read_dir(d).into_iter().flatten().flatten() {
                let p = e.path();
                if p.is_dir() {
                    todo.push(p);
                } else if p.extension().is_some_and(|x| x == "etl" || x == "btl") {
                    all.push(p);
                }
            }
        }
        all.sort();
        let index = |path: PathBuf| {
            let mut f = File::open(&path).ok()?;
            let len = f.metadata().ok()?.len();
            let (mut at, mut bufs) = (0, vec![]);
            while at + 72 <= len {
                let mut h = [0; 4];
                f.seek(SeekFrom::Start(at)).ok()?;
                f.read_exact(&mut h).ok()?;
                let n = u32::from_le_bytes(h);
                if n < 72 || n > 16 << 20 {
                    break;
                }
                bufs.push((at, n));
                at += n as u64;
            }
            (!bufs.is_empty()).then_some(Sample { path, bufs })
        };
        Samples(all.into_iter().filter_map(index).collect())
    }
    pub fn len(&self) -> usize {
        self.0.len()
    }

    /// The first buffer and a run of others, at most about a megabyte.
    fn piece(&self, r: &mut Rng) -> Vec<Vec<u8>> {
        if self.0.is_empty() {
            return vec![];
        }
        let s = r.pick(&self.0);
        let start = r.below(s.bufs.len());
        let many = 1 + r.below(24);
        let Ok(mut f) = File::open(&s.path) else { return vec![] };
        let mut out = vec![];
        let mut total = 0;
        for (at, n) in s.bufs.iter().take(1).chain(s.bufs.iter().skip(start).take(many)) {
            let mut b = vec![0; *n as usize];
            if f.seek(SeekFrom::Start(*at)).and_then(|_| f.read_exact(&mut b)).is_ok() {
                total += b.len();
                out.push(b);
            }
            if total > 1 << 20 {
                break;
            }
        }
        out
    }
}

const ODD: [u64; 14] = [0, 1, 2, 7, 8, 0x7f, 0xff, 0xffff, 0x7fff_ffff, 0x8000_0000, 0xffff_ffff, 0x7fff_ffff_ffff_ffff, 0x8000_0000_0000_0000, u64::MAX];

fn put(b: &mut [u8], at: usize, v: u64, n: usize) {
    for i in 0..n {
        if let Some(x) = b.get_mut(at + i) {
            *x = (v >> (8 * i)) as u8;
        }
    }
}

/// Where events seem to start in a buffer that is not packed.
fn events(b: &[u8]) -> Vec<(usize, usize)> {
    let (mut at, mut out) = (72, vec![]);
    while at + 8 <= b.len() && b[at + 3] & 0xf0 >= 0x80 && b[at + 3] != 0xff {
        let k = b[at + 2];
        let n = if matches!(k, 1..=4 | 16 | 17) { u16::from_le_bytes([b[at + 4], b[at + 5]]) } else { u16::from_le_bytes([b[at], b[at + 1]]) } as usize;
        if n < 8 {
            break;
        }
        out.push((at, n));
        at += n.next_multiple_of(8);
    }
    out
}

fn damage(bufs: &mut Vec<Vec<u8>>, other: &[Vec<u8>], r: &mut Rng) {
    if bufs.is_empty() {
        return;
    }
    let i = r.below(bufs.len());
    let kind = r.below(17);
    let b = &mut bufs[i];
    let n = b.len();
    if n == 0 {
        return; // an earlier cut left nothing of it
    }
    match kind {
        0 => drop(bufs.remove(i)),
        1 => {
            let c = b.clone();
            let to = r.below(bufs.len() + 1);
            bufs.insert(to, c);
        }
        2 => {
            for k in (1..bufs.len()).rev() {
                bufs.swap(k, r.below(k + 1));
            }
        }
        3 => b.truncate(r.below(n)),
        4 => {
            let at = r.below(n);
            let len = r.below(4096.min(n - at + 1));
            let with = r.next() as u8 & if r.percent(50.0) { 0 } else { 0xff };
            b[at..at + len].fill(with);
        }
        5 => {
            for _ in 0..1 + r.below(200) {
                let at = r.below(n);
                b[at] = r.next() as u8;
            }
        }
        6 => {
            for _ in 0..1 + r.below(16) {
                let at = r.below(n);
                b[at] ^= 1 << r.below(8);
            }
        }
        7 => {
            // the header of the buffer
            let (at, len) = *r.pick(&[(0usize, 4usize), (4, 4), (8, 4), (16, 8), (24, 8), (40, 2), (48, 4), (52, 2), (54, 2)]);
            let v = if r.percent(50.0) { *r.pick(&ODD) } else { r.next() % (2 * n as u64) };
            put(b, at, v, len);
        }
        8 | 9 | 10 => {
            // the header or the first numbers of some events
            let ev = events(b);
            for _ in 0..1 + r.below(8) {
                if ev.is_empty() {
                    break;
                }
                let (at, len) = *r.pick(&ev);
                let field = 4 * r.below(len / 4 + 1);
                let v = match r.below(3) {
                    0 => *r.pick(&ODD),
                    1 => r.next(),
                    _ => r.next() % 65536,
                };
                put(b, at + field, v, *r.pick(&[1usize, 2, 4, 8]));
            }
        }
        11 => {
            // swap the places of two events, or copy one over another
            let ev = events(b);
            if ev.len() > 1 {
                let (x, y) = (*r.pick(&ev), *r.pick(&ev));
                let c = b[x.0..(x.0 + x.1).min(n)].to_vec();
                for (k, v) in c.into_iter().enumerate() {
                    if y.0 + k < n {
                        b[y.0 + k] = v;
                    }
                }
            }
        }
        12 => {
            // move the clock of a whole buffer
            let by = if r.percent(50.0) { *r.pick(&ODD) } else { r.next() >> r.below(60) };
            for (at, _) in events(b) {
                let k = b[at + 2];
                let f = if matches!(k, 16 | 17) { 8 } else { 16 };
                if at + f + 8 <= n {
                    let old = u64::from_le_bytes(b[at + f..at + f + 8].try_into().unwrap());
                    put(b, at + f, old.wrapping_add(by), 8);
                }
            }
        }
        13 if !other.is_empty() => {
            let c = r.pick(other).clone();
            bufs.insert(i, c);
        }
        14 if !other.is_empty() => {
            let c = r.pick(other);
            let at = r.below(n.min(c.len()));
            let len = r.below(n.min(c.len()) - at);
            b[at..at + len].copy_from_slice(&c[at..at + len]);
        }
        15 => {
            // the file header: pointer size, processors, clock
            let at = 72 + 32 + 4 * r.below(90);
            put(&mut bufs[0], at, *r.pick(&ODD), 4);
        }
        _ => {
            let extra = r.below(5000);
            b.extend((0..extra).map(|_| r.next() as u8));
        }
    }
}

fn some_known(r: &mut Rng) -> Known {
    let mut k = Known::default();
    for _ in 0..r.below(40) {
        k.processes.push((r.next() as u32 % 5000, Process { name: "x".repeat(r.below(300)), path: r.percent(50.0).then(|| "C:\\a\\b.exe".into()), parent: r.next() as u32 % 5000 }));
        k.threads.push((r.next() as u32 % 9000, r.next() as u32 % 5000));
        k.drivers.push(Driver { base: if r.percent(20.0) { *r.pick(&ODD) } else { r.next() }, size: if r.percent(50.0) { *r.pick(&ODD) } else { r.next() % (1 << 24) }, name: format!("d{}.sys", r.below(9)) });
    }
    k
}

/// Events that never came out of any computer.
fn invented(r: &mut Rng) -> Trace {
    let tids = 1 + r.below(12) as u32;
    let cpus = *r.pick(&[0u16, 1, 2, 4, 64, 65535]);
    let mut t = Trace { cpus, strings: vec!["a.sys".into(), String::new(), "b.sys".into()], lost: *r.pick(&[0, 0, 0, 1, 1000, u64::MAX]), ..Default::default() };
    for i in 0..tids + 2 {
        if r.percent(80.0) {
            t.threads.insert(i, Thread { pid: i / 2, name: String::new() });
        }
        if r.percent(80.0) {
            t.processes.insert(i, Process { name: ["", "a.exe", "b.exe", "System", "svchost.exe"][r.below(5)].into(), path: None, parent: r.below(9) as u32 });
        }
    }
    let mut now = if r.percent(10.0) { u64::MAX - 10_000_000 } else { r.next() % 1_000_000 };
    for _ in 0..r.below(3000) {
        now = match r.below(20) {
            0 => now.saturating_add(r.next() % 2_000_000_000),
            1 if r.percent(5.0) => r.next(), // not even sorted
            _ => now.saturating_add(r.next() % 2_000_000),
        };
        let tid = |r: &mut Rng| r.below(tids as usize + 1) as u32;
        let cpu = r.below(cpus.clamp(1, 8) as usize) as u16;
        let took = if r.percent(3.0) { *r.pick(&ODD) } else { r.next() % 50_000_000 };
        let offs = [Off::Runnable, Off::Wait(Why::Sleep), Off::Wait(Why::Io), Off::Wait(Why::PageIn), Off::Wait(Why::Object), Off::Wait(Why::Exited), Off::Wait(Why::Unknown)];
        let kind = match r.below(10) {
            0..=4 => Kind::Switch { cpu: if r.percent(1.0) { 65535 } else { cpu }, prev: tid(r), next: tid(r), off: *r.pick(&offs), next_prio: r.next() as i16 },
            5 | 6 => Kind::Wake { target: tid(r), by: [Waker::Thread(tid(r)), Waker::Interrupt, Waker::Timer, Waker::Driver(r.below(3) as u32), Waker::Unknown][r.below(5)] },
            7 => {
                if r.percent(50.0) {
                    Kind::IoStart { id: r.below(20) as u64, tid: tid(r), dev: r.below(3) as u32, bytes: r.next() as u32, write: r.percent(50.0), file: r.percent(50.0).then_some(0) }
                } else {
                    Kind::IoDone { id: r.below(20) as u64, dev: r.below(3) as u32 }
                }
            }
            8 => Kind::HardFault { tid: tid(r), took, file: None },
            _ => Kind::Driver { cpu, took, module: r.below(3) as u32 },
        };
        t.events.push(Event { t: now, kind });
    }
    t
}

/// Rules every verdict keeps, whatever the recording looks like.
fn rules(v: &Verdict, s: &Stall) -> Result<(), String> {
    let took = s.to.saturating_sub(s.from);
    let sum = v.shares.iter().fold(0u64, |a, x| a.saturating_add(x.1));
    if v.took != took {
        return Err(format!("the stall is {took} ns, the verdict says {}", v.took));
    }
    if sum > took {
        return Err(format!("the shares add up to {sum} of {took} ns"));
    }
    if v.sure > Sure::Unsure && (v.culprit == Culprit::Unknown || matches!(&v.culprit, Culprit::Program { name, .. } if name.is_empty()) || matches!(&v.culprit, Culprit::Driver { module } if module.is_empty())) {
        return Err(format!("{:?} about nobody: {:?}", v.sure, v.culprit));
    }
    if v.sure > Sure::Unsure && v.chain.is_empty() {
        return Err("sure without a reason".into());
    }
    Ok(())
}

#[derive(Default, Clone, Copy)]
pub struct Cost {
    pub ms: u64,
    pub peak: usize,
    /// Peak memory for every byte of the recording.
    pub factor: usize,
    pub events: usize,
    pub verdicts: u64,
}

fn ask(t: &Trace, r: &mut Rng) -> Result<u64, String> {
    let bad = |i: Str| i as usize >= t.strings.len();
    for e in &t.events {
        match e.kind {
            Kind::Driver { module, .. } if bad(module) => return Err(format!("driver number {module} of {}", t.strings.len())),
            Kind::IoStart { file: Some(f), .. } | Kind::HardFault { file: Some(f), .. } if bad(f) => return Err(format!("file number {f} of {}", t.strings.len())),
            Kind::Wake { by: Waker::Driver(m), .. } if bad(m) => return Err(format!("waking driver number {m} of {}", t.strings.len())),
            _ => {}
        }
    }
    let mut busy: HashMap<Tid, u32> = HashMap::new();
    for e in &t.events {
        if let Kind::Switch { next, .. } = e.kind {
            *busy.entry(next).or_default() += 1;
        }
    }
    let mut busy: Vec<_> = busy.into_iter().map(|(t, n)| (n, t)).collect();
    busy.sort_unstable();
    let (a, b) = t.events.first().zip(t.events.last()).map_or((0, 0), |(a, b)| (a.t, b.t));
    let mut n = 0;
    for _ in 0..4 {
        let victim = if busy.is_empty() || r.percent(10.0) { r.next() as u32 % 9000 } else { r.pick(&busy).1 };
        let from = if r.percent(5.0) { *r.pick(&ODD) } else { r.range(a, b.max(a).saturating_add(1)) };
        let to = if r.percent(5.0) { *r.pick(&ODD) } else { from.saturating_add(r.next() % 3_000_000_000) };
        let s = Stall { victim, from, to };
        let v = explain(t, &s);
        rules(&v, &s).map_err(|e| format!("{e}; asked {s:?}, answer {} {:?}", name(&v.culprit), v.sure))?;
        n += 1;
    }
    Ok(n)
}

/// One case. Err = a rule is broken; a crash is caught by whoever started us.
pub fn case(n: u64, samples: &Samples, keep: Option<&str>) -> Result<Cost, String> {
    let mut r = Rng::new(n);
    if n % 4 == 0 {
        let t = invented(&mut r);
        let start = Instant::now();
        let (v, peak) = memory::peak(|| ask(&t, &mut r));
        let ms = start.elapsed().as_millis() as u64;
        let bytes = t.events.len().max(1000) * std::mem::size_of::<Event>();
        return v.map(|verdicts| Cost { ms, peak, factor: peak / bytes, events: t.events.len(), verdicts });
    }
    let own = |r: &mut Rng| -> Vec<Vec<u8>> {
        #[cfg(not(windows))]
        {
            let (file, size) = crate::worlds::some_file(r);
            file.chunks(size).map(|c| c.to_vec()).collect()
        }
        #[cfg(windows)]
        samples.piece(r)
    };
    let mut bufs = if n % 4 == 1 || samples.len() == 0 { own(&mut r) } else { samples.piece(&mut r) };
    let other = samples.piece(&mut r);
    for _ in 0..r.below(12) {
        damage(&mut bufs, &other, &mut r);
    }
    let mut file = bufs.concat();
    if r.percent(20.0) {
        file.truncate(r.below(file.len() + 1));
    }
    if r.percent(2.0) {
        file = (0..r.below(200_000)).map(|_| r.next() as u8).collect();
    }
    let known = if r.percent(60.0) { some_known(&mut r) } else { Known::default() };
    if let Some(k) = keep {
        std::fs::write(k, &file).map_err(|e| e.to_string())?;
    }
    let start = Instant::now();
    let (v, peak) = memory::peak(|| {
        let _ = lagcam_etl::summary(&file);
        let Ok(rec) = read_with(&file, &known) else { return Ok((0, 0)) };
        if rec.trace.events.windows(2).any(|w| w[0].t > w[1].t) {
            return Err("the events are not in order".to_string());
        }
        rec.ns(u64::MAX);
        rec.ns(0);
        ask(&rec.trace, &mut r).map(|n| (n, rec.trace.events.len()))
    });
    let ms = start.elapsed().as_millis() as u64;
    v.map(|(verdicts, events)| Cost { ms, peak, factor: peak / file.len().max(100_000), events, verdicts })
}

/// Plays cases one after the other and always leaves the current number in `note`, so that a dead or stuck run can be found.
pub fn worker(first: u64, step: u64, seconds: u64, samples: &Samples, note: &str) {
    let start = Instant::now();
    let mut all = Cost::default();
    let (mut n, mut done, mut worst) = (first, 0u64, (0, 0));
    while start.elapsed().as_secs() < seconds {
        let _ = std::fs::write(note, n.to_string());
        match case(n, samples, None) {
            Ok(c) => {
                if c.ms > all.ms {
                    worst.0 = n;
                }
                if c.factor > all.factor {
                    worst.1 = n;
                }
                all = Cost { ms: all.ms.max(c.ms), peak: all.peak.max(c.peak), factor: all.factor.max(c.factor), events: all.events + c.events, verdicts: all.verdicts + c.verdicts };
            }
            Err(e) => println!("BAD case {n}: {e}"),
        }
        n += step;
        done += 1;
    }
    println!(
        "DONE next {n} cases {done} events {} verdicts {} slowest_ms {} (case {}) most_memory_mb {} most_memory_per_byte {} (case {})",
        all.events, all.verdicts, all.ms, worst.0, all.peak >> 20, all.factor, worst.1
    );
}

/// Starts workers, watches them, and goes on behind a case that killed one.
pub fn run(seconds: u64, first: u64, jobs: u64, dir: &str) -> bool {
    let exe = std::env::current_exe().unwrap();
    let place = std::env::temp_dir();
    let end = Instant::now() + std::time::Duration::from_secs(seconds);
    let threads: Vec<_> = (0..jobs)
        .map(|j| {
            let (exe, dir) = (exe.clone(), dir.to_string());
            let note = place.join(format!("rough-{}-{j}.txt", std::process::id())).to_string_lossy().into_owned();
            std::thread::spawn(move || {
                let mut next = first + j;
                let mut bad = 0;
                while Instant::now() < end {
                    let left = (end - Instant::now()).as_secs().max(1).to_string();
                    let _ = std::fs::write(&note, next.to_string());
                    let out = format!("{note}.out");
                    let mut c = std::process::Command::new(&exe)
                        .args(["worker", &next.to_string(), &jobs.to_string(), &left, "--samples", &dir, "--note", &note])
                        .stdout(File::create(&out).unwrap())
                        .stderr(File::create(format!("{out}.err")).unwrap())
                        .spawn()
                        .unwrap();
                    let mut seen = (String::new(), Instant::now());
                    let status = loop {
                        if let Ok(Some(s)) = c.try_wait() {
                            break s.to_string();
                        }
                        let now = std::fs::read_to_string(&note).unwrap_or_default();
                        if now != seen.0 {
                            seen = (now, Instant::now());
                        } else if seen.1.elapsed().as_secs() > 20 {
                            let _ = c.kill();
                            let _ = c.wait();
                            break "stuck for 20 s".into();
                        }
                        std::thread::sleep(std::time::Duration::from_millis(100));
                    };
                    let text = std::fs::read_to_string(&out).unwrap_or_default();
                    bad += text.lines().filter(|l| l.starts_with("BAD")).count();
                    for l in text.lines().take(12) {
                        println!("{l}");
                    }
                    if !text.contains("DONE") {
                        let n: u64 = std::fs::read_to_string(&note).ok().and_then(|s| s.parse().ok()).unwrap_or(next);
                        let why = std::fs::read_to_string(format!("{out}.err")).unwrap_or_default();
                        println!("DEAD case {n}: {status}; {}", why.lines().filter(|l| !l.trim().is_empty()).take(2).collect::<Vec<_>>().join(" | "));
                        bad += 1;
                        next = n + jobs;
                    } else {
                        break;
                    }
                }
                for f in [note.clone(), format!("{note}.out"), format!("{note}.out.err")] {
                    let _ = std::fs::remove_file(f);
                }
                bad
            })
        })
        .collect();
    let bad: usize = threads.into_iter().map(|t| t.join().unwrap_or(1)).sum();
    println!("CHECK damaged-recordings {} bad={bad} seconds={seconds} first={first}", if bad == 0 { "PASS" } else { "FAIL" });
    bad == 0
}
