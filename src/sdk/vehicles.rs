//! Vehicles: creation, seats, pose, look, tuning, damage, trains, trailers and remote control.

use std::time::Duration;

use crate::ids::{PlayerId, VehicleId};
use crate::protocol::pos_in_world;
use crate::protocol::{
    HANDLING_ABS, HANDLING_DRIVE_TYPE, HANDLING_HANDBRAKE_REAR_WHEEL_STEER, HANDLING_PROPERTIES,
    HANDLING_STEER_REAR_WHEELS, MAX_VEHICLE_DIRT, MAX_VEHICLE_NITRO, TRAIN_TRACKS, VEHICLE_COMPONENT_SLOTS,
    VEHICLE_MAX_COLOR, VEHICLE_MAX_RAIL, VEHICLE_PLATE_LEN, VehicleDamageStatus, gravity_vector_ok, handling_value_ok,
    plate_is_valid,
};
use crate::protocol::{
    VEHICLE_FULL_HEALTH, VEHICLE_GEAR_UP, VEHICLE_MAX_DOOR_STATE, VEHICLE_MAX_PANEL_STATE, VEHICLE_MAX_TURRET_PITCH,
    VEHICLE_MAX_WHEEL_STATE, vehicle_health_ok, vehicle_max_part,
};
use crate::roster::{
    ModelHandlingError, OccupancyError, PlayerVehicleParamsError, RC_MAX_RANGE, RemoteError, STEPS_PER_SECOND,
    TowError, TrainEdit, TuningEdit, VehicleEdit, VehicleEditError, VehiclePose, euler_of_rotation, rotation_of_euler,
};
use crate::send::Send;
use crate::vehicle_models::VehicleKind;
use crate::vehicles::{NitroMode, PlayerVehicleParams, VehicleParam, VehicleSpec, VehicleVariant, Winch};
use crate::world_scope::WorldScope;
use crate::{vehicle_handling, vehicle_models, vehicle_tuning};

use super::ServerApi;
use super::error::ApiError;
use super::lookup::{FindError, FindTarget, find_named};

pub use crate::protocol::{MAX_VEHICLE_MODEL, MIN_VEHICLE_MODEL};

/// A vehicle model `create_vehicle` accepts, as `vehicle_model_info` describes it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VehicleModelInfo {
    /// The game's name of the model, or the name of a resource vehicle model in its resource's manifest.
    pub name: String,
    /// The kind of the model, or of a resource vehicle model's base.
    pub kind: VehicleKind,
    /// The seats players sit in, the driver's included: none on a trailer and on a remote-controlled model.
    pub seats: usize,
}

/// Read-only view of a server-owned vehicle (server state, not client physics): `health` and `damage` as the
/// controlling player reports them (0 once blown up), and whether it is a wreck.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct VehicleView {
    /// The model it was made as: a resource vehicle model keeps its own number.
    pub model: u16,
    pub pos: [f32; 3],
    pub heading: f32,
    /// Pitch (nose up), roll (right side down) and heading in degrees (`set_vehicle_rotation`).
    pub rotation: [f32; 3],
    /// Its velocity (m/s) and turn velocity (rad/s) as its controller last reported them or the gamemode set them.
    pub velocity: [f32; 3],
    pub turn_velocity: [f32; 3],
    /// Held still: by `set_vehicle_frozen` or by its frozen driver (`set_frozen`).
    pub frozen: bool,
    /// The last player at its wheel; None once that player left.
    pub last_driver: Option<PlayerId>,
    /// How many players sit in it.
    pub occupant_count: usize,
    pub colors: [u8; 2],
    /// The extras every copy shows.
    pub variant: VehicleVariant,
    pub scope: WorldScope,
    pub health: f32,
    pub wrecked: bool,
    pub damage: VehicleDamage,
    /// Its server-owned params; a door is open when the last command opened it.
    pub engine: bool,
    pub lights: bool,
    pub locked: bool,
    pub doors_open: [bool; 6],
    /// Whether its alarm sounds.
    pub alarm: bool,
    /// Whether it has a siren the driver switches with the horn, and whether that siren is on.
    pub has_siren: bool,
    pub siren: bool,
    /// Whether it is damage-proof (ADR 0134).
    pub damage_proof: bool,
    /// Whether its landing gear is down or going down, by its controller's last accepted frame or the gamemode's last
    /// command; None for a vehicle whose gear does not retract.
    pub landing_gear_down: Option<bool>,
    /// Its turret's yaw (degrees from straight ahead, counterclockwise seen from above) and pitch (degrees, up is
    /// positive), sourced like the landing gear; None for a model without a turret.
    pub turret: Option<[f32; 2]>,
    /// How far its moving part is moved, 0 at rest ..= 1, sourced like the landing gear; None for a model without one.
    pub moving_part: Option<f32>,
    /// The vehicle towing it.
    pub tractor: Option<VehicleId>,
    /// A train engine's state.
    pub train: Option<TrainView>,
    /// The player driving it remotely (an RC model).
    pub remote: Option<PlayerId>,
    /// Whether the fire key and a crash blow the RC up.
    pub rc_detonation: bool,
    /// The winch of a helicopter.
    pub winch: Option<Winch>,
    /// The helicopter whose winch carries it.
    pub lifter: Option<VehicleId>,
    /// The dirt level every copy holds, 0 ..= `MAX_VEHICLE_DIRT`.
    pub dirt: u8,
    /// Its own gravity (ADR 0143), None while it falls by its world's.
    pub gravity: Option<[f32; 3]>,
    /// Its tuning: the part of each kind (index = kind, 0 = none), paintjob, number plate (None = the game's own),
    /// taxi light and nitro charges left (0 without nitro).
    pub components: [u16; VEHICLE_COMPONENT_SLOTS],
    pub paintjob: Option<u8>,
    pub plate: Option<[u8; VEHICLE_PLATE_LEN]>,
    pub taxi_light: bool,
    pub nitro: u8,
    /// How its nitro burns, kept without the part.
    pub nitro_mode: NitroMode,
    /// Whether its nitro burns, by the level of its controller's last accepted frame; a charge counts as burnt out after
    /// the longest it burns, frames or not, and held nitro burns only under a live driver (not paused), from that
    /// driver's own frames.
    pub nitro_burning: bool,
    /// Its handling by property (`vehicle_handling_properties`, HANDLING.CFG units): the gamemode's where set, else
    /// its model's own.
    pub handling: [f32; HANDLING_PROPERTIES],
    /// Which of its wheels are on the ground, as its controller's copy reported them within the last half second; None
    /// without a fresh report from its current driver or syncer, and for a boat or a train.
    pub wheels_on_ground: Option<WheelsOnGround>,
    /// Where a respawn puts it (`set_vehicle_respawn_point`; its creation point until then).
    pub respawn_pos: [f32; 3],
    pub respawn_heading: f32,
    /// Seconds it may stand idle before the core respawns it; 0 = never (`set_vehicle_respawn_delay`).
    pub respawn_delay: u32,
    /// How long until the core respawns it, if nobody uses it before; None while no idle count runs.
    pub respawn_in: Option<Duration>,
}

/// The wheels of a vehicle on the ground, in `VehicleDamage::wheels` order: a car's (and any four-wheeled vehicle's)
/// front-left, rear-left, front-right and rear-right, a bike's front and rear.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WheelsOnGround {
    on_ground: [bool; 4],
    count: usize,
}

impl WheelsOnGround {
    /// Whether each wheel is on the ground: four entries for a four-wheeled vehicle, two for a bike.
    pub fn wheels(&self) -> &[bool] {
        &self.on_ground[..self.count]
    }
}

/// The longest respawn delay, seconds (a day).
pub const MAX_VEHICLE_RESPAWN_DELAY: u32 = 86_400;

/// The fastest a gamemode sets a vehicle moving (m/s) and turning (rad/s): below what its controller's frames may
/// report, so the copy that took it keeps sending plausible frames.
pub const MAX_VEHICLE_VELOCITY: f32 = 200.0;
pub const MAX_VEHICLE_TURN_VELOCITY: f32 = 25.0;

/// The kind of vehicle part `component` is (0..`VEHICLE_COMPONENT_SLOTS`; a vehicle carries one of each), None for an
/// id that is not a part.
pub fn vehicle_component_slot(component: u16) -> Option<u8> {
    vehicle_tuning::component_slot(component).and_then(|s| u8::try_from(s).ok())
}

