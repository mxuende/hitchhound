//! Everything the user sees: words, advice, the page and the small note.
//! Pure functions from a `Verdict` to text, except `note`, which is the one Windows window.
pub mod advice;
pub mod names;
#[cfg(windows)]
pub mod note;
pub mod page;
mod store;
pub mod when;
pub mod words;

use lagcam_core::model::Verdict;

/// The product name lives here and nowhere else.
pub const PRODUCT: &str = "LagCam";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lang {
    Zh,
    En,
}

impl Lang {
    /// From `GetUserDefaultUILanguage()`: Chinese systems get Chinese, everybody else English.
    pub fn from_windows(langid: u16) -> Lang {
        if langid & 0x3ff == 0x04 {
            Lang::Zh
        } else {
            Lang::En
        }
    }

    pub(crate) fn pick<T>(self, zh: T, en: T) -> T {
        match self {
            Lang::Zh => zh,
            Lang::En => en,
        }
    }
}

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
}

pub struct Report<'a> {
    /// In any order.
    pub history: &'a [Hiccup],
    /// Local time, same clock as `Hiccup::at`.
    pub now: i64,
    pub lang: Lang,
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
    pub mute: String,
    /// Spoken name of the close button, which only shows a cross.
    pub close: String,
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
    let read = || (lang.pick("怎么办", "What can I do?").to_string(), None);
    Note {
        title: words::headline_now(h, lang),
        body: words::explain(h, lang),
        action: done.or_else(|| (!tips.is_empty()).then(read)),
        mute: words::mute_label(h, lang).to_string(),
        close: lang.pick("关闭", "Close").to_string(),
    }
}
