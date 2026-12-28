//! The container: buffers, event headers, and all events of a file in time order.
use crate::xpress::unpack;
use std::borrow::Cow;
use std::cmp::Reverse;
use std::collections::BinaryHeap;

/// Size of the header in front of every buffer (WMI_BUFFER_HEADER).
const BUF: usize = 72;
/// Windows allows buffers up to 16 MB.
const MAX_BUFFER: usize = 16 << 20;
/// Real recordings pack to about a quarter; a claim beyond this is damage, not data.
const MAX_RATIO: usize = 32;
/// Time never runs backwards inside a buffer (none of 1.2 million events in real recordings).
/// An event this many ticks older than the start of its buffer is a leftover from the
/// buffer's last use, in space that was taken but not filled when the buffer was saved.
const LEFTOVER: u64 = 1_000_000;
/// No buffer covers more ticks than this (a day and more at 10 MHz).
const LONGEST: u64 = 1 << 40;
/// `Event::hook` of events that are not kernel events.
pub const NO_HOOK: u16 = 0xffff;
/// `Event::tid` when the header does not say.
pub const NO_TID: u32 = u32::MAX;

pub fn u16_at(b: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(b.get(at..)?.get(..2)?.try_into().ok()?))
}
pub fn u32_at(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(at..)?.get(..4)?.try_into().ok()?))
}
pub fn u64_at(b: &[u8], at: usize) -> Option<u64> {
    Some(u64::from_le_bytes(b.get(at..)?.get(..8)?.try_into().ok()?))
}

#[derive(Clone, Copy, Debug)]
pub struct Event<'a> {
    pub ts: u64,
    /// Thread in the header, `NO_TID` when the header has none.
    pub tid: u32,
    pub cpu: u16,
    /// Kernel event: group in the high byte, type in the low byte.
    pub hook: u16,
    pub version: u8,
    /// Pointers in the payload are 8 bytes, not 4.
    pub wide: bool,
    /// TRACE_HEADER_TYPE_*.
    pub header: u8,
    pub provider: Option<[u8; 16]>,
    /// Event id (new style) or opcode (old style) of events that are not kernel events.
    pub id: u16,
    pub data: &'a [u8],
}

/// Old-style names of the kernel's event groups, as they appear when a kernel event was
/// written with a full header: first four bytes of the GUID as a number, and the group.
const GROUPS: [(u32, u8); 9] = [
    (0x68fdd900, 0x00),
    (0x3d6fa8d4, 0x01),
    (0x3d6fa8d3, 0x02),
    (0x3d6fa8d0, 0x03),
    (0x90cbdc39, 0x04),
    (0x3d6fa8d1, 0x05),
    (0x01853a65, 0x0b),
    (0xce1dbfb4, 0x0f),
    (0x2cb15d1d, 0x14),
];

fn group_of(guid: &[u8; 16]) -> Option<u8> {
    let first = u32_at(guid, 0)?;
    GROUPS.iter().find(|g| g.0 == first).map(|g| g.1)
}

