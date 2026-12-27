//! Random numbers that are the same for the same seed. Every purpose has a stream of its own, so that one decision
//! more in one place does not change everything else.
pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64, purpose: &str) -> Rng {
        let mix = purpose.bytes().fold(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ 0x5DEE_CE66, |h, b| (h ^ u64::from(b)).wrapping_mul(0x100_0000_01B3));
        let mut r = Rng(mix | 1);
        for _ in 0..4 {
            r.next();
        }
        r
    }
    pub fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }
    /// From `a` to `b`, both possible.
    pub fn range(&mut self, a: u64, b: u64) -> u64 {
        a + (self.next() >> 11) % (b.max(a) - a + 1)
    }
    pub fn chance(&mut self, percent: u64) -> bool {
        self.range(1, 100) <= percent
    }
    pub fn pick<'a, T>(&mut self, all: &'a [T]) -> &'a T {
        &all[self.range(0, all.len() as u64 - 1) as usize]
    }
    /// Small values often, large ones rarely: human pauses, lengths of freezes.
    pub fn skewed(&mut self, a: u64, b: u64) -> u64 {
        let f = (self.next() >> 11) as f64 / (1u64 << 53) as f64;
        (a as f64 * (b as f64 / a.max(1) as f64).powf(f)).round() as u64
    }
    pub fn shuffle<T>(&mut self, v: &mut [T]) {
        for i in (1..v.len()).rev() {
            v.swap(i, self.range(0, i as u64) as usize);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn same_seed_same_numbers_and_all_of_the_range() {
        let take = |s, p| {
            let mut r = Rng::new(s, p);
            (0..50).map(|_| r.range(0, 9)).collect::<Vec<_>>()
        };
        assert_eq!(take(7, "a"), take(7, "a"));
        assert_ne!(take(7, "a"), take(8, "a"));
        assert_ne!(take(7, "a"), take(7, "b"));
        assert!((0..10).all(|n| take(7, "a").contains(&n)));
        let mut r = Rng::new(1, "s");
        let v: Vec<u64> = (0..2000).map(|_| r.skewed(250, 6000)).collect();
        assert!(v.iter().all(|x| (250..=6000).contains(x)));
        let mid = v.iter().filter(|x| **x < 1225).count();
        assert!((800..1200).contains(&mid), "{mid}"); // half of them below the geometric middle
    }
}
