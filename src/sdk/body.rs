//! A player's body: animations, walking and fighting styles, physics, effects, stats and sounds.

use crate::ids::PlayerId;
use crate::protocol::ATTACH_NONE;
use crate::protocol::pos_in_world;
use crate::protocol::{
    ANIM_FLAG_DONT_INTERRUPT, ANIM_FLAG_FREEZE, ANIM_FLAG_LOCK_X, ANIM_FLAG_LOCK_Y, ANIM_FLAG_LOOP,
    ANIM_FLAG_RETAIN_STATE, ANIM_NAME_LEN, MAX_ANIM_SPEED, MAX_PLAYER_STAT, Outbound, SPECIAL_ACTION_BEER,
    SPECIAL_ACTION_CARRY, SPECIAL_ACTION_CUFFED, SPECIAL_ACTION_DANCE1, SPECIAL_ACTION_DANCE2, SPECIAL_ACTION_DANCE3,
    SPECIAL_ACTION_DANCE4, SPECIAL_ACTION_HANDS_UP, SPECIAL_ACTION_JETPACK, SPECIAL_ACTION_NONE, SPECIAL_ACTION_PHONE,
    SPECIAL_ACTION_SMOKE, SPECIAL_ACTION_SPRUNK, SPECIAL_ACTION_URINATE, SPECIAL_ACTION_WINE, audio_stream_distance_ok,
    audio_stream_volume_ok, gravity_ok, is_fighting_style, set_velocity_ok, sound_ok, world_bounds_ok, world_sound_ok,
};
use crate::protocol::{GHOST_EVERYONE, GHOST_NONE};
use crate::protocol::{controls_ok, damage_proof_ok};
use crate::roster::{AnimState, STEPS_PER_SECOND, VisibilityError};
use crate::send::Send;
use crate::sounds::SoundPlace;

use super::ServerApi;
use super::error::ApiError;
use super::sounds::StreamSource;

// Walking styles: 0 default, 54..=70 the player/weapon-pose gaits, 118..=138 the ped walk styles (127 = blindman). Ids
// in between are non-gait anim groups and are rejected.
pub(super) fn is_allowed_walking_style(style: u8) -> bool {
    style == 0 || (54..=70).contains(&style) || (118..=138).contains(&style)
}

/// A skin's native walking style as a `set_walking_style` value: every player defaults to the plain player gait, so a
/// gamemode wanting per-skin walks calls this on skin assignment. Data: `peds.ide` anim groups mapped onto the
/// `animgrp.dat` order (118..=138). Special skins walk as `man`; CJ (0) and unknown
/// ids return 0.
#[rustfmt::skip]
pub fn default_walking_style_for_skin(skin: u32) -> u8 {
    match skin {
        // man
        7 | 14..=18 | 20 | 23..=27 | 29 | 30 | 32..=37 | 43..=48 | 50..=52 | 57..=61 | 66..=68 | 70..=73 |
        77..=84 | 94 | 95 | 98 | 100 | 101 | 111..=113 | 117 | 118 | 120 | 125..=128 | 132 | 133 | 135..=137 |
        142 | 146 | 147 | 153..=156 | 158 | 159 | 161 | 163..=168 | 170 | 171 | 176 | 177 | 179..=189 | 200 |
        202..=204 | 206 | 212 | 213 | 217 | 220..=223 | 227..=230 | 234..=236 | 239..=242 | 247..=250 |
        252..=255 | 258..=262 | 264 => 118,
        // special story characters (peds.ide special01..09: man)
        1..=4 | 6 | 8 | 42 | 65 | 86 | 119 | 149 | 208 | 265..=273 | 289..=299 => 118,
        // oldman
        49 | 62 | 134 | 160 | 162 | 209 | 210 => 120,
        // gang1
        19 | 21 | 102 | 104 | 106 | 108 | 110 | 114 | 116 | 121 | 123 | 124 | 143 | 173 | 175 => 121,
        // gang2
        22 | 28 | 103 | 105 | 107 | 109 | 115 | 122 | 144 | 174 => 122,
        // jogger
        96 | 97 => 125,
        // swat (medics/firemen/cops/fbi/army included)
        274..=288 => 128,
        // woman
        9 | 11 | 13 | 38 | 41 | 55 | 56 | 69 | 138..=140 | 145 | 157 | 191 | 195 | 198 | 199 | 201 | 205 | 211 |
        214..=216 | 218 | 219 | 224..=226 | 231..=233 | 251 | 263 | 306..=309 => 129,
        // busywoman
        141 | 148 | 150 | 172 | 190 => 131,
        // sexywoman
        12 | 40 | 76 | 87 | 91 | 93 | 131 | 151 | 169 | 178 | 192..=194 | 244 | 246 | 256 | 257 => 132,
        // pro
        63 | 64 | 75 | 85 | 152 | 207 | 237 | 238 | 243 | 245 => 133,
        // oldwoman
        53 | 54 | 88 | 129 | 130 | 196 | 197 => 134,
        // jogwoman
        90 => 136,
        // oldfatwoman
        10 | 31 | 39 | 89 => 137,
        // skate
        92 | 99 => 138,
        // CJ (0, native physique-based player gait) and anything without data
        _ => 0,
    }
}

