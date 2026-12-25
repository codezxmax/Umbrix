//! Hash of the keys of maps. Much faster than the one of the standard library for short
//! texts, and each run of a program uses other secret numbers: whoever sends data to a
//! server cannot prepare keys that all fall in the same place and make it slow.

use std::hash::{BuildHasher, RandomState};
use std::sync::OnceLock;

struct Secrets {
    a: u64,
    b: u64,
}

fn secrets() -> &'static Secrets {
    static SECRETS: OnceLock<Secrets> = OnceLock::new();
    SECRETS.get_or_init(|| {
        // Its seeds come from the operating system.
        let random = RandomState::new();
        // Odd, so that multiplying by them loses nothing.
        Secrets {
            a: random.hash_one(1u8) | 1,
            b: random.hash_one(2u8) | 1,
        }
    })
}

/// Every bit of the result depends on every bit of both numbers.
#[inline(always)]
fn mix(a: u64, b: u64) -> u64 {
    let wide = u128::from(a) * u128::from(b);
    (wide as u64) ^ ((wide >> 64) as u64)
}

#[inline(always)]
fn read(bytes: &[u8], at: usize) -> u64 {
    let mut out = [0u8; 8];
    out.copy_from_slice(&bytes[at..at + 8]);
    u64::from_le_bytes(out)
}

pub fn hash(text: &str) -> u64 {
    let bytes = text.as_bytes();
    let len = bytes.len();
    let Secrets { a, b } = secrets();
    let mut state = *a;
    let (first, last) = match len {
        0..=7 => {
            let rest = bytes.iter().fold(0, |all, byte| (all << 8) | u64::from(*byte));
            (0, rest)
        }
        8..=16 => (read(bytes, 0), read(bytes, len - 8)),
        _ => {
            let mut at = 0;
            while at + 16 < len {
                state = mix(read(bytes, at) ^ b, read(bytes, at + 8) ^ state);
                at += 16;
            }
            (read(bytes, len - 16), read(bytes, len - 8))
        }
    };
    let inside = mix(first ^ b, last ^ state);
    mix(inside ^ a, len as u64 ^ b)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn different_texts_have_different_hashes() {
        let mut texts: Vec<String> = (0..50_000).map(|i| format!("k{i}")).collect();
        texts.extend((0..300).map(|n| "a".repeat(n)));
        texts.extend((0..300).map(|n| format!("{}b", "a".repeat(n))));
        texts.extend((0..64).map(|n| format!("{}\0", "x".repeat(n))));
        let all: HashSet<u64> = texts.iter().map(|t| hash(t)).collect();
        assert_eq!(all.len(), texts.iter().collect::<HashSet<_>>().len());
        // The low bits choose the place in the table.
        let low: HashSet<u64> = texts.iter().take(4096).map(|t| hash(t) & 0xffff).collect();
        assert!(low.len() > 3800, "{}", low.len());
    }
}
