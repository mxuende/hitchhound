//! Locked files: what was refused, and who may be named.
mod builder;
use builder::*;
use lagcam_etl::{refusals, Held, Proof, Refusal, Watch};
use std::io::{Cursor, Read, Seek, SeekFrom};

const NO: u32 = 0xc000_0043;
const DOC: &str = r"\Device\HarddiskVolume3\数据\report 1.docx";

#[test]
fn only_what_this_thread_was_refused() {
    let mut e = Etl::default();
    e.buf(0, |b| {
        b.open(2000, 0xa, 404, DOC);
        b.opened(2010, 0xa, NO);
        b.open(2100, 0xa, 404, DOC);
        b.opened(2110, 0xa, 0); // got it
        b.open(2200, 0xa, 404, r"\none.txt");
        b.opened(2210, 0xa, 0xc000_0034); // does not exist
        b.open(2300, 0xb, 804, DOC); // another thread
        b.opened(2310, 0xb, NO);
        b.open(2400, 0xc, 404, DOC); // its answer is missing, and somebody else gets the number
        b.open(2500, 0xc, 804, r"\other.txt");
        b.opened(2510, 0xc, NO);
        b.opened(2600, 0xd, NO); // began before the recording
        b.open(2700, 0xe, 404, "");
        b.opened(2710, 0xe, NO);
        b.open(2800, 0xa, 404, r"\b.txt");
        b.opened(2810, 0xa, NO);
        // MoveFileEx: the old way is refused, the new one tells why. The name is that of the file in the way.
        b.rename(2900, 0xa, 404, 10, r"\??\C:\c.txt");
        b.opened(2901, 0xa, 0xc000_0022);
        b.rename(2910, 0xa, 404, 65, r"\??\C:\c.txt");
        b.opened(2911, 0xa, NO);
        b.rename(2920, 0xa, 804, 65, r"\??\C:\c.txt"); // another thread
        b.opened(2921, 0xa, NO);
        b.rename(2930, 0xa, 404, 65, DOC);
        b.opened(2931, 0xa, NO);
    });
    let good = e.bytes();
    let r = |ts, f: &str| Refusal { ts, file: f.into() };
    assert_eq!(refusals(&good, 404).unwrap(), [r(2010, DOC), r(2810, r"\b.txt"), r(2911, r"C:\c.txt"), r(2931, DOC)]);
    assert!(refusals(b"nonsense", 404).is_err());
    // Damaged: no panic.
    let used = good.iter().rposition(|b| *b != 0 && *b != 0xff).unwrap();
    for at in 0..=used {
        let mut b = good.clone();
        b[at] ^= 0xff;
        let _ = refusals(&b, 404);
        let _ = refusals(&good[..at], 404);
    }
}

/// Refused every 50, somebody is asked every 250.
fn run(refused: &[(u64, &str)], answers: &[&[u32]]) -> Option<Proof> {
    let all: Vec<Refusal> = refused.iter().map(|r| Refusal { ts: r.0, file: r.1.into() }).collect();
    let mut h = Held::default();
    for (i, who) in answers.iter().chain([&&[][..]]).enumerate() {
        let now = 250 * (i as u64 + 1);
        let seen = &all[..all.partition_point(|r| r.ts < now)];
        h.look(seen);
        if i < answers.len() {
            if let Some(f) = h.question(seen) {
                h.answer(&f.to_string(), who, now);
            }
        }
    }
    h.proof().cloned()
}

