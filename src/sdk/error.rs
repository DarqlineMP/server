//! Errors of the facade: what a refused action names.

use std::fmt;
use std::net::IpAddr;

use crate::actors::MAX_ACTORS;
use crate::clock::{MAX_UTC_OFFSET_MIN, MIN_UTC_OFFSET_MIN};
use crate::effects::{EffectLimit, MAX_EFFECTS, MAX_EFFECTS_PER_ENTITY, MAX_EFFECTS_PER_OWNER};
use crate::ids::{
    ActorId, BlipId, BuildingRemovalId, CheckpointId, ColshapeId, EffectId, GangZoneId, LabelId, MarkerId, ObjectId,
    PickupId, PlayerId, SeaLevelId, SoundId, TeamId, TrafficLightsId, VehicleId, VoiceChannelId, WorldCeilingsId,
    WorldGameSpeedId, WorldGravityId, WorldMarkerId, WorldPropertiesId, WorldWeaponId,
};
use crate::objects::MAX_OBJECTS;
use crate::protocol::VEHICLE_MAX_HEALTH;
use crate::protocol::{
    ANIM_NAME_LEN, CHAT_SEGMENTS, CONNECT_REJECT_TEXT_LEN, DRIVEBY_FIRST_WEAPON, DRIVEBY_WEAPON_COUNT, GARAGE_COUNT,
    KICK_REASON_LEN, MAX_ACTOR_HEADING, MAX_ANIM_SPEED, MAX_AREA, MAX_DAMAGE_MULTIPLIER, MAX_DRIVEBY_INTERVAL_MS,
    MAX_EXPLOSION_TYPE, MAX_EXTINGUISH_RADIUS, MAX_FIRE_SIZE, MAX_MINUTE_MS, MAX_MODEL_DRAW_DISTANCE,
    MAX_MODEL_DRAW_DISTANCES, MAX_MODEL_HOUR_OFF, MAX_MODEL_HOUR_ON, MAX_MODEL_HOURS, MAX_MODEL_PHYSICS, MAX_MONEY,
    MAX_PASSWORD_BYTES, MAX_SURFACE_PROPERTIES, MAX_TIME_HOURS, MAX_TIME_MINUTES, MAX_VEHICLE_DIRT, MAX_VEHICLE_NITRO,
    MAX_VITAL_REWARD, MAX_VITAL_SET, MAX_WANTED_LEVEL, MAX_WEAPON_AMMO, MAX_WEAPON_SKILL, MAX_WEAPON_TYPE, MAX_WEATHER,
    MIN_DRIVEBY_INTERVAL_MS, MIN_FIRE_SIZE, MIN_MINUTE_MS, MIN_MODEL_DRAW_DISTANCE, MIN_MONEY,
    MODEL_PHYSICS_PROPERTIES, TRAIN_TRACKS, VEHICLE_MAX_COLOR, VEHICLE_MAX_RAIL, VEHICLE_PLATE_LEN, WEAPON_SKILL_COUNT,
};
use crate::protocol::{
    MAX_OBJECT_ROTATION, MAX_WORLD_WEAPON_INTERVAL_MS, MIN_WORLD_WEAPON_INTERVAL_MS, WORLD_HALF_EXTENT, WORLD_MAX_Z,
    WORLD_MIN_Z,
};
use crate::roster::{RC_MAX_RANGE, ReliableSendError, VEHICLE_TOW_DISTANCE};
use crate::sounds::{MAX_SOUNDS, MAX_SOUNDS_PER_ENTITY, SoundLimit};
use crate::world_elements::MAX_CHECKPOINTS_PER_PLAYER;
use crate::world_elements::MAX_ELEMENTS;
use crate::world_weapons::MAX_WORLD_WEAPONS;

use super::body::MAX_ANIM_TIME_MS;
use super::places::WorldEntity;
use super::vehicles::{
    MAX_VEHICLE_MODEL, MAX_VEHICLE_RESPAWN_DELAY, MAX_VEHICLE_TURN_VELOCITY, MAX_VEHICLE_VELOCITY, MIN_VEHICLE_MODEL,
    TRAIN_MAX_SPEED_KMH,
};
use super::weapons::MAX_PROJECTILE_START_SPEED;

