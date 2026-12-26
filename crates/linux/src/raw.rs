//! Reads the kernel's own binary pages (`trace_pipe_raw`). Field positions come from the `format`
//! files, so another kernel version needs no other build. Never trusts a length it reads.
use crate::build::{Ctx, Ev, Names, Raw, DEAD};
use lagcam_core::model::*;
use std::collections::HashMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum K { Switch, Waking, Bio, Done, Issue, Fork, Exec, Packet, FileFault, Fault, IrqIn, IrqOut, SoftIn, SoftOut, SysIn, SysOut, Birth }

/// How one event lies in memory: its fields as (offset, size).
#[derive(Clone, Copy, Debug)]
pub struct Layout {
    k: K,
    f: [(u16, u16); 7],
    /// Bytes up to the end of our last field; shorter records are ignored.
    need: usize,
}

#[derive(Default)]
pub struct Formats {
    /// Indexed by event id.
    by_id: Vec<Option<Layout>>,
}

fn wants(name: &str) -> Option<(K, &'static [&'static str])> {
    Some(match name {
        "sched_switch" => (K::Switch, &["prev_pid", "prev_state", "next_pid", "next_prio", "prev_comm", "next_comm"]),
        "sched_waking" => (K::Waking, &["pid", "comm"]),
        "sched_wakeup_new" => (K::Birth, &["pid", "comm"]),
        "block_bio_queue" => (K::Bio, &["dev", "sector", "nr_sector", "rwbs", "comm"]),
        "block_rq_issue" => (K::Issue, &["dev", "sector", "nr_sector", "rwbs", "comm"]),
        "block_rq_complete" | "block_bio_complete" => (K::Done, &["dev", "sector", "nr_sector"]),
        "task_newtask" => (K::Fork, &["pid", "clone_flags", "comm"]),
        "sched_process_exec" => (K::Exec, &["filename"]),
        "netif_rx" => (K::Packet, &[]),
        "mm_filemap_fault" => (K::FileFault, &[]),
        "page_fault_user" => (K::Fault, &[]),
        "irq_handler_entry" => (K::IrqIn, &["irq", "name"]),
        "irq_handler_exit" => (K::IrqOut, &["irq"]),
        "softirq_entry" => (K::SoftIn, &["vec"]),
        "softirq_exit" => (K::SoftOut, &["vec"]),
        "sys_enter" => (K::SysIn, &["id"]),
        "sys_exit" => (K::SysOut, &[]),
        _ => return None,
    })
}

impl Formats {
    /// Adds one `format` file. `None` when it is not an event we can read.
    pub fn add(&mut self, text: &str) -> Option<()> {
        let part = |l: &str, k: &str| l.split(k).nth(1)?.split(';').next()?.trim().parse::<u16>().ok();
        let name = text.lines().find_map(|l| l.strip_prefix("name: "))?.trim();
        let id: u16 = text.lines().find_map(|l| l.strip_prefix("ID: "))?.trim().parse().ok()?;
        let (k, want) = wants(name)?;
        let mut all = HashMap::new();
        for l in text.lines().filter(|l| l.trim_start().starts_with("field:")) {
            let decl = l.split("field:").nth(1)?.split(';').next()?;
            // `char comm[16]` but also `__data_loc char[] name`: there the brackets belong to the type
            let field = if decl.contains("__data_loc") { decl } else { decl.split('[').next()? };
            all.insert(field.trim_end().rsplit([' ', '*']).next()?.to_string(), (part(l, "offset:")?, part(l, "size:")?));
        }
        let mut f = [(0, 0); 7];
        let mut need = 8;
        for (i, w) in want.iter().enumerate() {
            f[i] = *all.get(*w)?;
            need = need.max(usize::from(f[i].0) + usize::from(f[i].1));
        }
        let id = usize::from(id);
        if self.by_id.len() <= id {
            self.by_id.resize(id + 1, None);
        }
        self.by_id[id] = Some(Layout { k, f, need });
        Some(())
    }
    pub fn len(&self) -> usize {
        self.by_id.iter().flatten().count()
    }
}

