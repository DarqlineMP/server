//! Players: listing and lookup, spawn, vitals, money, position, skin, name tags, teams and chat.

use std::fmt;
use std::net::IpAddr;
use std::time::Duration;

use crate::event::SpectateTarget;
use crate::ids::{ObjectId, PlayerId, TeamId, VehicleId};
use crate::players::PlayerLifeState;
use crate::protocol::{
    CHAT_BUBBLE_MAX_MS, CHAT_COLOR_DEFAULT, CHAT_LEN, CHAT_SEGMENTS, CarrierKind, ChatSegment, MAX_AREA, MAX_MONEY,
    MAX_VITAL_REWARD, MAX_VITAL_SET, MAX_WANTED_LEVEL, MAX_WEAPON_AMMO, MIN_MONEY, NAME_LEN, NAMETAG_DEFAULT_DISTANCE,
    NAMETAG_TEXT_LEN, PLAYER_COLOR_DEFAULT, UI_COLOR_MAX, WEAPON_SKILL_COUNT, is_valid_weapon_type, pos_in_world,
    waypoint_ok,
};
use crate::roster::{
    ArmSpawnError, Camera, CameraTarget, ChatBubble, Grant, PlayerSummary, ReliableSendError, RespawnSetError,
};
use crate::send::Send;
use crate::spawn::SpawnPoint;
use crate::text::{name_key, name_str};
use crate::vitals::Vital;
use crate::weapons::WeaponSlot;
use crate::weapons::{self, WEAPON_SLOT_COUNT};

use super::body::{GhostMode, PlayerAnimation, SpecialAction, WorldBounds, animation_view};
use super::camera::CameraView;
use super::error::ApiError;
use super::{ServerApi, text_field};

// Player model ids `set_skin` accepts: validated on the target build (each produces a working character). Includes 0
// (the default player). Excluded: 288 (no SA DE mesh, crashes as a player skin) and 290..299 (runtime special slots). The
// variant has no per-model catalog.
#[rustfmt::skip]
pub(super) const ALLOWED_SKINS: &[u32] = &[
    0,
    7, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23,
    24, 25, 26, 27, 28, 29, 30, 31, 32, 33, 34, 35, 36, 37, 38, 39,
    40, 41, 43, 44, 45, 46, 47, 48, 49, 50, 51, 52, 53, 54, 55, 56,
    57, 58, 59, 60, 61, 62, 63, 64, 66, 67, 68, 69, 70, 71, 72, 73,
    75, 76, 77, 78, 79, 80, 81, 82, 83, 84, 85, 87, 88, 89, 90, 91,
    92, 93, 94, 95, 96, 97, 98, 99, 100, 101, 102, 103, 104, 105, 106, 107,
    108, 109, 110, 111, 112, 113, 114, 115, 116, 117, 118, 120, 121, 122, 123, 124,
    125, 126, 127, 128, 129, 130, 131, 132, 133, 134, 135, 136, 137, 138, 139, 140,
    141, 142, 143, 144, 145, 146, 147, 148, 150, 151, 152, 153, 154, 155, 156, 157,
    158, 159, 160, 161, 162, 163, 164, 165, 166, 167, 168, 169, 170, 171, 172, 173,
    174, 175, 176, 177, 178, 179, 180, 181, 182, 183, 184, 185, 186, 187, 188, 189,
    190, 191, 192, 193, 194, 195, 196, 197, 198, 199, 200, 201, 202, 203, 204, 205,
    206, 207, 209, 210, 211, 212, 213, 214, 215, 216, 217, 218, 219, 220, 221, 222,
    223, 224, 225, 226, 227, 228, 229, 230, 231, 232, 233, 234, 235, 236, 237, 238,
    239, 240, 241, 242, 243, 244, 245, 246, 247, 248, 249, 250, 251, 252, 253, 254,
    255, 256, 257, 258, 259, 260, 261, 262, 263, 264, 274, 275, 276, 277, 278, 279,
    280, 281, 282, 283, 284, 285, 286, 287,
];

// Special story-character skins: ids in the same 0..299 pool (the holes the normal catalog leaves), loaded by name on
// the client; the wire is unchanged. Validated set.
#[rustfmt::skip]
pub(super) const ALLOWED_SPECIAL_SKINS: &[u32] = &[
    1, 2, 3, 4, 6, 8, 42, 65, 86, 119, 149, 208, 265, 266, 267, 268, 269, 270, 271, 272, 273, 289,
    290, 291, 292, 293, 294, 295, 296, 297, 298, 299,
];

// Skins the client shows as another ped model in a uniform: the female police officers of Los Santos, San Fierro
// and Las Venturas and a female paramedic.
pub(super) const ALLOWED_DRESSED_SKINS: &[u32] = &[306, 307, 308, 309];

/// Whether a resource ped model (ADR 0080) may take the skin `model` as its base: a plain ped skin of the game, not the
/// player character (0), whose clothes are built from parts, nor a story character or a dressed skin, whose look the
/// game puts together from other models.
pub(crate) fn is_ped_base(model: u16) -> bool {
    model != 0 && ALLOWED_SKINS.contains(&u32::from(model))
}

/// Whether a resource may retexture the skin `model` (ADR 0082): a skin the server accepts, not the player character
/// (0), whose look the game builds from clothes.
pub(crate) fn is_retexturable_skin(model: u16) -> bool {
    model != 0 && is_allowed_skin(u32::from(model))
}

// A model id is an accepted skin if it is a normal validated ped, a validated special story character or a dressed
// skin.
pub(super) fn is_allowed_skin(model: u32) -> bool {
    ALLOWED_SKINS.contains(&model) || ALLOWED_SPECIAL_SKINS.contains(&model) || ALLOWED_DRESSED_SKINS.contains(&model)
}

fn validate_team_fields(name: &str, color: u32) -> Result<(), ApiError> {
    if !crate::roster::valid_team_name(name) {
        return Err(ApiError::InvalidTeam(
            "a name needs 1..=64 bytes and no control characters",
        ));
    }
    if color > 0xFF_FFFF {
        return Err(ApiError::InvalidTeam("a color is 0xRRGGBB"));
    }
    Ok(())
}

