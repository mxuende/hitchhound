//! Every decision that needs no Windows: which freezes count, how often we may look, when a note may appear,
//! and the text formats of the command line. Tested on any system.
use lagcam_core::model::{Culprit, How, Link, MemoryUse, Process, Sure, Verdict};
use lagcam_etl::{Driver, Known};
use lagcam_face::{Hiccup, Unrecorded, NO_MEMORY, SLOW_DISK, TOO_OFTEN, WOKE_UP};
use std::collections::{HashMap, VecDeque};
use std::fmt::Write;

/// The shortest freeze we care about. Windows' own delay events start at about the same length.
pub const MIN_MS: u64 = 200;
/// A program this young is still starting. People wait for that more than for anything else.
pub const STARTING_MS: u64 = 10_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum By {
    /// Windows told us: the program did not look at its messages.
    Win32k,
    /// Our own high-priority thread was not woken in time: everybody was stopped.
    Heartbeat,
    /// Windows calls the front window "not responding" and it still is.
    Hung,
    /// We asked the front window and it did not answer.
    Ask,
}

impl By {
    pub fn text(self) -> &'static str {
        match self {
            By::Win32k => "win32k",
            By::Heartbeat => "heartbeat",
            By::Hung => "hung",
            By::Ask => "ask",
        }
    }
}

/// A freeze somebody noticed. Times are raw QueryPerformanceCounter values.
#[derive(Clone, Debug, PartialEq)]
pub struct Found {
    pub pid: u32,
    pub tid: u32,
    pub from: u64,
    pub to: u64,
    pub by: By,
    /// Windows said this thread is the one in front (always true for the other detectors).
    pub front: bool,
    /// File name of the frozen program, "" when the whole desktop stood still.
    pub name: String,
    /// The untouched numbers of the Windows event, for the log.
    pub raw: String,
    /// Our thread that asked the window (`By::Ask`), else 0. The recording shows when the answer came.
    pub asker: u32,
    /// The program was younger than `STARTING_MS`: judged like the others, but no note for it.
    pub starting: bool,
    /// It hung, we answered early, and now it is back: this answer takes the place of the first one.
    pub again: bool,
    /// How long the thread was on a processor while our question waited for it. 0 = little, or we do not know.
    pub own_ms: u64,
}

impl Found {
    pub fn desktop(&self) -> bool {
        self.by == By::Heartbeat
    }
    pub fn ms(&self, freq: u64) -> u64 {
        qpc_ms(self.to.saturating_sub(self.from), freq)
    }
}

pub fn qpc_ms(q: u64, freq: u64) -> u64 {
    (q as u128 * 1000 / freq.max(1) as u128) as u64
}
pub fn ms_qpc(ms: u64, freq: u64) -> u64 {
    (ms as u128 * freq as u128 / 1000) as u64
}

fn u32_at(d: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(d.get(at..at + 4)?.try_into().ok()?))
}

/// Zero-terminated UTF-16 at `at`; returns the text and the offset behind it.
fn wide_at(d: &[u8], at: usize) -> Option<(String, usize)> {
    let mut units = Vec::new();
    let mut i = at;
    loop {
        let u = u16::from_le_bytes(d.get(i..i + 2)?.try_into().ok()?);
        i += 2;
        if u == 0 {
            return Some((String::from_utf16_lossy(&units), i));
        }
        units.push(u);
    }
}

pub fn file_name(path: &str) -> &str {
    path.rsplit(['\\', '/']).next().unwrap_or(path)
}

/// Microsoft-Windows-Win32k, keyword UIUnresponsiveness. Layouts are from the provider's public manifest:
/// 37 InputProcessDelay / 172 (store apps): Flags, TimeSinceInputRemoveMs, TimeSinceOldestInputMs, ClassName, TopLevelClassName, ImagePath
/// 38 MessageCheckDelay / 173 (store apps): Flags, DelayTimeMs, TimeSinceInputRemoveMs, TimeSinceOldestInputMs, ClassName, ...
/// The event is written by the frozen thread itself, at the moment it comes back.
pub fn delay_event(id: u16, d: &[u8], qpc: u64, freq: u64, pid: u32, tid: u32) -> Option<Found> {
    let check = matches!(id, 38 | 173);
    if !check && !matches!(id, 37 | 172) {
        return None;
    }
    let flags = u32_at(d, 0)?;
    let numbers = if check { 3 } else { 2 };
    let (removed, oldest) = (u32_at(d, 4 * (numbers - 1))?, u32_at(d, 4 * numbers)?);
    let ms = if check { u32_at(d, 4)? } else { oldest };
    let name = (|| {
        let (_, at) = wide_at(d, 4 + 4 * numbers)?;
        let (_, at) = wide_at(d, at)?;
        // Store apps carry a package name here instead of a path; the process table has the better name.
        (id < 100).then(|| wide_at(d, at)).flatten()
    })()
    .map(|(path, _)| file_name(&path).to_string())
    .unwrap_or_default();
    Some(Found {
        pid,
        tid,
        from: qpc.saturating_sub(ms_qpc(ms as u64, freq)),
        to: qpc,
        by: By::Win32k,
        front: flags & 0xC00 != 0, // 0x400 has window focus, 0x800 is foreground
        name,
        raw: format!("\"id\":{id},\"flags\":{flags},\"ms\":{ms},\"since_remove_ms\":{removed},\"oldest_input_ms\":{oldest}"),
        asker: 0,
        starting: false,
        again: false, own_ms: 0,
    })
}

/// What we know about the moment, gathered by the Windows side.
#[derive(Clone, Copy, Debug, Default)]
pub struct Facts {
    /// The thread owned the front window at some time during the freeze.
    pub was_front: bool,
    /// Age of the program when the freeze began.
    pub age_ms: Option<u64>,
    pub debugged: bool,
    /// Windows tells us about the windows of all users. Those of others are not ours to look at.
    pub others: bool,
    /// Last mouse or keyboard input before the end of the freeze.
    pub input_ago_ms: u64,
    /// Time from waking up to the end of the freeze. None: it was over before the computer slept, or the computer never did.
    pub awake_ms: Option<u64>,
}

/// After waking up everything starts at once, and what a window waits for then is mostly that. We cannot make a computer sleep where
/// we test, so no name given in that time was ever checked: we say that we saw it, and no more.
pub const WAKING_MS: u64 = 10_000;

/// A freeze that lasted from before the sleep until after it: nobody waited for it while the computer slept.
pub fn after_sleep(f: &mut Found, awake_ms: Option<u64>, freq: u64) {
    if let Some(a) = awake_ms.filter(|a| *a < f.ms(freq)) {
        f.from = f.to.saturating_sub(ms_qpc(a, freq));
        f.own_ms = f.own_ms.min(a);
    }
}

/// No input for this long: nobody is there, or nobody who minds.
pub const AWAY_MS: u64 = 5 * 60_000;

/// Did a person feel this? Err says why not.
pub fn felt(f: &Found, facts: &Facts, freq: u64) -> Result<(), &'static str> {
    let ms = f.ms(freq);
    if ms < MIN_MS {
        return Err("shorter than 200 ms");
    }
    let woke = facts.awake_ms.is_some_and(|a| a < ms + WAKING_MS);
    if facts.input_ago_ms > ms + AWAY_MS {
        return Err("nobody was using the computer");
    }
    if f.desktop() {
        return if woke { Err("the computer just woke up") } else { Ok(()) };
    }
    if facts.others {
        return Err("on the screen of another user");
    }
    if !f.front && !facts.was_front {
        return Err("not the window in front");
    }
    if facts.debugged {
        return Err("a debugger holds the program");
    }
    if woke {
        return Err(WOKE_UP);
    }
    Ok(())
}

/// Same thread, overlapping times: one freeze. What Windows says needs no further proof.
pub fn merge(mut all: Vec<Found>) -> Vec<Found> {
    all.sort_by_key(|f| (f.tid, f.from));
    let mut out: Vec<Found> = Vec::new();
    for f in all {
        match out.last_mut() {
            Some(l) if l.tid == f.tid && f.from <= l.to => {
                l.to = l.to.max(f.to);
                l.own_ms = l.own_ms.max(f.own_ms);
                if l.raw.is_empty() {
                    l.raw = f.raw;
                }
                if f.by == By::Win32k {
                    (l.by, l.asker) = (f.by, 0);
                }
            }
            _ => out.push(f),
        }
    }
    out
}

/// It is only known how long it took.
pub fn nobody(f: &Found, freq: u64) -> Verdict {
    Verdict { culprit: Culprit::Unknown, how: How::Unknown, sure: Sure::Unsure, chain: vec![], shares: vec![], took: f.ms(freq) * 1_000_000 }
}

/// What can be said without any recording (the disk is full): a thread that was on a processor nearly all the time was
/// not kept waiting by anybody. Everything else stays open.
pub fn without_recording(f: &Found, freq: u64) -> Verdict {
    let (ms, took) = (f.ms(freq), f.ms(freq) * 1_000_000);
    if f.desktop() || f.by == By::Hung || ms == 0 || f.own_ms * 10 < ms * 9 {
        return nobody(f, freq);
    }
    let own = f.own_ms.min(ms) * 1_000_000;
    let chain = vec![Link { who: f.name.clone(), on: f.name.clone(), how: How::OwnWork, took: own }];
    Verdict { culprit: Culprit::Itself, how: How::OwnWork, sure: Sure::Likely, chain, shares: vec![(Culprit::Itself, own)], took }
}