// Packs `AnimationParams` into the wire `ANIM_FLAG_*` bits.
pub(super) fn anim_flags(params: AnimationParams) -> u8 {
    (params.looped as u8)
        | ((params.lock_x as u8) << 1)
        | ((params.lock_y as u8) << 2)
        | ((params.freeze as u8) << 3)
        | ((!params.interruptable as u8) << 4)
        | ((params.retain_state as u8) << 5)
}

pub(super) fn anim_params(delta: f32, flags: u8, time_ms: u32) -> AnimationParams {
    AnimationParams {
        delta,
        looped: flags & ANIM_FLAG_LOOP != 0,
        lock_x: flags & ANIM_FLAG_LOCK_X != 0,
        lock_y: flags & ANIM_FLAG_LOCK_Y != 0,
        freeze: flags & ANIM_FLAG_FREEZE != 0,
        time_ms,
        interruptable: flags & ANIM_FLAG_DONT_INTERRUPT == 0,
        retain_state: flags & ANIM_FLAG_RETAIN_STATE != 0,
    }
}

/// A rectangle a player keeps to (`set_world_bounds`): (min, max) x/y.
pub type WorldBounds = ([f32; 2], [f32; 2]);

/// A stat of a player's body (`set_player_stat`), 0..=`MAX_PLAYER_STAT`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlayerStat {
    /// How long it sprints and swims fast.
    Stamina,
    /// How long it holds its breath under water.
    LungCapacity,
}

/// A player's special action (`set_special_action`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpecialAction {
    None,
    Jetpack,
    /// Standing with the hands up.
    HandsUp,
    /// Holding a phone to the ear; the player still walks.
    Phone,
    /// Dancing in place in one of four styles; the direction keys play moves.
    Dance1,
    Dance2,
    Dance3,
    Dance4,
    /// Carrying with both arms; the player walks, but does not sprint or jump.
    Carry,
    /// Holding a beer bottle; the attack key takes a sip, and each sip makes the player more drunk.
    Beer,
    /// Holding a cigarette; the attack key takes a puff.
    Smoke,
    /// Holding a wine bottle; the attack key takes a sip, and each sip makes the player more drunk.
    Wine,
    /// Holding a Sprunk can; the attack key takes a sip.
    Sprunk,
    /// Hands cuffed behind the back: no weapons, punches or climbing, and a vehicle only as a passenger. Kept in a
    /// vehicle; a driver cannot take it.
    Cuffed,
    /// Urinating in place.
    Urinate,
}

