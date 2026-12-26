//! A small seeded random generator (splitmix64) and invented program names.

pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Rng {
        Rng(seed ^ 0x9E37_79B9_7F4A_7C15)
    }
    pub fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
    /// `lo` up to and including `hi`.
    pub fn range(&mut self, lo: u32, hi: u32) -> u32 {
        lo + (self.next() % (u64::from(hi - lo) + 1)) as u32
    }
    pub fn chance(&mut self, percent: u32) -> bool {
        self.range(1, 100) <= percent
    }
    pub fn shuffle<T>(&mut self, v: &mut [T]) {
        for i in (1..v.len()).rev() {
            v.swap(i, self.range(0, i as u32) as usize);
        }
    }
    /// Eight letters that mean nothing: the name must not give the role away, and must not turn up
    /// in a report by accident.
    pub fn name(&mut self) -> String {
        const C: &[u8] = b"bdfgklmnprtvz";
        const V: &[u8] = b"aeiou";
        let mut s = String::new();
        for i in 0..8 {
            let set = if i % 2 == 0 { C } else { V };
            s.push(set[self.range(0, set.len() as u32 - 1) as usize] as char);
        }
        s
    }
    pub fn names(&mut self, n: usize) -> Vec<String> {
        let mut v: Vec<String> = Vec::new();
        while v.len() < n {
            let name = self.name();
            if !v.contains(&name) {
                v.push(name);
            }
        }
        v
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn same_seed_same_names_other_seed_other_names() {
        let a = Rng::new(7).names(12);
        assert_eq!(a, Rng::new(7).names(12));
        assert_ne!(a, Rng::new(8).names(12));
        assert!(a.iter().all(|n| n.len() == 8 && n.bytes().all(|b| b.is_ascii_lowercase())));
    }

    #[test]
    fn range_includes_both_ends() {
        let mut r = Rng::new(1);
        let seen: std::collections::BTreeSet<u32> = (0..500).map(|_| r.range(3, 6)).collect();
        assert_eq!(seen.into_iter().collect::<Vec<_>>(), [3, 4, 5, 6]);
    }
}
