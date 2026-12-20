//! Where each streamed entity stood at a pass and what else of it a viewer's stream reads: a tick pass brings up to date
//! only the viewers within reach of an entity whose footprint changed since the pass before.

use crate::id_hash::IdMap;
use crate::world_scope::WorldScope;

/// The kinds of entity a footprint can belong to; an id is unique within its kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    Player,
    Vehicle,
    Pickup,
    Object,
    Label,
    Blip,
    Marker,
    Actor,
    Effect,
    Sound,
    WorldWeapon,
}

/// One entity at one pass: `reach` is the farthest a viewer's stream reads it from (infinite: from anywhere in its
/// scope), `stamp` stands for the rest of what the streams read of it, so a different value is a change.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Footprint {
    pub(crate) scope: WorldScope,
    pub(crate) pos: [f32; 3],
    pub(crate) reach: f32,
    pub(crate) stamp: u64,
}

impl Footprint {
    // By bits: a coordinate that is not a number is no change while it stays the same.
    fn same(&self, other: &Footprint) -> bool {
        self.scope == other.scope
            && self.pos.map(f32::to_bits) == other.pos.map(f32::to_bits)
            && self.reach.to_bits() == other.reach.to_bits()
            && self.stamp == other.stamp
    }
}

/// The footprints of every entity at one pass.
#[derive(Default)]
pub(crate) struct Footprints(IdMap<u64, Footprint>);

impl Footprints {
    /// Forgets them, keeping the room.
    pub(crate) fn clear(&mut self) {
        self.0.clear();
    }

    pub(crate) fn add(&mut self, kind: Kind, id: u32, footprint: Footprint) {
        self.0.insert(key(kind, id), footprint);
    }

    /// Calls `f` with the footprints of `before` and of `self` of every entity that differs between them: one that came
    /// has no footprint before, one that went none after.
    pub(crate) fn changes(&self, before: &Footprints, mut f: impl FnMut(Option<&Footprint>, Option<&Footprint>)) {
        for (k, now) in &self.0 {
            match before.0.get(k) {
                Some(was) if was.same(now) => {}
                was => f(was, Some(now)),
            }
        }
        for (k, was) in &before.0 {
            if !self.0.contains_key(k) {
                f(Some(was), None);
            }
        }
    }
}

fn key(kind: Kind, id: u32) -> u64 {
    (kind as u64) << 32 | u64::from(id)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(x: f32, stamp: u64) -> Footprint {
        Footprint {
            scope: WorldScope::default(),
            pos: [x, 0.0, 0.0],
            reach: 10.0,
            stamp,
        }
    }

    #[test]
    fn a_change_is_a_move_a_new_stamp_an_arrival_or_a_departure() {
        let mut before = Footprints::default();
        before.add(Kind::Player, 1, at(0.0, 0));
        before.add(Kind::Player, 2, at(0.0, 0));
        before.add(Kind::Vehicle, 1, at(f32::NAN, 0));
        before.add(Kind::Label, 4, at(5.0, 0));
        let mut now = Footprints::default();
        now.add(Kind::Player, 1, at(1.0, 0));
        now.add(Kind::Player, 2, at(0.0, 7));
        now.add(Kind::Vehicle, 1, at(f32::NAN, 0));
        now.add(Kind::Pickup, 3, at(0.0, 0));
        let mut seen = Vec::new();
        now.changes(&before, |was, now| {
            seen.push((was.map(|f| f.pos[0]), now.map(|f| f.stamp)))
        });
        seen.sort_by(|a, b| format!("{a:?}").cmp(&format!("{b:?}")));
        assert_eq!(
            seen,
            [
                (None, Some(0)),
                (Some(0.0), Some(0)),
                (Some(0.0), Some(7)),
                (Some(5.0), None)
            ]
        );
    }
}
