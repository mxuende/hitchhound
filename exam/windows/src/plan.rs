//! What happens in one round. Everything follows from (seed, cause), so every contestant meets the
//! same round: same names, same moments, same lengths. Nothing here touches Windows.

use crate::rng::Rng;

/// The culprit starts at a planned moment; those in the middle of a chain follow after `LEAD_MS`,
/// the victim after twice that. So the trap is always shut before the victim walks into it.
pub const LEAD_MS: u32 = 40;
/// The memory culprit needs this long before the stall to drive the victim's memory to the disk.
pub const PRESSURE_MS: u32 = 4_000;
/// After a look that was hard on the computer (little memory, slow disk) LagCam leaves it alone for
/// up to a minute. The second freeze must not fall into that, or it would be no case at all.
pub const REST_MS: u32 = 62_000;
/// How long before freeze number `n` the one starts who eats the memory, how long before it he takes
/// more than there is, and how long before it he has to end. The first time a moment before (but more
/// than 10 s, because the whole computer may already stand still while he eats), the second time
/// longer ago than `REST_MS`: LagCam may have looked at such a standstill, and then it rests.
pub fn eaten_ms(n: usize) -> [u32; 3] {
    let end = if n % 2 == 0 { 13_000 } else { REST_MS + 4_000 };
    // The first time the disk needs longer: what is sent to it was never written before.
    [end + 31_000, end + 15_000, end]
}
/// A silence of the victim this long is written down, and voids the round if the culprit was silent.
pub const STALL_MS: f64 = 100.0;
/// A planted stall counts from here on. None is planned shorter; one that is did not work.
pub const PLANTED_MS: f64 = 300.0;
/// Nobody has touched mouse or keyboard for this long: then nobody is at the computer. Our program
/// rests from then on (docs/DESIGN.md, C5).
pub const ALONE_MS: u32 = 30_000;
/// Windows gives up on a computer that does not answer after about 20 s; a round waits this long.
pub const GIVES_UP_MS: u32 = 30_000;
/// Somebody who comes back moves the mouse or types for this long.
pub const TOUCH_MS: u32 = 1_500;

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
    /// Nobody is there when it freezes; in the middle of the freeze somebody comes back.
    OwnWorkBack,
    HogBack,
    Chain3Back,
    HungWindowBack,
    /// Nobody is there when it freezes, and nobody comes.
    HogAlone,
    Chain3Alone,
    /// A program starts and reads its own files from the disk, while two others start as well.
    ColdStart,
    /// The same, and a scanner goes through many files.
    ColdStartScan,
    /// A program starts and asks for a file in a network folder that does not answer, while two others start.
    DeadFolder,
    /// The opposite case: `Memory`, while two others start.
    MemoryStart,
    /// The one who ate the memory is gone; only then the victim uses its old pages again.
    MemoryOld,
    /// The same with memory of its own, which comes back from the swap file.
    MemorySwap,
    /// Like `HungWindow`, while a third program keeps asking the victim's window something.
    HungWindowAsked,
    /// Like `HungWindow`, but the victim asks all windows of the desktop, one after the other.
    Broadcast,
    /// The victim pastes; the program that the text was copied from hands it over only now, and slowly.
    Paste,
}