/// A facade action that could not be performed. Typed, so the console can format it and Lua can match. Not `Eq` (some
/// variants carry `f32`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ApiError {
    InvalidCamera(&'static str),
    InvalidEdit(&'static str),
    PlayerNotFound(PlayerId),
    PlayerNotDead(PlayerId),
    PlayerAlreadySpawned(PlayerId),
    PickupNotFound(PickupId),
    LabelNotFound(LabelId),
    BlipNotFound(BlipId),
    GangZoneNotFound(GangZoneId),
    BuildingRemovalNotFound(BuildingRemovalId),
    TooManyBuildingRemovals,
    SeaLevelNotFound(SeaLevelId),
    TooManySeaLevels,
    WorldGravityNotFound(WorldGravityId),
    TooManyWorldGravities,
    WorldPropertiesNotFound(WorldPropertiesId),
    TooManyWorldProperties,
    WorldCeilingsNotFound(WorldCeilingsId),
    TooManyWorldCeilings,
    WorldGameSpeedNotFound(WorldGameSpeedId),
    TooManyWorldGameSpeeds,
    TrafficLightsNotFound(TrafficLightsId),
    TooManyTrafficLights,
    ObjectNotFound(ObjectId),
    TooManyObjects,
    TooManyVehicles,
    TooManyPickups,
    ActorNotFound(ActorId),
    /// A health or armor command on an actor that lies dead: `respawn_actor` stands it up.
    ActorDead(ActorId),
    TooManyActors,
    InvalidActorHeading(f32),
    EffectNotFound(EffectId),
    TooManyEffects(EffectLimit),
    InvalidEffect(&'static str),
    ObjectAttached(ObjectId),
    ObjectParentInvalid(&'static str),
    CheckpointNotFound(CheckpointId),
    ColshapeNotFound(ColshapeId),
    TeamNotFound(TeamId),
    InvalidTeam(&'static str),
    VoiceChannelNotFound(VoiceChannelId),
    InvalidVoiceChannel(&'static str),
    InvalidVoiceDistance(f32),
    VoiceChannelFull(VoiceChannelId),
    TooManyVoiceChannels(PlayerId),
    InvalidPrimitive(&'static str),
    TooManyPrimitives,
    InvalidDialog(&'static str),
    InvalidMenu(&'static str),
    NoOpenMenu(PlayerId),
    InvalidOffer(&'static str),
    OfferBusy(PlayerId),
    NoOpenOffer(PlayerId),
    InvalidRedirect(&'static str),
    MarkerNotFound(MarkerId),
    WorldMarkerNotFound(WorldMarkerId),
    InvalidHud(&'static str),
    NoOpenDialog(PlayerId),
    /// Parameters `ViewParams::check` refuses; the Lua binding raises its detail as an argument error first.
    InvalidView(&'static str),
    /// The resource opening a view has no client files running.
    NoClientFiles,
    /// The view entry is not one of the resource's client files.
    NoClientFile,
    NoOpenView(PlayerId),
    /// A snapshot below the view's revision, which it carries.
    StaleViewRevision(u32),
    ViewSnapshotTooLarge,
    VehicleNotFound(VehicleId),
    InvalidVehicleModel(u16),
    InvalidVehicleSeat(u8),
    VehicleSeatTaken(u8),
    VehicleWrecked(VehicleId),
    VehicleInOtherWorld(VehicleId),
    PlayerNotInVehicle(PlayerId),
    InvalidVehicleHealth(f32),
    InvalidVehicleDamage,
    InvalidHeading,
    InvalidWantedLevel(u8),
    InvalidPosition,
    InvalidInterior(i32),
    InvalidReason,
    InvalidWeapon(u32),
    InvalidAmmo(u32),
    InvalidClipAmmo(u16),
    InvalidSkillIndex(u8),
    InvalidSkillValue(u16),
    InvalidRewardAmount(f32),
    InvalidRewardMax(f32),
    InvalidVital(f32),
    InvalidSkin(u32),
    InvalidVariant(u16),
    /// No game clothing item or clothing item of a running resource of this name (ADR 0086).
    UnknownClothingItem,
    UnknownClothingSlot,
    /// No image or screen of that name of the calling resource or, as `<resource>.<image>`, of a running resource
    /// (ADR 0087, ADR 0108).
    UnknownEntityImage,
    /// A snapshot for a screen of the calling resource was refused (ADR 0108).
    Screen(crate::roster::screens::ScreenError),
    /// A snapshot for the HUD page of the calling resource was refused (ADR 0123).
    Hud(crate::roster::HudError),
    InvalidTextureName,
    /// The resource model has no material of that name.
    UnknownModelMaterial(u32),
    PaintjobOnlyOnVehicles,
    TooManyEntityTextures,
    /// No effect of that name of the calling resource or, as `<resource>.<effect>`, of a running resource (ADR 0107).
    UnknownEffect,
    /// An effect goes on a texture or a material, not on a vehicle's livery.
    EffectOnPaintjob,
    /// A scrolling effect draws only on static meshes: an object's.
    ScrollOnlyOnObjects,
    TooManyEntityEffects,
    /// A change names a property the effect does not declare.
    UndeclaredEffectProperty(&'static str),
    /// A value or the duration of a change of an effect breaks this rule.
    InvalidEffectChange(&'static str),
    /// A `<resource>.<block>` library that no running resource has, or a clip its block does not have (ADR 0088).
    UnknownResourceClip,
    /// A clip of the game named outside the form of its block and clip names.
    InvalidGameClip,
    TooManyAnimationReplacements,
    InvalidTime(u8, u8),
    InvalidWeather(u8),
    InvalidMinuteMs(u32),
    InvalidUtcOffset(i32),
    InvalidMoney(i32),
    InvalidWalkingStyle(u8),
    InvalidFightingStyle(u8),
    InvalidDamageProofClasses(u8),
    InvalidGhostGroup(u32),
    InvalidControls(u16),
    PlayerNotAlive(PlayerId),
    PlayerNotSpawned(PlayerId),
    InvalidAnimName,
    InvalidAnimDelta(f32),
    InvalidAnimTime(u32),
    InvalidAnimProgress(f32),
    InvalidAnimSpeed(f32),
    InvalidDriveByWeapon(u32),
    InvalidDriveByInterval(u32),
    /// A weapon without a damage multiplier (`DAMAGE_MULTIPLIER_WEAPONS`).
    NoDamageMultiplier(u32),
    InvalidDamageMultiplier(f32),
    InvalidGarage(u32),
    InvalidPriceFactor(f32),
    /// No interior entrance has this id.
    EntranceNotFound(u32),
    /// A number that is no object model of the game nor of a running resource.
    NoDrawDistanceModel(u32),
    /// No running resource replaces the game model (ADR 0081).
    NotReplaced(u32),
    /// No running resource retextures this texture of the game model (ADR 0082), or of every game model with None.
    NotRetextured(Option<u32>),
    InvalidDrawDistance(f32),
    /// Another running resource set the draw distance of the model.
    DrawDistanceHeld(u16),
    TooManyDrawDistances,
    /// A number that is neither a timed object model of the game nor a running resource's object model with hours
    /// (ADR 0104).
    NoModelHours(u32),
    /// Hours on and off a resource may not give a model.
    InvalidModelHours(u32, u32),
    TooManyModelHours,
    /// A number that is not an object model of the game with physical properties (ADR 0109).
    NoModelPhysics(u32),
    /// A physical property, by name, with a value a resource may not give a model.
    InvalidModelPhysics(&'static str, f32),
    /// A fixed model with a mass.
    FixedModelMass,
    TooManyModelPhysics,
    /// A number that is not a surface of the game (ADR 0110).
    NoSurface(u32),
    /// Surface properties with a value the game does not take.
    InvalidSurfaceProperties,
    TooManySurfaceProperties,
    PlayerNotAnimating(PlayerId),
    /// The two vehicles cannot be hitched: a pair the game does not hitch, or a hitch that would loop or chain more
    /// than four links.
    VehicleCannotTow(VehicleId, VehicleId),
    /// The two vehicles are too far apart to hitch.
    VehicleTooFarToTow(VehicleId, VehicleId),
    VehicleDriven(VehicleId),
    /// The tractor already tows another vehicle, or the trailer hangs on another tractor.
    VehicleTowBusy(VehicleId, VehicleId),
    VehicleNotTowed(VehicleId),
    VehicleNotTrain(VehicleId),
    /// Only a helicopter has a winch.
    VehicleNotHelicopter(VehicleId),
    /// A siren switch on a vehicle without a siren (`set_vehicle_has_siren` gives one).
    VehicleNoSiren(VehicleId),
    /// A siren given to a model that cannot have one (a boat, plane, helicopter, train, trailer or RC model).
    VehicleSirenUnsupported(VehicleId),
    /// A landing gear command to a vehicle whose gear does not retract (`vehicle_models::has_landing_gear`).
    VehicleNoLandingGear(VehicleId),
    /// A turret command to a model without a turret (the Rhino, Firetruck and SWAT van have one).
    VehicleNoTurret(VehicleId),
    /// A moving part command to a model without a moving part.
    VehicleNoMovingPart(VehicleId),
    /// A train off its rails has no speed along its track, nor a place on it.
    TrainDerailed(VehicleId),
    InvalidTrainSpeed(f32),
    /// A train distance off the wire range (meters, finite, 0 ..= `VEHICLE_MAX_RAIL`).
    InvalidTrainPosition(f32),
    /// A track number the game does not have.
    InvalidTrainTrack(u8),
    /// A place on the track a train is on, which no copy has reported yet.
    TrainTrackUnknown(VehicleId),
    /// A part the vehicle's model does not take (by the game's own data), or one it does not carry.
    VehicleComponentUnfit(VehicleId, u16),
    VehicleNoComponent(VehicleId, u16),
    /// A paintjob the vehicle's model does not have.
    VehicleNoPaintjob(VehicleId, u8),
    VehicleNotTaxi(VehicleId),
    /// Nitro charges for a vehicle without nitro, or past `MAX_VEHICLE_NITRO`.
    VehicleNoNitro(VehicleId),
    InvalidVehicleNitro(u8),
    /// A handling property the gamemode cannot set, or a value outside its range.
    UnknownHandlingProperty(usize),
    InvalidHandlingValue(&'static str, f32),
    /// Handling of a vehicle with a suspension limit set whose upper limit is not 0.01 m above its lower one, or whose
    /// suspension force is below 0.01.
    InvalidHandlingSuspension(VehicleId),
    /// A model handling profile that breaks the rule of `InvalidHandlingSuspension` on the model's own values.
    InvalidModelHandlingSuspension(u16),
    /// A model handling profile past the 1024 the server holds.
    TooManyModelHandlings,
    /// A `send_message` line with more colored runs than `CHAT_SEGMENTS`.
    TooManyChatSegments(usize),
    /// A chat line with nothing left after the chat policy.
    EmptyChatLine,
    /// A color outside 0xRRGGBB.
    InvalidUiColor(u32),
    /// A UI theme with a field out of its range.
    InvalidUiTheme,
    /// An action name that is not lower-case letters, digits and `_`, up to 32 bytes.
    InvalidActionName,
    /// An action description over 64 bytes or with a control character.
    InvalidActionDescription,
    /// A default key that is the client's, the game's or another action's.
    ActionKeyTaken,
    /// The action name is declared already.
    ActionExists,
    /// No action of that name is declared.
    ActionNotFound,
    /// As many actions as a server may declare are declared.
    TooManyActions,
    /// A weapon the gamemode disallowed (`set_weapon_allowed`).
    WeaponNotAllowed(u32),
    /// A weapon or skill tier without properties: the hitscan weapons have them, the poor and pro tiers only 22..=32.
    NoWeaponProperties(u32, u8),
    /// A weapon property the gamemode cannot set, or a value outside its range.
    UnknownWeaponProperty(usize),
    InvalidWeaponPropertyValue(&'static str, f32),
    /// A weapon property the game reads only at the std tier (heavy).
    WeaponPropertyStdOnly(&'static str),
    /// A fire loop of the weapon would end before it starts.
    WeaponFireLoopOrder(u32, u8),
    /// A number plate is up to `VEHICLE_PLATE_LEN` characters of A-Z, 0-9 and space.
    InvalidVehiclePlate,
    InvalidVehicleDirt(u8),
    /// Seconds above `MAX_VEHICLE_RESPAWN_DELAY`.
    InvalidRespawnDelay(u32),
    /// Only an RC model is driven remotely.
    VehicleNotRc(VehicleId),
    /// The RC is farther from the player than the RC range (or not shown to it yet).
    VehicleTooFar(VehicleId),
    /// Another player drives the RC.
    VehicleRemoteTaken(VehicleId),
    /// The player sits in a vehicle; an RC is driven on foot.
    PlayerInVehicle(PlayerId),
    /// A cuffed player takes no driver's seat.
    PlayerCuffed(PlayerId),
    /// The player drives an RC, which the cuffs do not allow.
    PlayerDrivesRemote(PlayerId),
    PlayerHidden(PlayerId),
    InvalidRcRange(f32),
    /// A vehicle position outside the world, a non-finite rotation, a velocity past `MAX_VEHICLE_VELOCITY` or
    /// `MAX_VEHICLE_TURN_VELOCITY`, a color past `VEHICLE_MAX_COLOR`.
    InvalidVehiclePosition,
    InvalidVehicleRotation,
    InvalidVehicleVelocity(f32),
    /// A turret yaw or pitch that is not finite, or a pitch past a quarter turn (degrees).
    InvalidVehicleTurret(f32, f32),
    /// A moving part position outside 0 ..= 1.
    InvalidVehicleMovingPart(f32),
    InvalidVehicleTurnVelocity(f32),
    InvalidVehicleColor(u8),
    /// A train keeps its place on its track: no transform or freeze.
    VehicleIsTrain(VehicleId),
    /// A train keeps its model, and no vehicle becomes a train (ADR 0105).
    VehicleTrainModel(VehicleId),
    /// An extra (by index from 0) that vehicles of the model lack.
    VehicleNoExtra(u16, u8),
    /// A variant that names one extra twice.
    VehicleExtraTwice(u8),
    /// A frozen vehicle takes no velocity.
    VehicleFrozen(VehicleId),
    InvalidNametag(&'static str),
    InvalidPlayerName(&'static str),
    /// Another player plays under this name, whatever its case.
    PlayerNameTaken,
    InvalidChatBubble(&'static str),
    InvalidPhysics(&'static str),
    /// Not a sound a client plays.
    InvalidSound(u16),
    /// A sound's or an audio stream's point is not finite or outside the world.
    InvalidSoundPosition,
    InvalidAudioStream(&'static str),
    /// An interface sound or music track has no place to follow an entity from.
    SoundNotInWorld(u16),
    SoundNotFound(SoundId),
    TooManySounds(SoundLimit),
    /// Not a weapon glitch (`GLITCH_NAMES`).
    UnknownGlitch,
    /// The held weapon takes no reload, its clip is full or it has no ammo outside it.
    NothingToReload(PlayerId),
    /// The player has no live satchel to blow up.
    NoSatchels(PlayerId),
    InvalidExplosionType(u8),
    /// Not a projectile the gamemode launches (`is_server_projectile_weapon`).
    InvalidProjectileType(u32),
    /// A projectile's point is not finite or outside the world.
    InvalidProjectilePosition,
    /// A projectile's direction is not finite, or zero (a rocket needs one).
    InvalidProjectileDirection,
    InvalidProjectileSpeed(f32),
    /// Only a heat-seeking rocket takes a target; carries the projectile type given one.
    ProjectileTargetNotHoming(u32),
    /// A projectile's target or a world weapon's aim is a vehicle in another virtual world or interior.
    TargetInOtherWorld(VehicleId),
    WorldWeaponNotFound(WorldWeaponId),
    TooManyWorldWeapons,
    /// Not a weapon that stands in the world on its own: a hitscan weapon (`is_hitscan_weapon`).
    InvalidWorldWeapon(u32),
    /// A world weapon's point is not finite or outside the world.
    InvalidWorldWeaponPosition,
    /// A world weapon's rotation is not finite or above `MAX_OBJECT_ROTATION` degrees on an axis.
    InvalidWorldWeaponRotation,
    InvalidWorldWeaponInterval(u32),
    /// An explosion's point is not finite or outside the world.
    InvalidExplosionPosition,
    /// A fire's (or an extinguish's) point is not finite or outside the world.
    InvalidFirePosition,
    InvalidFireSize(f32),
    InvalidExtinguishRadius(f32),
    /// An explosion's, fire's or projectile's creator is in another virtual world or interior than it.
    PlayerInOtherWorld(PlayerId),
    /// Two entities a distance joins are in different virtual worlds or interiors.
    EntitiesApart(WorldEntity, WorldEntity),
    /// A ban reason the refusal cannot carry: not printable or over `CONNECT_REJECT_TEXT_LEN` bytes.
    InvalidBanReason,
    /// A ban of 0 seconds or longer than `u32::MAX` seconds.
    InvalidBanDuration(u64),
    NotBanned(IpAddr),
    /// The ban list file could not be written; the list did not change.
    BanListUnsaved,
    ReliableQueueFull,
    /// A server password over `MAX_PASSWORD_BYTES` bytes or with a control character.
    InvalidPassword,
    /// No connection waits for the auth resource's decision under this id and generation any more.
    PendingNotFound(PlayerId),
    /// An account key is not 1..64 printable ASCII characters without spaces.
    InvalidAccount,
    /// The auth request was already answered, cancelled or timed out, or its connection is gone.
    AuthRequestGone,
    InvalidAuthReply(&'static str),
    /// `[auth] providers` names no auth site with the id given.
    UnknownAuthProvider,
}

impl fmt::Display for ApiError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ApiError::PlayerNotFound(id) => write!(f, "no such player id {}", id.0),
            ApiError::PlayerNotDead(id) => {
                write!(
                    f,
                    "player id {} is not dead (set_respawn is only valid in response to a death)",
                    id.0
                )
            }
            ApiError::PlayerAlreadySpawned(id) => {
                write!(
                    f,
                    "player id {} already spawned (spawn_player is only valid in PreSpawn, before the connect spawn)",
                    id.0
                )
            }
            ApiError::PickupNotFound(id) => write!(f, "no such pickup id {}", id.0),
            ApiError::LabelNotFound(id) => write!(f, "no such label id {}", id.0),
            ApiError::BlipNotFound(id) => write!(f, "no such blip id {}", id.0),
            ApiError::GangZoneNotFound(id) => write!(f, "no such gang zone id {}", id.0),
            ApiError::BuildingRemovalNotFound(id) => write!(f, "no such building removal id {}", id.0),
            ApiError::TooManyBuildingRemovals => write!(
                f,
                "too many building removals (the server holds {})",
                crate::world_elements::MAX_BUILDING_REMOVALS
            ),
            ApiError::SeaLevelNotFound(id) => write!(f, "no such sea level id {}", id.0),
            ApiError::TooManySeaLevels => write!(
                f,
                "too many sea levels (the server holds {})",
                crate::world_elements::MAX_SEA_LEVELS
            ),
            ApiError::WorldGravityNotFound(id) => write!(f, "no such world gravity id {}", id.0),
            ApiError::WorldPropertiesNotFound(id) => write!(f, "no such world properties id {}", id.0),
            ApiError::TooManyWorldProperties => write!(
                f,
                "too many sets of world properties (the server holds {})",
                crate::world_elements::MAX_WORLD_PROPERTIES
            ),
            ApiError::WorldCeilingsNotFound(id) => write!(f, "no such world ceilings id {}", id.0),
            ApiError::TooManyWorldCeilings => write!(
                f,
                "too many sets of world ceilings (the server holds {})",
                crate::world_elements::MAX_WORLD_CEILINGS
            ),
            ApiError::WorldGameSpeedNotFound(id) => write!(f, "no such world game speed id {}", id.0),
            ApiError::TooManyWorldGameSpeeds => write!(
                f,
                "too many world game speeds (the server holds {})",
                crate::world_elements::MAX_WORLD_GAME_SPEEDS
            ),
            ApiError::TrafficLightsNotFound(id) => write!(f, "no such traffic lights id {}", id.0),
            ApiError::TooManyTrafficLights => write!(
                f,
                "too many settings of traffic lights (the server holds {})",
                crate::world_elements::MAX_TRAFFIC_LIGHTS
            ),
            ApiError::TooManyWorldGravities => write!(
                f,
                "too many world gravities (the server holds {})",
                crate::world_elements::MAX_WORLD_GRAVITIES
            ),
            ApiError::ObjectNotFound(id) => write!(f, "no such object id {}", id.0),
            ApiError::TooManyObjects => write!(f, "too many objects (the server holds {MAX_OBJECTS})"),
            ApiError::TooManyVehicles => write!(f, "too many vehicles (the server holds {MAX_ELEMENTS})"),
            ApiError::TooManyPickups => write!(f, "too many pickups (the server holds {MAX_ELEMENTS})"),
            ApiError::ActorNotFound(id) => write!(f, "no such actor id {}", id.0),
            ApiError::ActorDead(id) => write!(f, "actor id {} is dead", id.0),
            ApiError::TooManyActors => write!(f, "too many actors (the server holds {MAX_ACTORS})"),
            ApiError::InvalidActorHeading(h) => write!(
                f,
                "actor heading {h} out of range (-{MAX_ACTOR_HEADING}..={MAX_ACTOR_HEADING} degrees)"
            ),
            ApiError::EffectNotFound(id) => write!(f, "no such effect id {}", id.0),
            ApiError::TooManyEffects(limit) => {
                let (whose, max) = match limit {
                    EffectLimit::Server => ("server", MAX_EFFECTS),
                    EffectLimit::Owner => ("resource", MAX_EFFECTS_PER_OWNER),
                    EffectLimit::Entity => ("entity", MAX_EFFECTS_PER_ENTITY),
                };
                write!(f, "too many effects (the {whose} holds {max})")
            }
            ApiError::InvalidEffect(why) => write!(f, "{why}"),
            ApiError::ObjectAttached(id) => write!(f, "object {} is attached: detach it first", id.0),
            ApiError::ObjectParentInvalid(why) => write!(f, "{why}"),
            ApiError::CheckpointNotFound(id) => write!(f, "no such checkpoint id {}", id.0),
            ApiError::ColshapeNotFound(id) => write!(f, "no such colshape id {}", id.0),
            ApiError::TeamNotFound(id) => write!(f, "no such team id {}", id.0),
            ApiError::InvalidCamera(why) => write!(f, "invalid camera: {why}"),
            ApiError::InvalidEdit(why) => write!(f, "invalid edit session: {why}"),
            ApiError::InvalidTeam(why) => write!(f, "invalid team: {why}"),
            ApiError::VoiceChannelNotFound(id) => write!(f, "no such voice channel id {}", id.0),
            ApiError::InvalidVoiceChannel(why) => write!(f, "invalid voice channel: {why}"),
            ApiError::InvalidVoiceDistance(distance) => write!(
                f,
                "voice distance must be {}..{}, got {distance}",
                dlmp_voice::wire::MIN_DISTANCE,
                dlmp_voice::wire::MAX_DISTANCE
            ),
            ApiError::VoiceChannelFull(id) => write!(
                f,
                "voice channel {} has {} members already",
                id.0,
                crate::voice::channels::MAX_CHANNEL_MEMBERS
            ),
            ApiError::TooManyVoiceChannels(id) => write!(
                f,
                "player {} is in {} voice channels already",
                id.0,
                crate::voice::channels::MAX_PLAYER_CHANNELS
            ),
            ApiError::InvalidPrimitive(why) => write!(f, "invalid primitive: {why}"),
            ApiError::TooManyPrimitives => write!(
                f,
                "too many primitives (a family holds {MAX_ELEMENTS}, objects {MAX_OBJECTS}, a player \
                 {MAX_CHECKPOINTS_PER_PLAYER} checkpoints)"
            ),
            ApiError::InvalidDialog(why) => write!(f, "invalid dialog: {why}"),
            ApiError::InvalidMenu(why) => write!(f, "invalid menu: {why}"),
            ApiError::NoOpenMenu(id) => write!(f, "player {} has no open menu", id.0),
            ApiError::InvalidOffer(why) => write!(f, "invalid offer: {why}"),
            ApiError::OfferBusy(id) => write!(f, "player {} already has an open offer", id.0),
            ApiError::NoOpenOffer(id) => write!(f, "player {} has no open offer", id.0),
            ApiError::InvalidRedirect(why) => write!(f, "invalid move: {why}"),
            ApiError::MarkerNotFound(id) => write!(f, "no such objective marker id {}", id.0),
            ApiError::WorldMarkerNotFound(id) => write!(f, "no such world marker id {}", id.0),
            ApiError::InvalidHud(why) => write!(f, "invalid HUD value: {why}"),
            ApiError::NoOpenDialog(id) => write!(f, "player {} has no open dialog", id.0),
            ApiError::InvalidView(why) => write!(f, "invalid view: {why}"),
            ApiError::NoClientFiles => write!(f, "the resource has no client files"),
            ApiError::NoClientFile => write!(f, "the view entry is not one of the resource's client files"),
            ApiError::NoOpenView(id) => write!(f, "player {} does not have this view open", id.0),
            ApiError::StaleViewRevision(current) => write!(f, "revision is below the view's current {current}"),
            ApiError::ViewSnapshotTooLarge => {
                write!(f, "snapshot over {} bytes of JSON", crate::views::MAX_VIEW_SNAPSHOT_LEN)
            }
            ApiError::VehicleNotFound(id) => write!(f, "no such vehicle id {}", id.0),
            ApiError::InvalidVehicleModel(m) => {
                write!(
                    f,
                    "vehicle model {m} out of range ({MIN_VEHICLE_MODEL}..={MAX_VEHICLE_MODEL})"
                )
            }
            ApiError::InvalidHeading => write!(f, "heading must be finite (no NaN/Inf)"),
            ApiError::InvalidVehicleSeat(s) => write!(f, "seat {s} does not exist in this vehicle"),
            ApiError::VehicleSeatTaken(s) => write!(f, "seat {s} is already taken"),
            ApiError::VehicleWrecked(id) => write!(f, "vehicle id {} is a wreck", id.0),
            ApiError::VehicleInOtherWorld(id) => {
                write!(
                    f,
                    "vehicle id {} is in another virtual world or interior than the player",
                    id.0
                )
            }
            ApiError::PlayerNotInVehicle(id) => write!(f, "player id {} is not in a vehicle", id.0),
            ApiError::VehicleCannotTow(trailer, tractor) => write!(
                f,
                "vehicle id {} cannot tow vehicle id {} (not a pair the game hitches; a chain is at most 4 long,                  without loops)",
                tractor.0, trailer.0
            ),
            ApiError::VehicleTooFarToTow(trailer, tractor) => write!(
                f,
                "vehicle id {} is too far from vehicle id {} to tow it (max {VEHICLE_TOW_DISTANCE})",
                tractor.0, trailer.0
            ),
            ApiError::VehicleDriven(id) => write!(f, "vehicle id {} has a driver", id.0),
            ApiError::VehicleTowBusy(trailer, tractor) => write!(
                f,
                "vehicle id {} already tows a vehicle, or vehicle id {} hangs on another",
                tractor.0, trailer.0
            ),
            ApiError::VehicleNotTowed(id) => write!(f, "vehicle id {} is not towed", id.0),
            ApiError::VehicleNotTrain(id) => write!(f, "vehicle id {} is not a train", id.0),
            ApiError::VehicleNotHelicopter(id) => write!(f, "vehicle id {} is not a helicopter", id.0),
            ApiError::VehicleNoSiren(id) => write!(f, "vehicle id {} has no siren", id.0),
            ApiError::VehicleSirenUnsupported(id) => write!(f, "vehicle id {} cannot have a siren", id.0),
            ApiError::VehicleNoLandingGear(id) => write!(f, "vehicle id {} has no landing gear that retracts", id.0),
            ApiError::VehicleNoTurret(id) => write!(f, "vehicle id {} has no turret", id.0),
            ApiError::VehicleNoMovingPart(id) => write!(f, "vehicle id {} has no moving part", id.0),
            ApiError::InvalidVehicleTurret(yaw, pitch) => write!(
                f,
                "turret yaw {yaw} and pitch {pitch} out of range (finite, pitch -90..=90 degrees)"
            ),
            ApiError::InvalidVehicleMovingPart(p) => {
                write!(f, "moving part position {p} out of range (0..=1, finite)")
            }
            ApiError::TrainDerailed(id) => write!(f, "train id {} is off its rails", id.0),
            ApiError::TrainTrackUnknown(id) => {
                write!(f, "the track of train id {} is not known yet: pass one", id.0)
            }
            ApiError::InvalidTrainPosition(m) => {
                write!(f, "train position {m} m out of range (0..={VEHICLE_MAX_RAIL}, finite)")
            }
            ApiError::InvalidTrainTrack(t) => {
                write!(f, "train track {t} out of range (0..{TRAIN_TRACKS})")
            }
            ApiError::VehicleComponentUnfit(id, c) => write!(f, "vehicle id {} does not take part {c}", id.0),
            ApiError::VehicleNoComponent(id, c) => write!(f, "vehicle id {} does not carry part {c}", id.0),
            ApiError::VehicleNoPaintjob(id, p) => write!(f, "vehicle id {} has no paintjob {p}", id.0),
            ApiError::VehicleNotTaxi(id) => write!(f, "vehicle id {} is not a taxi", id.0),
            ApiError::VehicleNoNitro(id) => write!(f, "vehicle id {} has no nitro", id.0),
            ApiError::UnknownHandlingProperty(i) => write!(f, "unknown handling property {i}"),
            ApiError::InvalidHandlingValue(p, v) => write!(f, "handling {p} value {v} out of range"),
            ApiError::InvalidHandlingSuspension(v) => write!(
                f,
                "vehicle {}: with a suspension limit set, the upper limit must stay 0.01 above the lower one and the                  suspension force at least 0.01, over every handling profile of its model",
                v.0
            ),
            ApiError::InvalidModelHandlingSuspension(m) => write!(
                f,
                "model {m}: with a suspension limit set, the upper limit must stay 0.01 above the lower one and the                  suspension force at least 0.01"
            ),
            ApiError::TooManyModelHandlings => write!(
                f,
                "too many model handling profiles (the server holds {})",
                crate::roster::MAX_MODEL_HANDLINGS
            ),
            ApiError::TooManyChatSegments(n) => write!(f, "{n} message segments, at most {CHAT_SEGMENTS}"),
            ApiError::EmptyChatLine => write!(f, "chat line is empty"),
            ApiError::InvalidUiColor(c) => write!(f, "color {c:#X} is not 0xRRGGBB"),
            ApiError::InvalidUiTheme => write!(f, "UI theme field out of range"),
            ApiError::InvalidActionName => write!(f, "action name must be lower-case letters, digits and _, up to 32"),
            ApiError::InvalidActionDescription => write!(f, "action description over 64 bytes or not one line"),
            ApiError::ActionKeyTaken => write!(f, "that key is the client's, the game's or another action's"),
            ApiError::ActionExists => write!(f, "action already declared"),
            ApiError::ActionNotFound => write!(f, "action not declared"),
            ApiError::TooManyActions => write!(f, "too many actions declared"),
            ApiError::WeaponNotAllowed(w) => write!(f, "weapon {w} is disallowed by the gamemode"),
            ApiError::NoWeaponProperties(w, s) => write!(
                f,
                "weapon {w} has no properties at skill {s} (hitscan weapons only; poor and pro for 22..=32)"
            ),
            ApiError::UnknownWeaponProperty(i) => write!(f, "unknown weapon property {i}"),
            ApiError::InvalidWeaponPropertyValue(p, v) => write!(f, "weapon {p} value {v} out of range"),
            ApiError::WeaponPropertyStdOnly(p) => write!(f, "weapon {p} is set at the std skill tier only"),
            ApiError::WeaponFireLoopOrder(w, s) => {
                write!(f, "a fire loop of weapon {w} at skill {s} would end before it starts")
            }
            ApiError::InvalidVehicleNitro(n) => {
                write!(f, "nitro charges {n} out of range (0..={MAX_VEHICLE_NITRO})")
            }
            ApiError::InvalidVehiclePlate => write!(
                f,
                "a number plate is up to {VEHICLE_PLATE_LEN} characters of A-Z, 0-9 and space"
            ),
            ApiError::InvalidVehicleDirt(d) => write!(f, "dirt level {d} out of range (0..={MAX_VEHICLE_DIRT})"),
            ApiError::InvalidRespawnDelay(s) => {
                write!(f, "respawn delay {s} s out of range (0..={MAX_VEHICLE_RESPAWN_DELAY})")
            }
            ApiError::VehicleNotRc(id) => write!(f, "vehicle id {} is not an RC model", id.0),
            ApiError::VehicleTooFar(id) => {
                write!(f, "vehicle id {} is farther from the player than the RC range", id.0)
            }
            ApiError::VehicleRemoteTaken(id) => write!(f, "another player drives vehicle id {}", id.0),
            ApiError::PlayerInVehicle(id) => write!(f, "player id {} is in a vehicle", id.0),
            ApiError::PlayerCuffed(id) => write!(f, "player id {} is cuffed and cannot drive", id.0),
            ApiError::PlayerDrivesRemote(id) => write!(f, "player id {} drives an RC vehicle", id.0),
            ApiError::PlayerHidden(id) => write!(f, "player id {} is hidden", id.0),
            ApiError::InvalidRcRange(r) => write!(f, "RC range {r} out of range (0..={RC_MAX_RANGE}, finite)"),
            ApiError::InvalidVehiclePosition => write!(
                f,
                "vehicle position must be finite and within the world (|x|, |y| <= {WORLD_HALF_EXTENT}, \
                 {WORLD_MIN_Z} <= z <= {WORLD_MAX_Z})"
            ),
            ApiError::InvalidVehicleRotation => write!(f, "vehicle rotation must be finite (no NaN/Inf)"),
            ApiError::InvalidVehicleVelocity(v) => {
                write!(
                    f,
                    "vehicle velocity {v} m/s out of range (<= {MAX_VEHICLE_VELOCITY}, finite)"
                )
            }
            ApiError::InvalidVehicleTurnVelocity(v) => write!(
                f,
                "vehicle turn velocity {v} rad/s out of range (<= {MAX_VEHICLE_TURN_VELOCITY}, finite)"
            ),
            ApiError::InvalidVehicleColor(c) => write!(f, "vehicle color {c} out of range (0..={VEHICLE_MAX_COLOR})"),
            ApiError::VehicleIsTrain(id) => write!(f, "vehicle id {} is a train (it keeps to its track)", id.0),
            ApiError::VehicleTrainModel(id) => write!(
                f,
                "vehicle id {}: a train keeps its model, and no vehicle becomes a train",
                id.0
            ),
            ApiError::VehicleNoExtra(model, extra) => {
                write!(f, "vehicle model {model} has no extra {}", u16::from(*extra) + 1)
            }
            ApiError::VehicleExtraTwice(extra) => {
                write!(f, "extra {} is given twice", u16::from(*extra) + 1)
            }
            ApiError::VehicleFrozen(id) => write!(f, "vehicle id {} is frozen", id.0),
            ApiError::InvalidNametag(why) => write!(f, "invalid nametag: {why}"),
            ApiError::InvalidPlayerName(why) => write!(f, "invalid player name: {why}"),
            ApiError::PlayerNameTaken => write!(f, "another player has this name"),
            ApiError::InvalidChatBubble(why) => write!(f, "invalid chat bubble: {why}"),
            ApiError::InvalidPhysics(why) => write!(f, "invalid {why}"),
            ApiError::InvalidSound(sound) => write!(f, "sound {sound} is not one a client plays"),
            ApiError::InvalidSoundPosition => write!(
                f,
                "sound position must be finite and within the world (|x|, |y| <= {WORLD_HALF_EXTENT}, \n                 {WORLD_MIN_Z} <= z <= {WORLD_MAX_Z})"
            ),
            ApiError::InvalidAudioStream(why) => write!(f, "invalid audio stream: {why}"),
            ApiError::SoundNotInWorld(sound) => {
                write!(
                    f,
                    "sound {sound} plays without a place in the world, so it cannot follow an entity"
                )
            }
            ApiError::SoundNotFound(id) => write!(f, "no such sound id {}", id.0),
            ApiError::TooManySounds(limit) => {
                let (whose, max) = match limit {
                    SoundLimit::Server => ("server", MAX_SOUNDS),
                    SoundLimit::Entity => ("entity", MAX_SOUNDS_PER_ENTITY),
                };
                write!(f, "too many sounds (the {whose} holds {max})")
            }
            ApiError::InvalidTrainSpeed(v) => {
                write!(
                    f,
                    "train speed {v} km/h out of range (|v| <= {TRAIN_MAX_SPEED_KMH}, finite)"
                )
            }
            ApiError::InvalidVehicleHealth(h) => {
                write!(f, "vehicle health {h} out of range (0..={VEHICLE_MAX_HEALTH}, finite)")
            }
            ApiError::InvalidVehicleDamage => write!(
                f,
                "vehicle damage out of range (panels 0..=3, doors 0/2/4, lights 0..=1, wheels 0..=2)"
            ),
            ApiError::InvalidWantedLevel(l) => write!(f, "wanted level {l} out of range (0..={MAX_WANTED_LEVEL})"),
            ApiError::InvalidPosition => write!(f, "position must be finite and within the world"),
            ApiError::InvalidInterior(i) => write!(f, "interior {i} out of range (0..={MAX_AREA})"),
            ApiError::InvalidReason => write!(f, "kick reason too long (max {KICK_REASON_LEN} bytes)"),
            ApiError::InvalidWeapon(t) => {
                write!(
                    f,
                    "invalid weapon type {t} (must be a grantable weapon id 1..={MAX_WEAPON_TYPE}, excluding 19..=21)"
                )
            }
            ApiError::InvalidAmmo(a) => write!(f, "ammo {a} out of range (max {MAX_WEAPON_AMMO})"),
            ApiError::InvalidClipAmmo(c) => {
                write!(
                    f,
                    "clip ammo {c} invalid (must be <= total ammo and below the wire sentinel)"
                )
            }
            ApiError::InvalidSkillIndex(i) => {
                write!(
                    f,
                    "weapon-skill index {i} out of range (0..={})",
                    WEAPON_SKILL_COUNT - 1
                )
            }
            ApiError::InvalidSkillValue(v) => {
                write!(f, "weapon-skill value {v} out of range (0..={MAX_WEAPON_SKILL})")
            }
            ApiError::InvalidRewardAmount(a) => {
                write!(
                    f,
                    "reward amount {a} out of range (must be finite, >0, <={MAX_VITAL_REWARD})"
                )
            }
            ApiError::InvalidRewardMax(m) => {
                write!(
                    f,
                    "reward max {m} out of range (must be finite, >0, <={MAX_VITAL_REWARD})"
                )
            }
            ApiError::InvalidVital(v) => {
                write!(f, "vital value {v} out of range (must be finite, 0..={MAX_VITAL_SET})")
            }
            ApiError::InvalidSkin(m) => write!(f, "model {m} not in the allowed player-skin catalog"),
            ApiError::InvalidVariant(v) => write!(f, "appearance variant {v} invalid (must be non-zero)"),
            ApiError::UnknownClothingItem => write!(
                f,
                "no clothing item of that name: a game item of the clothing catalog or <resource>.<item> of a running                  resource"
            ),
            ApiError::UnknownClothingSlot => {
                write!(
                    f,
                    "no body slot of that name: one of {}",
                    crate::clothing::SLOT_NAMES.join(", ")
                )
            }
            ApiError::UnknownEntityImage => write!(
                f,
                "no image or screen of that name: one of [images] or [screens] of this resource, or <resource>.<name> of                  a running resource"
            ),
            ApiError::Screen(e) => write!(f, "{e}"),
            ApiError::Hud(e) => write!(f, "{e}"),
            ApiError::InvalidTextureName => write!(
                f,
                "no texture name: the game's texture name of [a-z0-9_-], or a pattern of one with * and ?, 1..63 bytes, \
                 without T_ and _BC, or paintjob"
            ),
            ApiError::UnknownModelMaterial(model) => {
                write!(f, "resource model {model} has no material of that name in its glb")
            }
            ApiError::PaintjobOnlyOnVehicles => write!(f, "only a vehicle has a paintjob livery"),
            ApiError::UnknownEffect => write!(
                f,
                "no effect of that name: one of [effects] of this resource, or <resource>.<effect> of a running resource"
            ),
            ApiError::EffectOnPaintjob => write!(f, "an effect goes on a texture or a material, not on the paintjob"),
            ApiError::ScrollOnlyOnObjects => {
                write!(
                    f,
                    "a scrolling effect draws only on objects, not on vehicles, players or actors"
                )
            }
            ApiError::TooManyEntityEffects => {
                write!(
                    f,
                    "an entity holds at most {} effects",
                    crate::protocol::MAX_ENTITY_EFFECTS
                )
            }
            ApiError::UndeclaredEffectProperty(name) => {
                write!(
                    f,
                    "the effect declares no {name}: a change sets only the properties [effects] declares"
                )
            }
            ApiError::InvalidEffectChange(rule) => write!(f, "{rule}"),
            ApiError::TooManyEntityTextures => {
                write!(
                    f,
                    "an entity holds at most {} textures",
                    crate::protocol::MAX_ENTITY_TEXTURES
                )
            }
            ApiError::UnknownResourceClip => write!(
                f,
                "no clip of that name: a clip of block <block> of [animations] of running resource <resource>, named <resource>.<block>"
            ),
            ApiError::InvalidGameClip => write!(
                f,
                "a clip of the game is named by its block, 1..=15 printable ASCII characters without spaces or a dot, and its name, 1..=23 printable ASCII characters without spaces"
            ),
            ApiError::TooManyAnimationReplacements => write!(
                f,
                "a player or an actor holds at most {} animation replacements",
                crate::protocol::MAX_ANIMATION_REPLACEMENTS
            ),
            ApiError::InvalidTime(h, m) => {
                write!(
                    f,
                    "time {h}:{m} out of range (hours 0..={MAX_TIME_HOURS}, minutes 0..={MAX_TIME_MINUTES})"
                )
            }
            ApiError::InvalidWeather(w) => write!(f, "weather {w} out of range (0..={MAX_WEATHER})"),
            ApiError::InvalidDriveByWeapon(w) => {
                write!(
                    f,
                    "weapon {w} has no drive-by ({DRIVEBY_FIRST_WEAPON}..={})",
                    DRIVEBY_FIRST_WEAPON + DRIVEBY_WEAPON_COUNT as u32 - 1
                )
            }
            ApiError::InvalidPriceFactor(factor) => write!(
                f,
                "price factor {factor} out of range (0..={})",
                super::shops::MAX_PRICE_FACTOR
            ),
            ApiError::EntranceNotFound(id) => write!(f, "no entrance with id {id}"),
            ApiError::InvalidGarage(id) => write!(f, "garage {id} out of range (0..{GARAGE_COUNT})"),
            ApiError::NoDrawDistanceModel(model) => {
                write!(
                    f,
                    "model {model} is not an object model of the game or of a running resource"
                )
            }
            ApiError::NotReplaced(model) => write!(f, "no running resource replaces game model {model}"),
            ApiError::NotRetextured(Some(model)) => {
                write!(f, "no running resource retextures that texture of game model {model}")
            }
            ApiError::NotRetextured(None) => {
                write!(f, "no running resource retextures that texture of every game model")
            }
            ApiError::InvalidDrawDistance(meters) => write!(
                f,
                "draw distance {meters} out of range ({MIN_MODEL_DRAW_DISTANCE}..={MAX_MODEL_DRAW_DISTANCE} m)"
            ),
            ApiError::DrawDistanceHeld(model) => {
                write!(f, "another resource set the draw distance of model {model}")
            }
            ApiError::TooManyDrawDistances => write!(
                f,
                "too many models with a draw distance (the server holds {MAX_MODEL_DRAW_DISTANCES})"
            ),
            ApiError::NoModelHours(model) => write!(
                f,
                "model {model} is not a timed object model of the game or a model of a running resource with hours"
            ),
            ApiError::InvalidModelHours(on, off) => write!(
                f,
                "hours {on}-{off} out of range (on 0..={MAX_MODEL_HOUR_ON}, off 0..={MAX_MODEL_HOUR_OFF}, not the same)"
            ),
            ApiError::TooManyModelHours => write!(
                f,
                "too many model hours (the server holds {MAX_MODEL_HOURS} over every model and resource)"
            ),
            ApiError::NoModelPhysics(model) => write!(
                f,
                "model {model} is not an object model of the game with physical properties"
            ),
            ApiError::InvalidModelPhysics(name, value) => {
                let range = MODEL_PHYSICS_PROPERTIES
                    .iter()
                    .find(|(n, _)| n == name)
                    .map(|(_, r)| r.clone())
                    .unwrap_or(0.0..=0.0);
                write!(f, "{name} {value} out of range ({}..={})", range.start(), range.end())
            }
            ApiError::FixedModelMass => write!(f, "a fixed model takes no mass"),
            ApiError::NoSurface(surface) => write!(
                f,
                "surface {surface} is not a surface of the game (0..={})",
                crate::surfaces::SURFACES.len() - 1
            ),
            ApiError::InvalidSurfaceProperties => write!(f, "surface properties out of range"),
            ApiError::TooManySurfaceProperties => write!(
                f,
                "too many surface properties (the server holds {MAX_SURFACE_PROPERTIES} over every surface and resource)"
            ),
            ApiError::TooManyModelPhysics => write!(
                f,
                "too many model physical properties (the server holds {MAX_MODEL_PHYSICS} over every model and resource)"
            ),
            ApiError::NoDamageMultiplier(w) => write!(
                f,
                "weapon {w} has no damage multiplier (melee 0..=15 and 46, fire 37, spray 41 and 42, explosion 51,                  Predator guns 52)"
            ),
            ApiError::InvalidDamageMultiplier(m) => {
                write!(f, "damage multiplier {m} out of range (0..={MAX_DAMAGE_MULTIPLIER})")
            }
            ApiError::InvalidDriveByInterval(ms) => {
                write!(
                    f,
                    "drive-by interval {ms} out of range ({MIN_DRIVEBY_INTERVAL_MS}..={MAX_DRIVEBY_INTERVAL_MS} ms)"
                )
            }
            ApiError::InvalidMinuteMs(ms) => {
                write!(
                    f,
                    "game-minute duration {ms} out of range ({MIN_MINUTE_MS}..={MAX_MINUTE_MS} ms)"
                )
            }
            ApiError::InvalidUtcOffset(o) => {
                write!(
                    f,
                    "utc offset {o} out of range ({MIN_UTC_OFFSET_MIN}..={MAX_UTC_OFFSET_MIN} minutes)"
                )
            }
            ApiError::InvalidMoney(m) => write!(f, "money {m} out of range ({MIN_MONEY}..={MAX_MONEY})"),
            ApiError::InvalidWalkingStyle(s) => {
                write!(f, "walking style {s} not a move-anim group (0 or 54..=70 or 118..=138)")
            }
            ApiError::InvalidFightingStyle(s) => {
                write!(f, "fighting style {s} not a player style (4..=7, 15 or 16)")
            }
            ApiError::InvalidGhostGroup(g) => {
                write!(f, "ghost group {g} out of range (1..={})", u32::MAX - 1)
            }
            ApiError::InvalidDamageProofClasses(c) => {
                write!(f, "damage protection classes {c:#04x} name no class or an unknown one")
            }
            ApiError::InvalidControls(c) => write!(f, "player controls {c:#06x} name no control or an unknown one"),
            ApiError::PlayerNotAlive(id) => write!(f, "player id {} is not alive", id.0),
            ApiError::PlayerNotSpawned(id) => {
                write!(f, "player id {} is not spawned yet", id.0)
            }
            ApiError::InvalidAnimName => {
                write!(
                    f,
                    "animation lib/name must be 1..={} printable ASCII characters",
                    ANIM_NAME_LEN - 1
                )
            }
            ApiError::InvalidAnimDelta(d) => write!(f, "animation blend delta {d} invalid (must be finite and > 0)"),
            ApiError::InvalidAnimTime(t) => {
                write!(f, "animation time {t} ms out of range (max {MAX_ANIM_TIME_MS})")
            }
            ApiError::InvalidAnimProgress(p) => {
                write!(f, "animation progress {p} out of range (must be finite, 0..=1)")
            }
            ApiError::InvalidAnimSpeed(s) => {
                write!(
                    f,
                    "animation speed {s} out of range (must be finite, 0..={MAX_ANIM_SPEED})"
                )
            }
            ApiError::PlayerNotAnimating(id) => {
                write!(f, "player id {} has no animation playing", id.0)
            }
            ApiError::UnknownGlitch => write!(f, "unknown weapon glitch (\"fast_fire\" or \"quick_reload\")"),
            ApiError::NothingToReload(id) => write!(f, "player id {} holds no weapon that needs a reload", id.0),
            ApiError::NoSatchels(id) => write!(f, "player id {} has no live satchel", id.0),
            ApiError::InvalidExplosionType(t) => {
                write!(f, "explosion type {t} out of range (0..={MAX_EXPLOSION_TYPE})")
            }
            ApiError::InvalidProjectileType(t) => write!(
                f,
                "projectile type {t} is not one the server launches (16 grenade, 17 teargas, 18 molotov, 19 rocket, \
                 20 heat-seeking rocket, 21 freefall bomb, 58 flare)"
            ),
            ApiError::InvalidProjectilePosition => write!(
                f,
                "projectile position must be finite and within the world (|x|, |y| <= {WORLD_HALF_EXTENT}, \
                 {WORLD_MIN_Z} <= z <= {WORLD_MAX_Z})"
            ),
            ApiError::InvalidProjectileDirection => {
                write!(
                    f,
                    "projectile direction must be finite and not zero; a rocket needs one"
                )
            }
            ApiError::InvalidProjectileSpeed(v) => {
                write!(
                    f,
                    "projectile speed {v} out of range (0..={MAX_PROJECTILE_START_SPEED} m/s)"
                )
            }
            ApiError::ProjectileTargetNotHoming(t) => {
                write!(
                    f,
                    "projectile type {t} takes no target: only a heat-seeking rocket (20) does"
                )
            }
            ApiError::TargetInOtherWorld(id) => write!(
                f,
                "vehicle id {} is in another virtual world or interior than the projectile or weapon",
                id.0
            ),
            ApiError::WorldWeaponNotFound(id) => write!(f, "no such world weapon id {}", id.0),
            ApiError::TooManyWorldWeapons => write!(f, "too many world weapons (at most {MAX_WORLD_WEAPONS})"),
            ApiError::InvalidWorldWeapon(w) => {
                write!(
                    f,
                    "weapon {w} cannot stand in the world: only a hitscan weapon (22..=34, 38) can"
                )
            }
            ApiError::InvalidWorldWeaponPosition => write!(
                f,
                "world weapon position must be finite and within the world (|x|, |y| <= {WORLD_HALF_EXTENT}, \
                 {WORLD_MIN_Z} <= z <= {WORLD_MAX_Z})"
            ),
            ApiError::InvalidWorldWeaponRotation => {
                write!(
                    f,
                    "rotation must be finite and at most {MAX_OBJECT_ROTATION} degrees on each axis"
                )
            }
            ApiError::InvalidWorldWeaponInterval(ms) => write!(
                f,
                "fire interval {ms} out of range ({MIN_WORLD_WEAPON_INTERVAL_MS}..={MAX_WORLD_WEAPON_INTERVAL_MS} ms)"
            ),
            ApiError::InvalidExplosionPosition => write!(
                f,
                "explosion position must be finite and within the world (|x|, |y| <= {WORLD_HALF_EXTENT}, \
                 {WORLD_MIN_Z} <= z <= {WORLD_MAX_Z})"
            ),
            ApiError::InvalidFirePosition => write!(
                f,
                "fire position must be finite and within the world (|x|, |y| <= {WORLD_HALF_EXTENT}, \
                 {WORLD_MIN_Z} <= z <= {WORLD_MAX_Z})"
            ),
            ApiError::InvalidFireSize(s) => {
                write!(f, "fire size {s} out of range ({MIN_FIRE_SIZE}..={MAX_FIRE_SIZE})")
            }
            ApiError::InvalidExtinguishRadius(r) => {
                write!(
                    f,
                    "extinguish radius {r} out of range (must be above 0, at most {MAX_EXTINGUISH_RADIUS})"
                )
            }
            ApiError::PlayerInOtherWorld(id) => {
                write!(
                    f,
                    "player id {} is in another virtual world or interior than the explosion, fire or projectile",
                    id.0
                )
            }
            ApiError::EntitiesApart(a, b) => {
                write!(f, "{a} and {b} are in different virtual worlds or interiors")
            }
            ApiError::InvalidBanReason => write!(
                f,
                "ban reason must be printable and at most {CONNECT_REJECT_TEXT_LEN} bytes"
            ),
            ApiError::InvalidBanDuration(s) => {
                write!(
                    f,
                    "ban duration {s} s out of range (1..={} s, or none for good)",
                    u32::MAX
                )
            }
            ApiError::NotBanned(ip) => write!(f, "{ip} is not banned"),
            ApiError::BanListUnsaved => write!(f, "the ban list file could not be written; nothing changed"),
            ApiError::ReliableQueueFull => write!(f, "reliable tx queue full"),
            ApiError::InvalidPassword => write!(
                f,
                "the password must be 1..{MAX_PASSWORD_BYTES} bytes of text without control characters"
            ),
            ApiError::PendingNotFound(id) => write!(f, "no connection waits for login as player id {}", id.0),
            ApiError::InvalidAccount => write!(
                f,
                "an account key is 1..{} printable ASCII characters without spaces",
                crate::roles::MAX_ACCOUNT_KEY
            ),
            ApiError::UnknownAuthProvider => write!(f, "the server config names no such auth provider"),
            ApiError::AuthRequestGone => write!(f, "the auth request is no longer waiting for a reply"),
            ApiError::InvalidAuthReply(why) => write!(f, "invalid auth reply: {why}"),
        }
    }
}

impl std::error::Error for ApiError {}

impl ApiError {
    /// The error of a reliable-lane send to `id` that the roster could not queue.
    pub(super) fn reliable(id: PlayerId) -> impl FnOnce(ReliableSendError) -> ApiError {
        move |e| match e {
            ReliableSendError::PlayerNotFound => ApiError::PlayerNotFound(id),
            ReliableSendError::QueueFull => ApiError::ReliableQueueFull,
        }
    }
}
