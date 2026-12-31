//! The game's interior entrances (ADR 0141): the markers at the doors of shops, clubs and houses, where each leads, which
//! of them are open and by which one each player came in. `roster::entrances` moves the players.

use std::sync::LazyLock;

use crate::id_hash::IdMap;
use crate::protocol::WORLD_MARKER_ARROW;
use crate::world_elements::WorldMarkerSpec;
use crate::world_scope::WorldScope;

// One entrance a line: `<outside door>|<inside door>|<name>`, the name empty for a place the game does not name. A door
// is `<x> <y> <z> <half width> <half depth> <turn, radians> <interior> <landing x> <y> <z> <heading, degrees>`, the
// landing being where one comes out through it. Generated from the game's data files: not edited by hand.
const ENTRANCES_DATA: &str = include_str!("entrances.txt");

/// The least half size of a door along each side. Some of the game's are a step deep, which a player runs through between
/// two of its frames.
const MIN_HALF: f32 = 0.9;
/// How far above or below a door's middle a player may be, as in the game.
const HALF_HEIGHT: f32 = 1.0;
/// How far its marker is seen, and how it looks, as in the game.
const MARKER_DISTANCE: f32 = 40.0;
const MARKER_SIZE: f32 = 2.0;
const MARKER_COLOR: u32 = 0xFFFF00;
const MARKER_RAISED: f32 = 1.0;

/// One side of an entrance.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Door {
    /// The middle of the box a player walks into.
    pub center: [f32; 3],
    half: [f32; 2],
    turn: f32,
    /// The interior it is in, 0 outdoors.
    pub interior: i32,
    /// Where a player stands that came out through it, and the way it faces, degrees.
    pub landing: [f32; 3],
    pub heading: f32,
}

impl Door {
    fn holds(&self, pos: [f32; 3]) -> bool {
        let (x, y) = (pos[0] - self.center[0], pos[1] - self.center[1]);
        let (sin, cos) = self.turn.sin_cos();
        let (along, across) = (x * cos + y * sin, y * cos - x * sin);
        along.abs() <= self.half[0].max(MIN_HALF)
            && across.abs() <= self.half[1].max(MIN_HALF)
            && (pos[2] - self.center[2]).abs() < HALF_HEIGHT
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Entrance {
    pub outside: Door,
    pub inside: Door,
    pub name: &'static str,
}

/// A marker players walk into: the outside of one entrance, or the inside of every entrance that leads there.
struct Marker {
    door: Door,
    leaving: bool,
    entrances: Vec<u16>,
}

/// The entrances in the order of their ids, from 0.
static ENTRANCES: LazyLock<Vec<Entrance>> = LazyLock::new(|| {
    ENTRANCES_DATA
        .lines()
        .map(|line| {
            let mut parts = line.split('|');
            let mut part = || parts.next().expect("entrances.txt: `<outside>|<inside>|<name>`");
            Entrance {
                outside: parse_door(part()),
                inside: parse_door(part()),
                name: part(),
            }
        })
        .collect()
});

static MARKERS: LazyLock<Vec<Marker>> = LazyLock::new(|| {
    let mut markers: Vec<Marker> = Vec::new();
    for (id, entrance) in (0u16..).zip(ENTRANCES.iter()) {
        markers.push(Marker {
            door: entrance.outside,
            leaving: false,
            entrances: vec![id],
        });
        match markers.iter_mut().find(|m| m.leaving && m.door == entrance.inside) {
            Some(marker) => marker.entrances.push(id),
            None => markers.push(Marker {
                door: entrance.inside,
                leaving: true,
                entrances: vec![id],
            }),
        }
    }
    markers
});

fn parse_door(text: &str) -> Door {
    let v: Vec<f32> = text
        .split(' ')
        .map(|n| n.parse().expect("entrances.txt: a number"))
        .collect();
    let v: [f32; 11] = v.try_into().expect("entrances.txt: 11 numbers a door");
    Door {
        center: [v[0], v[1], v[2]],
        half: [v[3], v[4]],
        turn: v[5],
        interior: v[6] as i32,
        landing: [v[7], v[8], v[9]],
        heading: v[10],
    }
}

pub(crate) fn all() -> &'static [Entrance] {
    &ENTRANCES
}

/// The way through an entrance: in, or out again.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Passage {
    pub entrance: u16,
    pub leaving: bool,
}

