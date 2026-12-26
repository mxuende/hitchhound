//! Our own private recording inside the kernel's tracing system. It overwrites itself for ever and
//! nobody reads it until something went wrong. The global tracing buffer is never touched.
use crate::build::Names;
use crate::raw::{self, Decoded, Formats};
use lagcam_core::model::*;
use std::fs;
use std::io::{Read, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::PathBuf;

pub const ROOT: &str = "/sys/kernel/tracing";
/// What is switched on. The first four tell the story, the others cost nearly nothing because they are rare.
pub const EVENTS: [&str; 9] = [
    "sched/sched_switch", "sched/sched_waking", "block/block_bio_queue", "block/block_rq_complete", "block/block_bio_complete",
    "task/task_newtask", "sched/sched_process_exec", "net/netif_rx", "filemap/mm_filemap_fault",
];
/// Interrupts and driver routines: many events, only with `--drivers`.
pub const DRIVERS: [&str; 4] = ["irq/irq_handler_entry", "irq/irq_handler_exit", "irq/softirq_entry", "irq/softirq_exit"];
const MAGIC: &[u8] = b"LAGCAM-LINUX-1\n";

pub struct Setup<'a> {
    pub name: &'a str,
    /// All processors together.
    pub total_kb: u32,
    pub events: Vec<&'a str>,
    pub clock: &'a str,
    /// Let the kernel keep its own list of thread names / of thread-to-process.
    pub record_cmd: bool,
    pub record_tgid: bool,
}

impl Default for Setup<'_> {
    fn default() -> Self {
        Setup { name: "lagcam", total_kb: 32 * 1024, events: EVENTS.to_vec(), clock: "mono", record_cmd: false, record_tgid: false }
    }
}

pub struct Rec {
    dir: PathBuf,
    /// Kept open: freezing is a single write, and an open file keeps others from removing us.
    switch: fs::File,
    formats: Vec<String>,
    pub cpus: usize,
    pub page_size: usize,
    pub missing: Vec<String>,
}

/// One frozen moment: pages as the kernel wrote them.
pub struct Shot {
    pub formats: Vec<String>,
    pub page_size: usize,
    pub cpus: Vec<Vec<u8>>,
    /// Older events of this processor were already overwritten.
    pub cut: Vec<bool>,
    pub names: Names,
}

pub fn cpu_count() -> usize {
    let s = fs::read_to_string("/sys/devices/system/cpu/possible").unwrap_or_default();
    s.trim().rsplit(['-', ',']).next().and_then(|n| n.parse::<usize>().ok()).map_or(1, |n| n + 1)
}