#[test]
fn who_may_be_named() {
    let every = |from: u64, to: u64| (from..to).step_by(50).map(|t| (t, DOC)).collect::<Vec<_>>();
    let proof = |holder, from, to| Some(Proof { file: DOC.into(), holder, from, to });
    // In the way all the time.
    assert_eq!(run(&every(20, 900), &[&[7], &[7], &[7]]), proof(7, 20, 870));
    // Let go just before we asked: a harmless reader is the only one left, and the thread is not refused again.
    assert_eq!(run(&every(20, 240), &[&[7], &[7], &[7]]), None);
    // Nobody, two, or a different one each time.
    assert_eq!(run(&every(20, 900), &[&[], &[], &[]]), None);
    assert_eq!(run(&every(20, 900), &[&[7, 8], &[7, 8], &[7, 8]]), None);
    // First two, then one: only what came after counts.
    assert_eq!(run(&every(20, 900), &[&[7, 8], &[7], &[7]]), proof(7, 270, 870));
    // The next one takes over: what is proven stays as it was.
    assert_eq!(run(&every(20, 1400), &[&[7], &[7], &[8], &[8], &[8]]), proof(7, 20, 720));
    assert_eq!(run(&every(20, 1400), &[&[7], &[7], &[7, 8], &[7], &[7]]), proof(7, 20, 720));
    // A short one: asked after the first refusal already.
    assert_eq!(run(&every(240, 360), &[&[7], &[7]]), proof(7, 240, 340));
    assert_eq!(run(&every(240, 300), &[&[7], &[7]]), None);
    // Refused once or twice proves nothing.
    assert_eq!(run(&[(20, DOC), (70, DOC)], &[&[7], &[7], &[7]]), None);
    // Several files: the one it wants now.
    let mixed: Vec<_> = every(20, 170).into_iter().map(|r| (r.0, r"\a.txt")).chain(every(180, 900)).collect();
    assert_eq!(run(&mixed, &[&[], &[7], &[7]]).map(|p| (p.file, p.holder)), Some((DOC.into(), 7)));
}

/// Counts what is asked of it.
struct Counted(Cursor<Vec<u8>>, usize, usize);
impl Read for Counted {
    fn read(&mut self, to: &mut [u8]) -> std::io::Result<usize> {
        let n = self.0.read(to)?;
        (self.1, self.2) = (self.1.max(to.len()), self.2 + n);
        Ok(n)
    }
}
impl Seek for Counted {
    fn seek(&mut self, to: SeekFrom) -> std::io::Result<u64> {
        self.0.seek(to)
    }
}

/// The resident program follows a recording that grows. It sees the same as if it read all of it every time, but reads only
/// what is new, and never much of it at once.
#[test]
fn a_recording_that_grows() {
    let mut e = Etl { size: 65536, ..Default::default() };
    let mut expected = vec![];
    // Every round: a request begins on one processor and is answered on the other, whose piece is written first; the last one
    // is answered in the next round only.
    for round in 0..200u64 {
        let t = 10_000 + round * 1000;
        e.buf(1, |b| {
            if round > 0 {
                b.opened(t, 0xb, NO);
                expected.push((t, "late"));
            }
            b.open(t + 5, 0xa, 804, DOC); // somebody else's
            b.opened(t + 8, 0xa, NO);
            b.opened(t + 20, 0xa, NO);
            expected.push((t + 20, "here"));
        });
        e.buf(0, |b| {
            b.open(t + 10, 0xa, 404, "here");
            b.open(t + 30, 0xb, 404, "late");
        });
    }
    let bytes = e.bytes();
    let expected: Vec<Refusal> = expected.into_iter().map(|(ts, f)| Refusal { ts, file: f.into() }).collect();
    assert_eq!(refusals(&bytes, 404).unwrap(), expected);

    let mut w = Watch::new(404);
    let head = bytes.len() - 400 * 65536;
    let mut file = Counted(Cursor::new(vec![]), 0, 0);
    for step in [0, 1, 1, 7, 20, 200] {
        let to = head + step * 2 * 65536;
        let from = file.0.get_ref().len();
        file.0.get_mut().extend(&bytes[from..to.min(bytes.len()).max(from)]);
        w.more(&mut file).unwrap();
        assert_eq!(w.seen.len(), (2 * step).saturating_sub(1), "after round {step}");
    }
    assert_eq!(w.seen, expected);
    assert!(file.1 <= 256 << 10, "{} bytes at once", file.1);
    assert!(file.2 < 3 * bytes.len(), "{} bytes read of a recording of {}", file.2, bytes.len());
    // One that is still being written: the rest comes next time.
    let mut w = Watch::new(404);
    w.more(&mut Cursor::new(&bytes[..head + 65536 + 5000])).unwrap();
    assert_eq!((w.bytes, w.seen.len()), (head as u64 + 65536, 0));
}
