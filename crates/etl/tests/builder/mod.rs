//! Makes small .etl files for tests. Written from the layouts in docs/ETL.md, on purpose
//! without using any code of the reader.
#![allow(dead_code)]

/// One buffer being filled.
pub struct Buf {
    pub cpu: u16,
    pub seq: u64,
    pub wide: bool,
    /// Buffer flags: 0x20 processor number in 16 bits, 0x40 packed, 2 and 4 something was lost.
    pub flags: u16,
    /// Claimed end of the data; None = the truth.
    pub used: Option<u32>,
    pub events: Vec<u8>,
}

pub struct Etl {
    pub wide: bool,
    pub size: usize,
    pub cpus: u32,
    /// 1 performance counter, 2 system time, 3 processor cycles.
    pub clock: u32,
    pub freq: u64,
    pub mhz: u32,
    pub events_lost: u32,
    pub buffers_lost: u32,
    pub header_time: u64,
    pub bufs: Vec<Buf>,
}

/// Payload writer.
#[derive(Clone)]
pub struct P {
    pub wide: bool,
    pub b: Vec<u8>,
}

impl P {
    pub fn u8(mut self, v: u8) -> P {
        self.b.push(v);
        self
    }
    pub fn u32(mut self, v: u32) -> P {
        self.b.extend(v.to_le_bytes());
        self
    }
    pub fn u64(mut self, v: u64) -> P {
        self.b.extend(v.to_le_bytes());
        self
    }
    pub fn ptr(self, v: u64) -> P {
        if self.wide {
            self.u64(v)
        } else {
            self.u32(v as u32)
        }
    }
    pub fn raw(mut self, v: &[u8]) -> P {
        self.b.extend(v);
        self
    }
    /// UTF-16 with its terminator.
    pub fn text(mut self, s: &str) -> P {
        for u in s.encode_utf16().chain([0]) {
            self.b.extend(u.to_le_bytes());
        }
        self
    }
}

impl Buf {
    pub fn p(&self) -> P {
        P { wide: self.wide, b: vec![] }
    }

    fn put(&mut self, mut head: Vec<u8>, size_at: usize, payload: &[u8]) {
        head.extend(payload);
        let n = head.len() as u16;
        head[size_at..size_at + 2].copy_from_slice(&n.to_le_bytes());
        head.resize(head.len().next_multiple_of(8), 0);
        self.events.extend(head);
    }

    /// PERFINFO header: no thread.
    pub fn perf(&mut self, ts: u64, hook: u16, version: u8, d: P) {
        let mut h = vec![version, 0, 16 + self.wide as u8, 0xc0, 0, 0];
        h.extend(hook.to_le_bytes());
        h.extend(ts.to_le_bytes());
        self.put(h, 4, &d.b);
    }

    /// SYSTEM header (`compact` = without processor times).
    pub fn system(&mut self, ts: u64, hook: u16, version: u8, tid: u32, compact: bool, d: P) {
        let mut h = vec![version, 0, 1 + self.wide as u8 + 2 * compact as u8, 0xc0, 0, 0];
        h.extend(hook.to_le_bytes());
        h.extend(tid.to_le_bytes());
        h.extend(77u32.to_le_bytes());
        h.extend(ts.to_le_bytes());
        h.extend(vec![0; if compact { 0 } else { 8 }]);
        self.put(h, 4, &d.b);
    }

    /// Old-style header with the name of the provider; `instance` = the kind without it.
    pub fn full(&mut self, ts: u64, guid: [u8; 16], opcode: u8, version: u8, tid: u32, instance: bool, d: P) {
        let kind = if self.wide { 20 } else { 10 } + instance as u8;
        let mut h = vec![0, 0, kind, 0xc0, opcode, 0, version, 0];
        h.extend(tid.to_le_bytes());
        h.extend(77u32.to_le_bytes());
        h.extend(ts.to_le_bytes());
        if instance {
            h.extend([0; 32]);
        } else {
            h.extend(guid);
            h.extend([0; 8]);
        }
        self.put(h, 0, &d.b);
    }

