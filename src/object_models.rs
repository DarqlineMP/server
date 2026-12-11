//! Object model ids `create_object` accepts: every model of the supported game build that the client can place in
//! the world, each with its reach: how far from the model's origin its collision box goes, in meters (rounded up), the
//! radius of its collision sphere (rounded up), whether the game breaks it, whether it can take another size, whether it
//! is drawn only between hours of the day and whether the game has physical properties for it.

use std::sync::LazyLock;

use crate::protocol::MAX_OBJECT_RADIUS;

// One model a line, ascending: `<id> <reach> <radius>`, then ` b` for a model the game breaks, ` f` for one that keeps
// its size, ` t` for one the game draws only between hours of the day (ADR 0104) and ` p` for one with an entry in the
// game's physical properties (ADR 0109).
const OBJECT_MODELS_DATA: &str = include_str!("object_models.txt");

struct ObjectModel {
    id: u16,
    reach: f32,
    radius: f32,
    breakable: bool,
    fixed_size: bool,
    timed: bool,
    physical: bool,
}

static OBJECT_MODELS: LazyLock<Vec<ObjectModel>> = LazyLock::new(|| {
    OBJECT_MODELS_DATA
        .lines()
        .map(|line| {
            let mut fields = line.split(' ');
            let mut next = || {
                fields
                    .next()
                    .expect("object_models.txt: `<id> <reach> <radius> [b] [f] [t] [p]`")
            };
            let id = next().parse().expect("object_models.txt: model id");
            let reach = next().parse().expect("object_models.txt: reach");
            let radius = next().parse().expect("object_models.txt: radius");
            let flags: Vec<&str> = fields.collect();
            let known = ["b", "f", "t", "p"];
            assert!(
                flags
                    .windows(2)
                    .all(|w| known.iter().position(|k| *k == w[0]) < known.iter().position(|k| *k == w[1]))
                    && flags.iter().all(|f| known.contains(f)),
                "object_models.txt: `b`, then `f`, then `t`, then `p` may follow the radius"
            );
            ObjectModel {
                id,
                reach,
                radius,
                breakable: flags.contains(&"b"),
                fixed_size: flags.contains(&"f"),
                timed: flags.contains(&"t"),
                physical: flags.contains(&"p"),
            }
        })
        .collect()
});

fn object_model(model: u16) -> Option<&'static ObjectModel> {
    let i = OBJECT_MODELS.binary_search_by_key(&model, |m| m.id).ok()?;
    Some(&OBJECT_MODELS[i])
}

/// True if `model` is an object model the client can create.
pub(crate) fn is_object_model(model: u16) -> bool {
    model_reach(model).is_some()
}

/// True if the game draws the objects of `model` only between hours of the day, which a resource may change (ADR 0104).
pub(crate) fn is_time_model(model: u16) -> bool {
    object_model(model).is_some_and(|m| m.timed)
}

/// True if the game has physical properties for `model`, which a resource may change (ADR 0109): the game moves the
/// objects of its map of such a model.
pub(crate) fn is_physical_model(model: u16) -> bool {
    object_model(model).is_some_and(|m| m.physical)
}

/// How far from its origin a placed object of `model` reaches, in meters, whatever its rotation. None for a model that is
/// not an object.
pub(crate) fn model_reach(model: u16) -> Option<f32> {
    object_model(model).map(|m| m.reach)
}

/// The weapons' models. They have no collision: a pickup shows one, and an object of one stands where nothing hits it.
const WEAPON_MODELS: [std::ops::RangeInclusive<u32>; 4] = [321..=328, 330..=331, 333..=339, 341..=373];

/// True if `model` is a weapon's.
pub(crate) fn is_weapon_model(model: u32) -> bool {
    WEAPON_MODELS.iter().any(|r| r.contains(&model))
}

/// True if `create_object` takes `model`: an object model or a weapon's, which keeps its size.
pub(crate) fn is_placeable_model(model: u16) -> bool {
    is_object_model(model) || is_weapon_model(model.into())
}

/// True if a pickup can show `model`: an object model or a weapon's.
pub(crate) fn is_pickup_model(model: u32) -> bool {
    is_weapon_model(model) || u16::try_from(model).is_ok_and(is_object_model)
}

/// True if the game breaks a placed object of `model`: only such an object can be broken.
pub(crate) fn model_breakable(model: u16) -> bool {
    object_model(model).is_some_and(|m| m.breakable)
}

/// True if a placed object of `model` can be shown at another size: the client draws and collides it scaled.
pub(crate) fn model_scalable(model: u16) -> bool {
    object_model(model).is_some_and(|m| !m.fixed_size)
}

