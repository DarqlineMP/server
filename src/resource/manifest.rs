//! Strict `resource.toml` manifest. Unknown fields, a bad `type`, an
//! empty script list or an unsafe script path all reject the manifest — resource
//! startup is fail-closed, so a typo aborts loudly instead of half-starting.

use std::collections::BTreeMap;
use std::path::{Component, Path};

use serde::Deserialize;

use super::ResourceError;
use crate::protocol::{
    ANIM_NAME_LEN, CLIENT_PATH_LEN, EFFECT_GLOW, EFFECT_OPACITY, EFFECT_OVERLAY, EFFECT_SCROLL, EFFECT_TINT,
    EFFECT_UV_OFFSET, EFFECT_UV_SCALE, EffectOverlay, EffectValues, MAX_CLIENT_FILES, MAX_RESOURCE_ANIMATION_BLOCKS,
    MAX_RESOURCE_EFFECTS, MAX_RESOURCE_IMAGES, MAX_RESOURCE_ITEMS, MAX_RESOURCE_MODELS, MAX_RESOURCE_SCREENS,
    MAX_RESOURCE_TEXTURES, MAX_SCREEN_SIZE, client_path_str_ok, effect_properties_error, resource_name_str_ok,
    texture_pattern_str_ok,
};

/// The bytes of a resource's name and a model's name together: `model:` and `/` take the rest of a 64-byte catalog key.
const MAX_MODEL_KEY_NAMES: usize = 57;

/// Resource kinds the runtime accepts. `library` has the same runtime behavior
/// as `gamemode`; it documents intent for export-only/helper resources.
const ALLOWED_TYPES: [&str; 2] = ["gamemode", "library"];

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Manifest {
    pub name: String,
    #[serde(rename = "type")]
    pub kind: String,
    pub server: ServerSection,
    /// Files the resource's views load on clients; none by default.
    #[serde(default)]
    pub client: ClientSection,
    /// The resource's namespace in the server storage (ADR 0054); none without the section.
    pub storage: Option<StorageSection>,
    /// Object models the resource ships (ADR 0074), by name.
    #[serde(default)]
    pub models: BTreeMap<String, ModelSection>,
    /// Textures of the game's models the resource retextures (ADR 0082), by name.
    #[serde(default)]
    pub textures: BTreeMap<String, TextureSection>,
    /// Clothing items of the player character the resource ships (ADR 0086), by name.
    #[serde(default)]
    pub clothes: BTreeMap<String, ClothingSection>,
    /// Images scripts give vehicles, players, actors and objects as their textures (ADR 0087), by name.
    #[serde(default)]
    pub images: BTreeMap<String, ImageSection>,
    /// Screens: pages of the resource's client files or views of cameras that surfaces show in place of a texture
    /// (ADR 0108), by name.
    #[serde(default)]
    pub screens: BTreeMap<String, ScreenSection>,
    /// Blocks of character animations the resource ships (ADR 0088), by name.
    #[serde(default)]
    pub animations: BTreeMap<String, AnimationSection>,
    /// Effects surfaces draw over their look (ADR 0107), by name.
    #[serde(default)]
    pub effects: BTreeMap<String, EffectSection>,
    /// Settings the operator may set in `server.toml` (ADR 0130), by name.
    #[serde(default)]
    pub settings: BTreeMap<String, super::settings::Declared>,
}

/// One model: a glTF binary mesh, an optional COL3 collision file, and the game's object model it behaves as. A vehicle
/// model (ADR 0079) may list paintjob images; an object model may have hours of the day (ADR 0083).
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ModelSection {
    pub mesh: String,
    pub collision: Option<String>,
    pub base: u16,
    /// The game model every entity of which draws as this model while the resource runs (ADR 0081).
    pub replaces: Option<u16>,
    /// Which players see the replacement until a script chooses for them (ADR 0081); only with `replaces`.
    pub players: Option<Players>,
    /// An object model's hours of the day `[on, off]` (ADR 0083): drawn from `on` up to `off`.
    pub hours: Option<[u8; 2]>,
    #[serde(default)]
    pub paintjobs: Vec<String>,
    /// An object model's surfaces of its glb collision (ADR 0110): glb material name to surface name.
    pub surfaces: Option<BTreeMap<String, String>>,
    /// An object model's distances in meters from which its levels of detail draw, one for each (ADR 0074).
    pub lod_distances: Option<Vec<f32>>,
}