impl Passage {
    /// The door it comes out through.
    pub(crate) fn to(self) -> &'static Door {
        let entrance = &ENTRANCES[usize::from(self.entrance)];
        if self.leaving {
            &entrance.outside
        } else {
            &entrance.inside
        }
    }
}

/// Which entrances are open and who came in by which.
#[derive(Default)]
pub(crate) struct Entrances {
    // By entrance id; empty until one is opened.
    open: Vec<bool>,
    // The id of the first marker on the wire, the rest follow it.
    first_marker: Option<u32>,
    // The entrances each player went through on its way in, the last one last. Outdoors only those of a place that is
    // outdoors itself, such as a roof.
    came_by: IdMap<u32, Vec<u16>>,
}

impl Entrances {
    pub(crate) fn is_open(&self, entrance: u16) -> bool {
        self.open.get(usize::from(entrance)).copied().unwrap_or(false)
    }

    /// Opens or shuts one entrance (an id of the table). `take_ids` gives out that many ids of world markers in a row.
    pub(crate) fn set_open(&mut self, entrance: u16, open: bool, take_ids: impl FnOnce(u32) -> u32) {
        self.open.resize(ENTRANCES.len(), false);
        self.open[usize::from(entrance)] = open;
        if self.first_marker.is_none() {
            self.first_marker = Some(take_ids(MARKERS.len() as u32));
        }
    }

    // Whoever came in gets out by the same entrance, shut meanwhile or not. One the gamemode put inside gets out by the
    // first open entrance that leads there.
    fn passage(&self, player: u32, marker: &Marker) -> Option<Passage> {
        let came_by = self.came_by.get(&player).map_or(&[][..], Vec::as_slice);
        let back = came_by
            .iter()
            .rev()
            .find(|id| marker.leaving && marker.entrances.contains(id));
        let entrance = *back.or_else(|| marker.entrances.iter().find(|&&id| self.is_open(id)))?;
        Some(Passage {
            entrance,
            leaving: marker.leaving,
        })
    }

    // The markers of one player in its interior, with their place in the table.
    fn markers_of(&self, player: u32, interior: i32) -> impl Iterator<Item = (u32, &'static Marker, Passage)> {
        // Nobody passes any before the first is opened.
        let markers: &'static [Marker] = if self.open.is_empty() { &[] } else { &MARKERS };
        (0u32..)
            .zip(markers)
            .filter(move |(_, m)| m.door.interior == interior)
            .filter_map(move |(i, m)| Some((i, m, self.passage(player, m)?)))
    }

    /// The markers a player at `pos` in `interior` stands in, by their place in the table, shown to it or not.
    pub(crate) fn standing_at(pos: [f32; 3], interior: i32) -> impl Iterator<Item = u32> {
        (0u32..)
            .zip(MARKERS.iter())
            .filter(move |(_, m)| m.door.interior == interior && m.door.holds(pos))
            .map(|(i, _)| i)
    }

    /// The markers a player at `pos` stands in, by their place in the table, and where each leads it. Some overlap.
    pub(crate) fn passages_at(
        &self,
        player: u32,
        pos: [f32; 3],
        interior: i32,
    ) -> impl Iterator<Item = (u32, Passage)> {
        self.markers_of(player, interior)
            .filter(move |(_, m, _)| m.door.holds(pos))
            .map(|(i, _, passage)| (i, passage))
    }

