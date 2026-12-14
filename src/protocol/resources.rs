//! Resource packets: client files and views (docs/protocol/resources.md).

use super::*;

const PKT_RESOURCE_FILES: u8 = 0x96;

const PKT_RESOURCE_REMOVE: u8 = 0x97;

const PKT_VIEW_OPEN: u8 = 0x98;

const PKT_VIEW_CLOSE: u8 = 0x99;

const PKT_VIEW_DATA: u8 = 0x9A;

const PKT_VIEW_STATUS: u8 = 0x9B;

const PKT_VIEW_ACTION: u8 = 0x9C;

const PKT_RESOURCE_MODELS: u8 = 0xB4;

const PKT_RESOURCE_TEXTURES: u8 = 0xB5;
const PKT_RESOURCE_CLOTHES: u8 = 0xB8;

const PKT_RESOURCE_IMAGES: u8 = 0xBA;

const PKT_RESOURCE_ANIMATIONS: u8 = 0xBB;

const PKT_RESOURCE_LOOKS: u8 = 0xC1;

const PKT_RESOURCE_SCREENS: u8 = 0xC3;

const PKT_SCREEN_DATA: u8 = 0xC4;

const PKT_SCREEN_CAMERA: u8 = 0xCA;

const PKT_RESOURCE_EFFECTS: u8 = 0xCB;

const PKT_EFFECT_VALUES: u8 = 0xCC;

const PKT_RESOURCE_HUD: u8 = 0xCF;

const PKT_HUD_DATA: u8 = 0xD0;

/// Bytes of a resource name with a client part, NUL-padded.
pub const RESOURCE_NAME_LEN: usize = 32;

/// Bytes of a client file path inside its resource, NUL-padded.
pub const CLIENT_PATH_LEN: usize = 96;

/// A client file's SHA-256.
pub const CLIENT_FILE_HASH_LEN: usize = 32;

pub const MAX_CLIENT_FILES: usize = 4096;

pub const MAX_CLIENT_FILE_SIZE: u32 = 4 * 1024 * 1024;

/// An image file (ADR 0074) holds a 2048 x 2048 image with all its mips.
pub const MAX_IMAGE_FILE_SIZE: u32 = 8 * 1024 * 1024;

/// An audio file holds a whole music track.
pub const MAX_AUDIO_FILE_SIZE: u32 = 16 * 1024 * 1024;

/// The largest client file at `path`: an image or audio file may be larger than the rest.
pub fn client_file_size_limit(path: &str) -> u32 {
    if path.ends_with(".image") {
        MAX_IMAGE_FILE_SIZE
    } else if client_audio_path_str_ok(path) {
        MAX_AUDIO_FILE_SIZE
    } else {
        MAX_CLIENT_FILE_SIZE
    }
}

pub const MAX_CLIENT_RESOURCE_SIZE: u64 = 256 * 1024 * 1024;

/// Running resources with client files: a client holds the manifests of this many at once.
pub const MAX_RUNNING_CLIENT_RESOURCES: usize = 64;

/// Client files of every running resource together.
pub const MAX_RUNNING_CLIENT_FILES: usize = 16384;

pub const MAX_RUNNING_CLIENT_SIZE: u64 = 1024 * 1024 * 1024;

/// One manifest entry: path, size, hash.
pub const CLIENT_FILE_ENTRY_LEN: usize = CLIENT_PATH_LEN + 4 + CLIENT_FILE_HASH_LEN;

/// The model numbers resource models take, as inclusive ranges: numbers no model of the game holds, apart from the ids
/// clients use themselves.
pub const RESOURCE_MODEL_NUMBERS: &[(u16, u16)] = &[
    (1194, 1206),
    (1326, 1326),
    (1573, 1573),
    (1699, 1699),
    (2883, 2884),
    (3136, 3166),
    (3176, 3177),
    (3179, 3186),
    (3188, 3192),
    (3194, 3213),
    (3215, 3220),
    (3222, 3240),
    (3245, 3245),
    (3247, 3248),
    (3251, 3251),
    (3254, 3254),
    (3266, 3266),
    (3348, 3349),
    (3416, 3416),
    (3429, 3429),
    (3610, 3611),
    (3784, 3784),
    (3870, 3871),
    (3883, 3883),
    (3889, 3889),
    (3974, 3974),
    (4542, 4549),
    (4763, 4805),
    (5085, 5085),
    (5090, 5104),
    (5376, 5389),
    (5683, 5702),
    (6011, 6034),
    (6254, 6254),
    (6258, 6279),
    (6348, 6348),
    (6526, 6862),
    (7393, 7414),
    (7974, 7977),
    (9194, 9204),
    (9268, 9268),
    (9479, 9481),
    (10311, 10314),
    (10745, 10749),
    (11418, 11419),
    (11682, 12799),
    (13564, 13589),
    (13668, 13671),
    (13891, 14382),
    (14529, 14529),
    (14555, 14555),
    (14557, 14557),
    (14644, 14649),
    (14658, 14659),
    (14696, 14698),
    (14729, 14734),
    (14766, 14769),
    (14857, 14857),
    (14884, 14884),
    (14899, 14899),
    (14904, 15024),
    (15065, 15999),
    (16791, 16999),
    (17475, 17499),
    (17975, 17975),
    (17977, 17977),
    (17979, 17999),
    (18037, 18037),
    (18103, 18103),
    (18106, 18108),
    (18110, 18111),
    (18113, 18199),
];

/// Whether resource models may take `model`.
pub fn resource_model_number_ok(model: u16) -> bool {
    RESOURCE_MODEL_NUMBERS
        .iter()
        .any(|&(first, last)| (first..=last).contains(&model))
}

/// A `ResourceModels` base up to this number is a skin of the game: the model is a ped model (ADR 0080).
pub const MAX_PED_BASE: u16 = 311;

/// Models of one resource run, announced in `ResourceModels` parts.
pub const MAX_RESOURCE_MODELS: usize = 1024;

/// One `ResourceModels` entry: model number, base model, index of its model file in the run's manifest, the game model
/// it replaces (0: none).
pub const RESOURCE_MODEL_ENTRY_LEN: usize = 8;

pub const RESOURCE_MODELS_PER_PACKET: usize = 128;

pub const RESOURCE_MODELS_BODY_LEN: usize = RESOURCE_MODELS_PER_PACKET * RESOURCE_MODEL_ENTRY_LEN;

/// Textures of the game's models one resource run retextures (ADR 0082), announced in `ResourceTextures` parts.
pub const MAX_RESOURCE_TEXTURES: usize = 1024;

/// Textures of the game's models the running resources retexture together: their `ResourceTextures` parts, with the
/// manifests and `ResourceModels` parts, fit the reliable lane of a newcomer.
pub const MAX_RUNNING_RESOURCE_TEXTURES: usize = 2048;

/// Bytes of a texture name, NUL-padded: `[a-z0-9_-]`, 1..63.
pub const TEXTURE_NAME_LEN: usize = 64;

/// The entries of one `ResourceTextures` part back to back, zeros after them: room for 16 of the longest names, about
/// 50 of the usual ones.
pub const RESOURCE_TEXTURES_BODY_LEN: usize = 1088;

/// Bytes of a `ResourceTextures` entry for the texture `texture`: the game model, the index of its image in the run's
/// manifest, the length of the name and the name.
pub fn resource_texture_entry_len(texture: &str) -> usize {
    5 + texture.len()
}

/// Bytes of each bit set of `ResourceLooks`: a bit for every model and every texture a run may announce.
pub const RESOURCE_LOOKS_BITS_LEN: usize = MAX_RESOURCE_MODELS / 8;
const _: () = assert!(MAX_RESOURCE_TEXTURES / 8 == RESOURCE_LOOKS_BITS_LEN);

/// Bytes of the effect bits of `ResourceLooks`: a bit for every effect a run may announce.
pub const RESOURCE_LOOKS_EFFECT_BITS_LEN: usize = MAX_RESOURCE_EFFECTS / 8;

/// Effects one start declares (ADR 0107).
pub const MAX_RESOURCE_EFFECTS: usize = 256;

/// Effects the running resources declare together: their `ResourceEffects` parts, with the manifests and the other
/// parts of each start, fit the reliable lane of a newcomer.
pub const MAX_RUNNING_RESOURCE_EFFECTS: usize = 1024;

/// The bit of each property an effect declares, in `ResourceEffects` and in the order of `EFFECT_PROPERTY_NAMES`.
pub const EFFECT_TINT: u8 = 0x01;

pub const EFFECT_GLOW: u8 = 0x02;

pub const EFFECT_OPACITY: u8 = 0x04;

pub const EFFECT_SCROLL: u8 = 0x08;

pub const EFFECT_UV_SCALE: u8 = 0x10;

pub const EFFECT_UV_OFFSET: u8 = 0x20;

/// An image drawn over a part of the surface's texture (`EffectOverlay`): only a manifest declares it, and a script
/// cannot change it.
pub const EFFECT_OVERLAY: u8 = 0x40;

