//! Who is right? No Windows in here, so that the rules can be tested anywhere.
//! The rules were written before the program was asked for the first time; docs/REALWORLD.md has them in plain words.
use crate::json::Json;

/// A shorter silence is no freeze: the program itself only looks at freezes from 200 ms on.
pub const FREEZE_MS: f64 = 200.0;

/// What an answer may name. Names are file names in small letters; `network`, `itself`, `memory`, `disk` stand for the kinds.
#[derive(Clone, Debug, Default)]
pub struct Cast {
    /// The program (or programs that work as one, like a compiler and its linker) that is taken away in the control.
    pub suspect: &'static [&'static str],
    /// What freezes the window when the suspect is away, if anything does.
    pub base: &'static [&'static str],
    /// Programs that only pass the delay on. Naming them is wrong; they are listed to be recognised.
    pub through: &'static [&'static str],
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Truth {
    /// Without the suspect the freeze is gone.
    Suspect,
    /// Without the suspect the freeze is the same.
    Base,
    /// Without the suspect it is shorter, but still there: nobody can say it is one or the other.
    Unclear,
    /// There was no freeze to explain.
    NoFreeze,
}

pub fn median(v: &[f64]) -> f64 {
    let mut v = v.to_vec();
    v.sort_by(f64::total_cmp);
    match v.len() {
        0 => 0.0,
        n if n % 2 == 1 => v[n / 2],
        n => (v[n / 2 - 1] + v[n / 2]) / 2.0,
    }
}

/// The rule: compare the same scene with and without the suspect.
pub fn truth(with: &[f64], without: &[f64]) -> Truth {
    let (w, o) = (median(with), median(without));
    if with.is_empty() || without.is_empty() || w < FREEZE_MS && o < FREEZE_MS {
        Truth::NoFreeze
    } else if o < 100.0 || o <= 0.25 * w {
        Truth::Suspect
    } else if o >= 0.8 * w {
        Truth::Base
    } else {
        Truth::Unclear
    }
}