impl SpecialAction {
    fn wire(self) -> u8 {
        match self {
            SpecialAction::None => SPECIAL_ACTION_NONE,
            SpecialAction::Jetpack => SPECIAL_ACTION_JETPACK,
            SpecialAction::HandsUp => SPECIAL_ACTION_HANDS_UP,
            SpecialAction::Phone => SPECIAL_ACTION_PHONE,
            SpecialAction::Dance1 => SPECIAL_ACTION_DANCE1,
            SpecialAction::Dance2 => SPECIAL_ACTION_DANCE2,
            SpecialAction::Dance3 => SPECIAL_ACTION_DANCE3,
            SpecialAction::Dance4 => SPECIAL_ACTION_DANCE4,
            SpecialAction::Carry => SPECIAL_ACTION_CARRY,
            SpecialAction::Beer => SPECIAL_ACTION_BEER,
            SpecialAction::Smoke => SPECIAL_ACTION_SMOKE,
            SpecialAction::Wine => SPECIAL_ACTION_WINE,
            SpecialAction::Sprunk => SPECIAL_ACTION_SPRUNK,
            SpecialAction::Cuffed => SPECIAL_ACTION_CUFFED,
            SpecialAction::Urinate => SPECIAL_ACTION_URINATE,
        }
    }

    pub(super) fn from_wire(action: u8) -> SpecialAction {
        match action {
            SPECIAL_ACTION_JETPACK => SpecialAction::Jetpack,
            SPECIAL_ACTION_HANDS_UP => SpecialAction::HandsUp,
            SPECIAL_ACTION_PHONE => SpecialAction::Phone,
            SPECIAL_ACTION_DANCE1 => SpecialAction::Dance1,
            SPECIAL_ACTION_DANCE2 => SpecialAction::Dance2,
            SPECIAL_ACTION_DANCE3 => SpecialAction::Dance3,
            SPECIAL_ACTION_DANCE4 => SpecialAction::Dance4,
            SPECIAL_ACTION_CARRY => SpecialAction::Carry,
            SPECIAL_ACTION_BEER => SpecialAction::Beer,
            SPECIAL_ACTION_SMOKE => SpecialAction::Smoke,
            SPECIAL_ACTION_WINE => SpecialAction::Wine,
            SPECIAL_ACTION_SPRUNK => SpecialAction::Sprunk,
            SPECIAL_ACTION_CUFFED => SpecialAction::Cuffed,
            SPECIAL_ACTION_URINATE => SpecialAction::Urinate,
            _ => SpecialAction::None,
        }
    }
}

/// Upper bound for `AnimationParams.time_ms`: a product sanity-bound for one scripted animation
/// (10 minutes), not an engine limit.
pub const MAX_ANIM_TIME_MS: u32 = 600_000;

/// `apply_animation` parameters. `delta` = blend-in rate; `time_ms` 0 = to the end (forever when looped). `freeze`
/// holds the last frame and is never cancelled by movement (only `clear_animations`). `interruptable = false` makes the
/// client task refuse interruption and also disables the movement cancel; `retain_state` re-ducks at the end if ducked at
/// apply.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AnimationParams {
    pub delta: f32,
    pub looped: bool,
    pub lock_x: bool,
    pub lock_y: bool,
    pub freeze: bool,
    pub time_ms: u32,
    pub interruptable: bool,
    pub retain_state: bool,
}

/// Read-back of the stored current animation; `progress` mirrors the last `set_animation_progress` only (live playback
/// is not tracked).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PlayerAnimation {
    pub lib: [u8; ANIM_NAME_LEN],
    pub name: [u8; ANIM_NAME_LEN],
    pub params: AnimationParams,
    pub speed: f32,
    pub progress: f32,
}

// Maps the roster-stored animation state to the public read-back (unpacks the wire flag bits).
pub(super) fn animation_view(a: AnimState) -> PlayerAnimation {
    PlayerAnimation {
        lib: a.lib,
        name: a.name,
        params: anim_params(a.delta, a.flags, a.time_ms),
        speed: a.speed,
        progress: a.progress,
    }
}

/// Validates + packs an animation lib/name into its fixed NUL-padded wire field: 1..=ANIM_NAME_LEN-1
/// printable ASCII characters (IFP and animation names are short identifiers; the trailing NUL always survives).
pub(super) fn anim_name_field(s: &str) -> Result<[u8; ANIM_NAME_LEN], ApiError> {
    let bytes = s.as_bytes();
    if bytes.is_empty() || bytes.len() > ANIM_NAME_LEN - 1 || !bytes.iter().all(|b| (0x21..=0x7E).contains(b)) {
        return Err(ApiError::InvalidAnimName);
    }
    let mut field = [0u8; ANIM_NAME_LEN];
    field[..bytes.len()].copy_from_slice(bytes);
    Ok(field)
}

