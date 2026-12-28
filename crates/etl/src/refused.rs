//! Which file does Windows keep refusing to a thread because another program has it open, and who is that?
//! How it was checked: docs/ETL.md, "Locked files".
use crate::{raw, Error};
use lagcam_core::model::{Pid, Tid};
use std::collections::{HashMap, HashSet};
use std::io::{self, Read, Seek, SeekFrom};

const OPEN: u16 = 0x0440;
/// Give a file the name of another one. The old way (MoveFileEx) is refused with 0xC0000022 if anybody has the other file open,
/// but also if the file is read-only or not ours: no proof. The newer way, which some programs try second, says it clearly.
const RENAME: u16 = 0x0450;
const ANSWER: u16 = 0x044c;
const SHARING_VIOLATION: u32 = 0xc000_0043;
/// A thread that tries so often really wants the file.
const OFTEN: usize = 3;

/// "Another program has it open."
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Refusal {
    /// Clock value.
    pub ts: u64,
    /// Whole path as Windows' core names it.
    pub file: String,
}

/// Everything thread `tid` was refused, oldest first.
pub fn refusals(bytes: &[u8], tid: Tid) -> Result<Vec<Refusal>, Error> {
    raw(bytes, |_| {})?;
    let mut w = Watch::new(tid);
    w.more(&mut std::io::Cursor::new(bytes)).map_err(|_| Error::NotEtl)?;
    Ok(w.seen)
}

/// So much of a recording is in memory at a time, or one buffer if that is larger.
const PIECE: u64 = 256 << 10;

/// Hands out a recording from the byte `from` in pieces of whole buffers. Says where it ended.
pub(crate) fn pieces(file: &mut (impl Read + Seek), from: u64, mut f: impl FnMut(&[u8])) -> io::Result<u64> {
    let mut size = [0; 4];
    file.rewind()?;
    file.read_exact(&mut size)?;
    let size = u32::from_le_bytes(size) as u64;
    if !(1 << 10..=16 << 20).contains(&size) {
        return Err(io::ErrorKind::InvalidData.into());
    }
    file.seek(SeekFrom::Start(from))?;
    let (mut piece, mut at) = (Vec::with_capacity((size * (PIECE / size).max(1)) as usize), from);
    loop {
        piece.clear();
        file.take(size * (PIECE / size).max(1)).read_to_end(&mut piece)?;
        let whole = piece.len() - piece.len() % size as usize;
        if whole == 0 {
            return Ok(at); // the rest is still being written
        }
        f(&piece[..whole]);
        at += whole as u64;
        file.seek(SeekFrom::Start(at))?;
    }
}

/// The same for a recording that goes on: only what is new is read, and never all of it at once. Every part of it must have
/// been written completely up to one moment (Windows does that when it is asked to).
#[derive(Debug, Default)]
pub struct Watch {
    tid: Tid,
    /// Read so far.
    pub bytes: u64,
    /// Requests of this thread that have no answer yet, by their number.
    open: HashMap<u64, String>,
    pub seen: Vec<Refusal>,
}

enum What {
    Ours(String),
    /// The number of a request is used again, so one of another thread ends ours.
    Theirs,
    Answer { refused: bool },
}

impl Watch {
    pub fn new(tid: Tid) -> Watch {
        Watch { tid, ..Default::default() }
    }