/// The most candidates a `FindPlayerError::Ambiguous` message names; the rest it counts.
const FIND_PLAYER_CANDIDATES: usize = 5;

/// Why `find_player` names no player.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FindPlayerError {
    /// The text is empty or only spaces.
    Empty,
    /// The text is an id that no connected player has.
    NoSuchId(String),
    /// No connected player's name is or contains the text.
    NoMatch(String),
    /// The text is part of several names and the whole of none; their players by id.
    Ambiguous {
        text: String,
        players: Vec<(PlayerId, String)>,
    },
}

impl fmt::Display for FindPlayerError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty => f.write_str("no player id or name given"),
            Self::NoSuchId(id) => write!(f, "no such player id {id}"),
            Self::NoMatch(text) => write!(f, "no player name matches '{text}'"),
            Self::Ambiguous { text, players } => {
                write!(f, "'{text}' matches {} players: ", players.len())?;
                for (i, (id, name)) in players.iter().take(FIND_PLAYER_CANDIDATES).enumerate() {
                    let sep = if i == 0 { "" } else { ", " };
                    write!(f, "{sep}{name} ({})", id.0)?;
                }
                match players.len().checked_sub(FIND_PLAYER_CANDIDATES) {
                    Some(more) if more > 0 => write!(f, " and {more} more"),
                    _ => Ok(()),
                }
            }
        }
    }
}

/// Read-only view of a team; its members are `team_players`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TeamView {
    pub name: String,
    pub color: u32,
    pub friendly_fire: bool,
}

/// What a player stands on (`Api::player_carrier`): a vehicle, `carriage` n > 0 for the n-th carriage of its train, or an
/// object, with the body's position in the carrier's axes (right, forward, up), m.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PlayerCarrier {
    Vehicle {
        vehicle: VehicleId,
        carriage: u8,
        offset: [f32; 3],
    },
    Object {
        object: ObjectId,
        offset: [f32; 3],
    },
}

/// Read-only view of one connected player for lookup/list. Minimal on purpose: only fields a
/// current consumer needs; richer state is added when a real consumer reads it back.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PlayerView {
    pub id: PlayerId,
    pub skin: u32,
    pub variant: u16, // current opaque appearance variant
    pub name: [u8; NAME_LEN],
    pub alive: bool,
    /// True once the connect `SpawnPlayer` was granted; false in PreSpawn. Transient actions (animations) require it.
    pub spawned: bool,
    /// The player's game is paused (menu open), from its latest `PlayerSync`.
    pub paused: bool,
    /// The time since its input last changed, by its accepted frames; a paused game shows none. See `player:idle_ms()`
    /// in resources/.types/dlmp.lua.
    pub idle: Duration,
    /// Last server-known position from the player's `PlayerSync`. Like `alive`, it is the
    /// latest relayed value, not a tick-accurate authoritative position.
    pub pos: [f32; 3],
    /// Last health/armor from `PlayerSync` (victim-reported); used e.g. for the vital-cap pickup gate. 0 until the first
    /// sync.
    pub health: f32,
    pub armor: f32,
    /// Server-owned player money. Authoritative server-side state (persists across respawn), unlike the
    /// latest-relayed `health`/`pos`. Defaults to 0 for a fresh connection.
    pub money: i32,
    /// Server-owned walking style: a move-anim group id, 0 = the default
    /// gait. Authoritative server-side state like `money` (persists across respawn, fresh connection = 0).
    pub walking_style: u8,
    /// Server-owned fighting style (4 normal, 5 boxing, 6 kung fu, 7 knee-head, 15 grab-kick, 16 elbow). Stored like
    /// `walking_style`; a fresh connection starts on grab-kick (15).
    pub fighting_style: u8,
    /// Server-owned headless state (`set_headless`); kept across skin changes, cleared by the respawn grant.
    pub headless: bool,
    /// The damage classes the player is protected from (`set_damage_proof`, `DAMAGE_PROOF_*`).
    pub damage_proof: u8,
    /// Whom the player and what it drives pass through (`set_ghost`).
    pub ghost: GhostMode,
    /// The gamemode's say, `set_visible`.
    pub visible: bool,
    /// The gamemode took the player's controls away (`set_frozen`).
    pub frozen: bool,
    /// The controls the player may not use (`set_controls_enabled`, `CONTROL_*`).
    pub disabled_controls: u16,
    /// Whether others see its nametag, unless a viewer has its own say (`set_nametag_visible_for`).
    pub nametag_visible: bool,
    /// The text its nametag shows instead of its name (`set_nametag_text`), zero-padded; empty shows the name.
    pub nametag_text: [u8; NAMETAG_TEXT_LEN],
    /// How far from the camera its nametag shows, in meters (`set_nametag_distance`).
    pub nametag_distance: f32,
    /// Its color on the nametag and the player list, 0xRRGGBB: the mode's, else its team's; None draws the theme's.
    pub color: Option<u32>,
    /// What the player's camera shows.
    pub camera: CameraView,
    /// The player's team (`set_player_team`); kept across respawns, gone on a disconnect.
    pub team: Option<TeamId>,
    /// The player burns, from its latest `PlayerSync` (latest relayed like `pos`); `set_on_fire` only commands it.
    pub on_fire: bool,
    /// Server-owned special action (`set_special_action`); ends with death, the respawn grant or when the player's game
    /// ends it (dropping the jetpack, getting into a vehicle).
    pub special_action: SpecialAction,
    /// Server-owned gravity of its body (`set_gravity`), the game's units; kept across respawn.
    pub gravity: f32,
    /// Server-owned drunk level (`set_drunk_level`), 0 = sober; cleared by the respawn grant.
    pub drunk_level: u8,
    /// Server-owned stats (`set_player_stat`); kept across respawn.
    pub stamina: u16,
    pub lung_capacity: u16,
    /// Server-owned world bounds (`set_world_bounds`) as (min, max) x/y, `None` = the whole world; kept across respawn.
    pub world_bounds: Option<WorldBounds>,
    /// Last heading from `PlayerSync`, degrees (the `teleport` convention); latest relayed like `pos`.
    pub heading: f32,
    /// Last velocity from `PlayerSync`, m/s; latest relayed like `pos`.
    pub velocity: [f32; 3],
    /// Last pose from `PlayerSync`; latest relayed like `pos`.
    pub ducked: bool,
    pub on_ground: bool,
    /// Last camera direction from `PlayerSync`, unit length (zero before the first).
    pub camera_front: [f32; 3],
    /// The keys it holds, bit `i` = `PLAYER_KEY_NAMES[i]`; what `player_key_change` last reported.
    pub keys: u32,
    /// Server-owned wanted level (`set_wanted`); kept across respawn, 0 for a fresh connection.
    pub wanted: u8,
    /// Current scope: `set_virtual_world` and the interior of the last teleport.
    pub virtual_world: u32,
    pub interior: i32,
    /// The stored CURRENT animation, `None` when nothing is playing.
    /// Server-owned state; cleared by clear/death/movement auto-cancel — it does NOT persist across respawn.
    pub animation: Option<PlayerAnimation>,
    /// Server-owned weapon inventory (ADR 0024): the native 13-slot mirror. Honest to within
    /// a sync heartbeat (~100 ms) - ammo converges from the owner's `Frame` + accepted shots.
    pub weapons: [Option<WeaponSlot>; WEAPON_SLOT_COUNT],
    /// The held weapon type (0 = fists). Reconciled from facade writes, the owner's `Frame` and accepted shots.
    pub armed_weapon: u32,
    /// Server-owned weapon skills : the same 0..1000 values the
    /// `PlayerSkills` snapshot delivers. Persist across respawn; a fresh connect gets the server default.
    pub skills: [u16; WEAPON_SKILL_COUNT],
}