/// A freeze that was looked at while it still went on is looked at again at its end. The new answer takes the place
/// of the old one. So does the answer to a freeze that had to wait for it: until then the history says that it was seen, not looked
/// into. False = nothing to replace.
pub fn replace(history: &mut [Hiccup], new: &Hiccup) -> bool {
    // Several freezes of one program may wait for their answers, within one second: each answer belongs to the one of its length.
    let waits = |h: &&mut Hiccup| h.unrecorded == Unrecorded::Memory && h.victim == new.victim && h.at.abs_diff(new.at) <= 1;
    if new.unrecorded != Unrecorded::Memory {
        if let Some(h) = history.iter_mut().rev().take(64).filter(waits).min_by_key(|h| h.verdict.took.abs_diff(new.verdict.took)) {
            *h = new.clone();
            return true;
        }
    }
    let from = new.at - (new.verdict.took / 1_000_000_000) as i64 - 1;
    match history.iter_mut().rev().find(|h| h.victim == new.victim && (from..=new.at).contains(&h.at)) {
        Some(h) if new.verdict.took >= h.verdict.took => {
            // A look that failed or did not reach back to the beginning proves nothing against an earlier one.
            if !new.unrecorded.spared() && (new.complete || new.verdict.sure >= h.verdict.sure) {
                *h = new.clone();
            } else {
                (h.at, h.verdict.took) = (new.at, new.verdict.took);
            }
            true
        }
        _ => false,
    }
}

/// A program that hangs very long is looked at while it still hangs. When it comes back we know the whole length:
/// puts it into the newest entry about this program. False = there is no such entry (yet).
pub fn grow(history: &mut [Hiccup], victim: &str, ms: u64, now: i64) -> bool {
    let recent = now - (ms / 1000) as i64 - 30;
    match history.iter_mut().rev().find(|h| h.victim == victim && h.at >= recent) {
        Some(h) => {
            h.verdict.took = h.verdict.took.max(ms * 1_000_000);
            true
        }
        None => false,
    }
}

/// A freeze whose thread we know already: thread, end, and whether it was still going on when we looked.
pub type Done = (u32, u64, bool);

#[derive(Debug, PartialEq)]
pub enum Seen {
    New,
    /// The same freeze from another reporter.
    Known,
    /// We looked while it hung, and now it is back.
    CameBack,
}

/// Windows counts in ticks of 16 ms, so a freeze that follows directly on another can seem to begin before the end of
/// that one. It is the same freeze only if it also ends there.
/// A late heartbeat is no news either if the window in front was dealt with for the same time.
pub fn seen(done: &mut [Done], f: &Found, freq: u64) -> Seen {
    match done.iter_mut().rev().find(|d| (d.0 == f.tid || f.desktop()) && f.from <= d.1) {
        Some(d) if d.2 && !matches!(f.by, By::Hung | By::Heartbeat) => {
            d.2 = false;
            Seen::CameBack
        }
        Some(d) if f.to <= d.1 + ms_qpc(MIN_MS, freq) => Seen::Known,
        _ => Seen::New,
    }
}

/// How many heartbeats to wait before deciding, so that all reports about one freeze are there. When everything stood
/// still the window in front has a side of its own, which comes a little later.
pub fn patience(found: &[Found]) -> u32 {
    let alone = |f: &Found| f.desktop() && !found.iter().any(|g| !g.desktop() && g.from < f.to && f.from < g.to);
    if found.iter().any(alone) {
        4
    } else {
        1
    }
}

/// While nobody is there we only wait for the first message about the mouse or the keyboard. Windows writes on it when that
/// happened. If it reaches us much later, no processor was free for us until then, though we asked to be served first: a freeze
/// in which somebody came back. `written`, `now`: Windows' clock in ms, which starts again after 49 days.
pub fn late_ms(written: u32, now: u32) -> Option<u64> {
    let late = now.wrapping_sub(written) as u64;
    (500..60_000).contains(&late).then_some(late) // more, or "in the future": a message from before a sleep
}

/// Why there is no look now.
#[derive(Debug, PartialEq)]
pub enum No {
    /// We looked too often just now. The memory still holds the freeze: look when the time has come.
    Later,
    Never(&'static str),
}

/// What Windows has lost of our recording. It counts from the start of the recording, which may be weeks ago; one bad moment
/// must not make us unsure for ever.
#[derive(Debug, Default)]
pub struct Losses {
    all: u64,
    unwritten: u64,
    failed: Option<(u64, u64)>,
}

impl Losses {
    /// Saving failed at `at`, because the disk was full. What could not be written then is still in the ring: it is missing in that
    /// file, not in the next. All else that was lost until now still counts at the next look.
    pub fn failed(&mut self, at: u64, unwritten: u64) {
        let before = self.failed.map_or(0, |f| f.1);
        self.failed = Some((at, before + unwritten.saturating_sub(self.unwritten)));
        self.unwritten = unwritten;
    }

    /// A recording is saved: what was lost before the time that matters, and what is lost now. `first`: the beginning of the first
    /// freeze. If it began before a save failed, we do not rely on what that left in the ring.
    pub fn saved(&mut self, first: u64, all: u64, unwritten: u64) -> [u64; 2] {
        let forgiven = self.failed.take().map_or(0, |(at, n)| if first >= at { n } else { 0 });
        self.unwritten = unwritten;
        [std::mem::replace(&mut self.all, all) + forgiven, all]
    }
}

/// Freezes that wait for a look, the longest sixteen. One look explains all of them. Returns those there is no room for.
pub fn queue(waiting: &mut Vec<Found>, new: Vec<Found>) -> Vec<Found> {
    waiting.extend(new);
    waiting.sort_by_key(|f| std::cmp::Reverse(f.to - f.from));
    waiting.split_off(waiting.len().min(16))
}

/// Age from Windows' file times. Born in the future means that somebody set the clock back: unknown.
pub fn age_ms(born: u64, now: u64) -> Option<u64> {
    now.checked_sub(born).map(|a| a / 10_000)
}

/// Usually one look after the other. But a helper can wait for a crowded disk for many seconds, and the recording holds no more than
/// about ten: then the next one is saved meanwhile, or everything behind the slow one is lost (seen: 110 s, seven freezes).
/// Not when memory is short: every helper takes 24 to 82 MB.
pub fn may_overlap(busy: u64, waits_ms: u64, short: bool) -> bool {
    busy == 0 || busy < 3 && waits_ms >= 2_000 && !short
}

/// A look costs one 24 MB file and a tenth of a second of work, so it has a price: one per 5 s, of which three may come
/// close together, and the more often we looked in the past hour, the longer a freeze must be to deserve another look.
#[derive(Default)]
pub struct Limits {
    pub off: bool,
    looks: VecDeque<u64>,
    /// When all looks are there again.
    full: u64,
    /// The last look was a burden: until when we leave the computer alone, and how long the freeze was that we looked at.
    rest: (u64, u64),
    /// It was a burden because memory was short, not because the disk was slow.
    short: bool,
}

/// So little memory is left that programs lose theirs to each other. What we write and read then takes some from all of them.
/// The amount that is "available" says little: Windows was writing out 1,700 to 3,800 pages a second with 2.1 GB of 16 available. The
/// pages themselves say it: none are written out on a healthy computer, also not while a compiler starts and a disk is searched.
#[derive(Default)]
pub struct Shortage {
    /// Time in ms, pages written out until then.
    seen: VecDeque<(u64, u32)>,
    until: u64,
}
/// 2 MB a second.
const WRITTEN_A_SECOND: u64 = 500;
const SHORTAGE_SPAN_MS: u64 = 10_000;
/// The pages of the last 10 s are counted together, which already bridges the gaps between them.
const AFTER_WRITING_MS: u64 = 2_000;

impl Shortage {
    /// Is it time to count again?
    pub fn due(&self, now_ms: u64) -> bool {
        self.seen.back().is_none_or(|s| now_ms >= s.0 + 1_000)
    }
    /// Is memory short, or was it just now?
    pub fn add(&mut self, now_ms: u64, written: u32, free: u64, total: u64) -> bool {
        let still = self.seen.back().is_some_and(|s| written.wrapping_sub(s.1) as u64 * 1_000 > WRITTEN_A_SECOND * (now_ms - s.0).max(1_000));
        self.seen.retain(|s| s.0 + SHORTAGE_SPAN_MS > now_ms);
        self.seen.push_back((now_ms, written));
        let (at, before) = self.seen[0];
        let much = written.wrapping_sub(before) as u64 * 1_000 > WRITTEN_A_SECOND * (now_ms - at).max(1_000);
        // Without a paging file nothing can be written out. Then there is only the amount, and it must be nearly nothing: on real
        // computers with 0.5 to 2 GB left most freezes had other causes.
        let little = free < (total / 64).max(128 << 20) && total > 0;
        // Whoever took it all has just ended: Windows was still writing a moment ago, but no longer, and there is plenty now. Plenty
        // alone says nothing: with a big program still at it a third of the memory was free at times, because so much was written out.
        if free > total / 4 && total > 0 && !still {
            self.seen.drain(..self.seen.len() - 1);
            self.until = 0;
        } else if little || much {
            self.until = self.until.max(now_ms + if little { SHORTAGE_SPAN_MS } else { AFTER_WRITING_MS });
        }
        self.short(now_ms)
    }
    pub fn short(&self, now_ms: u64) -> bool {
        now_ms < self.until
    }
}
/// Memory is short and stays short: so long a stopped recording waits, then it is saved all the same. One look in ten minutes costs
/// little (see `burden`), and who took the memory is what the owner of such a computer wants to know.
pub const HELD_MS: u64 = 120_000;

impl Limits {
    pub fn need_ms(&self) -> u64 {
        MIN_MS << (self.looks.len() / 20).min(4)
    }
    /// `took_ms`: the longest freeze that waits. `waits_ms`: how long the one that ended first waits already. `pace_ms`: from
    /// the start of the last look to its answer. Freezes often come in a row, so all but the first look wait as
    /// long as the answer can still be there in 2 s, and then explain all that came until then.
    pub fn allow(&mut self, now_ms: u64, took_ms: u64, waits_ms: u64, pace_ms: u64) -> Result<(), No> {
        while self.looks.front().is_some_and(|t| now_ms.saturating_sub(*t) >= 3_600_000) {
            self.looks.pop_front();
        }
        if self.off {
            return Ok(());
        }
        if self.full > now_ms + (LOOKS_AT_ONCE - 1) * LOOK_EVERY_MS || self.full > now_ms && waits_ms < 1_500u64.saturating_sub(pace_ms).min(1_300) {
            return Err(No::Later);
        }
        // The ring would not hold the freeze until then, so there is no use in waiting. One that is much worse is looked at all the same.
        // But what it writes is added to the rest (see `burden`), and a debt of a minute is the limit.
        if now_ms < self.rest.0 && (self.short || took_ms < (4 * self.rest.1).max(2_000) || self.rest.0 - now_ms > 60_000) {
            return Err(No::Never(if self.short { NO_MEMORY } else { SLOW_DISK }));
        }
        if took_ms < self.need_ms() {
            return Err(No::Never(TOO_OFTEN));
        }
        if self.looks.len() >= 60 {
            return Err(No::Never(TOO_OFTEN));
        }
        self.looks.push_back(now_ms);
        self.full = self.full.max(now_ms) + LOOK_EVERY_MS;
        self.rest.1 = took_ms;
        Ok(())
    }