fn u32_at(b: &[u8], o: usize) -> u32 {
    b.get(o..o.saturating_add(4)).map_or(0, |x| u32::from_le_bytes([x[0], x[1], x[2], x[3]]))
}
fn u64_at(b: &[u8], o: usize) -> u64 {
    u64::from(u32_at(b, o)) | u64::from(u32_at(b, o + 4)) << 32
}
fn cstr(b: &[u8]) -> String {
    let n = b.iter().position(|c| *c == 0).unwrap_or(b.len());
    String::from_utf8_lossy(&b[..n]).into_owned()
}

/// One record inside a page.
pub struct Rec<'a> {
    pub t: Ns,
    pub tid: Tid,
    flags: u8,
    l: &'a Layout,
    b: &'a [u8],
}

impl Rec<'_> {
    pub fn kind(&self) -> K {
        self.l.k
    }
    pub fn num(&self, i: usize) -> u64 {
        let (o, s) = self.l.f[i];
        match s {
            8 => u64_at(self.b, o.into()),
            2 => (u32_at(self.b, o.into()) & 0xffff).into(),
            _ => u32_at(self.b, o.into()).into(),
        }
    }
    fn bytes(&self, i: usize) -> &[u8] {
        let (o, s) = self.l.f[i];
        self.b.get(o.into()..usize::from(o) + usize::from(s)).unwrap_or(&[])
    }
    /// A string of changing length: the field holds its offset and size.
    fn long(&self, i: usize) -> String {
        let v = self.num(i) as usize;
        let from = v & 0xffff;
        cstr(self.b.get(from..from + (v >> 16 & 0xffff)).unwrap_or(&[]))
    }
    pub fn ctx(&self) -> Ctx {
        if self.flags & 0x48 != 0 { Ctx::Hard } else if self.flags & 0x10 != 0 { Ctx::Soft } else { Ctx::Thread }
    }
    pub fn event(&self) -> Ev {
        let n = |i| self.num(i) as u32;
        let write = |i| self.bytes(i).iter().take_while(|c| **c != 0).any(|c| matches!(c, b'W' | b'D'));
        match self.l.k {
            K::Switch => {
                let s = n(1) & 0xff;
                Ev::Switch { prev: n(0), next: n(2), state: if s & DEAD != 0 { DEAD } else { s }, next_prio: n(3) as i16 }
            }
            K::Waking => Ev::Wake { target: n(0) },
            K::Birth => Ev::Birth { target: n(0) },
            K::Bio => Ev::Bio { dev: n(0), sector: self.num(1), sectors: n(2), write: write(3) },
            K::Issue => Ev::Issue { dev: n(0), sector: self.num(1), sectors: n(2), write: write(3) },
            K::Done => Ev::Done { dev: n(0), sector: self.num(1), sectors: n(2) },
            K::Fork => Ev::Fork { child: n(0), thread: self.num(1) & 0x10000 != 0 },
            K::Exec => Ev::Exec { path: self.long(0) },
            K::Packet => Ev::LocalPacket,
            K::Fault => Ev::Fault { file: false },
            K::FileFault => Ev::Fault { file: true },
            K::IrqIn => Ev::IrqIn { irq: n(0) as i32, name: self.long(1) },
            K::IrqOut => Ev::IrqOut { irq: n(0) as i32 },
            K::SoftIn => Ev::SoftIn { vec: n(0) },
            K::SoftOut => Ev::SoftOut { vec: n(0) },
            K::SysIn => Ev::SysIn { nr: self.num(0) as i64 },
            K::SysOut => Ev::SysOut,
        }
    }
}

