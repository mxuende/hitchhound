//! Reads what `cat /sys/kernel/tracing/trace` prints. Works on bytes: thread names may hold anything.
use crate::build::{Ctx, Ev, Names, Raw, DEAD};
use lagcam_core::model::*;

pub struct Read {
    pub raw: Vec<Raw>,
    pub names: Names,
    pub lost: u64,
    /// Before this moment some processor's part of the recording was already overwritten.
    pub complete_from: Ns,
    /// Lines that look like events but could not be understood.
    pub bad: u64,
}

fn find(h: &[u8], n: &[u8]) -> Option<usize> {
    h.windows(n.len()).position(|w| w == n)
}
fn rfind(h: &[u8], n: &[u8]) -> Option<usize> {
    h.windows(n.len()).rposition(|w| w == n)
}
fn num(b: &[u8]) -> Option<i64> {
    let b = b.trim_ascii_start();
    let n = b.iter().enumerate().take_while(|(i, c)| c.is_ascii_digit() || (*i == 0 && **c == b'-')).count();
    std::str::from_utf8(&b[..n]).ok()?.parse().ok()
}
/// The number after `key`, searched from the back so that a thread name cannot fake it.
fn after(b: &[u8], key: &[u8]) -> Option<i64> {
    num(&b[rfind(b, key)? + key.len()..])
}
fn text(b: &[u8]) -> String {
    String::from_utf8_lossy(b).into_owned()
}
/// "123.456789" to nanoseconds without going through floating point.
pub fn stamp(b: &[u8]) -> Option<Ns> {
    let dot = b.iter().position(|c| *c == b'.')?;
    let whole: u64 = std::str::from_utf8(&b[..dot]).ok()?.trim().parse().ok()?;
    let frac = &b[dot + 1..];
    if frac.is_empty() || frac.len() > 9 {
        return None;
    }
    let f: u64 = std::str::from_utf8(frac).ok()?.parse().ok()?;
    whole.checked_mul(1_000_000_000)?.checked_add(f * 10u64.pow(9 - frac.len() as u32))
}
fn dev(b: &[u8]) -> Option<u32> {
    let c = b.iter().position(|c| *c == b',')?;
    Some(((num(&b[..c])? as u32) << 20) | (num(&b[c + 1..])? as u32 & 0xfffff))
}
fn state(b: &[u8]) -> u32 {
    let mut s = 0;
    for c in b {
        s |= match c {
            b'S' => 1,
            b'D' => 2,
            b'T' => 4,
            b't' => 8,
            b'X' | b'Z' => DEAD,
            b'P' => 0x40,
            b'I' => 0x80,
            _ => 0,
        }
    }
    s
}

struct Head<'a> {
    comm: &'a [u8],
    tid: Tid,
    tgid: Option<Pid>,
    cpu: u16,
    flags: &'a [u8],
    t: Ns,
    event: &'a [u8],
    body: &'a [u8],
}

/// `          <idle>-0       (-------) [002] d..2.  123.456789: sched_switch: ...`
fn head(l: &[u8]) -> Option<Head<'_>> {
    // The name is padded to 16 and at most 15 long, so its dash normally sits at 16.
    let ok = |d: usize| l.get(d) == Some(&b'-') && l.get(d + 1).is_some_and(|c| c.is_ascii_digit());
    let dash = if ok(16) { 16 } else { (0..l.len().min(40)).rev().find(|d| ok(*d))? };
    let comm = l[..dash].trim_ascii();
    let rest = &l[dash + 1..];
    let tid = num(rest)?;
    let br = find(rest, b" [")?;
    let mid = &rest[..br];
    let tgid = find(mid, b"(").and_then(|p| num(&mid[p + 1..])).filter(|n| *n > 0);
    let rest = &rest[br + 2..];
    let cpu = num(rest)?;
    let rest = rest[find(rest, b"]")? + 1..].trim_ascii_start();
    // flags are missing when the option irq-info is off
    let first = rest.iter().position(|c| *c == b' ')?;
    let (flags, rest) = if rest[..first].ends_with(b":") { (&b"...."[..], rest) } else { (&rest[..first], rest[first..].trim_ascii_start()) };
    let c = find(rest, b": ")?;
    let t = stamp(&rest[..c])?;
    let rest = &rest[c + 2..];
    let c = rest.iter().position(|c| *c == b':' || *c == b'(')?;
    Some(Head { comm, tid: tid.try_into().ok()?, tgid: tgid.map(|p| p as Pid), cpu: cpu.try_into().ok()?, flags, t, event: rest[..c].trim_ascii(), body: rest[c + 1..].trim_ascii() })
}