    /// After a look: how long did saving take, and is memory short? On a disk at its limit others wait for our 24 MB, so we write
    /// for a tenth of the time at most. When memory is short a look takes some from everybody and causes the next freeze itself:
    /// measured on four computers, 16 minutes together for each way: 0 freezes without us, 14 with the usual looks, 5 with one look in
    /// 20 s. So one look tells the cause, and there is no other until memory is back; where it never comes back, one in ten minutes.
    pub fn burden(&mut self, now_ms: u64, save_ms: u64, short: bool) {
        if self.off {
            return;
        }
        if short {
            (self.rest.0, self.short) = (now_ms + 600_000, true);
        } else if 10 * save_ms > LOOK_EVERY_MS {
            (self.rest.0, self.short) = (self.rest.0.max(now_ms) + 10 * save_ms, false);
        }
    }

    pub fn memory_is_back(&mut self) {
        if std::mem::take(&mut self.short) {
            self.rest.0 = 0;
        }
    }
}

/// Which notes were shown today. Survives a restart as one settings line.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Notes {
    pub day: i64,
    pub shown: Vec<String>,
}

pub const LOOK_EVERY_MS: u64 = 5_000;
pub const LOOKS_AT_ONCE: u64 = 3;
pub const NOTES_PER_DAY: usize = 3;
/// Shorter hiccups go to the history only.
pub const NOTE_MIN_MS: u64 = 400;
/// The same if nobody else had a part in it: true, but there is nothing to do about it.
pub const NOTE_OWN_MS: u64 = 2_000;
/// "Just froze" is no longer true, and the user has gone on: later than this it is only written down.
pub const NOTE_LATE_S: i64 = 60;

impl Notes {
    /// `day` = days since 1970, local. `key` = what makes two hiccups "the same culprit again".
    pub fn allow(&mut self, day: i64, key: &str, v: &Verdict) -> bool {
        if self.day != day {
            *self = Notes { day, shown: Vec::new() };
        }
        let ok = v.sure > Sure::Unsure
            && v.took >= if v.culprit == Culprit::Itself { NOTE_OWN_MS } else { NOTE_MIN_MS } * 1_000_000
            && self.shown.len() < NOTES_PER_DAY
            && !self.shown.iter().any(|k| k == key);
        if ok {
            self.shown.push(key.to_string());
        }
        ok
    }
}

fn culprit_parts(c: &Culprit) -> (&'static str, String, u32) {
    match c {
        Culprit::Program { name, pid } => ("program", name.clone(), *pid),
        Culprit::Itself => ("itself", String::new(), 0),
        Culprit::AddOn { module } => ("add_on", module.clone(), 0),
        Culprit::Driver { module } => ("driver", module.clone(), 0),
        Culprit::SlowDisk { dev } => ("slow_disk", format!("disk {dev}"), 0),
        Culprit::Memory { biggest } => ("memory", biggest.clone().unwrap_or_default(), 0),
        Culprit::Network => ("network", String::new(), 0),
        Culprit::System => ("system", String::new(), 0),
        Culprit::Unknown => ("unknown", String::new(), 0),
    }
}

pub fn quote(s: &str) -> String {
    let mut o = String::with_capacity(s.len() + 2);
    o.push('"');
    for c in s.chars() {
        match c {
            '"' | '\\' => {
                o.push('\\');
                o.push(c);
            }
            c if (c as u32) < 32 => {
                let _ = write!(o, "\\u{:04x}", c as u32);
            }
            c => o.push(c),
        }
    }
    o.push('"');
    o
}

fn ms(ns: u64) -> String {
    format!("{:.1}", ns as f64 / 1e6)
}

/// The inside of one JSON object (without braces).
pub fn verdict_json(v: &Verdict) -> String {
    let how = |h: How| format!("{h:?}");
    let (kind, name, pid) = culprit_parts(&v.culprit);
    let chain: Vec<String> = v
        .chain
        .iter()
        .map(|l| format!("{{\"who\":{},\"on\":{},\"how\":\"{}\",\"took_ms\":{}}}", quote(&l.who), quote(&l.on), how(l.how), ms(l.took)))
        .collect();
    let shares: Vec<String> = v
        .shares
        .iter()
        .map(|(c, t)| {
            let (kind, name, _) = culprit_parts(c);
            format!("{{\"kind\":\"{kind}\",\"name\":{},\"ms\":{}}}", quote(&name), ms(*t))
        })
        .collect();
    format!(
        "\"culprit\":\"{kind}\",\"name\":{},\"pid\":{pid},\"how\":\"{}\",\"sure\":\"{:?}\",\"chain\":[{}],\"shares\":[{}],\"took_ms\":{}",
        quote(&name),
        how(v.how),
        v.sure,
        chain.join(","),
        shares.join(","),
        ms(v.took)
    )
}

/// One entry of the stalls file.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Asked {
    pub pid: u32,
    pub tid: u32,
    pub from: u64,
    pub to: u64,
}

/// `[{"pid":1,"tid":2,"from_qpc":3,"to_qpc":4}]`, other keys with plain values are ignored.
pub fn read_stalls(text: &str) -> Result<Vec<Asked>, String> {
    let mut out = Vec::new();
    let mut rest = text.trim_start_matches('\u{feff}').trim();
    rest = rest.strip_prefix('[').ok_or("the stalls file must start with [")?.trim_start();
    while let Some(body) = rest.strip_prefix('{') {
        let end = body.find('}').ok_or("a { in the stalls file is never closed")?;
        let mut a = Asked::default();
        let (mut has_tid, mut has_to) = (false, false);
        for pair in body[..end].split(',') {
            let Some((k, v)) = pair.split_once(':') else { continue };
            let num = || v.trim().parse::<u64>().map_err(|_| format!("not a whole number: {}", pair.trim()));
            match k.trim().trim_matches('"') {
                "pid" => a.pid = num()? as u32,
                "tid" => (a.tid, has_tid) = (num()? as u32, true),
                "from_qpc" => a.from = num()?,
                "to_qpc" => (a.to, has_to) = (num()?, true),
                _ => {}
            }
        }
        if !has_tid || !has_to || a.to <= a.from {
            return Err(format!("stall {} needs tid and from_qpc < to_qpc", out.len()));
        }
        out.push(a);
        rest = body[end + 1..].trim_start().trim_start_matches(',').trim_start();
    }
    rest.starts_with(']').then_some(out).ok_or_else(|| "the stalls file must end with ]".into())
}

/// The names that go with a recording, as a small text file next to it.
pub fn known_text(k: &Known) -> String {
    let mut o = String::from("lagcam names 1\n");
    for (pid, p) in &k.processes {
        let _ = writeln!(o, "p\t{pid}\t{}\t{}\t{}", p.parent, p.name, p.path.as_deref().unwrap_or(""));
    }
    for (tid, pid) in &k.threads {
        let _ = writeln!(o, "t\t{tid}\t{pid}");
    }
    for (pid, at) in &k.born {
        let _ = writeln!(o, "b\t{pid}\t{at}");
    }
    for d in &k.drivers {
        let _ = writeln!(o, "d\t{}\t{}\t{}", d.base, d.size, d.name);
    }
    o
}

/// Damaged lines are skipped.
pub fn known_read(text: &str) -> Known {
    let mut k = Known::default();
    for line in text.lines() {
        let f: Vec<&str> = line.split('\t').collect();
        let n = |i: usize| f.get(i).and_then(|s| s.parse::<u64>().ok());
        match (f[0], n(1), n(2)) {
            ("p", Some(pid), Some(parent)) if f.len() >= 5 => {
                let path = Some(f[4].to_string()).filter(|p| !p.is_empty());
                k.processes.push((pid as u32, Process { name: f[3].into(), path, parent: parent as u32 }));
            }
            ("t", Some(tid), Some(pid)) => k.threads.push((tid as u32, pid as u32)),
            ("b", Some(pid), Some(at)) => k.born.push((pid as u32, at)),
            ("d", Some(base), Some(size)) if f.len() >= 4 => k.drivers.push(Driver { base, size, name: f[3].into() }),
            _ => {}
        }
    }
    k
}

/// `--name value` or `--name=value`.
pub fn option<'a>(args: &'a [String], name: &str) -> Option<&'a str> {
    args.iter().enumerate().find_map(|(i, a)| match a.strip_prefix(name)? {
        "" => args.get(i + 1).map(|s| s.as_str()),
        v => v.strip_prefix('='),
    })
}

/// A look must reach back over a freeze of 5 s (then Windows calls the window hung) and the second until we
/// check. Measured on 4 processors at 44,000 switches a second: 16 MB held 5.3 s, so 24 MB should hold 8 s.
/// More processors make more events, but with the delay session we stay under 32 MB.
pub fn ring_kb(cpus: u32) -> u32 {
    (cpus * 6 * 1024).clamp(24 * 1024, 32 * 1024 - 256)
}

/// Windows writes the ring piece by piece and waits for the disk after each. Measured on real Windows with 24 MB: pieces of
/// 128 KB take 0.55 s, of 1024 KB 0.13 s, and all that time small readings of others wait (see docs/WINDOWS.md). But
/// every processor fills a piece of its own, so with many processors large pieces would leave no history: three each.
pub fn piece_kb(cpus: u32) -> u32 {
    [1024, 512, 256, 128].into_iter().find(|kb| ring_kb(cpus) / kb >= 3 * cpus).unwrap_or(64)
}