impl PlayerView {
    /// The stored slot holding `weapon_type`, if any.
    pub fn weapon(&self, weapon_type: u32) -> Option<WeaponSlot> {
        weapons::slot_for(weapon_type)
            .and_then(|s| self.weapons[s])
            .filter(|w| w.weapon_type == weapon_type)
    }

    /// The native slot index of the held weapon; `None` when unarmed (fists).
    pub fn armed_slot(&self) -> Option<usize> {
        (self.armed_weapon != 0)
            .then(|| weapons::slot_for(self.armed_weapon))
            .flatten()
    }

    /// The native inventory slot a weapon type occupies, independent of whether it is currently held;
    /// `None` for a type with no infantry slot.
    pub fn weapon_slot(&self, weapon_type: u32) -> Option<usize> {
        weapons::slot_for(weapon_type)
    }

    /// The held weapon's stored slot data (type + ammo), `None` when unarmed.
    pub fn armed(&self) -> Option<WeaponSlot> {
        self.weapon(self.armed_weapon)
    }
}

/// The keys of `PlayerView::keys` in bit order. See docs/protocol/player.md §The keys bitmask.
pub const PLAYER_KEY_NAMES: [&str; 18] = [
    "forward",
    "backward",
    "left",
    "right",
    "sprint",
    "jump",
    "walk",
    "fire",
    "aim",
    "crouch",
    "enter_exit",
    "look_behind",
    "look_left",
    "look_right",
    "handbrake",
    "horn",
    "vehicle_fire",
    "nitro",
];

/// Who gets a `ServerApi::send_chat` or `ServerApi::send_message_to` line.
#[derive(Debug, Clone, PartialEq)]
pub enum ChatRecipients {
    Everyone,
    Players(Vec<PlayerId>),
}

impl ChatRecipients {
    fn includes(&self, id: PlayerId) -> bool {
        match self {
            Self::Everyone => true,
            Self::Players(players) => players.contains(&id),
        }
    }
}

// A server message line of colored runs: the text field, the segment count and the segments (see `send_message_segments`).
// The runs lose control and format characters as a chat line does: a NUL would end the text field early on the client,
// before the ends of the runs, and a newline or a bidi override would fake another line.
fn message_line(runs: &[(&str, Option<u32>)]) -> Result<([u8; CHAT_LEN], u8, [ChatSegment; CHAT_SEGMENTS]), ApiError> {
    let mut buf = [0u8; CHAT_LEN];
    let mut segments = [ChatSegment::default(); CHAT_SEGMENTS];
    let mut segment_count = 0;
    let mut len = 0;
    let colored = runs.iter().any(|(_, color)| color.is_some());
    let runs: Vec<(String, Option<u32>)> = runs
        .iter()
        .map(|(text, color)| (crate::text::strip_controls(text), *color))
        .filter(|(text, _)| !text.is_empty())
        .collect();
    if runs.len() > CHAT_SEGMENTS {
        return Err(ApiError::TooManyChatSegments(runs.len()));
    }
    if let Some(c) = runs.iter().find_map(|(_, color)| color.filter(|&c| c > UI_COLOR_MAX)) {
        return Err(ApiError::InvalidUiColor(c));
    }
    for (text, color) in runs {
        let mut n = text.len().min(CHAT_LEN - len);
        while n > 0 && !text.is_char_boundary(n) {
            n -= 1; // back off to a UTF-8 boundary so the truncated tail stays valid
        }
        buf[len..len + n].copy_from_slice(&text.as_bytes()[..n]);
        len += n;
        if colored && n > 0 {
            segments[segment_count] = ChatSegment {
                end: len as u16, // len <= CHAT_LEN
                color: color.unwrap_or(CHAT_COLOR_DEFAULT),
            };
            segment_count += 1;
        }
        if n < text.len() {
            break;
        }
    }
    Ok((buf, segment_count as u8, segments)) // segment_count <= CHAT_SEGMENTS
}

// Grant validation: a weapon must be givable (in range and outside 19..=21) so it never reaches the client's weapon
// table, with ammo inside the int contract; health/armor amounts must be finite, positive and within the cap.
fn validate_grant(grant: &Grant) -> Result<(), ApiError> {
    match *grant {
        Grant::Weapon { weapon_type, ammo, .. } => {
            if !is_valid_weapon_type(weapon_type) {
                return Err(ApiError::InvalidWeapon(weapon_type));
            }
            if ammo > MAX_WEAPON_AMMO {
                return Err(ApiError::InvalidAmmo(ammo));
            }
        }
        Grant::Health { amount, max } | Grant::Armor { amount, max } => {
            if !amount.is_finite() || amount <= 0.0 || amount > MAX_VITAL_REWARD {
                return Err(ApiError::InvalidRewardAmount(amount));
            }
            if !max.is_finite() || max <= 0.0 || max > MAX_VITAL_REWARD {
                return Err(ApiError::InvalidRewardMax(max));
            }
        }
    }
    Ok(())
}