pub fn read(b: &[u8]) -> Read {
    let mut o = Read { raw: vec![], names: Names::default(), lost: 0, complete_from: 0, bad: 0 };
    let mut started = false;
    for l in b.split(|c| *c == b'\n') {
        if l.starts_with(b"#") {
            // "##### CPU 2 buffer started ####": older events of that processor are gone
            started |= find(l, b"buffer started").is_some();
            continue;
        }
        if l.trim_ascii().is_empty() {
            continue;
        }
        if let Some(p) = find(l, b"[LOST ") {
            o.lost += num(&l[p + 6..]).unwrap_or(1).max(1) as u64;
            continue;
        }
        let Some(h) = head(l) else {
            o.bad += 1;
            continue;
        };
        if started {
            o.complete_from = h.t;
            started = false;
        }
        if h.tid != 0 && h.comm != b"<...>" {
            o.names.comm.insert(h.tid, text(h.comm));
        }
        if let Some(p) = h.tgid {
            o.names.tgid.insert(h.tid, p);
        }
        let ctx = match h.flags.get(2) {
            Some(b'h' | b'H' | b'z' | b'Z') => Ctx::Hard,
            Some(b's') => Ctx::Soft,
            _ => Ctx::Thread,
        };
        match event(&h, &mut o.names) {
            Some(Some(ev)) => o.raw.push(Raw { t: h.t, cpu: h.cpu, tid: h.tid, ctx, ev }),
            Some(None) => {}
            None => o.bad += 1,
        }
    }
    o
}