    /// The markers a player at `pos` in `scope` sees, as world markers with their ids. None in an instance, which no
    /// door leads out of.
    pub(crate) fn markers_near(
        &self,
        player: u32,
        pos: [f32; 3],
        scope: WorldScope,
    ) -> impl Iterator<Item = (u32, WorldMarkerSpec)> {
        let first = self.first_marker.unwrap_or_default();
        self.markers_of(player, scope.interior)
            .filter(move |(_, m, _)| {
                let away: f32 = (0..3).map(|i| (m.door.center[i] - pos[i]).powi(2)).sum();
                scope.instance == 0 && away < MARKER_DISTANCE * MARKER_DISTANCE
            })
            .map(move |(i, m, _)| {
                let [x, y, z] = m.door.center;
                let at = [x, y, z + MARKER_RAISED];
                let spec = WorldMarkerSpec {
                    kind: WORLD_MARKER_ARROW,
                    pos: at,
                    size: MARKER_SIZE,
                    color: MARKER_COLOR,
                    alpha: 255,
                    target: at,
                    viewer: Some(player),
                    scope,
                };
                (first + i, spec)
            })
    }

    /// Notes that a player went through.
    pub(crate) fn pass(&mut self, player: u32, passage: Passage) {
        let came_by = self.came_by.entry(player).or_default();
        let inside = |id: u16| ENTRANCES[usize::from(id)].inside;
        let place = inside(passage.entrance);
        if let Some(at) = came_by.iter().position(|&id| inside(id) == place) {
            came_by.truncate(at);
        }
        if !passage.leaving {
            came_by.push(passage.entrance);
        }
    }

    /// Forgets the way in of a player outdoors, whichever way it got there, but for the places outdoors themselves.
    pub(crate) fn forget_indoors(&mut self, player: u32) {
        if let Some(came_by) = self.came_by.get_mut(&player) {
            came_by.retain(|&id| ENTRANCES[usize::from(id)].inside.interior == 0);
        }
    }

    /// Forgets what a player the server put into `interior`, by a respawn or a teleport, does not go back by: all of its
    /// way in outdoors, the places outdoors themselves anywhere else.
    pub(crate) fn forget_put(&mut self, player: u32, interior: i32) {
        if let Some(came_by) = self.came_by.get_mut(&player) {
            came_by.retain(|&id| interior != 0 && ENTRANCES[usize::from(id)].inside.interior != 0);
        }
    }

