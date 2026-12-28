//! Whose code was a frozen program in? From the addresses Windows records with switches and samples
//! while somebody looks closer, to files. How it was checked: docs/ETL.md.
use crate::kernel::is_core;
use crate::{raw, Error, Recording};
use lagcam_core::model::{Module, PartOf, Pid, Stack, Str, Tid};
use std::collections::{HashMap, HashSet};

const SWITCH: u16 = 0x0524;
const SAMPLE: u16 = 0x0f2e;
const STACK: u16 = 0x1820;
/// Windows' drivers for files on other computers. Whoever waits in mup.sys waits for one of the others.
const REMOTE: [&str; 7] = ["mup.sys", "rdbss.sys", "mrxsmb.sys", "mrxsmb20.sys", "mrxsmb10.sys", "mrxdav.sys", "nfsrdr.sys"];
/// Beginnings of the names of drivers that also answer to a path like \\name\folder, but from this computer: Linux inside
/// Windows, virtual machines, cloud folders that pretend to be a server.
const NEARBY: [&str; 9] = ["p9rdr", "p9np", "vmhgfs", "vboxsf", "prl_fs", "winfsp", "dokan", "cbfs", "mrxdav"];
/// Windows' own connections: made, given up, tried again. The second of each pair is for the long addresses.
const CONNECTED: [u16; 2] = [0x060c, 0x061c];
const GIVEN_UP: [u16; 2] = [0x060d, 0x061d];
const TRIED_AGAIN: [u16; 2] = [0x0610, 0x0620];
/// Folders of other computers are asked for here.
const FOLDERS: [u16; 2] = [445, 139];
/// Windows gives up its connection at most so long before the wait for the folder ends (0.8 to 1.3 ms were measured).
const GIVEN_UP_US: u64 = 2000;
/// So long a wait is believed even without a stack. Windows tries for 21 seconds.
const LONG_S: u64 = 5;
/// Programs live below, Windows' core above.
const PROGRAMS_END: u64 = 1 << 47;
const CORE_BEGINS: u64 = 0xffff_8000_0000_0000;
/// A call into Windows is a handful of instructions, and the way back leads into the middle of them.
const CALL_BYTES: u64 = 0x20;
/// A thread that came back and waits again within this time has not left Windows' core.
const MOMENT_US: u64 = 100;
/// So often in a row at most.
const MOMENTS: usize = 64;

/// What a program had loaded while it was frozen. Must be asked while it lives.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Inside {
    pub pid: Pid,
    /// A thread of it, and when it was the program's (clock value).
    pub tid: Tid,
    pub at: u64,
    pub loaded: Vec<Loaded>,
    /// Where the functions begin through which programs call Windows' core, in this program.
    pub calls: Vec<(u64, String)>,
}

/// A file in the memory of a program.
#[derive(Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct Loaded {
    pub from: u64,
    /// The first address behind it.
    pub to: u64,
    /// Whole path. Empty = it is not certain what was there.
    pub file: String,
}

fn is_remote(driver: &str) -> bool {
    REMOTE.iter().any(|r| r.eq_ignore_ascii_case(driver))
}

/// The stack of one switch or sample as it arrives: the core's part and the program's part come separately.
#[derive(Default)]
struct Parts {
    core: Vec<u64>,
    /// Twice the same moment would mean that something is mixed up.
    times: u32,
    program: Vec<u64>,
}

/// Windows' own connections to folders of other computers that never came about.
#[derive(Default)]
struct Silent {
    tried: HashMap<Vec<u8>, u64>,
    /// When it was tried again for the first time, and when it was given up.
    given_up: Vec<(u64, u64)>,
}

impl Silent {
    fn event(&mut self, ts: u64, hook: u16, data: &[u8]) {
        let kinds = [CONNECTED, GIVEN_UP, TRIED_AGAIN];
        let Some(long) = (0..2).find(|i| kinds.iter().any(|k| k[*i] == hook)) else { return };
        let n = [4, 16][long];
        // program, bytes, there, here, port there, port here
        let (Some(pid), Some(who), Some(port)) = (data.get(..4), data.get(8..12 + 2 * n), data.get(8 + 2 * n..10 + 2 * n)) else { return };
        if pid != [4, 0, 0, 0] || !FOLDERS.contains(&u16::from_be_bytes([port[0], port[1]])) || who[..n] == who[n..2 * n] {
            return;
        }
        if hook == TRIED_AGAIN[long] {
            self.tried.entry(who.to_vec()).or_insert(ts);
        } else if let Some(first) = self.tried.remove(who).filter(|_| hook == GIVEN_UP[long]) {
            self.given_up.push((first, ts));
        }
    }