impl Cause {
    pub const ALL: [Cause; 33] = [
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
        Cause::OwnWorkBack,
        Cause::HogBack,
        Cause::Chain3Back,
        Cause::HungWindowBack,
        Cause::HogAlone,
        Cause::Chain3Alone,
        Cause::ColdStart,
        Cause::ColdStartScan,
        Cause::DeadFolder,
        Cause::MemoryStart,
        Cause::MemoryOld,
        Cause::MemorySwap,
        Cause::HungWindowAsked,
        Cause::Broadcast,
        Cause::Paste,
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
            Cause::OwnWorkBack => "own-work-back",
            Cause::HogBack => "hog-back",
            Cause::Chain3Back => "chain-3-back",
            Cause::HungWindowBack => "hung-window-back",
            Cause::HogAlone => "hog-alone",
            Cause::Chain3Alone => "chain-3-alone",
            Cause::ColdStart => "cold-start",
            Cause::ColdStartScan => "cold-start-scan",
            Cause::DeadFolder => "dead-folder",
            Cause::MemoryStart => "memory-start",
            Cause::MemoryOld => "memory-old",
            Cause::MemorySwap => "memory-swap",
            Cause::HungWindowAsked => "hung-window-asked",
            Cause::Broadcast => "broadcast",
            Cause::Paste => "paste",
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
            Cause::OwnWorkBack => "like own-work, and somebody comes back in the middle of the freeze",
            Cause::HogBack => "like hog, and somebody comes back in the middle of the freeze",
            Cause::Chain3Back => "like chain-3, and somebody comes back in the middle of the freeze",
            Cause::HungWindowBack => "like hung-window, and somebody comes back in the middle of the freeze",
            Cause::HogAlone => "like hog, and nobody has touched the computer for 40 s",
            Cause::Chain3Alone => "like chain-3, and nobody has touched the computer for 40 s",
            Cause::ColdStart => "a program that starts reads its own files from the disk; two others start beside it",
            Cause::ColdStartScan => "like cold-start, while a scanner reads many files",
            Cause::DeadFolder => "a program that starts waits for a network folder that does not answer; two others start beside it",
            Cause::MemoryStart => "like memory, while two others start and read their own files",
            Cause::MemoryOld => "another program took more memory than there is and has ended since; then the victim, which has been there for longer, needs from the disk what it had in memory",
            Cause::MemorySwap => "like memory-old, but what the victim needs was its own memory and comes from the swap file",
            Cause::HungWindowAsked => "like hung-window, while a third program keeps asking the victim's window small things",
            Cause::Broadcast => "the victim sends a message to all windows; the one of another program does not answer",
            Cause::Paste => "the victim pastes, and the program it was copied from takes long to hand the text over",
        }
    }

    pub fn parse(s: &str) -> Option<Cause> {
        Cause::ALL.into_iter().find(|c| c.key() == s)
    }

    /// The cause without what is special around it.
    pub fn plain(self) -> Cause {
        match self {
            Cause::Chain2Known => Cause::Chain2,
            Cause::SlowNetKnown => Cause::SlowNet,
            Cause::OwnWorkBack => Cause::OwnWork,
            Cause::HogBack | Cause::HogAlone => Cause::Hog,
            Cause::Chain3Back | Cause::Chain3Alone => Cause::Chain3,
            Cause::HungWindowBack => Cause::HungWindow,
            Cause::MemoryStart | Cause::MemoryOld | Cause::MemorySwap => Cause::Memory,
            Cause::HungWindowAsked | Cause::Broadcast => Cause::HungWindow,
            c => c,
        }
    }

    /// The same questions were already answered quickly some times.
    pub fn known(self) -> bool {
        matches!(self, Cause::Chain2Known | Cause::SlowNetKnown)
    }

    /// Nobody is at the computer until the middle of the freeze.
    pub fn back(self) -> bool {
        matches!(self, Cause::OwnWorkBack | Cause::HogBack | Cause::Chain3Back | Cause::HungWindowBack)
    }

    /// Fixed before the first result. The others came later and have no part in any comparison.
    pub fn compared(self) -> bool {
        self.plain() == self && !matches!(self, Cause::OwnTimer | Cause::Paste) && !self.starts()
    }

    /// What freezes is a program that has just been started, not the victim that is there all the time.
    pub fn starts(self) -> bool {
        matches!(self, Cause::ColdStart | Cause::ColdStartScan | Cause::DeadFolder)
    }

    /// Two innocent programs start at the same moment and read their own files from the disk.
    pub fn others_start(self) -> bool {
        self.starts() || self == Cause::MemoryStart
    }

    /// The memory was eaten by a program that has ended before the freeze.
    pub fn after_shortage(self) -> bool {
        matches!(self, Cause::MemoryOld | Cause::MemorySwap)
    }

    /// Looking at such a freeze is itself hard on the computer.
    pub fn heavy(self) -> bool {
        matches!(self.plain(), Cause::Memory | Cause::DiskFlood)
    }

    /// Another program of the play starts and ends during the round, under the name of `Role::Child`.
    pub fn has_child(self) -> bool {
        self.starts() || self.after_shortage() || self == Cause::ChildSwarm
    }

    /// Nobody touches the computer for more than 40 s before each freeze.
    pub fn lonely(self) -> bool {
        self.back() || matches!(self, Cause::HogAlone | Cause::Chain3Alone)
    }

    pub fn own_fault(self) -> bool {
        matches!(self.plain(), Cause::OwnWork | Cause::OwnWait | Cause::OwnTimer | Cause::ColdStart | Cause::ColdStartScan)
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Role {
    Victim,
    Culprit,
    /// The helper that is flooded, or the first program in a chain.
    MidA,
    MidB,
    /// The swarm's children, or the program whose start is planned. Not started by the runner.
    Child,
    /// Starts itself twice at every planned moment, as a program that has just been opened.
    Beside,
    /// Reads through many files, one after the other.
    Scanner,
    /// Keeps asking the victim's window small things.
    Asker,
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
            Role::Beside => "beside".into(),
            Role::Scanner => "scanner".into(),
            Role::Asker => "asker".into(),
            Role::Noise(n) => format!("noise-{n}"),
            Role::Decoy => "decoy".into(),
            Role::DecoyFriend => "decoy-friend".into(),
        }
    }
    pub fn parse(s: &str) -> Option<Role> {
        [Role::Victim, Role::Culprit, Role::MidA, Role::MidB, Role::Child, Role::Beside, Role::Scanner, Role::Asker, Role::Decoy, Role::DecoyFriend]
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
        let first = match cause.plain() {
            _ if cause.after_shortage() => eaten_ms(0)[0] + 12_000,
            Cause::Memory => 13_000,
            // The round begins with a mouse move. Then nobody must be there for long.
            _ if cause.lonely() => ALONE_MS + 11_000,
            _ => 2_500,
        };
        let mut at = first + r.range(0, 1_500);
        let mut list = Vec::new();
        for n in 0..stalls {
            // Stuttometer ignores gaps of 2 s and more, WTFIsStalling waits of more than 2 s, and
            // LagCam only hears of delays above about 200 ms: stay where all three can see.
            // Somebody who comes back has to see enough of the freeze: at least 480 ms.
            // A little more than `PLANTED_MS`: planned as 300 ms, some froze for 291 to 299 and were void.
            let (least, most) = if cause.back() { (1_100, 1_900) } else if cause == Cause::DeadFolder { (GIVES_UP_MS, GIVES_UP_MS) } else if cause.starts() { (700, 1_400) } else { (330, 1_200) };
            list.push(Planned { at_ms: at, hold_ms: r.range(least, most) });
            // Our own program looks at one stall in 10 s at most, by default. The pause keeps it at
            // its normal settings, and gives every press of "I felt it" a window of its own.
            at += if cause == Cause::DeadFolder { GIVES_UP_MS + 15_000 } else if cause.lonely() { ALONE_MS + 14_000 } else if cause.after_shortage() { eaten_ms(n + 1)[0] + 4_000 } else if cause.heavy() { REST_MS + 10_000 } else { 11_000 } + r.range(0, 1_500);
        }
        let takes_processors = matches!(cause.plain(), Cause::Hog | Cause::HighBurst | Cause::ChildSwarm | Cause::Memory);
        let decoy = match r.range(0, 5) {
            // Next to a program that takes every processor, one more busy one is not innocent.
            0 | 1 if !takes_processors => Decoy::Processor,
            2 if !matches!(cause.plain(), Cause::DiskFlood | Cause::Memory) => Decoy::Disk,
            3 | 4 => Decoy::Sleeper,
            _ => Decoy::None,
        };
        Plan { seed, cause, stalls: list, hand: (r.chance(67) || cause.after_shortage()) && !cause.lonely(), busy: r.chance(50), decoy, names }
    }

    /// When somebody comes back, from the common start: 40 to 55 % into every freeze.
    pub fn returns(&self) -> Vec<u32> {
        let at = |s: &Planned| s.at_ms + 2 * LEAD_MS + s.hold_ms * (40 + s.hold_ms % 16) / 100;
        self.stalls.iter().filter(|_| self.cause.back()).map(at).collect()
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
            Role::Beside => 10,
            // Never in the same round.
            Role::Scanner | Role::Asker => 11,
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
        if self.cause.others_start() {
            v.push(Role::Beside);
        }
        if self.cause == Cause::HungWindowAsked {
            v.push(Role::Asker);
        }
        match self.cause.plain() {
            Cause::ColdStartScan => v.push(Role::Scanner),
            Cause::OwnWork | Cause::OwnWait | Cause::OwnTimer | Cause::ColdStart | Cause::DeadFolder => {}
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
            // It only started the program that freezes.
            Role::Victim if self.cause.starts() => "innocent",
            Role::Child if self.cause == Cause::DeadFolder => "victim",
            Role::Victim if self.cause.own_fault() => "culprit",
            Role::Victim => "victim",
            Role::Culprit | Role::Child => "culprit",
            Role::MidA | Role::MidB => "middle",
            _ => "innocent",
        }
    }

    /// Who must be named, as the log shows it.
    pub fn truth(&self) -> &str {
        match self.cause {
            Cause::DeadFolder => "network",
            c if c.after_shortage() => self.exe(Role::Child),
            c if c.starts() => self.exe(Role::Child),
            c if c.own_fault() => self.exe(Role::Victim),
            _ => self.exe(Role::Culprit),
        }
    }

    /// Whose window freezes.
    pub fn frozen(&self) -> Role {
        if self.cause.starts() {
            Role::Child
        } else {
            Role::Victim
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
                // Whoever started the eater has a part in it, as with the swarm.
                let all = cast.iter().copied().filter(|r| !c.after_shortage() || *r != Role::Culprit).chain((c.has_child() && c != Cause::ChildSwarm).then_some(Role::Child));
                let guilty: Vec<Role> = all.filter(|r| p.part(*r) == "culprit").collect();
                assert_eq!(guilty.len(), usize::from(c != Cause::DeadFolder), "{c:?}");
                assert!(guilty.iter().all(|r| (*r == p.frozen()) == c.own_fault() && p.exe(*r) == p.truth()));
                assert_eq!(p.part(p.frozen()), if c.own_fault() { "culprit" } else { "victim" });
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

    /// The comparison with the rivals was fixed before the first result.
    #[test]
    fn later_causes_have_no_part_in_the_comparison() {
        assert_eq!(Cause::ALL.iter().filter(|c| c.compared()).count(), 15);
        assert!(Cause::ALL.iter().skip(16).all(|c| !c.compared()));
    }

    #[test]
    fn after_a_heavy_look_there_is_time_to_rest() {
        for c in Cause::ALL.into_iter().filter(|c| c.heavy()) {
            for seed in 0..200 {
                let p = Plan::new(seed, c, 2);
                assert!(p.stalls[1].at_ms >= p.stalls[0].at_ms + REST_MS + 8_000, "{c:?}");
                assert!(!c.after_shortage() || p.hand && p.stalls[0].at_ms > eaten_ms(0)[0] && p.stalls[1].at_ms > p.stalls[0].at_ms + eaten_ms(1)[0]);
            }
        }
    }

    #[test]
    fn whoever_comes_back_was_away_and_sees_enough() {
        for c in Cause::ALL {
            for seed in 0..200 {
                let p = Plan::new(seed, c, 2);
                let back = p.returns();
                assert_eq!(back.len(), if c.back() { 2 } else { 0 });
                let mut touched = 0;
                for (s, b) in p.stalls.iter().zip(&back) {
                    let (from, to) = (s.at_ms + 2 * LEAD_MS, s.at_ms + 2 * LEAD_MS + s.hold_ms);
                    assert!(!p.hand && from > touched + 40_000 && *b > from + 400 && b + 480 <= to, "{c:?} {seed}");
                    touched = b + TOUCH_MS;
                }
            }
        }
    }

    /// The gaps that make the round fair to everybody.
    #[test]
    fn stalls_stay_where_every_contestant_can_see_them() {
        for seed in 0..500 {
            let p = Plan::new(seed, Cause::Mutex, 3);
            assert!(p.stalls.iter().all(|s| (330..=1200).contains(&s.hold_ms)));
            assert!(p.stalls.windows(2).all(|w| w[1].at_ms - w[0].at_ms >= 11_000));
        }
    }
}