/// Reads the event at `at` and says where the next one starts. None = no event here.
pub fn event(b: &[u8], at: usize, cpu: u16) -> Option<(Event<'_>, usize)> {
    let h = b.get(at..)?;
    let marker = u32_at(h, 0)?;
    let (kind, flags) = ((marker >> 16) as u8, (marker >> 24) as u8);
    let first = marker as u16;
    if flags & 0x80 == 0 || marker == u32::MAX {
        return None;
    }
    let mut e = Event { ts: 0, tid: NO_TID, cpu, hook: NO_HOOK, version: 0, wide: true, header: kind, provider: None, id: 0, data: &[] };
    let (size, head) = match (flags & 0x40 != 0, kind) {
        // SYSTEM (1, 2), COMPACT (3, 4), PERFINFO (16, 17)
        (true, 1..=4 | 16 | 17) => {
            e.version = first as u8;
            e.hook = u16_at(h, 6)?;
            let head = if kind >= 16 {
                e.ts = u64_at(h, 8)?;
                e.wide = kind == 17;
                16
            } else {
                e.tid = u32_at(h, 8)?;
                e.ts = u64_at(h, 16)?;
                e.wide = kind & 1 == 0;
                if kind <= 2 {
                    32
                } else {
                    24
                }
            };
            (u16_at(h, 4)? as usize, head)
        }
        // FULL (10, 20), INSTANCE (11, 21), EVENT_HEADER (18, 19)
        (true, 10 | 11 | 18..=21) => {
            e.tid = u32_at(h, 8)?;
            e.ts = u64_at(h, 16)?;
            e.wide = kind >= 19;
            let (mut old, mut head) = (true, 48);
            match kind {
                18 | 19 => {
                    let more = u16_at(h, 4)?;
                    // Classic event in a new-style header, without extra items before the payload.
                    old = more & 0x101 == 0x100;
                    e.id = if old { *h.get(45)? as u16 } else { u16_at(h, 40)? };
                    e.version = *h.get(42)?;
                    head = 80;
                }
                _ => {
                    e.id = *h.get(4)? as u16;
                    e.version = u16_at(h, 6)? as u8;
                }
            }
            if kind == 11 || kind == 21 {
                head = 56; // has a handle instead of the name of the provider
            } else {
                e.provider = Some(h.get(24..40)?.try_into().ok()?);
            }
            if let (true, Some(g)) = (old, e.provider.as_ref().and_then(group_of)) {
                e.hook = (g as u16) << 8 | (e.id & 0xff);
            }
            (first as usize, head)
        }
        // Debug messages and the rest: only the size is needed to step over them.
        _ => (first as usize, 8),
    };
    e.data = h.get(head..size)?;
    // Every event starts on a multiple of eight.
    Some((e, at + ((size + 7) & !7)))
}

/// One buffer of the file, not read yet.
#[derive(Clone, Debug)]
pub struct Buffer {
    at: usize,
    /// Bytes in the file, header included.
    size: usize,
    /// Bytes in use after unpacking, header included.
    used: usize,
    packed: bool,
    pub cpu: u16,
    /// Running number, counted over all buffers of a recording.
    pub number: u64,
    /// Time of its first event.
    pub first: u64,
    /// Windows says it could not record something into this buffer.
    pub lossy: bool,
}

struct Head {
    size: usize,
    used: usize,
    packed: bool,
    cpu: u16,
    seq: u64,
    lossy: bool,
}

fn head(b: &[u8], at: usize) -> Option<Head> {
    let h = b.get(at..)?.get(..BUF)?;
    let size = u32_at(h, 0)? as usize;
    let flags = u16_at(h, 52)?;
    if !(BUF..=MAX_BUFFER).contains(&size) || flags > 0xff || u16_at(h, 54)? > 15 {
        return None;
    }
    let packed = flags & 0x40 != 0;
    let limit = if packed { size.saturating_mul(MAX_RATIO).min(MAX_BUFFER) } else { size };
    // Offset, SavedOffset, CurrentOffset: which one is filled in depends on how the buffer
    // came to disk; CurrentOffset may run past the end of a full buffer.
    let used = [48, 4, 8].iter().filter_map(|&o| u32_at(h, o)).map(|v| v as usize).find(|v| (BUF..=limit).contains(v));
    Some(Head {
        size,
        used: used.unwrap_or(limit),
        packed,
        // Windows 8 and later: 16 bits (PROC_INDEX flag); before: 8 bits and the alignment.
        cpu: if flags & 0x20 != 0 { u16_at(h, 40)? } else { h[40] as u16 },
        seq: u64_at(h, 24)?,
        lossy: flags & 6 != 0,
    })
}

pub struct File<'a> {
    bytes: &'a [u8],
    /// Oldest first.
    pub buffers: Vec<Buffer>,
    /// All that lie in the file, empty ones and copies too.
    pub found: u64,
    /// Damaged stretches and their size.
    pub damaged: u64,
    pub skipped: u64,
    pub packed: u32,
}