/// Each property's bit and its name in a manifest and a script.
pub const EFFECT_PROPERTY_NAMES: [(u8, &str); 7] = [
    (EFFECT_TINT, "tint"),
    (EFFECT_GLOW, "glow"),
    (EFFECT_OPACITY, "opacity"),
    (EFFECT_SCROLL, "scroll"),
    (EFFECT_UV_SCALE, "uv_scale"),
    (EFFECT_UV_OFFSET, "uv_offset"),
    (EFFECT_OVERLAY, "overlay"),
];

const EFFECT_PROPERTIES: u8 = 0x7F;

/// The largest red, green and blue of a tint: it brightens a surface up to this many times.
pub const MAX_EFFECT_TINT: f32 = 10.0;

pub const MAX_EFFECT_GLOW_STRENGTH: f32 = 100.0;

/// The fastest scroll along U or V, in texture coordinates per second.
pub const MAX_EFFECT_SCROLL: f32 = 100.0;

pub const MIN_EFFECT_UV_SCALE: f32 = 0.01;

pub const MAX_EFFECT_UV_SCALE: f32 = 100.0;

pub const MAX_EFFECT_UV_OFFSET: f32 = 100.0;

/// The longest change of an effect's values (`EffectValues.duration_ms`).
pub const MAX_EFFECT_CHANGE_MS: u32 = 600_000;

/// The values of an effect's properties (ADR 0107). A property the effect does not declare keeps its default.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EffectValues {
    /// Multiplies the surface's color and alpha.
    pub tint: [f32; 4],
    /// The color the surface emits, times the surface's own color and `glow_strength`.
    pub glow: [f32; 3],
    pub glow_strength: f32,
    pub opacity: f32,
    /// Texture coordinates per second along U and V.
    pub scroll: [f32; 2],
    pub uv_scale: f32,
    pub uv_offset: [f32; 2],
}

impl Default for EffectValues {
    fn default() -> Self {
        Self {
            tint: [1.0; 4],
            glow: [1.0; 3],
            glow_strength: 1.0,
            opacity: 1.0,
            scroll: [0.0; 2],
            uv_scale: 1.0,
            uv_offset: [0.0; 2],
        }
    }
}

/// Bytes of `EffectValues` on the wire: 14 little-endian f32 in the order of its fields.
pub const EFFECT_VALUES_LEN: usize = 56;

/// The values of an effect that move apart, in the order of `EffectValues`: tint, glow, glow_strength, opacity, scroll,
/// uv_scale and uv_offset.
pub const EFFECT_VALUE_FIELDS: usize = 7;

impl EffectValues {
    /// The rule a value breaks, as a script or a manifest is told; None when every value is within its range.
    pub fn error(&self) -> Option<&'static str> {
        let within = |v: f32, lo: f32, hi: f32| v.is_finite() && (lo..=hi).contains(&v);
        if !self.tint[..3].iter().all(|&v| within(v, 0.0, MAX_EFFECT_TINT)) || !within(self.tint[3], 0.0, 1.0) {
            return Some("tint is red, green and blue of 0..10 and alpha of 0..1");
        }
        if !self.glow.iter().all(|&v| within(v, 0.0, 1.0)) {
            return Some("a glow's color is red, green and blue of 0..1");
        }
        if !within(self.glow_strength, 0.0, MAX_EFFECT_GLOW_STRENGTH) {
            return Some("a glow's strength is 0..100");
        }
        if !within(self.opacity, 0.0, 1.0) {
            return Some("opacity is 0..1");
        }
        if !self
            .scroll
            .iter()
            .all(|&v| within(v, -MAX_EFFECT_SCROLL, MAX_EFFECT_SCROLL))
        {
            return Some("scroll is -100..100 texture coordinates per second along U and V");
        }
        if !within(self.uv_scale, MIN_EFFECT_UV_SCALE, MAX_EFFECT_UV_SCALE) {
            return Some("uv_scale is 0.01..100");
        }
        if !self
            .uv_offset
            .iter()
            .all(|&v| within(v, -MAX_EFFECT_UV_OFFSET, MAX_EFFECT_UV_OFFSET))
        {
            return Some("uv_offset is -100..100 along U and V");
        }
        None
    }

    fn floats(&self) -> [f32; EFFECT_VALUES_LEN / 4] {
        let v = self;
        [
            v.tint[0],
            v.tint[1],
            v.tint[2],
            v.tint[3],
            v.glow[0],
            v.glow[1],
            v.glow[2],
            v.glow_strength,
            v.opacity,
            v.scroll[0],
            v.scroll[1],
            v.uv_scale,
            v.uv_offset[0],
            v.uv_offset[1],
        ]
    }

    /// The values as the wire carries them.
    pub fn to_bytes(&self) -> [u8; EFFECT_VALUES_LEN] {
        let mut out = [0u8; EFFECT_VALUES_LEN];
        for (i, f) in self.floats().iter().enumerate() {
            out[i * 4..i * 4 + 4].copy_from_slice(&f.to_le_bytes());
        }
        out
    }

    /// The values the wire carries; None when one breaks its range.
    pub fn from_bytes(bytes: &[u8; EFFECT_VALUES_LEN]) -> Option<Self> {
        let f = |i: usize| f32::from_le_bytes([bytes[i * 4], bytes[i * 4 + 1], bytes[i * 4 + 2], bytes[i * 4 + 3]]);
        let v = Self {
            tint: [f(0), f(1), f(2), f(3)],
            glow: [f(4), f(5), f(6)],
            glow_strength: f(7),
            opacity: f(8),
            scroll: [f(9), f(10)],
            uv_scale: f(11),
            uv_offset: [f(12), f(13)],
        };
        v.error().is_none().then_some(v)
    }
}

/// Bytes of an `EffectOverlay` on the wire: the image number, then 7 little-endian f32, the rectangle and the tint.
pub const EFFECT_OVERLAY_LEN: usize = 30;

/// The overlay of an effect (ADR 0107): image `image` of the start's `ResourceImages` drawn over the rectangle `rect` of
/// the surface's texture, `[x, y, width, height]` as shares of the texture's width and height from its top left corner,
/// and the texture times `tint` around it. The image's alpha decides where the texture shows through.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EffectOverlay {
    pub image: u16,
    pub rect: [f32; 4],
    pub tint: [f32; 3],
}

impl EffectOverlay {
    /// The rectangle of a whole texture: the default of a manifest.
    pub const WHOLE: [f32; 4] = [0.0, 0.0, 1.0, 1.0];

    pub const NO_TINT: [f32; 3] = [1.0; 3];

    /// The rule the rectangle or the tint breaks, as a manifest is told; None when both are within their ranges.
    pub fn error(rect: [f32; 4], tint: [f32; 3]) -> Option<&'static str> {
        let within = |v: f32, lo: f32, hi: f32| v.is_finite() && (lo..=hi).contains(&v);
        if !within(rect[0], 0.0, 1.0) || !within(rect[1], 0.0, 1.0) {
            return Some("an overlay's rect starts at x and y of 0..1");
        }
        if !within(rect[2], 0.0, 1.0) || !within(rect[3], 0.0, 1.0) || rect[2] == 0.0 || rect[3] == 0.0 {
            return Some("an overlay's rect has a width and a height above 0, up to 1");
        }
        if !tint.iter().all(|&v| within(v, 0.0, 1.0)) {
            return Some("an overlay's tint is red, green and blue of 0..1");
        }
        None
    }

    fn put(&self, out: &mut Vec<u8>) {
        out.extend_from_slice(&self.image.to_le_bytes());
        for f in self.rect.iter().chain(&self.tint) {
            out.extend_from_slice(&f.to_le_bytes());
        }
    }

    // None when the image number is 0 or a value breaks its range.
    fn from_bytes(bytes: &[u8; EFFECT_OVERLAY_LEN]) -> Option<Self> {
        let f = |i: usize| {
            let at = 2 + i * 4;
            f32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]])
        };
        let overlay = Self {
            image: u16::from_le_bytes([bytes[0], bytes[1]]),
            rect: [f(0), f(1), f(2), f(3)],
            tint: [f(4), f(5), f(6)],
        };
        (super::resource_image_number_ok(overlay.image) && Self::error(overlay.rect, overlay.tint).is_none())
            .then_some(overlay)
    }
}

/// Why no material of the game draws an effect that declares `properties` (ADR 0107); None when one does. A scrolling
/// surface has no glow, opacity or offset, and an effect declares at least one property.
pub fn effect_properties_error(properties: u8) -> Option<&'static str> {
    if properties & !EFFECT_PROPERTIES != 0 {
        return Some("an effect's properties are tint, glow, opacity, scroll, uv_scale, uv_offset and overlay");
    }
    if properties == 0 {
        return Some("an effect declares at least one of tint, glow, opacity, scroll, uv_scale, uv_offset and overlay");
    }
    if properties & EFFECT_SCROLL != 0 && properties & (EFFECT_GLOW | EFFECT_OPACITY | EFFECT_UV_OFFSET) != 0 {
        return Some("scroll draws with no glow, opacity or uv_offset: no material of the game draws them together");
    }
    None
}