impl Rec {
    pub fn start(s: &Setup) -> Result<Rec, String> {
        let dir = PathBuf::from(ROOT).join("instances").join(s.name);
        if !PathBuf::from(ROOT).join("instances").is_dir() {
            return Err(format!("{ROOT} is not available. As root: mount -t tracefs nodev {ROOT}"));
        }
        match fs::create_dir(&dir) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                // left over from a killed run; refused by the kernel while another run is alive
                fs::remove_dir(&dir).map_err(|e| format!("another recording is already running ({e})"))?;
                fs::create_dir(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
            }
            Err(e) => return Err(format!("cannot start recording ({e}). Are you root?")),
        }
        let r = Rec::fill(&dir, s);
        if r.is_err() {
            let _ = fs::remove_dir(&dir);
        }
        r
    }

    fn fill(dir: &std::path::Path, s: &Setup) -> Result<Rec, String> {
        let put = |f: &str, v: &str| fs::write(dir.join(f), v).map_err(|e| format!("{f}: {e}"));
        let cpus = cpu_count();
        put("tracing_on", "0")?;
        put("trace_clock", s.clock)?;
        put("options/overwrite", "1")?;
        if !s.record_cmd {
            // The kernel's own list of thread names costs more than all the rest together, and our
            // events carry the names anyway. Switching it off here also switches it off in recordings
            // of others that are running right now, so set it again for them before ours starts.
            put("trace_options", "norecord-cmd")?;
            let all = PathBuf::from(ROOT).join("trace_options");
            if fs::read_to_string(&all).is_ok_and(|o| o.lines().any(|l| l == "record-cmd")) {
                let _ = fs::write(&all, "norecord-cmd");
                let _ = fs::write(&all, "record-cmd");
            }
        }
        put("options/record-tgid", if s.record_tgid { "1" } else { "0" })?;
        // the kernel adds a few pages of its own per processor; stay under the promise
        let per = (s.total_kb / cpus as u32).saturating_sub(12).max(16);
        put("buffer_size_kb", &per.to_string())?;
        let page = fs::read_to_string(dir.join("events/header_page")).map_err(|e| format!("header_page: {e}"))?;
        let page_size = page.lines().find(|l| l.contains("char data")).and_then(|l| l.split("size:").nth(1)?.split(';').next()?.trim().parse::<usize>().ok()).map_or(4096, |n| n + 16);
        let (mut formats, mut missing, mut fm) = (vec![], vec![], Formats::default());
        for e in &s.events {
            let ok = fs::read_to_string(dir.join("events").join(e).join("format")).ok().filter(|f| fm.add(f).is_some());
            match ok {
                Some(f) if put(&format!("events/{e}/enable"), "1").is_ok() => formats.push(f),
                _ => missing.push(e.to_string()),
            }
        }
        if s.events.iter().take(2).any(|e| missing.iter().any(|m| m == e)) {
            return Err(format!("this kernel lacks the needed events: {}", missing.join(", ")));
        }
        let switch = fs::OpenOptions::new().write(true).open(dir.join("tracing_on")).map_err(|e| format!("tracing_on: {e}"))?;
        let mut r = Rec { dir: dir.into(), switch, formats, cpus, page_size, missing };
        r.on(true);
        Ok(r)
    }

    pub fn on(&mut self, yes: bool) {
        let _ = self.switch.write_all(if yes { b"1" } else { b"0" });
    }

    /// Switches the events themselves on or off; off costs nothing at all.
    pub fn events(&self, yes: bool, which: &[&str]) {
        for e in which {
            let _ = fs::write(self.dir.join("events").join(e).join("enable"), if yes { "1" } else { "0" });
        }
    }

    pub fn format_texts(&self) -> &[String] {
        &self.formats
    }

    pub fn path(&self, f: &str) -> PathBuf {
        self.dir.join(f)
    }

    /// Reserved kernel memory in KB.
    pub fn memory_kb(&self) -> u32 {
        fs::read_to_string(self.dir.join("buffer_total_size_kb")).ok().and_then(|s| s.split_whitespace().next()?.parse().ok()).unwrap_or(0)
    }

    /// (entries, overwritten, bytes held, oldest and newest time in seconds) of one processor.
    pub fn stats(&self, cpu: usize) -> (u64, u64, u64, f64, f64) {
        let s = fs::read_to_string(self.dir.join(format!("per_cpu/cpu{cpu}/stats"))).unwrap_or_default();
        let f = |k: &str| s.lines().find_map(|l| l.strip_prefix(k)).map(str::trim).unwrap_or("0");
        let n = |k| f(k).parse().unwrap_or(0);
        (n("entries:"), n("overrun:"), n("bytes:"), f("oldest event ts:").parse().unwrap_or(0.0), f("now ts:").parse().unwrap_or(0.0))
    }

    /// Reads everything one processor recorded so far, in whole pages, and empties it.
    pub fn drain(f: &mut fs::File, page_size: usize, out: &mut Vec<u8>) {
        // one call can hand over many pages, but only page by page: read into the vector directly
        let mut at = out.len();
        loop {
            if out.len() < at + page_size {
                out.resize(at + page_size.max(1 << 20), 0);
            }
            match f.read(&mut out[at..at + page_size]) {
                Ok(n) if n > 0 => at += page_size,
                _ => break,
            }
        }
        out.truncate(at);
    }

    pub fn open_raw(&self, cpu: usize) -> std::io::Result<fs::File> {
        fs::OpenOptions::new().read(true).custom_flags(libc::O_NONBLOCK).open(self.dir.join(format!("per_cpu/cpu{cpu}/trace_pipe_raw")))
    }

    /// Stop, copy out, go on. Recording pauses only while the copy runs.
    pub fn freeze(&mut self) -> Shot {
        self.on(false);
        let mut cpus = vec![];
        let mut cut = vec![];
        for c in 0..self.cpus {
            let (_, overrun, bytes, ..) = self.stats(c);
            cut.push(overrun > 0);
            let mut v = Vec::with_capacity(bytes as usize + bytes as usize / 16 + self.page_size);
            if let Ok(mut f) = self.open_raw(c) {
                Rec::drain(&mut f, self.page_size, &mut v);
            }
            cpus.push(v);
        }
        self.on(true);
        Shot { formats: self.formats.clone(), page_size: self.page_size, cpus, cut, names: Names::default() }
    }
}

impl Shot {
    /// Asks the living threads who they are. Do it at once: threads die.
    pub fn name(&mut self) -> Decoded {
        let d = self.decode();
        let mut tids: Vec<Tid> = d.names.comm.keys().copied().collect();
        tids.sort_unstable();
        ask_proc(tids.into_iter(), &mut self.names);
        self.decode_names(d)
    }
    fn decode_names(&self, mut d: Decoded) -> Decoded {
        d.names.tgid.extend(&self.names.tgid);
        d.names.process.extend(self.names.process.iter().map(|(k, v)| (*k, v.clone())));
        d
    }
}