impl<'a> File<'a> {
    /// None = not a recording, or nothing readable in it.
    pub fn open(bytes: &'a [u8]) -> Option<File<'a>> {
        let mut f = File { bytes, buffers: vec![], found: 0, damaged: 0, skipped: 0, packed: 0 };
        let step = head(bytes, 0)?.size;
        let mut seen: Vec<(u64, u16, usize)> = vec![];
        let (mut at, mut lost_at) = (0, None);
        while at + BUF <= bytes.len() {
            let Some(h) = head(bytes, at).filter(|h| lost_at.is_none() || (at % step == 0 && h.size == step && !h.packed) || is_buffer(bytes, at, h)) else {
                // Damaged header: look for the next one. Packed buffers can start anywhere.
                lost_at.get_or_insert(at);
                at += 1;
                continue;
            };
            if let Some(from) = lost_at.take() {
                f.damaged += 1;
                f.skipped += (at - from) as u64;
            }
            let size = h.size.min(bytes.len() - at);
            f.damaged += (size < h.size) as u64; // cut off
            f.packed += h.packed as u32;
            let raw = &bytes[at..at + size];
            let mut few = vec![];
            let start = if h.packed {
                few.resize(BUF, 0);
                unpack(&raw[BUF..], 96, &mut few);
                &few[..]
            } else {
                raw
            };
            let mut first = first_time(start);
            if first.is_none() && !h.packed {
                // A hole at the start: the buffer begins with the first event behind it.
                let raw = &raw[..h.used.min(size)];
                first = resume(raw, BUF, 0).and_then(|at| event(raw, at, 0)).map(|(e, _)| e.ts);
            }
            if let Some(first) = first {
                seen.push((h.seq, h.cpu, f.buffers.len()));
                f.buffers.push(Buffer { at, size, used: h.used, packed: h.packed, cpu: h.cpu, number: h.seq, first, lossy: h.lossy });
            } else if h.used > BUF && (h.packed || start.get(BUF..BUF + 4).is_some_and(not_filler)) {
                f.damaged += 1;
                f.skipped += size as u64;
            }
            f.found += 1;
            at += size;
        }
        if let Some(from) = lost_at {
            f.damaged += 1;
            f.skipped += (bytes.len() - from) as u64;
        }
        f.drop_copies(seen);
        f.buffers.sort_by_key(|b| b.first);
        (!f.buffers.is_empty()).then_some(f)
    }

    /// The same buffer twice (a ring written out while it turned): keep the fuller copy.
    fn drop_copies(&mut self, mut seen: Vec<(u64, u16, usize)>) {
        seen.sort_unstable();
        for w in seen.windows(2) {
            let (a, b) = (w[0].2, w[1].2);
            if w[0].0 != 0 && (w[0].0, w[0].1) == (w[1].0, w[1].1) && self.buffers[a].first == self.buffers[b].first {
                let less = if self.buffers[a].used > self.buffers[b].used { b } else { a };
                self.buffers[less].used = 0;
            }
        }
        self.buffers.retain(|b| b.used > 0);
    }

    /// Calls `f` with the logfile header event, if there is one near the start of a buffer.
    pub fn first_header(&self, mut f: impl FnMut(Event<'_>)) {
        for b in &self.buffers {
            let data = self.load(b);
            if let Some((e, _)) = event(&data, BUF, b.cpu).filter(|(e, _)| e.hook == 0) {
                return f(e);
            }
        }
    }

    fn load(&self, b: &Buffer) -> Cow<'a, [u8]> {
        let raw = &self.bytes[b.at..b.at + b.size];
        if !b.packed {
            return Cow::Borrowed(&raw[..b.used.min(raw.len())]);
        }
        let mut v = Vec::with_capacity(b.used);
        v.extend_from_slice(&raw[..BUF]);
        unpack(&raw[BUF..], b.used - BUF, &mut v);
        Cow::Owned(v)
    }

    /// How many events satisfy `want`, in buffers that are not packed.
    pub fn count(&self, want: impl Fn(u16) -> bool) -> usize {
        let mut n = 0;
        for b in self.buffers.iter().filter(|b| !b.packed) {
            let (data, mut at) = (self.load(b), BUF);
            while let Some((e, next)) = event(&data, at, 0) {
                n += want(e.hook) as usize;
                at = next;
            }
        }
        n
    }

    /// All events, oldest first as far as the buffers allow: events of one buffer keep their
    /// order. The second argument is the payload again if it lives as long as the file.
    pub fn each(&mut self, mut f: impl FnMut(Event<'_>, Option<&'a [u8]>)) {
        struct Open<'a> {
            data: Cow<'a, [u8]>,
            at: usize,
            cpu: u16,
            first: u64,
        }
        // Buffers are opened when their time has come, so only overlapping ones are in memory.
        let (mut open, mut free): (Vec<Open<'a>>, Vec<usize>) = (vec![], vec![]);
        let mut heap: BinaryHeap<Reverse<(u64, usize)>> = BinaryHeap::new();
        let mut waiting = 0;
        loop {
            while let Some(b) = self.buffers.get(waiting) {
                if heap.peek().is_some_and(|Reverse((t, _))| *t < b.first) {
                    break;
                }
                let o = Open { data: self.load(b), at: BUF, cpu: b.cpu, first: b.first };
                let slot = free.pop().unwrap_or(open.len());
                heap.push(Reverse((b.first, slot)));
                if slot < open.len() {
                    open[slot] = o;
                } else {
                    open.push(o);
                }
                waiting += 1;
            }
            let Some(Reverse((_, slot))) = heap.pop() else { return };
            let until = heap.peek().map_or(u64::MAX, |r| r.0 .0);
            let until = until.min(self.buffers.get(waiting).map_or(u64::MAX, |b| b.first));
            let o = &mut open[slot];
            // Stay in this buffer until another one has something older.
            loop {
                let next = match &o.data {
                    Cow::Borrowed(d) => event(d, o.at, o.cpu).map(|(e, n)| (e, Some(e.data), n)),
                    Cow::Owned(d) => event(d, o.at, o.cpu).map(|(e, n)| (e, None, n)),
                };
                let Some((e, still, next)) = next else {
                    // Between the last event and the end there is nothing or filler. Anything
                    // else is damage, or space that was taken but not filled yet.
                    let more = resume(&o.data, o.at, o.first);
                    if more.is_some() || o.data.get(o.at..o.at + 4).is_some_and(not_filler) {
                        let to = more.unwrap_or(o.data.len());
                        self.damaged += 1;
                        self.skipped += (to - o.at) as u64;
                    }
                    if let Some(at) = more {
                        o.at = at;
                        continue;
                    }
                    o.data = Cow::Borrowed(&[]);
                    free.push(slot);
                    break;
                };
                if e.ts > until {
                    heap.push(Reverse((e.ts, slot)));
                    break;
                }
                if e.hook != NO_HOOK && (e.ts.saturating_add(LEFTOVER) < o.first || e.ts > o.first.saturating_add(LONGEST)) {
                    self.damaged += 1;
                    self.skipped += (next - o.at) as u64;
                } else {
                    f(e, still);
                }
                o.at = next;
            }
        }
    }
}

/// Not every plausible header is one: an event must follow it, and another header its data.
fn is_buffer(b: &[u8], at: usize, h: &Head) -> bool {
    let end = at + h.size;
    // Windows makes buffers in whole kilobytes; only packing gives other sizes.
    if !h.packed && h.size % 1024 != 0 {
        return false;
    }
    if end != b.len() && head(b, end).is_none() {
        return false;
    }
    let mut few = vec![];
    let start = if h.packed {
        unpack(&b[at + BUF..], 8, &mut few);
        &few[..]
    } else {
        &b[at + BUF..]
    };
    start.len() >= 8 && is_event(start)
}

/// The first bytes of an event of a kind we know.
fn is_event(b: &[u8]) -> bool {
    b[3] == 0xc0 && matches!(b[2], 1..=4 | 10 | 11 | 16..=21)
}

/// The next place behind `at` that looks like an event of the same buffer.
fn resume(b: &[u8], at: usize, first: u64) -> Option<usize> {
    let end = first.saturating_add(LONGEST);
    (at + 8..b.len().saturating_sub(15)).step_by(8).find(|&at| {
        is_event(&b[at..]) && event(b, at, 0).is_some_and(|(e, _)| e.ts >= first.max(1) && (first == 0 || e.ts <= end))
    })
}

fn not_filler(b: &[u8]) -> bool {
    b != [0xff; 4] && b != [0; 4]
}

fn first_time(b: &[u8]) -> Option<u64> {
    // The payload may be cut off here, so read the time without looking at the size.
    let h = b.get(BUF..)?;
    let marker = u32_at(h, 0)?;
    if marker >> 31 == 0 || marker == u32::MAX {
        return None;
    }
    match (marker >> 16) as u8 {
        16 | 17 => u64_at(h, 8),
        1..=4 | 10 | 11 | 18..=21 => u64_at(h, 16),
        _ => Some(0),
    }
}