    /// EVENT_HEADER; `classic` = an old-style event in it.
    pub fn new_style(&mut self, ts: u64, guid: [u8; 16], id: u16, opcode: u8, version: u8, classic: bool, d: P) {
        let mut h = vec![0, 0, 18 + self.wide as u8, 0xc0];
        h.extend((if classic { 0x140u16 } else { 0x40 }).to_le_bytes());
        h.extend([0; 2]);
        h.extend(5u32.to_le_bytes());
        h.extend(77u32.to_le_bytes());
        h.extend(ts.to_le_bytes());
        h.extend(guid);
        h.extend(id.to_le_bytes());
        h.extend([version, 0, 4, opcode, 0, 0]);
        h.extend([0; 8 + 8 + 16]);
        self.put(h, 0, &d.b);
    }

    /// A debug message: flags 0x90, the size first, the rest is of no interest.
    pub fn message(&mut self, len: usize) {
        self.put(vec![0, 0, 3, 0x90], 0, &vec![0xab; len]);
    }

    pub fn switch(&mut self, ts: u64, prev: u32, next: u32, state: u8, reason: u8) {
        let d = self.p().u32(next).u32(prev).raw(&[9, 8, 0, 0, reason, 1, state, 0]).u32(3).u32(0);
        self.perf(ts, 0x0524, 4, d);
    }
    pub fn ready(&mut self, ts: u64, tid: u32, flags: u8) {
        self.raised(ts, tid, flags, 0);
    }
    /// `by`: how much the priority is raised: 1 after a disk request, 2 after an answer of the network.
    pub fn raised(&mut self, ts: u64, tid: u32, flags: u8, by: u8) {
        let d = self.p().u32(tid).raw(&[1, by, flags, 0]);
        self.perf(ts, 0x0532, 2, d);
    }
    /// Where a thread was at the moment `of` (a switch or a sample). Windows writes it a little later.
    pub fn stack(&mut self, ts: u64, of: u64, pid: u32, tid: u32, addresses: &[u64]) {
        let d = addresses.iter().fold(self.p().u64(of).u32(pid).u32(tid), |d, a| d.u64(*a));
        self.perf(ts, 0x1820, 2, d);
    }
    pub fn sample(&mut self, ts: u64, address: u64, tid: u32) {
        let d = self.p().ptr(address).u32(tid).u32(1);
        self.perf(ts, 0x0f2e, 2, d);
    }
    /// A thread wants to open a file, and Windows' answer.
    pub fn open(&mut self, ts: u64, irp: u64, tid: u32, path: &str) {
        let d = self.p().ptr(irp).ptr(0xffff_a00d).u32(tid).u32(0x20).u32(0x80).u32(7).text(path);
        self.perf(ts, 0x0440, 3, d);
    }
    /// `to` is the name the file shall get; `class` 10 the old way, 65 the new one.
    pub fn rename(&mut self, ts: u64, irp: u64, tid: u32, class: u32, to: &str) {
        let d = self.p().ptr(irp).ptr(0xffff_a00d).ptr(0xffff_a00e).ptr(0).u32(tid).u32(class).text(to);
        self.perf(ts, 0x0450, 3, d);
    }
    pub fn opened(&mut self, ts: u64, irp: u64, status: u32) {
        let d = self.p().ptr(irp).ptr(0).u32(status).u32(0);
        self.perf(ts, 0x044c, 3, d);
    }
    /// `kind` 0 read, 1 write, 5 flush.
    pub fn io_init(&mut self, ts: u64, kind: u16, irp: u64, tid: u32) {
        let hook = if kind == 5 { 0x010f } else { 0x010c + kind };
        let d = self.p().ptr(irp).u32(tid);
        self.perf(ts, hook, 3, d);
    }
    pub fn io_done(&mut self, ts: u64, kind: u16, disk: u32, bytes: u32, file: u64, irp: u64, took: u64, tid: u32) {
        let d = self.p().u32(disk).u32(0);
        if kind == 5 {
            let d = d.u64(took).ptr(irp).u32(tid);
            self.perf(ts, 0x010e, 3, d);
        } else {
            let d = d.u32(bytes).u32(0).u64(4096).ptr(file).ptr(irp).u64(took).u32(tid);
            self.perf(ts, 0x010a + kind, 3, d);
        }
    }
    pub fn hard_fault(&mut self, ts: u64, from: u64, file: u64, tid: u32) {
        let d = self.p().u64(from).u64(0).ptr(0x1000).ptr(file).u32(tid).u32(4096);
        self.perf(ts, 0x0220, 3, d);
    }
    /// `opcode` 66 threaded, 68 normal, 69 timer routine; 67 and 50 interrupt.
    pub fn routine(&mut self, ts: u64, opcode: u16, from: u64, address: u64) {
        let mut d = self.p().u64(from).ptr(address);
        if opcode == 67 || opcode == 50 {
            d = d.raw(&[1, 0x51, 0, 0]);
        }
        self.perf(ts, 0x0f00 + opcode, 2, d);
    }
    /// The running thread sets the timer that ends its own wait.
    pub fn limit(&mut self, ts: u64, timer: u64) {
        let d = self.p().u64(ts + 9).ptr(timer).raw(&[0, 0, 1, 0, 0, 0, 0, 0]);
        self.perf(ts, 0x0f54, 3, d);
    }
    /// A round of expired timers begins (the kernel's own timers).
    pub fn timers(&mut self, ts: u64) {
        let d = self.p().u64(ts);
        self.perf(ts, 0x0f50, 3, d);
    }
    pub fn expired(&mut self, ts: u64, timer: u64) {
        let d = self.p().u64(ts).ptr(timer).ptr(0).raw(&[0; 8]);
        self.perf(ts, 0x0f51, 3, d);
    }
    /// The newer kind of timer, always an object.
    pub fn expired2(&mut self, ts: u64, timer: u64) {
        let d = self.p().u64(ts).u64(ts).u64(0).ptr(timer).ptr(0).ptr(0).raw(&[8, 0, 0, 0, 0, 0, 0, 0]);
        self.perf(ts, 0x0f69, 3, d);
    }
    /// Network data arrived for a process.
    pub fn received(&mut self, ts: u64, udp: bool, pid: u32) {
        self.arrived(ts, if udp { 0x080b } else { 0x060b }, pid, &[93, 184, 215, 14], &[10, 0, 0, 5]);
    }
    /// `hook` 0x060b data, 0x060c connected, 0x061b and 0x061c with long addresses.
    pub fn arrived(&mut self, ts: u64, hook: u16, pid: u32, from: &[u8], to: &[u8]) {
        let d = self.p().u32(pid).u32(100).raw(from).raw(to).raw(&[0, 80, 200, 0]).u32(0).ptr(0);
        self.perf(ts, hook, 2, d);
    }
    /// `opcode` 0 name, 32 create, 35 delete, 36 rundown.
    pub fn file(&mut self, ts: u64, opcode: u16, key: u64, name: &str) {
        let d = self.p().ptr(key).text(name);
        self.perf(ts, 0x0400 + opcode, 2, d);
    }
    pub fn thread(&mut self, ts: u64, opcode: u16, pid: u32, tid: u32, name: &str) {
        let mut d = self.p().u32(pid).u32(tid);
        for _ in 0..7 {
            d = d.ptr(0x1000);
        }
        let d = d.u32(0).raw(&[8, 5, 2, 0]).text(name);
        self.system(ts, 0x0500 + opcode, 4, 1, false, d);
    }
    pub fn process(&mut self, ts: u64, opcode: u16, pid: u32, parent: u32, name: &str, command: &str) {
        let english = |u: u16| match u {
            0..=0xff => vec![u as u8],
            0x201c | 0x201d => vec![(u - 0x201c) as u8 + 0x93],
            0x142 => vec![b'l'],
            _ => vec![b'?'],
        };
        self.process_in(ts, opcode, pid, parent, name, command, &english);
    }
    /// Long names are written in the code page of the computer: these bytes for each UTF-16 unit.
    #[allow(clippy::too_many_arguments)]
    pub fn process_in(&mut self, ts: u64, opcode: u16, pid: u32, parent: u32, name: &str, command: &str, page: &dyn Fn(u16) -> Vec<u8>) {
        let short = if name.encode_utf16().count() > 14 { name.encode_utf16().flat_map(page).collect() } else { low_bytes(name) };
        let mut d = self.p().ptr(0xffff_a00c).u32(pid).u32(parent).u32(1).u32(0).ptr(0x1ab000).u32(0);
        d = d.ptr(0xffff_a00c).ptr(0).raw(&[1, 2, 0, 0, 0, 0, 0, 5]).u32(21).u32(500);
        let d = d.raw(&short).u8(0).text(command).text("").text("");
        self.system(ts, 0x0300 + opcode, 4, 1, false, d);
    }
    /// `hook` 0x030a load, 0x1402 unload, 0x1403 and 0x1404 lists at start and end.
    pub fn image(&mut self, ts: u64, hook: u16, pid: u32, base: u64, size: u64, name: &str) {
        let d = self.p().ptr(base).ptr(size).u32(pid).u32(0).u32(0).u32(0).ptr(base).raw(&[0; 16]).text(name);
        self.perf(ts, hook, 3, d);
    }
}