/// One freeze: how long the window was silent in truth, and who may be named for it.
/// Around 200 ms our clock and the program's differ by a frame or two: then it may speak or be silent, but not name the wrong one.
pub fn expected(t: Truth, with: bool, freeze_ms: f64, without_median: f64, answered: bool) -> Truth {
    if freeze_ms < if answered { 0.65 } else { 1.1 } * FREEZE_MS {
        Truth::NoFreeze
    } else if !with {
        Truth::Base
    } else if t == Truth::NoFreeze {
        // rarely frozen: a single long one that the control never shows still belongs to the suspect
        if without_median < 100.0 && freeze_ms >= 4.0 * without_median.max(1.0) { Truth::Suspect } else { Truth::Unclear }
    } else {
        t
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Answer {
    /// Small letters: a program's file name, or `itself`, `network`, `memory`, `disk`, `system`, `driver x.sys`, `unknown`.
    pub who: String,
    pub sure: String,
    pub how: String,
    pub chain: String,
    pub shares: String,
    pub took_ms: f64,
    pub by: String,
    pub after_ms: f64,
}

fn who(j: &Json) -> String {
    let name = j.get("name").str().to_lowercase();
    match j.get("culprit").str() {
        "program" => name,
        "slow_disk" => "disk".into(),
        "driver" => format!("driver {name}"),
        "memory" if !name.is_empty() => format!("memory {name}"),
        k => k.to_string(),
    }
}

/// Reads one `"t":"stall"` line of the log.
pub fn answer(j: &Json) -> Answer {
    let chain: Vec<String> =
        j.get("chain").arr().iter().map(|l| format!("{} <- {} ({} {:.0})", l.get("who").str(), l.get("on").str(), l.get("how").str(), l.get("took_ms").num())).collect();
    let shares: Vec<String> = j
        .get("shares")
        .arr()
        .iter()
        .take(5)
        .map(|s| format!("{} {:.0}", if s.get("name").str().is_empty() { s.get("kind").str() } else { s.get("name").str() }, s.get("ms").num()))
        .collect();
    Answer {
        who: who(j),
        sure: j.get("sure").str().into(),
        how: j.get("how").str().into(),
        chain: chain.join("; "),
        shares: shares.join(", "),
        took_ms: j.get("took_ms").num(),
        by: j.get("by").str().into(),
        after_ms: j.get("verdict_after_ms").num(),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Mark {
    Right,
    /// The right kind of trouble without a name: "not enough memory".
    KindOnly,
    Unsure,
    /// A freeze of 200 ms or more nobody reported.
    Missed,
    /// The truth itself is unclear and one of the two was named.
    Half,
    /// Named the one who only passed the delay on. Counts as wrong.
    Middleman,
    Wrong,
}

impl Mark {
    pub fn bad(self) -> bool {
        matches!(self, Mark::Wrong | Mark::Middleman)
    }
}

fn is_one_of(who: &str, list: &[&str], victim: &str) -> bool {
    list.iter().any(|x| *x == who || *x == "itself" && who == victim || who.strip_prefix("memory ").is_some_and(|m| m == *x))
}

pub fn mark(c: &Cast, t: Truth, a: Option<&Answer>, victim: &str) -> Mark {
    let Some(a) = a else { return Mark::Missed };
    if a.sure == "Unsure" || a.who == "unknown" {
        return Mark::Unsure;
    }
    let suspect = is_one_of(&a.who, c.suspect, victim);
    let base = is_one_of(&a.who, c.base, victim);
    let right = match t {
        Truth::Suspect => suspect,
        Truth::Base => base,
        Truth::Unclear => false,
        Truth::NoFreeze => false,
    };
    if right {
        Mark::Right
    } else if t == Truth::Unclear && (suspect || base) {
        Mark::Half
    } else if t == Truth::Suspect && (a.who == "memory" && c.suspect.contains(&"+memory") || a.who == "disk" && c.suspect.contains(&"+disk")) {
        Mark::KindOnly
    } else if is_one_of(&a.who, c.through, victim) {
        Mark::Middleman
    } else {
        Mark::Wrong
    }
}

pub fn list(c: &Cast, t: Truth) -> String {
    let names = |l: &[&str]| l.iter().filter(|n| !n.starts_with('+')).copied().collect::<Vec<_>>().join("|");
    match t {
        Truth::Suspect => names(c.suspect),
        Truth::Base => names(c.base),
        Truth::Unclear => format!("not sure ({} or {})", names(c.suspect), names(c.base)),
        Truth::NoFreeze => "silence".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const C: Cast = Cast { suspect: &["7z.exe", "+memory"], base: &["itself"], through: &["svchost.exe"] };

    fn named(who: &str, sure: &str) -> Answer {
        Answer { who: who.into(), sure: sure.into(), ..Answer::default() }
    }

    #[test]
    fn taking_the_suspect_away_decides() {
        assert_eq!(truth(&[500.0, 600.0, 550.0], &[20.0, 30.0, 25.0]), Truth::Suspect);
        assert_eq!(truth(&[500.0, 600.0, 550.0], &[510.0, 520.0, 490.0]), Truth::Base);
        assert_eq!(truth(&[500.0, 600.0, 550.0], &[300.0, 310.0, 290.0]), Truth::Unclear);
        assert_eq!(truth(&[90.0, 100.0], &[20.0, 30.0]), Truth::NoFreeze);
        assert_eq!(truth(&[500.0], &[]), Truth::NoFreeze);
    }

    #[test]
    fn single_freezes() {
        assert_eq!(expected(Truth::Suspect, true, 300.0, 20.0, true), Truth::Suspect);
        assert_eq!(expected(Truth::Suspect, true, 120.0, 20.0, true), Truth::NoFreeze);
        assert_eq!(expected(Truth::Suspect, true, 195.0, 20.0, true), Truth::Suspect);
        assert_eq!(expected(Truth::Suspect, true, 205.0, 20.0, false), Truth::NoFreeze);
        assert_eq!(expected(Truth::Suspect, false, 300.0, 20.0, true), Truth::Base);
        assert_eq!(expected(Truth::NoFreeze, true, 300.0, 20.0, true), Truth::Suspect);
        assert_eq!(expected(Truth::NoFreeze, true, 300.0, 110.0, true), Truth::Unclear);
    }

    #[test]
    fn marks() {
        let m = |t, who, sure| mark(&C, t, Some(&named(who, sure)), "view.exe");
        assert_eq!(m(Truth::Suspect, "7z.exe", "Likely"), Mark::Right);
        assert_eq!(m(Truth::Suspect, "memory 7z.exe", "Likely"), Mark::Right);
        assert_eq!(m(Truth::Suspect, "memory", "Likely"), Mark::KindOnly);
        assert_eq!(m(Truth::Suspect, "7z.exe", "Unsure"), Mark::Unsure);
        assert_eq!(m(Truth::Suspect, "itself", "Certain"), Mark::Wrong);
        assert_eq!(m(Truth::Suspect, "svchost.exe", "Certain"), Mark::Middleman);
        assert_eq!(m(Truth::Base, "itself", "Certain"), Mark::Right);
        assert_eq!(m(Truth::Base, "view.exe", "Certain"), Mark::Right);
        assert_eq!(m(Truth::Base, "7z.exe", "Certain"), Mark::Wrong);
        assert_eq!(m(Truth::Unclear, "7z.exe", "Certain"), Mark::Half);
        assert_eq!(m(Truth::Unclear, "chrome.exe", "Certain"), Mark::Wrong);
        assert_eq!(m(Truth::NoFreeze, "7z.exe", "Certain"), Mark::Wrong);
        assert_eq!(mark(&C, Truth::Base, None, "view.exe"), Mark::Missed);
        assert!(Mark::Middleman.bad() && Mark::Wrong.bad() && !Mark::Half.bad());
    }

    #[test]
    fn reads_the_programs_own_words() {
        let l = r#"{"t":"stall","stall":0,"victim":{"name":"view.exe","pid":7,"tid":8},"from_qpc":1,"to_qpc":2,"by":"ask","culprit":"program","name":"7z.exe","pid":5,"how":"TookProcessor","sure":"Likely","chain":[{"who":"view.exe","on":"7z.exe","how":"TookProcessor","took_ms":300.4}],"shares":[{"kind":"program","name":"7z.exe","ms":300.4},{"kind":"itself","name":"","ms":90.0}],"took_ms":400.0,"verdict_after_ms":350}"#;
        let a = answer(&Json::parse(l).unwrap());
        assert_eq!((a.who.as_str(), a.sure.as_str(), a.by.as_str()), ("7z.exe", "Likely", "ask"));
        assert_eq!(a.chain, "view.exe <- 7z.exe (TookProcessor 300)");
        assert_eq!(a.shares, "7z.exe 300, itself 90");
    }
}
