//! A person drawn by lot. Everything follows from one number: hands, habits, computer, what happens to the program under
//! test, and which trouble comes when. A person can be written down as text, so that a mistake can be played again and made
//! smaller: `seed=1007 react=0 plants=2 minutes=3` is person 1007 with patient hands and only the third trouble of the day.
use crate::day::{needs_window, Person, Plant};
use crate::rng::Rng;
use std::collections::HashSet;

/// Name of a trait and its levels with their likelihood. Level 0 is the plain one: nothing special.
type Trait = (&'static str, &'static [(&'static str, u64)]);
pub const TRAITS: &[Trait] = &[
    // hands
    ("pace", &[("normal", 5), ("hasty", 3), ("slow", 2)]),
    ("keys", &[("mouse and keyboard", 8), ("keyboard only", 2)]),
    ("react", &[("waits", 4), ("clicks again and again", 4), ("types on", 3), ("switches away", 3), ("starts it three times", 2), ("ends it", 2)]),
    // habits
    ("work", &[("paperwork", 4), ("studies", 3), ("programs", 2), ("family", 3), ("a bit of everything", 3)]),
    ("browser", &[("edge", 5), ("chrome", 5), ("both", 2)]),
    ("tabs", &[("some", 5), ("one", 2), ("many", 4)]),
    ("windows", &[("tidy", 4), ("leaves everything open", 5)]),
    ("layout", &[("as they come", 4), ("maximised", 5), ("side by side", 2)]),
    ("together", &[("one thing at a time", 5), ("several at once", 4)]),
    ("breaks", &[("short", 8), ("long", 1)]),
    ("films", &[("none", 5), ("in a window", 3), ("full screen", 2)]),
    ("office", &[("no", 5), ("yes", 3)]),
    // computer
    ("background", &[("some programs", 5), ("clean", 2), ("many programs", 4)]),
    ("processors", &[("four", 7), ("two", 3)]),
    ("memory", &[("plenty", 6), ("4 GB", 3), ("2 GB", 1)]),
    ("disk", &[("room", 8), ("nearly full", 2), ("full", 1)]),
    ("desktop", &[("tidy", 7), ("thousands of files", 2)]),
    ("names", &[("latin", 5), ("chinese", 4), ("cyrillic", 2), ("arabic and signs", 1)]),
    ("network", &[("fine", 6), ("dead drives and links", 3)]),
    ("recorder", &[("none", 8), ("another one runs", 1)]),
    ("scanner", &[("on", 7), ("off", 2), ("scans everything", 2)]),
    // the program under test
    ("ours", &[("all day", 6), ("started late", 1), ("paused and resumed", 1), ("in Chinese", 2), ("killed and started again", 1), ("started twice", 1)]),
    // trouble
    ("trouble", &[("one at a time", 5), ("two at once", 3), ("while a program starts", 2)]),
    ("length", &[("middle", 5), ("short", 4), ("long", 2)]),
    ("first", KINDS),
    // Added later. People below 2000 do not have them, so they stay who they were.
    ("morning", &[("quiet", 6), ("opens everything at once", 4)]),
    ("thirty", &[("no", 7), ("thirty tabs", 3)]),
    ("game", &[("none", 7), ("full screen with Alt+Tab", 3)]),
    ("call", &[("none", 7), ("video calls", 3)]),
    ("lid", &[("stays open", 8), ("closed for an hour", 2)]),
    ("stick", &[("none", 7), ("pulled out while in use", 3)]),
    ("printer", &[("none", 7), ("switched off", 3)]),
    ("users", &[("one", 7), ("two", 3)]),
    ("drive", &[("fast", 7), ("slow", 3)]),
    // Added on 2026-12-28. People below 3000 do not have them.
    ("screen", &[("stays", 6), ("docked and undocked", 2), ("the game brings its own size", 2)]),
    ("power", &[("charger", 7), ("battery", 3)]),
    ("remote", &[("no", 7), ("remote desktop", 3)]),
    ("evening", &[("no", 6), ("twenty programs open", 4)]),
    ("kills", &[("no", 6), ("ends programs in the Task Manager", 4)]),
];
/// How many traits people with this number have.
fn known(seed: u64) -> usize {
    match seed {
        0..2000 => 25,
        2000..3000 => 34,
        _ => TRAITS.len(),
    }
}
/// Every known freeze; the trait says which one comes first.
const KINDS: &[(&str, u64)] = &[
    ("own-work", 3), ("own-wait", 2), ("lock", 2), ("file", 2), ("busy-file", 1), ("slow-answer", 2), ("chain", 1), ("neighbour", 2), ("helper-flood", 1), ("net-dead", 2),
    ("burst", 3), ("hog", 3), ("swarm", 1), ("disk-flood", 2), ("memory", 1), ("notepad-wrap", 2), ("paint-invert", 1), ("share-gone", 1),
];

#[derive(Clone, Debug, PartialEq)]
pub struct Life {
    pub seed: u64,
    /// Level of every trait.
    v: Vec<u8>,
    /// Only these troubles of the day; empty = all.
    pub only: Vec<usize>,
    pub minutes: u64,
    /// One of the four people written down by hand, not drawn.
    pub fixed: Option<Person>,
}

type Pair = (u8, u8, u8, u8);
fn pairs(v: &[u8]) -> impl Iterator<Item = Pair> + '_ {
    (0..v.len()).flat_map(move |a| (a + 1..v.len()).map(move |b| (a as u8, v[a], b as u8, v[b])))
}

/// People with even numbers are drawn by likelihood. For odd numbers those are looked for who bring the most pairs of traits
/// that nobody before them in the same thousand had. So person N is always the same, however many were played.
fn draw(seed: u64, seen: &HashSet<Pair>) -> Vec<u8> {
    let mut r = Rng::new(seed, "life");
    let likely = |r: &mut Rng| -> Vec<u8> {
        TRAITS[..known(seed)]
            .iter()
            .map(|(_, l)| {
                let mut n = r.range(1, l.iter().map(|x| x.1).sum());
                l.iter().position(|x| if n <= x.1 { true } else { n -= x.1; false }).unwrap_or(0) as u8
            })
            .collect()
    };
    let mut v = if seed % 2 == 0 { likely(&mut r) } else { rare(&mut r, seed, seen) };
    v.resize(TRAITS.len(), 0);
    v
}
fn rare(r: &mut Rng, seed: u64, seen: &HashSet<Pair>) -> Vec<u8> {
    (0..60)
        .map(|_| TRAITS[..known(seed)].iter().map(|(_, l)| r.range(0, l.len() as u64 - 1) as u8).collect::<Vec<u8>>())
        .max_by_key(|v| pairs(v).filter(|p| !seen.contains(p)).count())
        .unwrap_or_default()
}
fn before(seed: u64) -> HashSet<Pair> {
    let mut seen = HashSet::new();
    for s in seed / 1000 * 1000..seed {
        seen.extend(pairs(&draw(s, &seen)).collect::<Vec<_>>());
    }
    seen
}
/// Pairs of traits these people have had, and how many there are.
pub fn covered(seeds: &[u64]) -> (usize, usize) {
    let mut seen = HashSet::new();
    seeds.iter().for_each(|s| seen.extend(pairs(&Life::drawn(*s, 1).v).collect::<Vec<_>>()));
    let n: Vec<usize> = TRAITS.iter().map(|t| t.1.len()).collect();
    (seen.len(), (0..n.len()).flat_map(|a| (a + 1..n.len()).map(move |b| (a, b))).map(|(a, b)| n[a] * n[b]).sum())
}

impl Life {
    pub fn drawn(seed: u64, minutes: u64) -> Life {
        Life { seed, v: draw(seed, &before(seed)), only: vec![], minutes, fixed: None }
    }
    pub fn fixed(p: Person, seed: u64, minutes: u64) -> Life {
        Life { seed, v: vec![0; TRAITS.len()], only: vec![], minutes, fixed: Some(p) }
    }
    /// `seed=N trait=level ... plants=a,b minutes=N`
    pub fn parse(text: &str, minutes: u64) -> Result<Life, String> {
        let words: Vec<(&str, &str)> = text.split_whitespace().filter_map(|w| w.split_once('=')).collect();
        let seed = words.iter().find(|w| w.0 == "seed").and_then(|w| w.1.parse().ok()).ok_or("no seed=")?;
        let mut l = Life::drawn(seed, minutes);
        for (k, v) in words {
            match k {
                "seed" => {}
                "minutes" => l.minutes = v.parse().map_err(|_| format!("minutes={v}"))?,
                "plants" => l.only = v.split(',').map(|n| n.parse().map_err(|_| format!("plants={v}"))).collect::<Result<_, _>>()?,
                _ => {
                    let i = TRAITS.iter().position(|t| t.0 == k).ok_or(format!("no trait {k}"))?;
                    l.v[i] = v.parse().ok().filter(|n| (*n as usize) < TRAITS[i].1.len()).ok_or(format!("{k}={v}"))?;
                }
            }
        }
        Ok(l)
    }
    pub fn text(&self) -> String {
        let t: Vec<String> = TRAITS.iter().zip(&self.v).map(|(t, v)| format!("{}={v}", t.0)).collect();
        let p = if self.only.is_empty() { String::new() } else { format!(" plants={}", self.only.iter().map(usize::to_string).collect::<Vec<_>>().join(",")) };
        format!("seed={} {}{p} minutes={}", self.seed, t.join(" "), self.minutes)
    }
    /// In words, without what is plain.
    pub fn words(&self) -> String {
        match self.fixed {
            Some(p) => p.key().into(),
            None => TRAITS.iter().zip(&self.v).filter(|(_, v)| **v > 0).map(|(t, v)| format!("{}: {}", t.0, t.1[*v as usize].0)).collect::<Vec<_>>().join("; "),
        }
    }
    pub fn name(&self) -> String {
        format!("{}-{}", self.fixed.map_or("person", Person::key), self.seed)
    }
    pub fn level(&self, name: &str) -> u8 {
        TRAITS.iter().position(|t| t.0 == name).map_or(0, |i| self.v[i])
    }
    pub fn word(&self, name: &str) -> &'static str {
        TRAITS.iter().zip(&self.v).find(|(t, _)| t.0 == name).map_or("", |(t, v)| t.1[usize::from(*v)].0)
    }
    /// The same person without this special trait.
    pub fn without(&self, i: usize) -> Option<Life> {
        // The kind of the first trouble is no trait to take away, it is the trouble itself.
        (self.v[i] > 0 && TRAITS[i].0 != "first").then(|| {
            let mut l = self.clone();
            l.v[i] = 0;
            l
        })
    }
    pub fn old_computer(&self) -> bool {
        self.fixed == Some(Person::Parent)
    }
    pub fn habits(&self) -> Vec<(&'static str, u64)> {
        let mut h: Vec<(&'static str, u64)> = match (self.fixed, self.level("work")) {
            (Some(p), _) => return p.habits().to_vec(),
            (_, 0) => Person::Office.habits().to_vec(),
            (_, 1) => Person::Student.habits().to_vec(),
            (_, 2) => Person::Coder.habits().to_vec(),
            (_, 3) => Person::Parent.habits().to_vec(),
            _ => Person::ALL.iter().flat_map(|p| p.habits()).copied().collect(),
        };
        match self.level("films") {
            0 => h.retain(|x| !x.0.starts_with("video")),
            1 => h.push(("video", 6)),
            _ => h.extend([("video", 3), ("video-full", 8)]),
        }
        if self.level("desktop") > 0 {
            h.push(("desktop", 6));
        }
        if self.level("network") > 0 {
            h.push(("dead-links", 5));
        }
        for (name, what) in [("thirty", "tabs"), ("game", "game"), ("call", "call"), ("stick", "stick"), ("printer", "print"), ("remote", "remote"), ("kills", "ends-programs")] {
            if self.level(name) > 0 {
                h.push((what, 7));
            }
        }
        if self.level("screen") == 2 && self.level("game") == 0 {
            h.push(("game", 7));
        }
        h
    }

    /// The troubles of the day. The numbering stays when some are left out.
    pub fn plants(&self) -> Vec<(usize, Plant)> {
        if let Some(p) = self.fixed {
            return crate::day::plants(p, self.seed, self.minutes).into_iter().enumerate().collect();
        }
        let mut r = Rng::new(self.seed, "trouble");
        let mut deck: Vec<&'static str> = vec![];
        let first = KINDS[self.level("first") as usize].0;
        let few = self.level("memory") == 0;
        let all: Vec<Plant> = (0..12)
            .map(|i| {
                if deck.is_empty() {
                    // Eating the memory takes most of a minute: only for those who have little of it, or as the first one.
                    deck = KINDS.iter().filter(|k| k.0 != "memory" || !few).flat_map(|(k, n)| std::iter::repeat_n(*k, *n as usize)).collect();
                    r.shuffle(&mut deck);
                }
                let kind = if i == 0 { first } else { deck.pop().unwrap_or("own-work") };
                let hold_ms = match self.level("length") {
                    1 => r.skewed(220, 900),
                    2 if i % 3 == 0 => r.skewed(5_000, 30_000),
                    _ => r.skewed(700, 5_000),
                };
                let (dice, over) = (r.range(0, 99), *r.pick(&["burst", "hog", "disk-flood"]));
                Plant {
                    at_ms: 35_000 + i * 72_000 + r.range(0, 45_000),
                    kind,
                    hold_ms,
                    busy: r.chance(50),
                    also: (self.level("trouble") == 1 && dice < 70 && needs_window(kind) && !matches!(kind, "memory" | "disk-flood") ).then_some(over),
                    starting: self.level("trouble") == 2 && dice < 60 && needs_window(kind) && !matches!(kind, "memory" | "share-gone"),
                }
            })
            .collect();
        let chosen: Vec<(usize, Plant)> = all.into_iter().enumerate().filter(|(i, _)| self.only.is_empty() || self.only.contains(i)).collect();
        if self.only.is_empty() {
            return chosen.into_iter().filter(|(_, p)| p.at_ms + 20_000 < self.minutes * 60_000).collect();
        }
        // A person made smaller does not wait for hours: the same troubles, one after another.
        chosen.into_iter().enumerate().map(|(n, (i, p))| (i, Plant { at_ms: 25_000 + n as u64 * 45_000, ..p })).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn one_number_makes_one_person() {
        for s in [1000, 1001, 1007, 2013] {
            assert_eq!(Life::drawn(s, 12), Life::drawn(s, 12));
            assert_eq!(Life::drawn(s, 12).plants(), Life::drawn(s, 12).plants());
        }
        assert_ne!(Life::drawn(1001, 12).v, Life::drawn(1003, 12).v);
        // People below 2000 stay who they were: written down on 2026-12-27.
        assert!(Life::drawn(1005, 8).text().starts_with("seed=1005 pace=0 keys=1 react=0 work=4 browser=0 tabs=2 windows=1 layout=2 together=0 breaks=0 films=2 office=0 background=1 processors=1 memory=2 disk=2 desktop=1 names=3 network=1 recorder=1 scanner=2 ours=3 trouble=2 length=0 first=13 morning=0"));
        // So do those below 3000: written down on 2026-12-28.
        let ends = "screen=0 power=0 remote=0 evening=0 kills=0 minutes=12";
        assert_eq!(Life::drawn(2007, 12).text(), format!("seed=2007 pace=2 keys=1 react=5 work=0 browser=2 tabs=0 windows=1 layout=0 together=1 breaks=1 films=2 office=0 background=2 processors=1 memory=0 disk=0 desktop=0 names=3 network=0 recorder=1 scanner=1 ours=2 trouble=1 length=1 first=7 morning=1 thirty=0 game=1 call=1 lid=0 stick=1 printer=1 users=0 drive=1 {ends}"));
        assert_eq!(Life::drawn(2018, 12).text(), format!("seed=2018 pace=1 keys=1 react=2 work=0 browser=0 tabs=0 windows=1 layout=2 together=0 breaks=1 films=1 office=0 background=1 processors=0 memory=0 disk=0 desktop=0 names=0 network=0 recorder=0 scanner=1 ours=0 trouble=0 length=0 first=0 morning=1 thirty=0 game=0 call=0 lid=0 stick=1 printer=0 users=0 drive=0 {ends}"));
        // The text is the person.
        let l = Life::drawn(1005, 12);
        assert_eq!(Life::parse(&l.text(), 12).unwrap(), l);
        assert!(Life::parse("seed=3 nonsense=1", 12).is_err() && Life::parse("seed=3 react=99", 12).is_err() && Life::parse("react=1", 12).is_err());
    }
    #[test]
    fn looking_for_new_combinations_finds_more_than_chance() {
        let odd: Vec<u64> = (0..50).map(|i| 3001 + 2 * i).collect();
        let even: Vec<u64> = (0..50).map(|i| 3000 + 2 * i).collect();
        let (a, all) = covered(&odd);
        let (b, _) = covered(&even);
        assert!(a > b + all / 20, "{a} {b} of {all}");
        let both: Vec<u64> = (3000..3100).collect();
        assert!(covered(&both).0 * 100 > all * 90, "{:?}", covered(&both));
    }
    #[test]
    fn every_trouble_comes_first_for_somebody_and_the_day_is_full() {
        let mut first = HashSet::new();
        for s in 1000..1060 {
            let p = Life::drawn(s, 12).plants();
            assert!((7..=10).contains(&p.len()), "{}", p.len());
            assert!(p.iter().all(|x| (220..=30_000).contains(&x.1.hold_ms)));
            first.insert(p[0].1.kind);
        }
        assert!(first.len() >= KINDS.len() - 1, "{first:?}");
    }
    #[test]
    fn a_smaller_person_keeps_the_trouble() {
        let l = Life::drawn(1003, 12);
        let (i, p) = l.plants()[2].clone();
        let mut small = l.clone();
        small.only = vec![i];
        let q = small.plants();
        assert_eq!((q.len(), q[0].0, q[0].1.kind, q[0].1.hold_ms), (1, i, p.kind, p.hold_ms));
        let n = (0..TRAITS.len()).filter_map(|i| l.without(i)).count();
        assert!(n > 5);
    }
}