/// The entries of one `ResourceEffects` part back to back, zeros after them: room for 8 effects of the longest texture
/// names, 7 with an overlay, 17 without a name or an overlay.
pub const RESOURCE_EFFECTS_BODY_LEN: usize = 1088;

/// Bytes of a `ResourceEffects` entry whose game model's texture is `texture` (empty for an effect of no game model):
/// the effect number, the game model, the properties, the values, the overlay of an effect that declares one, the
/// length of the name and the name.
pub fn resource_effect_entry_len(texture: &str, overlay: bool) -> usize {
    6 + EFFECT_VALUES_LEN + if overlay { EFFECT_OVERLAY_LEN } else { 0 } + texture.len()
}

/// One `ResourceEffects` entry.
#[derive(Debug, Clone, PartialEq)]
pub struct ResourceEffectEntry {
    pub effect: u16,
    /// The game model whose texture `texture` draws the effect; 0 for none.
    pub model: u16,
    pub texture: String,
    /// Holds `EFFECT_OVERLAY` exactly when `overlay` is Some.
    pub properties: u8,
    pub values: EffectValues,
    pub overlay: Option<EffectOverlay>,
}

/// Writes one `ResourceEffects` entry; `model` 0 for every model of the game, `texture` follows `texture_pattern_str_ok`,
/// or is empty with `model` 0 for an effect of no game model's texture.
pub fn put_resource_effect_entry(out: &mut Vec<u8>, e: &ResourceEffectEntry) {
    out.extend_from_slice(&e.effect.to_le_bytes());
    out.extend_from_slice(&e.model.to_le_bytes());
    out.push(e.properties);
    out.extend_from_slice(&e.values.to_bytes());
    if let Some(overlay) = &e.overlay {
        overlay.put(out);
    }
    // < TEXTURE_NAME_LEN by texture_pattern_str_ok.
    out.push(e.texture.len() as u8);
    out.extend_from_slice(e.texture.as_bytes());
}

/// The entries of a `ResourceEffects` body: None when `count` entries do not parse, an entry breaks a rule, a number
/// comes twice or a byte after the last is not zero.
pub fn resource_effect_entries(count: u8, body: &[u8]) -> Option<Vec<ResourceEffectEntry>> {
    let mut out: Vec<ResourceEffectEntry> = Vec::with_capacity(usize::from(count));
    let mut at = 0;
    for _ in 0..count {
        let head = body.get(at..at + 5 + EFFECT_VALUES_LEN)?;
        let properties = head[4];
        let mut len_at = at + 5 + EFFECT_VALUES_LEN;
        let overlay = if properties & EFFECT_OVERLAY != 0 {
            let bytes = body.get(len_at..len_at + EFFECT_OVERLAY_LEN)?;
            len_at += EFFECT_OVERLAY_LEN;
            Some(EffectOverlay::from_bytes(bytes.try_into().ok()?)?)
        } else {
            None
        };
        let len = usize::from(*body.get(len_at)?);
        let name_at = len_at + 1;
        let texture = std::str::from_utf8(body.get(name_at..name_at + len)?).ok()?;
        let entry = ResourceEffectEntry {
            effect: u16::from_le_bytes([head[0], head[1]]),
            model: u16::from_le_bytes([head[2], head[3]]),
            properties,
            values: EffectValues::from_bytes(head[5..5 + EFFECT_VALUES_LEN].try_into().ok()?)?,
            overlay,
            texture: texture.to_string(),
        };
        let target_ok = (entry.model == 0 && entry.texture.is_empty())
            || (game_model_number_ok(entry.model) && texture_pattern_str_ok(&entry.texture));
        if entry.effect == 0
            || !target_ok
            || effect_properties_error(entry.properties).is_some()
            || out.iter().any(|o| o.effect == entry.effect)
        {
            return None;
        }
        out.push(entry);
        at = name_at + len;
    }
    body[at..].iter().all(|&b| b == 0).then_some(out)
}

/// One `ResourceClothes` entry: the item number, its slot, a zero byte and the index of its file in the run's manifest.
pub const RESOURCE_CLOTHING_ENTRY_LEN: usize = 6;

pub const RESOURCE_CLOTHES_PER_PACKET: usize = 128;

pub const RESOURCE_CLOTHES_BODY_LEN: usize = RESOURCE_CLOTHES_PER_PACKET * RESOURCE_CLOTHING_ENTRY_LEN;

/// Images one start declares for entity textures (ADR 0087).
pub const MAX_RESOURCE_IMAGES: usize = 1024;

/// Images of entity textures the running resources declare together: their `ResourceImages` parts, with the manifests
/// and the other parts of each start, fit the reliable lane of a newcomer.
pub const MAX_RUNNING_RESOURCE_IMAGES: usize = 4096;

/// One `ResourceImages` entry: the image number and the index of its file in the run's manifest.
pub const RESOURCE_IMAGE_ENTRY_LEN: usize = 4;

pub const RESOURCE_IMAGES_PER_PACKET: usize = 256;

pub const RESOURCE_IMAGES_BODY_LEN: usize = RESOURCE_IMAGES_PER_PACKET * RESOURCE_IMAGE_ENTRY_LEN;

/// Screens one start declares (ADR 0108).
pub const MAX_RESOURCE_SCREENS: usize = 32;

/// The largest width and height of a screen, in pixels.
pub const MAX_SCREEN_SIZE: u16 = 1024;

/// Topics of one screen whose latest snapshots the server keeps for its clients.
pub const MAX_SCREEN_TOPICS: usize = 8;

/// `ResourceScreens` entry `source`: the screen shows its page.
pub const SCREEN_PAGE: u8 = 0;

/// `ResourceScreens` entry `source`: the screen shows the view of its camera.
pub const SCREEN_CAMERA: u8 = 1;

/// One `ResourceScreens` entry: the screen number, its width and height, its source and its page.
pub const RESOURCE_SCREEN_ENTRY_LEN: usize = 7 + CLIENT_PATH_LEN;

pub const RESOURCE_SCREENS_PER_PACKET: usize = 10;

pub const RESOURCE_SCREENS_BODY_LEN: usize = RESOURCE_SCREENS_PER_PACKET * RESOURCE_SCREEN_ENTRY_LEN;

/// The narrowest and the widest field of view of a screen's camera, in degrees, and the one it has unless set.
pub const MIN_SCREEN_CAMERA_FOV: f32 = 1.0;

pub const MAX_SCREEN_CAMERA_FOV: f32 = 170.0;

pub const DEFAULT_SCREEN_CAMERA_FOV: f32 = 70.0;

/// Running resources with a HUD page (ADR 0123).
pub const MAX_HUD_PAGES: usize = 4;

/// Topics of a HUD page whose latest snapshots the server keeps for all players, and as many more of each player's own.
pub const MAX_HUD_TOPICS: usize = 8;

/// `ResourceHud` flag: the HUD page draws the chat in place of the client's.
pub const HUD_FLAG_CHAT: u8 = 0x01;

/// The bit of a `ResourceTextures` file that names screen `file & !TEXTURE_SCREEN` of the start's `ResourceScreens` in
/// place of an image file.
pub const TEXTURE_SCREEN: u16 = 0x8000;

/// Animation blocks the running resources declare together (ADR 0088), and so one start at most: the client's tables of
/// blocks and clips are shared with the game's own.
pub const MAX_RESOURCE_ANIMATION_BLOCKS: usize = 16;

/// Clips of the animation blocks of the running resources together.
pub const MAX_RUNNING_ANIMATION_CLIPS: usize = 512;

/// Clips one animation block holds at most.
pub const MAX_ANIMATION_BLOCK_CLIPS: usize = 256;

/// One `ResourceAnimations` entry: the block number, the index of its file in the run's manifest and its name.
pub const RESOURCE_ANIMATION_ENTRY_LEN: usize = 4 + RESOURCE_NAME_LEN;

pub const RESOURCE_ANIMATIONS_BODY_LEN: usize = MAX_RESOURCE_ANIMATION_BLOCKS * RESOURCE_ANIMATION_ENTRY_LEN;

/// The game keeps model numbers below this one.
pub const GAME_MODEL_LIMIT: u16 = 20000;

pub const VIEW_INPUT_NONE: u8 = 0;

pub const VIEW_INPUT_FULL: u8 = 1;

pub const VIEW_INPUT_REGIONS: u8 = 2;

/// `ViewOpen` flag: the view is the start's HUD page given the input (ADR 0123); `entry` names that page.
pub const VIEW_FLAG_HUD: u8 = 0x01;

/// `ViewOpen` flag, only with `VIEW_FLAG_HUD`: the HUD page is drawn where a view is while it has the input.
pub const VIEW_FLAG_VIEW_LAYER: u8 = 0x02;

/// Bytes of a snapshot topic or an action name, NUL-padded: `[a-z0-9_]`, 1..31.
pub const VIEW_NAME_LEN: usize = 32;

/// JSON bytes of one `ViewData` part; a snapshot takes up to `MAX_VIEW_DATA_PARTS` of them.
pub const VIEW_DATA_LEN: usize = 1024;

