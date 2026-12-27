//! Dates, times and durations as people say them.
use crate::lang::{count, part, text};
use crate::Lang;

pub const DAY: i64 = 86_400;

/// (year, month 1-12, day 1-31) of a day number since 1970-01-01.
pub fn date(day: i64) -> (i64, u32, u32) {
    // Counts in years that start on 1 March, so the leap day comes last.
    let z = day.saturating_add(719_468);
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (yoe + era * 400 + i64::from(m <= 2), m, (doy - (153 * mp + 2) / 5 + 1) as u32)
}

/// 0 = Monday.
pub fn weekday(day: i64) -> usize {
    (day.rem_euclid(7) as usize + 3) % 7
}

pub fn day_of(at: i64) -> i64 {
    at.div_euclid(DAY)
}

pub fn clock(at: i64) -> String {
    let s = at.rem_euclid(DAY);
    format!("{:02}:{:02}", s / 3600, s / 60 % 60)
}

pub fn weekday_name(day: i64, lang: Lang) -> &'static str {
    text(lang, &format!("weekday.{}", weekday(day) + 1))
}

/// "12 月 26 日" / "26 December", with the year when it is not this year.
pub fn day_name(day: i64, today: i64, lang: Lang) -> String {
    let (y, m, d) = date(day);
    let key = if date(today).0 == y { "day.date" } else { "day.date_with_year" };
    let (month, d, y) = (text(lang, &format!("month.{m}")), d.to_string(), y.to_string());
    let with = [("day", d.as_str()), ("month", month), ("year", y.as_str())];
    part(lang, key, &with)
}

/// "今天", "昨天", otherwise the date.
pub fn day_said(day: i64, today: i64, lang: Lang) -> String {
    match today.saturating_sub(day) {
        0 => text(lang, "day.today").into(),
        1 => text(lang, "day.yesterday").into(),
        _ => day_name(day, today, lang),
    }
}

/// How long something took: "1.2 秒", "1 分 5 秒".
pub fn took(ns: u64, lang: Lang) -> String {
    said(ns, lang, "time.under", "time.seconds")
}

/// For lists: "1.2 s" in English.
pub fn took_short(ns: u64, lang: Lang) -> String {
    said(ns, lang, "time.short.under", "time.short.seconds")
}

fn said(ns: u64, lang: Lang, under: &str, seconds: &str) -> String {
    let tenths = ns.saturating_add(50_000_000) / 100_000_000;
    let secs = ns.saturating_add(500_000_000) / 1_000_000_000;
    let (minutes, rest) = ((secs / 60 % 60).to_string(), (secs % 60).to_string());
    match tenths {
        0 => text(lang, under).into(),
        1..=99 => count(lang, seconds, tenths, &[]),
        _ if secs < 60 => count(lang, seconds, secs * 10, &[]),
        _ if secs < 3600 && secs % 60 == 0 => count(lang, "time.minutes", secs / 60 * 10, &[]),
        _ if secs < 3600 => count(lang, "time.minutes_seconds", secs / 60 * 10, &[("seconds", &rest)]),
        _ => count(lang, "time.hours_minutes", secs / 3600 * 10, &[("minutes", &minutes)]),
    }
}

/// The same time as exactly as `took` says it, so that a bar can be as long as the number next to it.
pub fn shown(ns: u64) -> u64 {
    let to = |unit: u64| ns.saturating_add(unit / 2) / unit * unit;
    match to(100_000_000) {
        t if t < 10_000_000_000 => t,
        _ => to(1_000_000_000),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn calendar() {
        assert_eq!(date(0), (1970, 1, 1));
        assert_eq!(date(-1), (1969, 12, 31));
        assert_eq!(date(11_016), (2000, 2, 29));
        assert_eq!(date(20_813), (2026, 12, 26));
        assert_eq!(weekday(0), 3); // 1 January 1970 was a Thursday
        assert_eq!(weekday_name(20_813, Lang::Zh), "周六");
        // Every day of 800 years follows the one before it.
        let mut last = date(-150_000);
        for d in -149_999..150_000 {
            let now = date(d);
            let next = (now.0 == last.0 && now.1 == last.1 && now.2 == last.2 + 1) || (now.2 == 1 && (now.1 == last.1 + 1 || (now.1 == 1 && last.1 == 12 && now.0 == last.0 + 1)));
            assert!(next, "{last:?} -> {now:?}");
            last = now;
        }
        for far in [i64::MIN, i64::MAX] {
            date(day_of(far));
            clock(far);
            weekday(day_of(far));
        }
    }

    #[test]
    fn durations() {
        let zh = |ms: u64| took(ms * 1_000_000, Lang::Zh);
        let en = |ms: u64| took(ms * 1_000_000, Lang::En);
        assert_eq!((zh(0), zh(1240), zh(9940)), ("不到 0.1 秒".into(), "1.2 秒".into(), "9.9 秒".into()));
        assert_eq!((zh(9960), zh(59_400), zh(59_600)), ("10 秒".into(), "59 秒".into(), "1 分钟".into()));
        assert_eq!((en(1000), en(2000), en(65_000)), ("1 second".into(), "2 seconds".into(), "1 min 5 s".into()));
        assert_eq!(zh(3_900_000), "1 小时 5 分");
        assert_eq!((took_short(0, Lang::En), took_short(1_000_000_000, Lang::En)), ("under 0.1 s".into(), "1 s".into()));
        assert!(!took(u64::MAX, Lang::En).is_empty());
        // The same words mean the same length, whatever hides behind the rounding.
        for ms in (0..12_000).step_by(7).chain((60_000..70_000).step_by(33)) {
            let ns = ms * 1_000_000;
            assert_eq!(took(shown(ns), Lang::Zh), took(ns, Lang::Zh), "{ms}");
            assert_eq!(took(ns, Lang::Zh) == took(ns + 60_000_000, Lang::Zh), shown(ns) == shown(ns + 60_000_000), "{ms}");
        }
        assert!(shown(u64::MAX) > 0);
    }

    #[test]
    fn days() {
        assert_eq!(day_said(20_812, 20_813, Lang::Zh), "昨天");
        assert_eq!(day_said(20_800, 20_813, Lang::En), "13 December");
        assert_eq!(day_said(20_000, 20_813, Lang::Zh), "2024 年 10 月 4 日");
        assert_eq!(clock(20_813 * DAY + 52_321), "14:32");
    }
}
