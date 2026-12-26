//! Who takes part and with which settings. The reasons are in docs/CONTEST.md.

use std::path::Path;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Family {
    Lagcam,
    Wtfis,
    Stut,
    /// No recorder at all. `control` also keeps the culprit silent.
    Nobody,
}

#[derive(Clone, Copy, Debug)]
pub struct Contestant {
    pub name: &'static str,
    pub family: Family,
    /// The words it prints once it is recording; None if its output cannot be relied on for that.
    pub ready: Option<&'static str>,
    options: &'static [&'static str],
}

const WTFIS_READY: Option<&str> = Some("Monitoring");

pub const CONTROL: Contestant = Contestant { name: "control", family: Family::Nobody, ready: None, options: &[] };
pub const NOBODY: Contestant = Contestant { name: "nobody", family: Family::Nobody, ready: None, options: &[] };

const LAGCAM: Contestant =
    Contestant { name: "lagcam", family: Family::Lagcam, ready: Some("ready"), options: &["watch", "--log", "answer.jsonl"] };

macro_rules! wtfis {
    ($name:literal $(, $o:literal)*) => {
        Contestant {
            name: $name,
            family: Family::Wtfis,
            ready: WTFIS_READY,
            options: &["--no-compare", "--no-elevate", "--log", "answer.txt" $(, $o)*],
        }
    };
}
macro_rules! stut {
    ($name:literal $(, $o:literal)*) => {
        Contestant { name: $name, family: Family::Stut, ready: None, options: &["--output-dir", "answers" $(, $o)*] }
    };
}

/// For the question "who names the culprit": everybody at their best.
pub const CONTEST: [Contestant; 5] = [
    LAGCAM,
    wtfis!("wtfis-full", "--no-light"),
    wtfis!("wtfis-deep", "--no-light", "--deep"),
    wtfis!("wtfis-wide", "--no-light", "--deep", "--stall-ms", "200", "--io-warn-ms", "50", "--fault-warn-ms", "20"),
    stut!("stut-full", "--tier", "full", "--window-ms", "1000", "--post-trigger-ms", "200", "--cooldown-ms", "100"),
];

/// For the question "what does it cost": as people run them, and as they ran in the contest.
pub const COST: [Contestant; 5] = [
    LAGCAM,
    wtfis!("wtfis-default"),
    wtfis!("wtfis-full", "--no-light"),
    stut!("stut-default"),
    stut!("stut-full", "--tier", "full", "--window-ms", "1000", "--post-trigger-ms", "200", "--cooldown-ms", "100"),
];

impl Contestant {
    /// The command line; `victim` is the frozen program's file name. `seconds` is only a safety net
    /// for programs that can stop by themselves: normally they are asked to stop before that.
    pub fn args(&self, victim: &str, seconds: u32) -> Vec<String> {
        let mut v: Vec<String> = self.options.iter().map(|s| s.to_string()).collect();
        match self.family {
            Family::Lagcam => v.extend(["--seconds".into(), seconds.to_string()]),
            Family::Wtfis => v.extend(["--duration".into(), seconds.to_string()]),
            Family::Stut => v.extend(["--target-process".into(), victim.into()]),
            Family::Nobody => {}
        }
        v
    }

    pub fn parse(name: &str) -> Option<Contestant> {
        CONTEST.into_iter().chain(COST).chain([CONTROL, NOBODY]).find(|c| c.name == name)
    }

    pub fn answer_files(&self, dir: &Path) -> Vec<String> {
        let read = |p: &Path| std::fs::read(p).ok().map(|b| String::from_utf8_lossy(&b).into_owned());
        match self.family {
            Family::Lagcam => read(&dir.join("answer.jsonl")).into_iter().collect(),
            Family::Wtfis => read(&dir.join("answer.txt")).into_iter().collect(),
            Family::Stut => {
                let mut files: Vec<_> = std::fs::read_dir(dir.join("answers")).into_iter().flatten().flatten().map(|e| e.path()).collect();
                files.sort();
                files.iter().filter(|p| p.extension().is_some_and(|e| e == "json")).filter_map(|p| read(p)).collect()
            }
            Family::Nobody => Vec::new(),
        }
    }
}