pub const MAX_VIEW_DATA_PARTS: usize = 16;

pub const VIEW_FIELDS_LEN: usize = 1024;

pub const MAX_VIEW_FIELDS: usize = 16;

pub const MAX_VIEW_FIELD_NAME_LEN: usize = 31;

pub const MAX_VIEW_TEXT_LEN: usize = 255;

/// `ViewOpen.origins`: the auth sites a view of a connection in PreAuth may `fetch`, newline-separated, NUL-padded; empty
/// for any other view. Each passes `web_origin_str_ok`.
pub const VIEW_ORIGINS_LEN: usize = 256;

pub const MAX_VIEW_ORIGINS: usize = 4;

/// Bytes of one origin.
pub const MAX_WEB_ORIGIN_LEN: usize = 63;

/// The tag of an action field's value.
pub const VIEW_FIELD_BOOLEAN: u8 = 0;

pub const VIEW_FIELD_NUMBER: u8 = 1;

pub const VIEW_FIELD_STRING: u8 = 2;

/// The value of one `ViewAction` field, as its tag says. A number is finite.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ViewFieldValue<'a> {
    Boolean(bool),
    Number(f64),
    String(&'a str),
}

/// The `count` fields of a `ViewAction` as (name, value), in the order they came, then only padding. None for more than
/// `MAX_VIEW_FIELDS`, a name of the wrong length or outside `[a-z0-9_]`, an unknown tag, a boolean other than 0 or 1, a
/// non-finite number, a string that is not UTF-8, a field past the buffer or a non-zero byte after the last field. Which
/// fields an action takes and their limits are its schema's.
pub fn read_view_fields(bytes: &[u8], count: u8) -> Option<Vec<(&str, ViewFieldValue<'_>)>> {
    if usize::from(count) > MAX_VIEW_FIELDS {
        return None;
    }
    let mut r = Reader::new(bytes);
    let mut out = Vec::with_capacity(usize::from(count));
    for _ in 0..count {
        let name_len = usize::from(r.u8()?);
        if !(1..=MAX_VIEW_FIELD_NAME_LEN).contains(&name_len) {
            return None;
        }
        let name = r.take(name_len)?;
        if !name
            .iter()
            .all(|&b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
        {
            return None;
        }
        let name = std::str::from_utf8(name).ok()?;
        let value = match r.u8()? {
            VIEW_FIELD_BOOLEAN => ViewFieldValue::Boolean(match r.u8()? {
                0 => false,
                1 => true,
                _ => return None,
            }),
            VIEW_FIELD_NUMBER => {
                ViewFieldValue::Number(Some(f64::from_le_bytes(r.array()?)).filter(|v| v.is_finite())?)
            }
            VIEW_FIELD_STRING => {
                let len = usize::from(r.u8()?);
                ViewFieldValue::String(std::str::from_utf8(r.take(len)?).ok()?)
            }
            _ => return None,
        };
        out.push((name, value));
    }
    r.rest().iter().all(|&b| b == 0).then_some(out)
}

/// Appends one `ViewAction` field as `read_view_fields` reads it (tests and the developer kit's virtual client write
/// actions with it).
pub fn put_view_field(out: &mut Vec<u8>, name: &str, value: ViewFieldValue) {
    let mut w = Writer(std::mem::take(out));
    w.u8(name.len() as u8);
    w.bytes(name.as_bytes());
    match value {
        ViewFieldValue::Boolean(b) => {
            w.u8(VIEW_FIELD_BOOLEAN);
            w.u8(u8::from(b));
        }
        ViewFieldValue::Number(v) => {
            w.u8(VIEW_FIELD_NUMBER);
            w.put(v);
        }
        ViewFieldValue::String(s) => {
            w.u8(VIEW_FIELD_STRING);
            w.u8(s.len() as u8);
            w.bytes(s.as_bytes());
        }
    }
    *out = w.finish();
}

pub const VIEW_STATUS_READY: u8 = 0;

pub const VIEW_STATUS_DOWNLOAD: u8 = 1;

pub const VIEW_STATUS_INTEGRITY: u8 = 2;

pub const VIEW_STATUS_UNAVAILABLE: u8 = 3;

pub const VIEW_STATUS_PAGE: u8 = 4;

/// `[a-z0-9_-]`, 1..31 bytes.
pub fn resource_name_str_ok(name: &str) -> bool {
    (1..RESOURCE_NAME_LEN).contains(&name.len())
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-')
}

pub fn resource_name_ok(field: &[u8; RESOURCE_NAME_LEN]) -> bool {
    padded_text(field).is_some_and(resource_name_str_ok)
}

/// A texture name of a game model as a resource names it: the game's name without `T_` and `_BC`, in lower case.
pub fn texture_name_str_ok(name: &str) -> bool {
    (1..TEXTURE_NAME_LEN).contains(&name.len())
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-')
}

/// A texture name as `texture_name_str_ok` says, or a pattern of one (ADR 0107): `*` stands for any run of characters
/// and `?` for one.
pub fn texture_pattern_str_ok(name: &str) -> bool {
    (1..TEXTURE_NAME_LEN).contains(&name.len())
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'_' | b'-' | b'*' | b'?'))
}

/// A material name of a resource model, as its model file carries it and an entity texture names it (ADR 0087): the glb
/// material's name, 1..63 bytes of UTF-8 without control characters.
pub fn material_name_str_ok(name: &str) -> bool {
    (1..TEXTURE_NAME_LEN).contains(&name.len()) && !name.chars().any(char::is_control)
}

/// A model number of the game's: below its limit and none that resource models take.
pub fn game_model_number_ok(model: u16) -> bool {
    model < GAME_MODEL_LIMIT && !resource_model_number_ok(model)
}

/// The MIME type served for a client file, by extension; `None` for a type a resource may not ship.
pub fn client_file_mime(path: &str) -> Option<&'static str> {
    let ext = path.rsplit_once('.')?.1;
    Some(match ext {
        "html" => "text/html; charset=utf-8",
        "js" => "text/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "json" => "application/json",
        "png" => "image/png",
        "jpg" => "image/jpeg",
        "webp" => "image/webp",
        "svg" => "image/svg+xml",
        "woff2" => "font/woff2",
        "ttf" => "font/ttf",
        "glb" => "model/gltf-binary",
        "model" | "ifp" | "image" => "application/octet-stream",
        "mp3" => "audio/mpeg",
        "aac" => "audio/aac",
        "m4a" => "audio/mp4",
        "wav" => "audio/wav",
        "flac" => "audio/flac",
        "wma" => "audio/x-ms-wma",
        _ => return None,
    })
}

/// A client file path of an audio file, which the client plays as an audio stream and gives no page.
pub fn client_audio_path_str_ok(path: &str) -> bool {
    client_path_str_ok(path) && client_file_mime(path).is_some_and(|mime| mime.starts_with("audio/"))
}

/// A relative path of `[a-z0-9_.-]` segments joined by `/`, 1..95 bytes, no empty, `.` or `..` segment, with an allowed
/// extension.
pub fn client_path_str_ok(path: &str) -> bool {
    (1..CLIENT_PATH_LEN).contains(&path.len())
        && path.split('/').all(|seg| {
            !seg.is_empty()
                && seg != "."
                && seg != ".."
                && seg
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'_' | b'.' | b'-'))
        })
        && client_file_mime(path).is_some()
}

pub fn client_path_ok(field: &[u8]) -> bool {
    padded_text(field).is_some_and(client_path_str_ok)
}

/// `[a-z0-9_]`, 1..31 bytes: a snapshot topic, an action or a field name.
pub fn view_name_str_ok(name: &str) -> bool {
    (1..VIEW_NAME_LEN).contains(&name.len())
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
}

/// An auth site's origin, scheme and host and port only: `https://<host>[:port]` with a lowercase DNS name under a
/// top-level domain (no IP literal, single-label or `.localhost` host: nothing that names the player's own network), or
/// `http://127.0.0.1[:port]` / `http://localhost[:port]` for one on the player's own computer. At most 63 bytes.
pub fn web_origin_str_ok(origin: &str) -> bool {
    if origin.len() > MAX_WEB_ORIGIN_LEN {
        return false;
    }
    let (host_port, loopback_only) = if let Some(rest) = origin.strip_prefix("https://") {
        (rest, false)
    } else if let Some(rest) = origin.strip_prefix("http://") {
        (rest, true)
    } else {
        return false;
    };
    let (host, port) = match host_port.rsplit_once(':') {
        Some((host, port)) => (host, Some(port)),
        None => (host_port, None),
    };
    // A default port written out is refused: the browser names such an origin without it.
    let default_port = if loopback_only { "80" } else { "443" };
    let port_ok = port.is_none_or(|p| {
        !p.is_empty()
            && p.len() <= 5
            && p != default_port
            && p.bytes().all(|b| b.is_ascii_digit())
            && p.parse::<u16>().is_ok_and(|n| n > 0)
    });
    let host_ok = if loopback_only {
        host == "127.0.0.1" || host == "localhost"
    } else {
        let tld = host.rsplit('.').next().unwrap_or_default();
        host.contains('.')
            && !tld.bytes().all(|b| b.is_ascii_digit())
            && tld != "localhost"
            && host.split('.').all(|label| {
                !label.is_empty()
                    && label.len() <= 63
                    && !label.starts_with('-')
                    && !label.ends_with('-')
                    && label
                        .bytes()
                        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
            })
    };
    port_ok && host_ok
}