    pub fn more(&mut self, file: &mut (impl Read + Seek)) -> io::Result<()> {
        let tid = self.tid;
        let u32_at = |d: &[u8], i: usize| d.get(i..i + 4).and_then(|b| b.try_into().ok()).map(u32::from_le_bytes);
        let request = |d: &[u8]| Some(u32_at(d, 0)? as u64 | (u32_at(d, 4)? as u64) << 32);
        let who = |hook: u16, d: &[u8]| u32_at(d, if hook == OPEN { 16 } else { 32 });
        // First only the numbers of its requests: there are few, and all others need not be kept.
        let mut ours: HashSet<u64> = self.open.keys().copied().collect();
        let to = pieces(file, self.bytes, |b| {
            let _ = raw(b, |e| {
                if matches!(e.hook, OPEN | RENAME) && who(e.hook, e.data) == Some(tid) {
                    ours.extend(request(e.data));
                }
            });
        })?;
        let mut all: Vec<(u64, u64, What)> = vec![];
        if !ours.is_empty() {
            // What came while we were reading is for the next time.
            pieces(&mut Until(file, to), self.bytes, |b| {
                let _ = raw(b, |e| {
                    let Some(n) = request(e.data).filter(|n| matches!(e.hook, OPEN | RENAME | ANSWER) && ours.contains(n)) else { return };
                    let what = match e.hook {
                        ANSWER => match u32_at(e.data, 16) {
                            Some(rc) => What::Answer { refused: rc == SHARING_VIOLATION },
                            None => return,
                        },
                        _ if who(e.hook, e.data) != Some(tid) => What::Theirs,
                        _ => {
                            let name = e.data.get(if e.hook == OPEN { 32 } else { 40 }..).unwrap_or_default().chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).take_while(|c| *c != 0);
                            let name = String::from_utf16_lossy(&name.collect::<Vec<_>>());
                            What::Ours(name.strip_prefix(r"\??\").map_or(name.clone(), String::from))
                        }
                    };
                    all.push((e.ts, n, what));
                });
            })?;
        }
        self.bytes = to;
        all.sort_by_key(|a| a.0); // every processor writes for itself
        for (ts, n, what) in all {
            match what {
                What::Ours(name) => drop(self.open.insert(n, name)),
                What::Theirs => drop(self.open.remove(&n)),
                What::Answer { refused } => {
                    if let Some(file) = self.open.remove(&n).filter(|f| refused && !f.is_empty()) {
                        self.seen.push(Refusal { ts, file });
                    }
                }
            }
        }
        Ok(())
    }
}

/// A file that ends here, whatever is added.
struct Until<'a, F>(&'a mut F, u64);

impl<F: Read + Seek> Read for Until<'_, F> {
    fn read(&mut self, to: &mut [u8]) -> io::Result<usize> {
        let left = self.1.saturating_sub(self.0.stream_position()?).min(to.len() as u64);
        self.0.read(&mut to[..left as usize])
    }
}
impl<F: Seek> Seek for Until<'_, F> {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        self.0.seek(to)
    }
}

/// Who was in the way, from when to when.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Proof {
    pub file: String,
    pub holder: Pid,
    /// First and last refusal, clock values.
    pub from: u64,
    pub to: u64,
}

/// Finds the one in the way while it happens. Whoever has the file open when we ask need not be the one who was in the way
/// before. So an answer counts only if it names a single program and the thread is refused once more after it.
#[derive(Clone, Debug, Default)]
pub struct Held {
    /// The last answer: file, its only holder, when.
    answer: Option<(String, Pid, u64)>,
    /// Until then somebody else was in the way.
    after: u64,
    proof: Option<Proof>,
    /// The one we have proven is no longer the only one.
    over: bool,
}

impl Held {
    /// `all`: every refusal so far.
    pub fn look(&mut self, all: &[Refusal]) {
        let Some((file, holder, when)) = &self.answer else { return };
        let mine = || all.iter().filter(|r| r.file == *file && r.ts > self.after).map(|r| r.ts);
        if mine().count() < OFTEN {
            return;
        }
        if let (Some(from), Some(to)) = (mine().next(), mine().rfind(|ts| ts > when)) {
            let from = self.proof.as_ref().map_or(from, |p| p.from);
            self.proof = Some(Proof { file: file.clone(), holder: *holder, from, to });
        }
    }

    /// The file we should ask about now: the first refusal is enough, or a short freeze is over before we know.
    pub fn question<'a>(&self, all: &'a [Refusal]) -> Option<&'a str> {
        if self.over {
            return None;
        }
        let asked = self.answer.as_ref().map_or(0, |a| a.2);
        let last = all.iter().rev().find(|r| self.proof.as_ref().is_none_or(|p| p.file == r.file))?;
        (last.ts > asked).then_some(&last.file)
    }

    /// Who had `file` open at `now`?
    pub fn answer(&mut self, file: &str, holders: &[Pid], now: u64) {
        let one = if let [one] = holders { Some(*one) } else { None };
        if let Some(p) = &self.proof {
            self.over = one != Some(p.holder) || p.file != file;
        }
        if self.over || self.answer.as_ref().is_some_and(|a| one != Some(a.1) || a.0 != file) || one.is_none() {
            self.answer = None;
            self.after = now;
        }
        if let (Some(holder), false) = (one, self.over) {
            self.answer = Some((file.into(), holder, now));
        }
    }

    pub fn proof(&self) -> Option<&Proof> {
        self.proof.as_ref()
    }
}