impl Drop for Rec {
    fn drop(&mut self) {
        self.on(false);
        // the kernel refuses while our own switch file is open, so point it elsewhere first
        if let Ok(f) = fs::File::open("/dev/null") {
            self.switch = f;
        }
        let _ = fs::remove_dir(&self.dir);
    }
}

/// Names and owners of the threads that are still alive.
pub fn ask_proc(tids: impl Iterator<Item = Tid>, n: &mut Names) {
    for t in tids {
        if t == 0 {
            continue;
        }
        let Ok(s) = fs::read_to_string(format!("/proc/{t}/status")) else { continue };
        let f = |k: &str| s.lines().find_map(|l| l.strip_prefix(k)).map(str::trim);
        let Some(pid) = f("Tgid:").and_then(|p| p.parse::<Pid>().ok()) else { continue };
        n.tgid.insert(t, pid);
        if n.process.contains_key(&pid) {
            continue;
        }
        let name = fs::read_to_string(format!("/proc/{pid}/comm")).unwrap_or_default().trim_end().to_string();
        // kernel threads have no program file
        let path = fs::read_link(format!("/proc/{pid}/exe")).ok().map(|p| p.to_string_lossy().into_owned());
        let parent = f("PPid:").and_then(|p| p.parse().ok()).unwrap_or(0);
        n.process.insert(pid, Process { name, path, parent });
    }
}

impl Shot {
    pub fn decode(&self) -> Decoded {
        let mut fm = Formats::default();
        for f in &self.formats {
            fm.add(f);
        }
        self.decode_names(raw::decode(&fm, &self.cpus, &self.cut, self.page_size))
    }

    /// magic, then pieces of (4-byte kind, 8-byte length, bytes)
    pub fn save(&self, path: &str) -> std::io::Result<()> {
        let mut f = std::io::BufWriter::new(fs::File::create(path)?);
        f.write_all(MAGIC)?;
        let mut piece = |k: &[u8; 4], b: &[u8]| -> std::io::Result<()> {
            f.write_all(k)?;
            f.write_all(&(b.len() as u64).to_le_bytes())?;
            f.write_all(b)
        };
        piece(b"page", &(self.page_size as u64).to_le_bytes())?;
        for t in &self.formats {
            piece(b"form", t.as_bytes())?;
        }
        for (c, cut) in self.cpus.iter().zip(&self.cut) {
            piece(if *cut { b"cpu+" } else { b"cpu " }, c)?;
        }
        for (t, p) in &self.names.tgid {
            piece(b"thrd", &(u64::from(*t) | u64::from(*p) << 32).to_le_bytes())?;
        }
        for (pid, p) in &self.names.process {
            piece(b"proc", format!("{pid}\0{}\0{}\0{}", p.parent, p.name, p.path.as_deref().unwrap_or("")).as_bytes())?;
        }
        f.flush()
    }

    pub fn load(b: &[u8]) -> Option<Shot> {
        let mut b = b.strip_prefix(MAGIC)?;
        let mut s = Shot { formats: vec![], page_size: 4096, cpus: vec![], cut: vec![], names: Names::default() };
        let u64le = |b: &[u8]| Some(u64::from_le_bytes(b.get(..8)?.try_into().ok()?));
        while b.len() >= 12 {
            let len = usize::try_from(u64le(&b[4..])?).ok()?;
            let body = b[12..].get(..len)?;
            match &b[..4] {
                b"page" => s.page_size = usize::try_from(u64le(body)?).ok().filter(|n| (64..=1 << 20).contains(n))?,
                b"form" => s.formats.push(String::from_utf8_lossy(body).into_owned()),
                k @ (b"cpu+" | b"cpu ") => {
                    s.cut.push(k == b"cpu+");
                    s.cpus.push(body.to_vec());
                }
                b"thrd" => {
                    let v = u64le(body)?;
                    s.names.tgid.insert(v as u32, (v >> 32) as u32);
                }
                b"proc" => {
                    let t = String::from_utf8_lossy(body);
                    let mut p = t.splitn(4, '\0');
                    let pid = p.next()?.parse().ok()?;
                    let parent = p.next()?.parse().ok()?;
                    let name = p.next()?.to_string();
                    let path = p.next().filter(|x| !x.is_empty()).map(str::to_string);
                    s.names.process.insert(pid, Process { name, path, parent });
                }
                _ => {}
            }
            b = &b[12 + len..];
        }
        Some(s)
    }
}