fn part<const N: usize>(b: &[u8], i: usize) -> [u8; N] {
    b.get(i..i.saturating_add(N)).and_then(|s| s.try_into().ok()).unwrap_or([0; N])
}

pub struct Alive {
    /// Number, file name, number of the parent.
    pub processes: Vec<(u32, String, u32)>,
    /// Number, process.
    pub threads: Vec<(u32, u32)>,
}

/// Reads Windows' process list (SystemProcessInformation, 64-bit) that lay at address `base`. Windows gives the number
/// of an ended thread to a new one, so whoever was born after `until` (Windows' file time) is not in the recording
/// and would only take somebody else's place: left out. Born after `now` means that the clock was set back: kept.
/// Process: next at 0, thread count at 4, born at 32, name (length at 56, address at 64), number at 80, parent at 88.
/// Its threads follow from 256, 80 bytes each: born at 16, number at 48.
pub fn alive(b: &[u8], base: u64, until: u64, now: u64) -> Alive {
    let was_there = |born: u64| born <= until || born > now;
    let (u4, u8_) = (|i| u32::from_le_bytes(part(b, i)), |i| u64::from_le_bytes(part(b, i)));
    let mut a = Alive { processes: vec![], threads: vec![] };
    let mut i = 0;
    while i + 256 <= b.len() {
        if was_there(u8_(i + 32)) {
            let pid = u8_(i + 80) as u32;
            let at = u8_(i + 64).wrapping_sub(base) as usize;
            let len = u16::from_le_bytes(part(b, i + 56)) as usize;
            let name: Vec<u16> = b.get(at..at.saturating_add(len)).unwrap_or_default().chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
            a.processes.push((pid, if pid == 0 { "Idle".into() } else { String::from_utf16_lossy(&name) }, u8_(i + 88) as u32));
            for t in (0..u4(i + 4) as usize).map(|t| i + 256 + 80 * t).take_while(|t| t + 80 <= b.len()) {
                if was_there(u8_(t + 16)) {
                    a.threads.push((u8_(t + 48) as u32, pid));
                }
            }
        }
        match u4(i) as usize {
            0 => break,
            n => i += n,
        }
    }
    a
}

/// From the time since boot (in 0.1 microseconds) at which programs were started to the clock of the events; `now` and `qpc` are the
/// same moment on both. The idle process was always there. Measured by etl on three systems: 0.3 to 14.8 ms too early, never too late.
pub fn born(started: &[(u32, u64)], now: u64, qpc: u64, freq: u64) -> Vec<(u32, u64)> {
    let ago = |at: u64| (now.saturating_sub(at) as u128 * freq as u128 / 10_000_000) as u64;
    std::iter::once((0, 0)).chain(started.iter().map(|(pid, at)| (*pid, qpc.saturating_sub(ago(*at))))).collect()
}

/// What one program had to itself: process id, when it was born, private bytes.
pub type Held = (u32, u64, u64);

/// The memory of all programs at one moment. Taken once a minute while somebody is there.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Note {
    pub qpc: u64,
    /// Memory promised to everybody, programs and Windows itself, in bytes.
    pub used: u64,
    pub list: Vec<Held>,
    pub figures: Figures,
}

/// Only for our log, to see what they tell: per program what it has in memory, the most it ever had, and how often a page was missing
/// (bytes, bytes, count); per thread that we asked for the time it worked in Windows and in the program, in ms.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Figures {
    pub programs: Vec<(u32, [u64; 3])>,
    pub threads: Vec<(u32, [u64; 2])>,
}

/// From the answer of SystemProcessInformation, see `alive`: missing pages at 128, the most at 136, now at 144. Thread: kernel time
/// at 0, user time at 8.
pub fn figures(b: &[u8], tids: &[u32]) -> Figures {
    let (u4, u8_) = (|i| u32::from_le_bytes(part(b, i)), |i| u64::from_le_bytes(part(b, i)));
    let (mut f, mut i) = (Figures::default(), 0);
    while i + 256 <= b.len() {
        f.programs.push((u8_(i + 80) as u32, [u8_(i + 144), u8_(i + 136), u4(i + 128) as u64]));
        for t in (0..u4(i + 4) as usize).map(|t| i + 256 + 80 * t).take_while(|t| t + 80 <= b.len()) {
            let tid = u8_(t + 48) as u32;
            if tid != 0 && tids.contains(&tid) {
                f.threads.push((tid, [u8_(t) / 10_000, u8_(t + 8) / 10_000]));
            }
        }
        match u4(i) as usize {
            0 => break,
            n => i += n,
        }
    }
    f
}

/// One frozen program before and after, for the log: from the last note before the freeze and from the one right after it.
pub fn figures_text(pid: u32, tid: u32, before: Option<(&Figures, u64)>, after: &Figures) -> String {
    let program = |f: &Figures| f.programs.iter().find(|p| p.0 == pid).map(|p| p.1);
    let thread = |f: &Figures| f.threads.iter().find(|t| t.0 == tid).map(|t| t.1);
    let mb = |p: Option<[u64; 3]>| p.map_or("null".into(), |p| format!("{:?}", [p[0] >> 20, p[1] >> 20]));
    let two = [before.map(|b| b.0), Some(after)];
    let faults = two.map(|f| f.and_then(program).map_or("null".into(), |p| p[2].to_string())).join(",");
    let times = two.map(|f| f.and_then(thread).map_or("null".into(), |t| format!("{t:?}"))).join(",");
    let age = before.map_or("null".into(), |b| b.1.to_string());
    format!("\"before_mb\":{},\"after_mb\":{},\"faults\":[{faults}],\"thread_kernel_user_ms\":[{times}],\"age_ms\":{age}", mb(two[0].and_then(program)), mb(program(after)))
}

/// From the answer of SystemProcessInformation, see `alive`.
pub fn held(b: &[u8]) -> Vec<Held> {
    let u8_ = |i| u64::from_le_bytes(part(b, i));
    let (mut all, mut i) = (Vec::new(), 0);
    while i + 256 <= b.len() {
        all.push((u8_(i + 80) as u32, u8_(i + 32), u8_(i + 200)));
        match u32::from_le_bytes(part(b, i)) as usize {
            0 => break,
            n => i += n,
        }
    }
    all
}

/// The note to compare with: the newest that is 20 s older than the freeze, because whoever eats memory needs a while.
/// If there is none, the newest from before the freeze. Older than 150 s is not "a moment ago" any more.
pub fn note_before(notes: &[Note], from: u64, freq: u64) -> Option<&Note> {
    let age = |n: &Note| from.checked_sub(n.qpc).map(|d| qpc_ms(d, freq)).filter(|ms| *ms <= 150_000);
    let best = |least: u64| notes.iter().filter(|n| age(n).is_some_and(|ms| ms >= least)).max_by_key(|n| n.qpc);
    best(20_000).or_else(|| best(0))
}

/// The least memory that was free around one freeze. `free`: clock and free bytes, one per heartbeat and one at the look.
/// Without one from the freeze itself the nearest counts; if that is more than 2 s away, we do not know.
pub fn least_free(free: &[(u64, u64)], from: u64, to: u64, freq: u64) -> Option<u64> {
    let away = |f: &(u64, u64)| qpc_ms(from.saturating_sub(f.0).max(f.0.saturating_sub(to)), freq);
    let during = free.iter().filter(|f| away(f) <= 500).map(|f| f.1).min();
    during.or_else(|| free.iter().filter(|f| away(f) <= 2_000).min_by_key(|f| away(f)).map(|f| f.1))
}

/// All memory of the computer, then `clock:free` for every moment we know. The way back is `free_read`.
pub fn free_text(total: u64, free: &[(u64, u64)]) -> String {
    free.iter().fold(total.to_string(), |s, f| s + &format!(" {}:{}", f.0, f.1)) + "\n"
}

pub fn free_read(line: &str) -> (u64, Vec<(u64, u64)>) {
    let mut words = line.split(' ');
    let total = words.next().and_then(|w| w.parse().ok()).unwrap_or(0);
    (total, words.filter_map(|w| w.split_once(':')).filter_map(|(t, n)| Some((t.parse().ok()?, n.parse().ok()?))).collect())
}

/// For the helper: one line about all, then `pid now before name` for each program. `-` = it was not there before.
pub fn memory_text(now: &Note, names: &[(u32, String)], before: Option<&Note>, freq: u64) -> String {
    let old: HashMap<(u32, u64), u64> = before.iter().flat_map(|n| &n.list).map(|(pid, born, bytes)| ((*pid, *born), *bytes)).collect();
    let sum = |n: &Note| n.list.iter().map(|h| h.2).sum::<u64>();
    let mut s = format!("{} {}", now.used, sum(now));
    if let Some(b) = before {
        s += &format!(" {} {} {}", b.used, sum(b), qpc_ms(now.qpc.saturating_sub(b.qpc), freq));
    }
    s += "\n";
    for (pid, born, bytes) in &now.list {
        let name = names.iter().find(|n| n.0 == *pid).map_or("", |n| &n.1);
        let before = old.get(&(*pid, *born)).map_or("-".into(), u64::to_string);
        s += &format!("{pid} {bytes} {before} {}\n", name.replace(['\r', '\n'], " "));
    }
    s
}

