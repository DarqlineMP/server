//! The game's named zones: districts such as Ganton and the cities and counties that hold them. A position gets the
//! name the game's HUD shows there, from the same boxes and the same choice: the smallest zone that holds it.

use std::sync::LazyLock;

// One zone a line, in the game's order: `<x1> <y1> <z1> <x2> <y2> <z2> <name>`, whole meters, the low corner first.
// Generated from the game's data files: not edited by hand.
const ZONES_DATA: &str = include_str!("zones.txt");

// The game starts the search from its zone over the whole map, 6000 m on each side, which names no place: a zone wins
// only if it is smaller, and with no such zone there is no name.
const WHOLE_MAP_SIZE: i32 = 6000 + 6000;

struct Zone {
    min: [i16; 3],
    max: [i16; 3],
    name: &'static str,
    city: &'static str,
}

impl Zone {
    /// The game's measure for choosing between zones: width plus depth, height left out.
    fn size(&self) -> i32 {
        i32::from(self.max[0]) - i32::from(self.min[0]) + i32::from(self.max[1]) - i32::from(self.min[1])
    }

    /// Bounds included, as the game tests them; NaN is in no zone. Compared in f64, which agrees with the game for
    /// every f32 position and does not round a finer one onto a bound.
    fn holds(&self, point: [f64; 3]) -> bool {
        (0..3).all(|i| point[i] >= f64::from(self.min[i]) && point[i] <= f64::from(self.max[i]))
    }

    fn inside(&self, other: &Zone) -> bool {
        (0..3).all(|i| other.min[i] <= self.min[i] && self.max[i] <= other.max[i])
    }
}

/// The zones in the game's order. A zone that lies in no other is a city or county; every other zone lies in exactly
/// one of them, which is its city.
static ZONES: LazyLock<Vec<Zone>> = LazyLock::new(|| {
    let mut zones: Vec<Zone> = ZONES_DATA
        .lines()
        .map(|line| {
            let mut fields = line.splitn(7, ' ');
            let mut bound = || -> i16 {
                fields
                    .next()
                    .and_then(|f| f.parse().ok())
                    .expect("zones.txt: `<x1> <y1> <z1> <x2> <y2> <z2> <name>`")
            };
            let min = [bound(), bound(), bound()];
            let max = [bound(), bound(), bound()];
            let name = fields.next().filter(|n| !n.is_empty()).expect("zones.txt: zone name");
            assert!(
                (0..3).all(|i| min[i] <= max[i]),
                "zones.txt: low corner first in `{line}`"
            );
            Zone {
                min,
                max,
                name,
                city: "",
            }
        })
        .collect();
    let cities: Vec<usize> = (0..zones.len())
        .filter(|&i| !zones.iter().enumerate().any(|(j, o)| j != i && zones[i].inside(o)))
        .collect();
    for i in 0..zones.len() {
        let mut names = cities
            .iter()
            .filter(|&&c| zones[i].inside(&zones[c]))
            .map(|&c| zones[c].name);
        let city = names.next().expect("zones.txt: every zone lies in a city");
        assert!(
            names.all(|n| n == city),
            "zones.txt: zone {} lies in more than one city",
            zones[i].name
        );
        zones[i].city = city;
    }
    zones
});

/// The names of the zone the game's HUD shows at a position: the district and the city or county that holds it. Both
/// are the city's name where no district holds the position. None outside every zone: beyond the map, above or below
/// its zones, and for NaN.
pub(crate) fn zone_name(x: f64, y: f64, z: f64) -> Option<(&'static str, &'static str)> {
    let point = [x, y, z];
    let mut best: Option<&Zone> = None;
    let mut best_size = WHOLE_MAP_SIZE;
    for zone in ZONES.iter().filter(|zone| zone.holds(point)) {
        let size = zone.size();
        // Strictly smaller: on a tie the earlier zone stays, as in the game.
        if size < best_size {
            best = Some(zone);
            best_size = size;
        }
    }
    best.map(|zone| (zone.name, zone.city))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_districts_and_their_cities() {
        assert_eq!(zone_name(2495.0, -1687.0, 13.5), Some(("Ganton", "Los Santos")));
        assert_eq!(zone_name(-2170.0, 660.0, 50.0), Some(("Chinatown", "San Fierro")));
        assert_eq!(zone_name(2037.0, 1343.0, 10.8), Some(("The Strip", "Las Venturas")));
        assert_eq!(zone_name(-87.0, 1378.0, 10.0), Some(("Lil' Probe Inn", "Bone County")));
    }

    #[test]
    fn a_county_without_a_district_names_itself() {
        assert_eq!(zone_name(-1000.0, -300.0, 30.0), Some(("Red County", "Red County")));
    }

    #[test]
    fn bounds_belong_to_the_zone_and_the_smaller_zone_wins() {
        // Idlewood (346 m) and Ganton (504 m) meet at x = 2222: the edge is in both, the smaller Idlewood names it.
        assert_eq!(zone_name(2222.0, -1700.0, 13.0), Some(("Idlewood", "Los Santos")));
        assert_eq!(zone_name(2222.1, -1700.0, 13.0), Some(("Ganton", "Los Santos")));
        // Los Santos (5077 m) and Red County (5574 m) meet at y = -768, above every district.
        assert_eq!(zone_name(1500.0, -768.0, 500.0), Some(("Los Santos", "Los Santos")));
        assert_eq!(zone_name(1500.0, -767.9, 500.0), Some(("Red County", "Red County")));
        // Juniper Hollow and Juniper Hill are both 649 m and meet at y = 968: the earlier zone in the game's order
        // names the edge.
        assert_eq!(zone_name(-2400.0, 968.0, 10.0), Some(("Juniper Hollow", "San Fierro")));
        assert_eq!(zone_name(-2400.0, 967.9, 10.0), Some(("Juniper Hill", "San Fierro")));
        // Los Santos ends at x = 2997, the map's east edge: a point a little past it is not rounded onto the bound.
        assert_eq!(zone_name(2997.0, -2000.0, 10.0), Some(("Los Santos", "Los Santos")));
        assert_eq!(zone_name(2997.0001, -2000.0, 10.0), None);
    }

    #[test]
    fn nothing_outside_the_zones() {
        // Beyond the map.
        assert_eq!(zone_name(5000.0, 5000.0, 10.0), None);
        // The sea south of Los Santos, inside the map but in no zone.
        assert_eq!(zone_name(1000.0, -2950.0, 0.0), None);
        // Above the zones: interiors stand there, high over the map.
        assert_eq!(zone_name(2496.0, -1709.0, 1014.0), None);
        assert_eq!(zone_name(f64::NAN, 0.0, 0.0), None);
    }

    #[test]
    fn every_zone_has_a_city() {
        let cities: Vec<&str> = {
            let mut c: Vec<&str> = ZONES.iter().map(|z| z.city).collect();
            c.sort_unstable();
            c.dedup();
            c
        };
        assert_eq!(
            cities,
            [
                "Bone County",
                "Flint County",
                "Las Venturas",
                "Los Santos",
                "Red County",
                "San Fierro",
                "Tierra Robada",
                "Whetstone"
            ]
        );
        assert!(ZONES.iter().all(|z| z.size() < WHOLE_MAP_SIZE));
    }
}