/// The origins of a `ViewOpen`, in order; None when the field breaks its rules.
pub fn view_origins(field: &[u8; VIEW_ORIGINS_LEN]) -> Option<Vec<&str>> {
    if field.iter().all(|&b| b == 0) {
        return Some(Vec::new());
    }
    let text = padded_text(field)?;
    let origins: Vec<&str> = text.split('\n').collect();
    (origins.len() <= MAX_VIEW_ORIGINS && origins.iter().all(|o| web_origin_str_ok(o))).then_some(origins)
}

pub fn view_name_ok(field: &[u8; VIEW_NAME_LEN]) -> bool {
    padded_text(field).is_some_and(view_name_str_ok)
}

/// One manifest entry: path, size, SHA-256.
pub fn put_client_file_entry(out: &mut Vec<u8>, path: &str, size: u32, sha256: &[u8; CLIENT_FILE_HASH_LEN]) {
    // Appends to the caller's buffer in place.
    let mut w = Writer(std::mem::take(out));
    let mut field = [0u8; CLIENT_PATH_LEN];
    field[..path.len()].copy_from_slice(path.as_bytes());
    w.bytes(&field);
    w.put(size);
    w.bytes(sha256);
    *out = w.finish();
}

/// Writes one `ResourceModels` entry; `replaces` 0 for a model that replaces nothing.
pub fn put_resource_model_entry(out: &mut Vec<u8>, model: u16, base: u16, file: u16, replaces: u16) {
    out.extend_from_slice(&model.to_le_bytes());
    out.extend_from_slice(&base.to_le_bytes());
    out.extend_from_slice(&file.to_le_bytes());
    out.extend_from_slice(&replaces.to_le_bytes());
}

/// Writes one `ResourceTextures` entry; `model` 0 for every model of the game, `texture` follows
/// `texture_pattern_str_ok`.
pub fn put_resource_texture_entry(out: &mut Vec<u8>, model: u16, file: u16, texture: &str) {
    out.extend_from_slice(&model.to_le_bytes());
    out.extend_from_slice(&file.to_le_bytes());
    // < TEXTURE_NAME_LEN by texture_pattern_str_ok.
    out.push(texture.len() as u8);
    out.extend_from_slice(texture.as_bytes());
}

/// The entries of a `ResourceTextures` body as (model, file, texture): None when `count` entries do not parse, an entry
/// breaks a rule or a byte after the last is not zero.
pub fn resource_texture_entries(count: u8, body: &[u8]) -> Option<Vec<(u16, u16, String)>> {
    let mut out = Vec::with_capacity(usize::from(count));
    let mut at = 0;
    for _ in 0..count {
        let head = body.get(at..at + 5)?;
        let len = usize::from(head[4]);
        let name = std::str::from_utf8(body.get(at + 5..at + 5 + len)?).ok()?;
        let (model, file) = (
            u16::from_le_bytes([head[0], head[1]]),
            u16::from_le_bytes([head[2], head[3]]),
        );
        if !game_model_number_ok(model) || !texture_source_ok(file) || !texture_pattern_str_ok(name) {
            return None;
        }
        out.push((model, file, name.to_string()));
        at += 5 + len;
    }
    body[at..].iter().all(|&b| b == 0).then_some(out)
}

// A texture's image file within the manifest's limit, or a screen of the start.
fn texture_source_ok(file: u16) -> bool {
    if file & TEXTURE_SCREEN != 0 {
        usize::from(file & !TEXTURE_SCREEN) < MAX_RESOURCE_SCREENS
    } else {
        usize::from(file) < MAX_CLIENT_FILES
    }
}

/// Writes one `ResourceScreens` entry: a screen of `page`, which follows `client_path_str_ok`, or of a camera.
pub fn put_resource_screen_entry(out: &mut Vec<u8>, screen: u16, width: u16, height: u16, page: Option<&str>) {
    out.extend_from_slice(&screen.to_le_bytes());
    out.extend_from_slice(&width.to_le_bytes());
    out.extend_from_slice(&height.to_le_bytes());
    out.push(if page.is_some() { SCREEN_PAGE } else { SCREEN_CAMERA });
    let mut field = [0u8; CLIENT_PATH_LEN];
    if let Some(page) = page {
        field[..page.len()].copy_from_slice(page.as_bytes());
    }
    out.extend_from_slice(&field);
}

/// Whether a screen's camera can stand at `pos`, looking at `look_at`, `fov` degrees wide.
pub fn screen_camera_ok(pos: [f32; 3], look_at: [f32; 3], fov: f32) -> bool {
    let reach: f32 = pos.iter().zip(&look_at).map(|(a, b)| (a - b) * (a - b)).sum();
    camera_point_ok(pos)
        && camera_point_ok(look_at)
        && reach >= MIN_CAMERA_LOOK_DISTANCE * MIN_CAMERA_LOOK_DISTANCE
        && (MIN_SCREEN_CAMERA_FOV..=MAX_SCREEN_CAMERA_FOV).contains(&fov)
}

// Entries `first..first + count` of `total` screens: each with a screen number, a size within the limit and an HTML page
// or a camera with no page, no number twice, and nothing after the last.
fn resource_screens_ok(total: u8, first: u8, count: u8, entries: &[u8; RESOURCE_SCREENS_BODY_LEN]) -> bool {
    let (total, first, count) = (usize::from(total), usize::from(first), usize::from(count));
    if !(1..=MAX_RESOURCE_SCREENS).contains(&total)
        || !(1..=RESOURCE_SCREENS_PER_PACKET).contains(&count)
        || first + count > total
    {
        return false;
    }
    let (used, tail) = entries.split_at(count * RESOURCE_SCREEN_ENTRY_LEN);
    let entries: Vec<&[u8]> = used.chunks(RESOURCE_SCREEN_ENTRY_LEN).collect();
    let size_ok = |lo: u8, hi: u8| (1..=MAX_SCREEN_SIZE).contains(&u16::from_le_bytes([lo, hi]));
    tail.iter().all(|&b| b == 0)
        && entries.iter().enumerate().all(|(i, e)| {
            resource_image_number_ok(u16::from_le_bytes([e[0], e[1]]))
                && size_ok(e[2], e[3])
                && size_ok(e[4], e[5])
                && match e[6] {
                    SCREEN_PAGE => {
                        padded_text(&e[7..]).is_some_and(|page| client_path_str_ok(page) && page.ends_with(".html"))
                    }
                    SCREEN_CAMERA => e[7..].iter().all(|&b| b == 0),
                    _ => false,
                }
                && entries[..i].iter().all(|o| o[..2] != e[..2])
        })
}

/// Writes one `ResourceImages` entry.
pub fn put_resource_image_entry(out: &mut Vec<u8>, image: u16, file: u16) {
    out.extend_from_slice(&image.to_le_bytes());
    out.extend_from_slice(&file.to_le_bytes());
}

// Entries `first..first + count` of `total` images: each with an image number and a file within the manifest's limit,
// and nothing after the last.
fn resource_images_ok(total: u16, first: u16, count: u16, entries: &[u8; RESOURCE_IMAGES_BODY_LEN]) -> bool {
    let (total, first, count) = (usize::from(total), usize::from(first), usize::from(count));
    if !(1..=MAX_RESOURCE_IMAGES).contains(&total)
        || !(1..=RESOURCE_IMAGES_PER_PACKET).contains(&count)
        || first + count > total
    {
        return false;
    }
    let (used, tail) = entries.split_at(count * RESOURCE_IMAGE_ENTRY_LEN);
    tail.iter().all(|&b| b == 0)
        && used.chunks(RESOURCE_IMAGE_ENTRY_LEN).all(|e| {
            resource_image_number_ok(u16::from_le_bytes([e[0], e[1]]))
                && usize::from(u16::from_le_bytes([e[2], e[3]])) < MAX_CLIENT_FILES
        })
}

/// Writes one `ResourceAnimations` entry.
pub fn put_resource_animation_entry(out: &mut Vec<u8>, block: u16, file: u16, name: &str) {
    out.extend_from_slice(&block.to_le_bytes());
    out.extend_from_slice(&file.to_le_bytes());
    let mut field = [0u8; RESOURCE_NAME_LEN];
    field[..name.len()].copy_from_slice(name.as_bytes());
    out.extend_from_slice(&field);
}