/// True if `model` at `scale` times its size is no larger than the largest model at its own size.
pub(crate) fn scale_fits(model: u16, scale: f32) -> bool {
    match object_model(model) {
        Some(m) => m.radius * scale <= MAX_OBJECT_RADIUS,
        None => scale == 1.0 && is_weapon_model(model.into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_objects_and_refuses_the_rest() {
        assert!(is_object_model(3095));
        assert!(is_object_model(1225));
        // No collision: the client cannot create it.
        assert!(!is_object_model(784));
        // A vehicle.
        assert!(!is_object_model(411));
        // A ped.
        assert!(!is_object_model(7));
    }

    #[test]
    fn a_pickup_shows_an_object_or_a_weapon() {
        assert_eq!((300..615).filter(|&m| is_pickup_model(m)).count(), 50);
        assert!(is_pickup_model(1240));
        assert!(is_pickup_model(348));
        assert!(!is_pickup_model(329));
        assert!(!is_pickup_model(411));
        assert!(!is_pickup_model(0));
        assert!(!is_pickup_model(784));
        assert!(!is_pickup_model(70_000));
    }

    #[test]
    fn an_object_stands_of_an_object_or_a_weapon_model_at_its_own_size() {
        assert!(is_placeable_model(3095));
        assert!(is_placeable_model(355));
        assert!(!is_placeable_model(329));
        assert!(!is_placeable_model(784));
        assert!(!is_placeable_model(411));
        assert!(!model_scalable(355));
        assert!(scale_fits(355, 1.0));
        assert!(!scale_fits(355, 2.0));
        assert!(!model_breakable(355));
        assert_eq!(model_reach(355), None, "no collision: nothing hits it");
    }

    #[test]
    fn models_are_ascending_and_reach_somewhere() {
        assert_eq!(OBJECT_MODELS.len(), 9912);
        assert!(OBJECT_MODELS.windows(2).all(|pair| pair[0].id < pair[1].id));
        assert!(OBJECT_MODELS.iter().all(|m| m.reach.is_finite() && m.reach > 0.0));
    }

    #[test]
    fn the_game_breaks_a_barrel_and_a_fence_but_not_a_gate() {
        assert_eq!(OBJECT_MODELS.iter().filter(|m| m.breakable).count(), 299);
        assert!(model_breakable(1225));
        assert!(model_breakable(1411));
        assert!(!model_breakable(971));
        assert!(!model_breakable(3095));
        assert!(!model_breakable(784));
    }

    #[test]
    fn models_with_a_damaged_look_or_a_time_of_day_keep_their_size() {
        assert_eq!(OBJECT_MODELS.iter().filter(|m| m.fixed_size).count(), 219);
        assert!(model_scalable(3095));
        assert!(model_scalable(1225));
        // A tree and a barrier, models with a damaged look of their own.
        assert!(!model_scalable(738));
        assert!(!model_scalable(990));
        assert!(!model_scalable(784));
    }

    #[test]
    fn a_model_takes_a_size_up_to_the_largest_model() {
        // Every client places the largest model at its own size, and its world sectors with it.
        let largest = OBJECT_MODELS.iter().map(|m| m.radius).fold(0.0, f32::max);
        assert_eq!(largest, MAX_OBJECT_RADIUS);
        // A slab's sphere is 6.4 m.
        assert!(scale_fits(3095, 10.0));
        // A piece of the coast: 287.5 m at its own size.
        assert!(scale_fits(7047, 3.0));
        assert!(!scale_fits(7047, 3.3));
        assert!(!scale_fits(784, 1.0));
    }

    #[test]
    fn neon_and_night_props_are_timed_and_a_slab_is_not() {
        assert_eq!(OBJECT_MODELS.iter().filter(|m| m.timed).count(), 150);
        // A park lamp lit from 22 to 7, the neon of a burger bar and a ceiling fan by day.
        assert!(is_time_model(5465));
        assert!(is_time_model(7943));
        assert!(is_time_model(1661));
        assert!(!is_time_model(3095));
        assert!(!is_time_model(784));
    }

    #[test]
    fn barrels_lamps_and_crates_have_physical_properties() {
        assert_eq!(OBJECT_MODELS.iter().filter(|m| m.physical).count(), 812);
        // Barrels, a street lamp and a slab the game keeps in place.
        assert!(is_physical_model(1218));
        assert!(is_physical_model(1225));
        assert!(is_physical_model(1226));
        assert!(is_physical_model(3095));
        // A park lamp the game never moves.
        assert!(!is_physical_model(5465));
        assert!(!is_physical_model(784));
    }

    #[test]
    fn a_barrel_reaches_a_meter_and_a_slab_six() {
        assert_eq!(model_reach(1225), Some(1.1));
        assert_eq!(model_reach(3095), Some(6.4));
        assert_eq!(model_reach(784), None);
    }
}
