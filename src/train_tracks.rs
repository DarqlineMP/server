//! The game's four train tracks: the nodes each runs through, and where a train stands for a distance along one, worked
//! out as the game works it out. A distance is meters from the track's first node, wrapping round at its length.

use std::sync::LazyLock;

use crate::protocol::TRAIN_TRACKS;

// One node a line: `<track> <x> <y> <z>`, eighths of a meter as the game keeps them, tracks in order. Generated from
// the game's data files: not edited by hand.
const TRACKS_DATA: &str = include_str!("train_tracks.txt");

// Where a train's engine stands for its distance: midway between the track points under its front and its back, an
// engine's length apart, and raised from the track to its body. Measured on the passenger engine (538); the freight
// engine and the tram differ by a few meters, which `ENGINE_REACH` covers.
const ENGINE_LENGTH: f32 = 16.1;
const ENGINE_HEIGHT: f32 = 2.4;

/// How far from the point `engine_at` gives an engine on its rails stands at most.
pub(crate) const ENGINE_REACH: f32 = 25.0;

struct Track {
    // Positions in meters.
    nodes: Vec<[f32; 3]>,
    // Each node's distance from the first, as the game keeps it: whole thirds of a meter.
    starts: Vec<f32>,
    length: f32,
}

impl Track {
    // The node positions in eighths of a meter, measured as the game measures them: along the ground (x, y), in single
    // precision, the last node joined to the first.
    fn of(eighths: &[[i16; 3]]) -> Track {
        let nodes: Vec<[f32; 3]> = eighths.iter().map(|n| n.map(|c| f32::from(c) * 0.125)).collect();
        let mut starts = Vec::with_capacity(nodes.len());
        let mut length = 0.0f32;
        for (i, node) in nodes.iter().enumerate() {
            // The game stores the distance in 16 bits of thirds of a meter.
            starts.push(f32::from((length * 3.0) as i32 as u16) / 3.0);
            let next = nodes[(i + 1) % nodes.len()];
            length += (node[0] - next[0]).hypot(node[1] - next[1]);
        }
        Track { nodes, starts, length }
    }

    // The track point `distance` meters along, wrapped into the track: between the node at or before it and the next.
    fn point(&self, distance: f32) -> [f32; 3] {
        let d = distance.rem_euclid(self.length);
        let i = self.starts.partition_point(|&s| s <= d).saturating_sub(1);
        let j = (i + 1) % self.nodes.len();
        let end = if j == 0 { self.length } else { self.starts[j] };
        let span = end - self.starts[i];
        let f = if span > 0.0 { (d - self.starts[i]) / span } else { 0.0 };
        let (a, b) = (self.nodes[i], self.nodes[j]);
        [0, 1, 2].map(|k| a[k] + (b[k] - a[k]) * f)
    }
}

static TRACKS: LazyLock<Vec<Track>> = LazyLock::new(|| {
    let mut nodes: Vec<Vec<[i16; 3]>> = vec![Vec::new(); usize::from(TRAIN_TRACKS)];
    for line in TRACKS_DATA.lines() {
        let mut fields = line.split(' ').map(|f| f.parse::<i16>().ok());
        let mut field = || {
            fields
                .next()
                .flatten()
                .expect("train_tracks.txt: `<track> <x> <y> <z>`")
        };
        let track = usize::try_from(field()).expect("train_tracks.txt: track number");
        let node = [field(), field(), field()];
        nodes
            .get_mut(track)
            .expect("train_tracks.txt: a track the game has")
            .push(node);
    }
    nodes
        .iter()
        .map(|n| {
            assert!(n.len() > 1, "train_tracks.txt: every track has nodes");
            Track::of(n)
        })
        .collect()
});

/// The length of `track` (meters); None for a track the game does not have.
pub(crate) fn length(track: u8) -> Option<f32> {
    TRACKS.get(usize::from(track)).map(|t| t.length)
}

// The cars a train is made of, each its model's length along the track and the height of its origin above the rails, as
// the game lays them: the locomotive, then its carriages. Lengths are the models' collision boxes; heights are where the
// game puts the origins over the track nodes, measured in the game.
struct Car {
    model: u16,
    length: f32,
    height: f32,
}
const FREIGHT_ENGINE: Car = Car {
    model: 537,
    length: 18.4,
    height: 2.6,
};
const FLATCAR: Car = Car {
    model: 569,
    length: 18.4,
    height: 2.514,
};
const PASSENGER_ENGINE: Car = Car {
    model: 538,
    length: 16.19,
    height: 2.376,
};
const PASSENGER_CAR: Car = Car {
    model: 570,
    length: 20.872,
    height: 2.495,
};

// The locomotive and the carriage of a train of `model`; None for a model without carriages.
fn cars_of(model: u16) -> Option<(Car, Car)> {
    match model {
        537 => Some((FREIGHT_ENGINE, FLATCAR)),
        538 => Some((PASSENGER_ENGINE, PASSENGER_CAR)),
        _ => None,
    }
}

/// Where a carriage stands, which way it faces and its model.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct CarPlace {
    pub model: u16,
    pub pos: [f32; 3],
    /// Unit vector along the carriage, the way it faces.
    pub forward: [f32; 3],
}