/// Every handling property a gamemode sets (`set_vehicle_handling`), in `VehicleView::handling` order.
pub fn vehicle_handling_properties() -> &'static [&'static str] {
    &vehicle_handling::PROPERTIES
}

/// The index of handling property `name` in `vehicle_handling_properties`.
pub fn vehicle_handling_property(name: &str) -> Option<usize> {
    vehicle_handling::property_index(name)
}

/// How a gamemode gives the value of a handling property.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HandlingKind {
    Number,
    /// 1 (true) or 0 (false).
    Boolean,
    /// The index of its name in `VEHICLE_DRIVE_TYPES`.
    DriveType,
}

/// The kind of handling property `property` (an index into `vehicle_handling_properties`).
pub fn vehicle_handling_kind(property: usize) -> HandlingKind {
    match property {
        HANDLING_ABS | HANDLING_STEER_REAR_WHEELS | HANDLING_HANDBRAKE_REAR_WHEEL_STEER => HandlingKind::Boolean,
        HANDLING_DRIVE_TYPE => HandlingKind::DriveType,
        _ => HandlingKind::Number,
    }
}

/// The drive types by value of the `drive_type` handling property: front, rear and all wheels.
pub const VEHICLE_DRIVE_TYPES: [&str; 3] = ["fwd", "rwd", "awd"];

/// A handling profile: a value for some handling properties (indices into `vehicle_handling_properties`, HANDLING.CFG
/// units), None for the rest.
pub type HandlingProfile = [Option<f32>; HANDLING_PROPERTIES];

/// The resource that set a model's handling profile; only it resets the profile, and its stop does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HandlingOwner(pub u32);

// The first value of `profile` out of its property's range.
fn handling_profile_error(profile: &HandlingProfile) -> Option<ApiError> {
    profile.iter().enumerate().find_map(|(i, v)| {
        v.filter(|&v| !handling_value_ok(i, v))
            .map(|v| ApiError::InvalidHandlingValue(vehicle_handling::PROPERTIES[i], v))
    })
}

/// Every part a vehicle of `model` takes, by the game's own data (empty for a model that takes none).
pub fn vehicle_compatible_components(model: u16) -> Vec<u16> {
    vehicle_tuning::compatible_components(model)
}

/// How many paintjobs vehicle `model` has.
pub fn vehicle_paintjobs(model: u16) -> u8 {
    vehicle_tuning::paintjobs(model)
}

/// The server state of a train: where it faces (along its track = clockwise), whether it is off its rails, whether the
/// game may derail it, its speed in km/h where it faces (negative = backing) and its place on its track (meters from
/// the track start; None before a copy reported it and off its rails), as its controller last reported them or the
/// gamemode set them.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TrainView {
    pub clockwise: bool,
    pub derailed: bool,
    pub derailable: bool,
    pub speed_kmh: f32,
    pub position: Option<f32>,
    pub track: Option<u8>,
}

// Train speeds cross the API in km/h; the game keeps units per physics step (1 = 50 m/s) along its track.
const TRAIN_KMH_PER_UNIT: f32 = 180.0;
/// The fastest train speed the gamemode sets, km/h either way.
pub const TRAIN_MAX_SPEED_KMH: f32 = crate::protocol::TRAIN_MAX_SPEED * TRAIN_KMH_PER_UNIT;

/// The visible damage of a vehicle, part by part:
/// - `panels`: front-left wing, front-right wing, rear-left wing, rear-right wing, windscreen, front bumper, rear
///   bumper; 0 intact ..= 3 worst;
/// - `doors`: bonnet, boot, front-left, front-right, rear-left, rear-right; 0 intact, 2 bashed, 4 missing (whether a
///   door stands open is not damage);
/// - `lights`: front-left, front-right, rear-right, rear-left; 0 intact, 1 smashed;
/// - `wheels`: front-left, rear-left, front-right, rear-right; 0 intact, 1 burst, 2 missing.
///
/// Bikes, boats and aircraft carry none of it (always intact).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct VehicleDamage {
    pub panels: [u8; 7],
    pub doors: [u8; 6],
    pub lights: [u8; 4],
    pub wheels: [u8; 4],
}

impl VehicleDamage {
    /// Whether every part state is one a gamemode may set.
    pub fn is_valid(&self) -> bool {
        self.panels.iter().all(|&p| u32::from(p) <= VEHICLE_MAX_PANEL_STATE)
            && self.doors.iter().all(|&d| matches!(d, 0 | 2 | VEHICLE_MAX_DOOR_STATE))
            && self.lights.iter().all(|&l| l <= 1)
            && self.wheels.iter().all(|&w| w <= VEHICLE_MAX_WHEEL_STATE)
    }

    fn to_wire(self) -> VehicleDamageStatus {
        VehicleDamageStatus {
            panels: (0..7).fold(0, |acc, i| acc | u32::from(self.panels[i] & 0xF) << (4 * i)),
            doors: self.doors,
            lights: (0..4).fold(0, |acc, i| acc | u32::from(self.lights[i] & 0x3) << (2 * i)),
            wheels: self.wheels,
        }
    }

    pub(crate) fn from_wire(s: &VehicleDamageStatus) -> VehicleDamage {
        VehicleDamage {
            panels: std::array::from_fn(|i| ((s.panels >> (4 * i)) & 0xF) as u8),
            doors: s.doors,
            lights: std::array::from_fn(|i| ((s.lights >> (2 * i)) & 0x3) as u8),
            wheels: s.wheels,
        }
    }
}

// Wraps per-recipient (addr, packet) pairs into single-recipient `Send`s.
fn vehicle_edit_error(e: VehicleEditError, vehicle: VehicleId) -> ApiError {
    match e {
        VehicleEditError::VehicleNotFound => ApiError::VehicleNotFound(vehicle),
        VehicleEditError::Wrecked => ApiError::VehicleWrecked(vehicle),
        VehicleEditError::NotTrain => ApiError::VehicleNotTrain(vehicle),
        VehicleEditError::Derailed => ApiError::TrainDerailed(vehicle),
        VehicleEditError::TrackUnknown => ApiError::TrainTrackUnknown(vehicle),
        VehicleEditError::NotHelicopter => ApiError::VehicleNotHelicopter(vehicle),
        VehicleEditError::NoSiren => ApiError::VehicleNoSiren(vehicle),
        VehicleEditError::SirenUnsupported => ApiError::VehicleSirenUnsupported(vehicle),
        VehicleEditError::NoLandingGear => ApiError::VehicleNoLandingGear(vehicle),
        VehicleEditError::NoTurret => ApiError::VehicleNoTurret(vehicle),
        VehicleEditError::NoMovingPart => ApiError::VehicleNoMovingPart(vehicle),
        VehicleEditError::HasDriver => ApiError::VehicleDriven(vehicle),
        VehicleEditError::ComponentUnfit(c) => ApiError::VehicleComponentUnfit(vehicle, c),
        VehicleEditError::NoComponent(c) => ApiError::VehicleNoComponent(vehicle, c),
        VehicleEditError::NoPaintjob(p) => ApiError::VehicleNoPaintjob(vehicle, p),
        VehicleEditError::NotTaxi => ApiError::VehicleNotTaxi(vehicle),
        VehicleEditError::NoNitro => ApiError::VehicleNoNitro(vehicle),
        VehicleEditError::Train => ApiError::VehicleIsTrain(vehicle),
        VehicleEditError::TrainModel => ApiError::VehicleTrainModel(vehicle),
        VehicleEditError::Frozen => ApiError::VehicleFrozen(vehicle),
        VehicleEditError::HandlingSuspension => ApiError::InvalidHandlingSuspension(vehicle),
    }
}

/// Whether `seconds` is a respawn delay a vehicle takes.
pub(crate) fn check_respawn_delay(seconds: u32) -> Result<(), ApiError> {
    if seconds > MAX_VEHICLE_RESPAWN_DELAY {
        return Err(ApiError::InvalidRespawnDelay(seconds));
    }
    Ok(())
}

/// The name, kind and seats of a game vehicle model `add_vehicle` accepts: any but a train carriage.
pub fn game_vehicle_model_info(model: u16) -> Option<VehicleModelInfo> {
    if !vehicle_models::is_spawnable(model) {
        return None;
    }
    model_info(vehicle_models::name(model)?.to_string(), model)
}

fn model_info(name: String, base: u16) -> Option<VehicleModelInfo> {
    Some(VehicleModelInfo {
        name,
        kind: vehicle_models::vehicle_kind(base)?,
        seats: vehicle_models::seat_count(base),
    })
}

