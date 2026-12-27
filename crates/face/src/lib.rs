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
    /// The system disk was too full to record anything. Goes together with `complete: false`.
    pub no_room: bool,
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
