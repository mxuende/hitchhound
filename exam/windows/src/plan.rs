//! What happens in one round. Everything follows from (seed, cause), so every contestant meets the
//! same round: same names, same moments, same lengths. Nothing here touches Windows.

use crate::rng::Rng;

/// The culprit starts at a planned moment; those in the middle of a chain follow after `LEAD_MS`,
/// the victim after twice that. So the trap is always shut before the victim walks into it.
pub const LEAD_MS: u32 = 40;
/// The memory culprit needs this long before the stall to drive the victim's memory to the disk.
pub const PRESSURE_MS: u32 = 4_000;
/// A silence of the victim this long is written down, and voids the round if the culprit was silent.
pub const STALL_MS: f64 = 100.0;
/// A planted stall counts from here on. None is planned shorter; one that is did not work.
pub const PLANTED_MS: f64 = 300.0;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash, PartialOrd, Ord)]
pub enum Cause {
    Hog,
    HighBurst,
    ChildSwarm,
    DiskFlood,
    Mutex,
    FileLock,
    FileOpen,
    HelperFlood,
    HungWindow,
    Chain2,
    Chain3,
    Memory,
    OwnWork,
    OwnWait,
    /// The same, but the second thread sleeps on a timer object, as Rust's `thread::sleep` does.
    OwnTimer,
    SlowNet,
    // At the end, so that the seeds of the others keep their meaning.
    /// `Chain2` and `SlowNet`, but there were some quick answers before the slow one.
    Chain2Known,
    SlowNetKnown,
}

impl Cause {
    pub const ALL: [Cause; 18] = [
        Cause::Hog,
        Cause::HighBurst,
        Cause::ChildSwarm,
        Cause::DiskFlood,
        Cause::Mutex,
        Cause::FileLock,
        Cause::FileOpen,
        Cause::HelperFlood,
        Cause::HungWindow,
        Cause::Chain2,
        Cause::Chain3,
        Cause::Memory,
        Cause::OwnWork,
        Cause::OwnWait,
        Cause::OwnTimer,
        Cause::SlowNet,
        Cause::Chain2Known,
        Cause::SlowNetKnown,
    ];

