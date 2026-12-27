//! What a day looks like: who, which activities how often, and which known freezes are mixed in when.
//! Everything follows from person and seed.
use crate::rng::Rng;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Person {
    Office,
    Student,
    Coder,
    Parent,
}

impl Person {
    pub const ALL: [Person; 4] = [Person::Office, Person::Student, Person::Coder, Person::Parent];
    pub fn key(self) -> &'static str {
        match self {
            Person::Office => "office",
            Person::Student => "student",
            Person::Coder => "coder",
            Person::Parent => "parent",
        }
    }
    pub fn parse(s: &str) -> Option<Person> {
        Person::ALL.into_iter().find(|p| p.key() == s)
    }
    /// Activity and how likely it is, compared with the others.
    pub fn habits(self) -> &'static [(&'static str, u64)] {
        match self {
            Person::Office => &[
                ("mail", 6), ("tabs", 6), ("writer", 5), ("sheet", 4), ("notes", 3), ("folders", 3), ("small-app", 5), ("zip-documents", 2), ("presentation", 1),
                ("read", 3), ("picture", 1), ("task-manager", 1), ("coffee", 2),
            ],
            Person::Student => &[
                ("video", 6), ("video-full", 2), ("tabs", 5), ("download", 4), ("unpack", 3), ("notes", 5), ("writer", 3), ("small-app", 5), ("picture", 2), ("folders", 2),
                ("read", 3), ("coffee", 2),
            ],
            Person::Coder => &[
                ("build", 6), ("git", 4), ("edit-code", 6), ("tabs", 4), ("shell", 3), ("small-app", 5), ("history", 2), ("folders", 2), ("go-build", 2), ("task-manager", 2),
                ("read", 3), ("coffee", 2),
            ],
            Person::Parent => &[
                ("tabs", 5), ("mail", 4), ("picture", 3), ("folders", 4), ("notes", 3), ("small-app", 6), ("video", 3), ("download", 2), ("read", 4), ("sheet", 1), ("coffee", 2),
            ],
        }
    }
    /// Known freezes this person can meet, with weights.
    fn troubles(self) -> &'static [(&'static str, u64)] {
        const COMMON: &[(&str, u64)] = &[
            ("own-work", 3), ("own-wait", 2), ("lock", 2), ("file", 2), ("busy-file", 1), ("slow-answer", 2), ("chain", 1), ("neighbour", 2), ("helper-flood", 1), ("net-dead", 2),
            ("burst", 3), ("hog", 3), ("swarm", 1), ("disk-flood", 2), ("notepad-wrap", 2), ("paint-invert", 1), ("share-gone", 1),
        ];
        const OLD: &[(&str, u64)] = &[
            ("own-work", 3), ("own-wait", 2), ("lock", 1), ("file", 1), ("busy-file", 1), ("slow-answer", 1), ("neighbour", 2), ("net-dead", 2), ("burst", 3), ("hog", 4),
            ("disk-flood", 3), ("memory", 2), ("notepad-wrap", 2), ("paint-invert", 1), ("share-gone", 1),
        ];
        if self == Person::Parent { OLD } else { COMMON }
    }
}

/// One freeze whose cause we know, because we made it.
#[derive(Clone, Debug, PartialEq)]
pub struct Plant {
    pub at_ms: u64,
    pub kind: &'static str,
    pub hold_ms: u64,
    /// The culprit works while it is in the way, instead of sleeping.
    pub busy: bool,
    /// A second trouble at the same moment.
    pub also: Option<&'static str>,
    /// The program was opened just before.
    pub starting: bool,
}

/// Kinds that need the person to do something in a certain window; the others hit whatever is in front.
pub fn needs_window(kind: &str) -> bool {
    !matches!(kind, "burst" | "hog" | "swarm")
}

/// About one every three minutes, never regular. Every kind is dealt before one comes twice as often as it should.
pub fn plants(person: Person, seed: u64, minutes: u64) -> Vec<Plant> {
    let mut r = Rng::new(seed, person.key());
    let mut deck: Vec<&'static str> = vec![];
    let n = (minutes * 10 / 28).max(1);
    let slot = minutes * 60_000 / n;
    (0..n)
        .map(|i| {
            if deck.is_empty() {
                deck = person.troubles().iter().flat_map(|(k, n)| std::iter::repeat_n(*k, *n as usize)).collect();
                r.shuffle(&mut deck);
            }
            let kind = deck.pop().unwrap_or("own-work");
            Plant { at_ms: i * slot + r.range(slot / 10, slot * 9 / 10), kind, hold_ms: r.skewed(280, 5_000), busy: r.chance(50), also: None, starting: false }
        })
        .collect()
}

/// The next thing the person does: by habit, not the same twice running.
pub fn next(habits: &[(&'static str, u64)], r: &mut Rng, before: &str) -> &'static str {
    let all: Vec<_> = habits.iter().filter(|h| h.0 != before).collect();
    let mut n = r.range(1, all.iter().map(|h| h.1).sum());
    for h in &all {
        if n <= h.1 {
            return h.0;
        }
        n -= h.1;
    }
    "notes"
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_day_repeats_with_its_seed_and_differs_without() {
        for p in Person::ALL {
            assert_eq!(plants(p, 3, 45), plants(p, 3, 45));
            assert_ne!(plants(p, 3, 45), plants(p, 4, 45));
            let d = plants(p, 3, 45);
            assert_eq!(d.len(), 16);
            assert!(d.windows(2).all(|w| w[0].at_ms < w[1].at_ms) && d.last().unwrap().at_ms < 45 * 60_000);
            assert!(d.iter().all(|x| (280..=5000).contains(&x.hold_ms)));
        }
    }
    #[test]
    fn everybody_does_everything_sooner_or_later() {
        for p in Person::ALL {
            let mut r = Rng::new(1, "x");
            let mut seen = std::collections::BTreeSet::new();
            let mut last = "";
            for _ in 0..2000 {
                let a = next(p.habits(), &mut r, last);
                assert_ne!(a, last);
                last = a;
                seen.insert(a);
            }
            assert_eq!(seen.len(), p.habits().len());
        }
    }
}