/// The game vehicle model `add_vehicle` accepts that a command argument names: digits alone are its number, other text
/// a name compared by its letters and digits without case, the whole name first, then, for text with a letter, the part
/// of exactly one name.
pub fn find_game_vehicle_model(text: &str) -> Result<u16, FindError> {
    find_vehicle_model_among(text, |m| game_vehicle_model_info(m).is_some(), std::iter::empty())
}

// The vehicle model `text` names among the game's models and `resource`: numbers and names of resource vehicle models.
// `known` tells the numbers the text may give.
fn find_vehicle_model_among(
    text: &str,
    known: impl Fn(u16) -> bool,
    resource: impl Iterator<Item = (u16, String)>,
) -> Result<u16, FindError> {
    let game = (MIN_VEHICLE_MODEL..=MAX_VEHICLE_MODEL).filter_map(|m| Some((m, game_vehicle_model_info(m)?.name)));
    let entries = game.chain(resource).map(|(m, name)| (u32::from(m), name));
    let found = find_named(
        FindTarget::VehicleModel,
        text,
        |m| u16::try_from(m).is_ok_and(&known),
        entries,
    )?;
    Ok(u16::try_from(found).expect("a vehicle model number"))
}

// The facade error of a refused gamemode hitch whose vehicles exist and are intact.
fn tow_error(e: TowError, trailer: VehicleId, tractor: VehicleId) -> ApiError {
    match e {
        TowError::VehicleNotFound => ApiError::VehicleNotFound(tractor),
        TowError::Wrecked => ApiError::VehicleWrecked(tractor),
        TowError::OtherScope => ApiError::VehicleInOtherWorld(tractor),
        TowError::Driven => ApiError::VehicleDriven(trailer),
        TowError::Busy => ApiError::VehicleTowBusy(trailer, tractor),
        TowError::TooFar => ApiError::VehicleTooFarToTow(trailer, tractor),
        TowError::Frozen(id) => ApiError::VehicleFrozen(VehicleId(id)),
        TowError::CannotTow | TowError::Chain | TowError::NotController | TowError::StaleEpoch => {
            ApiError::VehicleCannotTow(trailer, tractor)
        }
    }
}

