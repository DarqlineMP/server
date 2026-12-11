//! The textures each game model a resource may retexture draws, by the names `[textures.*]` (ADR 0082) and
//! `set_texture` (ADR 0087) take, with their sizes: captured from the supported game build.

use std::collections::HashMap;
use std::sync::LazyLock;

// `<model> <name of the model drawn> <texture>:<width>x<height>...` a line; `#` starts a comment line. Generated from a
// capture of the game's models.
const MODEL_TEXTURES_DATA: &str = include_str!("model_textures.txt");

/// A texture a game model draws: its name and its size in pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct GameTexture {
    pub name: &'static str,
    pub width: u16,
    pub height: u16,
}

static MODEL_TEXTURES: LazyLock<HashMap<u16, Vec<GameTexture>>> = LazyLock::new(|| {
    MODEL_TEXTURES_DATA
        .lines()
        .filter(|line| !line.starts_with('#'))
        .map(|line| {
            let mut fields = line.split(' ');
            let model = fields
                .next()
                .and_then(|id| id.parse().ok())
                .expect("model_textures.txt: `<model> <name> <texture>:<width>x<height>...`");
            let _name = fields.next().expect("model_textures.txt: model name");
            (model, fields.map(texture).collect())
        })
        .collect()
});

fn texture(word: &'static str) -> GameTexture {
    let parsed = word.rsplit_once(':').and_then(|(name, size)| {
        let (width, height) = size.split_once('x')?;
        Some(GameTexture {
            name,
            width: width.parse().ok()?,
            height: height.parse().ok()?,
        })
    });
    parsed.expect("model_textures.txt: `<texture>:<width>x<height>`")
}

/// The textures game model `model` draws, sorted by name; None for a number no resource may retexture.
pub(crate) fn game_model_textures(model: u16) -> Option<&'static [GameTexture]> {
    MODEL_TEXTURES.get(&model).map(Vec::as_slice)
}

/// The width and height in pixels of texture `name` of game model `model`; None for a texture the catalog does not list
/// for the model.
pub(crate) fn game_texture_size(model: u16, name: &str) -> Option<(u16, u16)> {
    game_model_textures(model)?
        .iter()
        .find(|t| t.name == name)
        .map(|t| (t.width, t.height))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::object_models::is_placeable_model;
    use crate::protocol::texture_name_str_ok;
    use crate::sdk::is_retexturable_skin;
    use crate::vehicle_models::is_vehicle_model;

    #[test]
    fn the_catalog_lists_every_model_a_resource_may_retexture_and_no_other() {
        for model in 0..=u16::MAX {
            let retexturable = is_placeable_model(model) || is_vehicle_model(model) || is_retexturable_skin(model);
            assert_eq!(game_model_textures(model).is_some(), retexturable, "model {model}");
        }
    }

    #[test]
    fn every_texture_has_a_name_a_resource_can_give_and_a_size() {
        for textures in MODEL_TEXTURES.values() {
            assert!(textures.iter().all(|t| texture_name_str_ok(t.name)), "{textures:?}");
            assert!(textures.is_sorted_by(|a, b| a.name < b.name), "{textures:?}");
            assert!(textures.iter().all(|t| t.width > 0 && t.height > 0), "{textures:?}");
        }
    }

    #[test]
    fn models_draw_the_textures_seen_in_game() {
        let names = |model| {
            game_model_textures(model)
                .unwrap()
                .iter()
                .map(|t| t.name)
                .collect::<Vec<_>>()
        };
        assert!(names(1225).contains(&"redallu"));
        assert!(names(9).contains(&"bfori_clothes"));
        assert!(names(356).contains(&"gun_m4"));
        assert!(names(492).contains(&"vehiclegrunge256"));
        assert_eq!(game_model_textures(0), None);
        assert_eq!(game_model_textures(784), None);
    }

    #[test]
    fn textures_have_the_sizes_the_game_draws_them_at() {
        // The sizes of the overlay targets made over them in game (readback of the developer channel).
        assert_eq!(game_texture_size(955, "cj_sprunk_dirty"), Some((512, 1024)));
        assert_eq!(game_texture_size(414, "mule92adverts256"), Some((1024, 512)));
        // Two textures of the game share a name: each model has the size of its own.
        assert_eq!(game_texture_size(5822, "dt_fire_escape_shit_texture"), Some((512, 512)));
        assert_eq!(
            game_texture_size(10250, "dt_fire_escape_shit_texture"),
            Some((512, 256))
        );
        assert_eq!(game_texture_size(955, "mule92adverts256"), None);
        assert_eq!(game_texture_size(784, "cj_sprunk_dirty"), None);
    }
}
