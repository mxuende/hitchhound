//! The small window at the bottom right (placeholder: shows nothing yet).
use crate::{Choice, Lang, Note};

pub fn show(_: &Note, _: Lang) -> Choice {
    Choice::NotShown
}

/// Closes a note that is on the screen. Any thread may call it.
pub fn close() {}