/// The way back, and a few words for the log. If the memory in use grew by much more than all programs together, it went
/// somewhere we cannot see (Windows, a driver, shared memory). Then the list would point at the wrong one: no list.
pub fn memory_read(text: &str) -> (Vec<MemoryUse>, String) {
    const MB: u64 = 1 << 20;
    let mut lines = text.lines();
    let head: Vec<u64> = lines.next().unwrap_or("").split(' ').filter_map(|n| n.parse().ok()).collect();
    let mut all: Vec<MemoryUse> = lines
        .filter_map(|l| {
            let mut f = l.splitn(4, ' ');
            let (pid, now, before, name) = (f.next()?.parse().ok()?, f.next()?.parse().ok()?, f.next()?, f.next()?);
            Some(MemoryUse { pid, name: name.into(), now, before: before.parse().ok() })
        })
        .filter(|m| m.pid != 0)
        .collect();
    let [used, sum, used_before, sum_before, age_ms] = head[..] else {
        return (all, "\"note\":false".into());
    };
    let grew = used.saturating_sub(used_before);
    let unseen = grew.saturating_sub(sum.saturating_sub(sum_before));
    let elsewhere = unseen > (512 * MB).max(grew / 2);
    let growth = |m: &MemoryUse| m.now.saturating_sub(m.before.unwrap_or(0));
    let top = all.iter().max_by_key(|m| growth(m)).map_or(String::new(), |m| format!(",\"most\":{},\"most_mb\":{}", quote(&m.name), growth(m) / MB));
    let words = format!("\"note\":true,\"age_ms\":{age_ms},\"grew_mb\":{},\"unseen_mb\":{},\"elsewhere\":{elsewhere}{top}", grew / MB, unseen / MB);
    if elsewhere {
        all.clear();
    }
    (all, words)
}

/// Size of the ring and of one buffer in KB.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ring {
    pub kb: u32,
    pub buffer_kb: u32,
    /// Only to measure what the events cost: 1 = without clock and network, 2 = without disk and drivers too, 3 = without wake-ups too.
    pub less: u8,
}

/// Every processor fills its own buffer, so many processors need smaller ones to share the ring fairly.
/// `--ring-kb` and `--buffer-kb` are for tests that lose events on purpose.
pub fn ring(cpus: u32, args: &[String]) -> Ring {
    let n = |name: &str, or: u32| option(args, name).and_then(|s| s.parse().ok()).unwrap_or(or);
    Ring { kb: n("--ring-kb", ring_kb(cpus)).clamp(64, 32 * 1024), buffer_kb: n("--buffer-kb", piece_kb(cpus)).clamp(4, 1024), less: args.iter().any(|a| a == "--plain") as u8 }
}

/// Our folders are called PRODUCT-<process>-<clock>. Which process made this one? None = not ours.
pub fn folder_owner(name: &str, product: &str) -> Option<u32> {
    let (pid, clock) = name.strip_prefix(product)?.strip_prefix('-')?.split_once('-')?;
    clock.parse::<u64>().ok()?;
    pid.parse().ok()
}

/// Whose recording a command starts and must end: the program's own (true), the tests' (false) or none.
/// The helper `analyze` has none: if it falls over a damaged file, the recording of its parent goes on.
pub fn recording_of(command: Option<&str>) -> Option<bool> {
    match command {
        Some("tray") => Some(true),
        Some("record" | "watch" | "check" | "slowdown" | "disk" | "squeeze" | "hold" | "readback") => Some(false),
        _ => None,
    }
}

/// Standard error of the mean.
pub fn spread(v: &[f64]) -> f64 {
    let (n, mean) = (v.len() as f64, v.iter().sum::<f64>() / v.len() as f64);
    (v.iter().map(|x| (x - mean).powi(2)).sum::<f64>() / (n - 1.0).max(1.0) / n).sqrt()
}

/// Mean and standard error of the relative slowdown in percent, from (without, with) pairs.
pub fn slowdown(pairs: &[(f64, f64)]) -> (f64, f64) {
    let d: Vec<f64> = pairs.iter().filter(|p| p.0 > 0.0).map(|(a, b)| (b - a) / a * 100.0).collect();
    let n = d.len() as f64;
    let mean = d.iter().sum::<f64>() / n.max(1.0);
    let var = d.iter().map(|x| (x - mean).powi(2)).sum::<f64>() / (n - 1.0).max(1.0);
    (mean, if n < 2.0 { f64::INFINITY } else { (var / n).sqrt() })
}

#[cfg(test)]
mod tests {
    use super::*;
    const F: u64 = 10_000_000;

    fn wide(s: &str) -> Vec<u8> {
        s.encode_utf16().chain([0]).flat_map(|u| u.to_le_bytes()).collect()
    }
    fn found(tid: u32, from_ms: u64, to_ms: u64) -> Found {
        Found { pid: 1, tid, from: ms_qpc(from_ms, F), to: ms_qpc(to_ms, F), by: By::Win32k, front: true, name: String::new(), raw: String::new(), asker: 0, starting: false, again: false, own_ms: 0 }
    }
    fn verdict(ms: u64, sure: Sure) -> Verdict {
        Verdict { culprit: Culprit::Program { name: "A \"b\".exe".into(), pid: 7 }, how: How::HeldLock, sure, chain: vec![], shares: vec![], took: ms * 1_000_000 }
    }

    #[test]
    fn when_a_program_was_started_on_the_clock_of_the_events() {
        // The computer runs for a year; 0.1 microseconds times ticks do not fit into 64 bits any more.
        let (year, f) = (365 * 86_400 * 10_000_000u64, 10_000_000);
        let b = born(&[(4, 6_000_000), (7, year - 25_000_000), (8, year + 5)], year, year, f);
        assert_eq!(b, [(0, 0), (4, 6_000_000), (7, year - 25_000_000), (8, year)]);
        // The counter was started later than the other clock: nobody is born before it.
        assert_eq!(born(&[(4, 10)], 50_000_000, 3_000, 1_000)[1], (4, 0));
        let k = Known { born: b, ..Known::default() };
        assert_eq!(known_read(&known_text(&k)), k);
    }

    #[test]
    fn figures_of_the_frozen_program_are_read_and_told() {
        // Two programs, the second with two threads, laid out as Windows does.
        let mut b = vec![0u8; 256 + 256 + 160];
        let mut put = |at: usize, v: u64| b[at..at + 8].copy_from_slice(&v.to_le_bytes());
        for (at, v) in [(0, 256), (80, 4), (144, 1 << 20), (136, 2 << 20), (128, 7)] {
            put(at, v);
        }
        for (at, v) in [(0, 2 << 32), (80, 9), (144, 50 << 20), (136, 80 << 20), (128, 1_234), (256 + 48, 91), (336, 30_000), (336 + 8, 150_000), (336 + 48, 92)] {
            put(256 + at, v);
        }
        let f = figures(&b, &[92, 5]);
        assert_eq!((f.programs.len(), f.programs[1], &f.threads[..]), (2, (9, [50 << 20, 80 << 20, 1_234]), &[(92, [3, 15])][..]));
        assert_eq!(figures_text(9, 92, None, &f), "\"before_mb\":null,\"after_mb\":[50, 80],\"faults\":[null,1234],\"thread_kernel_user_ms\":[null,[3, 15]],\"age_ms\":null");
        assert!(figures_text(8, 92, Some((&f, 40)), &f).starts_with("\"before_mb\":null,\"after_mb\":null,\"faults\":[null,null],\"thread_kernel_user_ms\":[[3, 15],[3, 15]],\"age_ms\":40"));
        assert_eq!(figures(&b[..100], &[92]), Figures::default());
    }

    #[test]
    fn a_message_that_comes_late_shows_a_freeze() {
        assert_eq!([late_ms(1_000, 1_016), late_ms(1_000, 1_499), late_ms(1_000, 1_500), late_ms(u32::MAX - 999, 1_000)], [None, None, Some(500), Some(2_000)]);
        assert_eq!([late_ms(1_000, 990), late_ms(1_000, 61_000)], [None, None], "nonsense, or the computer slept");
    }

    #[test]
    fn memory_is_short_when_pages_are_written_out() {
        const GB: u64 = 1 << 30;
        let mut m = Shortage::default();
        assert!(!m.add(1_000, 4_294_000_000, 2 * GB, 16 * GB), "it counts from the start of the computer");
        assert!(!m.due(1_900) && m.due(2_000));
        assert!(!m.add(2_000, 4_294_000_090, 2 * GB, 16 * GB), "a few are nothing");
        // 100,000 a second, past the end of 32 bits.
        let written = |s: u32| 4_294_000_090u32.wrapping_add(100_000 * s);
        assert!((1..=20).all(|s| m.add(2_000 + 1_000 * s as u64, written(s), 2 * GB, 16 * GB)));
        // It stops: short for as long as some of it lies within 10 s, and for 2 s more.
        let still = (21..60).take_while(|s| m.add(2_000 + 1_000 * s, written(20), 2 * GB, 16 * GB)).count();
        assert!((9..=12).contains(&still), "{still}");
        assert!(m.add(90_000, written(20), GB / 4 - 1, 16 * GB) && !m.add(101_000, written(20), GB / 4, 16 * GB));
        assert!(!m.add(200_000, written(20), 130 << 20, 4 * GB) && m.add(201_000, written(20), 120 << 20, 4 * GB));
        assert!(!Shortage::default().add(1, 0, 0, 0), "Windows does not say it");
        // A burst within less than a second counts as one second's worth.
        let mut m = Shortage::default();
        assert!(!m.add(0, 0, 3 * GB, 16 * GB) && !m.add(100, 500, 3 * GB, 16 * GB) && m.add(200, 501, 3 * GB, 16 * GB));
        // Whoever took it ends: a quarter is free again, so nobody waits any longer.
        let mut m = Shortage::default();
        assert!(!m.add(0, 0, 2 * GB, 16 * GB) && m.add(1_000, 100_000, 2 * GB, 16 * GB) && m.add(2_000, 100_000, 4 * GB, 16 * GB));
        assert!(m.add(3_000, 200_000, 6 * GB, 16 * GB), "it is still being written");
        assert!(!m.add(4_000, 200_100, 4 * GB + 1, 16 * GB) && !m.add(5_000, 200_100, 2 * GB, 16 * GB), "what was written before does not count again");
        assert!(m.add(6_000, 300_000, 2 * GB, 16 * GB));
    }