/// One texture of a game model (ADR 0082): every entity of the game model `model` draws `image`, or screen `screen` of
/// the resource (ADR 0108), in place of its texture `texture` while the resource runs. `texture` may be a pattern, and
/// without `model` every model of the game and every building of the map draws the image (ADR 0107).
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct TextureSection {
    pub model: Option<u16>,
    pub texture: String,
    pub image: Option<String>,
    pub screen: Option<String>,
    /// Which players see the texture until a script chooses for them (ADR 0081).
    #[serde(default)]
    pub players: Players,
}

/// Which players see a replacement or a texture of a game model until a script shows or hides it for one of them
/// (ADR 0081).
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Players {
    /// Every player.
    #[default]
    All,
    /// Only the players a script shows it to.
    Chosen,
}

/// One image of entity textures (ADR 0087): a PNG or a JPEG file.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ImageSection {
    pub file: String,
}

/// One screen (ADR 0108), rendered at `width` x `height` pixels: an HTML page of the resource's client files, or with
/// `camera` the view of a camera the resource places.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ScreenSection {
    #[serde(default)]
    pub page: Option<String>,
    #[serde(default)]
    pub camera: bool,
    pub width: u16,
    pub height: u16,
}

/// One effect (ADR 0107): the properties it declares with their first values, and the texture of a game model every entity
/// of which draws it while the resource runs. `texture` may be a pattern; with `texture` and without `model` every model
/// of the game and every building of the map draws it, and without either only scripts put it on entities.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct EffectSection {
    pub tint: Option<[f32; 4]>,
    pub glow: Option<GlowSection>,
    pub opacity: Option<f32>,
    pub scroll: Option<[f32; 2]>,
    pub uv_scale: Option<f32>,
    pub uv_offset: Option<[f32; 2]>,
    pub overlay: Option<OverlaySection>,
    pub model: Option<u16>,
    pub texture: Option<String>,
    /// Which players see the effect on the game model until a script chooses for them (ADR 0081); only with `model`.
    pub players: Option<Players>,
}

/// The overlay of an effect: image `image` of the resource's `[images]` over the rectangle `rect` of the texture, as
/// `[x, y, width, height]` shares of its width and height (the whole texture by default), and the texture under it
/// times `tint`.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct OverlaySection {
    pub image: String,
    pub rect: Option<[f32; 4]>,
    pub tint: Option<[f32; 3]>,
}

impl OverlaySection {
    pub(crate) fn rect(&self) -> [f32; 4] {
        self.rect.unwrap_or(EffectOverlay::WHOLE)
    }

    pub(crate) fn tint(&self) -> [f32; 3] {
        self.tint.unwrap_or(EffectOverlay::NO_TINT)
    }
}

/// The glow of an effect: the color a surface emits and its strength, each with its default when left out.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct GlowSection {
    pub color: Option<[f32; 3]>,
    pub strength: Option<f32>,
}

impl EffectSection {
    /// The bits of the properties it declares and their values, the others at their defaults.
    pub(crate) fn properties(&self) -> (u8, EffectValues) {
        let mut values = EffectValues::default();
        let mut bits = 0;
        if let Some(tint) = self.tint {
            bits |= EFFECT_TINT;
            values.tint = tint;
        }
        if let Some(glow) = &self.glow {
            bits |= EFFECT_GLOW;
            values.glow = glow.color.unwrap_or(values.glow);
            values.glow_strength = glow.strength.unwrap_or(values.glow_strength);
        }
        if let Some(opacity) = self.opacity {
            bits |= EFFECT_OPACITY;
            values.opacity = opacity;
        }
        if let Some(scroll) = self.scroll {
            bits |= EFFECT_SCROLL;
            values.scroll = scroll;
        }
        if let Some(scale) = self.uv_scale {
            bits |= EFFECT_UV_SCALE;
            values.uv_scale = scale;
        }
        if let Some(offset) = self.uv_offset {
            bits |= EFFECT_UV_OFFSET;
            values.uv_offset = offset;
        }
        if self.overlay.is_some() {
            bits |= EFFECT_OVERLAY;
        }
        (bits, values)
    }
}