impl ServerApi<'_> {
    /// Creates a server-owned vehicle in the main world and streams it to the players in range.
    /// Validates the model range and that position/heading are finite. Returns the new id + the streaming sends.
    pub fn add_vehicle(&mut self, spec: VehicleSpec) -> Result<(VehicleId, Vec<Send>), ApiError> {
        self.add_vehicle_scoped(spec, WorldScope::default())
    }

    /// The game vehicle model whose rules apply to vehicles of `model`: the base of a resource vehicle model (ADR 0079),
    /// `model` itself for any other number.
    pub fn vehicle_rules_model(&self, model: u16) -> u16 {
        self.roster.resource_vehicle_base(model).unwrap_or(model)
    }

    /// The name, kind and seats of a vehicle model `add_vehicle` accepts: a game model as `game_vehicle_model_info`
    /// gives it, or a running resource vehicle model, whose kind and seats are its base's (ADR 0079).
    pub fn vehicle_model_info(&self, model: u16) -> Option<VehicleModelInfo> {
        match self.roster.resource_vehicle_base(model) {
            None => game_vehicle_model_info(model),
            Some(base) if vehicle_models::is_spawnable(base) => {
                model_info(self.roster.resource_model_name(model)?.1, base)
            }
            Some(_) => None,
        }
    }

    /// The vehicle model `add_vehicle` accepts that a command argument names, as `find_game_vehicle_model` takes it,
    /// among the game's models and the running resource vehicle models.
    pub fn find_vehicle_model(&self, text: &str) -> Result<u16, FindError> {
        let resource = self
            .roster
            .resource_vehicle_models()
            .filter(|&(m, _)| vehicle_models::is_spawnable(self.vehicle_rules_model(m)))
            .map(|(m, name)| (m, name.to_string()));
        find_vehicle_model_among(text, |m| self.vehicle_model_info(m).is_some(), resource)
    }

    /// Every part vehicles of `model` take: a resource vehicle model takes the parts of its base it has the tuning
    /// points or frames for (ADR 0079).
    pub fn vehicle_model_components(&self, model: u16) -> Vec<u16> {
        match self.roster.resource_vehicle_tuning(model) {
            Some(own) => own.compatible_components(self.vehicle_rules_model(model)),
            None => vehicle_compatible_components(model),
        }
    }

    /// How many extras vehicles of `model` have (0 ..= 6): a resource vehicle model has its own frames (ADR 0079).
    pub fn vehicle_model_extras(&self, model: u16) -> u8 {
        self.roster.vehicle_extra_count(model)
    }

    // Whether vehicles of `model` can show `variant`: extras the model has, two different ones.
    fn check_variant(&self, model: u16, variant: VehicleVariant) -> Result<(), ApiError> {
        let count = self.vehicle_model_extras(model);
        if let Some(&extra) = variant.iter().flatten().find(|&&e| e >= count) {
            return Err(ApiError::VehicleNoExtra(model, extra));
        }
        if let [Some(a), Some(b)] = variant
            && a == b
        {
            return Err(ApiError::VehicleExtraTwice(a));
        }
        Ok(())
    }

    /// How many paintjobs vehicles of `model` have: a resource vehicle model has its own (ADR 0079).
    pub fn vehicle_model_paintjobs(&self, model: u16) -> u8 {
        match self.roster.resource_vehicle_tuning(model) {
            Some(own) => own.paintjobs,
            None => vehicle_paintjobs(model),
        }
    }

    /// Creates a server-owned vehicle in an explicit world scope: only players sharing `scope`
    /// (and in range) are streamed it. Same validation as `add_vehicle`.
    pub fn add_vehicle_scoped(
        &mut self,
        spec: VehicleSpec,
        scope: WorldScope,
    ) -> Result<(VehicleId, Vec<Send>), ApiError> {
        let base = self.vehicle_rules_model(spec.model);
        if !crate::vehicle_models::is_spawnable(base) {
            return Err(ApiError::InvalidVehicleModel(spec.model));
        }
        if !spec.pos.iter().all(|v| v.is_finite()) || !pos_in_world(spec.pos) {
            return Err(ApiError::InvalidPosition);
        }
        if !spec.heading.is_finite() {
            return Err(ApiError::InvalidHeading);
        }
        if let Some(&c) = spec.colors.iter().find(|&&c| c > VEHICLE_MAX_COLOR) {
            return Err(ApiError::InvalidVehicleColor(c));
        }
        if let Some(variant) = spec.variant {
            self.check_variant(spec.model, variant)?;
        }
        if let Some(d) = spec.dirt.filter(|&d| d > MAX_VEHICLE_DIRT) {
            return Err(ApiError::InvalidVehicleDirt(d));
        }
        if self.roster.vehicle_room() == 0 {
            return Err(ApiError::TooManyVehicles);
        }
        let (id, sends) = self.roster.add_vehicle(spec, scope);
        Ok((VehicleId(id), sends))
    }

    /// Gives `vehicle` model `model` on every copy, keeping its id, life, pose, speeds, health, colors and the occupants
    /// of the seats the new model has (ADR 0105). Parts the model does not take, the paintjob, the siren and the damage of
    /// another kind of vehicle reset; occupants of other seats get out and links the model cannot keep end, without
    /// events. Refused for a model no vehicle is created as (`InvalidVehicleModel`), a wreck (`VehicleWrecked`), a train
    /// or a train model (`VehicleTrainModel`) and handling of the vehicle's own that would not hold on the new model
    /// (`InvalidHandlingSuspension`).
    pub fn set_vehicle_model(&mut self, vehicle: VehicleId, model: u16) -> Result<Vec<Send>, ApiError> {
        if self.roster.vehicle(vehicle.0).is_none() {
            return Err(ApiError::VehicleNotFound(vehicle));
        }
        if !crate::vehicle_models::is_spawnable(self.vehicle_rules_model(model)) {
            return Err(ApiError::InvalidVehicleModel(model));
        }
        self.roster
            .set_vehicle_model(vehicle.0, model)
            .map_err(|e| vehicle_edit_error(e, vehicle))
    }

    /// Removes a server-owned vehicle and streams it out of everyone who had it, or `VehicleNotFound`.
    pub fn remove_vehicle(&mut self, id: VehicleId) -> Result<Vec<Send>, ApiError> {
        match self.roster.remove_vehicle(id.0) {
            Some(sends) => Ok(sends),
            None => Err(ApiError::VehicleNotFound(id)),
        }
    }

    /// Seats `player` in `seat` instantly (0 = driver, 1.. = passengers), taking it out of another vehicle first and
    /// streaming the vehicle to it if needed. Raises no `player_enter_vehicle`.
    pub fn put_player_in_vehicle(
        &mut self,
        player: PlayerId,
        vehicle: VehicleId,
        seat: u8,
    ) -> Result<Vec<Send>, ApiError> {
        if self.roster.vehicle(vehicle.0).is_none() {
            return Err(ApiError::VehicleNotFound(vehicle));
        }
        match self
            .roster
            .seat_player(player.0, vehicle.0, seat, crate::protocol::OCCUPANCY_WARP, false, true)
        {
            Ok(out) => Ok(out),
            Err(e) => Err(match e {
                OccupancyError::PlayerNotFound => ApiError::PlayerNotFound(player),
                OccupancyError::VehicleNotFound => ApiError::VehicleNotFound(vehicle),
                OccupancyError::PlayerNotAlive => ApiError::PlayerNotAlive(player),
                OccupancyError::PlayerHidden => ApiError::PlayerHidden(player),
                OccupancyError::InvalidSeat => ApiError::InvalidVehicleSeat(seat),
                OccupancyError::SeatTaken => ApiError::VehicleSeatTaken(seat),
                OccupancyError::VehicleWrecked => ApiError::VehicleWrecked(vehicle),
                OccupancyError::OtherScope => ApiError::VehicleInOtherWorld(vehicle),
                OccupancyError::DriverCuffed => ApiError::PlayerCuffed(player),
                // Unreachable here: the facade put neither requires streaming, refuses a seated player, checks the lock
                // or the rails nor jacks.
                OccupancyError::NotStreamed
                | OccupancyError::AlreadyInVehicle
                | OccupancyError::VehicleLocked
                | OccupancyError::TrainDerailed
                | OccupancyError::TooFar => ApiError::VehicleSeatTaken(seat),
            }),
        }
    }

    /// Respawns `vehicle`: everyone is taken out (no `player_exit_vehicle`) and it returns at its spawn point with full
    /// health as a new life (`epoch` + 1) with the default params (engine and lights off, doors shut, unlocked). Works on
    /// wrecks and intact vehicles.
    pub fn respawn_vehicle(&mut self, vehicle: VehicleId) -> Result<Vec<Send>, ApiError> {
        match self.roster.respawn_vehicle(vehicle.0) {
            Some(out) => Ok(out),
            None => Err(ApiError::VehicleNotFound(vehicle)),
        }
    }

    /// Makes the core respawn `vehicle` once it has stood idle for `seconds` (0 = never, at most
    /// `MAX_VEHICLE_RESPAWN_DELAY`): with no player or actor seated in it and nobody driving it remotely, towing or
    /// lifting it. The count starts when its last user leaves or it becomes a wreck, and stops when someone uses it; a
    /// vehicle nobody has used since its spawn and no wreck does not count. A count under way keeps its start under a new delay.
    pub fn set_vehicle_respawn_delay(&mut self, vehicle: VehicleId, seconds: u32) -> Result<(), ApiError> {
        check_respawn_delay(seconds)?;
        self.roster
            .set_vehicle_respawn_delay(vehicle.0, seconds)
            .ok_or(ApiError::VehicleNotFound(vehicle))
    }

    /// Makes `pos` and `heading` (degrees) where a respawn puts `vehicle`; the vehicle stays where it is.
    pub fn set_vehicle_respawn_point(
        &mut self,
        vehicle: VehicleId,
        pos: [f32; 3],
        heading: f32,
    ) -> Result<(), ApiError> {
        if !pos.iter().all(|v| v.is_finite()) || !pos_in_world(pos) {
            return Err(ApiError::InvalidPosition);
        }
        if !heading.is_finite() {
            return Err(ApiError::InvalidHeading);
        }
        self.roster
            .set_vehicle_respawn_point(vehicle.0, pos, heading)
            .ok_or(ApiError::VehicleNotFound(vehicle))
    }

    /// Hitches `trailer` to `tractor`: every copy of the trailer is put at the tractor's tow bar, and the tractor's
    /// controller drives it from then on. Only pairs the game hitches itself (`VehicleCannotTow` otherwise): the tow
    /// truck and the farm tractor take a car that is not a trailer, the semi trucks a trailer, and so on. Both must be
    /// intact, in one world and within 25 of each other, neither frozen (`VehicleFrozen`), the trailer without a driver,
    /// both free of other links, and a chain at most four links long. Raises no `trailer_attach`; the same hitch again is a no-op.
    pub fn attach_trailer(&mut self, trailer: VehicleId, tractor: VehicleId) -> Result<Vec<Send>, ApiError> {
        for id in [trailer, tractor] {
            let v = self.roster.vehicle(id.0).ok_or(ApiError::VehicleNotFound(id))?;
            if v.wrecked {
                return Err(ApiError::VehicleWrecked(id));
            }
        }
        match self.roster.check_mode_hitch(trailer.0, tractor.0) {
            Ok(true) => Ok(self.roster.hitch(trailer.0, tractor.0, true)),
            Ok(false) => Ok(Vec::new()),
            Err(e) => Err(tow_error(e, trailer, tractor)),
        }
    }

    /// Unhitches `trailer` from the vehicle towing it (`VehicleNotTowed` if none). Raises no `trailer_detach`.
    pub fn detach_trailer(&mut self, trailer: VehicleId) -> Result<Vec<Send>, ApiError> {
        if self.roster.vehicle(trailer.0).is_none() {
            return Err(ApiError::VehicleNotFound(trailer));
        }
        match self.roster.unhitch(trailer.0) {
            Some((_, out)) => Ok(out),
            None => Err(ApiError::VehicleNotTowed(trailer)),
        }
    }

    /// Moves `vehicle` to `pos` on every copy, its occupants with it, at its rotation and with its speeds stopped (a frozen
    /// one is held there); its controller's frames from before it took the move are dropped. A vehicle in a tow link or
    /// on a winch is let go first. Within the world (`InvalidVehiclePosition`); not a train (`VehicleIsTrain`) or a
    /// wreck.
    pub fn set_vehicle_position(&mut self, vehicle: VehicleId, pos: [f32; 3]) -> Result<Vec<Send>, ApiError> {
        if !pos.iter().all(|v| v.is_finite()) || !pos_in_world(pos) {
            return Err(ApiError::InvalidVehiclePosition);
        }
        self.set_vehicle_pose(
            vehicle,
            VehiclePose {
                pos: Some(pos),
                ..VehiclePose::default()
            },
        )
    }

    /// Turns `vehicle` on every copy to `pitch` (nose up), `roll` (right side down) and `heading` (the `teleport`
    /// heading), degrees, applied heading first, then pitch, then roll; it keeps its speeds. Level at the current heading
    /// rights a vehicle on its roof. Like `set_vehicle_position` for links, trains and wrecks.
    pub fn set_vehicle_rotation(
        &mut self,
        vehicle: VehicleId,
        pitch: f32,
        roll: f32,
        heading: f32,
    ) -> Result<Vec<Send>, ApiError> {
        if ![pitch, roll, heading].iter().all(|v| v.is_finite()) {
            return Err(ApiError::InvalidVehicleRotation);
        }
        self.set_vehicle_pose(
            vehicle,
            VehiclePose {
                rot: Some(rotation_of_euler(pitch, roll, heading)),
                ..VehiclePose::default()
            },
        )
    }

    /// Sets the velocity of `vehicle` (m/s, world axes) on every copy; physics carries on from it. Up to
    /// `MAX_VEHICLE_VELOCITY` (`InvalidVehicleVelocity`); not on a frozen vehicle (`VehicleFrozen`), a train or a wreck.
    pub fn set_vehicle_velocity(&mut self, vehicle: VehicleId, velocity: [f32; 3]) -> Result<Vec<Send>, ApiError> {
        let len = velocity.iter().map(|v| v * v).sum::<f32>().sqrt();
        if len.is_nan() || len > MAX_VEHICLE_VELOCITY {
            return Err(ApiError::InvalidVehicleVelocity(len));
        }
        self.set_vehicle_pose(
            vehicle,
            VehiclePose {
                move_speed: Some(velocity.map(|v| v / STEPS_PER_SECOND)),
                ..VehiclePose::default()
            },
        )
    }

    /// Sets the turn velocity of `vehicle` (rad/s about the world axes) on every copy, like `set_vehicle_velocity`. Up to
    /// `MAX_VEHICLE_TURN_VELOCITY` (`InvalidVehicleTurnVelocity`).
    pub fn set_vehicle_turn_velocity(&mut self, vehicle: VehicleId, velocity: [f32; 3]) -> Result<Vec<Send>, ApiError> {
        let len = velocity.iter().map(|v| v * v).sum::<f32>().sqrt();
        if len.is_nan() || len > MAX_VEHICLE_TURN_VELOCITY {
            return Err(ApiError::InvalidVehicleTurnVelocity(len));
        }
        self.set_vehicle_pose(
            vehicle,
            VehiclePose {
                turn_speed: Some(velocity.map(|v| v / STEPS_PER_SECOND)),
                ..VehiclePose::default()
            },
        )
    }

    fn set_vehicle_pose(&mut self, vehicle: VehicleId, pose: VehiclePose) -> Result<Vec<Send>, ApiError> {
        self.edit_vehicle(vehicle, VehicleEdit::Pose(pose))
    }

    fn edit_vehicle(&mut self, vehicle: VehicleId, edit: VehicleEdit) -> Result<Vec<Send>, ApiError> {
        self.roster
            .edit_vehicle(vehicle.0, edit)
            .map_err(|e| vehicle_edit_error(e, vehicle))
    }

    /// Holds `vehicle` still on every copy where the server has it (`frozen`), or lets it go: its driver can neither
    /// drive it nor push it, nor can anything else; `set_vehicle_position` and `set_vehicle_rotation` still move it. A
    /// freeze lets go of its tow links and winch first, and no hitch or winch takes it while frozen; a respawn keeps
    /// it. Not a train (`VehicleIsTrain`) or a wreck.
    pub fn set_vehicle_frozen(&mut self, vehicle: VehicleId, frozen: bool) -> Result<Vec<Send>, ApiError> {
        self.edit_vehicle(vehicle, VehicleEdit::Frozen(frozen))
    }

    /// Paints `vehicle` with `colors` (primary, secondary; 0..=`VEHICLE_MAX_COLOR`) on every copy; a paintjob stays over
    /// them. A respawn keeps them; not on a wreck.
    pub fn set_vehicle_colors(&mut self, vehicle: VehicleId, colors: [u8; 2]) -> Result<Vec<Send>, ApiError> {
        if let Some(&c) = colors.iter().find(|&&c| c > VEHICLE_MAX_COLOR) {
            return Err(ApiError::InvalidVehicleColor(c));
        }
        self.edit_vehicle(vehicle, VehicleEdit::Colors(colors))
    }

    /// Shows extras `variant` on every copy of `vehicle`: extras its model has, two different ones. Each client replaces
    /// its copy in place, with its occupants, as for a model change. A respawn keeps them; not on a wreck. Trains have
    /// no extras.
    pub fn set_vehicle_variant(&mut self, vehicle: VehicleId, variant: VehicleVariant) -> Result<Vec<Send>, ApiError> {
        let model = self.vehicle(vehicle).ok_or(ApiError::VehicleNotFound(vehicle))?.model;
        self.check_variant(model, variant)?;
        self.edit_vehicle(vehicle, VehicleEdit::Variant(variant))
    }

    /// Every vehicle, by id.
    pub fn vehicles(&self) -> Vec<VehicleId> {
        self.roster.vehicle_ids().into_iter().map(VehicleId).collect()
    }

    /// Sets the health of `vehicle` on every copy of it. Below 250 it
    /// burns and blows up as usual; a wreck only respawns (`VehicleWrecked`).
    pub fn set_vehicle_health(&mut self, vehicle: VehicleId, health: f32) -> Result<Vec<Send>, ApiError> {
        if !vehicle_health_ok(health) {
            return Err(ApiError::InvalidVehicleHealth(health));
        }
        self.edit_vehicle(vehicle, VehicleEdit::Health(health))
    }

    /// Sets the visible damage of `vehicle` on every copy of
    /// it; parts that come off now fly off. Raises no `vehicle_damage`. A wreck only respawns (`VehicleWrecked`).
    pub fn set_vehicle_damage(&mut self, vehicle: VehicleId, damage: VehicleDamage) -> Result<Vec<Send>, ApiError> {
        if !damage.is_valid() {
            return Err(ApiError::InvalidVehicleDamage);
        }
        self.edit_vehicle(vehicle, VehicleEdit::Damage(damage.to_wire()))
    }

    /// Gives `vehicle` a siren its driver switches with the horn (`has`), or takes it away, which switches it off. A
    /// model's own siren is the default; a respawn keeps what was set. Only cars, bikes and the Vortex take one
    /// (`VehicleSirenUnsupported`); a wreck only respawns (`VehicleWrecked`).
    pub fn set_vehicle_has_siren(&mut self, vehicle: VehicleId, has: bool) -> Result<Vec<Send>, ApiError> {
        self.edit_vehicle(vehicle, VehicleEdit::HasSiren(has))
    }

    /// Makes `vehicle` damage-proof (`proof`) or not (ADR 0134). Every copy holds a damage-proof vehicle whole: no health,
    /// visible damage or tyres lost, no fire and no explosion; it may still drown. Turning it on also puts every copy at
    /// the server's health and damage; one already burning burns on without blowing up until its health is raised. A
    /// respawn and a model change keep it; a wreck only respawns (`VehicleWrecked`).
    pub fn set_vehicle_damage_proof(&mut self, vehicle: VehicleId, proof: bool) -> Result<Vec<Send>, ApiError> {
        self.edit_vehicle(vehicle, VehicleEdit::DamageProof(proof))
    }

    /// Gives `vehicle` a gravity of its own (ADR 0143): the vector it falls by, in the units of `set_world_gravity` and
    /// pointing where it pulls (`[0.0, 0.0, -DEFAULT_GRAVITY]` is the game's own), no longer than `MAX_GRAVITY`; None
    /// makes it follow the gravity of its world again. Every copy falls by it whoever controls the vehicle. A respawn and
    /// a model change keep it; not on a train (`VehicleIsTrain`), and a wreck only respawns (`VehicleWrecked`).
    pub fn set_vehicle_gravity(
        &mut self,
        vehicle: VehicleId,
        gravity: Option<[f32; 3]>,
    ) -> Result<Vec<Send>, ApiError> {
        if gravity.is_some_and(|g| !gravity_vector_ok(g)) {
            return Err(ApiError::InvalidPhysics("gravity (finite, no longer than 0.1)"));
        }
        self.edit_vehicle(vehicle, VehicleEdit::Gravity(gravity))
    }

    /// Puts the landing gear of `vehicle` down or up on every copy, its pilot's too: each copy moves it from where it
    /// stands, as the gear key does, and the pilot may move it again. Only a plane whose gear retracts
    /// (`VehicleNoLandingGear`); a respawn puts it down, a wreck only respawns (`VehicleWrecked`).
    pub fn set_vehicle_landing_gear_down(&mut self, vehicle: VehicleId, down: bool) -> Result<Vec<Send>, ApiError> {
        self.edit_vehicle(vehicle, VehicleEdit::LandingGear(down))
    }

    /// Turns the turret of `vehicle` to `yaw` (degrees from straight ahead, counterclockwise seen from above; any finite
    /// value, wrapped) and `pitch` (degrees, up is positive, -90 ..= 90) on every copy. Only a model with a turret
    /// (`VehicleNoTurret`) with no player (whose aim turns it) or actor in the driver's seat (`VehicleDriven`); a respawn
    /// turns it straight ahead, a wreck only respawns (`VehicleWrecked`).
    pub fn set_vehicle_turret(&mut self, vehicle: VehicleId, yaw: f32, pitch: f32) -> Result<Vec<Send>, ApiError> {
        if !yaw.is_finite() || !pitch.is_finite() || pitch.abs() > 90.0 {
            return Err(ApiError::InvalidVehicleTurret(yaw, pitch));
        }
        let yaw = (yaw.to_radians() + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU) - std::f32::consts::PI;
        let pitch = pitch
            .to_radians()
            .clamp(-VEHICLE_MAX_TURRET_PITCH, VEHICLE_MAX_TURRET_PITCH);
        self.edit_vehicle(vehicle, VehicleEdit::Turret([yaw, pitch]))
    }

    /// Moves the moving part of `vehicle` (the Hydra's nozzles, the tow truck's and farm tractor's boom, the Dumper's
    /// bed, Packer's ramp, Dozer's blade, Forklift's fork, Andromada's cargo door) to `position`, 0 at rest ..= 1 fully
    /// moved, on every copy at once, with its collision. Only a model with a moving part (`VehicleNoMovingPart`) with no
    /// player (whose input moves it) or actor in the driver's seat (`VehicleDriven`); a respawn puts it at rest, a wreck
    /// only respawns (`VehicleWrecked`).
    pub fn set_vehicle_moving_part(&mut self, vehicle: VehicleId, position: f32) -> Result<Vec<Send>, ApiError> {
        if !(0.0..=1.0).contains(&position) {
            return Err(ApiError::InvalidVehicleMovingPart(position));
        }
        self.edit_vehicle(vehicle, VehicleEdit::MovingPart(position))
    }

    /// Puts part `component` on `vehicle` in place of the part of its kind; every copy streams it in and puts it on.
    /// Only a part its model takes by the game's own data (`VehicleComponentUnfit`); a respawn keeps the tuning, a
    /// wreck only respawns (`VehicleWrecked`).
    pub fn add_vehicle_component(&mut self, vehicle: VehicleId, component: u16) -> Result<Vec<Send>, ApiError> {
        self.edit_vehicle(vehicle, VehicleEdit::Tuning(TuningEdit::AddComponent(component)))
    }

    /// Takes part `component` off `vehicle` (`VehicleNoComponent` if it does not carry it).
    pub fn remove_vehicle_component(&mut self, vehicle: VehicleId, component: u16) -> Result<Vec<Send>, ApiError> {
        self.edit_vehicle(vehicle, VehicleEdit::Tuning(TuningEdit::RemoveComponent(component)))
    }

    /// Paints `vehicle` with paintjob `paintjob` of its model (below `vehicle_paintjobs`), or back to its plain colors
    /// (None).
    pub fn set_vehicle_paintjob(&mut self, vehicle: VehicleId, paintjob: Option<u8>) -> Result<Vec<Send>, ApiError> {
        self.edit_vehicle(vehicle, VehicleEdit::Tuning(TuningEdit::Paintjob(paintjob)))
    }

    /// Puts `plate` (1..=`VEHICLE_PLATE_LEN` characters of A-Z, 0-9 and space, padded with spaces) on the number plate
    /// of `vehicle`; None gives each copy a random plate of the game's own again.
    pub fn set_vehicle_plate(&mut self, vehicle: VehicleId, plate: Option<&str>) -> Result<Vec<Send>, ApiError> {
        let plate = match plate {
            None => None,
            Some(text) => {
                if text.is_empty() || text.len() > VEHICLE_PLATE_LEN {
                    return Err(ApiError::InvalidVehiclePlate);
                }
                let mut p = [b' '; VEHICLE_PLATE_LEN];
                p[..text.len()].copy_from_slice(text.as_bytes());
                if !plate_is_valid(&p) {
                    return Err(ApiError::InvalidVehiclePlate);
                }
                Some(p)
            }
        };
        self.edit_vehicle(vehicle, VehicleEdit::Tuning(TuningEdit::Plate(plate)))
    }

    /// Sets the dirt of `vehicle` (0 clean ..= `MAX_VEHICLE_DIRT`); every copy holds it whatever it drives through. A
    /// respawn and a model change keep it; not on a wreck.
    pub fn set_vehicle_dirt(&mut self, vehicle: VehicleId, dirt: u8) -> Result<Vec<Send>, ApiError> {
        if dirt > MAX_VEHICLE_DIRT {
            return Err(ApiError::InvalidVehicleDirt(dirt));
        }
        self.edit_vehicle(vehicle, VehicleEdit::Dirt(dirt))
    }

    /// Sets the nitro charges left on `vehicle` (0..=`MAX_VEHICLE_NITRO`; `VehicleNoNitro` without a nitro part). Its
    /// driver lights one at a time; the part goes with the last one burnt out. Held nitro spends none.
    pub fn set_vehicle_nitro_charges(&mut self, vehicle: VehicleId, charges: u8) -> Result<Vec<Send>, ApiError> {
        if charges > MAX_VEHICLE_NITRO {
            return Err(ApiError::InvalidVehicleNitro(charges));
        }
        self.edit_vehicle(vehicle, VehicleEdit::Tuning(TuningEdit::NitroCharges(charges)))
    }

    /// Sets handling property `property` (an index into `vehicle_handling_properties`) of `vehicle` to `value`
    /// (HANDLING.CFG units, within the property's range; ABS, the steering flags 0 / 1, gears 1..=5, drive type 0..=2) on
    /// every copy, or back to its model's own (None). With a suspension limit set, the upper limit stays at least
    /// `HANDLING_MIN_SPRING` above the lower one and the suspension force at least `HANDLING_MIN_SUSPENSION_FORCE`,
    /// counting the model's own for a property not set (`InvalidHandlingSuspension`). A respawn keeps it; not on a
    /// wreck.
    pub fn set_vehicle_handling(
        &mut self,
        vehicle: VehicleId,
        property: usize,
        value: Option<f32>,
    ) -> Result<Vec<Send>, ApiError> {
        let name = *vehicle_handling::PROPERTIES
            .get(property)
            .ok_or(ApiError::UnknownHandlingProperty(property))?;
        if let Some(v) = value.filter(|&v| !handling_value_ok(property, v)) {
            return Err(ApiError::InvalidHandlingValue(name, v));
        }
        self.edit_vehicle(vehicle, VehicleEdit::Handling(property, value))
    }

    /// Sets every handling property of `vehicle` at once (`set_vehicle_handling` for each): those `profile` leaves None
    /// go back to its model's. The whole profile is checked first; a refused one changes nothing.
    pub fn set_vehicle_handling_profile(
        &mut self,
        vehicle: VehicleId,
        profile: HandlingProfile,
    ) -> Result<Vec<Send>, ApiError> {
        if let Some(e) = handling_profile_error(&profile) {
            return Err(e);
        }
        self.edit_vehicle(vehicle, VehicleEdit::HandlingProfile(profile))
    }

    /// Gives game vehicle model `model` (`MIN_VEHICLE_MODEL..=MAX_VEHICLE_MODEL`) the handling `profile` in the name of
    /// `owner`, in place of the profile `owner` set for it before. The latest profile set for a model applies to every
    /// vehicle of the model, the existing ones and those created later; the properties set on a vehicle itself take
    /// precedence. The whole profile is checked first, a refused one changes nothing: each value in its range, the
    /// suspension rule of `set_vehicle_handling` on the model (`InvalidModelHandlingSuspension`) and on every vehicle of
    /// the model with its own properties (`InvalidHandlingSuspension`). At most 1024 profiles exist.
    pub fn set_model_handling(
        &mut self,
        model: u16,
        profile: HandlingProfile,
        owner: HandlingOwner,
    ) -> Result<Vec<Send>, ApiError> {
        if vehicle_handling::defaults(model).is_none() {
            return Err(ApiError::InvalidVehicleModel(model));
        }
        if let Some(e) = handling_profile_error(&profile) {
            return Err(e);
        }
        self.roster
            .set_model_handling(model, owner.0, profile)
            .map_err(|e| match e {
                ModelHandlingError::Suspension => ApiError::InvalidModelHandlingSuspension(model),
                ModelHandlingError::VehicleSuspension(v) => ApiError::InvalidHandlingSuspension(VehicleId(v)),
                ModelHandlingError::TooMany => ApiError::TooManyModelHandlings,
            })
    }

    /// Takes away the profile `owner` set for `model`, if any: the profile set before it applies again, or the game's
    /// handling.
    pub fn reset_model_handling(&mut self, model: u16, owner: HandlingOwner) -> Vec<Send> {
        self.roster.reset_model_handling(model, owner.0)
    }

    /// Takes away every profile `owner` set: `owner` stopped.
    pub fn reset_model_handlings_of(&mut self, owner: HandlingOwner) -> Vec<Send> {
        self.roster.reset_model_handlings_of(owner.0)
    }

    /// The handling of `model` by property (`vehicle_handling_properties`): its latest profile over the game's values;
    /// None for a model that is not a vehicle.
    pub fn model_handling(&self, model: u16) -> Option<[f32; HANDLING_PROPERTIES]> {
        let mut values = vehicle_handling::defaults(model)?;
        for (value, set) in values.iter_mut().zip(self.roster.model_handling(model)) {
            if let Some(set) = set {
                *value = set;
            }
        }
        Some(values)
    }

    /// Sets how the nitro of `vehicle` burns, on every copy: charge by charge (the default) or while its driver holds
    /// the Nitro key. The mode stays without the part, for a part fitted later; a respawn and a model change keep it.
    pub fn set_vehicle_nitro_mode(&mut self, vehicle: VehicleId, mode: NitroMode) -> Result<Vec<Send>, ApiError> {
        self.edit_vehicle(vehicle, VehicleEdit::Tuning(TuningEdit::NitroMode(mode)))
    }

    /// Switches the taxi light of a taxi (420, 438; `VehicleNotTaxi` otherwise).
    pub fn set_vehicle_taxi_light(&mut self, vehicle: VehicleId, on: bool) -> Result<Vec<Send>, ApiError> {
        self.edit_vehicle(vehicle, VehicleEdit::Tuning(TuningEdit::TaxiLight(on)))
    }

    /// Sets the params of `vehicle` for `player` alone: its own lock (`None` follows the vehicle's) and the objective
    /// marker over the vehicle. A respawn of the vehicle clears them, as does the player's leave.
    pub fn set_player_vehicle_params(
        &mut self,
        vehicle: VehicleId,
        player: PlayerId,
        params: PlayerVehicleParams,
    ) -> Result<Vec<Send>, ApiError> {
        self.roster
            .set_player_vehicle_params(vehicle.0, player.0, params)
            .map_err(|e| match e {
                PlayerVehicleParamsError::VehicleNotFound => ApiError::VehicleNotFound(vehicle),
                PlayerVehicleParamsError::PlayerNotFound => ApiError::PlayerNotFound(player),
            })
    }

    /// The params of `vehicle` for `player` alone (default when none are set).
    pub fn player_vehicle_params(&self, vehicle: VehicleId, player: PlayerId) -> PlayerVehicleParams {
        self.roster.player_vehicle_params(vehicle.0, player.0)
    }

    /// Whether `vehicle` is locked to `player`: its own lock if set, else the vehicle's.
    pub fn vehicle_locked_for(&self, vehicle: VehicleId, player: PlayerId) -> Result<bool, ApiError> {
        let v = self
            .roster
            .vehicle(vehicle.0)
            .ok_or(ApiError::VehicleNotFound(vehicle))?;
        if self.roster.addr_of(player.0).is_none() {
            return Err(ApiError::PlayerNotFound(player));
        }
        Ok(self.roster.locked_for(&v, player.0))
    }

    /// Whether `player` sees the objective marker over `vehicle`.
    pub fn vehicle_objective(&self, vehicle: VehicleId, player: PlayerId) -> Result<bool, ApiError> {
        self.roster
            .vehicle(vehicle.0)
            .ok_or(ApiError::VehicleNotFound(vehicle))?;
        if self.roster.addr_of(player.0).is_none() {
            return Err(ApiError::PlayerNotFound(player));
        }
        Ok(self.roster.player_vehicle_params(vehicle.0, player.0).objective)
    }

    /// Switches one vehicle param: engine, lights, door lock, one door open/closed, the alarm, or the siren of
    /// a vehicle that has one (`VehicleNoSiren`). A locked vehicle refuses players getting in on their own (a server put
    /// still works). A wreck only respawns (`VehicleWrecked`).
    pub fn set_vehicle_param(
        &mut self,
        vehicle: VehicleId,
        param: VehicleParam,
        on: bool,
    ) -> Result<Vec<Send>, ApiError> {
        self.edit_vehicle(vehicle, VehicleEdit::Param(param, on))
    }

    /// Gives helicopter `vehicle` a winch (`Some`), swaps it or takes it off (`None`); a vehicle it carried falls. The
    /// pilot lowers and raises the rope; the magnet picks up what it touches, the pilot lets go. Only a helicopter
    /// (`VehicleNotHelicopter`); a wreck only respawns (`VehicleWrecked`), and a respawn takes the winch off.
    pub fn set_vehicle_winch(&mut self, vehicle: VehicleId, winch: Option<Winch>) -> Result<Vec<Send>, ApiError> {
        self.edit_vehicle(vehicle, VehicleEdit::Winch(winch))
    }

    /// Repairs `vehicle`: full health and no damage, on every copy.
    pub fn repair_vehicle(&mut self, vehicle: VehicleId) -> Result<Vec<Send>, ApiError> {
        let mut sends = self.set_vehicle_health(vehicle, VEHICLE_FULL_HEALTH)?;
        sends.extend(self.set_vehicle_damage(vehicle, VehicleDamage::default())?);
        Ok(sends)
    }

    /// Takes `player` out of whatever vehicle it sits in.
    /// Raises no `player_exit_vehicle`. `PlayerNotInVehicle` when it sits nowhere.
    pub fn remove_player_from_vehicle(&mut self, player: PlayerId) -> Result<Vec<Send>, ApiError> {
        match self.roster.vacate_player(player.0) {
            Some((_, _, out)) => Ok(out),
            None if self.roster.player_summaries().iter().any(|p| p.id == player.0) => {
                Err(ApiError::PlayerNotInVehicle(player))
            }
            None => Err(ApiError::PlayerNotFound(player)),
        }
    }

    /// The vehicle and seat `player` occupies, None when it sits nowhere.
    pub fn player_vehicle(&self, player: PlayerId) -> Option<(VehicleId, u8)> {
        self.roster
            .vehicle_seat_of(player.0)
            .map(|(v, seat)| (VehicleId(v), seat))
    }

    /// Who sits in `seat` of `vehicle`, None for an empty seat or unknown vehicle.
    pub fn vehicle_occupant(&self, vehicle: VehicleId, seat: u8) -> Option<PlayerId> {
        self.roster.vehicle_occupant(vehicle.0, seat).map(PlayerId)
    }

    /// Allows taking a vehicle from its driver (on by default). Server-wide: outlives the resource that set it; off,
    /// jacks are denied without `vehicle_jack`.
    pub fn set_vehicle_jacking(&mut self, on: bool) {
        self.roster.set_vehicle_jacking(on);
    }

    pub fn vehicle_jacking(&self) -> bool {
        self.roster.vehicle_jacking()
    }

    /// Server state of a vehicle, None if no such id.
    pub fn vehicle(&self, id: VehicleId) -> Option<VehicleView> {
        self.roster.vehicle(id.0).map(|v| VehicleView {
            model: v.look,
            pos: v.pos,
            heading: v.heading,
            rotation: euler_of_rotation(&v.rot),
            velocity: v.move_speed.map(|x| x * STEPS_PER_SECOND),
            turn_velocity: v.turn_speed.map(|x| x * STEPS_PER_SECOND),
            frozen: v.frozen,
            last_driver: v.last_driver.map(PlayerId),
            occupant_count: v.occupants.iter().flatten().count(),
            colors: v.colors,
            variant: v.variant,
            dirt: v.dirt,
            gravity: v.gravity,
            scope: v.scope,
            health: v.health,
            wrecked: v.wrecked,
            damage: VehicleDamage::from_wire(&v.damage),
            engine: v.engine,
            lights: v.lights,
            locked: v.locked,
            doors_open: std::array::from_fn(|i| v.doors_open & (1 << i) != 0),
            alarm: v.alarm,
            has_siren: v.has_siren,
            siren: v.siren,
            damage_proof: v.damage_proof,
            landing_gear_down: vehicle_models::has_landing_gear(v.model).then_some(v.gear & VEHICLE_GEAR_UP == 0),
            turret: vehicle_models::has_turret(v.model).then(|| v.turret.map(f32::to_degrees)),
            moving_part: match vehicle_max_part(v.model) {
                0 => None,
                max => Some(f32::from(v.part) / f32::from(max)),
            },
            tractor: v.towed_by.map(VehicleId),
            remote: v.remote.map(PlayerId),
            rc_detonation: v.rc_detonation,
            winch: v.winch,
            lifter: v.lifted_by.map(VehicleId),
            components: v.tuning.components,
            paintjob: v.tuning.paintjob,
            plate: v.tuning.plate,
            taxi_light: v.tuning.taxi_light,
            nitro: v.tuning.nitro,
            nitro_mode: v.tuning.nitro_mode,
            nitro_burning: crate::roster::nitro_burning(&v, self.roster.driver_inactive(v.id), self.now()),
            handling: {
                let mut h = vehicle_handling::defaults(v.model).unwrap_or([0.0; HANDLING_PROPERTIES]);
                for (value, set) in h.iter_mut().zip(v.handling.effective()) {
                    if let Some(set) = set {
                        *value = set;
                    }
                }
                h
            },
            wheels_on_ground: self.roster.wheels_on_ground(id.0).map(|bits| WheelsOnGround {
                on_ground: std::array::from_fn(|i| bits & (1 << i) != 0),
                count: vehicle_models::wheel_count(v.model),
            }),
            respawn_pos: v.spawn_pos,
            respawn_heading: v.spawn_heading,
            respawn_delay: v.respawn_delay,
            respawn_in: v.idle_respawn_at().map(|at| at.saturating_duration_since(self.now())),
            train: v.train.map(|t| TrainView {
                clockwise: t.clockwise,
                derailed: t.derailed,
                derailable: t.derailable,
                position: t.rail.map(|r| r.distance),
                track: t.rail.map(|r| r.track),
                // `0.0 - v`, not `-v`: a train at rest reads 0, not -0.
                speed_kmh: if t.clockwise {
                    t.speed * TRAIN_KMH_PER_UNIT
                } else {
                    0.0 - t.speed * TRAIN_KMH_PER_UNIT
                },
            }),
        })
    }

    /// Sets the speed of `train` in km/h where it faces (negative = backing) on every copy; its driver or syncer carries
    /// on from it (one without a driver brakes to a stop as the game's empty train does). Too fast a train derails on a
    /// curve on its driver's copy.
    pub fn set_train_speed(&mut self, train: VehicleId, kmh: f32) -> Result<Vec<Send>, ApiError> {
        if !kmh.is_finite() || kmh.abs() > TRAIN_MAX_SPEED_KMH {
            return Err(ApiError::InvalidTrainSpeed(kmh));
        }
        let v = self.roster.vehicle(train.0).ok_or(ApiError::VehicleNotFound(train))?;
        let t = v.train.ok_or(ApiError::VehicleNotTrain(train))?;
        let along_track = kmh / TRAIN_KMH_PER_UNIT * if t.clockwise { 1.0 } else { -1.0 };
        self.edit_vehicle(train, VehicleEdit::Train(TrainEdit::Speed(along_track)))
    }

    /// Turns `train` to face along its track (`clockwise`) or against it, every carriage alike; the carriages stay
    /// where they are on the track.
    pub fn set_train_direction(&mut self, train: VehicleId, clockwise: bool) -> Result<Vec<Send>, ApiError> {
        self.edit_vehicle(train, VehicleEdit::Train(TrainEdit::Direction(clockwise)))
    }

    /// Derails `train`, or puts it back on the nearest point of its track at rest.
    pub fn set_train_derailed(&mut self, train: VehicleId, derailed: bool) -> Result<Vec<Send>, ApiError> {
        self.edit_vehicle(train, VehicleEdit::Train(TrainEdit::Derailed(derailed)))
    }

    /// Lets the game derail `train` when its driver takes a curve too fast (`derailable`, the default), or keeps it on
    /// its rails at any speed; `set_train_derailed` derails it either way. A respawn keeps it.
    pub fn set_train_derailable(&mut self, train: VehicleId, derailable: bool) -> Result<Vec<Send>, ApiError> {
        self.edit_vehicle(train, VehicleEdit::Train(TrainEdit::Derailable(derailable)))
    }

    /// Puts `train` at rest `meters` from the start of `track` (0..`TRAIN_TRACKS`), or of the track it is on, on every
    /// copy; a distance past the track's end wraps around it. Its controller's frames from before are dropped, as after
    /// `set_vehicle_position`. Refused off its rails (`TrainDerailed`), and without a track before any copy reported
    /// the one it is on (`TrainTrackUnknown`).
    pub fn set_train_position(
        &mut self,
        train: VehicleId,
        meters: f32,
        track: Option<u8>,
    ) -> Result<Vec<Send>, ApiError> {
        if !meters.is_finite() || !(0.0..=VEHICLE_MAX_RAIL).contains(&meters) {
            return Err(ApiError::InvalidTrainPosition(meters));
        }
        if let Some(track) = track.filter(|&t| t >= TRAIN_TRACKS) {
            return Err(ApiError::InvalidTrainTrack(track));
        }
        self.edit_vehicle(train, VehicleEdit::TrainRail(meters, track))
    }

    /// Hands RC `vehicle` to `player`, who drives it remotely while its body stands where it is (its earlier RC, if any,
    /// is let go). The player is alive, on foot, in the RC's world and within the RC range of it; nobody else drives
    /// the RC.
    pub fn set_remote_vehicle(&mut self, player: PlayerId, vehicle: VehicleId) -> Result<Vec<Send>, ApiError> {
        self.roster.give_remote(player.0, vehicle.0).map_err(|e| match e {
            RemoteError::PlayerNotFound => ApiError::PlayerNotFound(player),
            RemoteError::VehicleNotFound => ApiError::VehicleNotFound(vehicle),
            RemoteError::NotRc => ApiError::VehicleNotRc(vehicle),
            RemoteError::PlayerNotAlive => ApiError::PlayerNotAlive(player),
            RemoteError::VehicleWrecked => ApiError::VehicleWrecked(vehicle),
            RemoteError::OtherScope => ApiError::VehicleInOtherWorld(vehicle),
            RemoteError::TooFar | RemoteError::NotStreamed => ApiError::VehicleTooFar(vehicle),
            RemoteError::InVehicle => ApiError::PlayerInVehicle(player),
            RemoteError::Cuffed => ApiError::PlayerCuffed(player),
            // Locked and Driving are unreachable here: a gamemode hands over a locked RC too, and to a player
            // driving another.
            RemoteError::Taken | RemoteError::Locked | RemoteError::Driving => ApiError::VehicleRemoteTaken(vehicle),
            RemoteError::QueueFull => ApiError::ReliableQueueFull,
        })
    }

    /// Takes back the RC `player` drives (no-op without one).
    pub fn remove_remote_vehicle(&mut self, player: PlayerId) -> Result<Vec<Send>, ApiError> {
        if self.roster.addr_of(player.0).is_none() {
            return Err(ApiError::PlayerNotFound(player));
        }
        Ok(self
            .roster
            .release_remote(player.0)
            .map(|(_, sends)| sends)
            .unwrap_or_default())
    }

    /// The RC `player` drives remotely, if any.
    pub fn remote_vehicle(&self, player: PlayerId) -> Option<VehicleId> {
        self.roster.remote_vehicle_of(player.0).map(VehicleId)
    }

    /// Whether the fire key and a crash blow RC `vehicle` up (default on, as in the game). Off, the RC Tiger fires its
    /// minigun on the fire key instead.
    pub fn set_vehicle_rc_detonation(&mut self, vehicle: VehicleId, on: bool) -> Result<Vec<Send>, ApiError> {
        let v = self
            .roster
            .vehicle(vehicle.0)
            .ok_or(ApiError::VehicleNotFound(vehicle))?;
        if !vehicle_models::is_rc(v.model) {
            return Err(ApiError::VehicleNotRc(vehicle));
        }
        self.roster
            .set_rc_detonation(vehicle.0, on)
            .ok_or(ApiError::VehicleNotFound(vehicle))
    }

    /// How far (meters) an RC may get from its driver's body before the server takes it back.
    pub fn rc_range(&self) -> f32 {
        self.roster.rc_range()
    }

    /// Sets the RC range for every RC (0..=RC_MAX_RANGE); one already farther is taken back by its next frame.
    pub fn set_rc_range(&mut self, meters: f32) -> Result<(), ApiError> {
        if !meters.is_finite() || !(0.0..=RC_MAX_RANGE).contains(&meters) {
            return Err(ApiError::InvalidRcRange(meters));
        }
        self.roster.set_rc_range(meters);
        Ok(())
    }

    /// The vehicle the winch of `heli` carries, None if it carries nothing (or does not exist).
    pub fn vehicle_cargo(&self, heli: VehicleId) -> Option<VehicleId> {
        self.roster.cargo_of(heli.0).map(VehicleId)
    }

    /// The vehicle `tractor` tows, None if it tows nothing (or does not exist).
    pub fn vehicle_trailer(&self, tractor: VehicleId) -> Option<VehicleId> {
        self.roster.trailer_of(tractor.0).map(VehicleId)
    }
}
