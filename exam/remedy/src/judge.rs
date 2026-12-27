//! When does a remedy count as proven? Written before the first measurement.
//! One round = the same click three times over: before the remedy, with it, after undoing it.

/// Shorter is no freeze a person notices.
pub const FREEZE_MS: f64 = 200.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Judged {
    /// At least half of the avoidable freeze is gone, and it comes back after undoing.
    Proven,
    /// Shorter every time, but less than half is gone; or it did not come back after undoing.
    Helps,
    Nothing,
    Worse,
    /// The scene did not freeze the window, so nothing can be said.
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

/// `alone` = the same click without the culprit: no remedy can do better than that.
pub fn judge(alone: f64, before: &[f64], with: &[f64], undone: &[f64]) -> Judged {
    let (b, w, u) = (median(before) - alone, median(with) - alone, median(undone) - alone);
    let n = before.len().min(with.len()).min(undone.len());
    if n < 5 || median(before) < FREEZE_MS || b < 0.33 * median(before) {
        return Judged::NoFreeze;
    }
    // One round in six may go the other way: a rare hiccup of the machine.
    let rounds = |f: &dyn Fn(usize) -> bool| (0..n).filter(|i| f(*i)).count() + n / 6 >= n;
    let shorter = rounds(&|i| with[i] < before[i] && with[i] < undone[i]);
    let longer = rounds(&|i| with[i] > before[i] && with[i] > undone[i]);
    if shorter && w <= 0.5 * b && u >= 0.7 * b {
        Judged::Proven
    } else if shorter && w <= 0.8 * b {
        Judged::Helps
    } else if longer && w >= 1.25 * b {
        Judged::Worse
    } else {
        Judged::Nothing
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rules() {
        let b = [500.0, 520.0, 480.0, 510.0, 495.0, 505.0];
        let short = [120.0, 130.0, 110.0, 125.0, 118.0, 122.0];
        assert_eq!(judge(90.0, &b, &short, &b), Judged::Proven);
        // does not come back: something else made it better
        assert_eq!(judge(90.0, &b, &short, &[130.0; 6]), Judged::Helps);
        assert_eq!(judge(90.0, &b, &b, &b), Judged::Nothing);
        assert_eq!(judge(90.0, &b, &[380.0; 6], &b), Judged::Helps);
        assert_eq!(judge(90.0, &b, &[900.0; 6], &b), Judged::Worse);
        assert_eq!(judge(90.0, &short, &short, &short), Judged::NoFreeze);
        // the window's own work is no freeze a remedy could shorten
        assert_eq!(judge(400.0, &b, &short, &b), Judged::NoFreeze);
        assert_eq!(judge(90.0, &b[..4], &short[..4], &b[..4]), Judged::NoFreeze);
        // one odd round is forgiven, two are not
        let mut odd = short;
        odd[0] = 800.0;
        assert_eq!(judge(90.0, &b, &odd, &b), Judged::Proven);
        odd[1] = 800.0;
        assert_eq!(judge(90.0, &b, &odd, &b), Judged::Nothing);
    }
}