/// Walks one page. Returns how many events the kernel says it lost just before this page.
pub fn page<'a>(p: &'a [u8], fm: &'a Formats, mut each: impl FnMut(Rec<'a>)) -> u64 {
    if p.len() < 16 {
        return 0;
    }
    let mut t = u64_at(p, 0);
    let commit = u64_at(p, 8);
    let end = (16 + (commit & 0x3fff_ffff) as usize).min(p.len());
    let missed = if commit & 1 << 31 == 0 { 0 } else if commit & 1 << 30 != 0 { u64_at(p, end).max(1) } else { 1 };
    let mut i = 16;
    while i + 4 <= end {
        let h = u32_at(p, i);
        let (kind, delta) = (h & 31, u64::from(h >> 5));
        let (head, len) = match kind {
            29 if delta == 0 => break,
            0 | 29 => (8, u32_at(p, i + 4) as usize + 4),
            30 => {
                t = t.wrapping_add(delta + (u64::from(u32_at(p, i + 4)) << 27));
                i += 8;
                continue;
            }
            31 => {
                t = (t & !((1 << 59) - 1)) | (delta + (u64::from(u32_at(p, i + 4)) << 27));
                i += 8;
                continue;
            }
            n => (4, n as usize * 4 + 4),
        };
        if len < 8 || len > end - i {
            break;
        }
        let b = &p[i + head..i + len];
        i += len;
        if kind == 29 {
            continue; // written, then thrown away by a filter
        }
        t = t.wrapping_add(delta);
        if let Some(Some(l)) = fm.by_id.get((u32_at(b, 0) & 0xffff) as usize) {
            if b.len() >= l.need {
                each(Rec { t, tid: u32_at(b, 4), flags: b[2], l, b });
            }
        }
    }
    missed
}

/// Thread names inside the events, kept as the raw 16 bytes until the end: far fewer allocations.
#[derive(Default)]
struct Comms(HashMap<Tid, [u8; 16]>);

impl Comms {
    fn put(&mut self, tid: Tid, b: &[u8]) {
        if let (true, Ok(a)) = (tid != 0, b.try_into()) {
            self.0.insert(tid, a);
        }
    }
    fn note(&mut self, r: &Rec) {
        match r.l.k {
            K::Switch => {
                self.put(r.num(0) as Tid, r.bytes(4));
                self.put(r.num(2) as Tid, r.bytes(5));
            }
            K::Waking | K::Birth => self.put(r.num(0) as Tid, r.bytes(1)),
            K::Bio => self.put(r.tid, r.bytes(4)),
            K::Fork => self.put(r.num(0) as Tid, r.bytes(2)),
            _ => {}
        }
    }
}

pub struct Decoded {
    pub raw: Vec<Raw>,
    pub names: Names,
    pub lost: u64,
    pub complete_from: Ns,
}

/// All pages of all processors. `cut[cpu]`: that processor's older events were overwritten.
pub fn decode(fm: &Formats, cpus: &[Vec<u8>], cut: &[bool], page_size: usize) -> Decoded {
    let mut raw = Vec::with_capacity(cpus.iter().map(Vec::len).sum::<usize>() / 48);
    let (mut lost, mut complete_from) = (0, 0);
    let mut comms = Comms::default();
    for (cpu, data) in cpus.iter().enumerate() {
        let mut first = None;
        for (n, p) in data.chunks_exact(page_size.max(64)).enumerate() {
            let missed = page(p, fm, |r| {
                first.get_or_insert(r.t);
                comms.note(&r);
                raw.push(Raw { t: r.t, cpu: cpu as u16, tid: r.tid, ctx: r.ctx(), ev: r.event() });
            });
            // a gap before the first page is only the normal overwriting of old events
            if n > 0 {
                lost += missed;
            }
        }
        if cut.get(cpu) == Some(&true) {
            complete_from = complete_from.max(first.unwrap_or(0));
        }
    }
    let names = Names { comm: comms.0.into_iter().map(|(t, b)| (t, cstr(&b))).collect(), ..Default::default() };
    Decoded { raw, names, lost, complete_from }
}
