//! Everything the user sees: words, advice, the page and the small note.
//! Pure functions from a `Verdict` to text, except `note`, which is the one Windows window.
pub mod advice;
mod lang;
#[cfg(test)]
mod lang_file;
pub mod names;
#[cfg(windows)]
pub mod note;
pub mod page;
mod store;
pub mod when;
pub mod words;

pub use lang::Lang;

use lagcam_core::model::Verdict;

/// The product name lives here and nowhere else.
pub const PRODUCT: &str = "Hitchhound";

/// One freeze, as kept in the history.
#[derive(Clone, Debug, PartialEq)]
pub struct Hiccup {
    /// Seconds since 1970 on the user's own wall clock (local time, not UTC).
    pub at: i64,
    /// File name of the frozen program ("WeChat.exe"); empty when the whole computer stopped.
    pub victim: String,
    pub verdict: Verdict,
    /// The recording covers the whole freeze and nothing was lost.
    pub complete: bool,
    /// Why there is no recording at all. Anything but `Recorded` goes together with `complete: false`.
    pub unrecorded: Unrecorded,
}

/// We saw a freeze, but there is no recording of it. That is said, with the reason: it must not look as if nothing had happened.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Unrecorded {
    #[default]
    Recorded,
    /// The system disk was too full.
    NoRoom,
    /// Memory was nearly gone; looking would have made it worse.
    Memory,
    /// The disk was at its limit; looking would have made it worse.
    Disk,
    /// We looked often within the last hour.
    Often,
    /// The computer had just woken up from sleep.
    WokeUp,
    /// Our look came so late that the recording no longer had it.
    TooLate,
}

/// How these reasons begin in the program's log.
pub const NO_ROOM: &str = "the system disk is full";
pub const NO_MEMORY: &str = "seen, not looked into: memory is nearly gone";
pub const SLOW_DISK: &str = "seen, not looked into: the disk is at its limit";
pub const TOO_OFTEN: &str = "seen, not looked into: we looked often in the past hour";
pub const WOKE_UP: &str = "seen, not looked into: the computer had just woken up";
pub const TOO_LATE: &str = "looked too late: the recording no longer had it";

impl Unrecorded {
    /// From the reason in the program's log.
    pub fn from_log(why: &str) -> Unrecorded {
        let all = [(NO_ROOM, Self::NoRoom), (NO_MEMORY, Self::Memory), (SLOW_DISK, Self::Disk), (TOO_OFTEN, Self::Often), (WOKE_UP, Self::WokeUp), (TOO_LATE, Self::TooLate)];
        all.into_iter().find(|w| why.starts_with(w.0)).map_or(Self::Recorded, |w| w.1)
    }

    /// The last part of the names of its texts.
    pub(crate) fn key(self) -> Option<&'static str> {
        match self {
            Self::Recorded => None,
            Self::NoRoom => Some("no_room"),
            Self::Memory => Some("spared_memory"),
            Self::Disk => Some("spared_disk"),
            Self::Often => Some("spared_often"),
            Self::WokeUp => Some("spared_woke"),
            Self::TooLate => Some("too_late"),
        }
    }

    /// It was felt and could have been recorded, but nothing is known about it except how long it took.
    pub fn spared(self) -> bool {
        !matches!(self, Self::Recorded | Self::NoRoom)
    }
}

pub struct Report<'a> {
    /// In any order.
    pub history: &'a [Hiccup],
    /// Local time, same clock as `Hiccup::at`.
    pub now: i64,
    pub lang: Lang,
}

/// What the page should say about the recording itself.
#[derive(Clone, Copy, Debug, Default)]
pub struct Watch {
    /// When we were installed (local time, same clock as `Hiccup::at`).
    pub since: Option<i64>,
    pub state: State,
    /// Made-up data for pictures: the page says so in plain sight.
    pub example: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum State {
    #[default]
    Watching,
    Paused,
    /// Recording could not start or was stopped by something else.
    Broken,
}

/// Something this program can do for the user with one click. All of them can be undone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Act {
    /// Open this `ms-settings:` address.
    OpenSettings(&'static str),
    /// Not built yet: give the culprit low priority and Windows' efficiency mode until it is restarted.
    GoGentle,
    /// Not built yet: let the Windows virus scan use less of the processor (default 50 %).
    GentleScan,
}

/// What the small window shows.
#[derive(Clone, Debug, PartialEq)]
pub struct Note {
    pub title: String,
    pub body: String,
    /// Button text and what it does. `None` in the second place means "open the page at its advice".
    pub action: Option<(String, Option<Act>)>,
    /// Empty: no such button.
    pub mute: String,
    /// Spoken name of the close button, which only shows a cross.
    pub close: String,
    /// The user has just done something to see this (installed us, chose it in the menu), so it may also come up
    /// in the first hour of a new Windows, when programs should not speak unasked.
    pub asked: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Choice {
    TimedOut,
    Closed,
    OpenPage,
    /// Open the page at `#advice`.
    OpenAdvice,
    Act(Act),
    Mute,
    /// A full-screen program, a presentation or the lock screen was in the way, or no window could be made.
    NotShown,
}

/// The note for a hiccup that has just ended. `can_do`: the acts the caller has built
/// (the address inside `OpenSettings` does not matter here).
pub fn note_for(h: &Hiccup, lang: Lang, can_do: &[Act]) -> Note {
    let tips = advice::advice(h, lang);
    let able = |a: &Act| can_do.iter().any(|c| std::mem::discriminant(c) == std::mem::discriminant(a));
    // Only the best tip gets a button; otherwise the page explains.
    let done = tips.first().and_then(|t| t.act).filter(able).map(|a| (advice::act_label(&a, lang).to_string(), Some(a)));
    let read = || (lang::text(lang, "note.advice").to_string(), None);
    Note {
        title: words::headline_now(h, lang),
        body: words::explain(h, lang),
        action: done.or_else(|| (!tips.is_empty()).then(read)),
        mute: words::mute_label(h, lang).to_string(),
        close: lang::text(lang, "note.close").to_string(),
        asked: false,
    }
}

/// The first thing a new user sees, once, right after installing. `OpenAdvice` leads to an example on the page.
pub fn hello(lang: Lang, notes_per_day: usize) -> Note {
    Note {
        title: lang::text(lang, "hello.title").into(),
        body: lang::count(lang, "hello.text", notes_per_day as u64 * 10, &[]),
        action: Some((lang::text(lang, "hello.example").into(), None)),
        mute: String::new(),
        close: lang::text(lang, "note.close").into(),
        asked: true,
    }
}
