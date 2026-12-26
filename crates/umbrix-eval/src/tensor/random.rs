//! Random numbers that repeat when the seed does, on every machine.

/// xoshiro256++ 1.0, by David Blackman and Sebastiano Vigna (public domain). It is not for
/// secrets: those come from `crypto`.
pub struct Random {
    state: [u64; 4],
    /// Normal numbers are made by pairs.
    spare: Option<f64>,
}

impl Random {
    pub fn new(seed: u64) -> Self {
        // SplitMix64 turns any seed, even 0, into a good state.
        let mut x = seed;
        let state = std::array::from_fn(|_| {
            x = x.wrapping_add(0x9e37_79b9_7f4a_7c15);
            let mut z = x;
            z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
            z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
            z ^ (z >> 31)
        });
        Self { state, spare: None }
    }

    /// A seed that nobody chose.
    pub fn any_seed() -> u64 {
        use std::hash::{BuildHasher, Hasher};
        std::collections::hash_map::RandomState::new()
            .build_hasher()
            .finish()
    }

    pub fn next(&mut self) -> u64 {
        let s = &mut self.state;
        let out = s[0].wrapping_add(s[3]).rotate_left(23).wrapping_add(s[0]);
        let t = s[1] << 17;
        s[2] ^= s[0];
        s[3] ^= s[1];
        s[1] ^= s[2];
        s[0] ^= s[3];
        s[2] ^= t;
        s[3] = s[3].rotate_left(45);
        out
    }

    /// From 0 to before 1.
    pub fn uniform(&mut self) -> f64 {
        (self.next() >> 11) as f64 / (1u64 << 53) as f64
    }

    /// Mean 0 and deviation 1, by the polar method of Marsaglia.
    pub fn normal(&mut self) -> f64 {
        if let Some(v) = self.spare.take() {
            return v;
        }
        loop {
            let (x, y) = (self.uniform() * 2.0 - 1.0, self.uniform() * 2.0 - 1.0);
            let s = x * x + y * y;
            if s > 0.0 && s < 1.0 {
                let k = (-2.0 * s.ln() / s).sqrt();
                self.spare = Some(y * k);
                return x * k;
            }
        }
    }

    /// From 0 to before `limit`, all of them equally likely.
    pub fn below(&mut self, limit: u64) -> u64 {
        let first = limit.wrapping_neg() % limit;
        loop {
            let wide = self.next() as u128 * limit as u128;
            if wide as u64 >= first {
                return (wide >> 64) as u64;
            }
        }
    }

    pub fn shuffle<T>(&mut self, items: &mut [T]) {
        for i in (1..items.len()).rev() {
            items.swap(i, self.below(i as u64 + 1) as usize);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_repeat_and_are_well_spread() {
        let list = |seed| (0..5).map({
            let mut r = Random::new(seed);
            move |_| r.next()
        }).collect::<Vec<_>>();
        assert_eq!(list(7), list(7));
        assert_ne!(list(7), list(8));
        let mut r = Random::new(1);
        let n = 200_000;
        let uniform: f64 = (0..n).map(|_| r.uniform()).sum::<f64>() / n as f64;
        assert!((uniform - 0.5).abs() < 0.005);
        let normal: Vec<f64> = (0..n).map(|_| r.normal()).collect();
        let mean = normal.iter().sum::<f64>() / n as f64;
        let variance = normal.iter().map(|x| x * x).sum::<f64>() / n as f64;
        assert!(mean.abs() < 0.01 && (variance - 1.0).abs() < 0.02);
        let mut times = [0; 6];
        (0..60_000).for_each(|_| times[r.below(6) as usize] += 1);
        assert!(times.iter().all(|t| (9_500..10_500).contains(t)), "{times:?}");
        let mut items: Vec<u32> = (0..100).collect();
        r.shuffle(&mut items);
        assert_ne!(items, (0..100).collect::<Vec<_>>());
        items.sort();
        assert_eq!(items, (0..100).collect::<Vec<_>>());
    }
}