// Maps a roster summary to the public view (id -> PlayerId handle).
fn nametag_sends(result: Result<Vec<Send>, ReliableSendError>, id: PlayerId) -> Result<Vec<Send>, ApiError> {
    result.map_err(ApiError::reliable(id))
}

fn view_from(s: PlayerSummary) -> PlayerView {
    PlayerView {
        id: PlayerId(s.id),
        skin: s.skin,
        variant: s.variant,
        name: s.name,
        alive: s.alive,
        spawned: s.spawned,
        paused: s.paused,
        idle: s.idle,
        pos: s.pos,
        health: s.health,
        armor: s.armor,
        money: s.money,
        walking_style: s.walk_style,
        fighting_style: s.fight_style,
        headless: s.headless,
        damage_proof: s.damage_proof,
        ghost: GhostMode::from_wire(s.ghost),
        visible: s.visible,
        frozen: s.frozen,
        disabled_controls: s.disabled_controls,
        nametag_visible: s.nametag.visible,
        nametag_text: s.nametag.text,
        nametag_distance: s.nametag.distance,
        color: (s.nametag.color != PLAYER_COLOR_DEFAULT).then_some(s.nametag.color),
        camera: match s.camera {
            Camera::Own => CameraView::Own,
            Camera::Fixed { pos, look_at } => CameraView::Fixed { pos, look_at },
            Camera::Spectate { target, .. } => CameraView::Spectate(match target {
                CameraTarget::Player { id, .. } => SpectateTarget::Player(PlayerId(id)),
                CameraTarget::Vehicle(id) => SpectateTarget::Vehicle(VehicleId(id)),
            }),
            Camera::Free { .. } => CameraView::Free,
        },
        team: s.team.map(TeamId),
        on_fire: s.on_fire,
        special_action: SpecialAction::from_wire(s.special_action),
        gravity: s.gravity,
        drunk_level: s.drunk_level,
        stamina: s.stamina,
        lung_capacity: s.lung_capacity,
        world_bounds: s.world_bounds,
        heading: s.heading,
        velocity: s.velocity,
        ducked: s.ducked,
        on_ground: s.on_ground,
        camera_front: s.camera_front,
        keys: s.keys,
        wanted: s.wanted,
        virtual_world: s.scope.virtual_world,
        interior: s.scope.interior,
        animation: s.anim.map(animation_view),
        weapons: s.weapons,
        armed_weapon: s.armed_weapon,
        skills: s.skills,
    }
}

/// A point a player is put at (spawn, respawn, teleport): finite position within the world and heading, interior in the
/// area range.
fn check_spawn_point(point: &SpawnPoint) -> Result<(), ApiError> {
    if !point.pos.iter().all(|v| v.is_finite()) || !pos_in_world(point.pos) || !point.heading.is_finite() {
        return Err(ApiError::InvalidPosition);
    }
    if !(0..=MAX_AREA).contains(&point.interior) {
        return Err(ApiError::InvalidInterior(point.interior));
    }
    Ok(())
}