impl Default for Etl {
    fn default() -> Etl {
        Etl { wide: true, size: 4096, cpus: 2, clock: 1, freq: 10_000_000, mhz: 3000, events_lost: 0, buffers_lost: 0, header_time: 1000, bufs: vec![] }
    }
}

impl Etl {
    pub fn buf(&mut self, cpu: u16, fill: impl FnOnce(&mut Buf)) -> &mut Buf {
        let seq = self.bufs.len() as u64 + 1;
        self.bufs.push(Buf { cpu, seq, wide: self.wide, flags: 0x20, used: None, events: vec![] });
        let b = self.bufs.last_mut().unwrap();
        fill(b);
        b
    }

    fn header(&self) -> Buf {
        let mut b = Buf { cpu: 0, seq: 0, wide: self.wide, flags: 1, used: None, events: vec![] };
        let mut d = b.p().u32(self.size as u32).u32(0x0501000a).u32(19045).u32(self.cpus).u64(0).u32(156_250).u32(0).u32(0x400).u32(self.bufs.len() as u32 + 1);
        d = d.u32(1).u32(if self.wide { 8 } else { 4 }).u32(self.events_lost).u32(self.mhz);
        d = d.ptr(0).ptr(0).raw(&[0; 172 + 4]);
        d = d.u64(0).u64(self.freq).u64(0).u32(self.clock).u32(self.buffers_lost).text("test").text("test.etl");
        b.system(self.header_time, 0, 2, 1, false, d);
        b
    }

