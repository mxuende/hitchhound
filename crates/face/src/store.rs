//! One hiccup as one line of text, so the history can be a plain file that survives a power cut.
use crate::{Hiccup, Unrecorded};
use lagcam_core::model::{Culprit, How, Link, Sure, Verdict};

const HOWS: [How; 10] = [How::TookProcessor, How::FloodedDisk, How::HeldLock, How::KeptHelperBusy, How::SlowAnswer, How::AteMemory, How::DriverHeldCpu, How::OwnWork, How::OwnWait, How::Unknown];
const SURES: [Sure; 3] = [Sure::Unsure, Sure::Likely, Sure::Certain];

fn put(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        if c.is_control() || matches!(c, '%' | ',' | ';' | '|') {
            out.push_str(&format!("%{:x}.", c as u32));
        } else {
            out.push(c);
        }
    }
    out
}

fn get(s: &str) -> Option<String> {
    let mut parts = s.split('%');
    let mut out = parts.next()?.to_string();
    for p in parts {
        let (hex, rest) = p.split_once('.')?;
        out.push(char::from_u32(u32::from_str_radix(hex, 16).ok()?)?);
        out.push_str(rest);
    }
    Some(out)
}

fn put_culprit(c: &Culprit) -> String {
    match c {
        Culprit::Program { name, pid } => format!("p|{}|{pid}", put(name)),
        Culprit::Itself => "i".into(),
        Culprit::AddOn { module } => format!("a|{}", put(module)),
        Culprit::Driver { module } => format!("d|{}", put(module)),
        Culprit::SlowDisk { dev } => format!("s|{dev}"),
        Culprit::Memory { biggest: None } => "m".into(),
        Culprit::Memory { biggest: Some(b) } => format!("m|{}", put(b)),
        Culprit::Network => "n".into(),
        Culprit::System => "y".into(),
        Culprit::Unknown => "u".into(),
    }
}

fn get_culprit(s: &str) -> Option<Culprit> {
    let f: Vec<&str> = s.split('|').collect();
    Some(match f[..] {
        ["p", name, pid] => Culprit::Program { name: get(name)?, pid: pid.parse().ok()? },
        ["i"] => Culprit::Itself,
        ["a", module] => Culprit::AddOn { module: get(module)? },
        ["d", module] => Culprit::Driver { module: get(module)? },
        ["s", dev] => Culprit::SlowDisk { dev: dev.parse().ok()? },
        ["m"] => Culprit::Memory { biggest: None },
        ["m", b] => Culprit::Memory { biggest: Some(get(b)?) },
        ["n"] => Culprit::Network,
        ["y"] => Culprit::System,
        ["u"] => Culprit::Unknown,
        _ => return None,
    })
}

fn how_no(h: How) -> usize {
    HOWS.iter().position(|x| *x == h).unwrap_or(HOWS.len() - 1)
}

fn list<T>(s: &str, item: impl Fn(&str) -> Option<T>) -> Option<Vec<T>> {
    s.split(';').filter(|x| !x.is_empty()).map(item).collect()
}

impl Hiccup {
    /// One line without a line break at its end.
    pub fn to_line(&self) -> String {
        let v = &self.verdict;
        let chain: Vec<String> = v.chain.iter().map(|l| format!("{},{},{},{}", put(&l.who), put(&l.on), how_no(l.how), l.took)).collect();
        let shares: Vec<String> = v.shares.iter().map(|(c, t)| format!("{},{t}", put_culprit(c))).collect();
        let sure = SURES.iter().position(|x| *x == v.sure).unwrap_or(0);
        // The lone dot at the end proves that the line was written to its end.
        format!(
            "1\t{}\t{}\t{}\t{}\t{sure}\t{}\t{}\t{}\t{}\t.",
            self.at,
            put(&self.victim),
            match self.unrecorded {
                Unrecorded::Recorded => u8::from(self.complete),
                Unrecorded::NoRoom => 2,
                Unrecorded::Memory => 3,
                Unrecorded::Disk => 4,
                Unrecorded::Often => 5,
                Unrecorded::WokeUp => 6,
                Unrecorded::TooLate => 7,
            },
            v.took,
            how_no(v.how),
            put_culprit(&v.culprit),
            chain.join(";"),
            shares.join(";")
        )
    }