impl ServerApi<'_> {
    /// Every connected player (unspecified order).
    pub fn players(&self) -> Vec<PlayerView> {
        self.roster.player_summaries().into_iter().map(view_from).collect()
    }

    /// The spawn point the policy currently selects (gamemode override, else the core default), as used by connect and
    /// respawn.
    pub fn spawn_point(&self) -> SpawnPoint {
        self.spawn.select()
    }

    /// Sets the global spawn override used by later connects/respawns; policy only, no `Send` (connected players aren't
    /// moved). Validates the point (`check_spawn_point`); `clear_spawn` restores the core default.
    pub fn set_spawn(&mut self, point: SpawnPoint) -> Result<(), ApiError> {
        check_spawn_point(&point)?;
        self.spawn.set_override(point);
        Ok(())
    }

    /// Clears the gamemode spawn override, restoring the server-core default. The structural seam
    /// for a future resource-stop cleanup; no lifecycle caller drives it yet.
    pub fn clear_spawn(&mut self) {
        self.spawn.clear_override();
    }

    /// Spawns a connecting player at `spawn` with `{skin, variant}` (ADR 0023). The connect spawn is gamemode-gated: the
    /// player waits in PreSpawn until this call. No `Send`: it arms the spawn info, and the grant rides the client's
    /// `RequestSpawn` pull. Validates the skin (catalog, non-zero variant) and the point. PreSpawn only
    /// (`PlayerAlreadySpawned` otherwise); `PlayerNotFound` if gone.
    pub fn spawn_player(&mut self, id: PlayerId, spawn: SpawnPoint, skin: u32, variant: u16) -> Result<(), ApiError> {
        if !self.skin_ok(skin) {
            return Err(ApiError::InvalidSkin(skin));
        }
        if variant == 0 {
            return Err(ApiError::InvalidVariant(variant));
        }
        check_spawn_point(&spawn)?;
        match self.roster.arm_connect_spawn(id.0, spawn, skin, variant) {
            Ok(()) => Ok(()),
            Err(ArmSpawnError::NotFound) => Err(ApiError::PlayerNotFound(id)),
            Err(ArmSpawnError::AlreadySpawned) => Err(ApiError::PlayerAlreadySpawned(id)),
        }
    }

    /// One player by id, or None if not connected.
    pub fn player(&self, id: PlayerId) -> Option<PlayerView> {
        self.roster.player_summary(id.0).map(view_from)
    }

    /// The connected player a command argument names. Text of digits alone is an id, so a name made of digits is
    /// reached by its id. Other text is a name compared as `text::name_key` does (case aside, `_` for a space): the whole
    /// name first, then the part of exactly one name.
    pub fn find_player(&self, text: &str) -> Result<PlayerId, FindPlayerError> {
        let text = text.trim();
        if text.is_empty() {
            return Err(FindPlayerError::Empty);
        }
        if text.bytes().all(|b| b.is_ascii_digit()) {
            return text
                .parse()
                .ok()
                .map(PlayerId)
                .filter(|&id| self.player(id).is_some())
                .ok_or_else(|| FindPlayerError::NoSuchId(text.to_string()));
        }
        let key = name_key(text);
        let mut named: Vec<(PlayerId, String, String)> = self
            .players()
            .into_iter()
            .map(|view| {
                let name = name_str(&view.name);
                (view.id, name_key(&name), name)
            })
            .collect();
        if let Some(&(id, ..)) = named.iter().find(|(_, held, _)| *held == key) {
            return Ok(id);
        }
        named.retain(|(_, held, _)| held.contains(&key));
        match named.as_slice() {
            [] => Err(FindPlayerError::NoMatch(text.to_string())),
            [(id, ..)] => Ok(*id),
            _ => {
                named.sort_by_key(|(id, ..)| id.0);
                Err(FindPlayerError::Ambiguous {
                    text: text.to_string(),
                    players: named.into_iter().map(|(id, _, name)| (id, name)).collect(),
                })
            }
        }
    }

    /// What a connected player is doing in the world.
    pub fn player_life_state(&self, id: PlayerId) -> Option<PlayerLifeState> {
        self.roster.player_life_state(id.0)
    }

    /// The smoothed round trip of a player's connection in ms: keepalive pongs once a second and acks of reliable events;
    /// None before the first sample. Its client can understate or overstate it: advisory.
    pub fn player_ping(&self, id: PlayerId) -> Option<u32> {
        self.roster.player_rtt(id.0).map(|rtt| rtt.as_millis() as u32)
    }

    /// The IP address of a player's connection, as `PendingPlayerView::ip` gives it; None if not connected.
    pub fn player_ip(&self, id: PlayerId) -> Option<IpAddr> {
        self.roster.addr_of(id.0).map(|a| a.ip())
    }

    /// The living player this player aims at and is shown to, per its latest frame.
    pub fn player_aim_target(&self, id: PlayerId) -> Option<PlayerId> {
        self.roster.player_aim_target(id.0).map(PlayerId)
    }

    /// The vehicle or object the player stands on, as its latest frame named it and the server took it (ADR 0128).
    pub fn player_carrier(&self, id: PlayerId) -> Option<PlayerCarrier> {
        let carrier = self.roster.player_carrier(id.0)?;
        Some(match carrier.kind {
            CarrierKind::Vehicle { carriage } => PlayerCarrier::Vehicle {
                vehicle: VehicleId(carrier.id),
                carriage,
                offset: carrier.offset,
            },
            CarrierKind::Object => PlayerCarrier::Object {
                object: ObjectId(carrier.id),
                offset: carrier.offset,
            },
        })
    }

    /// Sets a player's server-owned wanted level (0..=6), delivered on its reliable lane. Rejects an
    /// out-of-range level before touching the roster.
    pub fn set_wanted(&mut self, id: PlayerId, level: u8) -> Result<Send, ApiError> {
        if level > MAX_WANTED_LEVEL {
            return Err(ApiError::InvalidWantedLevel(level));
        }
        self.roster.set_wanted(id.0, level).map_err(ApiError::reliable(id))
    }

    /// Absolute money, kept across respawn (unlike wanted). Rejects amounts outside MIN_MONEY..=MAX_MONEY.
    pub fn set_money(&mut self, id: PlayerId, amount: i32) -> Result<Send, ApiError> {
        if !(MIN_MONEY..=MAX_MONEY).contains(&amount) {
            return Err(ApiError::InvalidMoney(amount));
        }
        self.roster.set_money(id.0, amount).map_err(ApiError::reliable(id))
    }

    /// Relative money; the result is clamped into MIN_MONEY..=MAX_MONEY (saturating, no wrap).
    pub fn give_money(&mut self, id: PlayerId, delta: i32) -> Result<Send, ApiError> {
        self.roster.give_money(id.0, delta).map_err(ApiError::reliable(id))
    }

    /// Teleports a player (the client applies it and settles streaming). Validates the point like a spawn point. `area`
    /// is also the destination interior, so the player's scope follows it. Refused (`PlayerNotAlive`) from the player's
    /// death, counted or reported, until its client confirms the respawn: the respawn point is `set_respawn`'s. Returns
    /// the teleport plus pickup stream deltas.
    pub fn teleport(&mut self, id: PlayerId, pos: [f32; 3], heading: f32, area: i32) -> Result<Vec<Send>, ApiError> {
        check_spawn_point(&SpawnPoint {
            pos,
            heading,
            interior: area,
        })?;
        self.check_teleport(id)?;
        self.roster
            .teleport(id.0, pos, heading, area, false, None)
            .map_err(ApiError::reliable(id))
    }

    /// As `teleport`, standing the player on the ground under `pos` x, y: its client finds the height. `pos` z is where
    /// the server takes the player to be until its client reports where it landed.
    pub fn teleport_to_ground(
        &mut self,
        id: PlayerId,
        pos: [f32; 3],
        heading: f32,
        area: i32,
    ) -> Result<Vec<Send>, ApiError> {
        check_spawn_point(&SpawnPoint {
            pos,
            heading,
            interior: area,
        })?;
        self.check_teleport(id)?;
        self.roster
            .teleport(id.0, pos, heading, area, true, None)
            .map_err(ApiError::reliable(id))
    }

    // A teleport reaches only a player who is not dead: its client drops one that arrives before its respawn.
    fn check_teleport(&self, id: PlayerId) -> Result<(), ApiError> {
        match self.roster.takes_teleport(id.0) {
            None => Err(ApiError::PlayerNotFound(id)),
            Some(false) => Err(ApiError::PlayerNotAlive(id)),
            Some(true) => Ok(()),
        }
    }

    /// The waypoint (x, y) on the player's map: the last its client reported or `set_waypoint` put there.
    pub fn waypoint(&self, id: PlayerId) -> Result<Option<[f32; 2]>, ApiError> {
        self.roster.waypoint(id.0).ok_or(ApiError::PlayerNotFound(id))
    }

    /// Puts a waypoint (x, y) on the player's map, None takes it off. Raises no `player_waypoint`.
    pub fn set_waypoint(&mut self, id: PlayerId, waypoint: Option<[f32; 2]>) -> Result<Vec<Send>, ApiError> {
        if waypoint.is_some_and(|p| !waypoint_ok(p)) {
            return Err(ApiError::InvalidPosition);
        }
        self.roster.set_waypoint(id.0, waypoint).map_err(ApiError::reliable(id))
    }

    /// Sets a player's virtual world: server-only, no packet, no move; only which pickups it sees. Returns the stream deltas
    /// (possibly empty).
    pub fn set_virtual_world(&mut self, id: PlayerId, virtual_world: u32) -> Result<Vec<Send>, ApiError> {
        let mut out = if self.player(id).is_some_and(|p| p.virtual_world != virtual_world) {
            self.end_visit_of(id)
        } else {
            Vec::new()
        };
        match self.roster.set_virtual_world(id.0, virtual_world) {
            Some(sends) => {
                out.extend(sends);
                Ok(out)
            }
            None => Err(ApiError::PlayerNotFound(id)),
        }
    }

    /// Absolute health SET (ADR 0045): may lower; 0 kills (the server counts the death). Validated
    /// 0..=MAX_VITAL_SET; refused (`PlayerNotAlive`) outside a life the server counts: before the first frame of a new
    /// life, dead, or counted dead.
    pub fn set_health(&mut self, id: PlayerId, value: f32) -> Result<Send, ApiError> {
        self.set_vital(id, Vital::Health, value)
    }

    /// Sets a player's armor to an ABSOLUTE value — same semantics as `set_health`, applied to armor.
    pub fn set_armor(&mut self, id: PlayerId, value: f32) -> Result<Send, ApiError> {
        self.set_vital(id, Vital::Armor, value)
    }

    /// The game skin whose rules apply to a ped wearing `model`: the base of a resource ped model (ADR 0080), `model`
    /// itself for any other number.
    pub fn ped_rules_skin(&self, model: u32) -> u32 {
        self.roster.resource_ped_base(model).map_or(model, u32::from)
    }

    /// Whether players and actors may wear `model`: a validated skin of the game or a ped model of a running resource
    /// (ADR 0080).
    pub(super) fn skin_ok(&self, model: u32) -> bool {
        is_allowed_skin(model) || self.roster.resource_ped_base(model).is_some()
    }

    /// Sets `{model, variant}`; others see it via `PlayerTraits`. `model` must be a validated normal or special skin
    /// or a resource ped model; `variant` must be non-zero (0 can't be synced deterministically). No per-model variant
    /// range; a resource ped model has no variations.
    pub fn set_skin(&mut self, id: PlayerId, model: u32, variant: u16) -> Result<Send, ApiError> {
        if !self.skin_ok(model) {
            return Err(ApiError::InvalidSkin(model));
        }
        if variant == 0 {
            return Err(ApiError::InvalidVariant(variant));
        }
        self.roster
            .set_skin(id.0, model, variant)
            .map_err(ApiError::reliable(id))
    }

    /// Shows or hides the player's nametag for everyone but viewers with their own say. Valid in any life state; kept
    /// across respawns, gone on a disconnect.
    pub fn set_nametag_visible(&mut self, id: PlayerId, visible: bool) -> Result<Vec<Send>, ApiError> {
        nametag_sends(self.roster.set_nametag_visible(id.0, visible), id)
    }

    /// Shows or hides the player's nametag for one viewer (None: as for everyone). Gone when either player disconnects.
    pub fn set_nametag_visible_for(
        &mut self,
        id: PlayerId,
        viewer: PlayerId,
        visible: Option<bool>,
    ) -> Result<Vec<Send>, ApiError> {
        if self.player(viewer).is_none() {
            return Err(ApiError::PlayerNotFound(viewer));
        }
        nametag_sends(self.roster.set_nametag_visible_for(id.0, viewer.0, visible), id)
    }

    /// Whether `viewer` sees the player's nametag when in range and in sight.
    pub fn nametag_visible_for(&self, id: PlayerId, viewer: PlayerId) -> Result<bool, ApiError> {
        if self.player(viewer).is_none() {
            return Err(ApiError::PlayerNotFound(viewer));
        }
        self.roster
            .nametag_shown_to(id.0, viewer.0)
            .ok_or(ApiError::PlayerNotFound(id))
    }

    /// Shows `text` on the player's nametag instead of its name (None: the name again). One line, no control or format
    /// characters, under `NAMETAG_TEXT_LEN` bytes.
    pub fn set_nametag_text(&mut self, id: PlayerId, text: Option<&str>) -> Result<Vec<Send>, ApiError> {
        let field = match text {
            Some(text) => {
                let clean = crate::text::sanitize_chat(text.as_bytes()).unwrap_or_default();
                if clean.is_empty() {
                    return Err(ApiError::InvalidNametag("empty text"));
                }
                text_field(&clean).ok_or(ApiError::InvalidNametag("text too long"))?
            }
            None => [0; NAMETAG_TEXT_LEN],
        };
        nametag_sends(self.roster.set_nametag_text(id.0, field), id)
    }

    /// How far from the camera the player's nametag shows, in meters (0 < distance <= `MAX_NAMETAG_DISTANCE`).
    pub fn set_nametag_distance(&mut self, id: PlayerId, distance: f32) -> Result<Vec<Send>, ApiError> {
        if !crate::protocol::nametag_distance_ok(distance) {
            return Err(ApiError::InvalidNametag("distance out of range"));
        }
        nametag_sends(self.roster.set_nametag_distance(id.0, distance), id)
    }

    /// The player's color on its nametag and the player list, 0xRRGGBB; None leaves it to its team, then the theme. Kept
    /// across respawns, gone on a disconnect. Valid in any life state.
    pub fn set_player_color(&mut self, id: PlayerId, color: Option<u32>) -> Result<Vec<Send>, ApiError> {
        if color.is_some_and(|c| c > UI_COLOR_MAX) {
            return Err(ApiError::InvalidNametag("color out of range"));
        }
        if !self.roster.set_player_color(id.0, color) {
            return Err(ApiError::PlayerNotFound(id));
        }
        Ok(self.roster.sync_player_colors())
    }

    /// Renames the player, by the rules of a name it could join with and free among the others whatever the case and with
    /// `_` for a space. Valid in
    /// any life state; lasts until it disconnects. Lines already in chat and the kill feed keep the old name.
    pub fn set_player_name(&mut self, id: PlayerId, name: &str) -> Result<Vec<Send>, ApiError> {
        if name.len() > NAME_LEN {
            return Err(ApiError::InvalidPlayerName("too long"));
        }
        let mut field = [0; NAME_LEN];
        field[..name.len()].copy_from_slice(name.as_bytes());
        let clean = crate::text::valid_name(&field).ok_or(ApiError::InvalidPlayerName(
            "3 to 32 printable characters, words apart by one space",
        ))?;
        let addr = self.roster.addr_of(id.0).ok_or(ApiError::PlayerNotFound(id))?;
        if self.roster.name_taken(addr, &clean) {
            return Err(ApiError::PlayerNameTaken);
        }
        Ok(self.roster.set_player_name(id.0, field))
    }

    /// Shows `text` over the player to the others for `time_ms` (1..=`CHAT_BUBBLE_MAX_MS`); a new one replaces the last.
    /// One paragraph, no control or format characters, under `CHAT_BUBBLE_TEXT_LEN` bytes. `color` 0xRRGGBB, None draws the
    /// theme's; `distance` in meters from the camera (0 < distance <= `MAX_NAMETAG_DISTANCE`), None is the nametag's
    /// default. Shows with the nametag hidden too; valid in any life state.
    pub fn set_chat_bubble(
        &mut self,
        id: PlayerId,
        text: &str,
        time_ms: u32,
        color: Option<u32>,
        distance: Option<f32>,
    ) -> Result<Vec<Send>, ApiError> {
        let clean = crate::text::sanitize_chat(text.as_bytes()).ok_or(ApiError::InvalidChatBubble("empty text"))?;
        let text = text_field(&clean).ok_or(ApiError::InvalidChatBubble("text too long"))?;
        if time_ms == 0 || time_ms > CHAT_BUBBLE_MAX_MS {
            return Err(ApiError::InvalidChatBubble("time out of range"));
        }
        if color.is_some_and(|c| c > UI_COLOR_MAX) {
            return Err(ApiError::InvalidChatBubble("color out of range"));
        }
        let distance = distance.unwrap_or(NAMETAG_DEFAULT_DISTANCE);
        if !crate::protocol::nametag_distance_ok(distance) {
            return Err(ApiError::InvalidChatBubble("distance out of range"));
        }
        let bubble = ChatBubble {
            text,
            color: color.unwrap_or(PLAYER_COLOR_DEFAULT),
            distance,
            expires_at: self.roster.now() + Duration::from_millis(u64::from(time_ms)),
        };
        nametag_sends(self.roster.set_chat_bubble(id.0, Some(bubble)), id)
    }

    /// Takes the text over the player down before its time.
    pub fn clear_chat_bubble(&mut self, id: PlayerId) -> Result<Vec<Send>, ApiError> {
        nametag_sends(self.roster.set_chat_bubble(id.0, None), id)
    }

    /// Records the per-death respawn decision (ADR 0020): how long to hold the player dead (`delay` from the death commit)
    /// and where to respawn (`spawn`). Policy only, no `Send`: the grant rides the client-requested respawn path. Overrides
    /// the core defaults. Valid only while dead (`PlayerNotDead` otherwise); validates the point. Consumed on the grant,
    /// dropped on disconnect.
    pub fn set_respawn(&mut self, id: PlayerId, delay: Duration, spawn: SpawnPoint) -> Result<(), ApiError> {
        check_spawn_point(&spawn)?;
        match self.roster.set_respawn(id.0, delay, spawn) {
            Ok(()) => Ok(()),
            Err(RespawnSetError::NotFound) => Err(ApiError::PlayerNotFound(id)),
            Err(RespawnSetError::NotDead) => Err(ApiError::PlayerNotDead(id)),
        }
    }

    /// Additive health: `amount` added, clamped to `max`, never lowering (unlike `set_health`). Validated (finite, > 0,
    /// within the sanity cap); refused like `set_health` outside a life the server counts.
    pub fn add_health(&mut self, id: PlayerId, amount: f32, max: f32) -> Result<Send, ApiError> {
        self.grant(id, Grant::Health { amount, max })
    }

    /// Adds armor ADDITIVELY — same semantics as `add_health`, applied to armor.
    pub fn add_armor(&mut self, id: PlayerId, amount: f32, max: f32) -> Result<Send, ApiError> {
        self.grant(id, Grant::Armor { amount, max })
    }

    // Shared delivery for the named grant verbs (`give_weapon`/`add_health`/`add_armor`): validate the internal
    // `Grant`, then enqueue the recipient-implicit packet. Private — callers use the named verbs, not a generic grant.
    pub(super) fn grant(&mut self, id: PlayerId, grant: Grant) -> Result<Send, ApiError> {
        validate_grant(&grant)?;
        if matches!(grant, Grant::Health { .. } | Grant::Armor { .. }) {
            self.check_vital_commands(id)?;
        }
        self.roster.grant_to(id.0, grant).map_err(ApiError::reliable(id))
    }

    // A health or armor command reaches only a life the server counts: its client would drop it, or apply it to a life
    // already over.
    fn check_vital_commands(&self, id: PlayerId) -> Result<(), ApiError> {
        match self.roster.takes_vital_commands(id.0) {
            None => Err(ApiError::PlayerNotFound(id)),
            Some(false) => Err(ApiError::PlayerNotAlive(id)),
            Some(true) => Ok(()),
        }
    }

    // Shared absolute-set funnel for both vitals: validate the value, then enqueue the recipient-implicit packet.
    fn set_vital(&mut self, id: PlayerId, vital: Vital, value: f32) -> Result<Send, ApiError> {
        if !value.is_finite() || !(0.0..=MAX_VITAL_SET).contains(&value) {
            return Err(ApiError::InvalidVital(value));
        }
        self.check_vital_commands(id)?;
        self.roster
            .set_vital(id.0, vital, value)
            .map_err(ApiError::reliable(id))
    }

    /// Creates a team, with no members. `color` is 0xRRGGBB.
    pub fn add_team(&mut self, name: &str, color: u32, friendly_fire: bool) -> Result<TeamId, ApiError> {
        validate_team_fields(name, color)?;
        self.roster
            .add_team(name.to_owned(), color, friendly_fire)
            .map(TeamId)
            .ok_or(ApiError::TooManyPrimitives)
    }

    /// Removes a team; its members go teamless.
    pub fn remove_team(&mut self, id: TeamId) -> Result<Vec<Send>, ApiError> {
        if !self.roster.remove_team(id.0) {
            return Err(ApiError::TeamNotFound(id));
        }
        Ok(self.roster.sync_player_colors())
    }

    pub fn team(&self, id: TeamId) -> Option<TeamView> {
        self.roster.team(id.0).map(|t| TeamView {
            name: t.name.clone(),
            color: t.color,
            friendly_fire: t.friendly_fire,
        })
    }

    pub fn set_team_name(&mut self, id: TeamId, name: &str) -> Result<(), ApiError> {
        let team = self.roster.team_mut(id.0).ok_or(ApiError::TeamNotFound(id))?;
        validate_team_fields(name, team.color)?;
        team.name = name.to_owned();
        Ok(())
    }

    /// `color` is 0xRRGGBB.
    pub fn set_team_color(&mut self, id: TeamId, color: u32) -> Result<Vec<Send>, ApiError> {
        let team = self.roster.team_mut(id.0).ok_or(ApiError::TeamNotFound(id))?;
        validate_team_fields(&team.name, color)?;
        team.color = color;
        Ok(self.roster.sync_player_colors())
    }

    /// With friendly fire off, members deal each other no damage: every client refuses it before it applies, and the
    /// server neither credits a report of it nor accepts a stealth kill. A vehicle is not protected: blown up by a
    /// teammate, it still kills those inside, and the teammate is not their killer.
    pub fn set_team_friendly_fire(&mut self, id: TeamId, friendly_fire: bool) -> Result<(), ApiError> {
        self.roster
            .set_team_friendly_fire(id.0, friendly_fire)
            .then_some(())
            .ok_or(ApiError::TeamNotFound(id))
    }

    /// The members in id order, or `None` if the team is gone.
    pub fn team_players(&self, id: TeamId) -> Option<Vec<PlayerId>> {
        let players = self.roster.team_players(id.0)?;
        Some(players.into_iter().map(PlayerId).collect())
    }

    /// Moves a player to a team, or out of its team with `None`. Valid in any life state.
    pub fn set_player_team(&mut self, id: PlayerId, team: Option<TeamId>) -> Result<Vec<Send>, ApiError> {
        if let Some(t) = team
            && self.roster.team(t.0).is_none()
        {
            return Err(ApiError::TeamNotFound(t));
        }
        if !self.roster.set_player_team(id.0, team.map(|t| t.0)) {
            return Err(ApiError::PlayerNotFound(id));
        }
        Ok(self.roster.sync_player_colors())
    }

    /// Server text line to one player (replies, notices) in the theme's text color; truncated to CHAT_LEN on a char
    /// boundary.
    pub fn send_message(&mut self, id: PlayerId, text: &str) -> Result<Send, ApiError> {
        self.send_message_segments(id, &[(text, None)])
    }

    /// The same line built of colored runs (`None` = the theme's text color, else 0xRRGGBB); at most `CHAT_SEGMENTS`, empty
    /// runs do not count. The line is truncated like `send_message`, runs past the cut are dropped.
    pub fn send_message_segments(&mut self, id: PlayerId, runs: &[(&str, Option<u32>)]) -> Result<Send, ApiError> {
        let (text, segment_count, segments) = message_line(runs)?;
        self.roster
            .send_message(id.0, text, segment_count, segments)
            .map_err(ApiError::reliable(id))
    }

    /// The `send_message_segments` line to the players who hold the listed ids now (an id is reused once its player
    /// leaves), each on its own stream. An id nobody holds is skipped, a duplicate gets one line, a full queue skips that
    /// recipient; only an invalid line fails.
    pub fn send_message_to(
        &mut self,
        recipients: &ChatRecipients,
        runs: &[(&str, Option<u32>)],
    ) -> Result<Vec<Send>, ApiError> {
        let (text, segment_count, segments) = message_line(runs)?;
        Ok(self
            .roster
            .send_message_to(text, segment_count, segments, |id| recipients.includes(PlayerId(id))))
    }

    /// Default chat broadcast to everyone including the sender, attributed; called by `event_dispatch` for uncancelled lines.
    /// Empty if the sender is gone.
    pub fn broadcast_chat(&mut self, sender_id: PlayerId, text: &str) -> Vec<Send> {
        self.send_chat(sender_id, &ChatRecipients::Everyone, text)
            .unwrap_or_default()
    }

    /// Chat line attributed to `sender` in its color of now, not a server line: goes through the chat policy, truncated to
    /// CHAT_LEN on a char boundary. A recipient who left is skipped; the sender gets it only if chosen.
    pub fn send_chat(
        &mut self,
        sender: PlayerId,
        recipients: &ChatRecipients,
        text: &str,
    ) -> Result<Vec<Send>, ApiError> {
        let summary = self
            .roster
            .player_summary(sender.0)
            .ok_or(ApiError::PlayerNotFound(sender))?;
        let clean = crate::text::sanitize_chat(text.as_bytes()).ok_or(ApiError::EmptyChatLine)?;
        let mut buf = [0u8; CHAT_LEN];
        let mut n = clean.len().min(CHAT_LEN);
        while n > 0 && !clean.is_char_boundary(n) {
            n -= 1;
        }
        buf[..n].copy_from_slice(&clean.as_bytes()[..n]);
        Ok(self
            .roster
            .send_chat(sender.0, summary.name, summary.nametag.color, buf, |id| {
                recipients.includes(PlayerId(id))
            })
            .into_iter()
            .collect())
    }
}