    /// Forgets the way in of a player who is gone.
    pub(crate) fn forget(&mut self, player: u32) {
        self.came_by.remove(&player);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::pos_in_world;

    fn named(name: &str) -> u16 {
        ENTRANCES.iter().position(|e| e.name == name).expect(name) as u16
    }

    fn opened(ids: &[u16]) -> Entrances {
        let mut entrances = Entrances::default();
        for &id in ids {
            entrances.set_open(id, true, |_| 100);
        }
        entrances
    }

    #[test]
    fn every_door_is_in_the_world_and_leads_somewhere_else() {
        assert_eq!(ENTRANCES.len(), 192);
        for e in ENTRANCES.iter() {
            for door in [e.outside, e.inside] {
                assert!(pos_in_world(door.center) && pos_in_world(door.landing), "{e:?}");
                assert!((0..=255).contains(&door.interior) && (0.0..360.0).contains(&door.heading));
                assert!(door.holds(door.center));
            }
            assert!(!e.inside.holds(e.outside.landing) && !e.outside.holds(e.inside.landing));
        }
    }

    #[test]
    fn no_two_markers_share_a_middle() {
        for (i, a) in MARKERS.iter().enumerate() {
            for b in MARKERS[i + 1..].iter().filter(|b| b.door.interior == a.door.interior) {
                assert!(!a.door.holds(b.door.center), "{:?} {:?}", a.door, b.door);
            }
        }
    }

    #[test]
    fn a_turned_door_holds_what_stands_before_it() {
        // 4 m wide and 1 m deep, its width along northwest.
        let door = Door {
            center: [10.0, 20.0, 5.0],
            half: [4.0, 1.0],
            turn: 135f32.to_radians(),
            interior: 0,
            landing: [0.0; 3],
            heading: 0.0,
        };
        assert!(door.holds([7.5, 22.5, 5.0]));
        assert!(!door.holds([12.0, 22.0, 5.0]));
        assert!(door.holds([10.0, 20.0, 5.9]) && !door.holds([10.0, 20.0, 6.1]));
    }

    #[test]
    fn a_player_gets_out_where_it_came_in() {
        let shops: Vec<u16> = (0..ENTRANCES.len() as u16)
            .filter(|&id| ENTRANCES[usize::from(id)].inside == ENTRANCES[usize::from(named("24-7"))].inside)
            .collect();
        let (first, last) = (shops[0], *shops.last().expect("a shop"));
        assert_ne!(first, last);
        let inside = ENTRANCES[usize::from(last)].inside;
        let mut entrances = opened(&shops);
        let out = |e: &Entrances| {
            e.passages_at(7, inside.center, inside.interior)
                .next()
                .map(|(_, p)| p.entrance)
        };
        assert_eq!(out(&entrances), Some(first), "put inside by the gamemode");
        entrances.pass(
            7,
            Passage {
                entrance: last,
                leaving: false,
            },
        );
        assert_eq!(out(&entrances), Some(last));
        for &id in &shops {
            entrances.set_open(id, false, |_| 0);
        }
        assert_eq!(out(&entrances), Some(last), "shut behind it");
        entrances.forget(7);
        assert_eq!(out(&entrances), None);
    }

    #[test]
    fn a_way_in_through_two_doors_is_walked_back_door_by_door() {
        let wardrobe = named("Wardrobe");
        let house = ENTRANCES[usize::from(wardrobe)].outside.interior;
        let street = ENTRANCES
            .iter()
            .position(|e| e.inside.interior == house && e.outside.interior == 0)
            .expect("the house") as u16;
        let mut entrances = opened(&[street, wardrobe]);
        let way = |entrance, leaving| Passage { entrance, leaving };
        entrances.pass(1, way(street, false));
        entrances.pass(1, way(wardrobe, false));
        assert_eq!(entrances.came_by[&1], [street, wardrobe]);
        entrances.pass(1, way(wardrobe, true));
        assert_eq!(entrances.came_by[&1], [street]);
        entrances.pass(1, way(street, true));
        assert!(entrances.came_by[&1].is_empty());
    }

    #[test]
    fn a_player_the_server_put_somewhere_has_no_way_back_from_a_roof() {
        let shop = named("24-7");
        let roof = ENTRANCES.iter().position(|e| e.inside.interior == 0).expect("a roof") as u16;
        let came = || {
            let mut entrances = Entrances::default();
            for entrance in [roof, shop] {
                entrances.pass(
                    1,
                    Passage {
                        entrance,
                        leaving: false,
                    },
                );
            }
            entrances
        };
        let mut walked_out = came();
        walked_out.forget_indoors(1);
        assert_eq!(walked_out.came_by[&1], [roof]);
        let mut put_inside = came();
        put_inside.forget_put(1, 5);
        assert_eq!(put_inside.came_by[&1], [shop]);
        let mut put_outdoors = came();
        put_outdoors.forget_put(1, 0);
        assert!(put_outdoors.came_by[&1].is_empty());
    }

    #[test]
    fn markers_show_near_an_open_entrance_only() {
        let id = named("LSPD HQ");
        let door = ENTRANCES[usize::from(id)].outside;
        let scope = WorldScope::default();
        let entrances = opened(&[id]);
        let seen = |e: &Entrances, pos, scope| e.markers_near(0, pos, scope).count();
        assert_eq!(seen(&entrances, door.landing, scope), 1);
        assert_eq!(seen(&Entrances::default(), door.landing, scope), 0);
        let far = [door.center[0] + 41.0, door.center[1], door.center[2]];
        assert_eq!(seen(&entrances, far, scope), 0);
        assert_eq!(seen(&entrances, door.landing, WorldScope { interior: 1, ..scope }), 0);
        assert_eq!(seen(&entrances, door.landing, WorldScope { instance: 3, ..scope }), 0);
    }
}