    #[test]
    fn a_look_that_was_a_burden_is_followed_by_a_rest() {
        let mut l = Limits::default();
        assert!(l.allow(0, 500, 0, 0).is_ok());
        l.burden(100, 120, false);
        assert!(l.allow(1_600, 500, 1_500, 0).is_ok(), "a quick disk: as always");
        l.burden(4_000, 2_400, false);
        assert_eq!(l.allow(27_000, 500, 2_000, 0), Err(No::Never(SLOW_DISK)), "24 s after a save of 2.4 s");
        assert!(l.allow(28_000, 500, 2_000, 0).is_ok());
        l.burden(28_100, 100, true);
        assert_eq!(l.allow(60_000, 500, 2_000, 0), Err(No::Never(NO_MEMORY)));
        assert_eq!(l.allow(61_000, 60_000, 2_000, 0), Err(No::Never(NO_MEMORY)), "one look, then none, however long it was");
        l.memory_is_back();
        assert!(l.allow(62_000, 500, 2_000, 0).is_ok());
        l.burden(62_100, 100, true);
        assert_eq!(l.allow(662_000, 500, 2_000, 0), Err(No::Never(NO_MEMORY)));
        assert!(l.allow(662_100, 500, 2_000, 0).is_ok(), "ten minutes later once more");
        l.burden(662_200, 3_000, false);
        l.memory_is_back();
        assert_eq!(l.allow(670_000, 500, 2_000, 0), Err(No::Never(SLOW_DISK)), "the disk is another matter");
        let mut test = Limits { off: true, ..Limits::default() };
        test.burden(0, 9_000, true);
        assert!(test.allow(1, 200, 0, 0).is_ok());
    }

    #[test]
    fn a_save_that_failed_does_not_make_us_unsure_for_ever() {
        let mut l = Losses::default();
        assert_eq!(l.saved(10, 0, 0), [0, 0]);
        l.failed(100, 2);
        assert_eq!(l.saved(150, 2, 2), [2, 2], "the disk has room again");
        assert_eq!(l.saved(250, 2, 2), [2, 2]);
        l.failed(300, 3);
        l.failed(310, 5);
        assert_eq!(l.saved(305, 5, 5), [2, 5], "this freeze began before a save that failed");
        assert_eq!(l.saved(400, 5, 5), [5, 5]);
        l.failed(500, 6);
        assert_eq!(l.saved(600, 10, 6), [6, 10], "four events were lost as well, and they count");
        assert_eq!(l.saved(700, 11, 7), [10, 11], "a buffer that is missing in this very file counts");
    }

    #[test]
    fn delay_events_follow_the_manifest() {
        let mut d = Vec::new();
        for n in [0x808u32, 640, 11, 22] {
            d.extend(n.to_le_bytes());
        }
        d.extend(wide("Edit"));
        d.extend(wide("Notepad"));
        d.extend(wide(r"\Device\HarddiskVolume3\Windows\notepad.exe"));
        d.extend([0; 12]);
        let f = delay_event(38, &d, 100 * F, F, 5, 6).unwrap();
        assert_eq!((f.ms(F), f.to, f.front, f.name.as_str()), (640, 100 * F, true, "notepad.exe"));
        // 37 has one number less: the same bytes would mean something else
        let mut e = Vec::new();
        for n in [0x8u32, 11, 333] {
            e.extend(n.to_le_bytes());
        }
        e.extend(wide("a"));
        e.extend(wide("b"));
        e.extend(wide("c.exe"));
        let f = delay_event(37, &e, 100 * F, F, 5, 6).unwrap();
        assert_eq!((f.ms(F), f.front, f.name.as_str()), (333, false, "c.exe"));
        assert!(delay_event(35, &d, 1, F, 5, 6).is_none());
        for cut in 0..e.len() {
            let _ = delay_event(37, &e[..cut], 1, F, 5, 6); // must not panic
        }
    }

    #[test]
    fn only_felt_freezes_count() {
        let front = Facts { was_front: true, ..Facts::default() };
        assert!(felt(&found(1, 0, 300), &front, F).is_ok());
        assert!(felt(&found(1, 0, 199), &front, F).is_err());
        let mut back = found(1, 0, 300);
        back.front = false;
        assert!(felt(&back, &Facts::default(), F).is_err());
        assert!(felt(&back, &front, F).is_ok());
        assert!(felt(&found(1, 0, 300), &Facts { debugged: true, ..front }, F).is_err());
        assert!(felt(&found(1, 0, 300), &Facts { others: true, ..front }, F).is_err());
        assert!(felt(&found(1, 0, 300), &Facts { input_ago_ms: AWAY_MS + 301, ..front }, F).is_err());
        assert_eq!(felt(&found(1, 0, 300), &Facts { awake_ms: Some(2_000), ..front }, F), Err(WOKE_UP));
        assert_eq!(felt(&found(1, 0, 300), &Facts { awake_ms: Some(10_299), ..front }, F), Err(WOKE_UP), "began 9.999 s after waking up");
        assert_eq!(felt(&found(1, 0, 300), &Facts { awake_ms: Some(10_300), ..front }, F), Ok(()));
        // An hour of sleep in the middle of it: only what came after waking up was felt.
        let mut slept = found(1, 1_000, 3_601_000);
        after_sleep(&mut slept, Some(700), F);
        assert_eq!((slept.ms(F), slept.to), (700, ms_qpc(3_601_000, F)));
        let mut later = found(1, 0, 300);
        after_sleep(&mut later, Some(300), F);
        assert_eq!(later.ms(F), 300);
        assert!(felt(&found(1, 0, 90_000), &Facts { input_ago_ms: AWAY_MS + 60_000, ..front }, F).is_ok());
    }

    #[test]
    fn overlapping_reports_are_one_freeze() {
        let m = merge(vec![found(1, 0, 300), found(2, 0, 250), found(1, 100, 700), found(1, 900, 1200)]);
        assert_eq!(m.iter().map(|f| (f.tid, f.ms(F))).collect::<Vec<_>>(), [(1, 700), (1, 300), (2, 250)]);
    }

    #[test]
    fn the_longer_report_wins_and_keeps_its_numbers() {
        let mut windows = found(5, 1_000, 1_600);
        windows.raw = "\"id\":38".into();
        let mut asked = found(5, 1_195, 1_605);
        asked.by = By::Ask;
        let m = merge(vec![asked.clone(), windows]);
        assert_eq!((m.len(), m[0].from, m[0].to, m[0].by), (1, ms_qpc(1_000, F), ms_qpc(1_605, F), By::Win32k));
        // The other way round: the report without numbers begins first.
        let (mut early, mut late) = (asked, found(5, 1_300, 1_600));
        early.from = ms_qpc(900, F);
        late.raw = "\"id\":38".into();
        let m = merge(vec![late, early]);
        assert_eq!((m[0].from, m[0].raw.as_str()), (ms_qpc(900, F), "\"id\":38"));
    }

    #[test]
    fn a_hang_gets_its_full_length_later() {
        let h = |at, victim: &str, ms| Hiccup { at, victim: victim.into(), verdict: verdict(ms, Sure::Likely), complete: true, unrecorded: Default::default() };
        let mut all = vec![h(100, "a.exe", 5_000), h(1_000, "a.exe", 5_000), h(1_001, "b.exe", 300)];
        assert!(grow(&mut all, "a.exe", 31_000, 1_026));
        let ms: Vec<u64> = all.iter().map(|h| h.verdict.took / 1_000_000).collect();
        assert_eq!(ms, [5_000, 31_000, 300]);
        assert!(!grow(&mut all, "c.exe", 9_000, 1_026), "nothing about this program yet");
        assert!(!grow(&mut all, "a.exe", 9_000, 9_000), "that was long ago");
        assert!(grow(&mut all, "a.exe", 100, 1_026) && all[1].verdict.took == 31_000_000_000, "never shorter");
    }

    #[test]
    fn the_answer_at_the_end_replaces_the_early_one() {
        let h = |at, victim: &str, ms, sure| Hiccup { at, victim: victim.into(), verdict: verdict(ms, sure), complete: true, unrecorded: Default::default() };
        let mut all = vec![h(900, "a.exe", 700, Sure::Likely), h(1_000, "a.exe", 30_000, Sure::Unsure), h(1_005, "b.exe", 300, Sure::Likely)];
        assert!(replace(&mut all, &h(1_020, "a.exe", 50_000, Sure::Certain)));
        assert_eq!((all.len(), all[1].at, all[1].verdict.sure, all[0].at), (3, 1_020, Sure::Certain, 900));
        assert!(!replace(&mut all, &h(1_040, "a.exe", 600, Sure::Likely)), "a new freeze of the same program");
        // The second look failed or did not reach back far enough: it must not wipe out what the first one had proven.
        let second = |all: &[Hiccup]| (all[1].verdict.sure, all[1].verdict.took / 1_000_000);
        assert!(replace(&mut all, &Hiccup { complete: false, ..h(1_022, "a.exe", 52_000, Sure::Unsure) }));
        assert_eq!(second(&all), (Sure::Certain, 52_000), "only the length is new");
        // A whole recording that includes the end has seen more than the first look, also if it says "not sure".
        assert!(replace(&mut all, &h(1_023, "a.exe", 53_000, Sure::Unsure)));
        assert_eq!(second(&all), (Sure::Unsure, 53_000));
        assert!(!replace(&mut all, &h(1_006, "c.exe", 9_000, Sure::Likely)), "another program");
    }

    #[test]
    fn an_answer_that_had_to_wait_takes_its_own_place() {
        let h = |at, victim: &str, ms, unrecorded: Unrecorded| Hiccup { at, victim: victim.into(), verdict: verdict(ms, Sure::Unsure), complete: false, unrecorded };
        let (wait, answer) = (Unrecorded::Memory, Unrecorded::Recorded);
        let mut all = vec![h(100, "a.exe", 900, wait), h(100, "a.exe", 300, wait), h(101, "a.exe", 1_400, wait), h(101, "b.exe", 1_400, wait)];
        // The clock of the answer may be a second off, its length a little shorter.
        for new in [h(101, "a.exe", 298, answer), h(101, "a.exe", 1_390, answer), h(99, "a.exe", 905, answer)] {
            assert!(replace(&mut all, &new));
        }
        let now: Vec<_> = all.iter().map(|h| (h.verdict.took / 1_000_000, h.unrecorded == wait)).collect();
        assert_eq!(now, [(905, false), (298, false), (1_390, false), (1_400, true)]);
        assert!(replace(&mut all, &h(101, "b.exe", 1_400, Unrecorded::TooLate)) && all[3].unrecorded == Unrecorded::TooLate, "the last word");
    }

