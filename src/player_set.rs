//! A set of player ids as a bitset. Ids are dense below `MAX_PLAYERS`, and every reconcile and relay tests membership per
//! connection, so a set operation over the whole roster is a few word operations instead of a hash lookup per player.

use crate::roster::MAX_PLAYERS;

const WORDS: usize = MAX_PLAYERS.div_ceil(u64::BITS as usize);

#[derive(Clone, Copy, Default)]
pub(crate) struct PlayerSet([u64; WORDS]);

impl PlayerSet {
    /// An id no player can hold (a gamemode's or a sentinel) is simply not in the set.
    pub(crate) fn contains(&self, id: u32) -> bool {
        let (word, bit) = position(id);
        self.0.get(word).is_some_and(|w| w & bit != 0)
    }

    /// An id no player can hold stays out: a gamemode's gone handle gets here as `NO_PLAYER`.
    pub(crate) fn insert(&mut self, id: u32) {
        let (word, bit) = position(id);
        if let Some(w) = self.0.get_mut(word) {
            *w |= bit;
        }
    }

    pub(crate) fn remove(&mut self, id: u32) {
        let (word, bit) = position(id);
        if let Some(w) = self.0.get_mut(word) {
            *w &= !bit;
        }
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.0.iter().all(|&w| w == 0)
    }

    pub(crate) fn len(&self) -> usize {
        self.0.iter().map(|w| w.count_ones() as usize).sum()
    }

    /// The ids in `self` that are not in `other`.
    pub(crate) fn without(&self, other: &PlayerSet) -> PlayerSet {
        let mut left = *self;
        for (word, other) in left.0.iter_mut().zip(other.0) {
            *word &= !other;
        }
        left
    }

    /// The ids in both `self` and `other`.
    pub(crate) fn intersection(&self, other: &PlayerSet) -> PlayerSet {
        let mut both = *self;
        for (word, other) in both.0.iter_mut().zip(other.0) {
            *word &= other;
        }
        both
    }

    /// Adds the ids of `other`.
    pub(crate) fn extend(&mut self, other: &PlayerSet) {
        for (word, other) in self.0.iter_mut().zip(other.0) {
            *word |= other;
        }
    }

    /// The ids, ascending. Takes a copy, so the set it came from can change while this runs.
    pub(crate) fn iter(self) -> impl Iterator<Item = u32> {
        (0..WORDS).flat_map(move |i| {
            let mut word = self.0[i];
            std::iter::from_fn(move || {
                (word != 0).then(|| {
                    let bit = word.trailing_zeros();
                    word &= word - 1;
                    i as u32 * u64::BITS + bit
                })
            })
        })
    }
}

fn position(id: u32) -> (usize, u64) {
    ((id / u64::BITS) as usize, 1 << (id % u64::BITS))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn set(ids: &[u32]) -> PlayerSet {
        let mut s = PlayerSet::default();
        for &id in ids {
            s.insert(id);
        }
        s
    }

    #[test]
    fn holds_ids_at_the_word_edges_and_the_last_player() {
        let last = MAX_PLAYERS as u32 - 1;
        let mut s = set(&[0, 63, 64, last]);
        assert_eq!(s.iter().collect::<Vec<_>>(), vec![0, 63, 64, last]);
        assert!(s.contains(63) && s.contains(last));
        assert!(!s.contains(1));
        s.remove(63);
        s.remove(1);
        assert_eq!(s.iter().collect::<Vec<_>>(), vec![0, 64, last]);
        assert_eq!(s.len(), 3);
        assert!(!s.is_empty() && PlayerSet::default().is_empty());
    }

    #[test]
    fn an_id_no_player_can_hold_is_not_contained() {
        let mut s = set(&[0]);
        assert!(!s.contains(MAX_PLAYERS as u32));
        s.insert(u32::MAX);
        s.remove(u32::MAX);
        assert!(!s.contains(u32::MAX));
        assert!(!s.contains(u32::MAX));
    }

    #[test]
    fn without_leaves_only_what_the_other_lacks() {
        let left = set(&[1, 70, 900]).without(&set(&[70, 71]));
        assert_eq!(left.iter().collect::<Vec<_>>(), vec![1, 900]);
    }

    #[test]
    fn iter_runs_on_a_copy_while_the_set_changes() {
        let mut s = set(&[3, 4]);
        for id in s.iter() {
            s.remove(id);
        }
        assert_eq!(s.iter().count(), 0);
    }
}