    pub fn key(self) -> &'static str {
        match self {
            Cause::Hog => "hog",
            Cause::HighBurst => "high-burst",
            Cause::ChildSwarm => "child-swarm",
            Cause::DiskFlood => "disk-flood",
            Cause::Mutex => "mutex",
            Cause::FileLock => "file-lock",
            Cause::FileOpen => "file-open",
            Cause::HelperFlood => "helper-flood",
            Cause::HungWindow => "hung-window",
            Cause::Chain2 => "chain-2",
            Cause::Chain3 => "chain-3",
            Cause::Memory => "memory",
            Cause::OwnWork => "own-work",
            Cause::OwnWait => "own-wait",
            Cause::OwnTimer => "own-timer",
            Cause::SlowNet => "slow-net",
            Cause::Chain2Known => "chain-2-known",
            Cause::SlowNetKnown => "slow-net-known",
        }
    }

    pub fn text(self) -> &'static str {
        match self {
            Cause::Hog => "another program keeps every processor busy, at a priority just above normal",
            Cause::HighBurst => "another program bursts at high priority on every processor",
            Cause::ChildSwarm => "another program starts a flood of short-lived programs",
            Cause::DiskFlood => "another program floods the disk while the victim reads a file",
            Cause::Mutex => "another program sleeps or works while holding a named lock the victim needs",
            Cause::FileLock => "another program holds a locked part of a file the victim needs",
            Cause::FileOpen => "another program has a file open for itself alone; the victim keeps trying",
            Cause::HelperFlood => "another program floods a helper service the victim also asks",
            Cause::HungWindow => "the victim sends a message to another program's window, which does not answer",
            Cause::Chain2 => "the victim waits for a program that waits for the culprit",
            Cause::Chain3 => "the victim waits for a program that waits for a program that waits for the culprit",
            Cause::Memory => "another program takes more memory than there is; what the victim had in memory has to come from the disk again",
            Cause::OwnWork => "the victim itself calculates for too long",
            Cause::OwnWait => "the victim waits for its own second thread",
            Cause::OwnTimer => "the victim waits for its own second thread, which sleeps on a timer object",
            Cause::SlowNet => "the victim waits for a slow network answer from another program on this computer",
            Cause::Chain2Known => "like chain-2, after some quick answers",
            Cause::SlowNetKnown => "like slow-net, after some quick answers",
        }
    }

    pub fn parse(s: &str) -> Option<Cause> {
        Cause::ALL.into_iter().find(|c| c.key() == s)
    }

    /// The cause without the difference that only concerns what happened before.
    pub fn plain(self) -> Cause {
        match self {
            Cause::Chain2Known => Cause::Chain2,
            Cause::SlowNetKnown => Cause::SlowNet,
            c => c,
        }
    }

    /// The same questions were already answered quickly some times.
    pub fn known(self) -> bool {
        self.plain() != self
    }

    /// Fixed before the first result. The others came later and have no part in any comparison.
    pub fn compared(self) -> bool {
        !self.known() && self != Cause::OwnTimer
    }

    pub fn own_fault(self) -> bool {
        matches!(self, Cause::OwnWork | Cause::OwnWait | Cause::OwnTimer)
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Role {
    Victim,
    Culprit,
    /// The helper that is flooded, or the first program in a chain.
    MidA,
    MidB,
    /// The name under which the swarm's children run. Not started by the runner.
    Child,
    Noise(u32),
    Decoy,
    /// The program that waits, innocently, for the sleeping decoy.
    DecoyFriend,
}

impl Role {
    pub fn key(self) -> String {
        match self {
            Role::Victim => "victim".into(),
            Role::Culprit => "culprit".into(),
            Role::MidA => "mid-a".into(),
            Role::MidB => "mid-b".into(),
            Role::Child => "child".into(),
            Role::Noise(n) => format!("noise-{n}"),
            Role::Decoy => "decoy".into(),
            Role::DecoyFriend => "decoy-friend".into(),
        }
    }
    pub fn parse(s: &str) -> Option<Role> {
        [Role::Victim, Role::Culprit, Role::MidA, Role::MidB, Role::Child, Role::Decoy, Role::DecoyFriend]
            .into_iter()
            .chain((0..NOISE).map(Role::Noise))
            .find(|r| r.key() == s)
    }
}

/// Everyday background programs in every round.
pub const NOISE: u32 = 3;

/// An innocent program that is conspicuous at the very moment of the stall.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Decoy {
    None,
    /// One processor busy at below-normal priority.
    Processor,
    /// Writes a steady trickle to disk.
    Disk,
    /// Holds a lock of its own, asleep, exactly while the victim is frozen; its friend waits for it.
    Sleeper,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Planned {
    /// From the common start to the moment the culprit begins.
    pub at_ms: u32,
    /// Roughly how long the victim will be frozen.
    pub hold_ms: u32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Plan {
    pub seed: u64,
    pub cause: Cause,
    pub stalls: Vec<Planned>,
    /// Somebody moves the mouse over the victim's window during the round.
    pub hand: bool,
    /// While it holds the others up, the culprit works (true) or sleeps (false).
    pub busy: bool,
    pub decoy: Decoy,
    names: Vec<String>,
}

impl Plan {
    pub fn new(seed: u64, cause: Cause, stalls: usize) -> Plan {
        // Mixing the cause in keeps the rounds of one seed independent of each other.
        let mut r = Rng::new(seed.wrapping_mul(1_000_003) ^ ((cause as u64 + 1) << 48));
        let names = r.names(24);
        // Memory first has to be filled, which takes time.
        let mut at = if cause == Cause::Memory { 13_000 } else { 2_500 } + r.range(0, 1_500);
        let mut list = Vec::new();
        for _ in 0..stalls {
            // Stuttometer ignores gaps of 2 s and more, WTFIsStalling waits of more than 2 s, and
            // LagCam only hears of delays above about 200 ms: stay where all three can see.
            list.push(Planned { at_ms: at, hold_ms: r.range(300, 1_200) });
            // Our own program looks at one stall in 10 s at most, by default. The pause keeps it at
            // its normal settings, and gives every press of "I felt it" a window of its own.
            at += 11_000 + r.range(0, 1_500);
        }
        let takes_processors = matches!(cause, Cause::Hog | Cause::HighBurst | Cause::ChildSwarm | Cause::Memory);
        let decoy = match r.range(0, 5) {
            // Next to a program that takes every processor, one more busy one is not innocent.
            0 | 1 if !takes_processors => Decoy::Processor,
            2 if !matches!(cause, Cause::DiskFlood | Cause::Memory) => Decoy::Disk,
            3 | 4 => Decoy::Sleeper,
            _ => Decoy::None,
        };
        Plan { seed, cause, stalls: list, hand: r.chance(67), busy: r.chance(50), decoy, names }
    }

    /// The program name (without .exe) of a role.
    pub fn exe(&self, role: Role) -> &str {
        let i = match role {
            Role::Victim => 0,
            Role::Culprit => 1,
            Role::MidA => 2,
            Role::MidB => 3,
            Role::Child => 4,
            Role::Decoy => 5,
            Role::DecoyFriend => 6,
            Role::Noise(n) => 7 + n as usize,
        };
        &self.names[i]
    }

    /// Invented names for locks, pipes and files; they must not explain themselves either.
    pub fn object(&self, n: usize) -> &str {
        &self.names[12 + n]
    }

    /// The programs the runner starts, the victim last.
    pub fn cast(&self) -> Vec<Role> {
        let mut v: Vec<Role> = (0..NOISE).map(Role::Noise).collect();
        match self.decoy {
            Decoy::None => {}
            Decoy::Processor | Decoy::Disk => v.push(Role::Decoy),
            Decoy::Sleeper => v.extend([Role::Decoy, Role::DecoyFriend]),
        }
        match self.cause.plain() {
            Cause::OwnWork | Cause::OwnWait | Cause::OwnTimer => {}
            // Servers before those who call them.
            Cause::HelperFlood => v.extend([Role::MidA, Role::Culprit]),
            Cause::Chain2 => v.extend([Role::Culprit, Role::MidA]),
            Cause::Chain3 => v.extend([Role::Culprit, Role::MidB, Role::MidA]),
            _ => v.push(Role::Culprit),
        }
        v.push(Role::Victim);
        v
    }

    /// "culprit", "middle", "victim" or "innocent".
    pub fn part(&self, role: Role) -> &'static str {
        match role {
            Role::Victim if self.cause.own_fault() => "culprit",
            Role::Victim => "victim",
            Role::Culprit | Role::Child => "culprit",
            Role::MidA | Role::MidB => "middle",
            _ => "innocent",
        }
    }

    /// From the common start until everything has happened.
    pub fn length_ms(&self) -> u32 {
        self.stalls.last().map_or(0, |s| s.at_ms + s.hold_ms + 2 * LEAD_MS)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn same_seed_same_round() {
        for c in Cause::ALL {
            assert_eq!(Plan::new(5, c, 2), Plan::new(5, c, 2));
            assert_ne!(Plan::new(5, c, 2).names, Plan::new(6, c, 2).names);
            assert_eq!(Cause::parse(c.key()), Some(c));
        }
        assert_ne!(Plan::new(5, Cause::Hog, 2).names, Plan::new(5, Cause::Mutex, 2).names);
    }

    #[test]
    fn every_round_has_one_guilty_party_and_innocents() {
        for seed in 0..200 {
            for c in Cause::ALL {
                let p = Plan::new(seed, c, 2);
                let cast = p.cast();
                let guilty: Vec<Role> = cast.iter().copied().filter(|r| p.part(*r) == "culprit").collect();
                assert_eq!(guilty.len(), 1, "{c:?}");
                assert_eq!(guilty[0] == Role::Victim, c.own_fault());
                assert_eq!(*cast.last().unwrap(), Role::Victim);
                assert!(cast.iter().filter(|r| p.part(**r) == "innocent").count() >= 3);
                for r in &cast {
                    assert_eq!(Role::parse(&r.key()), Some(*r));
                }
                let mut exes: Vec<&str> = cast.iter().map(|r| p.exe(*r)).chain([p.exe(Role::Child)]).chain((0..12).map(|n| p.object(n))).collect();
                let n = exes.len();
                exes.sort_unstable();
                exes.dedup();
                assert_eq!(exes.len(), n, "every name is used once");
            }
        }
    }

    /// The gaps that make the round fair to everybody.
    #[test]
    fn stalls_stay_where_every_contestant_can_see_them() {
        for seed in 0..500 {
            let p = Plan::new(seed, Cause::Mutex, 3);
            assert!(p.stalls.iter().all(|s| (300..=1200).contains(&s.hold_ms)));
            assert!(p.stalls.windows(2).all(|w| w[1].at_ms - w[0].at_ms >= 11_000));
        }
    }
}
