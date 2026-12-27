//! The Linux recorder and proving ground. See docs/COST.md for what it costs.
pub mod build;
pub mod cost;
pub mod explain;
pub mod json;
pub mod raw;
pub mod rec;
pub mod sys;
pub mod text;
pub mod watch;

use lagcam_core::model::{Ns, Trace};

/// A recording as saved by us (binary) or by `cat trace` (text). Also returns the moment from which
/// the recording is whole on every processor.
pub fn load(b: &[u8]) -> (Trace, Ns, u64) {
    load_with(b, |_| {})
}

pub fn load_with(b: &[u8], names: impl FnOnce(&mut build::Names)) -> (Trace, Ns, u64) {
    if let Some(s) = rec::Shot::load(b) {
        let mut d = s.decode();
        names(&mut d.names);
        return (build::build(d.raw, d.names, d.lost), d.complete_from, 0);
    }
    let mut r = text::read(b);
    names(&mut r.names);
    (build::build(r.raw, r.names, r.lost), r.complete_from, r.bad)
}