/// One block of character animations (ADR 0088): an IFP file of version ANP3.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct AnimationSection {
    pub file: String,
}

/// One clothing item (ADR 0086): a skinned glTF binary mesh on the game's ped skeleton, worn in body slot `slot`.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ClothingSection {
    pub mesh: String,
    pub slot: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct StorageSection {
    pub migrations: MigrationsSection,
}

/// Migration files per backend, applied in list order; a resource lists those of the backends it supports.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct MigrationsSection {
    pub sqlite: Option<Vec<String>>,
    pub postgres: Option<Vec<String>>,
    pub mysql: Option<Vec<String>>,
    pub mariadb: Option<Vec<String>>,
}

impl MigrationsSection {
    /// The list for `backend` (`Storage::backend`), None when the resource has none for it.
    pub(crate) fn of(&self, backend: &str) -> Option<&[String]> {
        match backend {
            "sqlite" => self.sqlite.as_deref(),
            "postgres" => self.postgres.as_deref(),
            "mysql" => self.mysql.as_deref(),
            "mariadb" => self.mariadb.as_deref(),
            _ => None,
        }
    }
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ClientSection {
    /// Files, and folders (`"ui/"`) that stand for every file under them. The start resolves the folders, so what a
    /// client downloads is still an explicit list.
    #[serde(default)]
    pub files: Vec<String>,
    /// The HUD page (ADR 0123): an `.html` page among the files, on every player's screen while the resource runs.
    pub hud: Option<String>,
    /// The HUD page draws the chat in place of the client's (ADR 0123); needs `hud`.
    #[serde(default)]
    pub chat: bool,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ServerSection {
    pub scripts: Vec<String>,
    /// Global function names this resource exposes to others. Resolved
    /// to live globals right after the scripts run; a declared-but-missing name is
    /// a fail-closed start error. Empty by default.
    #[serde(default)]
    pub exports: Vec<String>,
    /// Resources that must be running before this one starts: drives the topological start order; a missing or failed
    /// dependency fails the dependent explicitly.
    #[serde(default)]
    pub dependencies: Vec<String>,
    /// Events this resource raises for others, by their short names (ADR 0129).
    #[serde(default)]
    pub events: Vec<String>,
    /// Rights the resource checks, by their short names; roles name them `"<resource>:<right>"` (ADR 0132).
    #[serde(default)]
    pub rights: Vec<String>,
}

/// The longest short name of an event a resource declares.
pub(crate) const MAX_EVENT_NAME: usize = 32;

/// Whether `name` is the short name of a declared event: `[a-z0-9_]`, 1..=MAX_EVENT_NAME bytes.
pub(crate) fn event_name_ok(name: &str) -> bool {
    (1..=MAX_EVENT_NAME).contains(&name.len())
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
}

/// Parses and validates manifest text. Directory-name agreement is checked by `load`.
pub(crate) fn parse(text: &str) -> Result<Manifest, ResourceError> {
    let manifest: Manifest = toml::from_str(text).map_err(|e| ResourceError::Manifest(format!("parse error: {e}")))?;
    if manifest.name.is_empty() {
        return Err(ResourceError::Manifest("resource name must not be empty".into()));
    }
    if !ALLOWED_TYPES.contains(&manifest.kind.as_str()) {
        return Err(ResourceError::Manifest(format!(
            "unsupported resource type '{}' (allowed: {})",
            manifest.kind,
            ALLOWED_TYPES.join(", ")
        )));
    }
    if manifest.server.scripts.is_empty() {
        return Err(ResourceError::Manifest("[server].scripts must not be empty".into()));
    }
    for script in &manifest.server.scripts {
        if !is_safe_relative(script) {
            return Err(ResourceError::Manifest(format!(
                "script path '{script}' must be a plain relative path inside the resource"
            )));
        }
    }
    if !manifest.client.files.is_empty() && !resource_name_str_ok(&manifest.name) {
        return Err(ResourceError::Manifest(format!(
            "a resource with client files needs a name of [a-z0-9_-], 1..31 bytes, not '{}'",
            manifest.name
        )));
    }
    for (i, file) in manifest.client.files.iter().enumerate() {
        if let Some(folder) = file.strip_suffix('/') {
            if !client_folder_str_ok(folder) {
                return Err(ResourceError::Manifest(format!(
                    "client folder '{file}' must be a relative path of [a-z0-9_.-] segments, up to 95 bytes"
                )));
            }
        } else if !client_path_str_ok(file) {
            return Err(ResourceError::Manifest(format!(
                "client file '{file}' must be a relative path of [a-z0-9_.-] segments, 1..95 bytes, with an allowed \
                 extension"
            )));
        }
        if manifest.client.files[..i].contains(file) {
            return Err(ResourceError::Manifest(format!(
                "client file '{file}' is listed more than once"
            )));
        }
    }
    if manifest.client.files.len() > MAX_CLIENT_FILES {
        return Err(ResourceError::Manifest(format!(
            "[client].files takes at most {MAX_CLIENT_FILES} files"
        )));
    }
    if !manifest.models.is_empty() && !resource_name_str_ok(&manifest.name) {
        return Err(ResourceError::Manifest(format!(
            "a resource with [models] needs a name of [a-z0-9_-], 1..31 bytes, not '{}'",
            manifest.name
        )));
    }
    if manifest.models.len() > MAX_RESOURCE_MODELS {
        return Err(ResourceError::Manifest(format!(
            "[models] takes at most {MAX_RESOURCE_MODELS} models"
        )));
    }
    for (name, model) in &manifest.models {
        if !resource_name_str_ok(name) {
            return Err(ResourceError::Manifest(format!(
                "model '{name}' needs a name of [a-z0-9_-], 1..31 bytes"
            )));
        }
        // The Studio names it `model:<resource>/<model>`, which a catalog key holds in 64 bytes.
        if manifest.name.len() + name.len() > MAX_MODEL_KEY_NAMES {
            return Err(ResourceError::Manifest(format!(
                "model '{name}': the resource and model names together take up to {MAX_MODEL_KEY_NAMES} bytes"
            )));
        }
        for file in std::iter::once(&model.mesh).chain(&model.collision) {
            if !is_safe_relative(file) {
                return Err(ResourceError::Manifest(format!(
                    "model '{name}': path '{file}' must be a plain relative path inside the resource"
                )));
            }
        }
    }
    if !manifest.textures.is_empty() && !resource_name_str_ok(&manifest.name) {
        return Err(ResourceError::Manifest(format!(
            "a resource with [textures] needs a name of [a-z0-9_-], 1..31 bytes, not '{}'",
            manifest.name
        )));
    }
    if manifest.textures.len() > MAX_RESOURCE_TEXTURES {
        return Err(ResourceError::Manifest(format!(
            "[textures] takes at most {MAX_RESOURCE_TEXTURES} textures"
        )));
    }
    for (name, texture) in &manifest.textures {
        if !resource_name_str_ok(name) {
            return Err(ResourceError::Manifest(format!(
                "texture '{name}' needs a name of [a-z0-9_-], 1..31 bytes"
            )));
        }
        if !texture_pattern_str_ok(&texture.texture) {
            return Err(ResourceError::Manifest(format!(
                "texture '{name}': '{}' must be the game's texture name of [a-z0-9_-], or a pattern of one with * and ?, \
                 1..63 bytes, without T_ and _BC",
                texture.texture
            )));
        }
        // A client asks for a screen by how near an entity of its model stands.
        if texture.model.is_none() && texture.screen.is_some() {
            return Err(ResourceError::Manifest(format!(
                "texture '{name}': a screen needs the model whose entities draw it"
            )));
        }
        match (&texture.image, &texture.screen) {
            (Some(image), None) if !is_safe_relative(image) => {
                return Err(ResourceError::Manifest(format!(
                    "texture '{name}': path '{image}' must be a plain relative path inside the resource"
                )));
            }
            (None, Some(screen)) if !manifest.screens.contains_key(screen) => {
                return Err(ResourceError::Manifest(format!(
                    "texture '{name}': '{screen}' is no screen of the resource's [screens]"
                )));
            }
            (Some(_), None) | (None, Some(_)) => {}
            _ => {
                return Err(ResourceError::Manifest(format!(
                    "texture '{name}' needs either an image or a screen"
                )));
            }
        }
    }
    if !manifest.clothes.is_empty() && !resource_name_str_ok(&manifest.name) {
        return Err(ResourceError::Manifest(format!(
            "a resource with [clothes] needs a name of [a-z0-9_-], 1..31 bytes, not '{}'",
            manifest.name
        )));
    }
    if manifest.clothes.len() > MAX_RESOURCE_ITEMS {
        return Err(ResourceError::Manifest(format!(
            "[clothes] takes at most {MAX_RESOURCE_ITEMS} items"
        )));
    }
    for (name, item) in &manifest.clothes {
        if !resource_name_str_ok(name) {
            return Err(ResourceError::Manifest(format!(
                "clothing item '{name}' needs a name of [a-z0-9_-], 1..31 bytes"
            )));
        }
        if crate::clothing::slot_number(&item.slot).is_none() {
            return Err(ResourceError::Manifest(format!(
                "clothing item '{name}': '{}' is no body slot: one of {}",
                item.slot,
                crate::clothing::SLOT_NAMES.join(", ")
            )));
        }
        if !is_safe_relative(&item.mesh) {
            return Err(ResourceError::Manifest(format!(
                "clothing item '{name}': path '{}' must be a plain relative path inside the resource",
                item.mesh
            )));
        }
    }
    if !manifest.images.is_empty() && !resource_name_str_ok(&manifest.name) {
        return Err(ResourceError::Manifest(format!(
            "a resource with [images] needs a name of [a-z0-9_-], 1..31 bytes, not '{}'",
            manifest.name
        )));
    }
    if manifest.images.len() > MAX_RESOURCE_IMAGES {
        return Err(ResourceError::Manifest(format!(
            "[images] takes at most {MAX_RESOURCE_IMAGES} images"
        )));
    }
    for (name, image) in &manifest.images {
        if !resource_name_str_ok(name) {
            return Err(ResourceError::Manifest(format!(
                "image '{name}' needs a name of [a-z0-9_-], 1..31 bytes"
            )));
        }
        if !is_safe_relative(&image.file) {
            return Err(ResourceError::Manifest(format!(
                "image '{name}': path '{}' must be a plain relative path inside the resource",
                image.file
            )));
        }
    }
    if !manifest.screens.is_empty() && !resource_name_str_ok(&manifest.name) {
        return Err(ResourceError::Manifest(format!(
            "a resource with [screens] needs a name of [a-z0-9_-], 1..31 bytes, not '{}'",
            manifest.name
        )));
    }
    if manifest.screens.len() > MAX_RESOURCE_SCREENS {
        return Err(ResourceError::Manifest(format!(
            "[screens] takes at most {MAX_RESOURCE_SCREENS} screens"
        )));
    }
    for (name, screen) in &manifest.screens {
        if !resource_name_str_ok(name) {
            return Err(ResourceError::Manifest(format!(
                "screen '{name}' needs a name of [a-z0-9_-], 1..31 bytes"
            )));
        }
        // `set_texture` names an image or a screen by its name alone.
        if manifest.images.contains_key(name) {
            return Err(ResourceError::Manifest(format!(
                "screen '{name}' has the name of an image of the resource"
            )));
        }
        match (&screen.page, screen.camera) {
            (Some(page), false) if !client_path_str_ok(page) || !page.ends_with(".html") => {
                return Err(ResourceError::Manifest(format!(
                    "screen '{name}': page '{page}' must be an .html client file of the resource"
                )));
            }
            (Some(_), false) | (None, true) => {}
            _ => {
                return Err(ResourceError::Manifest(format!(
                    "screen '{name}' needs either a page or camera = true"
                )));
            }
        }
        for (what, size) in [("width", screen.width), ("height", screen.height)] {
            if !(1..=MAX_SCREEN_SIZE).contains(&size) {
                return Err(ResourceError::Manifest(format!(
                    "screen '{name}': {what} {size} must be 1..{MAX_SCREEN_SIZE} pixels"
                )));
            }
        }
    }
    if !manifest.animations.is_empty() && !resource_name_str_ok(&manifest.name) {
        return Err(ResourceError::Manifest(format!(
            "a resource with [animations] needs a name of [a-z0-9_-], 1..31 bytes, not '{}'",
            manifest.name
        )));
    }
    if manifest.animations.len() > MAX_RESOURCE_ANIMATION_BLOCKS {
        return Err(ResourceError::Manifest(format!(
            "[animations] takes at most {MAX_RESOURCE_ANIMATION_BLOCKS} blocks"
        )));
    }
    for (name, block) in &manifest.animations {
        // Scripts name the block `<resource>.<block>`, which travels in an animation's library field.
        if !resource_name_str_ok(name) || manifest.name.len() + 1 + name.len() > ANIM_NAME_LEN - 1 {
            return Err(ResourceError::Manifest(format!(
                "animation block '{name}' needs a name of [a-z0-9_-] that keeps '{}.{name}' within {} bytes",
                manifest.name,
                ANIM_NAME_LEN - 1
            )));
        }
        if !is_safe_relative(&block.file) {
            return Err(ResourceError::Manifest(format!(
                "animation block '{name}': path '{}' must be a plain relative path inside the resource",
                block.file
            )));
        }
    }
    if !manifest.effects.is_empty() && !resource_name_str_ok(&manifest.name) {
        return Err(ResourceError::Manifest(format!(
            "a resource with [effects] needs a name of [a-z0-9_-], 1..31 bytes, not '{}'",
            manifest.name
        )));
    }
    if manifest.effects.len() > MAX_RESOURCE_EFFECTS {
        return Err(ResourceError::Manifest(format!(
            "[effects] takes at most {MAX_RESOURCE_EFFECTS} effects"
        )));
    }
    for (name, effect) in &manifest.effects {
        if !resource_name_str_ok(name) {
            return Err(ResourceError::Manifest(format!(
                "effect '{name}' needs a name of [a-z0-9_-], 1..31 bytes"
            )));
        }
        let (properties, values) = effect.properties();
        let overlay_rule = effect
            .overlay
            .as_ref()
            .and_then(|o| EffectOverlay::error(o.rect(), o.tint()));
        if let Some(rule) = effect_properties_error(properties)
            .or_else(|| values.error())
            .or(overlay_rule)
        {
            return Err(ResourceError::Manifest(format!("effect '{name}': {rule}")));
        }
        if let Some(overlay) = &effect.overlay
            && !manifest.images.contains_key(&overlay.image)
        {
            return Err(ResourceError::Manifest(format!(
                "effect '{name}': overlay image '{}' is not in [images]",
                overlay.image
            )));
        }
        match (&effect.model, &effect.texture) {
            (_, Some(texture)) if !texture_pattern_str_ok(texture) => {
                return Err(ResourceError::Manifest(format!(
                    "effect '{name}': '{texture}' must be the game's texture name of [a-z0-9_-], or a pattern of one \
                     with * and ?, 1..63 bytes, without T_ and _BC"
                )));
            }
            (_, Some(_)) => {}
            (None, None) if effect.players.is_some() => {
                return Err(ResourceError::Manifest(format!(
                    "effect '{name}': players needs the texture of a game model"
                )));
            }
            (None, None) => {}
            (Some(_), None) => {
                return Err(ResourceError::Manifest(format!(
                    "effect '{name}': model needs the texture of the model"
                )));
            }
        }
    }
    for (i, name) in manifest.server.exports.iter().enumerate() {
        if name.is_empty() {
            return Err(ResourceError::Manifest("export name must not be empty".into()));
        }
        if manifest.server.exports[..i].contains(name) {
            return Err(ResourceError::Manifest(format!(
                "export '{name}' is declared more than once"
            )));
        }
    }
    for (i, dep) in manifest.server.dependencies.iter().enumerate() {
        if dep.is_empty() {
            return Err(ResourceError::Manifest("dependency name must not be empty".into()));
        }
        if *dep == manifest.name {
            return Err(ResourceError::Manifest(format!(
                "resource '{dep}' cannot depend on itself"
            )));
        }
        if manifest.server.dependencies[..i].contains(dep) {
            return Err(ResourceError::Manifest(format!(
                "dependency '{dep}' is listed more than once"
            )));
        }
    }
    for (i, event) in manifest.server.events.iter().enumerate() {
        if !event_name_ok(event) {
            return Err(ResourceError::Manifest(format!(
                "event '{event}' needs a name of [a-z0-9_], 1..{MAX_EVENT_NAME} bytes"
            )));
        }
        if manifest.server.events[..i].contains(event) {
            return Err(ResourceError::Manifest(format!(
                "event '{event}' is declared more than once"
            )));
        }
    }
    if !manifest.server.rights.is_empty() && !resource_name_str_ok(&manifest.name) {
        return Err(ResourceError::Manifest(format!(
            "a resource with [server] rights needs a name of [a-z0-9_-], 1..31 bytes, not '{}'",
            manifest.name
        )));
    }
    if manifest.server.rights.len() > crate::roles::MAX_RESOURCE_RIGHTS {
        return Err(ResourceError::Manifest(format!(
            "at most {} rights",
            crate::roles::MAX_RESOURCE_RIGHTS
        )));
    }
    for (i, right) in manifest.server.rights.iter().enumerate() {
        if !crate::roles::right_name_ok(right) {
            return Err(ResourceError::Manifest(format!(
                "right '{right}' needs a name of [a-z0-9_], 1..32 bytes"
            )));
        }
        if manifest.server.rights[..i].contains(right) {
            return Err(ResourceError::Manifest(format!(
                "right '{right}' is declared more than once"
            )));
        }
    }
    super::settings::check(&manifest.settings).map_err(ResourceError::Manifest)?;
    if let Some(storage) = &manifest.storage {
        // The name is the namespace's file name.
        if !resource_name_str_ok(&manifest.name) {
            return Err(ResourceError::Manifest(format!(
                "a resource with [storage] needs a name of [a-z0-9_-], 1..31 bytes, not '{}'",
                manifest.name
            )));
        }
        let lists = [
            ("sqlite", &storage.migrations.sqlite),
            ("postgres", &storage.migrations.postgres),
            ("mysql", &storage.migrations.mysql),
            ("mariadb", &storage.migrations.mariadb),
        ];
        if lists.iter().all(|(_, files)| files.is_none()) {
            return Err(ResourceError::Manifest(
                "[storage.migrations] needs a list for at least one of sqlite, postgres, mysql and mariadb".into(),
            ));
        }
        for (backend, files) in lists {
            let Some(files) = files else { continue };
            if files.is_empty() {
                return Err(ResourceError::Manifest(format!(
                    "[storage.migrations].{backend} must not be empty"
                )));
            }
            for (i, file) in files.iter().enumerate() {
                if !is_safe_relative(file) {
                    return Err(ResourceError::Manifest(format!(
                        "migration path '{file}' must be a plain relative path inside the resource"
                    )));
                }
                if files[..i].contains(file) {
                    return Err(ResourceError::Manifest(format!(
                        "migration '{file}' is listed more than once"
                    )));
                }
            }
        }
    }
    Ok(manifest)
}

/// Loads `resource.toml` from a resource directory. The manifest name must match
/// the directory name — a mismatch is almost certainly a copy-paste bug.
pub(crate) fn load(dir: &Path) -> Result<Manifest, ResourceError> {
    let failed = |e: &dyn std::fmt::Display| ResourceError::Io(format!("{}: {e}", dir.join("resource.toml").display()));
    let path = super::files::file(dir, "resource.toml").map_err(|e| failed(&e))?;
    let text = std::fs::read_to_string(&path).map_err(|e| failed(&e))?;
    let manifest = parse(&text)?;
    let dir_name = dir
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_default();
    if manifest.name != dir_name {
        return Err(ResourceError::Manifest(format!(
            "manifest name '{}' does not match resource directory '{dir_name}'",
            manifest.name
        )));
    }
    Ok(manifest)
}

/// A folder of client files without its trailing `/`: the segments of a client file path, with no extension to check.
fn client_folder_str_ok(folder: &str) -> bool {
    (1..CLIENT_PATH_LEN).contains(&folder.len())
        && folder.split('/').all(|seg| {
            !seg.is_empty()
                && seg != "."
                && seg != ".."
                && seg
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'_' | b'.' | b'-'))
        })
}

/// No absolute paths, no `..`, no drive/root prefixes — scripts stay inside the resource dir.
fn is_safe_relative(path: &str) -> bool {
    let p = Path::new(path);
    !path.is_empty() && p.components().all(|c| matches!(c, Component::Normal(_)))
}