    /// Did such a wait end because nobody answered? All tries lie within it, and it ended right after the last one.
    fn ended(&self, from: u64, to: u64, near: u64) -> bool {
        self.given_up.iter().any(|g| from < g.0 && g.1 <= to && to - g.1 <= near)
    }
}

struct Names<'a> {
    /// Sorted, none overlaps another.
    loaded: Vec<&'a Loaded>,
    calls: Vec<&'a (u64, String)>,
    part_of: &'a mut dyn FnMut(&str) -> Option<PartOf>,
    asked: HashMap<&'a str, Option<PartOf>>,
    strings: HashMap<String, Str>,
}

impl<'a> Names<'a> {
    fn new(inside: &'a Inside, part_of: &'a mut dyn FnMut(&str) -> Option<PartOf>) -> Names<'a> {
        let mut all: Vec<&Loaded> = inside.loaded.iter().filter(|l| l.from < l.to).collect();
        all.sort();
        all.dedup();
        // Where two overlap nobody knows which of them it was.
        let loaded = all.iter().filter(|l| all.iter().filter(|o| o.from < l.to && l.from < o.to).count() == 1).copied().collect();
        let mut calls: Vec<_> = inside.calls.iter().collect();
        calls.sort();
        Names { loaded, calls, part_of, asked: HashMap::new(), strings: HashMap::new() }
    }

    fn file(&self, at: u64) -> Option<&'a Loaded> {
        let i = self.loaded.partition_point(|l| l.from <= at).checked_sub(1)?;
        Some(self.loaded[i]).filter(|l| at < l.to && !l.file.is_empty())
    }

    /// The function that begins at or before this address in the same file, and how far away.
    fn function(&self, at: u64, file: &Loaded) -> Option<(&'a str, u64)> {
        let (from, name) = self.calls[self.calls.partition_point(|c| c.0 <= at).checked_sub(1)?];
        (*from >= file.from).then_some((name.as_str(), at - from))
    }

    fn call(&self, first: u64) -> &'a str {
        let found = self.file(first).and_then(|f| self.function(first, f));
        found.filter(|(name, far)| name.starts_with("Nt") && *far <= CALL_BYTES).map_or("", |f| f.0)
    }

    /// Is this where a thread begins? Without the names of the functions (the ntdll.dll for 32-bit programs) the file must do.
    fn begins(&self, at: u64) -> bool {
        self.file(at).filter(|l| l.file.to_ascii_lowercase().ends_with("\\ntdll.dll")).is_some_and(|l| {
            let known = self.calls.iter().any(|c| (l.from..l.to).contains(&c.0));
            !known || self.function(at, l).is_some_and(|f| f.0 == "RtlUserThreadStart")
        })
    }

    /// The files from the inside out, up to the first one that is not certain; and whether the beginning of the thread was reached.
    fn files(&mut self, addresses: &[u64]) -> (Vec<(&'a str, PartOf)>, bool) {
        let mut out: Vec<(&str, PartOf)> = vec![];
        for at in addresses {
            if *at >= CORE_BEGINS {
                // The core has called the program: hooks, and windows that get a message sent. It always comes in through ntdll.dll.
                if out.last().is_none_or(|o| !o.0.to_ascii_lowercase().ends_with("\\ntdll.dll")) {
                    return (out, false);
                }
                continue;
            }
            let Some(l) = self.file(*at) else { return (out, false) };
            let part_of = &mut self.part_of;
            let Some(p) = *self.asked.entry(&l.file).or_insert_with(|| part_of(&l.file)) else { return (out, false) };
            if out.last().is_none_or(|o| o.0 != l.file) {
                out.push((&l.file, p));
            }
        }
        (out, addresses.last().is_some_and(|at| self.begins(*at)))
    }

    fn string(&mut self, all: &mut Vec<String>, s: &str) -> Str {
        if let Some(i) = self.strings.get(s) {
            return *i;
        }
        let i = all.iter().position(|x| x == s).unwrap_or_else(|| {
            all.push(s.into());
            all.len() - 1
        }) as Str;
        self.strings.insert(s.into(), i);
        i
    }
}

