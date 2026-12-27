//! Somebody went wrong: play the same person again, then take away one thing after the other until only what is needed is left.
use crate::life::{Life, TRAITS};

/// What we look for: a broken rule or a wrong answer, without the numbers that differ every time.
pub fn symptom(line: &str) -> Option<String> {
    if let Some(b) = line.strip_prefix("BROKEN ") {
        return Some(format!("BROKEN {}", b.split(':').next().unwrap_or(b)));
    }
    line.starts_with("WRONG ").then(|| line.to_string())
}

/// `shows` plays a person and says whether the symptom came. Returns the smallest person that still shows it, or nobody.
pub fn smaller(life: &Life, symptom: &str, mut shows: impl FnMut(&Life) -> bool) -> Option<Life> {
    let mut twice = |l: &Life| shows(l) || shows(l);
    // A wrong answer belongs to one trouble of the day: that one alone, or with the one before it.
    let index = symptom.rsplit(' ').next().and_then(|n| n.parse::<usize>().ok());
    let mut best = life.clone();
    if let (true, Some(i)) = (symptom.starts_with("WRONG"), index) {
        let alone = |only: Vec<usize>, minutes| {
            let mut l = life.clone();
            (l.only, l.minutes) = (only, minutes);
            l
        };
        best = [alone(vec![i], 2), alone(vec![i.saturating_sub(1), i], 3)].into_iter().find(|l| twice(l)).or_else(|| twice(life).then(|| life.clone()))?;
    } else if !twice(&best) {
        return None;
    }
    // Traits: first many at once, then fewer and fewer.
    let mut size = TRAITS.len();
    while size > 0 {
        let special: Vec<usize> = (0..TRAITS.len()).filter(|i| best.without(*i).is_some()).collect();
        let mut progress = false;
        for part in special.chunks(size) {
            let mut l = best.clone();
            part.iter().for_each(|i| l = l.without(*i).unwrap_or(l.clone()));
            if twice(&l) {
                best = l;
                progress = true;
            }
        }
        size = if progress && size > 1 { size.min(special.len()) / 2 } else { size / 2 };
    }
    Some(best)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_what_is_needed_is_left() {
        let l = Life::drawn(1007, 12);
        let full = |l: &Life, n: &str| l.level(n) > 0;
        // Needs two traits of this person and its third trouble.
        let need: Vec<&str> = TRAITS.iter().map(|t| t.0).filter(|n| full(&l, n) && *n != "first").take(2).collect();
        let mut plays = 0;
        let small = smaller(&l, "WRONG Innocent lock 2", |x| {
            plays += 1;
            need.iter().all(|n| full(x, n)) && (x.only.is_empty() || x.only.contains(&2))
        })
        .unwrap();
        assert_eq!(small.only, [2]);
        let left: Vec<&str> = TRAITS.iter().map(|t| t.0).filter(|n| full(&small, n) && *n != "first").collect();
        assert_eq!(left, need);
        assert!(plays < 90, "{plays}");
        assert!(smaller(&l, "BROKEN crash", |_| false).is_none());
    }
    #[test]
    fn symptoms_without_their_numbers() {
        assert_eq!(symptom("BROKEN grows: handles from 90 to 130").unwrap(), "BROKEN grows");
        assert_eq!(symptom("WRONG Innocent lock 2").unwrap(), "WRONG Innocent lock 2");
        assert_eq!(symptom("== day"), None);
    }
}