// `count` blocks of resource `resource`, each with a number, a file within the manifest's limit and a name that keeps
// `<resource>.<block>` within an animation's library field, no number or name twice, and nothing after the last.
fn resource_animations_ok(resource: &str, count: u8, entries: &[u8; RESOURCE_ANIMATIONS_BODY_LEN]) -> bool {
    let count = usize::from(count);
    if !(1..=MAX_RESOURCE_ANIMATION_BLOCKS).contains(&count) {
        return false;
    }
    let (used, tail) = entries.split_at(count * RESOURCE_ANIMATION_ENTRY_LEN);
    let entries: Vec<&[u8]> = used.chunks(RESOURCE_ANIMATION_ENTRY_LEN).collect();
    tail.iter().all(|&b| b == 0)
        && entries.iter().enumerate().all(|(i, e)| {
            u16::from_le_bytes([e[0], e[1]]) != 0
                && usize::from(u16::from_le_bytes([e[2], e[3]])) < MAX_CLIENT_FILES
                && padded_text(&e[4..])
                    .is_some_and(|name| resource_name_str_ok(name) && resource.len() + 1 + name.len() < ANIM_NAME_LEN)
                && entries[..i].iter().all(|o| o[..2] != e[..2] && o[4..] != e[4..])
        })
}

/// Writes one `ResourceClothes` entry.
pub fn put_resource_clothing_entry(out: &mut Vec<u8>, item: u16, slot: u8, file: u16) {
    out.extend_from_slice(&item.to_le_bytes());
    out.push(slot);
    out.push(0);
    out.extend_from_slice(&file.to_le_bytes());
}

// Entries `first..first + count` of `total` items: each with a resource item number, a slot, a file within the manifest's
// limit, and nothing after the last.
fn resource_clothes_ok(total: u16, first: u16, count: u8, entries: &[u8; RESOURCE_CLOTHES_BODY_LEN]) -> bool {
    let (total, first, count) = (usize::from(total), usize::from(first), usize::from(count));
    if !(1..=MAX_RESOURCE_ITEMS).contains(&total)
        || !(1..=RESOURCE_CLOTHES_PER_PACKET).contains(&count)
        || first + count > total
    {
        return false;
    }
    let (used, tail) = entries.split_at(count * RESOURCE_CLOTHING_ENTRY_LEN);
    tail.iter().all(|&b| b == 0)
        && used.chunks(RESOURCE_CLOTHING_ENTRY_LEN).all(|e| {
            resource_item_number_ok(u16::from_le_bytes([e[0], e[1]]))
                && usize::from(e[2]) < CLOTHING_SLOTS
                && e[3] == 0
                && usize::from(u16::from_le_bytes([e[4], e[5]])) < MAX_CLIENT_FILES
        })
}

// Entries `first..first + count` of `total` textures: each of a game model, with an image within the manifest's limit and
// a texture name, and nothing after the last.
fn resource_textures_ok(total: u16, first: u16, count: u8, entries: &[u8; RESOURCE_TEXTURES_BODY_LEN]) -> bool {
    let (total, first) = (usize::from(total), usize::from(first));
    (1..=MAX_RESOURCE_TEXTURES).contains(&total)
        && count > 0
        && first + usize::from(count) <= total
        && resource_texture_entries(count, entries).is_some()
}

fn resource_effects_ok(total: u16, first: u16, count: u8, entries: &[u8; RESOURCE_EFFECTS_BODY_LEN]) -> bool {
    let (total, first) = (usize::from(total), usize::from(first));
    (1..=MAX_RESOURCE_EFFECTS).contains(&total)
        && count > 0
        && first + usize::from(count) <= total
        && resource_effect_entries(count, entries).is_some()
}

// Entries `first..first + count` of `total` models: each with a resource model number, a file within the manifest's
// limit and no resource model number to replace, and nothing after the last.
fn resource_models_ok(total: u16, first: u16, count: u8, entries: &[u8; RESOURCE_MODELS_BODY_LEN]) -> bool {
    let (total, first, count) = (usize::from(total), usize::from(first), usize::from(count));
    if !(1..=MAX_RESOURCE_MODELS).contains(&total)
        || !(1..=RESOURCE_MODELS_PER_PACKET).contains(&count)
        || first + count > total
    {
        return false;
    }
    let (used, tail) = entries.split_at(count * RESOURCE_MODEL_ENTRY_LEN);
    tail.iter().all(|&b| b == 0)
        && used.chunks(RESOURCE_MODEL_ENTRY_LEN).all(|e| {
            resource_model_number_ok(u16::from_le_bytes([e[0], e[1]]))
                && usize::from(u16::from_le_bytes([e[4], e[5]])) < MAX_CLIENT_FILES
                && !resource_model_number_ok(u16::from_le_bytes([e[6], e[7]]))
        })
}

/// The entries of a manifest as served over HTTP: (path, size, SHA-256) in order. None when its length is not a whole
/// number of 1..=`MAX_CLIENT_FILES` entries, or an entry breaks the path or size rule.
pub fn read_client_manifest(bytes: &[u8]) -> Option<Vec<(&str, u32, [u8; CLIENT_FILE_HASH_LEN])>> {
    let (entries, rest) = bytes.as_chunks::<CLIENT_FILE_ENTRY_LEN>();
    if !rest.is_empty() || !(1..=MAX_CLIENT_FILES).contains(&entries.len()) {
        return None;
    }
    entries
        .iter()
        .map(|e| {
            let path = padded_text(&e[..CLIENT_PATH_LEN]).filter(|p| client_path_str_ok(p))?;
            let size = u32::from_le_bytes(e[CLIENT_PATH_LEN..CLIENT_PATH_LEN + 4].try_into().ok()?);
            let sha256 = e[CLIENT_PATH_LEN + 4..].try_into().ok()?;
            (size <= client_file_size_limit(path)).then_some((path, size, sha256))
        })
        .collect()
}

impl Inbound {
    pub(super) fn decode_resources(id: u8, payload: &[u8]) -> Option<Inbound> {
        match id {
            PKT_VIEW_STATUS => {
                let mut r = Reader::new(payload);
                let packet = Inbound::ViewStatus {
                    event_id: r.u32()?,
                    view_id: r.u32()?,
                    status: r.u8()?,
                };
                r.finish(packet)
            }
            PKT_VIEW_ACTION => {
                let mut r = Reader::new(payload);
                let packet = Inbound::ViewAction {
                    event_id: r.u32()?,
                    view_id: r.u32()?,
                    revision: r.u32()?,
                    action: r.array()?,
                    count: r.u8()?,
                    fields: r.array()?,
                };
                r.finish(packet)
            }
            _ => None,
        }
    }
    pub(super) fn encode_resources(&self) -> Option<Vec<u8>> {
        Some(match *self {
            Inbound::ViewStatus {
                event_id,
                view_id,
                status,
            } => {
                let mut b = Writer::new(PKT_VIEW_STATUS);
                b.put(event_id);
                b.put(view_id);
                b.u8(status);
                b.finish()
            }
            Inbound::ViewAction {
                event_id,
                view_id,
                revision,
                action,
                count,
                fields,
            } => {
                let mut b = Writer::new(PKT_VIEW_ACTION);
                b.put(event_id);
                b.put(view_id);
                b.put(revision);
                b.bytes(&action);
                b.u8(count);
                b.bytes(&fields);
                b.finish()
            }
            _ => return None,
        })
    }
}