    /// `None` for a damaged line or one from a newer version: skip it and go on with the next.
    pub fn from_line(line: &str) -> Option<Hiccup> {
        let f: Vec<&str> = line.trim_end_matches(['\r', '\n']).split('\t').collect();
        let ["1", at, victim, complete, took, sure, how, culprit, chain, shares, "."] = f[..] else { return None };
        Some(Hiccup {
            at: at.parse().ok()?,
            victim: get(victim)?,
            complete: complete == "1",
            unrecorded: match complete {
                "2" => Unrecorded::NoRoom,
                "3" => Unrecorded::Memory,
                "4" => Unrecorded::Disk,
                "5" => Unrecorded::Often,
                "6" => Unrecorded::WokeUp,
                "7" => Unrecorded::TooLate,
                _ => Unrecorded::Recorded,
            },
            verdict: Verdict {
                culprit: get_culprit(culprit)?,
                how: *HOWS.get(how.parse::<usize>().ok()?)?,
                sure: *SURES.get(sure.parse::<usize>().ok()?)?,
                took: took.parse().ok()?,
                chain: list(chain, |s| {
                    let f: Vec<&str> = s.split(',').collect();
                    let [who, on, how, took] = f[..] else { return None };
                    Some(Link { who: get(who)?, on: get(on)?, how: *HOWS.get(how.parse::<usize>().ok()?)?, took: took.parse().ok()? })
                })?,
                shares: list(shares, |s| {
                    let (c, t) = s.split_once(',')?;
                    Some((get_culprit(c)?, t.parse().ok()?))
                })?,
            },
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn nasty() -> Hiccup {
        let name = "a,b;c|d%e\tf\n微信%2c.exe".to_string();
        Hiccup {
            at: -5,
            victim: name.clone(),
            complete: true,
            unrecorded: Unrecorded::Recorded,
            verdict: Verdict {
                culprit: Culprit::Program { name: name.clone(), pid: 7 },
                how: How::HeldLock,
                sure: Sure::Certain,
                chain: vec![Link { who: name.clone(), on: String::new(), how: How::SlowAnswer, took: u64::MAX }; 2],
                shares: vec![
                    (Culprit::Program { name: name.clone(), pid: 0 }, 1),
                    (Culprit::Itself, 2),
                    (Culprit::AddOn { module: "菜单|menu.dll".into() }, 9),
                    (Culprit::Driver { module: name.clone() }, 3),
                    (Culprit::SlowDisk { dev: 9 }, 4),
                    (Culprit::Memory { biggest: None }, 5),
                    (Culprit::Memory { biggest: Some(name) }, 6),
                    (Culprit::Network, 7),
                    (Culprit::System, 8),
                    (Culprit::Unknown, 9),
                ],
                took: 1_200_000_000,
            },
        }
    }

    #[test]
    fn there_and_back() {
        let h = nasty();
        let line = h.to_line();
        assert!(!line.contains('\n'));
        assert_eq!(Hiccup::from_line(&line), Some(h.clone()));
        assert_eq!(Hiccup::from_line(&format!("{line}\r\n")), Some(h));
        for how in HOWS {
            for sure in SURES {
                let mut h = nasty();
                (h.verdict.how, h.verdict.sure, h.verdict.chain, h.complete) = (how, sure, vec![], false);
                assert_eq!(Hiccup::from_line(&h.to_line()), Some(h));
            }
        }
    }

    #[test]
    fn a_full_disk_is_remembered_and_old_lines_stay_readable() {
        let full = Hiccup { complete: false, unrecorded: Unrecorded::NoRoom, ..nasty() };
        assert_eq!(Hiccup::from_line(&full.to_line()), Some(full));
        use Unrecorded::*;
        for (n, complete, unrecorded) in [(0, false, Recorded), (1, true, Recorded), (2, false, NoRoom), (3, false, Memory), (4, false, Disk), (5, false, Often), (6, false, WokeUp), (7, false, TooLate)] {
            let h = Hiccup::from_line(&format!("1\t5\tA.exe\t{n}\t9\t0\t9\tu\t\t\t.")).unwrap();
            assert_eq!((h.complete, h.unrecorded), (complete, unrecorded), "{n}");
            assert_eq!(Hiccup::from_line(&h.to_line()), Some(h), "{n}");
        }
    }

    #[test]
    fn a_torn_line_is_skipped() {
        let line = nasty().to_line();
        for (cut, _) in line.char_indices() {
            assert_eq!(Hiccup::from_line(&line[..cut]), None, "cut at {cut}");
        }
        for junk in ["", "\0\0\0\0", "hello", "2\t1\t\t1\t1\t1\t1\ti\t\t\t.", "1\tx\t\t1\t1\t1\t1\ti\t\t\t.", "1\t1\t%\t1\t1\t1\t1\ti\t\t\t.", "1\t1\t\t1\t1\t9\t1\ti\t\t\t."] {
            assert_eq!(Hiccup::from_line(junk), None, "{junk}");
        }
    }
}
