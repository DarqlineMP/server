//! Hash tables keyed by ids the server assigns (players, vehicles). No client picks these keys, so the tables need no
//! keyed hash against collision flooding, and the hot path skips SipHash. Tables keyed by what comes from the network
//! (`SocketAddr`) keep the std keyed hash.

use std::collections::{HashMap, HashSet};
use std::hash::{BuildHasherDefault, Hasher};

pub(crate) type IdMap<K, V> = HashMap<K, V, BuildHasherDefault<IdHasher>>;
pub(crate) type IdSet<K> = HashSet<K, BuildHasherDefault<IdHasher>>;

// The multiplier and the final rotation of rustc's FxHasher (rustc-hash 2).
const SEED: u64 = 0xf135_7aea_2e62_a9c5;

/// Multiply-add over the key's words.
#[derive(Default, Clone, Copy)]
pub(crate) struct IdHasher(u64);

impl IdHasher {
    fn add(&mut self, word: u64) {
        self.0 = self.0.wrapping_add(word).wrapping_mul(SEED);
    }
}

impl Hasher for IdHasher {
    fn write(&mut self, bytes: &[u8]) {
        for chunk in bytes.chunks(8) {
            let mut word = [0; 8];
            word[..chunk.len()].copy_from_slice(chunk);
            self.add(u64::from_le_bytes(word));
        }
    }

    fn write_u8(&mut self, n: u8) {
        self.add(n.into());
    }

    fn write_u16(&mut self, n: u16) {
        self.add(n.into());
    }

    fn write_u32(&mut self, n: u32) {
        self.add(n.into());
    }

    fn write_u64(&mut self, n: u64) {
        self.add(n);
    }

    fn write_usize(&mut self, n: usize) {
        self.add(n as u64);
    }

    // The table takes the bucket from the low bits and the tag from the top ones, while a product mixes its high bits
    // best: the rotation brings them to both ends.
    fn finish(&self) -> u64 {
        self.0.rotate_left(26)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::hash::BuildHasher;

    fn hash(id: u32) -> u64 {
        BuildHasherDefault::<IdHasher>::default().hash_one(id)
    }

    #[test]
    fn sequential_ids_spread_over_buckets_and_tags() {
        let hashes: Vec<u64> = (1..=1024).map(hash).collect();
        let buckets: IdSet<u64> = hashes.iter().map(|h| h & 1023).collect();
        let tags: IdSet<u64> = hashes.iter().map(|h| h >> 57).collect();
        assert!(buckets.len() > 600, "{} buckets", buckets.len());
        assert!(tags.len() > 64, "{} tags", tags.len());
    }

    #[test]
    fn a_map_finds_what_it_holds() {
        let mut map: IdMap<u32, u32> = IdMap::default();
        for id in 0..10_000 {
            map.insert(id, id * 2);
        }
        assert!((0..10_000).all(|id| map.get(&id) == Some(&(id * 2))));
        assert_eq!(map.get(&10_000), None);
    }
}
