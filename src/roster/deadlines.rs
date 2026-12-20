//! Moments the server acts at without a packet: an offer's time running out, a life it counted out. A queue holds what
//! comes due, earliest first, so a tick looks at what is due instead of at every player; an entry whose reason is gone
//! by then is skipped.

use std::cell::RefCell;
use std::cmp::Reverse;
use std::collections::{BTreeSet, BinaryHeap};
use std::rc::Rc;
use std::time::Instant;

use crate::id_hash::IdMap;

/// Items due at a moment, earliest first.
pub(super) struct Deadlines<T: Ord>(BinaryHeap<Reverse<(Instant, T)>>);

impl<T: Ord> Default for Deadlines<T> {
    fn default() -> Self {
        Self(BinaryHeap::new())
    }
}

impl<T: Ord + Copy> Deadlines<T> {
    pub(super) fn push(&mut self, at: Instant, item: T) {
        self.0.push(Reverse((at, item)));
    }

    /// The earliest item due at `now`, taken off the queue.
    pub(super) fn pop_due(&mut self, now: Instant) -> Option<T> {
        let Reverse((at, item)) = *self.0.peek()?;
        (at <= now).then(|| {
            self.0.pop();
            item
        })
    }
}

/// Ids (players, vehicles) due at a moment, earliest first, each at one moment at most: setting an id's moment again
/// replaces the one before, so the queue never holds more entries than ids.
#[derive(Default)]
pub(super) struct IdDeadlines {
    queue: BTreeSet<(Instant, u32)>,
    at: IdMap<u32, Instant>,
}

impl IdDeadlines {
    /// Makes `at` the moment of `player`, in place of any set before.
    pub(super) fn set(&mut self, player: u32, at: Instant) {
        if let Some(old) = self.at.insert(player, at) {
            self.queue.remove(&(old, player));
        }
        self.queue.insert((at, player));
    }

    /// Takes the moment of `id` off the queue, if it has one.
    pub(super) fn clear(&mut self, id: u32) {
        if let Some(old) = self.at.remove(&id) {
            self.queue.remove(&(old, id));
        }
    }

    /// The earliest player due at `now`, taken off the queue.
    pub(super) fn pop_due(&mut self, now: Instant) -> Option<u32> {
        let &(at, player) = self.queue.first()?;
        (at <= now).then(|| {
            self.queue.pop_first();
            self.at.remove(&player);
            player
        })
    }
}

/// The players whose lives the server looks at by a moment: a frame that waits for its damage report, a life it counted
/// out. The roster and every `PlayerState` share it: a player puts itself on it whenever it gets such a moment
/// (`PlayerState::watch_death`), so no path that sets one can miss it.
#[derive(Clone, Default)]
pub(crate) struct DeathWatch(Rc<RefCell<Deadlines<u32>>>);

impl DeathWatch {
    pub(super) fn push(&self, at: Instant, player: u32) {
        self.0.borrow_mut().push(at, player);
    }

    /// The earliest player due at `now`, taken off the watch.
    pub(super) fn pop_due(&self, now: Instant) -> Option<u32> {
        self.0.borrow_mut().pop_due(now)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn items_come_due_earliest_first_and_not_before_their_time() {
        let t0 = Instant::now();
        let mut d = Deadlines::default();
        d.push(t0 + Duration::from_secs(2), 'b');
        d.push(t0 + Duration::from_secs(1), 'a');
        d.push(t0 + Duration::from_secs(3), 'c');
        assert_eq!(d.pop_due(t0), None);
        let at = t0 + Duration::from_secs(2);
        assert_eq!(
            (d.pop_due(at), d.pop_due(at), d.pop_due(at)),
            (Some('a'), Some('b'), None)
        );
        assert_eq!(d.pop_due(t0 + Duration::from_secs(3)), Some('c'));
    }

    #[test]
    fn a_player_is_due_at_its_last_moment_alone() {
        let t0 = Instant::now();
        let mut d = IdDeadlines::default();
        d.set(7, t0 + Duration::from_secs(5));
        d.set(7, t0 + Duration::from_secs(1));
        d.set(3, t0 + Duration::from_secs(2));
        d.set(7, t0 + Duration::from_secs(3));
        assert_eq!(d.queue.len(), 2, "one entry per player");
        d.set(9, t0 + Duration::from_secs(4));
        d.clear(9);
        d.clear(11);
        assert_eq!(d.queue.len(), 2, "a cleared id leaves the queue");
        let at = t0 + Duration::from_secs(5);
        assert_eq!((d.pop_due(at), d.pop_due(at), d.pop_due(at)), (Some(3), Some(7), None));
        assert!(d.at.is_empty());
    }
}