/// Where carriage `carriage` (1 the first behind the locomotive) of a train of `model` stands, with its locomotive
/// `distance` meters along `track`. A train laid facing along its track (`laid_clockwise`, as every copy creates it)
/// has its carriages behind at smaller distances, one laid against it at larger ones; `clockwise` is the way it faces
/// now. None for a model without that carriage or a track the game does not have.
pub(crate) fn carriage_at(
    track: u8,
    distance: f32,
    model: u16,
    carriage: u8,
    laid_clockwise: bool,
    clockwise: bool,
) -> Option<CarPlace> {
    let t = TRACKS.get(usize::from(track))?;
    let (engine, car) = cars_of(model)?;
    if carriage == 0 || usize::from(carriage) > crate::vehicle_models::train_carriages(model) {
        return None;
    }
    let mut d = distance;
    let mut ahead = engine.length;
    for _ in 0..carriage {
        d = if laid_clockwise { d - car.length } else { d + ahead };
        ahead = car.length;
    }
    let (start, end) = (t.point(d), t.point(d + car.length));
    let along = [0, 1, 2].map(|k| end[k] - start[k]);
    let len = along.iter().map(|c| c * c).sum::<f32>().sqrt();
    if len <= 0.0 {
        return None;
    }
    let sign = if clockwise { 1.0 } else { -1.0 };
    Some(CarPlace {
        model: car.model,
        pos: [
            (start[0] + end[0]) * 0.5,
            (start[1] + end[1]) * 0.5,
            (start[2] + end[2]) * 0.5 + car.height,
        ],
        forward: along.map(|c| c * sign / len),
    })
}

/// Where the engine of a train on its rails stands, `distance` meters along `track` (wrapped into it), within
/// `ENGINE_REACH`; None for a track the game does not have.
pub(crate) fn engine_at(track: u8, distance: f32) -> Option<[f32; 3]> {
    let t = TRACKS.get(usize::from(track))?;
    let (front, back) = (t.point(distance), t.point(distance + ENGINE_LENGTH));
    Some([
        (front[0] + back[0]) * 0.5,
        (front[1] + back[1]) * 0.5,
        (front[2] + back[2]) * 0.5 + ENGINE_HEIGHT,
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_tracks_are_as_long_as_the_game_makes_them() {
        let lengths: Vec<f32> = (0..TRAIN_TRACKS).map(|t| length(t).unwrap()).collect();
        for (got, want) in lengths.iter().zip([18106.7, 5127.7, 1044.65, 13594.34]) {
            assert!((got - want).abs() < 0.05, "{lengths:?}");
        }
        assert_eq!(length(TRAIN_TRACKS), None);
    }

    #[test]
    fn an_engine_stands_where_the_game_puts_it() {
        // A passenger train at Unity Station, as the game placed it for these distances along track 3.
        for (distance, seen) in [
            (2961.67, [1747.47, -1957.75, 14.88]),
            (3082.0, [1627.18, -1957.75, 14.88]),
            (3112.0, [1597.16, -1957.63, 14.88]),
        ] {
            let p = engine_at(3, distance).unwrap();
            let off = (0..3).map(|k| (p[k] - seen[k]).powi(2)).sum::<f32>().sqrt();
            assert!(off < 1.0, "{distance} m: {p:?}, the game {seen:?}");
        }
        // A distance past the end wraps round the track.
        let (wrapped, p) = (
            engine_at(3, 3082.0 + length(3).unwrap()).unwrap(),
            engine_at(3, 3082.0).unwrap(),
        );
        assert!((0..3).all(|k| (wrapped[k] - p[k]).abs() < 0.01), "{wrapped:?} {p:?}");
        assert_eq!(engine_at(4, 0.0), None);
    }

    #[test]
    fn carriages_stand_where_the_game_lays_them() {
        let near = |a: [f32; 3], b: [f32; 3], d: f32| (0..3).all(|k| (a[k] - b[k]).abs() < d);
        // Track 3 at Unity Station: a freight train laid facing along the track, a passenger train laid against it; and a
        // passenger train on track 0. Each as the game placed it.
        for (track, distance, model, laid, seen) in [
            (
                3,
                2961.667,
                537,
                true,
                [
                    [1764.739, -1957.75, 15.014],
                    [1783.181, -1957.75, 15.014],
                    [1801.611, -1957.75, 15.014],
                ],
            ),
            (
                3,
                2650.0,
                538,
                false,
                [
                    [2040.583, -1957.875, 14.995],
                    [2019.721, -1957.875, 14.995],
                    [1998.873, -1957.875, 15.004],
                ],
            ),
            (
                0,
                5674.333,
                538,
                true,
                [
                    [1707.357, -1953.672, 14.995],
                    [1728.289, -1953.741, 14.995],
                    [1749.17, -1953.776, 14.995],
                ],
            ),
        ] {
            for (i, want) in seen.iter().enumerate() {
                let got = carriage_at(track, distance, model, i as u8 + 1, laid, laid).unwrap();
                assert!(
                    near(got.pos, *want, 0.1),
                    "{model} carriage {}: {:?}, the game {want:?}",
                    i + 1,
                    got.pos
                );
            }
        }
        // Facing along the track points the way the distance grows: towards -x at Unity Station.
        let along = carriage_at(3, 2961.667, 537, 1, true, true).unwrap().forward;
        let against = carriage_at(3, 2961.667, 537, 1, true, false).unwrap().forward;
        assert!(
            near(along, [-1.0, 0.0, 0.0], 0.01) && near(against, [1.0, 0.0, 0.0], 0.01),
            "{along:?} {against:?}"
        );
        assert_eq!(carriage_at(3, 2961.667, 537, 0, true, true), None);
        assert_eq!(carriage_at(3, 2961.667, 537, 4, true, true), None);
        assert_eq!(carriage_at(3, 2961.667, 449, 1, true, true), None);
    }
}