    pub fn bytes(&self) -> Vec<u8> {
        let mut out = write(&self.header(), self.size, 4);
        for b in &self.bufs {
            out.extend(write(b, self.size, 0));
        }
        out
    }
}

fn write(b: &Buf, size: usize, kind: u16) -> Vec<u8> {
    let used = b.used.unwrap_or(72 + b.events.len() as u32);
    let mut data = b.events.clone();
    let mut size = size;
    if b.flags & 0x40 != 0 {
        // The simplest valid packing: 32 plain bytes after every word of flags.
        data = data.chunks(32).flat_map(|c| [&[0; 4], c].concat()).collect();
        size = 72 + data.len();
    } else {
        assert!(72 + data.len() <= size, "too much for one buffer");
        data.resize(size - 72, 0xff);
    }
    let mut h = vec![];
    h.extend((size as u32).to_le_bytes());
    h.extend(used.to_le_bytes());
    h.extend((used + 65536).to_le_bytes()); // may run past the end
    h.extend([0; 4 + 8]);
    h.extend(b.seq.to_le_bytes());
    h.extend([0; 8]);
    if b.flags & 0x20 != 0 {
        h.extend(b.cpu.to_le_bytes());
    } else {
        h.extend([b.cpu as u8, 8]);
    }
    h.extend([12, 0]);
    h.extend(3u32.to_le_bytes());
    h.extend(used.to_le_bytes());
    h.extend(b.flags.to_le_bytes());
    h.extend(kind.to_le_bytes());
    h.extend([0; 16]);
    h.extend(data);
    h
}

/// What Windows makes of a file name in a process event.
fn low_bytes(name: &str) -> Vec<u8> {
    name.encode_utf16().map(|u| u as u8).take_while(|&b| b != 0).collect()
}