/// Whom a player passes through (`ServerApi::set_ghost`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GhostMode {
    /// It collides with everyone, except those who pass through every player.
    Off,
    /// It passes through every player.
    Everyone,
    /// It passes through the players of the same group, 1 ..= `u32::MAX - 1`.
    Group(u32),
}

impl GhostMode {
    pub(super) fn from_wire(ghost: u32) -> Self {
        match ghost {
            GHOST_NONE => GhostMode::Off,
            GHOST_EVERYONE => GhostMode::Everyone,
            group => GhostMode::Group(group),
        }
    }

    fn to_wire(self) -> Result<u32, ApiError> {
        match self {
            GhostMode::Off => Ok(GHOST_NONE),
            GhostMode::Everyone => Ok(GHOST_EVERYONE),
            GhostMode::Group(group @ (GHOST_NONE | GHOST_EVERYONE)) => Err(ApiError::InvalidGhostGroup(group)),
            GhostMode::Group(group) => Ok(group),
        }
    }
}

impl ServerApi<'_> {
    /// Plays a named IFP animation, broadcast to every client including the subject. The server has no catalog: it
    /// validates the form (printable ASCII names below ANIM_NAME_LEN, finite positive `delta`, capped `time_ms`); unknown
    /// names are a silent client no-op. Rejected in PreSpawn (`PlayerNotSpawned`) and while dead (`PlayerNotAlive`). Stored as
    /// the current animation: late joiners get a replay; cleared by `clear_animations`, death and movement.
    pub fn apply_animation(
        &mut self,
        id: PlayerId,
        lib: &str,
        name: &str,
        params: AnimationParams,
    ) -> Result<Vec<Send>, ApiError> {
        let (lib_field, name_field) = (anim_name_field(lib)?, anim_name_field(name)?);
        self.resource_clip_ok(lib, name)?;
        let (lib, name) = (lib_field, name_field);
        if !params.delta.is_finite() || params.delta <= 0.0 {
            return Err(ApiError::InvalidAnimDelta(params.delta));
        }
        if params.time_ms > MAX_ANIM_TIME_MS {
            return Err(ApiError::InvalidAnimTime(params.time_ms));
        }
        let view = self.player(id).ok_or(ApiError::PlayerNotFound(id))?;
        if !view.spawned {
            // A broadcast on a PreSpawn subject would be silently lost (no ped exists anywhere yet) — reject
            // loudly instead of "succeeding" into nothing.
            return Err(ApiError::PlayerNotSpawned(id));
        }
        if !view.alive {
            return Err(ApiError::PlayerNotAlive(id));
        }
        Ok(self
            .roster
            .broadcast_apply_animation(id.0, lib, name, params.delta, anim_flags(params), params.time_ms))
    }

    /// Seeks the CURRENT animation to `progress` (0..=1), same addressing as `apply_animation`. `PlayerNotAnimating` when
    /// nothing plays, so a set never targets a finished animation.
    pub fn set_animation_progress(&mut self, id: PlayerId, progress: f32) -> Result<Vec<Send>, ApiError> {
        if !progress.is_finite() || !(0.0..=1.0).contains(&progress) {
            return Err(ApiError::InvalidAnimProgress(progress));
        }
        let view = self.player(id).ok_or(ApiError::PlayerNotFound(id))?;
        if !view.spawned {
            return Err(ApiError::PlayerNotSpawned(id));
        }
        if !view.alive {
            return Err(ApiError::PlayerNotAlive(id));
        }
        if view.animation.is_none() {
            return Err(ApiError::PlayerNotAnimating(id));
        }
        Ok(self.roster.broadcast_set_animation_progress(id.0, progress))
    }

    /// Re-paces the CURRENT animation (`speed` 0 paused ..= MAX_ANIM_SPEED); the stored speed rides the late-join replay.
    pub fn set_animation_speed(&mut self, id: PlayerId, speed: f32) -> Result<Vec<Send>, ApiError> {
        if !speed.is_finite() || !(0.0..=MAX_ANIM_SPEED).contains(&speed) {
            return Err(ApiError::InvalidAnimSpeed(speed));
        }
        let view = self.player(id).ok_or(ApiError::PlayerNotFound(id))?;
        if !view.spawned {
            return Err(ApiError::PlayerNotSpawned(id));
        }
        if !view.alive {
            return Err(ApiError::PlayerNotAlive(id));
        }
        if view.animation.is_none() {
            return Err(ApiError::PlayerNotAnimating(id));
        }
        Ok(self.roster.broadcast_set_animation_speed(id.0, speed))
    }

    /// Stops the named animation; same addressing and gates. No-op with nothing playing.
    pub fn clear_animations(&mut self, id: PlayerId) -> Result<Vec<Send>, ApiError> {
        let view = self.player(id).ok_or(ApiError::PlayerNotFound(id))?;
        if !view.spawned {
            return Err(ApiError::PlayerNotSpawned(id));
        }
        if !view.alive {
            return Err(ApiError::PlayerNotAlive(id));
        }
        Ok(self.roster.broadcast_clear_animations(id.0).into_iter().collect())
    }

    /// Sets the walking style (the move-anim group of the gait) under full player control, unlike `apply_animation`. 0 =
    /// default; valid ids are 54..=70 and 118..=138. Stored: the owner gets `SetWalkingStyle`, the others its
    /// `PlayerTraits`; kept across respawn. Valid in PreSpawn or dead.
    pub fn set_walking_style(&mut self, id: PlayerId, style: u8) -> Result<Send, ApiError> {
        if !is_allowed_walking_style(style) {
            return Err(ApiError::InvalidWalkingStyle(style));
        }
        self.roster
            .set_walking_style(id.0, style)
            .map_err(ApiError::reliable(id))
    }

    /// Sets the fighting style: the combo set of unarmed and brass-knuckle melee. Valid: 4 normal, 5 boxing, 6 kung fu,
    /// 7 knee-head, 15 grab-kick, 16 elbow. Stored: the owner gets `SetFightingStyle`, the others its
    /// `PlayerTraits`; kept across respawn and skin changes. Valid in PreSpawn or dead.
    pub fn set_fighting_style(&mut self, id: PlayerId, style: u8) -> Result<Send, ApiError> {
        if !is_fighting_style(style) {
            return Err(ApiError::InvalidFightingStyle(style));
        }
        self.roster
            .set_fighting_style(id.0, style)
            .map_err(ApiError::reliable(id))
    }

    /// Hides or restores the player's head. Stored: the owner gets `SetHeadless`, the others its `PlayerTraits`;
    /// kept across skin changes, cleared by the respawn grant. Valid in PreSpawn or dead.
    pub fn set_headless(&mut self, id: PlayerId, headless: bool) -> Result<Send, ApiError> {
        self.roster.set_headless(id.0, headless).map_err(ApiError::reliable(id))
    }

    /// Protects the player from the damage classes `classes` (`DAMAGE_PROOF_*`, at least one) or makes it vulnerable to
    /// them again; the other classes stay as they are. Its client refuses such damage before it applies, and the server
    /// credits none of it (ADR 0133). Stored: the owner gets `SetDamageProof`, the others its `PlayerTraits`; kept
    /// through death and respawn. No packet for no change. Valid in PreSpawn or dead.
    pub fn set_damage_proof(&mut self, id: PlayerId, classes: u8, proof: bool) -> Result<Vec<Send>, ApiError> {
        if classes == 0 || !damage_proof_ok(classes) {
            return Err(ApiError::InvalidDamageProofClasses(classes));
        }
        let current = self.roster.damage_proof_of(id.0).ok_or(ApiError::PlayerNotFound(id))?;
        let next = if proof { current | classes } else { current & !classes };
        let send = self
            .roster
            .set_damage_proof(id.0, next)
            .map_err(ApiError::reliable(id))?;
        Ok(send.into_iter().collect())
    }

    /// Lets the player and what it drives pass through the players `ghost` names, and through what they drive (ADR 0135).
    /// Everything else stays solid for it. Every client turns the collision of such pairs off, and the server credits no
    /// ram, run-over or rotor hit between them. Stored: the owner gets `SetGhost`, the others its `PlayerTraits` and the
    /// vehicle's `VehicleGhost`; kept through death and respawn. No packet for no change. Valid in PreSpawn or dead.
    pub fn set_ghost(&mut self, id: PlayerId, ghost: GhostMode) -> Result<Vec<Send>, ApiError> {
        self.roster
            .set_ghost(id.0, ghost.to_wire()?)
            .map_err(ApiError::reliable(id))
    }

    /// Hides the player from the others or shows it again; no packet for no change. A hidden player is streamed to nobody,
    /// and spectating it ends. The player still sees itself. Survives death; a disconnect ends it. A seated player cannot
    /// be hidden and a hidden one cannot be seated.
    pub fn set_visible(&mut self, id: PlayerId, visible: bool) -> Result<Vec<Send>, ApiError> {
        match self.roster.set_visible(id.0, visible) {
            Ok(out) => Ok(out),
            Err(VisibilityError::PlayerNotFound) => Err(ApiError::PlayerNotFound(id)),
            Err(VisibilityError::Seated) => Err(ApiError::PlayerInVehicle(id)),
        }
    }

    /// Takes the player's controls away or gives them back; no packet for no change. Its client does nothing by itself,
    /// its frames carry no input and stay within reach of where it stands, and its own shots and requests for a seat are
    /// refused; the gamemode can still move and seat it. The vehicle it drives is held like `set_vehicle_frozen` (not a
    /// train) until it is let go or leaves the wheel. Kept through death, cleared by the respawn grant, gone on a
    /// disconnect. Valid in PreSpawn or dead.
    pub fn set_frozen(&mut self, id: PlayerId, frozen: bool) -> Result<Vec<Send>, ApiError> {
        self.roster.set_frozen(id.0, frozen).map_err(ApiError::reliable(id))
    }

    /// Disables the player's controls `controls` (`CONTROL_*`, at least one) or enables them again; the others stay as
    /// they are. Its client does not let the player use them, their keys are cleared from its frames, and the server
    /// refuses what only they do: a shot, a blow, a throw or a satchel detonation without `CONTROL_FIRE`, a vehicle's
    /// shot without `CONTROL_VEHICLE_FIRE`, getting into a vehicle without `CONTROL_ENTER_EXIT`. Stored: the owner gets
    /// `SetDisabledControls`; kept through death and respawn. No packet for no change. Valid in PreSpawn or dead.
    pub fn set_controls_enabled(&mut self, id: PlayerId, controls: u16, enabled: bool) -> Result<Vec<Send>, ApiError> {
        if controls == 0 || !controls_ok(controls) {
            return Err(ApiError::InvalidControls(controls));
        }
        let current = self
            .roster
            .disabled_controls_of(id.0)
            .ok_or(ApiError::PlayerNotFound(id))?;
        let next = if enabled {
            current & !controls
        } else {
            current | controls
        };
        let send = self
            .roster
            .set_disabled_controls(id.0, next)
            .map_err(ApiError::reliable(id))?;
        Ok(send.into_iter().collect())
    }

    /// Sets a living player on foot on fire (`true`) or puts it out. A command to the owner: the fire burns out by itself
    /// and water puts it out, and its damage is environmental (no attacker). Whether the player burns is
    /// `PlayerView::on_fire`.
    pub fn set_on_fire(&mut self, id: PlayerId, on_fire: bool) -> Result<Send, ApiError> {
        let view = self.player(id).ok_or(ApiError::PlayerNotFound(id))?;
        if !view.spawned {
            return Err(ApiError::PlayerNotSpawned(id));
        }
        // Before the client confirms the new life its ped is still the corpse, which drops an ignite.
        if !view.alive || (on_fire && self.roster.player_respawning(id.0)) {
            return Err(ApiError::PlayerNotAlive(id));
        }
        // The game lights no player inside a vehicle.
        if on_fire && self.player_vehicle(id).is_some() {
            return Err(ApiError::PlayerInVehicle(id));
        }
        self.roster.set_on_fire(id.0, on_fire).map_err(ApiError::reliable(id))
    }

    /// Throws a living player on foot at `vel` m/s (up to 100): a command its client
    /// writes into its body once; its frames show the rest.
    pub fn set_player_velocity(&mut self, id: PlayerId, vel: [f32; 3]) -> Result<Send, ApiError> {
        let units = vel.map(|v| v / STEPS_PER_SECOND);
        if !set_velocity_ok(units) {
            return Err(ApiError::InvalidPhysics("velocity (finite, up to 100 m/s)"));
        }
        let view = self.player(id).ok_or(ApiError::PlayerNotFound(id))?;
        if !view.spawned {
            return Err(ApiError::PlayerNotSpawned(id));
        }
        // Before the client confirms the new life its ped is still the corpse.
        if !view.alive || self.roster.player_respawning(id.0) {
            return Err(ApiError::PlayerNotAlive(id));
        }
        if self.player_vehicle(id).is_some() {
            return Err(ApiError::PlayerInVehicle(id));
        }
        self.roster.set_velocity(id.0, units).map_err(ApiError::reliable(id))
    }

    /// Sets the gravity of the player's body in the game's units (`DEFAULT_GRAVITY` is the game's own, up to
    /// `MAX_GRAVITY` either way; below 0 pulls it up), or None for the gravity of its world (`set_world_gravity`), which
    /// it then follows into other worlds. Only its body: vehicles and other players keep their world's. Others see it
    /// fall the same. Kept through death and respawn, gone on a disconnect; valid in PreSpawn or dead. No packet for no
    /// change.
    pub fn set_gravity(&mut self, id: PlayerId, gravity: Option<f32>) -> Result<Vec<Send>, ApiError> {
        if gravity.is_some_and(|g| !gravity_ok(g)) {
            return Err(ApiError::InvalidPhysics("gravity (finite, -0.1..=0.1)"));
        }
        self.store_send(id, |roster| roster.set_own_gravity(id.0, gravity))
    }

    /// Sets how drunk the player is, 0 = sober, 255 the most (the game's own scale):
    /// what its own client shows while it lasts. Held until changed; the respawn grant sobers it up, a disconnect too.
    /// No packet for no change.
    pub fn set_drunk_level(&mut self, id: PlayerId, level: u8) -> Result<Vec<Send>, ApiError> {
        self.store_send(id, |roster| roster.set_drunk_level(id.0, level))
    }

    /// Plays the game sound `sound` (one of `protocol::SOUNDS`) on the player's client at `place`. Nobody else hears
    /// it. A sound on an entity moves with it and stops with it; the client plays nothing while the entity is not
    /// streamed to it. A music track plays until its stop sound or the end of the session.
    pub fn play_sound(&mut self, id: PlayerId, sound: u16, place: SoundPlace) -> Result<Send, ApiError> {
        if !sound_ok(sound) {
            return Err(ApiError::InvalidSound(sound));
        }
        let (pos, (attach_kind, attach_id)) = match place {
            SoundPlace::Interface => (None, (ATTACH_NONE, 0)),
            SoundPlace::Point(p) if p.iter().all(|v| v.is_finite()) && pos_in_world(p) => (Some(p), (ATTACH_NONE, 0)),
            SoundPlace::Point(_) => return Err(ApiError::InvalidSoundPosition),
            SoundPlace::Entity(_) if !world_sound_ok(sound) => return Err(ApiError::SoundNotInWorld(sound)),
            SoundPlace::Entity(entity) => {
                self.sound_entity_exists(entity)?;
                (None, entity.wire())
            }
        };
        self.roster
            .audio_command(id.0, |event_id| Outbound::PlaySound {
                event_id,
                sound,
                pos,
                attach_kind,
                attach_id,
            })
            .map_err(ApiError::reliable(id))
    }

    /// Plays the audio stream from `source` on the player's client at `volume`, 0..=1, in place of the stream it had:
    /// everywhere, or at `at`, a point and the distance in meters it is heard from. The client plays a URL only once
    /// its player has allowed the stream's host, and reports nothing back.
    pub fn play_audio_stream(
        &mut self,
        id: PlayerId,
        source: &StreamSource,
        volume: f32,
        at: Option<([f32; 3], f32)>,
    ) -> Result<Send, ApiError> {
        let source = self.audio_source(source)?;
        if !audio_stream_volume_ok(volume) {
            return Err(ApiError::InvalidAudioStream("volume (0..=1)"));
        }
        if let Some((pos, distance)) = at {
            if !pos.iter().all(|v| v.is_finite()) || !pos_in_world(pos) {
                return Err(ApiError::InvalidSoundPosition);
            }
            if !audio_stream_distance_ok(distance) {
                return Err(ApiError::InvalidAudioStream("distance (above 0, up to 500 m)"));
            }
        }
        self.roster
            .audio_command(id.0, |event_id| Outbound::AudioStreamPlay {
                event_id,
                volume,
                at,
                source: source.clone(),
            })
            .map_err(ApiError::reliable(id))
    }

    /// Stops the audio stream on the player's client; nothing happens there if none plays.
    pub fn stop_audio_stream(&mut self, id: PlayerId) -> Result<Send, ApiError> {
        self.roster
            .audio_command(id.0, |event_id| Outbound::AudioStreamStop { event_id })
            .map_err(ApiError::reliable(id))
    }

    /// Sets a stat of the player's body, 0..=1000; both start full. Kept through death and respawn,
    /// gone on a disconnect. No packet for no change.
    pub fn set_player_stat(&mut self, id: PlayerId, stat: PlayerStat, value: u16) -> Result<Vec<Send>, ApiError> {
        if value > MAX_PLAYER_STAT {
            return Err(ApiError::InvalidPhysics("stat (0..=1000)"));
        }
        let view = self.player(id).ok_or(ApiError::PlayerNotFound(id))?;
        let (stamina, lung_capacity) = match stat {
            PlayerStat::Stamina => (value, view.lung_capacity),
            PlayerStat::LungCapacity => (view.stamina, value),
        };
        self.store_send(id, |roster| roster.set_player_stats(id.0, stamina, lung_capacity))
    }

    /// Keeps the player and the vehicle it drives inside a rectangle: its client puts
    /// them back at an edge, and the server takes what their frames show past an edge at that edge. `None` gives back the
    /// whole world. Kept through death and respawn, gone on a disconnect. No packet for no change.
    pub fn set_world_bounds(
        &mut self,
        id: PlayerId,
        bounds: Option<([f32; 2], [f32; 2])>,
    ) -> Result<Vec<Send>, ApiError> {
        if bounds.is_some_and(|(min, max)| !world_bounds_ok(min, max)) {
            return Err(ApiError::InvalidPhysics(
                "world bounds (min below max, inside the world)",
            ));
        }
        self.store_send(id, |roster| roster.set_world_bounds(id.0, bounds))
    }

    /// Sets a living player's special action, or ends it with `SpecialAction::None`. Stored: the owner gets
    /// `SetSpecialAction`, others see it on the relayed frames. An action is taken on foot only, `Cuffed` also in a
    /// passenger seat, and replaces a playing animation (cleared for everyone first). The player's game may end it
    /// (dropping the jetpack, getting into a vehicle, `Cuffed` only into the driver's seat), and death and the respawn
    /// grant end it.
    pub fn set_special_action(&mut self, id: PlayerId, action: SpecialAction) -> Result<Vec<Send>, ApiError> {
        let view = self.player(id).ok_or(ApiError::PlayerNotFound(id))?;
        if !view.spawned {
            return Err(ApiError::PlayerNotSpawned(id));
        }
        // Before the client confirms the new life its ped is still the corpse, which drops the action.
        if !view.alive || self.roster.player_respawning(id.0) {
            return Err(ApiError::PlayerNotAlive(id));
        }
        match self.player_vehicle(id) {
            Some((_, seat)) if action == SpecialAction::Cuffed && seat != 0 => {}
            Some(_) if action != SpecialAction::None => return Err(ApiError::PlayerInVehicle(id)),
            _ => {}
        }
        // Cuffed hands drive no RC either: the gamemode takes it back first.
        if action == SpecialAction::Cuffed && self.roster.remote_vehicle_of(id.0).is_some() {
            return Err(ApiError::PlayerDrivesRemote(id));
        }
        let clear_animation = action != SpecialAction::None && view.animation.is_some();
        self.roster
            .set_special_action(id.0, action.wire(), clear_animation)
            .map_err(ApiError::reliable(id))
    }
}