    #[test]
    fn freezes_in_a_row_are_not_the_same_freeze() {
        let mut done = vec![(5, ms_qpc(1_000, F), false), (6, ms_qpc(30_000, F), true)];
        assert_eq!(seen(&mut done, &found(5, 700, 1_010), F), Seen::Known, "the other reporter");
        assert_eq!(seen(&mut done, &found(5, 984, 2_812), F), Seen::New, "begins one clock tick too early");
        assert_eq!(seen(&mut done, &found(7, 700, 1_000), F), Seen::New, "another thread");
        let back = found(6, 100, 50_000);
        assert_eq!(seen(&mut done, &Found { by: By::Hung, ..back.clone() }, F), Seen::New);
        assert_eq!(seen(&mut done, &back, F), Seen::CameBack);
        assert_ne!(seen(&mut done, &back, F), Seen::CameBack, "only once");
    }

    #[test]
    fn all_reports_about_one_freeze_come_together() {
        let heart = |from, to| Found { by: By::Heartbeat, name: String::new(), ..found(99, from, to) };
        assert!(heart(0, 500).desktop() && !found(1, 0, 500).desktop());
        assert_eq!(patience(&[found(1, 0, 500)]), 1);
        assert_eq!(patience(&[heart(0, 500)]), 4, "the window in front will have a side of its own");
        assert_eq!(patience(&[heart(0, 500), found(1, 100, 600)]), 1);
        assert_eq!(patience(&[heart(0, 500), found(1, 600, 900)]), 4, "that is another freeze");
        let mut done = vec![(5, ms_qpc(1_000, F), false)];
        assert_eq!(seen(&mut done, &heart(500, 1_050), F), Seen::Known, "the window was dealt with");
        assert_eq!(seen(&mut done, &heart(500, 1_900), F), Seen::New);
        // Asked and reported: what Windows says needs no proof from the recording.
        let asked = Found { by: By::Ask, asker: 42, ..found(5, 0, 700) };
        let m = merge(vec![found(5, 100, 690), asked.clone()]);
        assert_eq!((m.len(), m[0].asker, m[0].by == By::Win32k, m[0].ms(F)), (1, 0, true, 700));
        assert_eq!(merge(vec![asked])[0].asker, 42);
        // Hung for long, answered early, and now it answers us again.
        assert_eq!(seen(&mut [(5, ms_qpc(300, F), true)], &m[0], F), Seen::CameBack);
    }

    #[test]
    fn free_memory_belongs_to_the_moment_of_the_freeze() {
        let free: Vec<(u64, u64)> = [(1_000, 900), (2_000, 50), (3_000, 700), (9_000, 5)].map(|(ms, n)| (ms_qpc(ms, F), n)).to_vec();
        let least = |from, to| least_free(&free, ms_qpc(from, F), ms_qpc(to, F), F);
        assert_eq!(least(1_900, 2_900), Some(50));
        assert_eq!(least(2_600, 3_400), Some(700), "short before and after, not in this freeze");
        assert_eq!(least(4_000, 4_500), Some(700), "nothing nearer than 1 s");
        assert_eq!(least(5_100, 6_000), None, "too far away to say anything");
        assert_eq!(free_read(free_text(1_000, &free).trim_end()), (1_000, free));
        assert_eq!(free_read(""), (0, vec![]));
        assert_eq!(free_read("x 1:2 3 4: :5"), (0, vec![(1, 2)]));
    }

    #[test]
    fn every_processor_has_three_pieces() {
        for (cpus, kb) in [(1, 1024), (4, 1024), (8, 1024), (12, 512), (16, 512), (32, 256), (64, 128), (128, 64)] {
            assert_eq!(piece_kb(cpus), kb, "{cpus} processors");
            assert!(ring_kb(cpus) / kb >= 3 * cpus);
        }
    }