impl Outbound {
    pub(super) fn encode_resources(&self) -> Option<Vec<u8>> {
        Some(match *self {
            Outbound::ResourceFiles {
                event_id,
                name,
                generation,
                files,
                size,
                sha256,
            } => {
                let mut b = Writer::new(PKT_RESOURCE_FILES);
                b.put(event_id);
                b.bytes(&name);
                b.put(generation);
                b.put(files);
                b.put(size);
                b.bytes(&sha256);
                b.finish()
            }
            Outbound::ResourceModels {
                event_id,
                name,
                generation,
                total,
                first,
                count,
                ref entries,
            } => {
                let mut b = Writer::new(PKT_RESOURCE_MODELS);
                b.put(event_id);
                b.bytes(&name);
                b.put(generation);
                b.put(total);
                b.put(first);
                b.u8(count);
                b.bytes(&entries[..]);
                b.finish()
            }
            Outbound::ResourceLooks {
                event_id,
                name,
                generation,
                ref models,
                ref textures,
                ref effects,
            } => {
                let mut b = Writer::new(PKT_RESOURCE_LOOKS);
                b.put(event_id);
                b.bytes(&name);
                b.put(generation);
                b.bytes(&models[..]);
                b.bytes(&textures[..]);
                b.bytes(&effects[..]);
                b.finish()
            }
            Outbound::ResourceEffects {
                event_id,
                name,
                generation,
                total,
                first,
                count,
                ref entries,
            } => {
                let mut b = Writer::new(PKT_RESOURCE_EFFECTS);
                b.put(event_id);
                b.bytes(&name);
                b.put(generation);
                b.put(total);
                b.put(first);
                b.u8(count);
                b.bytes(&entries[..]);
                b.finish()
            }
            Outbound::EffectValues {
                event_id,
                effect,
                ref from,
                ref to,
                duration_ms,
                moves,
            } => {
                let mut b = Writer::new(PKT_EFFECT_VALUES);
                b.put(event_id);
                b.put(effect);
                b.bytes(&from.to_bytes());
                b.bytes(&to.to_bytes());
                for ms in duration_ms {
                    b.put(ms);
                }
                for change in moves {
                    b.put(change);
                }
                b.finish()
            }
            Outbound::ResourceTextures {
                event_id,
                name,
                generation,
                total,
                first,
                count,
                ref entries,
            } => {
                let mut b = Writer::new(PKT_RESOURCE_TEXTURES);
                b.put(event_id);
                b.bytes(&name);
                b.put(generation);
                b.put(total);
                b.put(first);
                b.u8(count);
                b.bytes(&entries[..]);
                b.finish()
            }
            Outbound::ResourceClothes {
                event_id,
                name,
                generation,
                total,
                first,
                count,
                ref entries,
            } => {
                let mut b = Writer::new(PKT_RESOURCE_CLOTHES);
                b.put(event_id);
                b.bytes(&name);
                b.put(generation);
                b.put(total);
                b.put(first);
                b.u8(count);
                b.bytes(&entries[..]);
                b.finish()
            }
            Outbound::ResourceImages {
                event_id,
                name,
                generation,
                total,
                first,
                count,
                ref entries,
            } => {
                let mut b = Writer::new(PKT_RESOURCE_IMAGES);
                b.put(event_id);
                b.bytes(&name);
                b.put(generation);
                b.put(total);
                b.put(first);
                b.put(count);
                b.bytes(&entries[..]);
                b.finish()
            }
            Outbound::ResourceAnimations {
                event_id,
                name,
                generation,
                count,
                ref entries,
            } => {
                let mut b = Writer::new(PKT_RESOURCE_ANIMATIONS);
                b.put(event_id);
                b.bytes(&name);
                b.put(generation);
                b.u8(count);
                b.bytes(&entries[..]);
                b.finish()
            }
            Outbound::ResourceRemove {
                event_id,
                name,
                generation,
            } => {
                let mut b = Writer::new(PKT_RESOURCE_REMOVE);
                b.put(event_id);
                b.bytes(&name);
                b.put(generation);
                b.finish()
            }
            Outbound::ViewOpen {
                event_id,
                view_id,
                name,
                generation,
                entry,
                input,
                flags,
                ref origins,
            } => {
                let mut b = Writer::new(PKT_VIEW_OPEN);
                b.put(event_id);
                b.put(view_id);
                b.bytes(&name);
                b.put(generation);
                b.bytes(&entry);
                b.u8(input);
                b.u8(flags);
                b.bytes(&origins[..]);
                b.finish()
            }
            Outbound::ResourceScreens {
                event_id,
                name,
                generation,
                total,
                first,
                count,
                ref entries,
            } => {
                let mut b = Writer::new(PKT_RESOURCE_SCREENS);
                b.put(event_id);
                b.bytes(&name);
                b.put(generation);
                b.bytes(&[total, first, count]);
                b.bytes(&entries[..]);
                b.finish()
            }
            Outbound::ScreenData {
                event_id,
                screen,
                topic,
                part,
                parts,
                len,
                ref data,
            } => {
                let mut b = Writer::new(PKT_SCREEN_DATA);
                b.put(event_id);
                b.put(screen);
                b.bytes(&topic);
                b.bytes(&[part, parts]);
                b.put(len);
                b.bytes(&data[..]);
                b.finish()
            }
            Outbound::ResourceHud {
                event_id,
                name,
                generation,
                page,
                flags,
            } => {
                let mut b = Writer::new(PKT_RESOURCE_HUD);
                b.put(event_id);
                b.bytes(&name);
                b.put(generation);
                b.bytes(&page);
                b.u8(flags);
                b.finish()
            }
            Outbound::HudData {
                event_id,
                name,
                topic,
                part,
                parts,
                len,
                ref data,
            } => {
                let mut b = Writer::new(PKT_HUD_DATA);
                b.put(event_id);
                b.bytes(&name);
                b.bytes(&topic);
                b.bytes(&[part, parts]);
                b.put(len);
                b.bytes(&data[..]);
                b.finish()
            }
            Outbound::ScreenCamera {
                event_id,
                screen,
                active,
                pos,
                look_at,
                fov,
            } => {
                let mut b = Writer::new(PKT_SCREEN_CAMERA);
                b.put(event_id);
                b.put(screen);
                b.u8(u8::from(active));
                b.vec3(&pos);
                b.vec3(&look_at);
                b.put(fov);
                b.finish()
            }
            Outbound::ViewClose { event_id, view_id } => {
                let mut b = Writer::new(PKT_VIEW_CLOSE);
                b.put(event_id);
                b.put(view_id);
                b.finish()
            }
            Outbound::ViewData {
                event_id,
                view_id,
                revision,
                topic,
                part,
                parts,
                len,
                ref data,
            } => {
                let mut b = Writer::new(PKT_VIEW_DATA);
                b.put(event_id);
                b.put(view_id);
                b.put(revision);
                b.bytes(&topic);
                b.bytes(&[part, parts]);
                b.put(len);
                b.bytes(&data[..]);
                b.finish()
            }
            _ => return None,
        })
    }
    pub(super) fn decode_resources(id: u8, payload: &[u8]) -> Option<Outbound> {
        match id {
            PKT_RESOURCE_FILES => {
                let mut r = Reader::new(payload);
                let event_id = r.u32()?;
                let name = r.array()?;
                let generation = r.u32()?;
                let files = r.u16()?;
                let size = r.u32()?;
                let sha256 = r.array()?;
                if !resource_name_ok(&name)
                    || !(1..=MAX_CLIENT_FILES).contains(&usize::from(files))
                    || u64::from(size) != u64::from(files) * CLIENT_FILE_ENTRY_LEN as u64
                {
                    return None;
                }
                let packet = Outbound::ResourceFiles {
                    event_id,
                    name,
                    generation,
                    files,
                    size,
                    sha256,
                };
                r.finish(packet)
            }
            PKT_RESOURCE_MODELS => {
                let mut r = Reader::new(payload);
                let event_id = r.u32()?;
                let name = r.array()?;
                let generation = r.u32()?;
                let (total, first, count) = (r.u16()?, r.u16()?, r.u8()?);
                let entries: [u8; RESOURCE_MODELS_BODY_LEN] = r.array()?;
                if !resource_name_ok(&name) || !resource_models_ok(total, first, count, &entries) {
                    return None;
                }
                let packet = Outbound::ResourceModels {
                    event_id,
                    name,
                    generation,
                    total,
                    first,
                    count,
                    entries: Box::new(entries),
                };
                r.finish(packet)
            }
            PKT_RESOURCE_TEXTURES => {
                let mut r = Reader::new(payload);
                let event_id = r.u32()?;
                let name = r.array()?;
                let generation = r.u32()?;
                let (total, first, count) = (r.u16()?, r.u16()?, r.u8()?);
                let entries: [u8; RESOURCE_TEXTURES_BODY_LEN] = r.array()?;
                if !resource_name_ok(&name) || !resource_textures_ok(total, first, count, &entries) {
                    return None;
                }
                let packet = Outbound::ResourceTextures {
                    event_id,
                    name,
                    generation,
                    total,
                    first,
                    count,
                    entries: Box::new(entries),
                };
                r.finish(packet)
            }
            PKT_RESOURCE_CLOTHES => {
                let mut r = Reader::new(payload);
                let event_id = r.u32()?;
                let name = r.array()?;
                let generation = r.u32()?;
                let (total, first, count) = (r.u16()?, r.u16()?, r.u8()?);
                let entries: [u8; RESOURCE_CLOTHES_BODY_LEN] = r.array()?;
                if !resource_name_ok(&name) || !resource_clothes_ok(total, first, count, &entries) {
                    return None;
                }
                r.finish(Outbound::ResourceClothes {
                    event_id,
                    name,
                    generation,
                    total,
                    first,
                    count,
                    entries: Box::new(entries),
                })
            }
            PKT_RESOURCE_IMAGES => {
                let mut r = Reader::new(payload);
                let event_id = r.u32()?;
                let name = r.array()?;
                let generation = r.u32()?;
                let (total, first, count) = (r.u16()?, r.u16()?, r.u16()?);
                let entries: [u8; RESOURCE_IMAGES_BODY_LEN] = r.array()?;
                if !resource_name_ok(&name) || !resource_images_ok(total, first, count, &entries) {
                    return None;
                }
                r.finish(Outbound::ResourceImages {
                    event_id,
                    name,
                    generation,
                    total,
                    first,
                    count,
                    entries: Box::new(entries),
                })
            }
            PKT_RESOURCE_LOOKS => {
                let mut r = Reader::new(payload);
                let event_id = r.u32()?;
                let name = r.array()?;
                let generation = r.u32()?;
                let models: [u8; RESOURCE_LOOKS_BITS_LEN] = r.array()?;
                let textures: [u8; RESOURCE_LOOKS_BITS_LEN] = r.array()?;
                let effects: [u8; RESOURCE_LOOKS_EFFECT_BITS_LEN] = r.array()?;
                if !resource_name_ok(&name) {
                    return None;
                }
                r.finish(Outbound::ResourceLooks {
                    event_id,
                    name,
                    generation,
                    models: Box::new(models),
                    textures: Box::new(textures),
                    effects: Box::new(effects),
                })
            }
            PKT_RESOURCE_EFFECTS => {
                let mut r = Reader::new(payload);
                let event_id = r.u32()?;
                let name = r.array()?;
                let generation = r.u32()?;
                let (total, first, count) = (r.u16()?, r.u16()?, r.u8()?);
                let entries: [u8; RESOURCE_EFFECTS_BODY_LEN] = r.array()?;
                if !resource_name_ok(&name) || !resource_effects_ok(total, first, count, &entries) {
                    return None;
                }
                r.finish(Outbound::ResourceEffects {
                    event_id,
                    name,
                    generation,
                    total,
                    first,
                    count,
                    entries: Box::new(entries),
                })
            }
            PKT_EFFECT_VALUES => {
                let mut r = Reader::new(payload);
                let event_id = r.u32()?;
                let effect = r.u16()?;
                let from = EffectValues::from_bytes(&r.array()?)?;
                let to = EffectValues::from_bytes(&r.array()?)?;
                let mut duration_ms = [0u32; EFFECT_VALUE_FIELDS];
                for ms in &mut duration_ms {
                    *ms = r.u32()?;
                }
                let mut moves = [0u32; EFFECT_VALUE_FIELDS];
                for change in &mut moves {
                    *change = r.u32()?;
                }
                if effect == 0 || duration_ms.iter().any(|&ms| ms > MAX_EFFECT_CHANGE_MS) {
                    return None;
                }
                r.finish(Outbound::EffectValues {
                    event_id,
                    effect,
                    from,
                    to,
                    duration_ms,
                    moves,
                })
            }
            PKT_RESOURCE_ANIMATIONS => {
                let mut r = Reader::new(payload);
                let event_id = r.u32()?;
                let name: [u8; RESOURCE_NAME_LEN] = r.array()?;
                let generation = r.u32()?;
                let count = r.u8()?;
                let entries: [u8; RESOURCE_ANIMATIONS_BODY_LEN] = r.array()?;
                let resource = padded_text(&name).filter(|n| resource_name_str_ok(n))?;
                if !resource_animations_ok(resource, count, &entries) {
                    return None;
                }
                r.finish(Outbound::ResourceAnimations {
                    event_id,
                    name,
                    generation,
                    count,
                    entries: Box::new(entries),
                })
            }
            PKT_RESOURCE_REMOVE => {
                let mut r = Reader::new(payload);
                let event_id = r.u32()?;
                let name = r.array()?;
                let generation = r.u32()?;
                if !resource_name_ok(&name) {
                    return None;
                }
                let packet = Outbound::ResourceRemove {
                    event_id,
                    name,
                    generation,
                };
                r.finish(packet)
            }
            PKT_VIEW_OPEN => {
                let mut r = Reader::new(payload);
                let (event_id, view_id) = (r.u32()?, r.u32()?);
                let name = r.array()?;
                let generation = r.u32()?;
                let entry: [u8; CLIENT_PATH_LEN] = r.array()?;
                let input = r.u8()?;
                let flags = r.u8()?;
                let origins: [u8; VIEW_ORIGINS_LEN] = r.array()?;
                // A HUD page is never a sign-in screen: it has no auth sites. Only a HUD page has a layer.
                if !resource_name_ok(&name)
                    || !client_path_ok(&entry)
                    || input > VIEW_INPUT_REGIONS
                    || flags & !(VIEW_FLAG_HUD | VIEW_FLAG_VIEW_LAYER) != 0
                    || flags & (VIEW_FLAG_HUD | VIEW_FLAG_VIEW_LAYER) == VIEW_FLAG_VIEW_LAYER
                    || view_origins(&origins).is_none_or(|o| flags & VIEW_FLAG_HUD != 0 && !o.is_empty())
                {
                    return None;
                }
                let packet = Outbound::ViewOpen {
                    event_id,
                    view_id,
                    name,
                    generation,
                    entry,
                    input,
                    flags,
                    origins: Box::new(origins),
                };
                r.finish(packet)
            }
            PKT_VIEW_CLOSE => {
                let mut r = Reader::new(payload);
                let packet = Outbound::ViewClose {
                    event_id: r.u32()?,
                    view_id: r.u32()?,
                };
                r.finish(packet)
            }
            PKT_RESOURCE_SCREENS => {
                let mut r = Reader::new(payload);
                let event_id = r.u32()?;
                let name = r.array()?;
                let generation = r.u32()?;
                let (total, first, count) = (r.u8()?, r.u8()?, r.u8()?);
                let entries: [u8; RESOURCE_SCREENS_BODY_LEN] = r.array()?;
                if !resource_name_ok(&name) || !resource_screens_ok(total, first, count, &entries) {
                    return None;
                }
                r.finish(Outbound::ResourceScreens {
                    event_id,
                    name,
                    generation,
                    total,
                    first,
                    count,
                    entries: Box::new(entries),
                })
            }
            PKT_SCREEN_DATA => {
                let mut r = Reader::new(payload);
                let event_id = r.u32()?;
                let screen = r.u16()?;
                let topic = r.array()?;
                let (part, parts) = (r.u8()?, r.u8()?);
                let len = r.u16()?;
                let data: [u8; VIEW_DATA_LEN] = r.array()?;
                if !resource_image_number_ok(screen)
                    || !view_name_ok(&topic)
                    || parts == 0
                    || usize::from(parts) > MAX_VIEW_DATA_PARTS
                    || part >= parts
                    || usize::from(len) > VIEW_DATA_LEN
                    || data[usize::from(len)..].iter().any(|&b| b != 0)
                {
                    return None;
                }
                r.finish(Outbound::ScreenData {
                    event_id,
                    screen,
                    topic,
                    part,
                    parts,
                    len,
                    data: Box::new(data),
                })
            }
            PKT_RESOURCE_HUD => {
                let mut r = Reader::new(payload);
                let event_id = r.u32()?;
                let name = r.array()?;
                let generation = r.u32()?;
                let page: [u8; CLIENT_PATH_LEN] = r.array()?;
                let flags = r.u8()?;
                if !resource_name_ok(&name)
                    || !client_path_ok(&page)
                    || !padded_text(&page).is_some_and(|p| p.ends_with(".html"))
                    || flags & !HUD_FLAG_CHAT != 0
                {
                    return None;
                }
                r.finish(Outbound::ResourceHud {
                    event_id,
                    name,
                    generation,
                    page,
                    flags,
                })
            }
            PKT_HUD_DATA => {
                let mut r = Reader::new(payload);
                let event_id = r.u32()?;
                let name = r.array()?;
                let topic = r.array()?;
                let (part, parts) = (r.u8()?, r.u8()?);
                let len = r.u16()?;
                let data: [u8; VIEW_DATA_LEN] = r.array()?;
                if !resource_name_ok(&name)
                    || !view_name_ok(&topic)
                    || parts == 0
                    || usize::from(parts) > MAX_VIEW_DATA_PARTS
                    || part >= parts
                    || usize::from(len) > VIEW_DATA_LEN
                    || data[usize::from(len)..].iter().any(|&b| b != 0)
                {
                    return None;
                }
                r.finish(Outbound::HudData {
                    event_id,
                    name,
                    topic,
                    part,
                    parts,
                    len,
                    data: Box::new(data),
                })
            }
            PKT_SCREEN_CAMERA => {
                let mut r = Reader::new(payload);
                let event_id = r.u32()?;
                let screen = r.u16()?;
                let active = r.flag()?;
                let pos = r.vec3()?;
                let look_at = r.vec3()?;
                let fov = r.f32()?;
                let placed = if active {
                    screen_camera_ok(pos, look_at, fov)
                } else {
                    pos.iter().chain(&look_at).chain([&fov]).all(|v| v.to_bits() == 0)
                };
                if !resource_image_number_ok(screen) || !placed {
                    return None;
                }
                r.finish(Outbound::ScreenCamera {
                    event_id,
                    screen,
                    active,
                    pos,
                    look_at,
                    fov,
                })
            }
            PKT_VIEW_DATA => {
                let mut r = Reader::new(payload);
                let (event_id, view_id, revision) = (r.u32()?, r.u32()?, r.u32()?);
                let topic = r.array()?;
                let (part, parts) = (r.u8()?, r.u8()?);
                let len = r.u16()?;
                let data: [u8; VIEW_DATA_LEN] = r.array()?;
                if !view_name_ok(&topic)
                    || parts == 0
                    || usize::from(parts) > MAX_VIEW_DATA_PARTS
                    || part >= parts
                    || usize::from(len) > VIEW_DATA_LEN
                    || data[usize::from(len)..].iter().any(|&b| b != 0)
                {
                    return None;
                }
                let packet = Outbound::ViewData {
                    event_id,
                    view_id,
                    revision,
                    topic,
                    part,
                    parts,
                    len,
                    data: Box::new(data),
                };
                r.finish(packet)
            }
            _ => None,
        }
    }
}