impl Recording {
    /// Fills `trace.stacks` for one program. `bytes`: the file this recording was read from. `part_of`: whose file is it?
    /// `None` = not clear; a stack is cut off there, because nothing is better than something wrong.
    /// Returns how many were found.
    pub fn add_stacks(&mut self, bytes: &[u8], inside: &Inside, part_of: &mut dyn FnMut(&str) -> Option<PartOf>) -> Result<usize, Error> {
        if self.info.pointer_size != 8 {
            return Ok(0);
        }
        // Numbers of programs and threads are given again: only what belonged to this program counts.
        let owner = |r: &Recording, tid: Tid, ts: u64| r.trace.threads.get(&r.thread_at(tid, r.ns(ts))).map(|t| t.pid);
        let Some(program) = owner(self, inside.tid, inside.at) else { return Ok(0) };
        let theirs = |tid: &Tid| self.trace.threads.get(tid).is_some_and(|t| t.pid == program);
        let reused = self.earlier.iter().filter(|e| e.1.iter().any(|l| theirs(&l.1))).map(|e| *e.0);
        let mine: HashSet<Tid> = self.trace.threads.keys().copied().filter(theirs).chain(reused).collect();

        let mut switches: HashMap<Tid, Vec<(u64, bool)>> = HashMap::new(); // it comes = true, it goes = false
        let mut samples: Vec<(u64, Tid)> = vec![];
        let mut parts: HashMap<(u64, Tid), Parts> = HashMap::new();
        let mut silent = Silent::default();
        raw(bytes, |e| {
            let u32_at = |i: usize| e.data.get(i..i + 4).and_then(|b| b.try_into().ok()).map(u32::from_le_bytes);
            match e.hook {
                SWITCH => {
                    let (Some(new), Some(old)) = (u32_at(0), u32_at(4)) else { return };
                    if mine.contains(&old) {
                        switches.entry(old).or_default().push((e.ts, false));
                    }
                    if mine.contains(&new) {
                        switches.entry(new).or_default().push((e.ts, true));
                    }
                }
                SAMPLE => samples.extend(u32_at(8).filter(|t| mine.contains(t)).map(|t| (e.ts, t))),
                STACK if u32_at(8) == Some(inside.pid) => {
                    let mut all = e.data.chunks_exact(8).map(|b| u64::from_le_bytes(b.try_into().unwrap_or_default()));
                    let (Some(ts), Some(tid)) = (all.next(), u32_at(12)) else { return };
                    let addresses: Vec<u64> = all.skip(1).collect();
                    let p = parts.entry((ts, tid)).or_default();
                    if addresses.first().is_some_and(|a| *a < PROGRAMS_END) {
                        p.times += 1;
                        p.program = addresses;
                    } else {
                        p.core = addresses;
                    }
                }
                hook if hook >> 8 == 6 => silent.event(e.ts, hook, e.data),
                _ => {}
            }
        })?;

        let whole = |p: &&Parts| p.times == 1;
        let moment = (self.qpc_freq / 1_000_000 * MOMENT_US).max(1);
        let nearby = self.drivers.names().any(|d| NEARBY.iter().any(|n| d.get(..n.len()).is_some_and(|d| d.eq_ignore_ascii_case(n))));
        let near = (self.qpc_freq / 1_000_000 * GIVEN_UP_US).max(1);
        // time, thread, the program's addresses, those of the core if it was a wait: then the innermost one says what was called
        let mut found: Vec<(u64, Tid, &[u64], Option<&[u64]>)> = vec![];
        // Waits of which it is certain that they were for another computer, whoever else may answer to such paths here.
        let mut certain: HashSet<(u64, Tid)> = HashSet::new();
        // The same without a stack: in a freeze of 22 seconds they are often switched off again before the wait ends.
        let mut unseen: Vec<(u64, Tid)> = vec![];
        for (tid, all) in &switches {
            for (i, (ts, _)) in all.iter().enumerate().filter(|s| s.1 .1) {
                // Windows writes the program's part when the thread returns to its own code. If it only came back for a
                // moment inside the core and waited again, that part is missing here, and the next one is the same.
                let core = parts.get(&(*ts, *tid)).map_or(&[][..], |p| &p.core);
                let before = found.len();
                // Where it began, if it only came back for a moment in between.
                let mut from = i;
                while from >= 3 && !all[from - 1].1 && all[from - 2].1 && all[from - 1].0.saturating_sub(all[from - 2].0) <= moment {
                    from -= 2;
                }
                let since = from.checked_sub(1).filter(|k| !all[*k].1).map(|k| all[k].0);
                let nobody_answered = since.is_some_and(|since| silent.ended(since, *ts, near));
                let nearby = nearby && !nobody_answered;
                if !nearby {
                    certain.insert((*ts, *tid));
                }
                for k in (i..all.len()).step_by(2).take(MOMENTS) {
                    let Some(p) = parts.get(&(all[k].0, *tid)).filter(|_| all[k].1) else { break };
                    if p.times > 0 {
                        found.extend(whole(&p).then_some((*ts, *tid, &p.program[..], Some(core))));
                        break;
                    }
                    if p.core.is_empty() || all.get(k + 1).is_none_or(|n| n.1 || n.0.saturating_sub(all[k].0) > moment) {
                        break;
                    }
                }
                // Who asks for a file on another computer may wait many times before he is back in his own code.
                if found.len() == before && !nearby && core.iter().any(|a| is_remote(self.drivers.find(*a))) {
                    found.push((*ts, *tid, &[], Some(core)));
                }
                // One wait in one piece only: what ends at the same moment by chance is shorter.
                if nobody_answered && from == i && !parts.contains_key(&(*ts, *tid)) && since.is_some_and(|s| ts - s >= self.qpc_freq * LONG_S) {
                    unseen.push((*ts, *tid));
                }
            }
        }
        samples.sort_unstable();
        samples.dedup();
        found.extend(samples.iter().filter_map(|s| parts.get(s).filter(whole).map(|p| (s.0, s.1, &p.program[..], None))));

        let mut names = Names::new(inside, part_of);
        let before = self.trace.stacks.len();
        for (ts, tid, addresses, core) in found {
            if owner(self, tid, ts) != Some(program) {
                continue;
            }
            let (files, complete) = names.files(addresses);
            let nearby = nearby && !certain.contains(&(ts, tid));
            let mut drivers: Vec<Str> = vec![];
            for d in core.unwrap_or_default().iter().map(|a| self.drivers.find(*a)).filter(|d| !d.is_empty() && !is_core(d) && !(nearby && is_remote(d))) {
                let d = names.string(&mut self.trace.strings, d);
                if drivers.last() != Some(&d) {
                    drivers.push(d);
                }
            }
            if files.is_empty() && (drivers.is_empty() || !addresses.is_empty()) {
                continue;
            }
            let call = addresses.first().filter(|_| core.is_some()).map_or("", |a| names.call(*a));
            let call = names.string(&mut self.trace.strings, call);
            let modules = drivers.into_iter().map(|file| Module { file, part_of: PartOf::Windows }).chain(files.into_iter().map(|(f, part_of)| Module { file: names.string(&mut self.trace.strings, f), part_of })).collect();
            let t = self.ns(ts);
            self.trace.stacks.push(Stack { t, tid: self.thread_at(tid, t), call, modules, complete });
        }
        for (ts, tid) in unseen {
            let t = self.ns(ts);
            if owner(self, tid, ts) == Some(program) {
                let [call, file] = ["", "mup.sys"].map(|s| names.string(&mut self.trace.strings, s));
                self.trace.stacks.push(Stack { t, tid: self.thread_at(tid, t), call, modules: vec![Module { file, part_of: PartOf::Windows }], complete: false });
            }
        }
        self.trace.stacks.sort_by_key(|s| (s.t, s.tid));
        Ok(self.trace.stacks.len() - before)
    }
}