    #[test]
    fn who_grew_is_seen_only_if_it_can_be() {
        const GB: u64 = 1 << 30;
        let note = |s: u64, used: u64, list: &[Held]| Note { qpc: s * F, used, list: list.to_vec(), ..Note::default() };
        let notes = [note(100, 0, &[]), note(160, 0, &[])];
        let at = |s: u64| note_before(&notes, s * F, F).map(|n| n.qpc / F);
        assert_eq!([at(200), at(170), at(99), at(320)], [Some(160), Some(100), None, None]);
        assert_eq!(note_before(&notes[1..], 165 * F, F).map(|n| n.qpc / F), Some(160), "better than nothing");

        // 7 grew by 3 GB. 8 is a new program with the number of one that has ended. 9 has always been big.
        let before = note(100, 10 * GB, &[(7, 1, GB), (8, 1, 2 * GB), (9, 1, 6 * GB)]);
        let list = [(7, 1, 4 * GB), (8, 5, GB), (9, 1, 6 * GB)];
        let names = [(7, "eats all.exe".to_string()), (8, "b.exe".into()), (9, "c.exe".into())];
        let read = |used: u64, before: Option<&Note>| memory_read(&memory_text(&note(160, used, &list), &names, before, F));
        let (all, words) = read(12 * GB, Some(&before));
        assert_eq!(all[0], MemoryUse { pid: 7, name: "eats all.exe".into(), now: 4 * GB, before: Some(GB) });
        assert_eq!((all[1].before, all[2].before), (None, Some(6 * GB)));
        assert!(words.contains("\"age_ms\":60000") && words.contains(r#""elsewhere":false,"most":"eats all.exe","most_mb":3072"#), "{words}");
        // 8 GB more in use, but all programs together have only 2 more: it went where we cannot see.
        let (all, words) = read(18 * GB, Some(&before));
        assert!(all.is_empty() && words.contains(r#""unseen_mb":6144,"elsewhere":true"#), "{words}");
        let (all, words) = read(12 * GB, None);
        assert!(all.len() == 3 && all.iter().all(|m| m.before.is_none()) && words == "\"note\":false");
        for damaged in ["", "x y\n7\n8 1\n\n9 a - z", "1 2 3 4\n"] {
            assert!(memory_read(damaged).0.is_empty());
        }
    }

    #[test]
    fn without_a_recording_only_own_work_is_named() {
        let f = Found { by: By::Ask, own_ms: 640, ..found(5, 1_000, 1_700) };
        let v = without_recording(&f, F);
        assert_eq!((v.culprit, v.how, v.sure), (Culprit::Itself, How::OwnWork, Sure::Likely));
        assert!(v.took == 700_000_000 && v.chain[0].took == 640_000_000);
        for other in [Found { own_ms: 620, ..f.clone() }, Found { own_ms: 0, ..f.clone() }, Found { by: By::Heartbeat, ..f.clone() }, Found { by: By::Hung, ..f.clone() }, Found { to: f.from, ..f.clone() }] {
            assert_eq!(without_recording(&other, F).culprit, Culprit::Unknown, "{other:?}");
        }
        // Windows' own report may say that it began earlier: then our number covers less of it.
        let longer = Found { own_ms: 0, ..found(5, 900, 1_700) };
        let both = merge(vec![f, longer]);
        assert!(both.len() == 1 && both[0].own_ms == 640);
        assert_eq!(without_recording(&both[0], F).culprit, Culprit::Unknown);
    }

    #[test]
    fn freezes_wait_for_the_next_look() {
        let mut waiting = Vec::new();
        assert!(queue(&mut waiting, (1..=6).map(|n| found(n, 0, 300 * n as u64)).collect()).is_empty());
        let left = queue(&mut waiting, (7..=20).map(|n| found(n, 0, 250)).collect());
        assert!(left.len() == 4 && left.iter().all(|f| f.tid > 6), "never dropped without a word");
        assert_eq!(waiting.iter().map(|f| f.tid).take(6).collect::<Vec<_>>(), [6, 5, 4, 3, 2, 1]);
        assert_eq!(waiting.len(), 16);
        let mut l = Limits::default();
        assert_eq!(l.allow(0, 300, 0, 0), Ok(()));
        assert_eq!(l.allow(500, 36_000, 100, 300), Err(No::Later), "perhaps more of them come");
        assert_eq!(l.allow(1_600, 36_000, 1_200, 300), Ok(()));
        assert_eq!(l.allow(2_900, 36_000, 1_200, 300), Ok(()));
        assert_eq!(l.allow(4_999, 36_000, 2_000, 300), Err(No::Later));
        assert_eq!(l.allow(5_000, 36_000, 2_000, 300), Ok(()));
        assert_eq!(l.allow(9_999, 36_000, 4_000, 300), Err(No::Later), "one per 5 s in the long run");
        let mut slow = Limits::default();
        assert_eq!(slow.allow(0, 300, 0, 0), Ok(()));
        assert_eq!(slow.allow(2_600, 300, 0, 2_500), Ok(()), "a slow disk: no time to wait for more");
    }

    /// `n` freezes of 0.3 s, `gap` ms apart; a look takes 0.3 s. How long does the longest answer take, how many take more
    /// than 2 s, and how many looks?
    fn row(n: u64, gap: u64) -> (u64, usize, usize) {
        let (mut l, mut waiting, mut busy, mut worst, mut late) = (Limits::default(), Vec::<u64>::new(), 0, 0, 0);
        for now in (0..60_000).step_by(100) {
            waiting.extend((1..=n).map(|i| i * (gap + 300)).filter(|end| *end <= now && *end > now.saturating_sub(100)));
            let Some(first) = waiting.iter().min().copied() else { continue };
            if now >= busy && l.allow(now, 300, now - first, 300).is_ok() {
                (busy, worst) = (now + 300, worst.max(now + 300 - first));
                late += waiting.iter().filter(|end| now + 300 - **end > 2_000).count();
                waiting.clear();
            }
        }
        assert!(waiting.is_empty());
        (worst, late, l.looks.len())
    }

    #[test]
    fn freezes_in_a_row_are_answered_in_time() {
        for (n, gap) in [(3, 100), (3, 300), (3, 700), (3, 1_500), (5, 100), (5, 300), (5, 700)] {
            let (worst, _, looks) = row(n, gap);
            assert!(worst <= 2_000 && looks <= 3, "{n}, {gap} ms apart: {worst} ms, {looks} looks");
        }
        // Honest limit: of ten, some of the last ones wait for the next look.
        for gap in [500, 700, 1_500] {
            let (worst, late, looks) = row(10, gap);
            assert!((2_000..=5_400).contains(&worst) && late <= 4 && looks <= 7, "{gap} ms apart: {worst} ms, {late} late, {looks} looks");
        }
    }

    #[test]
    fn a_slow_helper_does_not_hold_up_the_rest() {
        assert!(may_overlap(0, 0, true) && !may_overlap(1, 1_999, false) && !may_overlap(1, 2_000, true) && may_overlap(2, 2_000, false) && !may_overlap(3, 60_000, false));
    }

    #[test]
    fn never_more_than_a_tenth_of_the_time_writing() {
        // An hour of freezes, each much longer than the last, on a disk that needs 1, 3 or 12 s for our 24 MB.
        for save in [1_000, 3_000, 12_000] {
            let (mut l, mut now, mut wrote, mut looks, mut took) = (Limits::default(), 0, 0, 0, 2_000);
            while now < 3_600_000 {
                now += 1_000;
                if l.allow(now, took, 2_000, 0).is_ok() {
                    (now, wrote, looks, took) = (now + save, wrote + save, looks + 1, 4 * took.min(1 << 50));
                    l.burden(now, save, false);
                }
            }
            assert!(10 * wrote <= now + 60_000 + 20 * save && looks >= 20, "{save}: {wrote} of {now}, {looks} looks");
        }
    }

    #[test]
    fn looks_get_dearer() {
        let mut l = Limits::default();
        for i in 0..20 {
            assert!(l.allow(i * 5_000, 200, 2_000, 0).is_ok());
        }
        assert!(l.allow(110_000, 399, 0, 0).is_err());
        assert!(l.allow(110_000, 400, 0, 0).is_ok());
        let n = (0..1000).filter(|i| l.allow(120_000 + i * 10_000 / 3, 60_000, 2_000, 0).is_ok()).count();
        assert_eq!(n, 39, "never more than 60 in an hour");
        assert!(l.allow(10_000_000, 200, 0, 0).is_ok(), "an hour later it is cheap again");
        l.off = true;
        assert!(l.allow(10_000_001, 200, 0, 0).is_ok());
    }

    #[test]
    fn few_notes_and_no_repeats() {
        let mut n = Notes::default();
        assert!(n.allow(1, "a", &verdict(500, Sure::Likely)));
        assert!(!n.allow(1, "a", &verdict(900, Sure::Certain)));
        assert!(!n.allow(1, "b", &verdict(900, Sure::Unsure)));
        assert!(!n.allow(1, "b", &verdict(300, Sure::Certain)));
        assert!(n.allow(1, "b", &verdict(500, Sure::Likely)));
        assert!(n.allow(1, "c", &verdict(500, Sure::Likely)));
        assert!(!n.allow(1, "d", &verdict(500, Sure::Likely)));
        assert!(n.allow(2, "a", &verdict(500, Sure::Likely)));
        let own = |ms| Verdict { culprit: Culprit::Itself, how: How::OwnWork, ..verdict(ms, Sure::Certain) };
        assert!(!n.allow(2, "own", &own(1_999)) && n.shown.len() == 1, "it must not use up one of the three either");
        assert!(n.allow(2, "own", &own(2_000)));
    }

    #[test]
    fn stalls_file() {
        let s = read_stalls("[{\"pid\":123,\"tid\":456,\"from_qpc\":10, \"to_qpc\":20},\n {\"tid\":1,\"from_qpc\":1,\"to_qpc\":2,\"kind\":\"x\"}]").unwrap();
        assert_eq!(s[0], Asked { pid: 123, tid: 456, from: 10, to: 20 });
        assert_eq!(s.len(), 2);
        assert!(read_stalls("[]").unwrap().is_empty());
        for bad in ["", "{}", "[{\"tid\":1}]", "[{\"tid\":1,\"from_qpc\":5,\"to_qpc\":5}]", "[{\"tid\":\"x\",\"from_qpc\":1,\"to_qpc\":5}]", "[{", "[{\"tid\":1,\"from_qpc\":1,\"to_qpc\":5}"] {
            assert!(read_stalls(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn json_is_escaped() {
        assert!(verdict_json(&verdict(345, Sure::Likely)).contains(r#""name":"A \"b\".exe","pid":7,"how":"HeldLock","sure":"Likely""#));
        assert_eq!(quote("a\tb"), "\"a\\u0009b\"");
    }

    #[test]
    fn names_survive_the_round_trip() {
        let mut k = Known::default();
        k.processes.push((4, Process { name: "a b.exe".into(), path: Some("C:\\a b.exe".into()), parent: 1 }));
        k.threads.push((9, 4));
        k.drivers.push(Driver { base: 0xfffff80000000000, size: 4096, name: "x.sys".into() });
        assert_eq!(known_text(&known_read(&known_text(&k))), known_text(&k));
        assert!(known_text(&k).lines().count() == 4);
        assert!(known_read("p\t1\nt\tx\t2\n\nd\t1\t2").processes.is_empty());
    }

    #[test]
    fn newcomers_do_not_take_old_numbers() {
        const BASE: u64 = 0x7ff0_0000;
        let mut b = Vec::new();
        // (number, name, parent, born, threads as number and birthday)
        let list: [(u64, &str, u64, u64, &[(u64, u64)]); 3] = [(0, "", 0, 0, &[(0, 0)]), (8, "old.exe", 4, 100, &[(80, 100), (84, 900)]), (12, "new.exe", 8, 901, &[(88, 901)])];
        for (n, (pid, name, parent, born, threads)) in list.iter().enumerate() {
            let start = b.len();
            let name: Vec<u8> = name.encode_utf16().flat_map(u16::to_le_bytes).collect();
            let size = 256 + 80 * threads.len() + name.len();
            b.resize(start + size.next_multiple_of(8), 0);
            let next = if n == 2 { 0 } else { b.len() - start };
            let mut put = |at: usize, v: &[u8]| b[start + at..start + at + v.len()].copy_from_slice(v);
            put(0, &(next as u32).to_le_bytes());
            put(4, &(threads.len() as u32).to_le_bytes());
            put(32, &born.to_le_bytes());
            put(56, &(name.len() as u16).to_le_bytes());
            put(64, &(BASE + (start + 256 + 80 * threads.len()) as u64).to_le_bytes());
            put(80, &pid.to_le_bytes());
            put(88, &parent.to_le_bytes());
            for (t, (tid, born)) in threads.iter().enumerate() {
                put(256 + 80 * t + 16, &born.to_le_bytes());
                put(256 + 80 * t + 48, &tid.to_le_bytes());
            }
            put(256 + 80 * threads.len(), &name);
        }
        let a = alive(&b, BASE, 500, 1_000);
        assert_eq!(a.processes, [(0, "Idle".to_string(), 0), (8, "old.exe".to_string(), 4)]);
        assert_eq!(a.threads, [(0, 0), (80, 8)], "thread 84 and everything in new.exe were born too late");
        assert_eq!(alive(&b, BASE, u64::MAX, u64::MAX).threads.len(), 4);
        assert_eq!(alive(&b, BASE, 50, 60).processes.len(), 3, "the clock was set back, so nobody is new");
        // Cut off anywhere or full of nonsense: no panic.
        (0..b.len()).for_each(|n| drop(alive(&b[..n], BASE, 500, 1_000)));
        drop(alive(&vec![0xff; 4096], 1, u64::MAX, u64::MAX));
        assert_eq!((age_ms(100, 150_100), age_ms(150_100, 100)), (Some(15), None));
    }

    #[test]
    fn folders_and_ring_sizes() {
        assert_eq!(folder_owner("X-12-345", "X"), Some(12));
        for other in ["X", "X-12", "X-12-", "X-a-1", "Xy-12-345", "X-12-3-4", "X-backup-2024"] {
            assert_eq!(folder_owner(other, "X"), None, "{other}");
        }
        let args = |s: &str| s.split(' ').map(str::to_string).collect::<Vec<_>>();
        assert_eq!(ring(4, &[]), Ring { kb: 24 * 1024, buffer_kb: 1024, less: 0 });
        assert_eq!(ring(64, &[]), Ring { kb: 32 * 1024 - 256, buffer_kb: 128, less: 0 });
        assert_eq!(ring(4, &args("--ring-kb 64 --buffer-kb 4")), Ring { kb: 64, buffer_kb: 4, less: 0 });
        assert_eq!(ring(4, &args("--ring-kb 999999 --buffer-kb 0")), Ring { kb: 32 * 1024, buffer_kb: 4, less: 0 });
    }

    #[test]
    fn only_the_owner_ends_a_recording() {
        assert_eq!(recording_of(None), None, "a start by hand only wakes or installs the program");
        assert_eq!(recording_of(Some("tray")), Some(true));
        assert_eq!(recording_of(Some("watch")), Some(false));
        for c in ["analyze", "explain", "cost", "install", "uninstall"] {
            assert_eq!(recording_of(Some(c)), None, "{c}");
        }
    }

    #[test]
    fn slowdown_needs_repeats() {
        let (m, e) = slowdown(&[(1.0, 1.01), (1.0, 1.03)]);
        assert!((m - 2.0).abs() < 1e-9 && (e - 1.0).abs() < 1e-9);
        assert!(slowdown(&[(1.0, 1.0)]).1.is_infinite());
    }
}
