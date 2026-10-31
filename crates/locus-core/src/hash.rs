//! A fast, deterministic hasher for maps keyed by ids Locus assigns and
//! strings from its config.
//!
//! The standard `RandomState` (`SipHash` 1-3) resists hash flooding, which
//! these maps do not need: their keys are compositor-assigned ids or
//! config strings, and client input such as an app id is only looked up,
//! never inserted. The mixing step is rustc-hash 2's: add, multiply by an
//! odd constant, and rotate on finish so hashbrown, which takes the bucket
//! from the low bits and its tag from the top seven, sees entropy in both.

use std::collections::{HashMap, HashSet};
use std::hash::{BuildHasherDefault, Hasher};

const K: u64 = 0xf135_7aea_2e62_a9c5;

#[derive(Clone, Copy, Debug, Default)]
pub struct FastHasher {
    hash: u64,
}

pub type FastBuildHasher = BuildHasherDefault<FastHasher>;
pub type FastMap<K, V> = HashMap<K, V, FastBuildHasher>;
pub type FastSet<T> = HashSet<T, FastBuildHasher>;

impl FastHasher {
    fn add(&mut self, word: u64) {
        self.hash = self.hash.wrapping_add(word).wrapping_mul(K);
    }
}

impl Hasher for FastHasher {
    fn write(&mut self, bytes: &[u8]) {
        let (words, rest) = bytes.as_chunks::<8>();
        for &word in words {
            self.add(u64::from_le_bytes(word));
        }
        if !rest.is_empty() {
            let mut word = [0; 8];
            word[..rest.len()].copy_from_slice(rest);
            self.add(u64::from_le_bytes(word));
        }
    }

    fn write_u8(&mut self, i: u8) {
        self.add(u64::from(i));
    }

    fn write_u16(&mut self, i: u16) {
        self.add(u64::from(i));
    }

    fn write_u32(&mut self, i: u32) {
        self.add(u64::from(i));
    }

    fn write_u64(&mut self, i: u64) {
        self.add(i);
    }

    fn write_usize(&mut self, i: usize) {
        self.add(i as u64);
    }

    fn finish(&self) -> u64 {
        self.hash.rotate_left(26)
    }
}

#[cfg(test)]
mod tests {
    use std::hash::{BuildHasher, Hash};
    use std::num::NonZeroU64;

    use super::*;
    use crate::WindowId;

    fn hash(value: impl Hash) -> u64 {
        FastBuildHasher::default().hash_one(value)
    }

    #[test]
    fn equal_values_hash_equal_across_hashers() {
        assert_eq!(hash("firefox"), hash(String::from("firefox")));
        assert_eq!(hash(7u64), hash(7u64));
    }

    #[test]
    fn short_strings_and_tails_differ() {
        let words = [
            "",
            "a",
            "b",
            "ab",
            "ba",
            "abcdefgh",
            "abcdefghi",
            "abcdefgi",
        ];
        let hashes: HashSet<u64> = words.iter().map(hash).collect();
        assert_eq!(hashes.len(), words.len());
    }

    #[test]
    fn integer_widths_feed_the_same_word() {
        assert_eq!(hash(5u8), hash(5u64));
        assert_eq!(hash(5u16), hash(5u64));
        assert_eq!(hash(5u32), hash(5u64));
        assert_eq!(hash(5usize), hash(5u64));
        assert_ne!(hash(5u64), hash(6u64));
    }

    #[test]
    fn sequential_ids_spread_over_buckets_and_tags() {
        let ids = (1..=1024).map(|i| WindowId::from_raw(NonZeroU64::new(i).unwrap()));
        let hashes: Vec<u64> = ids.map(hash).collect();
        let buckets: HashSet<u64> = hashes.iter().map(|h| h & 1023).collect();
        let tags: HashSet<u64> = hashes.iter().map(|h| h >> 57).collect();
        assert!(buckets.len() > 600, "{} buckets of 1024", buckets.len());
        assert!(tags.len() > 64, "{} tags of 128", tags.len());
    }

    #[test]
    fn maps_look_up_borrowed_keys() {
        let mut map: FastMap<Box<str>, u32> = FastMap::default();
        map.insert("kitty".into(), 1);
        assert_eq!(map.get("kitty"), Some(&1));
        assert_eq!(map.get("foot"), None);
    }
}