/// Outer `None`: broken line. Inner `None`: an event we have no use for.
fn event(h: &Head, names: &mut Names) -> Option<Option<Ev>> {
    let b = h.body;
    Some(Some(match h.event {
        b"sched_switch" => {
            let mid = find(b, b" ==> next_comm=")?;
            let (p, n) = (&b[..mid], &b[mid + 15..]);
            let prev = after(p, b" prev_pid=")? as Tid;
            let next = after(n, b" next_pid=")? as Tid;
            let st = state(&p[rfind(p, b"prev_state=")? + 11..]);
            if prev != 0 {
                names.comm.insert(prev, text(p.strip_prefix(b"prev_comm=")?.get(..rfind(p, b" prev_pid=")? - 10)?));
            }
            if next != 0 {
                names.comm.insert(next, text(&n[..rfind(n, b" next_pid=")?]));
            }
            Ev::Switch { prev, next, state: st, next_prio: after(n, b" next_prio=").unwrap_or(120) as i16 }
        }
        b"sched_waking" | b"sched_wakeup" | b"sched_wakeup_new" => {
            let target = after(b, b" pid=")? as Tid;
            names.comm.insert(target, text(b.strip_prefix(b"comm=")?.get(..rfind(b, b" pid=")? - 5)?));
            match h.event {
                b"sched_waking" => Ev::Wake { target },
                b"sched_wakeup_new" => Ev::Birth { target },
                _ => Ev::LateWake { target },
            }
        }
        b"block_bio_queue" | b"block_rq_issue" | b"block_rq_complete" | b"block_bio_complete" => {
            let dev = dev(b)?;
            let plus = find(b, b" + ")?;
            let sp = rfind(&b[..plus], b" ")? + 1;
            let sector = num(&b[sp..plus])? as u64;
            let sectors = num(&b[plus + 3..])? as u32;
            let write = b.split(|c| *c == b' ').nth(1)?.iter().any(|c| matches!(c, b'W' | b'D'));
            match h.event {
                b"block_bio_queue" => Ev::Bio { dev, sector, sectors, write },
                b"block_rq_issue" => Ev::Issue { dev, sector, sectors, write },
                _ => Ev::Done { dev, sector, sectors },
            }
        }
        b"page_fault_user" => Ev::Fault { file: false },
        b"mm_filemap_fault" => Ev::Fault { file: true },
        b"irq_handler_entry" => Ev::IrqIn { irq: after(b, b"irq=")? as i32, name: text(&b[find(b, b"name=")? + 5..]) },
        b"irq_handler_exit" => Ev::IrqOut { irq: after(b, b"irq=")? as i32 },
        b"softirq_entry" => Ev::SoftIn { vec: after(b, b"vec=")? as u32 },
        b"softirq_exit" => Ev::SoftOut { vec: after(b, b"vec=")? as u32 },
        b"sys_enter" => Ev::SysIn { nr: after(b, b"NR ")? },
        b"sys_nanosleep" | b"sys_enter_nanosleep" | b"sys_enter_clock_nanosleep" | b"sys_clock_nanosleep" => {
            // enter prints "name(args)", exit prints "name -> result"
            if find(b, b"-> ").is_some() { Ev::SysOut } else { Ev::SysIn { nr: 35 } }
        }
        b"sys_exit" | b"sys_exit_nanosleep" | b"sys_exit_clock_nanosleep" => Ev::SysOut,
        b"netif_rx" => Ev::LocalPacket,
        b"task_newtask" => {
            let flags = &b[rfind(b, b"clone_flags=")? + 12..];
            let n = flags.iter().take_while(|c| c.is_ascii_hexdigit()).count();
            let flags = u64::from_str_radix(std::str::from_utf8(&flags[..n]).ok()?, 16).ok()?;
            Ev::Fork { child: num(&b[find(b, b"pid=")? + 4..])? as Tid, thread: flags & 0x10000 != 0 }
        }
        b"sched_process_exec" => Ev::Exec { path: text(b.strip_prefix(b"filename=")?.get(..rfind(b, b" pid=")? - 9)?) },
        _ => return Some(None),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    const T: &str = "# tracer: nop
##### CPU 1 buffer started ####
          <idle>-0       (-------) [002] d..2.  1169.876656: sched_switch: prev_comm=swapper/2 prev_pid=0 prev_prio=120 prev_state=R ==> next_comm=a b-3 [1] next_pid=19360 next_prio=-5
       a b-3 [1]-19360   (  19358) [002] d.s6.  1169.878380: sched_waking: comm=x pid=1 y pid=30253 prio=120 target_cpu=002
             sh-9       [001] R+..  5.000001: sched_switch: prev_comm=sh prev_pid=9 prev_prio=120 prev_state=D|K ==> next_comm=sh next_pid=8 next_prio=120
CPU:2 [LOST 17 EVENTS]
              dd-77     (     77) [000] d..1.  6.500000: block_rq_complete: 254,0 WS () 8391680 + 128 none,0,0 [0]
              dd-77     (     77) [000] .....  6.600000: block_bio_queue: 254,3 R 8 + 16 [d d]
     garbage line
              dd-77     (     77) [000] .....  6.7: sched_switch: prev_comm=
";
    #[test]
    fn reads_real_and_nasty_lines() {
        let r = read(T.as_bytes());
        assert_eq!((r.raw.len(), r.lost, r.bad), (5, 17, 2));
        assert_eq!(r.complete_from, 1_169_876_656_000);
        assert_eq!(r.raw[0], Raw { t: 1_169_876_656_000, cpu: 2, tid: 0, ctx: Ctx::Thread, ev: Ev::Switch { prev: 0, next: 19360, state: 0, next_prio: -5 } });
        assert_eq!((r.raw[1].ctx, &r.raw[1].ev), (Ctx::Soft, &Ev::Wake { target: 30253 }));
        assert_eq!(r.raw[2].ev, Ev::Switch { prev: 9, next: 8, state: 2, next_prio: 120 });
        assert_eq!(r.raw[3].ev, Ev::Done { dev: 254 << 20, sector: 8391680, sectors: 128 });
        assert_eq!(r.raw[4].ev, Ev::Bio { dev: 254 << 20 | 3, sector: 8, sectors: 16, write: false });
        assert_eq!(r.names.comm[&19360], "a b-3 [1]");
        assert_eq!(r.names.comm[&30253], "x pid=1 y");
        assert_eq!(r.names.tgid[&19360], 19358);
    }
    #[test]
    fn broken_input_never_panics() {
        let b = T.as_bytes();
        for i in 0..b.len() {
            read(&b[..i]);
            read(&b[i..]);
            let mut x = b.to_vec();
            x[i] = x[i].wrapping_add(77);
            crate::load(&x);
        }
    }
}
