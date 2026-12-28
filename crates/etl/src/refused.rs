//! Which file does Windows keep refusing to a thread because another program has it open, and who is that?
//! How it was checked: docs/ETL.md, "Locked files".
use crate::{raw, Error};
use lagcam_core::model::{Pid, Tid};
use std::collections::HashMap;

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
    let (mut open, mut out) = (HashMap::new(), vec![]);
    raw(bytes, |e| {
        let u32_at = |i: usize| e.data.get(i..i + 4).and_then(|b| b.try_into().ok()).map(u32::from_le_bytes);
        let (Some(low), Some(high), Some(third)) = (u32_at(0), u32_at(4), u32_at(16)) else { return };
        match e.hook {
            // The number of a request is used again, so one of another thread ends ours.
            OPEN if third != tid => drop(open.remove(&(low, high))),
            RENAME if u32_at(32) != Some(tid) => drop(open.remove(&(low, high))),
            OPEN | RENAME => {
                let name = e.data.get(if e.hook == OPEN { 32 } else { 40 }..).unwrap_or_default().chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).take_while(|c| *c != 0);
                let name = String::from_utf16_lossy(&name.collect::<Vec<_>>());
                open.insert((low, high), name.strip_prefix(r"\??\").map_or(name.clone(), String::from));
            }
            ANSWER => {
                if let Some(file) = open.remove(&(low, high)).filter(|f| third == SHARING_VIOLATION && !f.is_empty()) {
                    out.push(Refusal { ts: e.ts, file });
                }
            }
            _ => {}
        }
    })?;
    Ok(out)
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
