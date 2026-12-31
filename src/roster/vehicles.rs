//! Server-owned vehicles: frames, damage, occupancy, parameters and tuning.

use super::derailment::{Coast, CoastWorld, RailRun};
use super::*;

// A native entry starts a few meters from a door; the rest covers movement since the last states reached the server.
const VEHICLE_ENTER_DISTANCE: f32 = 15.0;
/// How much farther a train's carriage seat may be from its position (its engine's): one carriage of length, per
/// carriage up to the seat's.
const TRAIN_CARRIAGE_REACH: f32 = 25.0;

// Nothing carries a body faster than the fastest vehicle goes: a train at its top speed.
const CARRIER_MAX_SPEED: f32 = TRAIN_MAX_SPEED * STEPS_PER_SECOND;

/// A carrier the server took: where it puts the body and how fast it goes, m/s (ADR 0128).
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Carried {
    pub carrier: Carrier,
    pub pos: [f32; 3],
    pub speed: f32,
}

// The offset of a body along a carriage that faces `forward`: right, forward and up of the carriage, as the game's
// matrix of a car on its rails has them.
fn along_car(forward: [f32; 3], offset: [f32; 3]) -> [f32; 3] {
    let flat = forward[0].hypot(forward[1]);
    if flat <= 0.0 {
        return offset;
    }
    let right = [forward[1] / flat, -forward[0] / flat, 0.0];
    let up = [
        right[1] * forward[2] - right[2] * forward[1],
        right[2] * forward[0] - right[0] * forward[2],
        right[0] * forward[1] - right[1] * forward[0],
    ];
    [0, 1, 2].map(|k| right[k] * offset[0] + forward[k] * offset[1] + up[k] * offset[2])
}

fn add(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

/// Below this |dot| of its rotation with the level one at its heading (about half a degree apart) a vehicle is tilted.
const VEHICLE_LEVEL_DOT: f32 = 0.99999;
// The game keeps a winch's rope length within 0.01 ..= 0.84 (the share of the rope wound in).
const VEHICLE_MAX_ROPE: f32 = 0.84;
// How long one nitro charge may burn (the game burns it for 20 s) and how soon after one burnt out the next may be lit
// (the game lights only a full tank, which refills in 20 s at the fastest).
const NITRO_BURN_MAX: Duration = Duration::from_secs(25);
const NITRO_REFILL_MIN: Duration = Duration::from_secs(18);

// A vehicle: its top speed from the handling table, past it by what a hill and nitro add; aircraft have their own. A
// ground vehicle climbs at most this share of its speed, a ramp's jump fits the burst.
const VEHICLE_TOP_SPEED_MARGIN: f32 = 1.3;
const KMH_PER_MS: f32 = 3.6;
const AIRCRAFT_TOP_SPEED: f32 = 120.0;
const VEHICLE_FALLBACK_TOP_SPEED: f32 = 240.0;
const VEHICLE_RISE_SHARE: f32 = 0.7;
const VEHICLE_BURST: f32 = 40.0;
const VEHICLE_SPEED_OVERRUN: f32 = 30.0;
const VEHICLE_TELEPORT_OVERRUN: f32 = 80.0;
const CARRIER_DECK_REACH: f32 = 40.0;
const MAX_VELOCITY_PROPERTY: usize = 17;
// How long a top speed that a handling change lowered keeps the one before bounding the vehicle: it does not shed its
// speed at once.
const TOP_SPEED_SLOWDOWN: Duration = Duration::from_secs(30);

// A vehicle that has not moved faster than this within the window rams nobody; a rotor does at any speed.
const RAM_MIN_SPEED: f32 = 1.0;
const RAM_WINDOW: Duration = Duration::from_secs(1);
// A cargo or a trailer stays this close to what carries it, whatever its syncer's copy shows; the server's positions of
// both are moments apart.
const TOWED_REACH: f32 = 45.0;
const LIFTED_REACH: f32 = 60.0;

// How long a climb that a light world gravity built lasts under the game's: the game's gravity stops the fastest climb
// a frame may carry (`VEHICLE_MAX_MOVE_SPEED` per step) in this many steps.
const LIGHT_GRAVITY_CLIMB: Duration = Duration::from_millis((VEHICLE_MAX_MOVE_SPEED / DEFAULT_GRAVITY * 20.0) as u64);
// A vehicle a gravity pulls up or sideways may go that way this long at the speed its frames may carry between two frames
// that are not yet a stall.
const PULLED_UP_BURST_SECS: f32 = 0.5;

// The game holds a flying car to 75 m/s whatever its handling; what one physics step adds on top fits the margin.
const FLYING_CAR_SPEED: f32 = 80.0;
// The hardest hop of a bicycle in a world of high hops leaves the ground at 60 m/s, whatever its handling; under a
// gravity lighter than the game's it keeps that speed.
const HIGH_HOP_SPEED: f32 = 62.0;
// The game's gravity stops that hop 68 m up in 2.8 s: this climb with the burst covers its whole path.
const HIGH_HOP_RISE: f32 = 20.0;
// A hop goes along the bicycle's own up, so on a slope it throws the bicycle across too: this and the burst cover the way
// it makes in the air on a slope of up to 45 degrees.
const HIGH_HOP_ACROSS: f32 = 35.0;

/// What of its gravity and its world lets a vehicle move past its handling: how it may climb, whether it falls sideways
/// (ADR 0143), and the world properties it takes part in (ADR 0137).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Freedom {
    climb: Climb,
    sideways: bool,
    flies: bool,
    hops_high: bool,
}

// How far past an aircraft ceiling a flight still goes, m. Climbing at the 75 m/s the game holds a flight to, the farthest
// aircraft went 101 m past it, and a flying car, whose thrust the ceiling leaves alone, 180 m.
const AIRCRAFT_OVERSHOOT: f32 = 120.0;
const FLYING_CAR_OVERSHOOT: f32 = 200.0;
// How long a flight that a new ceiling, a move or a throw finds above it may keep its height, then how fast it falls at
// least: a Hydra, the slowest, sinks at 15 m/s under full throttle.
const CEILING_HOLD_SECS: f32 = 5.0;
const CEILING_FALL_SPEED: f32 = 10.0;
// The ground of the map goes no higher: above it nothing but flight keeps a vehicle up.
const HIGHEST_GROUND: f32 = 540.0;
// What the game's gravity takes off a climb, m/s a second.
const GAME_GRAVITY: f32 = DEFAULT_GRAVITY * STEPS_PER_SECOND * STEPS_PER_SECOND;
// The most time without frames that a fall is judged over: a vehicle nobody stepped did not fall.
const CEILING_STALL_SECS: f32 = 10.0;

/// The most height a flight under an aircraft ceiling may still have (ADR 0138): where it was above the ceiling, until
/// it has fallen to it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct FlightTop {
    top: f32,
    // For how long `top` still holds, s.
    hold: f32,
    // The highest it could go by itself at its last frame under a ceiling.
    highest: f32,
    at: Instant,
}

impl FlightTop {
    // Of a flight at `height` that the server threw up at `climb` m/s: only gravity stops it.
    fn of(height: f32, climb: f32, now: Instant) -> Self {
        let climb = climb.max(0.0);
        Self {
            top: height + climb * climb / (2.0 * GAME_GRAVITY) + FLYING_CAR_OVERSHOOT,
            hold: climb / GAME_GRAVITY + CEILING_HOLD_SECS,
            highest: f32::NEG_INFINITY,
            at: now,
        }
    }

    fn holds(&self, now: Instant) -> bool {
        now.saturating_duration_since(self.at).as_secs_f32() < self.hold
    }

    // The top at `now` of a flight last seen at `height` that by itself goes no higher than `highest`.
    fn step(&mut self, height: f32, highest: f32, now: Instant) -> f32 {
        let passed = now
            .saturating_duration_since(self.at)
            .as_secs_f32()
            .min(CEILING_STALL_SECS);
        let fell = (passed - self.hold).max(0.0) * CEILING_FALL_SPEED;
        self.hold = (self.hold - passed).max(0.0);
        self.at = now;
        self.top -= fell;
        // A flight that kept to its ceiling when that came down falls from where it is; one already falling to it falls on.
        if highest < self.highest && self.top <= self.highest {
            let fresh = Self::of(height, 0.0, now);
            let thrown = if self.hold > 0.0 { self.top } else { f32::NEG_INFINITY };
            self.top = fresh.top.min(self.highest).max(thrown);
            self.hold = self.hold.max(fresh.hold);
        }
        self.highest = highest;
        self.top.max(highest)
    }
}

// How far a vehicle's claimed speed may pass what its path shows, m/s: below the speed that counts as moving.
const VEHICLE_PATH_MARGIN: f32 = 0.5;

// How long the wheel contact of a vehicle's last frame holds: a driver sends ~30 frames a second, a syncer ~10 while the
// vehicle moves and none at rest.
pub(crate) const WHEEL_CONTACT_FRESH: Duration = Duration::from_millis(500);

/// Whose frames a wheel reading comes from: the player and its connection, as pilot or not, for which life and transform
/// of the vehicle. A reading holds only while its source is still the vehicle's (see `Roster::wheels_on_ground`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct WheelSource {
    pub player: u32,
    pub token: u32,
    pub pilot: bool,
    pub epoch: u8,
    pub pose_rev: u16,
}

/// The wheels on the ground by one accepted frame (bits in `VehicleState.wheels` order), and when it came.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct WheelContact {
    pub wheels: u8,
    pub at: Instant,
}

/// How fast vehicle `v` may move with the `freedom` of the world its controller's client may run: its top speed with
/// what a hill and nitro add. The handling's top speed does not bound an aircraft or a flying car (the flight model has
/// its own thrust) or a train (its speed is set along the track, and off it the train only coasts).
fn vehicle_limits(v: &Vehicle, freedom: Freedom, now: Instant) -> MoveLimits {
    let now = v.clock.least(now);
    let coast = v.train.and_then(|t| t.coast);
    let speed = if let Some(coast) = coast {
        coast.speed()
    } else if vehicle_models::is_train(v.model) {
        TRAIN_MAX_SPEED * STEPS_PER_SECOND
    } else if vehicle_models::is_aircraft(v.model) {
        AIRCRAFT_TOP_SPEED
    } else {
        let top = match v.slowing {
            Some((held, until)) if now < until => handling_top_speed(&v.handling, v.model).max(held),
            _ => handling_top_speed(&v.handling, v.model),
        };
        let driven = top / KMH_PER_MS * VEHICLE_TOP_SPEED_MARGIN;
        if freedom.flies {
            driven.max(FLYING_CAR_SPEED)
        } else if freedom.hops_high {
            driven.max(HIGH_HOP_ACROSS)
        } else {
            driven
        }
    };
    // A fall sideways is as free as one down, and only the ground it lands on stops it.
    // Its climb goes by `Climb` alone.
    let (along, burst) = if freedom.sideways {
        let fall = speed.max(VEHICLE_MAX_MOVE_SPEED * STEPS_PER_SECOND);
        (fall, VEHICLE_BURST.max(fall * PULLED_UP_BURST_SECS))
    } else {
        (speed, VEHICLE_BURST)
    };
    // A derailed train may be thrown up at its whole speed: the climb takes it off the coast.
    let flies = freedom.flies || vehicle_models::is_aircraft(v.model) || coast.is_some();
    let (rise_speed, rise_burst) = match freedom.climb {
        Climb::PulledUp => {
            let rise = speed.max(VEHICLE_MAX_MOVE_SPEED * STEPS_PER_SECOND);
            (rise, VEHICLE_BURST.max(rise * PULLED_UP_BURST_SECS))
        }
        Climb::Light if freedom.hops_high => (speed.max(HIGH_HOP_SPEED), VEHICLE_BURST),
        Climb::Light => (speed, VEHICLE_BURST),
        Climb::Game if flies => (speed, VEHICLE_BURST),
        Climb::Game if freedom.hops_high => ((speed * VEHICLE_RISE_SHARE).max(HIGH_HOP_RISE), VEHICLE_BURST),
        Climb::Game => (speed * VEHICLE_RISE_SHARE, VEHICLE_BURST),
    };
    MoveLimits {
        speed: along,
        burst,
        rise_speed,
        rise_burst,
    }
}

// The top speed of `handling` on a vehicle of `model`, km/h.
fn handling_top_speed(handling: &VehicleHandling, model: u16) -> f32 {
    handling.effective()[MAX_VELOCITY_PROPERTY]
        .or_else(|| vehicle_handling::defaults(model).map(|d| d[MAX_VELOCITY_PROPERTY]))
        .unwrap_or(VEHICLE_FALLBACK_TOP_SPEED)
}

// Below this health the game sets a vehicle alight; one that is not an aircraft then blows up after 5 s of burning. An
// explosion is accepted a margin earlier, for the jitter of the frame that first showed the fire.
pub(super) const VEHICLE_BURN_HEALTH: f32 = 250.0;
pub(crate) const VEHICLE_MIN_BURN: Duration = Duration::from_millis(4000);
// An aircraft moving faster than this (units per physics step, 10 m/s) may blow up on impact at once; a parked one
// cannot.
const AIRCRAFT_CRASH_SPEED: f32 = 0.2;

/// One server-owned vehicle. The server owns existence and spawn state; the client mirrors it as
/// a native vehicle it creates/removes. Occupancy, driving state and health arrive in later slices.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Vehicle {
    pub id: u32,
    /// The game model every rule follows: the base of a resource vehicle model (ADR 0079).
    pub model: u16,
    /// The model clients draw: `model`, or the resource vehicle model the vehicle was made as.
    pub look: u16,
    pub pos: [f32; 3],
    pub heading: f32,    // degrees
    pub colors: [u8; 2], // primary, secondary color index
    /// The extras every copy shows: picked at random by the model's rules when the gamemode gives none.
    pub variant: VehicleVariant,
    /// The dirt level every copy holds, 0 ..= `MAX_VEHICLE_DIRT`: picked at random as the game does when the gamemode
    /// gives none.
    pub dirt: u8,
    pub scope: WorldScope, // server-only, like the pickup scope
    // Who sits where (player ids); index 0 = driver, `1..` = passenger seats.
    pub occupants: [Option<u32>; MAX_VEHICLE_SEATS],
    // Counts the changes of `occupants` (`VehicleTable::set_occupant`): a streaming pass tells a change by it.
    pub(super) seats_rev: u32,
    // The player syncing the vehicle while it has no driver (None with a driver or nobody near).
    pub syncer: Option<u32>,
    // Where a respawn puts it, its health as its controlling player reports it, whether it blew up,
    // and its life (bumped on every respawn; frames and explosions of another life are dropped).
    pub spawn_pos: [f32; 3],
    pub spawn_heading: f32,
    // Seconds it may stand idle before the core respawns it (0: never), how far that count has come, and whether an
    // actor sits in it (a use like a player's); all change only through `VehicleTable`.
    pub respawn_delay: u32,
    pub(super) idle: Idle,
    pub(super) actors_aboard: bool,
    // `pos` is the vehicle's origin where a frame or a transform left it, not its spawn point (false until then and
    // after a respawn).
    pub moved: bool,
    // `rot` is one a gamemode transform set since the spawn or respawn, not level at the heading: until the vehicle
    // moves, a packet carries no other rotation.
    pub rotated: bool,
    pub health: f32,
    pub wrecked: bool,
    // The wreck sank instead of blowing up (its health stays the last reported).
    pub drowned: bool,
    pub epoch: u8,
    // The visible damage as its controlling player reports it (cleared by a respawn).
    pub damage: VehicleDamageStatus,
    // Server-owned params. The doors are the last opened / closed by a command (bit = door), not
    // where they stand now.
    pub engine: bool,
    pub lights: bool,
    pub locked: bool,
    pub doors_open: u8,
    // Whether its alarm sounds.
    pub alarm: bool,
    // Whether it has a siren (its model's own unless the gamemode gave or took one), whether that siren is on (its pilot's
    // switch or the gamemode's), and the revision of the gamemode's last siren switch: the pilot switches it only by a
    // frame whose copy took that switch, so a frame that crossed it cannot undo it.
    pub has_siren: bool,
    pub siren: bool,
    pub siren_rev: u16,
    // Damage-proof (ADR 0134): every copy holds it whole, and the server takes no loss from its frames and reports. A
    // respawn and a model change keep it.
    pub damage_proof: bool,
    /// Its own gravity (ADR 0143), units per step a step, pointing where it pulls; None to fall by its world's. A respawn
    /// and a model change keep it.
    pub gravity: Option<[f32; 3]>,
    // The ghost mode it takes from the player who moves it as its viewers know it (`sync_vehicle_ghosts`), None while
    // nobody does.
    pub(super) ghost: Option<u32>,
    // The serial of its last relayed frame: one order for the relay whoever controls it, as the sources' own counters
    // are unrelated.
    pub relay_seq: u32,
    // Revisions of the gamemode's health and damage sets: a controller's report counts only once its copy took the
    // latest one, so a report that crossed a set cannot undo it.
    pub health_rev: u16,
    pub damage_rev: u16,
    // Since when its health is below VEHICLE_BURN_HEALTH, where the game sets it alight.
    pub burning_since: Option<Instant>,
    // Its rotation and speeds (units per physics step) as of its last accepted frame or gamemode transform; created and
    // respawned at rest, turned to its heading.
    pub rot: [f32; 4],
    pub move_speed: [f32; 3],
    pub turn_speed: [f32; 3],
    // The revision of the gamemode's last transform: a controller's frame counts only once its copy took it, so a frame
    // that crossed a transform cannot move the vehicle back. A frozen vehicle is held at `pos` / `rot` on every copy.
    pub pose_rev: u16,
    // Held by the gamemode (`mode_frozen`), by its frozen driver, in a mod shop (`home`) or by the garage working on it
    // (`serviced`); every other rule reads `frozen`.
    pub frozen: bool,
    pub mode_frozen: bool,
    pub serviced: bool,
    // The scope a vehicle in a mod shop came from and goes back to (ADR 0140); None outside one.
    pub home: Option<WorldScope>,
    // The last player at its wheel; None once that player left.
    pub last_driver: Option<u32>,
    // The vehicle towing it. Its controller is its tractor's (see `Roster::desired_syncer`).
    pub towed_by: Option<u32>,
    // A train engine's own state (None for any other vehicle).
    pub train: Option<Train>,
    // The player driving it remotely (an RC model): its syncer while connected and not paused; the body stays on foot.
    pub remote: Option<u32>,
    // Whether the fire key or a crash blows the RC up (the game's default); off, the RC Tiger fires its minigun instead.
    // The gamemode's setting: a damage-proof RC does not detonate whatever it is (`rc_detonates`).
    pub rc_detonation: bool,
    // The winch the gamemode gave a helicopter (the game gives none outside the story).
    pub winch: Option<Winch>,
    // The helicopter whose winch carries it. Its controller is the helicopter's (see `Roster::desired_syncer`).
    pub lifted_by: Option<u32>,
    // The police Maverick's searchlight as its pilot last switched it; only the pilot's own frames change it.
    pub searchlight: bool,
    // Its moving part (ramp, blade, fork, bed, cargo door, boom, nozzle) as relayed and shown; where its pilot last put
    // it, which later frames of any controller keep moving it toward; and how fast a part with collision may still move
    // (`vehicle_models::part_speed`).
    pub part: u16,
    pub(super) part_target: u16,
    pub(super) part_slew: Option<PartSlew>,
    // Its landing gear (`VehicleState.gear`) and turret (yaw, pitch, radians) as relayed and shown, and the revisions of
    // the gamemode's last landing gear, turret and moving part commands: a controller's frame moves each only once its
    // copy took the latest command to it, so a frame that crossed a command cannot undo it.
    pub gear: u8,
    pub turret: [f32; 2],
    pub gear_rev: u16,
    pub turret_rev: u16,
    pub part_rev: u16,
    // What the gamemode tuned it with; a respawn keeps it (with its nitro charges back to full), and its handling.
    pub tuning: VehicleTuning,
    pub handling: VehicleHandling,
    // Its nitro level as relayed (1 ready, below 0 burning), since when the charge burning now was lit and from when the
    // next may be; its hydraulics as their pilot last set them.
    pub nitro_level: f32,
    pub(super) nitro_lit: Option<Instant>,
    pub(super) nitro_refilled: Option<Instant>,
    pub hydraulics: u16,
    // What its frames may have moved it (see `accept_vehicle_frame`); the shots on it and what it lost.
    pub(super) mover: MoveCheck,
    // The game time of the clients that step it (ADR 0139), by its controller's. On the least reading are the limits that
    // outlast their cause (`slowing`, the `*_until` below, `flight_top`) and the start of a nitro charge; on the most
    // `burning_since`, `nitro_refilled` and `part_slew`.
    pub(super) clock: GameClock,
    pub(super) hit_ledger: HitLedger,
    // Where its frames took it, and whose frames they were: a new controller answers for nothing before it.
    pub(super) path: PathSpeed,
    pub(super) frames_from: Option<u32>,
    // Who controlled it when the shots in its ledger landed.
    pub(super) hit_owner: Option<u32>,
    // When a frame last showed it moving.
    pub(super) moved_at: Option<Instant>,
    // Whose frames its wheel readings come from now, and its wheels on the ground by the last of them whose motion the
    // server took as is.
    pub(super) wheel_source: Option<WheelSource>,
    pub(super) wheel_contact: Option<WheelContact>,
    // A top speed (km/h) its handling had before lowering it, and until when it still bounds the vehicle.
    pub(super) slowing: Option<(f32, Instant)>,
    // Until when a climb that a world gravity pulling it up, or one lighter than the game's, built still bounds the
    // vehicle (ADR 0093).
    pub(super) pulled_up_until: Option<Instant>,
    pub(super) light_until: Option<Instant>,
    // Until when the speed of a fall sideways still bounds it (ADR 0143).
    pub(super) sideways_until: Option<Instant>,
    // Until when what it did under a world of flying cars, or of high hops, still bounds it (ADR 0137).
    pub(super) flies_until: Option<Instant>,
    pub(super) hops_until: Option<Instant>,
    // How high it may still be under an aircraft ceiling; None while nothing bounds its height.
    pub(super) flight_top: Option<FlightTop>,
}

/// A vehicle's server-owned tuning: its part of each kind (index = kind, 0 = none), paintjob, number plate, taxi light,
/// nitro charges left (0 without nitro) and how its nitro burns (kept without the part, for a part fitted later). `None`
/// leaves the game's own on every copy (no paintjob, a random plate).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct VehicleTuning {
    pub components: [u16; VEHICLE_COMPONENT_SLOTS],
    pub paintjob: Option<u8>,
    pub plate: Option<[u8; VEHICLE_PLATE_LEN]>,
    pub taxi_light: bool,
    pub nitro: u8,
    pub nitro_mode: NitroMode,
}

impl VehicleTuning {
    /// The `VehicleTuning` of vehicle `vehicle_id` at reliable position `event_id`.
    pub(super) fn event(&self, event_id: u32, vehicle_id: u32) -> Outbound {
        Outbound::VehicleTuning {
            event_id,
            vehicle_id,
            components: self.components,
            paintjob: self.paintjob.unwrap_or(TUNING_UNSET),
            plate: self.plate.unwrap_or_default(),
            flags: if self.taxi_light { VEHICLE_TUNING_TAXI_LIGHT } else { 0 }
                | if self.nitro_mode == NitroMode::Hold {
                    VEHICLE_TUNING_NITRO_HOLD
                } else {
                    0
                },
            nitro: self.nitro,
        }
    }
}

/// Handling properties by wire index (`vehicle_handling::PROPERTIES`), each set or left to the layer below.
pub(crate) type HandlingValues = [Option<f32>; HANDLING_PROPERTIES];

/// A vehicle's handling as layers over its model's game values: the profile its model has now (`Roster::
/// set_model_handling`), and over that the properties the gamemode set on the vehicle itself.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub(crate) struct VehicleHandling {
    pub values: HandlingValues,
    pub model: HandlingValues,
}

impl VehicleHandling {
    /// Every property set on the vehicle or by its model's profile; None leaves the game's value.
    pub(crate) fn effective(&self) -> HandlingValues {
        std::array::from_fn(|i| self.values[i].or(self.model[i]))
    }

    /// The `VehicleHandling` of vehicle `vehicle_id` at reliable position `event_id`.
    pub(super) fn event(&self, event_id: u32, vehicle_id: u32) -> Outbound {
        let mut mask = 0;
        let mut values = [0.0; HANDLING_PROPERTIES];
        for (i, v) in self.effective().iter().enumerate() {
            if let Some(v) = *v {
                mask |= 1 << i;
                values[i] = v;
            }
        }
        Outbound::VehicleHandling {
            event_id,
            vehicle_id,
            mask,
            values,
        }
    }
}

fn vehicle_gravity_event(event_id: u32, v: &Vehicle) -> Outbound {
    Outbound::VehicleGravity {
        event_id,
        vehicle_id: v.id,
        gravity: v.gravity,
    }
}

// Queues the ghost mode, gravity, tuning, handling and freeze of vehicle `v` just shown to `addr` (its copy is created bare, at its heading),
// critical: nothing repeats them. `new_looks`: the client held a copy of another model, whose tuning and handling it
// keeps for the vehicle until told otherwise, so both go even when they are the game's own.
pub(super) fn enqueue_after_show(
    reliable: &mut ReliableEndpoint<Outbound>,
    now: Instant,
    addr: SocketAddr,
    v: &Vehicle,
    new_looks: bool,
    out: &mut Vec<Send>,
) {
    if let Some(ghost) = v.ghost {
        match reliable.enqueue_critical(now, |event_id| vehicle_ghost_event(event_id, v.id, Some(ghost))) {
            Some(pkt) => out.push(Send::one(addr, pkt)),
            None => {
                warn!(from = %addr, "reliable lane overflowed - vehicle ghost mode not queued, the link is torn down")
            }
        }
    }
    if v.gravity.is_some() {
        match reliable.enqueue_critical(now, |event_id| vehicle_gravity_event(event_id, v)) {
            Some(pkt) => out.push(Send::one(addr, pkt)),
            None => warn!(from = %addr, "reliable lane overflowed - vehicle gravity not queued, the link is torn down"),
        }
    }
    if new_looks || v.tuning != VehicleTuning::default() {
        match reliable.enqueue_critical(now, |event_id| v.tuning.event(event_id, v.id)) {
            Some(pkt) => out.push(Send::one(addr, pkt)),
            None => warn!(from = %addr, "reliable lane overflowed - vehicle tuning not queued, the link is torn down"),
        }
    }
    if new_looks || v.handling.effective() != HandlingValues::default() {
        match reliable.enqueue_critical(now, |event_id| v.handling.event(event_id, v.id)) {
            Some(pkt) => out.push(Send::one(addr, pkt)),
            None => {
                warn!(from = %addr, "reliable lane overflowed - vehicle handling not queued, the link is torn down")
            }
        }
    }
    let flags = match v.train {
        // The show puts a train on the track nearest to its position: it goes on to its exact place on the track.
        Some(t) if !t.derailed => {
            if t.rail.is_some() {
                VEHICLE_TRANSFORM_RAIL
            } else {
                return;
            }
        }
        // The show stands the copy level at its heading: one on its roof or a slope takes the rest of its rotation.
        _ => {
            let level = rotation_of_heading(v.heading);
            let tilted = (0..4).map(|i| v.rot[i] * level[i]).sum::<f32>().abs() < VEHICLE_LEVEL_DOT;
            if v.frozen || tilted {
                VEHICLE_TRANSFORM_ROT
            } else {
                return;
            }
        }
    };
    match reliable.enqueue_critical(now, |event_id| v.transform_event(event_id, flags)) {
        Some(pkt) => out.push(Send::one(addr, pkt)),
        None => warn!(from = %addr, "reliable lane overflowed - vehicle pose not queued, the link is torn down"),
    }
}

/// A train's server-owned state: where it faces, whether it is off its rails and may derail, its speed along the track
/// and its place on it as its controller reports them.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Train {
    pub clockwise: bool,
    pub spawn_clockwise: bool,
    pub derailed: bool,
    /// Along the track, units per step (positive = the rail distance grows).
    pub speed: f32,
    // The gamemode put it back on its rails: until a frame shows the controller's copy on them, a derailed frame sent
    // before it took the change does not derail it again.
    pub rerail_pending: bool,
    /// Where it is on its track, as its controller last reported it on its rails or the gamemode last set it; None
    /// before either in this life and off its rails.
    pub rail: Option<RailPlace>,
    /// Whether the game may derail it on a curve; the gamemode may forbid it. A respawn keeps it.
    pub derailable: bool,
    // How fast it has gone along its track, and what bounds it off its rails: some while it is derailed.
    pub(super) run: RailRun,
    pub(super) coast: Option<Coast>,
}

impl Train {
    // Off its rails at `height`, going on at the speed of its run. A derailed train has no speed along its track, nor a
    // place on it.
    fn leave_rails(&mut self, height: f32, now: Instant) {
        self.coast = Some(Coast::of(self.run.speed(now), height, now));
        self.derailed = true;
        self.stand();
    }

    // At rest, its place on its track not known yet.
    fn stand(&mut self) {
        self.speed = 0.0;
        self.rail = None;
        self.run = RailRun::default();
    }
}

/// A place on a track: the distance from the track start (meters, within the track's length) and the track.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct RailPlace {
    pub distance: f32,
    pub track: u8,
}

impl Vehicle {
    // Takes the game speeds the client of its controller may run at now. The time before a new controller passed at the
    // speeds of the last one.
    fn note_game_speed(&mut self, controller: u32, speed: GameSpeed, now: Instant) {
        if self.frames_from != Some(controller) {
            self.clock.settle(now);
        }
        self.clock.observe(speed, now);
    }

    // What its movement check lets it do: by its own gravity and those its controller's client may still run (`earlier`),
    // the lightest world gravity and every world property (`WORLD_PROPERTY_*` bits) known to that client now, or by
    // earlier ones whose motion may still be under way.
    fn freedom(&mut self, earlier: Option<Pull>, (world, properties): (f32, u8), now: Instant) -> Freedom {
        let mut pull = Pull::of(self.gravity);
        if let Some(earlier) = earlier {
            pull = pull.with(earlier);
        }
        if pull.world {
            pull.climb = pull.climb.min(Climb::of(world));
        }
        let now = self.clock.least(now);
        if properties & WORLD_PROPERTY_FLYING_CARS != 0 {
            self.flies_until = Some(now + WORLD_PROPERTY_TAIL);
        }
        if properties & WORLD_PROPERTY_HIGH_BUNNY_HOP != 0 {
            self.hops_until = Some(now + WORLD_PROPERTY_TAIL);
        }
        if pull.sideways {
            self.sideways_until = Some(now + TOP_SPEED_SLOWDOWN);
        }
        let lasts = |until: Option<Instant>| until.is_some_and(|until| now < until);
        Freedom {
            climb: self.climb(pull.climb, now),
            sideways: lasts(self.sideways_until),
            flies: lasts(self.flies_until)
                && vehicle_models::is_car(self.model)
                && !vehicle_models::is_trailer(self.model),
            hops_high: lasts(self.hops_until) && vehicle_models::is_bicycle(self.model),
        }
    }

    // The highest its frame `claim` may show it under `ceiling`, the highest one its controller's client may run; None if
    // nothing bounds it. The game lets no flight stay above its ceiling, but only its own gravity or a heavier one
    // brings a flight down, and the ground or the water may be higher than the ceiling: a vehicle on its wheels or at rest
    // stands on the ground, as far as the server can tell, and one `in_water` floats or sinks slowly.
    fn flight_bound(
        &mut self,
        ceiling: Option<f32>,
        freedom: Freedom,
        claim: &VehicleState,
        in_water: bool,
        now: Instant,
    ) -> Option<f32> {
        let flies = freedom.flies || vehicle_models::is_aircraft(self.model);
        let on_wheels = claim.wheels & VEHICLE_WHEELS_KNOWN != 0 && claim.wheels & !VEHICLE_WHEELS_KNOWN != 0;
        let grounded = claim.pos[2] <= HIGHEST_GROUND && (on_wheels || self.shown_speed(now) < RAM_MIN_SPEED);
        let hangs = self.towed_by.is_some() || self.lifted_by.is_some();
        let bound = ceiling.filter(|_| {
            flies
                && freedom.climb == Climb::Game
                && !grounded
                && !in_water
                && !hangs
                && !self.frozen
                && !self.mover.warping()
        });
        let now = self.clock.least(now);
        let Some(ceiling) = bound else {
            // A throw off the ground goes on, from wherever the vehicle has got to.
            self.flight_top = self.flight_top.filter(|t| t.holds(now)).map(|t| FlightTop {
                top: t.top.max(self.pos[2] + FLYING_CAR_OVERSHOOT),
                ..t
            });
            return None;
        };
        let top = self.flight_top.get_or_insert(FlightTop::of(self.pos[2], 0.0, now));
        let overshoot = if freedom.flies {
            FLYING_CAR_OVERSHOOT
        } else {
            AIRCRAFT_OVERSHOOT
        };
        Some(top.step(self.pos[2], ceiling + overshoot, now))
    }

    // How its movement check lets it climb: as the gravities known to its controller's client now do, or by a lighter one
    // before them whose climb may still be under way. `now` is on the least game time.
    fn climb(&mut self, climb: Climb, now: Instant) -> Climb {
        match climb {
            Climb::PulledUp => self.pulled_up_until = Some(now + LIGHT_GRAVITY_CLIMB),
            Climb::Light => self.light_until = Some(now + LIGHT_GRAVITY_CLIMB),
            Climb::Game => {}
        }
        if self.pulled_up_until.is_some_and(|until| now < until) {
            Climb::PulledUp
        } else if self.light_until.is_some_and(|until| now < until) {
            Climb::Light
        } else {
            climb
        }
    }

    /// Its `VehicleTransform` at reliable position `event_id` with the fields `flags` names; a frozen one always carries
    /// its rotation and position, where it is held. A spawn point is not the vehicle's origin, so a vehicle that has not
    /// moved since its spawn carries no position, and no rotation unless the gamemode set one: each copy keeps it where
    /// and as its show placed it, tilted on a slope.
    pub(super) fn transform_event(&self, event_id: u32, flags: u8) -> Outbound {
        let flags = if self.frozen {
            flags | VEHICLE_TRANSFORM_FROZEN | VEHICLE_TRANSFORM_POS | VEHICLE_TRANSFORM_ROT
        } else {
            flags
        };
        let flags = match (self.moved, self.rotated) {
            (true, _) => flags,
            (false, true) => flags & !VEHICLE_TRANSFORM_POS,
            (false, false) => flags & !(VEHICLE_TRANSFORM_POS | VEHICLE_TRANSFORM_ROT),
        };
        // Only a train on its rails has a place on its track.
        let rail = self
            .train
            .filter(|t| !t.derailed && flags & VEHICLE_TRANSFORM_RAIL != 0)
            .and_then(|t| t.rail);
        let flags = if rail.is_some() {
            flags
        } else {
            flags & !VEHICLE_TRANSFORM_RAIL
        };
        let pick = |bit: u8, v: [f32; 3]| if flags & bit != 0 { v } else { [0.0; 3] };
        Outbound::VehicleTransform {
            event_id,
            vehicle_id: self.id,
            epoch: self.epoch,
            relay_seq: self.relay_seq,
            pose_rev: self.pose_rev,
            flags,
            pos: pick(VEHICLE_TRANSFORM_POS, self.pos),
            rot: if flags & VEHICLE_TRANSFORM_ROT != 0 {
                self.rot
            } else {
                [0.0; 4]
            },
            move_speed: pick(VEHICLE_TRANSFORM_MOVE, self.move_speed),
            turn_speed: pick(VEHICLE_TRANSFORM_TURN, self.turn_speed),
            rail: rail.map_or(0.0, |r| r.distance),
            track: rail.map_or(0, |r| r.track),
            interior: if flags & VEHICLE_TRANSFORM_INTERIOR != 0 {
                self.scope.interior
            } else {
                0
            },
        }
    }

    /// The speed of its last accepted frame (units per physics step): an aircraft may blow up on impact.
    pub(super) fn moved_lately(&self, now: Instant) -> bool {
        self.moved_at
            .is_some_and(|at| now.saturating_duration_since(at) <= RAM_WINDOW)
    }

    pub(super) fn speed(&self) -> f32 {
        self.move_speed.iter().map(|x| x * x).sum::<f32>().sqrt()
    }

    // The speed its path shows, m a game second.
    fn shown_speed(&self, now: Instant) -> f32 {
        self.path.speed(now) / self.clock.speed().slowest
    }

    // Its speed as far as its path shows, m a game second: a frame's claim alone moves nothing, and a stopped path stands
    // still.
    pub(crate) fn path_speed(&self, now: Instant) -> f32 {
        (self.speed() * STEPS_PER_SECOND).min(self.shown_speed(now) + VEHICLE_PATH_MARGIN)
    }

    /// How far it may have moved in `secs` of real time, m, by that speed.
    pub(super) fn moved_in(&self, secs: f32, now: Instant) -> f32 {
        self.path_speed(now).min(MAX_FIRE_SPEED) * secs * self.clock.speed().fastest
    }

    /// Whether the fire key or a crash blows the RC up now: its setting, unless it is damage-proof (ADR 0134).
    pub(crate) fn rc_detonates(&self) -> bool {
        self.rc_detonation && !self.damage_proof
    }

    /// Puts its health at `health` and starts or ends its burning to match.
    pub(super) fn put_health(&mut self, health: f32, now: Instant) {
        self.health = health;
        if health < VEHICLE_BURN_HEALTH {
            self.burning_since.get_or_insert(self.clock.most(now));
        } else {
            self.burning_since = None;
        }
    }

    /// Whether its controller's explosion report is one the game could make: a vehicle burns out first; an aircraft
    /// also blows up at once when on fire, on impact at speed, or from a hit a credited player explains.
    pub(super) fn may_blow_up(&self, credited: bool, now: Instant) -> bool {
        if vehicle_models::is_aircraft(self.model) {
            return self.health < VEHICLE_BURN_HEALTH
                || self.path_speed(now) > AIRCRAFT_CRASH_SPEED * STEPS_PER_SECOND
                || credited;
        }
        self.burning_since
            .is_some_and(|t| self.clock.most(now).saturating_duration_since(t) >= VEHICLE_MIN_BURN)
    }

    /// The `VEHICLE_PARAM_*` bits of its engine, lights, lock, winch, alarm, siren and damage-proofing as player `mine`
    /// sees them: its own lock in place of the vehicle's, and its objective marker.
    pub(super) fn param_bits(&self, mine: Option<&PlayerVehicleParams>) -> u16 {
        let locked = mine.and_then(|p| p.locked).unwrap_or(self.locked);
        (if self.engine { VEHICLE_PARAM_ENGINE } else { 0 })
            | (if self.lights { VEHICLE_PARAM_LIGHTS } else { 0 })
            | (if locked { VEHICLE_PARAM_LOCKED } else { 0 })
            | match self.winch {
                None => 0,
                Some(Winch::Magnet) => VEHICLE_PARAM_MAGNET,
                Some(Winch::SmallMagnet) => VEHICLE_PARAM_SMALL_MAGNET,
            }
            | (if self.alarm { VEHICLE_PARAM_ALARM } else { 0 })
            | (if self.siren { VEHICLE_PARAM_SIREN } else { 0 })
            | (if mine.is_some_and(|p| p.objective) {
                VEHICLE_PARAM_OBJECTIVE
            } else {
                0
            })
            | (if self.has_siren { VEHICLE_PARAM_HAS_SIREN } else { 0 })
            | (if self.damage_proof {
                VEHICLE_PARAM_DAMAGE_PROOF
            } else {
                0
            })
    }
}

/// Why a driver's `VehicleControl` was dropped.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum VehicleControlError {
    VehicleNotFound,
    /// Only the driver switches its vehicle's engine and lights.
    NotDriver,
    Wrecked,
    UnknownControl,
    /// The lock is the gamemode's: a driver could otherwise shut everyone out of the vehicle it drives.
    ServerOwned,
}

/// The most seats of a vehicle: a train with three carriages (its engine's six, then five per carriage).
pub(crate) const MAX_VEHICLE_SEATS: usize = 21;

/// An accepted `VehicleFrame`: the relay serial it took, the sends it brought (a train derail, a nitro charge lit or the
/// nitro gone) and whether it derailed a train.
pub(crate) struct AcceptedVehicleFrame {
    pub relay_seq: u32,
    pub sends: Vec<Send>,
    pub derailed: bool,
}

/// Takes the train part of an accepted frame into `t`: the speed along the track and, from a frame whose position the
/// server took as it came (`placed`), the place on it while on rails. The relayed derail bit is the server's, and so is
/// the relayed place when the server held the position. `now` is on the least game time.
fn accept_train_state(t: &mut Train, state: &mut VehicleState, placed: bool, now: Instant) {
    let on_rails = state.flags & VEHICLE_FLAG_DERAILED == 0;
    if on_rails {
        t.rerail_pending = false;
    }
    if !t.derailed {
        t.speed = state.rail_speed;
        // A copy off its rails that the server keeps on them no longer tells where on its track the train is.
        if on_rails && placed {
            let place = RailPlace {
                distance: state.rail,
                track: state.track,
            };
            t.rail = Some(place);
            t.run.push(place, state.pos, now);
        } else if let Some(r) = t.rail {
            (state.rail, state.track) = (r.distance, r.track);
        }
    }
    state.flags = (state.flags & !VEHICLE_FLAG_DERAILED) | if t.derailed { VEHICLE_FLAG_DERAILED } else { 0 };
}

/// Whether the derailed bit of `state` derails train `t`: only a driven train derails in the game, so an empty one's
/// syncer or a passenger cannot report one, and only at the speed the game derails one, by the way the server saw it go;
/// not one the gamemode keeps on its rails, or just put back on them and the copy has not taken yet. `now` is on the
/// least game time.
fn derail_taken(t: &Train, state: &VehicleState, by_driver: bool, now: Instant) -> bool {
    by_driver
        && state.flags & VEHICLE_FLAG_DERAILED != 0
        && t.derailable
        && !t.derailed
        && !t.rerail_pending
        && t.run.derails(now)
}

/// Why a `VehicleFrame` was dropped.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum VehicleFrameError {
    VehicleNotFound,
    /// The sender is neither the driver nor, for a vehicle without a driver, its syncer.
    NotController,
    /// The state belongs to another life of the vehicle (sent before a respawn reached the sender).
    StaleEpoch,
    /// The sender's copy has not taken the gamemode's last transform yet.
    StalePose,
    /// Not newer than the sender's last accepted frame (a reordered or duplicated datagram).
    StaleSeq,
    Implausible,
    /// More frames of this vehicle than its controller's client sends.
    Flood,
}

/// An accepted vehicle death: the packets, and the credited killer (player id) of an explosion.
pub(crate) struct VehicleExplosion {
    pub(crate) sends: Vec<Send>,
    pub(crate) killer: Option<u32>,
}

/// Why a `VehicleExplode` was dropped.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum VehicleExplodeError {
    /// It drowned, it says, nowhere near any water.
    NotInWater,
    VehicleNotFound,
    NotController,
    StaleEpoch,
    /// This life of the vehicle already ended.
    AlreadyWrecked,
    /// Neither an explosion nor drowning.
    UnknownCause,
    /// An explosion the server's view of the vehicle does not allow (see `Vehicle::may_blow_up`).
    NotBurnedOut,
    /// A train neither blows up nor drowns: the game keeps it whole.
    Train,
    /// A damage-proof vehicle does not blow up; it may still drown (ADR 0134).
    DamageProof,
}

/// Why a `VehicleDamage` was dropped.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum VehicleDamageError {
    VehicleNotFound,
    NotController,
    StaleEpoch,
    /// A wreck's damage is the explosion's; nothing more is synced for it.
    Wrecked,
    Implausible,
    /// Sent before the sender's copy took the gamemode's latest damage set.
    StaleRev,
    /// A damage-proof vehicle takes no damage (ADR 0134).
    DamageProof,
}

/// Why a gamemode change to a vehicle was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum VehicleEditError {
    VehicleNotFound,
    /// A wreck only respawns.
    Wrecked,
    /// A train change on another vehicle.
    NotTrain,
    /// A model change of a train, or to a train (ADR 0105).
    TrainModel,
    /// A train off its rails has no speed along its track, nor a place on it.
    Derailed,
    /// A place on the track it is on, which no copy has reported yet.
    TrackUnknown,
    /// A winch on a vehicle that is not a helicopter.
    NotHelicopter,
    /// A siren switch on a vehicle without a siren.
    NoSiren,
    /// A siren given to a model that cannot have one.
    SirenUnsupported,
    /// A landing gear command to a vehicle whose gear does not retract.
    NoLandingGear,
    /// A turret command to a model without a turret.
    NoTurret,
    /// A moving part command to a model without a moving part.
    NoMovingPart,
    /// A turret or moving part command to a vehicle with a player or an actor in the driver's seat.
    HasDriver,
    /// A part its model does not take.
    ComponentUnfit(u16),
    /// Taking off a part it does not carry.
    NoComponent(u16),
    /// A paintjob its model does not have.
    NoPaintjob(u8),
    /// A taxi light on a vehicle that is not a taxi.
    NotTaxi,
    NoNitro,
    /// A transform or a freeze of a train: it keeps its place on its track.
    Train,
    /// Speeds for a frozen vehicle.
    Frozen,
    /// Handling whose suspension does not hold (`protocol::handling_suspension_ok`).
    HandlingSuspension,
}

/// A gamemode transform of a vehicle: each field set goes on every copy (speeds in units per physics step).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(crate) struct VehiclePose {
    pub pos: Option<[f32; 3]>,
    pub rot: Option<[f32; 4]>,
    pub move_speed: Option<[f32; 3]>,
    pub turn_speed: Option<[f32; 3]>,
}

/// A change the gamemode makes to one vehicle (`Roster::edit_vehicle`); the facade checks its values first.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum VehicleEdit {
    Pose(VehiclePose),
    /// Held still by the gamemode, or let go. Neither a move nor a hold takes a train.
    Frozen(bool),
    /// Every copy takes it, its controller's too; frames of the old health are dropped until it lands.
    Health(f32),
    /// Every copy takes it, its controller's as its own.
    Damage(VehicleDamageStatus),
    /// Primary and secondary; a respawn keeps them.
    Colors([u8; 2]),
    /// Every copy is replaced in place with its occupants; a respawn keeps them.
    Variant(VehicleVariant),
    /// Every copy holds it; a respawn and a model change keep it.
    Dirt(u8),
    /// A door command moves that door once even when it already is there; the siren switches only on a vehicle that has
    /// one.
    Param(VehicleParam, bool),
    /// A siren its driver switches with the horn, or none (which switches it off); a model's own siren is the default.
    HasSiren(bool),
    /// The landing gear down (`true`) or up on every copy, its pilot's too (the game moves it there); only on a plane
    /// whose gear retracts.
    LandingGear(bool),
    /// A turret's yaw and pitch (radians, in their wire bounds) on every copy; only on a model with a turret and
    /// without a driver.
    Turret([f32; 2]),
    /// The moving part on every copy, as a share of its travel (0 at rest ..= 1); only on a model with a moving part and
    /// without a driver.
    MovingPart(f32),
    /// One handling property (a valid index), or the model's (None); everyone gets the whole handling.
    Handling(usize, Option<f32>),
    /// Every handling property of the vehicle at once: those not set follow its model.
    HandlingProfile(HandlingValues),
    Tuning(TuningEdit),
    Train(TrainEdit),
    /// A train's place on its track at rest, every copy alike: the distance from the track start (meters, 0 ..=
    /// `VEHICLE_MAX_RAIL`) on the track given or, without one, the track it is on. Like a move, it drops its
    /// controller's frames from before. Not on a derailed train.
    TrainRail(f32, Option<u8>),
    /// A winch on a helicopter, or none; a vehicle it carried falls.
    Winch(Option<Winch>),
    /// Damage-proof (ADR 0134) or not; turning it on also puts every copy at the server's health and damage.
    DamageProof(bool),
    /// Its own gravity (ADR 0143), or its world's (None); a respawn and a model change keep it. Not on a train.
    Gravity(Option<[f32; 3]>),
}

/// A change of a vehicle's tuning; everyone the vehicle is streamed to gets the whole tuning.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum TuningEdit {
    /// In place of the part of its kind; only a part its model takes. A nitro part comes full, again when put on afresh.
    AddComponent(u16),
    RemoveComponent(u16),
    /// A paintjob of its model, or plain colors (None).
    Paintjob(Option<u8>),
    /// 8 valid characters, or the game's own (None).
    Plate(Option<[u8; VEHICLE_PLATE_LEN]>),
    /// The charges left; the vehicle must carry nitro.
    NitroCharges(u8),
    /// With or without the part.
    NitroMode(NitroMode),
    /// Only on a taxi.
    TaxiLight(bool),
}

/// A change of a train's state on its track, every carriage alike.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum TrainEdit {
    /// Along its track (units per step, positive = the rail distance grows; the facade bounds it); its controller's
    /// frames carry on from it. Not on a derailed train.
    Speed(f32),
    /// Facing along its track (`clockwise`) or against it.
    Direction(bool),
    /// Derailed, or back on the nearest point of its track at rest.
    Derailed(bool),
    /// Whether the game may derail it on a curve.
    Derailable(bool),
}

// What the observers of a vehicle get after an edit changed it.
pub(super) enum EditShown {
    Health,
    Damage,
    Colors,
    Dirt,
    Params {
        doors_set: u8,
    },
    Tuning,
    Handling,
    /// The show every copy is built from changed: each is replaced.
    Look,
    /// The new speed along the track, if the edit set one.
    Train {
        speed: Option<f32>,
    },
    /// The landing gear, the turret or the moving part.
    MovingParts,
    /// Damage-proofing turned on (with the server's health and damage) or off.
    DamageProof {
        on: bool,
    },
    /// Its own gravity, from one that let it do `before`.
    Gravity {
        before: Pull,
    },
}

// The change of each edit on the vehicle itself; None when nothing anyone sees changed.
impl Vehicle {
    fn edit_health(&mut self, health: f32, now: Instant) -> EditShown {
        self.put_health(health, now);
        self.health_rev = self.health_rev.wrapping_add(1);
        // Frames of the old health are dropped until the new one lands: what they lost shows nowhere.
        self.hit_ledger.reset();
        EditShown::Health
    }

    fn edit_damage(&mut self, status: VehicleDamageStatus) -> EditShown {
        self.damage = status;
        self.damage_rev = self.damage_rev.wrapping_add(1);
        EditShown::Damage
    }

    fn edit_damage_proof(&mut self, proof: bool, now: Instant) -> Option<EditShown> {
        if self.damage_proof == proof {
            return None;
        }
        self.damage_proof = proof;
        if proof {
            // The server judges a report by the flag it holds now: what the controlling copy lost before it heard of the
            // flag goes back on every copy, and its frames of the old health are dropped. A frame may have burned the
            // health below 0, which `VehicleHealth` does not carry.
            self.edit_health(self.health.max(0.0), now);
            self.edit_damage(self.damage);
        }
        Some(EditShown::DamageProof { on: proof })
    }

    fn edit_gravity(&mut self, gravity: Option<[f32; 3]>) -> Result<Option<EditShown>, VehicleEditError> {
        if self.train.is_some() {
            return Err(VehicleEditError::Train);
        }
        if self.gravity == gravity {
            return Ok(None);
        }
        let before = Pull::of(self.gravity);
        self.gravity = gravity;
        Ok(Some(EditShown::Gravity { before }))
    }

    pub(super) fn edit_colors(&mut self, colors: [u8; 2]) -> Option<EditShown> {
        (self.colors != colors).then(|| {
            self.colors = colors;
            EditShown::Colors
        })
    }

    fn edit_dirt(&mut self, dirt: u8) -> Option<EditShown> {
        (self.dirt != dirt).then(|| {
            self.dirt = dirt;
            EditShown::Dirt
        })
    }

    fn edit_variant(&mut self, variant: VehicleVariant) -> Option<EditShown> {
        // The same extras in the other slots show the same: the copies stay.
        let shown = |mut v: VehicleVariant| {
            v.sort_unstable();
            v
        };
        (shown(self.variant) != shown(variant)).then(|| {
            self.variant = variant;
            EditShown::Look
        })
    }

    fn edit_param(&mut self, param: VehicleParam, on: bool) -> Result<Option<EditShown>, VehicleEditError> {
        if param == VehicleParam::Siren && !self.has_siren {
            return Err(VehicleEditError::NoSiren);
        }
        let unchanged = match param {
            VehicleParam::Engine => self.engine == on,
            VehicleParam::Lights => self.lights == on,
            VehicleParam::Locked => self.locked == on,
            VehicleParam::Door(_) => false,
            VehicleParam::Alarm => self.alarm == on,
            VehicleParam::Siren => self.siren == on,
        };
        if unchanged {
            return Ok(None);
        }
        let mut doors_set = 0;
        match param {
            VehicleParam::Engine => self.engine = on,
            VehicleParam::Lights => self.lights = on,
            VehicleParam::Locked => self.locked = on,
            VehicleParam::Door(door) => {
                doors_set = 1 << door as u8;
                self.doors_open = if on {
                    self.doors_open | doors_set
                } else {
                    self.doors_open & !doors_set
                };
            }
            VehicleParam::Alarm => self.alarm = on,
            VehicleParam::Siren => {
                self.siren = on;
                self.siren_rev = self.siren_rev.wrapping_add(1);
            }
        }
        Ok(Some(EditShown::Params { doors_set }))
    }

    fn edit_landing_gear(&mut self, down: bool) -> Result<Option<EditShown>, VehicleEditError> {
        if !vehicle_models::has_landing_gear(self.model) {
            return Err(VehicleEditError::NoLandingGear);
        }
        if (self.gear & VEHICLE_GEAR_UP == 0) == down {
            return Ok(None);
        }
        // Each copy moves it from where it stands; the frames that follow say how far it got.
        self.gear ^= VEHICLE_GEAR_UP;
        self.gear_rev = self.gear_rev.wrapping_add(1);
        Ok(Some(EditShown::MovingParts))
    }

    fn edit_turret(&mut self, turret: [f32; 2], driven: bool) -> Result<Option<EditShown>, VehicleEditError> {
        if !vehicle_models::has_turret(self.model) {
            return Err(VehicleEditError::NoTurret);
        }
        if driven {
            return Err(VehicleEditError::HasDriver);
        }
        if self.turret == turret {
            return Ok(None);
        }
        self.turret = turret;
        self.turret_rev = self.turret_rev.wrapping_add(1);
        Ok(Some(EditShown::MovingParts))
    }

    fn edit_moving_part(&mut self, share: f32, driven: bool) -> Result<Option<EditShown>, VehicleEditError> {
        let max = vehicle_max_part(self.model);
        if max == 0 {
            return Err(VehicleEditError::NoMovingPart);
        }
        if driven {
            return Err(VehicleEditError::HasDriver);
        }
        let part = (share * f32::from(max)).round() as u16;
        if (self.part, self.part_target) == (part, part) {
            return Ok(None);
        }
        // Every copy puts it there at once, as the game's own command does: the speed limit of its pilot's input does
        // not apply.
        (self.part, self.part_target) = (part, part);
        self.part_rev = self.part_rev.wrapping_add(1);
        Ok(Some(EditShown::MovingParts))
    }

    fn edit_has_siren(&mut self, has: bool) -> Result<Option<EditShown>, VehicleEditError> {
        if has && !vehicle_models::siren_capable(self.model) {
            return Err(VehicleEditError::SirenUnsupported);
        }
        if self.has_siren == has {
            return Ok(None);
        }
        self.has_siren = has;
        self.siren = false;
        self.siren_rev = self.siren_rev.wrapping_add(1);
        Ok(Some(EditShown::Params { doors_set: 0 }))
    }

    // `layers`: every profile its model may fall back to (`Roster::model_handling_layers`).
    fn edit_handling(
        &mut self,
        values: HandlingValues,
        layers: &[HandlingValues],
        now: Instant,
    ) -> Result<Option<EditShown>, VehicleEditError> {
        if self.handling.values == values {
            return Ok(None);
        }
        if !layers.iter().all(|layer| handling_holds(self.model, layer, &values)) {
            return Err(VehicleEditError::HandlingSuspension);
        }
        let shown = self.handling.effective();
        self.change_handling(
            VehicleHandling {
                values,
                ..self.handling
            },
            now,
        );
        Ok((self.handling.effective() != shown).then_some(EditShown::Handling))
    }

    /// Puts it on `handling`; a top speed that drops bounds it as `slow_down_from` says.
    pub(super) fn change_handling(&mut self, handling: VehicleHandling, now: Instant) {
        let before = self.top_speed();
        self.handling = handling;
        self.slow_down_from(before, now);
    }

    /// Its top speed by its handling and model, km/h.
    pub(super) fn top_speed(&self) -> f32 {
        handling_top_speed(&self.handling, self.model)
    }

    /// After a change of its handling or model: a top speed below `before` keeps `before` bounding its movement for
    /// `TOP_SPEED_SLOWDOWN`, while the vehicle slows down; one that did not drop leaves that window as it is.
    pub(super) fn slow_down_from(&mut self, before: f32, now: Instant) {
        let now = self.clock.least(now);
        if self.top_speed() < before {
            let held = match self.slowing {
                Some((held, until)) if now < until => held.max(before),
                _ => before,
            };
            self.slowing = Some((held, now + TOP_SPEED_SLOWDOWN));
        }
    }

    fn edit_train(&mut self, edit: TrainEdit, now: Instant) -> Result<Option<EditShown>, VehicleEditError> {
        let now = self.clock.least(now);
        let t = self.train.as_mut().ok_or(VehicleEditError::NotTrain)?;
        match edit {
            TrainEdit::Speed(speed) => {
                if t.derailed {
                    return Err(VehicleEditError::Derailed);
                }
                t.speed = speed;
                t.run.command(speed.abs() * STEPS_PER_SECOND, now);
                return Ok(Some(EditShown::Train { speed: Some(speed) }));
            }
            TrainEdit::Direction(clockwise) => {
                if t.clockwise == clockwise {
                    return Ok(None);
                }
                t.clockwise = clockwise;
            }
            TrainEdit::Derailed(derailed) => {
                if t.derailed == derailed {
                    return Ok(None);
                }
                t.rerail_pending = !derailed;
                if derailed {
                    t.leave_rails(self.pos[2], now);
                } else {
                    // Put back, it stands at the nearest point of its track, which its controller reports next.
                    t.derailed = false;
                    t.coast = None;
                    t.stand();
                }
            }
            TrainEdit::Derailable(derailable) => {
                if t.derailable == derailable {
                    return Ok(None);
                }
                t.derailable = derailable;
            }
        }
        Ok(Some(EditShown::Train { speed: None }))
    }

    /// `own`: the tuning of the resource vehicle model the vehicle was made as, which its parts and paintjobs follow.
    pub(super) fn edit_tuning(
        &mut self,
        edit: TuningEdit,
        own: Option<&vehicle_tuning::ModelTuning>,
    ) -> Result<Option<EditShown>, VehicleEditError> {
        let mut t = self.tuning;
        match edit {
            TuningEdit::AddComponent(component) => {
                let fits = own.map_or_else(
                    || vehicle_tuning::fits(self.model, component),
                    |own| own.fits(self.model, component),
                );
                let slot = vehicle_tuning::component_slot(component)
                    .filter(|_| fits)
                    .ok_or(VehicleEditError::ComponentUnfit(component))?;
                t.components[slot] = component;
                if slot == vehicle_tuning::NITRO_KIND {
                    t.nitro = vehicle_tuning::nitro_charges(component);
                }
            }
            TuningEdit::RemoveComponent(component) => {
                let slot = t
                    .components
                    .iter()
                    .position(|&c| c == component && c != 0)
                    .ok_or(VehicleEditError::NoComponent(component))?;
                t.components[slot] = 0;
                if slot == vehicle_tuning::NITRO_KIND {
                    t.nitro = 0;
                }
            }
            TuningEdit::Paintjob(paintjob) => {
                let count = own.map_or_else(|| vehicle_tuning::paintjobs(self.model), |own| own.paintjobs);
                if let Some(p) = paintjob.filter(|&p| p >= count) {
                    return Err(VehicleEditError::NoPaintjob(p));
                }
                t.paintjob = paintjob;
            }
            TuningEdit::Plate(plate) => t.plate = plate,
            TuningEdit::NitroCharges(charges) => {
                if t.components[vehicle_tuning::NITRO_KIND] == 0 {
                    return Err(VehicleEditError::NoNitro);
                }
                t.nitro = charges;
            }
            TuningEdit::NitroMode(mode) => t.nitro_mode = mode,
            TuningEdit::TaxiLight(on) => {
                if !vehicle_tuning::is_taxi(self.model) {
                    return Err(VehicleEditError::NotTaxi);
                }
                t.taxi_light = on;
            }
        }
        if t == self.tuning {
            return Ok(None);
        }
        // The game puts out a burning charge and fills the tank when the part goes, so a part fitted again starts full.
        if self.tuning.components[vehicle_tuning::NITRO_KIND] != 0 && t.components[vehicle_tuning::NITRO_KIND] == 0 {
            self.nitro_level = 1.0;
            self.nitro_lit = None;
            self.nitro_refilled = None;
        }
        // A new mode starts from a ready tank: charge by charge after held nitro, burning on lights a charge, and a
        // burning frame that lights none relays no burning.
        if self.tuning.nitro_mode != t.nitro_mode {
            self.nitro_level = 1.0;
            self.nitro_lit = None;
            self.nitro_refilled = None;
        }
        self.tuning = t;
        Ok(Some(EditShown::Tuning))
    }
}

/// Why a player's own params of a vehicle were not set.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PlayerVehicleParamsError {
    VehicleNotFound,
    PlayerNotFound,
}

/// The damage of `old` and `new` together, component by component: a report only adds damage, repairs are the
/// gamemode's and the respawn's. A reported door counts by its damage alone: standing open is not damage, and an open
/// door swings shut again.
pub(super) fn merge_damage(old: &VehicleDamageStatus, new: &VehicleDamageStatus) -> VehicleDamageStatus {
    let panels = (0..VEHICLE_PANELS)
        .map(|i| ((old.panels >> (4 * i)) & 0xF).max((new.panels >> (4 * i)) & 0xF) << (4 * i))
        .fold(0, |acc, p| acc | p);
    let door_damage = |d: u8| {
        if d == VEHICLE_MAX_DOOR_STATE {
            d
        } else {
            d & !VEHICLE_DOOR_OPEN
        }
    };
    VehicleDamageStatus {
        panels,
        doors: std::array::from_fn(|i| old.doors[i].max(door_damage(new.doors[i]))),
        lights: (old.lights | new.lights) & VEHICLE_LIGHTS_MASK,
        wheels: std::array::from_fn(|i| old.wheels[i].max(new.wheels[i])),
    }
}

/// Whether a player in `seat` of a `model` vehicle fires hitscan `weapon` as the game lets it: a driver its sub-machine
/// gun, a passenger a drive-by weapon unless the vehicle is an aircraft or a boat. Nobody fires from a train.
pub(crate) fn seat_fires(weapon: u32, seat: u8, model: u16) -> bool {
    if vehicle_models::is_train(model) {
        return false;
    }
    if seat == 0 {
        return weapons::is_driver_driveby_weapon(weapon);
    }
    weapons::driveby_index(weapon).is_some() && !vehicle_models::is_aircraft(model) && !vehicle_models::is_boat(model)
}

// An absolute `SetHealth` / `SetArmor` onto the client's own stream at the next vital revision; the count takes it once
// it is queued.
// `critical`: never dropped at the soft cap (an overflow tears the link down instead).
pub(super) fn send_set_vital(
    c: &mut Client,
    vital: Vital,
    value: f32,
    critical: bool,
    now: Instant,
) -> Option<Outbound> {
    let rev = c.player.vitals.next_rev();
    let build = |event_id| match vital {
        Vital::Health => Outbound::SetHealth { event_id, value, rev },
        Vital::Armor => Outbound::SetArmor { event_id, value, rev },
    };
    let pkt = if critical {
        c.reliable.enqueue_critical(now, build)
    } else {
        c.reliable.enqueue(now, build)
    };
    if let Some(Outbound::SetHealth { event_id, .. } | Outbound::SetArmor { event_id, .. }) = pkt {
        c.player.vitals.commit_set(vital, value, rev, event_id, now);
        if c.player.vitals.get().0 <= 0.0 {
            let wait = c.death_wait();
            c.player.doom(now + wait, DEFAULT_DEATH_POSE);
        }
    }
    pkt
}

/// Serial-number order of wrapping u32 counters: `seq` is newer than `last` when it is ahead by less than half the range.
pub(super) fn seq_newer(seq: u32, last: u32) -> bool {
    (1..=i32::MAX as u32).contains(&seq.wrapping_sub(last))
}

/// A part with collision and how far it may still move: the bucket is in units of its faster direction, a move the
/// other way costs `down / up` per unit.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct PartSlew {
    pub(super) bucket: RateLimit,
    pub(super) up_cost: f32,
}

impl PartSlew {
    pub(super) fn of_model(model: u16, now: Instant) -> Option<Self> {
        vehicle_models::part_speed(model).map(|(down, up)| Self {
            bucket: RateLimit::jittered(down, now),
            up_cost: down / up,
        })
    }

    /// Moves a part from `from` toward `to` by as much as is left, in whole units.
    pub(super) fn step(&mut self, from: u16, to: u16, now: Instant) -> u16 {
        let delta = i32::from(to) - i32::from(from);
        let cost = if delta > 0 { self.up_cost } else { 1.0 };
        let moved = delta.unsigned_abs().min((self.bucket.left(now) / cost) as u32);
        self.bucket.spend(moved as f32 * cost);
        u16::try_from(i32::from(from) + delta.signum() * moved as i32).unwrap_or(from)
    }
}

/// The player whose copy of the vehicle is the authority — its driver, or without a driver (or with a frozen or paused one) its
/// syncer.
pub(super) fn controls(v: &Vehicle, player_id: u32, driver_inactive: bool) -> bool {
    match v.occupants[0] {
        Some(driver) if !driver_inactive => driver == player_id,
        _ => v.syncer == Some(player_id),
    }
}

/// Whether a player frame is inside the coarse bounds: the world, the parachute stages, the special actions and the
/// jetpack thrust (finite floats are guaranteed by the codec). Every receiver puts the sender's copy where the frame says.
// Who controls `v`: the same rule as `controls`.
pub(super) fn controller_of(v: &Vehicle, driver_inactive: bool) -> Option<u32> {
    match v.occupants[0] {
        Some(driver) if !driver_inactive => Some(driver),
        _ => v.syncer,
    }
}

pub(crate) fn frame_plausible(f: &Frame) -> bool {
    pos_in_world(f.pos)
        && f.parachute_stage <= MAX_PARACHUTE_STAGE
        && f.special_action <= MAX_SPECIAL_ACTION
        && (-1..=1).contains(&f.jet_thrust)
}

/// Whether the nitro of `v` burns, by the level of its last accepted frame: a lit charge counts as burnt out after the
/// longest a charge burns even without frames (a pilot gone mid-burn); held nitro burns only under an active driver
/// (`driver_inactive` false), whose frames hold its key.
pub(crate) fn nitro_burning(v: &Vehicle, driver_inactive: bool, now: Instant) -> bool {
    v.tuning.components[vehicle_tuning::NITRO_KIND] != 0
        && v.nitro_level < 0.0
        && match v.tuning.nitro_mode {
            NitroMode::Charges => v
                .nitro_lit
                .is_some_and(|lit| v.clock.least(now).saturating_duration_since(lit) <= NITRO_BURN_MAX),
            NitroMode::Hold => v.occupants[0].is_some() && !driver_inactive,
        }
}

/// Takes the nitro level of an accepted frame into `v` and puts the relayed one in `state`: nitro burns only on a
/// vehicle with the part, lit by its pilot (`pilot` false on a wreck). Charge by charge, it lights while a charge is
/// left (the charge goes then) and the tank has had time to refill, and burns no longer than a charge lasts; the part
/// goes with the last charge burnt out. Held, it burns whenever its pilot's frames say so. True when the tuning changed
/// (a charge went, or the part).
pub(super) fn accept_nitro(v: &mut Vehicle, state: &mut VehicleState, pilot: bool, now: Instant) -> bool {
    let mut changed = false;
    let (least, most) = (v.clock.least(now), v.clock.most(now));
    state.nitro = state.nitro.clamp(-1.0, 1.0);
    if v.tuning.components[vehicle_tuning::NITRO_KIND] == 0 {
        v.nitro_level = 1.0;
        v.nitro_lit = None;
        v.nitro_refilled = None;
    } else if v.tuning.nitro_mode == NitroMode::Hold {
        v.nitro_lit = None;
        v.nitro_refilled = None;
        // A syncer's copy lights none: it goes out for the others too.
        v.nitro_level = if state.nitro < 0.0 && !pilot { 1.0 } else { state.nitro };
    } else {
        let burning = state.nitro < 0.0;
        let burnt_out = match v.nitro_lit {
            None if burning => {
                let refilled = v.nitro_refilled.is_none_or(|at| most >= at);
                if pilot && refilled && v.tuning.nitro > 0 {
                    v.tuning.nitro -= 1;
                    v.nitro_lit = Some(least);
                    v.nitro_level = state.nitro;
                    changed = true;
                }
                false
            }
            None => {
                v.nitro_level = state.nitro;
                false
            }
            Some(lit) if burning && least.saturating_duration_since(lit) <= NITRO_BURN_MAX => {
                v.nitro_level = state.nitro;
                false
            }
            Some(_) => {
                // Burnt out: it refills from empty.
                v.nitro_lit = None;
                v.nitro_refilled = Some(most + NITRO_REFILL_MIN);
                v.nitro_level = if burning { 0.0 } else { state.nitro };
                true
            }
        };
        if burnt_out && v.tuning.nitro == 0 {
            v.tuning.components[vehicle_tuning::NITRO_KIND] = 0;
            v.nitro_level = 1.0;
            changed = true;
        }
    }
    state.nitro = v.nitro_level;
    changed
}

/// The rotation quaternion `[x, y, z, w]` of a vehicle standing level at `heading` (degrees, `heading_of_rotation`).
pub(crate) fn rotation_of_heading(heading: f32) -> [f32; 4] {
    let half = heading.to_radians() / 2.0;
    [0.0, 0.0, half.sin(), half.cos()]
}

/// The rotation quaternion of a vehicle turned by `pitch` (nose up), `roll` (right side down) and `heading`
/// (`heading_of_rotation`), degrees, applied in the order heading, pitch, roll: R = Rz(heading) Rx(pitch) Ry(roll).
pub(crate) fn rotation_of_euler(pitch: f32, roll: f32, heading: f32) -> [f32; 4] {
    let (sx, cx) = (pitch.to_radians() / 2.0).sin_cos();
    let (sy, cy) = (roll.to_radians() / 2.0).sin_cos();
    let (sz, cz) = (heading.to_radians() / 2.0).sin_cos();
    [
        cz * sx * cy - sz * cx * sy,
        cz * cx * sy + sz * sx * cy,
        cz * sx * sy + sz * cx * cy,
        cz * cx * cy - sz * sx * sy,
    ]
}

// How near to 1 the height of a nose has to be for it to point straight up or down: within a degree. What is left of its
// direction there is mostly the rounding of the rotation on the wire.
const VERTICAL: f32 = 0.9999;

/// The `[pitch, roll, heading]` of rotation `q` in degrees (`rotation_of_euler`); pitch within -90..=90. Straight up or down
/// roll and heading turn about the same axis: the roll is 0 and the heading has it all.
pub(crate) fn euler_of_rotation(q: &[f32; 4]) -> [f32; 3] {
    let [x, y, z, w] = *q;
    let fwd_z = 2.0 * (y * z + w * x);
    if fwd_z.abs() > VERTICAL {
        let right = [1.0 - 2.0 * (y * y + z * z), 2.0 * (x * y + w * z)];
        let pitch = fwd_z.clamp(-1.0, 1.0).asin().to_degrees();
        return [pitch, 0.0, right[1].atan2(right[0]).to_degrees()];
    }
    let right_z = 2.0 * (x * z - w * y);
    let up_z = 1.0 - 2.0 * (x * x + y * y);
    [
        fwd_z.clamp(-1.0, 1.0).asin().to_degrees(),
        (-right_z).atan2(up_z).to_degrees(),
        heading_of_rotation(q),
    ]
}

/// The heading (degrees, the `VehicleSync` convention: forward = (-sin h, cos h)) of the forward
/// axis of rotation `q = [x, y, z, w]`.
pub(super) fn heading_of_rotation(q: &[f32; 4]) -> f32 {
    let [x, y, z, w] = *q;
    let fwd_x = 2.0 * (x * y - w * z);
    let fwd_y = 1.0 - 2.0 * (x * x + z * z);
    (-fwd_x).atan2(fwd_y).to_degrees()
}

/// Why `set_visible` was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum VisibilityError {
    PlayerNotFound,
    Seated,
}

/// Why a seat change was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum OccupancyError {
    PlayerNotFound,
    /// A hidden player's vehicle would name an occupant nobody was shown.
    PlayerHidden,
    VehicleNotFound,
    PlayerNotAlive,
    NotStreamed,
    /// The vehicle is in another world scope than the player: an occupant always shares its vehicle's scope.
    OtherScope,
    InvalidSeat,
    SeatTaken,
    AlreadyInVehicle,
    /// Nobody gets into a wreck.
    VehicleWrecked,
    /// A player does not get into a locked vehicle on its own.
    VehicleLocked,
    /// Nor into a train off its rails, as in the game.
    TrainDerailed,
    TooFar,
    /// Cuffed hands do not drive: a cuffed player gets in as a passenger only.
    DriverCuffed,
}

/// The player jacked out (None if the seat was free) and the sends for the seat change.
pub(crate) type Jacked = (Option<u32>, Vec<Send>);

/// The vehicle and seat a player left and the sends telling everyone it was streamed to.
pub(crate) type Vacated = (u32, u8, Vec<Send>);

/// Why an RC was not handed to a player.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RemoteError {
    PlayerNotFound,
    VehicleNotFound,
    /// Only an RC model is driven remotely.
    NotRc,
    PlayerNotAlive,
    VehicleWrecked,
    OtherScope,
    /// Farther from the player than the RC range.
    TooFar,
    NotStreamed,
    /// The player sits in a vehicle: its body stands on foot while it drives an RC.
    InVehicle,
    /// Another player drives it.
    Taken,
    /// Locked: nobody takes it by the key.
    Locked,
    /// The player drives an RC already: the key takes another only after it lets go.
    Driving,
    /// The cuffs keep the player from driving.
    Cuffed,
    QueueFull,
}

impl Roster {
    /// The extras a new vehicle of `model` shows: picked at random by the rules of its game model, among the extras
    /// `model` itself has.
    pub(super) fn random_variant(&self, model: u16) -> VehicleVariant {
        let base = self.resource_vehicle_base(model).unwrap_or(model);
        let mut draw = |n: u32| {
            if n == 0 {
                0
            } else {
                getrandom::u32().unwrap_or_default() % n
            }
        };
        vehicle_models::random_variant(base, self.vehicle_extra_count(model), &mut draw)
    }

    /// Registers a server-owned vehicle in `scope` and streams it in to the players sharing that
    /// scope within stream distance. Returns the new id + the streaming sends. The caller validates the spec.
    pub(crate) fn add_vehicle(&mut self, spec: VehicleSpec, scope: WorldScope) -> (u32, Vec<Send>) {
        let id = self.next_vehicle_id;
        self.next_vehicle_id = self.next_vehicle_id.checked_add(1).unwrap_or(1);
        let base = self.resource_vehicle_base(spec.model).unwrap_or(spec.model);
        let variant = spec.variant.unwrap_or_else(|| self.random_variant(spec.model));
        // As the game's vehicle constructor: 0 ..= 14, never the dirtiest level.
        let dirt = spec
            .dirt
            .unwrap_or_else(|| (getrandom::u32().unwrap_or_default() % u32::from(MAX_VEHICLE_DIRT)) as u8);
        self.vehicles.push(Vehicle {
            id,
            model: base,
            look: spec.model,
            pos: spec.pos,
            heading: spec.heading,
            colors: spec.colors,
            variant,
            dirt,
            scope,
            occupants: [None; MAX_VEHICLE_SEATS],
            seats_rev: 0,
            syncer: None,
            spawn_pos: spec.pos,
            spawn_heading: spec.heading,
            respawn_delay: 0,
            idle: Idle::Untouched,
            actors_aboard: false,
            moved: false,
            rotated: false,
            health: VEHICLE_FULL_HEALTH,
            wrecked: false,
            drowned: false,
            epoch: 0,
            damage: VehicleDamageStatus::default(),
            engine: false,
            lights: false,
            locked: false,
            doors_open: 0,
            alarm: false,
            has_siren: vehicle_models::has_siren(base),
            siren: false,
            siren_rev: 0,
            damage_proof: spec.damage_proof,
            gravity: None,
            ghost: None,
            relay_seq: 0,
            health_rev: 0,
            damage_rev: 0,
            burning_since: None,
            rot: rotation_of_heading(spec.heading),
            move_speed: [0.0; 3],
            turn_speed: [0.0; 3],
            pose_rev: 0,
            frozen: false,
            mode_frozen: false,
            serviced: false,
            home: None,
            last_driver: None,
            towed_by: None,
            train: vehicle_models::is_train(base).then_some(Train {
                clockwise: spec.clockwise,
                spawn_clockwise: spec.clockwise,
                derailed: false,
                speed: 0.0,
                rerail_pending: false,
                rail: None,
                derailable: true,
                run: RailRun::default(),
                coast: None,
            }),
            remote: None,
            rc_detonation: true,
            winch: None,
            lifted_by: None,
            searchlight: false,
            part: 0,
            part_target: 0,
            part_slew: PartSlew::of_model(base, self.now),
            gear: 0,
            turret: [0.0; 2],
            gear_rev: 0,
            turret_rev: 0,
            part_rev: 0,
            tuning: VehicleTuning::default(),
            handling: VehicleHandling {
                values: HandlingValues::default(),
                model: self.model_handling(base),
            },
            mover: MoveCheck::new(spec.pos, self.now),
            clock: GameClock::new(self.now),
            hit_ledger: HitLedger::default(),
            path: PathSpeed::default(),
            frames_from: None,
            hit_owner: None,
            moved_at: None,
            nitro_level: 1.0,
            nitro_lit: None,
            nitro_refilled: None,
            hydraulics: 0,
            wheel_source: None,
            wheel_contact: None,
            slowing: None,
            pulled_up_until: None,
            light_until: None,
            sideways_until: None,
            flies_until: None,
            hops_until: None,
            flight_top: None,
        });
        (id, self.reconcile_streaming())
    }

    /// Removes a server-owned vehicle and streams it out of everyone who had it. None if no such id.
    pub(crate) fn remove_vehicle(&mut self, id: u32) -> Option<Vec<Send>> {
        let mut out = self.release_remote_vehicle(self.vehicle(id)?.id);
        out.extend(self.unhitch_all(id));
        out.extend(self.unlift_all(id));
        self.vehicles.remove(id)?;
        self.vehicle_poses.remove(&id);
        self.actors.forget_vehicle(id);
        self.world_weapons.forget_vehicle(id);
        self.effects.forget(Attach::Vehicle(id));
        self.world_elements.forget_vehicle(id);
        self.objects.forget_vehicle(id);
        self.colshapes.forget_vehicle(id);
        for c in self.clients.values_mut() {
            c.player.vehicle_seqs.remove(&id);
            c.player.vehicle_params.remove(&id);
            c.player.vehicle_gravity_changes.forget(id);
            c.flood.vehicle_frames.remove(&id);
        }
        out.extend(self.reconcile_streaming());
        Some(out)
    }

    /// The server state of vehicle `id` (readback), None if no such id.
    pub(crate) fn pickup_pose_rev(&self, id: u32) -> Option<u32> {
        self.pickups.iter().find(|p| p.id == id).map(|p| p.rev)
    }

    pub(crate) fn vehicle_pose_rev(&self, id: u32) -> Option<u16> {
        self.vehicles.get(id).map(|v| v.pose_rev)
    }

    pub(crate) fn vehicle(&self, id: u32) -> Option<Vehicle> {
        self.vehicles.get(id).copied()
    }

    /// The ids of every vehicle, oldest first.
    pub(crate) fn vehicle_ids(&self) -> Vec<u32> {
        self.vehicles.iter().map(|v| v.id).collect()
    }

    /// Where each vehicle stands, as (id, position, world scope), oldest first.
    pub(crate) fn vehicle_positions(&self) -> impl Iterator<Item = (u32, [f32; 3], WorldScope)> + '_ {
        self.vehicles.iter().map(|v| (v.id, v.pos, v.scope))
    }

    pub(super) fn player_alive(&self, id: u32) -> bool {
        self.clients.by_id(id).is_some_and(|c| c.player.is_alive())
    }

    /// What a frame of the player at `addr` needs from around it: its seat's vehicle, position and speed (m/s); and the
    /// carrier it names, if the server takes it (ADR 0128).
    pub(crate) fn movement_context(
        &self,
        addr: SocketAddr,
        seq: u32,
        frame: &Frame,
        now: Instant,
    ) -> (Option<([f32; 3], f32)>, Option<Carried>) {
        let Some(c) = self
            .clients
            .get(&addr)
            .filter(|c| c.player.is_spawned() && c.player.sync_seq_fresh(seq) && frame_plausible(frame))
        else {
            return (None, None);
        };
        let seat = self.vehicle_seat_of(c.player.id).and_then(|(id, _)| {
            let v = self.vehicles.get(id)?;
            Some((v.pos, v.path_speed(now)))
        });
        if seat.is_some() {
            return (seat, None);
        }
        let carried = frame
            .carrier
            .filter(|_| frame.alive && c.player.is_alive() && !c.player.frozen)
            .and_then(|carrier| self.carried(c, frame, carrier, now));
        (None, carried)
    }

    /// The carrier player `id` stands on, as its latest frame named it and the server took it (ADR 0128): none while it
    /// is not in the world on foot, frozen or on its way to a server move, or once that vehicle or object is gone or no
    /// longer shown to it.
    pub(crate) fn player_carrier(&self, id: u32) -> Option<Carrier> {
        let client = self.clients.by_id(id)?;
        let carrier = client.player.carrier?;
        let shown = match carrier.kind {
            CarrierKind::Vehicle { .. } => {
                self.vehicles.get(carrier.id).is_some() && client.player.streamed_vehicles.contains(&carrier.id)
            }
            CarrierKind::Object => self.objects.contains(carrier.id) && client.shown_objects.contains_key(&carrier.id),
        };
        let standing = client.player.in_world() && !client.player.frozen && !client.player.held_by_warp();
        (shown && standing && self.vehicle_seat_of(id).is_none()).then_some(carrier)
    }

    // Whether player `id` moves `v` itself with nobody at its wheel: it drives it remotely, or syncs it without an active
    // driver. Its own frames would set the speed it rides at. A train it syncs on its rails stays on them; one off them
    // goes where its frames take it, like a car.
    fn moves_itself(&self, v: &Vehicle, id: u32) -> bool {
        let on_rails = v.train.is_some_and(|t| !t.derailed);
        v.remote == Some(id) || (!on_rails && controls(v, id, self.driver_inactive(v.id)))
    }

    // Where `carrier` puts the body of client `c` and how fast it goes, if the server takes it: a carrier in the player's
    // scope and shown to it that the player does not move itself, the offset within the carrier's model, and the spot it
    // gives in the world and near the frame's position. A body gets onto a carrier by its own means: the frame that first
    // names it fits what the body may do without it.
    fn carried(&self, c: &Client, frame: &Frame, carrier: Carrier, now: Instant) -> Option<Carried> {
        if !carrier.offset_valid() {
            return None;
        }
        let offset = carrier.offset.iter().map(|o| o * o).sum::<f32>().sqrt();
        let (pos, speed, reach) = match carrier.kind {
            CarrierKind::Vehicle { carriage } => {
                let v = self.vehicles.get(carrier.id)?;
                if v.scope != c.player.scope
                    || !c.player.streamed_vehicles.contains(&carrier.id)
                    || self.moves_itself(v, c.player.id)
                {
                    return None;
                }
                let (pos, reach) = if carriage == 0 {
                    (
                        add(v.pos, rotate(unit_or_none(v.rot), carrier.offset)),
                        self.vehicle_reach(v),
                    )
                } else {
                    let train = v.train.as_ref().filter(|t| !t.derailed)?;
                    let rail = train.rail?;
                    let car = train_tracks::carriage_at(
                        rail.track,
                        rail.distance,
                        v.model,
                        carriage,
                        train.spawn_clockwise,
                        train.clockwise,
                    )?;
                    let reach = vehicle_models::reach(car.model)?;
                    (add(car.pos, along_car(car.forward, carrier.offset)), reach)
                };
                (pos, v.path_speed(now).min(CARRIER_MAX_SPEED), reach)
            }
            CarrierKind::Object => {
                let held = self
                    .objects
                    .carrier(carrier.id, offset, now.checked_sub(CARRIER_LAG).unwrap_or(now))?;
                let mut parents = ObjectParents::default();
                // The server moves objects in real time.
                let mut speed = held.speed.min(CARRIER_MAX_SPEED) / c.player.clock.speed().slowest;
                if let Some(id) = held.vehicle {
                    let v = self.vehicles.get(id).filter(|v| !self.moves_itself(v, c.player.id))?;
                    parents.vehicles.insert(id, ParentPlace::new(v.pos, v.scope, v.rot));
                    speed += v.path_speed(now).min(CARRIER_MAX_SPEED);
                }
                let place = self.objects.world_place(carrier.id, &parents, now)?;
                if place.scope != c.player.scope || !c.shown_objects.contains_key(&carrier.id) {
                    return None;
                }
                let pos = add(place.pos, rotate(place.rot, carrier.offset));
                (pos, speed, held.reach)
            }
        };
        let slack = CARRIER_SLACK + speed * CARRIER_LAG.as_secs_f32() * c.player.clock.speed().fastest;
        let fits = offset <= reach + CARRIER_MARGIN && within(pos, frame.pos, slack) && pos_in_world(pos);
        let boards = c
            .player
            .boarded
            .is_none_or(|b| b.kind != carrier.kind || b.id != carrier.id);
        (fits && (!boards || c.player.fits_on_its_own(frame, now))).then_some(Carried { carrier, pos, speed })
    }

    /// The vehicle and seat player `player_id` occupies, if any.
    /// The vehicle `player_id` drives — its (id, life) and position — if it is an intact aircraft that launches `weapon`.
    pub(crate) fn ordnance_vehicle(&self, player_id: u32, weapon: u32) -> Option<((u32, u8), [f32; 3])> {
        let (vehicle_id, seat) = self.vehicle_seat_of(player_id)?;
        let v = self.vehicles.get(vehicle_id)?;
        (seat == 0 && !v.wrecked && is_vehicle_ordnance(v.model, weapon)).then_some(((v.id, v.epoch), v.pos))
    }

    /// Whether the client at `addr` can lock onto vehicle `target` (id, life): that life, intact and streamed to it, so
    /// it is in its world.
    pub(crate) fn lock_target(&self, addr: SocketAddr, target: (u32, u8)) -> Option<(u32, u8)> {
        let c = self.clients.get(&addr)?;
        let v = self.vehicles.get(target.0).filter(|v| v.epoch == target.1)?;
        (!v.wrecked && c.player.streamed_vehicles.contains(&v.id)).then_some(target)
    }

    /// The model and position of vehicle `vehicle_id` if the player at `addr` drives it (at the wheel, or remotely: its
    /// RC) and it is intact.
    pub(crate) fn driven_vehicle(&self, addr: SocketAddr, vehicle_id: u32) -> Option<(u16, [f32; 3])> {
        let id = self.clients.get(&addr)?.player.id;
        let v = self.vehicles.get(vehicle_id)?;
        ((v.occupants[0] == Some(id) || v.remote == Some(id)) && !v.wrecked).then_some((v.model, v.pos))
    }

    /// The vehicle model, its position and the seat of the player at `addr`; None on foot.
    pub(crate) fn seat_at(&self, addr: SocketAddr) -> Option<(u16, [f32; 3], u8)> {
        let (vehicle_id, seat) = self.vehicle_seat_at(addr)?;
        let v = self.vehicles.get(vehicle_id)?;
        Some((v.model, v.pos, seat))
    }

    pub(crate) fn vehicle_seat_of(&self, player_id: u32) -> Option<(u32, u8)> {
        self.vehicles.seat_of(player_id)
    }

    /// The vehicle and seat of the player at `addr`; None on foot.
    pub(crate) fn vehicle_seat_at(&self, addr: SocketAddr) -> Option<(u32, u8)> {
        self.vehicle_seat_of(self.clients.get(&addr)?.player.id)
    }

    /// The wheels of vehicle `vehicle_id` on the ground (bits in `VehicleState.wheels` order) by its controller's latest
    /// frame. None without a wheeled vehicle or a reading that holds: one holds for `WHEEL_CONTACT_FRESH` while its source
    /// is current (`wheel_source_current`).
    pub(crate) fn wheels_on_ground(&self, vehicle_id: u32) -> Option<u8> {
        let v = self.vehicle(vehicle_id)?;
        let c = v.wheel_contact?;
        let fresh = self.now.saturating_duration_since(c.at) <= WHEEL_CONTACT_FRESH;
        (fresh && self.wheel_source_current(&v)).then_some(c.wheels)
    }

    // Whether the source of `v`'s wheel readings still controls it: the same connection, in the same role (pilot, or
    // syncer and RC driver), in the same life and since the gamemode's last transform.
    fn wheel_source_current(&self, v: &Vehicle) -> bool {
        let Some(s) = v.wheel_source else {
            return false;
        };
        let driver_inactive = self.driver_inactive(v.id);
        let pilot = v.occupants[0] == Some(s.player) && !driver_inactive;
        controls(v, s.player, driver_inactive)
            && pilot == s.pilot
            && self.player_token(s.player) == Some(s.token)
            && (s.epoch, s.pose_rev) == (v.epoch, v.pose_rev)
    }

    /// Forgets the wheel readings whose source no longer controls the vehicle: a controller that comes back (out of a
    /// pause, into the seat again) starts anew rather than bringing its old reading back.
    pub(super) fn drop_stale_wheel_sources(&mut self) {
        let stale: Vec<usize> = (0..self.vehicles.len())
            .filter(|&i| self.vehicles[i].wheel_source.is_some() && !self.wheel_source_current(&self.vehicles[i]))
            .collect();
        for i in stale {
            self.vehicles[i].wheel_source = None;
            self.vehicles[i].wheel_contact = None;
        }
    }

    /// Accepts a vehicle state from the driver (seat 0) or, without one, the syncer, for the current life and transform
    /// and if plausible. Position, rotation and speeds follow it unless the vehicle is frozen; its health only lowers the
    /// server's, never of a damage-proof vehicle, and only from a copy that took the gamemode's latest health set; a train
    /// derails from it only at the speed the game derails one. `state` leaves with the server's health and derail for the
    /// relay. Returns the next relay serial, everyone else it is streamed to and the `TrainState` sends of a derail it
    /// brought.
    pub(crate) fn accept_vehicle_frame(
        &mut self,
        player_id: u32,
        vehicle_id: u32,
        seq: u32,
        state: &mut VehicleState,
    ) -> Result<AcceptedVehicleFrame, VehicleFrameError> {
        let now = self.now;
        let strict_checks = self.strict_checks;
        let link_hold = self.vehicles.get(vehicle_id).and_then(|v| {
            let (parent, reach) = match (v.towed_by, v.lifted_by) {
                (Some(tractor), _) => (tractor, TOWED_REACH),
                (_, Some(helicopter)) => (helicopter, LIFTED_REACH),
                _ => return None,
            };
            Some((self.vehicles.get(parent)?.pos, reach))
        });
        let driver_inactive = self.driver_inactive(vehicle_id);
        let driver_bounds = self.driver_bounds(vehicle_id);
        let v = self
            .vehicles
            .get_mut(vehicle_id)
            .ok_or(VehicleFrameError::VehicleNotFound)?;
        if !controls(v, player_id, driver_inactive) {
            return Err(VehicleFrameError::NotController);
        }
        if state.epoch != v.epoch {
            return Err(VehicleFrameError::StaleEpoch);
        }
        if state.pose_rev != v.pose_rev {
            return Err(VehicleFrameError::StalePose);
        }
        if !vehicle_state_ok(state) {
            return Err(VehicleFrameError::Implausible);
        }
        // A train on its rails stands where its track puts it for the distance it reports, unless this frame derails it:
        // a derailed bit the server does not take frees no position from the track.
        let pilot = v.occupants[0] == Some(player_id) && !driver_inactive;
        let derail = v
            .train
            .is_some_and(|t| derail_taken(&t, state, pilot, v.clock.least(now)));
        if v.train.is_some_and(|t| !t.derailed && !derail)
            && !train_tracks::engine_at(state.track, state.rail)
                .is_some_and(|at| within(at, state.pos, train_tracks::ENGINE_REACH))
        {
            return Err(VehicleFrameError::Implausible);
        }
        let sender = self
            .clients
            .by_id_mut(player_id)
            .ok_or(VehicleFrameError::NotController)?;
        if let Some(&last) = sender.player.vehicle_seqs.get(&vehicle_id)
            && !seq_newer(seq, last)
        {
            return Err(VehicleFrameError::StaleSeq);
        }
        let known = sender
            .shown_elements
            .world_gravities(now)
            .map(|g| g.unwrap_or(DEFAULT_GRAVITY))
            .fold(f32::INFINITY, f32::min);
        v.note_game_speed(player_id, sender.shown_elements.game_speed(now), now);
        let earlier = sender.player.vehicle_gravity_changes.earlier(vehicle_id, now);
        let freedom = v.freedom(earlier, (known, sender.shown_elements.world_properties(now)), now);
        let coast_world = CoastWorld::of(known, &v.handling);
        let coast_now = v.clock.least(now);
        if let Some(coast) = v.train.as_mut().and_then(|t| t.coast.as_mut()) {
            coast.slow(&coast_world, coast_now);
        }
        let ceiling = sender.shown_elements.aircraft_ceiling(now);
        let rate = if pilot || v.remote == Some(player_id) {
            VEHICLE_FRAMES_DRIVEN
        } else {
            VEHICLE_FRAMES_SYNCED
        };
        let flood = &mut sender.flood;
        let budget = flood
            .vehicle_frames
            .entry(vehicle_id)
            .or_insert_with(|| RateLimit::jittered(rate, now));
        budget.retune(rate, now);
        if budget.left(now) < 1.0 || flood.vehicle_frames_total.left(now) < 1.0 {
            return Err(VehicleFrameError::Flood);
        }
        budget.spend(1.0);
        flood.vehicle_frames_total.spend(1.0);
        sender.player.vehicle_seqs.insert(vehicle_id, seq);
        // Before the movement check: the frame that derails a train is bound as every one after it, from where the train
        // was on its rails.
        if derail && let Some(t) = v.train.as_mut() {
            t.leave_rails(v.pos[2], coast_now);
        }
        // Past admission: the budget above is what bounds this scan of the world.
        let carrier = if strict_checks {
            self.vehicle_carrier(vehicle_id, state.pos, freedom, now)
        } else {
            0.0
        };
        let v = self
            .vehicles
            .get_mut(vehicle_id)
            .ok_or(VehicleFrameError::VehicleNotFound)?;
        let sender = self
            .clients
            .by_id_mut(player_id)
            .ok_or(VehicleFrameError::NotController)?;
        if v.frames_from != Some(player_id) {
            v.frames_from = Some(player_id);
            // A train the gamemode just set on its track stays held there for its new controller too.
            if !v.mover.warping() {
                v.mover
                    .hand_over(within_bounds(v.pos, driver_bounds), v.clock.moment(now));
            }
            v.path.clear();
            v.hit_ledger.reset();
        }
        let claimed = (state.pos, state.move_speed);
        // Its driver's world bounds hold it whoever syncs it, before the movement check reads the position.
        if let Some(bounds) = driver_bounds {
            hold_in_bounds(&mut state.pos, &mut state.move_speed, bounds);
        }
        // A frozen vehicle stays where the gamemode holds it, whatever its controller's copy shows.
        let mut suspicion = None;
        if v.frozen {
            (state.pos, state.rot) = (v.pos, v.rot);
            (state.move_speed, state.turn_speed) = ([0.0; 3], [0.0; 3]);
            v.mover.place(v.pos, v.clock.moment(now));
        } else if !strict_checks {
            v.mover.place(state.pos, v.clock.moment(now));
        } else {
            // Where it was as well: the movement check below may keep it out of the water it claims.
            let in_water = ceiling.is_some()
                && sender
                    .shown_elements
                    .sea_levels(SeaWitness::Frame, now)
                    .any(|sea| [v.pos, state.pos].iter().all(|&at| water::may_be_in_water(at, sea)));
            let bound = v
                .flight_bound(ceiling, freedom, state, in_water, now)
                .filter(|&top| state.pos[2] > top);
            if let Some(top) = bound {
                if state.pos[2] - top >= VEHICLE_SPEED_OVERRUN {
                    suspicion = Some((SuspicionClass::VehicleCeiling, state.pos[2], top));
                }
                state.pos[2] = top;
            }
            let limits = vehicle_limits(v, freedom, now);
            let moved = v.mover.step(state.pos, true, &limits, carrier, v.clock.moment(now));
            state.pos = moved.pos;
            let overrun = moved.overrun.max(moved.overrise);
            if moved.jump >= VEHICLE_TELEPORT_OVERRUN {
                suspicion = Some((SuspicionClass::VehicleTeleport, moved.jump, VEHICLE_TELEPORT_OVERRUN));
            } else if overrun >= VEHICLE_SPEED_OVERRUN {
                suspicion = Some((SuspicionClass::VehicleSpeed, overrun, VEHICLE_SPEED_OVERRUN));
            }
        }
        if let Some(coast) = v.train.as_mut().and_then(|t| t.coast.as_mut()) {
            coast.moved(state.pos[2], &coast_world);
            coast.pushed(carrier);
        }
        // What carries it holds it: a syncer's copy that drifts off goes no further than the link does.
        if let Some((parent, reach)) = link_hold {
            let held = within_reach(state.pos, parent, reach);
            if held != state.pos {
                state.pos = held;
                v.mover.place(held, v.clock.moment(now));
            }
        }
        // The wheels hold only with the motion they came with: a frame the server held, moved back or froze says nothing
        // about where the vehicle stands, nor does one taken before the sender's physics found the wheels in this life
        // and pose.
        v.wheel_source = Some(WheelSource {
            player: player_id,
            token: sender.conn.token,
            pilot,
            epoch: v.epoch,
            pose_rev: v.pose_rev,
        });
        let wheels = vehicle_models::wheel_count(v.model);
        let known = state.wheels & VEHICLE_WHEELS_KNOWN != 0;
        v.wheel_contact =
            (known && wheels > 0 && !v.frozen && claimed == (state.pos, state.move_speed)).then_some(WheelContact {
                wheels: state.wheels & ((1 << wheels) - 1),
                at: now,
            });
        // Read through `wheels_on_ground` only: the copies do not use them.
        state.wheels = 0;
        v.pos = state.pos;
        // A frozen vehicle's frame carries the server's own position back, which is not an origin before it moved.
        v.moved |= !v.frozen;
        v.path.push(state.pos, now);
        self.vehicle_poses.entry(vehicle_id).or_default().push(
            Pose {
                pos: state.pos,
                rot: state.rot,
            },
            now,
        );
        v.heading = heading_of_rotation(&state.rot);
        (v.rot, v.move_speed, v.turn_speed) = (state.rot, state.move_speed, state.turn_speed);
        if v.path_speed(now) >= RAM_MIN_SPEED {
            v.moved_at = Some(now);
        }
        // Each class reads its own controls: the rest of a frame is noise every receiver would carry on.
        if !vehicle_models::is_bike(v.model) {
            (state.lean, state.lean_angle) = (0.0, 0.0);
        }
        if !vehicle_models::is_bicycle(v.model) {
            (state.pedal, state.hop) = (0.0, 0.0);
        }
        if !vehicle_models::is_aircraft(v.model) {
            (state.yaw, state.pitch, state.roll, state.throttle, state.rotor) = (0.0, 0.0, 0.0, 0.0, 0.0);
        }
        state.flags &= VEHICLE_FLAGS_MASK;
        // A turret and a water cannon only on the models that have them; the water cannon is the vehicle's fire.
        if !vehicle_models::has_water_cannon(v.model) || sender.player.control_disabled(CONTROL_VEHICLE_FIRE) {
            state.flags &= !VEHICLE_FLAG_WATER_CANNON;
        }
        // The turret and the landing gear move under their pilot only (the game moves neither without one), from a copy
        // that took the gamemode's last command to them: a syncer's frame brings how far a commanded gear got, never where
        // it goes, nor a turret.
        if vehicle_models::has_turret(v.model) && pilot && state.turret_rev == v.turret_rev {
            v.turret = [state.turret_yaw, state.turret_pitch];
        }
        [state.turret_yaw, state.turret_pitch] = v.turret;
        if vehicle_models::has_landing_gear(v.model) && state.gear_rev == v.gear_rev {
            v.gear = if pilot {
                state.gear
            } else {
                v.gear & VEHICLE_GEAR_UP | state.gear & VEHICLE_GEAR_POSITION
            };
        }
        state.gear = v.gear;
        // Before it has moved the server holds a spawn point, not an origin: each copy holds the vehicle where it placed
        // it, so the relay carries no pose to apply, and no input that would drive a copy whose freeze is still on its way.
        if v.frozen && !v.moved {
            state.flags = state.flags & !(VEHICLE_FLAG_HANDBRAKE | VEHICLE_FLAG_HOP_JUMP) | VEHICLE_FLAG_HELD;
            (state.raw_steer, state.steer, state.gas, state.brake) = (0.0, 0.0, 0.0, 0.0);
            (state.lean, state.lean_angle, state.pedal, state.hop) = (0.0, 0.0, 0.0, 0.0);
            (state.yaw, state.pitch, state.roll, state.throttle) = (0.0, 0.0, 0.0, 0.0);
        }
        // The part moves under its pilot's input only (a boom also on a hitch made on any controller's copy), from a copy
        // that took the gamemode's last part command, a part with collision no faster than the game moves it: one held
        // back catches up with any later frame, a syncer's too.
        if (pilot || vehicle_models::has_boom(v.model)) && state.part_rev == v.part_rev {
            v.part_target = state.part.min(vehicle_max_part(v.model));
        }
        v.part = match v.part_slew.as_mut() {
            Some(slew) => slew.step(v.part, v.part_target, v.clock.most(now)),
            None => v.part_target,
        };
        state.part = v.part;
        // The searchlight is the pilot's switch: a syncer's frame carries the paused pilot's last one, and none without
        // a pilot (the light goes out then).
        if pilot && v.model == vehicle_models::POLICE_MAVERICK {
            v.searchlight = state.flags & VEHICLE_FLAG_SEARCHLIGHT != 0;
        } else if v.occupants[0].is_none() {
            v.searchlight = false;
        }
        state.flags &= !VEHICLE_FLAG_SEARCHLIGHT;
        if v.searchlight {
            state.flags |= VEHICLE_FLAG_SEARCHLIGHT;
        }
        // The siren is the pilot's switch (the horn) on a vehicle that has one, from a copy that took the gamemode's last
        // switch; a syncer's frame carries the server's.
        if !v.has_siren {
            v.siren = false;
        } else if pilot && state.siren_rev == v.siren_rev {
            // A switch past the pilot's allowance is left for a later frame.
            let on = state.flags & VEHICLE_FLAG_SIREN != 0;
            if on != v.siren && sender.flood.siren.allow(now) {
                v.siren = on;
            }
        }
        state.siren_rev = v.siren_rev;
        state.flags &= !VEHICLE_FLAG_SIREN;
        if v.siren {
            state.flags |= VEHICLE_FLAG_SIREN;
        }
        state.rope = if v.winch.is_some() {
            state.rope.min(VEHICLE_MAX_ROPE)
        } else {
            0.0
        };
        // A wreck lights no nitro and moves no hydraulics.
        let tuner = pilot && !v.wrecked;
        let tuned = accept_nitro(v, state, tuner, self.now).then_some(v.tuning);
        // The hydraulics move under their pilot only, on a vehicle with the part; a syncer's frame keeps where the pilot
        // left them, at rest.
        let hydraulics = v.tuning.components[vehicle_tuning::HYDRAULICS_KIND] != 0;
        if !hydraulics {
            v.hydraulics = 0;
        } else if tuner {
            v.hydraulics = state.hydraulics;
        }
        state.hydraulics = v.hydraulics;
        if !(hydraulics && tuner) {
            state.hydraulic_axes = [0, 0];
        }
        match v.train.as_mut() {
            Some(t) => {
                let placed = claimed == (state.pos, state.move_speed);
                accept_train_state(t, state, placed, coast_now);
            }
            None => {
                state.flags &= !VEHICLE_FLAG_DERAILED;
                (state.rail, state.rail_speed, state.track) = (0.0, 0.0, 0);
            }
        }
        let train_state = v.train;
        // A damage-proof vehicle loses nothing (ADR 0134): the relay carries the server's health.
        if !v.wrecked && !v.damage_proof && state.health_rev == v.health_rev && state.health < v.health {
            v.hit_ledger.lost(v.health - state.health, now);
            v.put_health(state.health, self.now);
        }
        state.health = v.health;
        state.health_rev = v.health_rev;
        v.relay_seq = v.relay_seq.wrapping_add(1);
        let relay_seq = v.relay_seq;
        let mut sends = match train_state {
            Some(t) if derail => self.train_state_to_streamed(vehicle_id, t, None),
            _ => Vec::new(),
        };
        if let Some((class, value, limit)) = suspicion {
            self.suspect(player_id, class, value, limit, now);
        }
        // A charge lit or the last one gone with the part: the driver's copy holds the count too.
        if let Some(tuning) = tuned {
            sends.extend(
                self.enqueue_to_vehicle_observers(vehicle_id, None, "vehicle tuning", |event_id| {
                    tuning.event(event_id, vehicle_id)
                }),
            );
        }
        Ok(AcceptedVehicleFrame {
            relay_seq,
            sends,
            derailed: derail,
        })
    }

    // The speed of what carries vehicle `id`, m a game second: asked only of a frame that does not fit the vehicle's own
    // limits, and of every one of a derailed train, whose coast takes the speed of a knock however short. Its tractor or helicopter, a vehicle whose hold or deck it is on, an object under it. Of the vehicles, only a
    // train on its rails is heavy enough to shove a derailed one along.
    pub(super) fn vehicle_carrier(&self, id: u32, claim: [f32; 3], freedom: Freedom, now: Instant) -> f32 {
        let Some(v) = self.vehicles.get(id) else {
            return 0.0;
        };
        let derailed = |v: &Vehicle| v.train.is_some_and(|t| t.derailed);
        let wreck = derailed(v);
        if !wreck
            && v.mover
                .fits(claim, &vehicle_limits(v, freedom, now), v.clock.moment(now))
        {
            return 0.0;
        }
        let vehicle = self
            .vehicles
            .iter()
            .filter(|o| {
                o.id != id
                    && (!wreck || o.train.is_some() && !derailed(o))
                    && o.scope == v.scope
                    && (Some(o.id) == v.towed_by
                        || Some(o.id) == v.lifted_by
                        || within(o.pos, v.pos, CARRIER_DECK_REACH))
            })
            .map(|o| o.path_speed(now))
            .fold(0.0, f32::max)
            // Two vehicles close to each other must not raise each other's limit without end.
            .min(AIRCRAFT_TOP_SPEED);
        let object = self
            .objects
            .moving_speed_near(v.pos, v.scope, CARRIER_OBJECT_REACH, now)
            // The server moves objects in real time.
            / v.clock.speed().slowest;
        vehicle.max(object)
    }

    // `TrainState` to everyone the train is streamed to. Critical: nothing repeats a train change.
    pub(super) fn train_state_to_streamed(&mut self, vehicle_id: u32, t: Train, speed: Option<f32>) -> Vec<Send> {
        self.enqueue_to_vehicle_observers(vehicle_id, None, "train state", |event_id| Outbound::TrainState {
            event_id,
            vehicle_id,
            clockwise: t.clockwise,
            derailed: t.derailed,
            derailable: t.derailable,
            speed,
        })
    }

    /// A vehicle blew up or drowned (`cause`): accepted once per life from its controller, an explosion only while it is
    /// not damage-proof; it becomes a wreck (health 0 after an explosion, last health after drowning) and everyone it is
    /// streamed to gets `VehicleDeath`, the reporter too.
    pub(crate) fn accept_vehicle_explode(
        &mut self,
        player_id: u32,
        vehicle_id: u32,
        epoch: u8,
        cause: u8,
        attacker: Option<(u32, u32)>,
    ) -> Result<VehicleExplosion, VehicleExplodeError> {
        if cause != VEHICLE_DEATH_EXPLODED && cause != VEHICLE_DEATH_DROWNED {
            return Err(VehicleExplodeError::UnknownCause);
        }
        if !self.player_alive(player_id) {
            return Err(VehicleExplodeError::NotController);
        }
        let driver_inactive = self.driver_inactive(vehicle_id);
        let vehicle_fire_off = self.player_control_disabled(player_id, CONTROL_VEHICLE_FIRE);
        // It drowned under a sea its client showed.
        let shown = self
            .clients
            .values()
            .find(|c| c.player.id == player_id)
            .map(|c| &c.shown_elements);
        let v = self
            .vehicles
            .get_mut(vehicle_id)
            .ok_or(VehicleExplodeError::VehicleNotFound)?;
        if epoch != v.epoch {
            return Err(VehicleExplodeError::StaleEpoch);
        }
        if v.wrecked {
            return Err(VehicleExplodeError::AlreadyWrecked);
        }
        if v.train.is_some() {
            return Err(VehicleExplodeError::Train);
        }
        if cause == VEHICLE_DEATH_EXPLODED && v.damage_proof {
            return Err(VehicleExplodeError::DamageProof);
        }
        if cause == VEHICLE_DEATH_DROWNED
            && !shown.is_some_and(|shown| {
                shown
                    .sea_levels(SeaWitness::Report, self.now)
                    .any(|sea| water::may_be_in_water(v.pos, sea))
            })
        {
            return Err(VehicleExplodeError::NotInWater);
        }
        if !controls(v, player_id, driver_inactive) {
            return Err(VehicleExplodeError::NotController);
        }
        if let Some(shown) = shown {
            v.note_game_speed(player_id, shown.game_speed(self.now), self.now);
        }
        let (pos, scope, occupants) = (v.pos, v.scope, v.occupants);
        let burning = v.health < VEHICLE_BURN_HEALTH;
        // An RC its driver blew up (the fire key, an RC Bandit's crash) goes at once and is the driver's kill. Without
        // vehicle fire only an RC Bandit's crash blows one up.
        let detonated = cause == VEHICLE_DEATH_EXPLODED
            && v.remote == Some(player_id)
            && v.rc_detonation
            && (!vehicle_fire_off || vehicle_models::detonates_on_contact(v.model));
        let now = self.now;
        // Otherwise the reporter cannot name itself: its own copy is the one that blew up.
        let killer = if detonated {
            self.player_token(player_id).map(|token| (player_id, token))
        } else {
            attacker.filter(|&(id, token)| {
                cause == VEHICLE_DEATH_EXPLODED
                    && id != player_id
                    && self.clients.values().any(|c| {
                        c.player.id == id
                            && c.conn.token == token
                            && c.player.combat.explains_vehicle_explosion(
                                vehicle_id,
                                epoch,
                                pos,
                                scope,
                                burning,
                                c.player.clock.least(now),
                            )
                    })
            })
        };
        let v = self
            .vehicles
            .get_mut(vehicle_id)
            .ok_or(VehicleExplodeError::VehicleNotFound)?;
        if cause == VEHICLE_DEATH_EXPLODED && !detonated && !v.may_blow_up(killer.is_some(), now) {
            return Err(VehicleExplodeError::NotBurnedOut);
        }
        v.wrecked = true;
        v.drowned = cause == VEHICLE_DEATH_DROWNED;
        if !v.drowned {
            v.health = 0.0;
        }
        if let Some(k) = killer {
            self.credit_vehicle_kill(k, pos, &occupants);
        }
        if cause == VEHICLE_DEATH_EXPLODED {
            self.doom_occupants(&occupants, killer, now);
        }
        // A wreck's tow link breaks (the game unhitches a wrecked trailer itself), its winch lets go, and nobody drives a
        // wrecked RC.
        let mut sends = self.unhitch_all(vehicle_id);
        sends.extend(self.unlift_all(vehicle_id));
        sends.extend(self.release_remote_vehicle(vehicle_id));
        self.vehicles.note_wreck(vehicle_id, now);
        // A client judges the death of the occupants by their protection when the death arrives (ADR 0133): it first gets
        // the traits of each occupant shown to it that changed since it last got them.
        let damage_rev = self.damage_rev;
        let riders: Vec<(u32, u32, PlayerTraits, bool)> = occupants
            .iter()
            .flatten()
            .filter_map(|&id| {
                let c = self.clients.by_id(id)?;
                Some((id, c.conn.token, c.player.traits(), c.player.traits_dirty))
            })
            .collect();
        for (&addr, c) in self.clients.iter_mut() {
            if !c.player.streamed_vehicles.contains(&vehicle_id) {
                continue;
            }
            for &(id, token, traits, changed) in &riders {
                if !c.player.streamed_players.contains(id) || !changed && !c.player.owed_traits.contains(id) {
                    continue;
                }
                let group = c.player.damage_group;
                if let Some(pkt) = c.reliable.enqueue_critical(now, |event_id| {
                    traits_packet(id, token, traits, group, damage_rev, event_id)
                }) {
                    c.player.owed_traits.remove(id);
                    sends.push(Send::one(addr, pkt));
                }
            }
            match c.reliable.enqueue_critical(now, |event_id| Outbound::VehicleDeath {
                event_id,
                vehicle_id,
                epoch,
                cause,
                killer,
            }) {
                Some(pkt) => sends.push(Send::one(addr, pkt)),
                None => {
                    warn!(from = %addr, "reliable lane overflowed - vehicle death not queued, the link is torn down")
                }
            }
        }
        Ok(VehicleExplosion {
            sends,
            killer: killer.map(|(id, _)| id),
        })
    }

    // The killer of a vehicle owns its blast and fire as a cause, and for a short window the death of everyone still
    // alive inside.
    pub(super) fn credit_vehicle_kill(&mut self, killer: (u32, u32), pos: [f32; 3], occupants: &[Option<u32>]) {
        let killer_group = self
            .clients
            .by_id(killer.0)
            .map_or(NO_DAMAGE_GROUP, |c| c.player.damage_group);
        for c in self.clients.values_mut() {
            if c.player.id == killer.0 {
                c.player.record_area_cause(WEAPON_EXPLOSION, pos, self.now);
            } else if occupants.contains(&Some(c.player.id))
                && c.player.is_alive()
                && !same_damage_group(killer_group, c.player.damage_group)
                && !c.player.damage_proof.refuses(DamageClass::Players)
            {
                let damage = LastDamage {
                    attacker: Some(killer),
                    actor: None,
                    world_weapon: None,
                    weapon: WEAPON_EXPLOSION,
                    body_part: 0,
                };
                c.player.vehicle_kill = Some((damage, self.now + VEHICLE_KILL_DEATH_WINDOW));
            }
        }
    }

    // Those inside a vehicle that blew up die of it, unless friendly fire spares them from its killer or they are protected
    // from its class: another player's when it has a killer, the environment's otherwise (ADR 0133).
    pub(super) fn doom_occupants(&mut self, occupants: &[Option<u32>], killer: Option<(u32, u32)>, now: Instant) {
        let killer_group = killer
            .and_then(|(id, _)| self.clients.by_id(id))
            .map_or(NO_DAMAGE_GROUP, |c| c.player.damage_group);
        for c in self.clients.values_mut() {
            let id = c.player.id;
            let by_player = killer.is_some_and(|(k, _)| k != id);
            let class = if by_player {
                DamageClass::Players
            } else {
                DamageClass::Environment
            };
            if !occupants.contains(&Some(id))
                || by_player && same_damage_group(killer_group, c.player.damage_group)
                || c.player.damage_proof.refuses(class)
            {
                continue;
            }
            let wait = c.death_wait();
            c.player.doom(now + wait, DEFAULT_DEATH_POSE);
        }
    }

    /// `player_id` got out of its vehicle: the killer of that vehicle no longer names it, unless the server already
    /// counted it dead. An exit after an accepted explosion spares nothing: a client answers the explosion faster than
    /// any window an honest exit in flight would need.
    pub(crate) fn clear_vehicle_kill(&mut self, player_id: u32) {
        if let Some(c) = self.clients.by_id_mut(player_id).filter(|c| c.player.doom.is_none()) {
            c.player.vehicle_kill = None;
        }
    }

    /// Notes every vehicle an accepted hitscan shot of `shooter` passed by: its explosion may be credited to the shooter.
    pub(crate) fn note_shot_vehicles(&mut self, shooter: SocketAddr, start: [f32; 3], end: [f32; 3]) {
        let Some(c) = self.clients.get_mut(&shooter) else {
            return;
        };
        let scope = c.player.scope;
        for v in self.vehicles.iter().filter(|v| {
            !v.wrecked
                && v.scope == scope
                && dist2_to_segment(v.pos, start, end) <= VEHICLE_HIT_RADIUS * VEHICLE_HIT_RADIUS
        }) {
            let at = c.player.clock.least(self.now);
            c.player.combat.record_vehicle_hit(v.id, v.epoch, at);
        }
    }

    /// Damage status from the controlling player, while not a wreck nor damage-proof, in range and from a copy that took
    /// the gamemode's latest damage set: it only adds damage to the stored status (shows carry it), and a change goes to
    /// everyone else.
    /// The flag says whether it changed.
    pub(crate) fn accept_vehicle_damage(
        &mut self,
        player_id: u32,
        vehicle_id: u32,
        epoch: u8,
        status: VehicleDamageStatus,
        damage_rev: u16,
    ) -> Result<(Vec<Send>, bool), VehicleDamageError> {
        if !self.player_alive(player_id) {
            return Err(VehicleDamageError::NotController);
        }
        let driver_inactive = self.driver_inactive(vehicle_id);
        let v = self
            .vehicles
            .get_mut(vehicle_id)
            .ok_or(VehicleDamageError::VehicleNotFound)?;
        if epoch != v.epoch {
            return Err(VehicleDamageError::StaleEpoch);
        }
        if v.wrecked {
            return Err(VehicleDamageError::Wrecked);
        }
        if !controls(v, player_id, driver_inactive) {
            return Err(VehicleDamageError::NotController);
        }
        if v.damage_proof {
            return Err(VehicleDamageError::DamageProof);
        }
        if !damage_status_ok(&status) {
            return Err(VehicleDamageError::Implausible);
        }
        if damage_rev != v.damage_rev {
            return Err(VehicleDamageError::StaleRev);
        }
        let status = merge_damage(&v.damage, &status);
        if status == v.damage {
            return Ok((Vec::new(), false));
        }
        v.damage = status;
        let damage_rev = v.damage_rev;
        let out = self.enqueue_to_vehicle_observers(vehicle_id, Some(player_id), "vehicle damage", |event_id| {
            Outbound::RemoteVehicleDamage {
                event_id,
                vehicle_id,
                epoch,
                status,
                damage_rev,
            }
        });
        Ok((out, true))
    }

    /// Applies one gamemode edit to vehicle `id` (its values in their wire ranges, the facade checks) and returns what
    /// its observers get: nothing when the edit changes nothing. A wreck takes none (`Wrecked`).
    pub(crate) fn edit_vehicle(&mut self, id: u32, edit: VehicleEdit) -> Result<Vec<Send>, VehicleEditError> {
        let now = self.now;
        let found = self.vehicles.get(id);
        let own = found.and_then(|v| self.resource_vehicle_tuning(v.look)).cloned();
        let handling = match edit {
            VehicleEdit::Handling(property, value) => found.map(|v| {
                let mut values = v.handling.values;
                values[property] = value;
                values
            }),
            VehicleEdit::HandlingProfile(values) => Some(values),
            _ => None,
        };
        let layers = match (handling, found) {
            (Some(_), Some(v)) => self.model_handling_layers(v.model),
            _ => Vec::new(),
        };
        // A player or an actor in the driver's seat.
        let driven = matches!(edit, VehicleEdit::Turret(_) | VehicleEdit::MovingPart(_)) && self.seat_taken(id, 0);
        let v = self.editable_vehicle(id)?;
        let shown = match edit {
            // These reach the tow links, the occupants and the streaming as well.
            VehicleEdit::Pose(pose) => return self.edit_pose(id, pose),
            VehicleEdit::TrainRail(distance, track) => return self.edit_train_rail(id, distance, track),
            VehicleEdit::Frozen(frozen) => return self.edit_frozen(id, frozen),
            VehicleEdit::Winch(winch) => return self.edit_winch(id, winch),
            VehicleEdit::Health(health) => Some(v.edit_health(health, now)),
            VehicleEdit::Damage(status) => Some(v.edit_damage(status)),
            VehicleEdit::Colors(colors) => v.edit_colors(colors),
            VehicleEdit::Variant(variant) => v.edit_variant(variant),
            VehicleEdit::Dirt(dirt) => v.edit_dirt(dirt),
            VehicleEdit::Param(param, on) => v.edit_param(param, on)?,
            VehicleEdit::HasSiren(has) => v.edit_has_siren(has)?,
            VehicleEdit::LandingGear(down) => v.edit_landing_gear(down)?,
            VehicleEdit::Turret(turret) => v.edit_turret(turret, driven)?,
            VehicleEdit::MovingPart(share) => v.edit_moving_part(share, driven)?,
            VehicleEdit::Handling(..) | VehicleEdit::HandlingProfile(_) => {
                v.edit_handling(handling.expect("found the vehicle"), &layers, now)?
            }
            VehicleEdit::Tuning(edit) => v.edit_tuning(edit, own.as_deref())?,
            VehicleEdit::Train(edit) => v.edit_train(edit, now)?,
            VehicleEdit::DamageProof(proof) => v.edit_damage_proof(proof, now),
            VehicleEdit::Gravity(gravity) => v.edit_gravity(gravity)?,
        };
        let v = *v;
        Ok(shown.map_or_else(Vec::new, |shown| self.show_edit(&v, shown)))
    }

    // What the observers of `v`, just edited, get for the change.
    pub(super) fn show_edit(&mut self, v: &Vehicle, shown: EditShown) -> Vec<Send> {
        let id = v.id;
        match shown {
            EditShown::Params { doors_set } => self.send_vehicle_params(id, None, doors_set),
            EditShown::DamageProof { on } => {
                // The flag first: a copy holds it before it takes the health and damage that come with it.
                let mut out = self.send_params_noting(id, None, 0, !on);
                if on {
                    out.extend(self.show_edit(v, EditShown::Health));
                    out.extend(self.show_edit(v, EditShown::Damage));
                }
                // An RC's detonation follows the flag; a detonation its driver made before it heard of the flag is
                // refused, and this packet hands the RC back.
                if let (Some(driver), true) = (v.remote, v.rc_detonation) {
                    let now = self.now;
                    self.send_remote(driver, Some(id), v.rc_detonates(), now, &mut out);
                }
                out
            }
            EditShown::Health => {
                self.enqueue_to_vehicle_observers(id, None, "vehicle health", |event_id| Outbound::VehicleHealth {
                    event_id,
                    vehicle_id: id,
                    epoch: v.epoch,
                    health: v.health,
                    health_rev: v.health_rev,
                })
            }
            EditShown::Damage => self.enqueue_to_vehicle_observers(id, None, "vehicle damage", |event_id| {
                Outbound::RemoteVehicleDamage {
                    event_id,
                    vehicle_id: id,
                    epoch: v.epoch,
                    status: v.damage,
                    damage_rev: v.damage_rev,
                }
            }),
            EditShown::Colors => {
                self.enqueue_to_vehicle_observers(id, None, "vehicle colors", |event_id| Outbound::VehicleColors {
                    event_id,
                    vehicle_id: id,
                    colors: v.colors,
                })
            }
            EditShown::Gravity { before } => self.send_vehicle_gravity(v, before),
            EditShown::Dirt => {
                self.enqueue_to_vehicle_observers(id, None, "vehicle dirt", |event_id| Outbound::VehicleDirt {
                    event_id,
                    vehicle_id: id,
                    dirt: v.dirt,
                })
            }
            EditShown::Tuning => {
                self.enqueue_to_vehicle_observers(id, None, "vehicle tuning", |event_id| v.tuning.event(event_id, id))
            }
            EditShown::Train { speed } => match v.train {
                Some(t) => self.train_state_to_streamed(id, t, speed),
                None => Vec::new(),
            },
            EditShown::Handling => self
                .enqueue_to_vehicle_observers(id, None, "vehicle handling", |event_id| v.handling.event(event_id, id)),
            // As after a model change (ADR 0105): the new copy takes the tuning and handling afresh.
            EditShown::Look => self.show_again(v, true),
            EditShown::MovingParts => self.enqueue_to_vehicle_observers(id, None, "vehicle moving parts", |event_id| {
                Outbound::VehicleMovingParts {
                    event_id,
                    vehicle_id: id,
                    relay_seq: v.relay_seq,
                    gear: v.gear,
                    turret: v.turret,
                    part: v.part,
                    gear_rev: v.gear_rev,
                    turret_rev: v.turret_rev,
                    part_rev: v.part_rev,
                }
            }),
        }
    }

    // Vehicle `id`, which `edit_vehicle` found editable.
    pub(super) fn edited(&mut self, id: u32) -> &mut Vehicle {
        self.vehicles.get_mut(id).expect("edit_vehicle checked it")
    }

    // A move: each field of `pose` goes on every copy it is streamed to, its controller's too, whose frames from before
    // its copy took it are dropped (`pose_rev`). A new position or rotation lets go of its tow links and winch first; its
    // occupants move with it, it stops there, and its streaming follows. A frozen vehicle takes no speeds and is held at
    // its new position and rotation.
    fn edit_pose(&mut self, id: u32, pose: VehiclePose) -> Result<Vec<Send>, VehicleEditError> {
        let now = self.now;
        let v = self.edited(id);
        if v.train.is_some() {
            return Err(VehicleEditError::Train);
        }
        if v.frozen && (pose.move_speed.is_some() || pose.turn_speed.is_some()) {
            return Err(VehicleEditError::Frozen);
        }
        let placed = pose.pos.is_some() || pose.rot.is_some();
        let mut out = if placed { self.unlink(id) } else { Vec::new() };
        let driver_bounds = self.driver_bounds(id);
        let v = self.vehicles.get_mut(id).expect("checked above");
        let mut flags = 0;
        if let Some(pos) = pose.pos {
            // A copy moved to a new position stops there; past its driver's world bounds, the driver's client moves it to
            // the edge.
            v.pos = pos;
            v.moved = true;
            v.mover
                .place(within_bounds(pos, driver_bounds), v.clock.moment(self.now));
            v.path.clear();
            v.flight_top = None;
            (v.move_speed, v.turn_speed) = ([0.0; 3], [0.0; 3]);
            flags |= VEHICLE_TRANSFORM_POS;
        }
        if let Some(rot) = pose.rot {
            v.rot = rot;
            v.rotated = true;
            v.heading = heading_of_rotation(&rot);
            flags |= VEHICLE_TRANSFORM_ROT;
        }
        if let Some(move_speed) = pose.move_speed {
            v.move_speed = move_speed;
            let speed = move_speed.iter().map(|c| c * c).sum::<f32>().sqrt() * STEPS_PER_SECOND;
            v.mover.kick(speed, v.clock.moment(self.now));
            v.flight_top = Some(FlightTop::of(
                v.pos[2],
                move_speed[2] * STEPS_PER_SECOND,
                v.clock.least(self.now),
            ));
            flags |= VEHICLE_TRANSFORM_MOVE;
        }
        if let Some(turn_speed) = pose.turn_speed {
            v.turn_speed = turn_speed;
            flags |= VEHICLE_TRANSFORM_TURN;
        }
        v.pose_rev = v.pose_rev.wrapping_add(1);
        let v = *v;
        if placed {
            self.restart_vehicle_path(&v);
        }
        if pose.pos.is_some() {
            // Where its occupants are until their next frames: streaming around them follows the vehicle.
            for c in self.clients.values_mut() {
                if v.occupants.contains(&Some(c.player.id)) {
                    c.player.warp_to(v.pos, now);
                }
            }
        }
        out.extend(
            self.enqueue_to_vehicle_observers(id, None, "vehicle transform", |event_id| {
                v.transform_event(event_id, flags)
            }),
        );
        if pose.pos.is_some() {
            out.extend(self.reconcile_streaming());
        }
        Ok(out)
    }

    // A place on its track, as a move: every copy puts the train there at rest, its controller's too, whose frames from
    // before its copy took it are dropped (`pose_rev`). The server moves it to where the track puts its engine and, as
    // for a teleport, holds it there until a frame shows it there; its occupants move with it and its streaming
    // follows.
    fn edit_train_rail(&mut self, id: u32, distance: f32, track: Option<u8>) -> Result<Vec<Send>, VehicleEditError> {
        let now = self.now;
        let driver_bounds = self.driver_bounds(id);
        let v = self.edited(id);
        let t = v.train.as_mut().ok_or(VehicleEditError::NotTrain)?;
        if t.derailed {
            return Err(VehicleEditError::Derailed);
        }
        let track = track
            .or(t.rail.map(|r| r.track))
            .ok_or(VehicleEditError::TrackUnknown)?;
        let length = train_tracks::length(track).expect("the facade checks the track");
        let distance = distance.rem_euclid(length);
        let pos = train_tracks::engine_at(track, distance).expect("the facade checks the track");
        t.stand();
        t.rail = Some(RailPlace { distance, track });
        v.pos = pos;
        v.moved = true;
        v.mover.warp(within_bounds(pos, driver_bounds), v.clock.moment(now));
        v.path.clear();
        (v.move_speed, v.turn_speed) = ([0.0; 3], [0.0; 3]);
        v.pose_rev = v.pose_rev.wrapping_add(1);
        let v = *v;
        self.restart_vehicle_path(&v);
        for c in self.clients.values_mut() {
            if v.occupants.contains(&Some(c.player.id)) {
                c.player.warp_to(pos, now);
            }
        }
        let mut out = self.enqueue_to_vehicle_observers(id, None, "train place", |event_id| {
            v.transform_event(event_id, VEHICLE_TRANSFORM_RAIL)
        });
        out.extend(self.reconcile_streaming());
        Ok(out)
    }

    // A hold: every copy held still where the server has it, or let go; a frozen driver keeps holding it
    // (`sync_vehicle_holds`). A freeze lets go of its tow links and winch first. Like a move, it drops its controller's
    // frames from before.
    fn edit_frozen(&mut self, id: u32, frozen: bool) -> Result<Vec<Send>, VehicleEditError> {
        let v = self.edited(id);
        if v.train.is_some() {
            return Err(VehicleEditError::Train);
        }
        v.mode_frozen = frozen;
        Ok(self.sync_vehicle_holds())
    }

    /// Brings every vehicle to whether it should be held: by the gamemode, by a shop or by a frozen driver. Runs with every
    /// streaming pass, which follows every change of seat, so no way out of a seat leaves a vehicle held. A train is not
    /// held.
    pub(super) fn sync_vehicle_holds(&mut self) -> Vec<Send> {
        let mut frozen = [false; MAX_PLAYERS];
        for c in self.clients.values().filter(|c| c.player.frozen) {
            frozen[c.player.id as usize] = true;
        }
        let changed: Vec<(u32, bool)> = self
            .vehicles
            .iter()
            .filter(|v| v.train.is_none())
            .map(|v| {
                let by_driver = v.occupants[0].is_some_and(|d| frozen[d as usize]);
                (v, v.mode_frozen || v.serviced || v.home.is_some() || by_driver)
            })
            .filter(|(v, want)| v.frozen != *want)
            .map(|(v, want)| (v.id, want))
            .collect();
        changed
            .into_iter()
            .flat_map(|(id, want)| self.apply_vehicle_hold(id, want))
            .collect()
    }

    pub(super) fn apply_vehicle_hold(&mut self, id: u32, frozen: bool) -> Vec<Send> {
        let mut out = if frozen { self.unlink(id) } else { Vec::new() };
        let v = self.vehicles.get_mut(id).expect("checked by the caller");
        v.frozen = frozen;
        v.flight_top = None;
        if frozen {
            (v.move_speed, v.turn_speed) = ([0.0; 3], [0.0; 3]);
            v.hit_ledger.reset();
        }
        v.pose_rev = v.pose_rev.wrapping_add(1);
        let v = *v;
        // Held, it stands; let go, it starts from rest where it was held: the path before either leads nowhere.
        self.restart_vehicle_path(&v);
        out.extend(
            self.enqueue_to_vehicle_observers(id, None, "vehicle freeze", |event_id| v.transform_event(event_id, 0)),
        );
        out
    }

    // The path of `v` starts again at where it stands: a shot is judged against there until its next frames, which no
    // frame from before can carry on.
    pub(super) fn restart_vehicle_path(&mut self, v: &Vehicle) {
        let history = self.vehicle_poses.entry(v.id).or_default();
        history.restart(self.now);
        history.push(Pose { pos: v.pos, rot: v.rot }, self.now);
    }

    // Lets go of the tow links and the winch of `id` at both ends.
    pub(super) fn unlink(&mut self, id: u32) -> Vec<Send> {
        let mut out = self.unhitch_all(id);
        out.extend(self.unlift_all(id));
        out
    }

    /// Sets the params of vehicle `vehicle_id` for player `player_id` alone (its own lock, None = the vehicle's; the
    /// objective marker). It gets `VehicleParams` if the vehicle is streamed to it and they changed. A respawn of the
    /// vehicle clears them, as does the player's leave.
    pub(crate) fn set_player_vehicle_params(
        &mut self,
        vehicle_id: u32,
        player_id: u32,
        params: PlayerVehicleParams,
    ) -> Result<Vec<Send>, PlayerVehicleParamsError> {
        if self.vehicle(vehicle_id).is_none() {
            return Err(PlayerVehicleParamsError::VehicleNotFound);
        }
        let c = self
            .clients
            .by_id_mut(player_id)
            .ok_or(PlayerVehicleParamsError::PlayerNotFound)?;
        let old = c.player.vehicle_params.get(&vehicle_id).copied().unwrap_or_default();
        if old == params {
            return Ok(Vec::new());
        }
        if params == PlayerVehicleParams::default() {
            c.player.vehicle_params.remove(&vehicle_id);
        } else {
            c.player.vehicle_params.insert(vehicle_id, params);
        }
        Ok(self.send_vehicle_params(vehicle_id, Some(player_id), 0))
    }

    /// The params of vehicle `vehicle_id` for player `player_id` alone (default when it has none or is unknown).
    pub(crate) fn player_vehicle_params(&self, vehicle_id: u32, player_id: u32) -> PlayerVehicleParams {
        self.clients
            .by_id(player_id)
            .and_then(|c| c.player.vehicle_params.get(&vehicle_id).copied())
            .unwrap_or_default()
    }

    /// Queues `VehicleParams` of vehicle `vehicle_id` (whole state; `doors_set` just moved) to everyone it is streamed to,
    /// or to player `only`, each with its own lock and objective marker. Critical, like `enqueue_to_vehicle_observers`.
    pub(super) fn send_vehicle_params(&mut self, vehicle_id: u32, only: Option<u32>, doors_set: u8) -> Vec<Send> {
        self.send_params_noting(vehicle_id, only, doors_set, false)
    }

    // The gravity of `v` to everyone it is streamed to; each recipient notes what the one `before` let it do until it
    // takes the new one, for the movement check of the vehicle it may control.
    fn send_vehicle_gravity(&mut self, v: &Vehicle, before: Pull) -> Vec<Send> {
        let now = self.now;
        let mut out = Vec::new();
        for addr in self.vehicle_viewers(v.id, None) {
            let Some(c) = self.clients.get_mut(&addr) else {
                continue;
            };
            let mut event = 0;
            match c.reliable.enqueue_critical(now, |event_id| {
                event = event_id;
                vehicle_gravity_event(event_id, v)
            }) {
                Some(pkt) => {
                    c.player.vehicle_gravity_changes.note(v.id, event, before, now);
                    out.push(Send::one(addr, pkt));
                }
                None => {
                    warn!(from = %addr, "reliable lane overflowed - vehicle gravity not queued, the link is torn down")
                }
            }
        }
        out
    }

    // `send_vehicle_params`; with `proof_removed`, each recipient notes the event that removed the vehicle's
    // damage-proofing, for the `vehicle_god_mode` detector (ADR 0134).
    fn send_params_noting(
        &mut self,
        vehicle_id: u32,
        only: Option<u32>,
        doors_set: u8,
        proof_removed: bool,
    ) -> Vec<Send> {
        let Some(v) = self.vehicle(vehicle_id) else {
            return Vec::new();
        };
        let now = self.now;
        let mut out = Vec::new();
        for (&addr, c) in self.clients.iter_mut() {
            if only.is_some_and(|id| id != c.player.id) || !c.player.streamed_vehicles.contains(&vehicle_id) {
                continue;
            }
            let params = v.param_bits(c.player.vehicle_params.get(&vehicle_id));
            let mut event = 0;
            match c.reliable.enqueue_critical(now, |event_id| {
                event = event_id;
                Outbound::VehicleParams {
                    event_id,
                    vehicle_id,
                    params,
                    doors: v.doors_open,
                    doors_set,
                    siren_rev: v.siren_rev,
                }
            }) {
                Some(pkt) => {
                    if proof_removed {
                        c.player.vehicle_proof_removals.note(vehicle_id, event);
                    }
                    out.push(Send::one(addr, pkt));
                }
                None => {
                    warn!(from = %addr, "reliable lane overflowed - vehicle params not queued, the link is torn down")
                }
            }
        }
        out
    }

    /// `player_id` asks to switch the engine or lights of `vehicle_id`. Valid from its driver while it is not a wreck;
    /// nothing changes here — the gamemode may still refuse (`vehicle_control`).
    pub(crate) fn accept_vehicle_control(
        &self,
        player_id: u32,
        vehicle_id: u32,
        control: u8,
    ) -> Result<VehicleParam, VehicleControlError> {
        let v = self.vehicle(vehicle_id).ok_or(VehicleControlError::VehicleNotFound)?;
        if v.occupants[0] != Some(player_id) {
            return Err(VehicleControlError::NotDriver);
        }
        if v.wrecked {
            return Err(VehicleControlError::Wrecked);
        }
        match control {
            VEHICLE_CONTROL_ENGINE => Ok(VehicleParam::Engine),
            VEHICLE_CONTROL_LIGHTS => Ok(VehicleParam::Lights),
            VEHICLE_CONTROL_LOCK => Err(VehicleControlError::ServerOwned),
            _ => Err(VehicleControlError::UnknownControl),
        }
    }

    /// Vehicle `id` for a gamemode change — it must exist and not be a wreck.
    pub(super) fn editable_vehicle(&mut self, id: u32) -> Result<&mut Vehicle, VehicleEditError> {
        let v = self.vehicles.get_mut(id).ok_or(VehicleEditError::VehicleNotFound)?;
        if v.wrecked {
            return Err(VehicleEditError::Wrecked);
        }
        Ok(v)
    }

    /// Queues `make(event_id)` on the reliable lane of everyone `vehicle_id` is streamed to, except player `skip`.
    /// Critical: a vehicle already shown gets no later snapshot of its state, so a lost change would stay lost.
    pub(super) fn enqueue_to_vehicle_observers(
        &mut self,
        vehicle_id: u32,
        skip: Option<u32>,
        what: &str,
        make: impl Fn(u32) -> Outbound,
    ) -> Vec<Send> {
        let now = self.now;
        let mut out = Vec::new();
        for addr in self.vehicle_viewers(vehicle_id, skip) {
            let Some(c) = self.clients.get_mut(&addr) else {
                continue;
            };
            match c.reliable.enqueue_critical(now, &make) {
                Some(pkt) => out.push(Send::one(addr, pkt)),
                None => warn!(from = %addr, "reliable lane overflowed - {what} not queued, the link is torn down"),
            }
        }
        out
    }

    /// Respawns every vehicle that has stood idle for its respawn delay, with one streaming pass for all of them.
    pub(super) fn respawn_idle_vehicles(&mut self) -> Vec<Send> {
        let mut out = Vec::new();
        let mut respawned = false;
        while let Some(id) = self.vehicles.pop_idle_due(self.now) {
            out.extend(self.respawn_unstreamed(id).unwrap_or_default());
            respawned = true;
        }
        if respawned {
            out.extend(self.reconcile_streaming());
        }
        out
    }

    /// Gives vehicle `id` a respawn delay of `seconds` (0: none). None if no such id.
    pub(crate) fn set_vehicle_respawn_delay(&mut self, id: u32, seconds: u32) -> Option<()> {
        self.vehicles.get(id)?;
        self.vehicles.set_respawn_delay(id, seconds);
        Some(())
    }

    /// Makes `pos` and `heading` where a respawn puts vehicle `id`; the vehicle stays where it is. None if no such id.
    pub(crate) fn set_vehicle_respawn_point(&mut self, id: u32, pos: [f32; 3], heading: f32) -> Option<()> {
        let v = self.vehicles.get_mut(id)?;
        (v.spawn_pos, v.spawn_heading) = (pos, heading);
        Some(())
    }

    /// Puts vehicle `id` back to its spawn point as a new vehicle — everyone seated is taken out,
    /// health is full, it is no longer a wreck and its epoch moves on — and shows it again to everyone it is streamed
    /// to. None if no such id.
    pub(crate) fn respawn_vehicle(&mut self, id: u32) -> Option<Vec<Send>> {
        let mut out = self.respawn_unstreamed(id)?;
        // The spawn point may be out of range for some of them and in range for others.
        out.extend(self.reconcile_streaming());
        Some(out)
    }

    // `respawn_vehicle` without the streaming pass (the caller makes one).
    fn respawn_unstreamed(&mut self, id: u32) -> Option<Vec<Send>> {
        let seated: Vec<u32> = self.vehicle(id)?.occupants.iter().flatten().copied().collect();
        // A new life starts unhitched and off any winch where it spawned, and nobody drives it remotely.
        let mut out = self.release_remote_vehicle(id);
        out.extend(self.unhitch_all(id));
        out.extend(self.unlift_all(id));
        for player_id in seated {
            if let Some((_, _, exit)) = self.vacate_player(player_id) {
                out.extend(exit);
            }
        }
        self.vehicle_poses.remove(&id);
        let v = self.vehicles.get_mut(id)?;
        // Nobody moves the new life, and the show below resets the mode its viewers know.
        v.ghost = None;
        // It starts where it was created, not in the shop the last life ended in.
        if let Some(home) = v.home.take() {
            v.scope = home;
        }
        // Nor is it the one a garage works on.
        v.serviced = false;
        v.pos = v.spawn_pos;
        v.moved = false;
        v.rotated = false;
        v.mover.place(v.spawn_pos, v.clock.moment(self.now));
        v.path.clear();
        v.hit_ledger.reset();
        v.heading = v.spawn_heading;
        v.health = VEHICLE_FULL_HEALTH;
        // A new life starts at rest: nothing left to slow down from, no climb under way.
        v.slowing = None;
        (v.pulled_up_until, v.light_until, v.sideways_until) = (None, None, None);
        (v.flies_until, v.hops_until) = (None, None);
        v.flight_top = None;
        v.burning_since = None;
        v.rot = rotation_of_heading(v.spawn_heading);
        v.move_speed = [0.0; 3];
        v.turn_speed = [0.0; 3];
        v.wrecked = false;
        v.drowned = false;
        v.damage = VehicleDamageStatus::default();
        // A new life starts with the default params: whoever locked the old one may be gone, so a lock that outlived
        // it would shut everyone out until the gamemode lifts it.
        v.engine = false;
        v.lights = false;
        v.locked = false;
        v.doors_open = 0;
        v.alarm = false;
        v.siren = false;
        v.winch = None;
        v.searchlight = false;
        v.part = 0;
        v.part_target = 0;
        v.part_slew = PartSlew::of_model(v.model, v.clock.most(self.now));
        v.gear = 0;
        v.turret = [0.0; 2];
        v.tuning.nitro = vehicle_tuning::nitro_charges(v.tuning.components[vehicle_tuning::NITRO_KIND]);
        v.nitro_level = 1.0;
        v.nitro_lit = None;
        v.nitro_refilled = None;
        v.hydraulics = 0;
        // A new train starts on its rails at rest, facing as it spawned, at the track point nearest its spawn.
        if let Some(t) = v.train.as_mut() {
            *t = Train {
                clockwise: t.spawn_clockwise,
                derailed: false,
                speed: 0.0,
                rerail_pending: false,
                rail: None,
                run: RailRun::default(),
                coast: None,
                ..*t
            };
        }
        v.epoch = v.epoch.wrapping_add(1);
        // Taking its occupants out above started an idle count: the new life starts untouched, or in use while an actor
        // stays aboard.
        self.vehicles.note_respawn(id);
        let v = *self.vehicles.get(id)?;
        // So are the params of a player's own (lock, objective marker).
        for c in self.clients.values_mut() {
            c.player.vehicle_params.remove(&id);
            // Only a frame of the new life counts from now on, and its client took every earlier gravity before the show.
            c.player.vehicle_gravity_changes.forget(id);
        }
        // The new copy is created bare; its tuning and freeze (kept by the respawn) follow the show.
        out.extend(self.show_again(&v, false));
        self.events.push(self.now, GameEvent::VehicleRespawn(VehicleId(id)));
        Some(out)
    }

    /// Shows vehicle `v` again to everyone it is streamed to, as a new life (a respawn) or as another model (ADR 0105);
    /// `new_looks`: the copy held another model, so its tuning and handling follow even when they are the game's own.
    /// A client whose queue has no room keeps the copy it holds until a later reconcile shows `v` or hides it.
    pub(super) fn show_again(&mut self, v: &Vehicle, new_looks: bool) -> Vec<Send> {
        let now = self.now;
        let mut out = Vec::new();
        for (&addr, c) in self.clients.iter_mut() {
            if !c.player.streamed_vehicles.contains(&v.id) {
                continue;
            }
            let mine = c.player.vehicle_params.get(&v.id).copied();
            match c
                .reliable
                .enqueue(now, |event_id| vehicle_event(event_id, *v, mine.as_ref()))
            {
                Some(pkt) => {
                    c.player.owed_shows.remove(&v.id);
                    out.push(Send::one(addr, pkt));
                }
                None => {
                    c.player.owed_shows.insert(v.id);
                    warn!(from = %addr, "reliable tx queue full - vehicle show delayed for this recipient");
                    continue;
                }
            }
            enqueue_after_show(&mut c.reliable, now, addr, v, new_looks, &mut out);
        }
        out
    }

    /// Whether a player or an actor sits in `seat` of vehicle `vehicle_id`.
    pub(crate) fn seat_taken(&self, vehicle_id: u32, seat: u8) -> bool {
        self.vehicle_occupant(vehicle_id, seat).is_some() || self.actors.in_seat(vehicle_id, seat).is_some()
    }

    /// Who sits in `seat` of vehicle `vehicle_id`. None for an empty seat or an unknown vehicle.
    pub(crate) fn vehicle_occupant(&self, vehicle_id: u32, seat: u8) -> Option<u32> {
        self.vehicle(vehicle_id)?
            .occupants
            .get(usize::from(seat))
            .copied()
            .flatten()
    }

    /// Seats a player and tells everyone the vehicle is streamed to (`kind` enter or warp). The seat must exist and be free,
    /// the player alive and not in another vehicle. `require_streamed` (a player request) requires the vehicle to be streamed
    /// to the player; a server warp streams it instead. `move_seated` (warp) moves a seated player only once everything else
    /// validated; its own seat is a no-op.
    pub(crate) fn seat_player(
        &mut self,
        player_id: u32,
        vehicle_id: u32,
        seat: u8,
        kind: u8,
        require_streamed: bool,
        move_seated: bool,
    ) -> Result<Vec<Send>, OccupancyError> {
        let now = self.now;
        let (token, current) = self.check_entry(player_id, vehicle_id, seat, require_streamed)?;
        if move_seated && current == Some((vehicle_id, seat)) {
            return Ok(Vec::new());
        }
        if self.seat_taken(vehicle_id, seat) {
            return Err(OccupancyError::SeatTaken);
        }
        // A seated body drives no RC (the gamemode's put_player_in_vehicle).
        let mut out = self.release_remote_vehicle_of(player_id);
        if current.is_some() {
            if !move_seated {
                return Err(OccupancyError::AlreadyInVehicle);
            }
            if let Some((_, _, exit)) = self.vacate_player(player_id) {
                out.extend(exit);
            }
        }
        self.vehicles.set_occupant(vehicle_id, seat, Some(player_id), self.now);
        if let Some(c) = self.clients.by_id_mut(player_id) {
            c.player.take_seat(seat);
            c.player.input.settle();
        }
        let v = self.vehicles.get_mut(vehicle_id).expect("checked above");
        if seat == 0 {
            v.last_driver = Some(player_id);
        }
        // A driven vehicle is not towed: taking the wheel unhitches it, as in the game. An occupied one is not carried
        // either: the winch lets go of it on any seat, or the pilot would sync a car with players in it.
        let unhitched = if seat == 0 { self.unhitch(vehicle_id) } else { None };
        if let Some((_, unhitched)) = unhitched {
            out.extend(unhitched);
        }
        if let Some((_, unlifted)) = self.unlift(vehicle_id) {
            out.extend(unlifted);
        }
        // Everyone already streaming the vehicle gets the change now; the streaming pass then shows the vehicle to
        // whoever it just became visible for (the warped occupant itself), with the occupant snapshot attached.
        out.extend(self.occupancy_to_streamed(vehicle_id, player_id, token, seat, kind));
        // A warp into the seat: until its seated frames come in, it is on its way there.
        if kind == OCCUPANCY_WARP
            && let Some(pos) = self.vehicle(vehicle_id).map(|v| v.pos)
            && let Some(c) = self.clients.by_id_mut(player_id)
        {
            c.player.warp_to(pos, now);
        }
        out.extend(self.reconcile_streaming());
        Ok(out)
    }

    /// Whether player `player_id` may take free `seat` of `vehicle_id` by its own request: the checks of `seat_player`
    /// without seating it.
    pub(crate) fn check_enter(&self, player_id: u32, vehicle_id: u32, seat: u8) -> Result<(), OccupancyError> {
        let (_, current) = self.check_entry(player_id, vehicle_id, seat, true)?;
        if self.seat_taken(vehicle_id, seat) {
            return Err(OccupancyError::SeatTaken);
        }
        if current.is_some() {
            return Err(OccupancyError::AlreadyInVehicle);
        }
        Ok(())
    }

    /// The checks of `seat_player` that do not depend on who sits in the seat. Returns the player's token and the seat it
    /// holds now.
    pub(super) fn check_entry(
        &self,
        player_id: u32,
        vehicle_id: u32,
        seat: u8,
        require_streamed: bool,
    ) -> Result<(u32, Option<(u32, u8)>), OccupancyError> {
        let (alive, streamed, scope, token, pos, hidden) = self
            .clients
            .by_id(player_id)
            .map(|c| {
                (
                    c.player.is_alive() && c.player.is_spawned(),
                    c.player.streamed_vehicles.contains(&vehicle_id),
                    c.player.scope,
                    c.conn.token,
                    c.player.last_pos,
                    c.player.is_hidden(),
                )
            })
            .ok_or(OccupancyError::PlayerNotFound)?;
        if hidden {
            return Err(OccupancyError::PlayerHidden);
        }
        let v = self.vehicles.get(vehicle_id).ok_or(OccupancyError::VehicleNotFound)?;
        if !alive {
            return Err(OccupancyError::PlayerNotAlive);
        }
        // Checked live, not through the streamed set: that may lag a scope change (its stream-out waits on a full queue).
        if scope != v.scope {
            return Err(OccupancyError::OtherScope);
        }
        if require_streamed && !streamed {
            return Err(OccupancyError::NotStreamed);
        }
        if v.wrecked {
            return Err(OccupancyError::VehicleWrecked);
        }
        if require_streamed && self.locked_for(v, player_id) {
            return Err(OccupancyError::VehicleLocked);
        }
        if require_streamed && v.train.is_some_and(|t| t.derailed) {
            return Err(OccupancyError::TrainDerailed);
        }
        let dist2: f32 = (0..3).map(|i| (pos[i] - v.pos[i]).powi(2)).sum();
        let reach = VEHICLE_ENTER_DISTANCE
            + TRAIN_CARRIAGE_REACH * vehicle_models::train_carriage_of_seat(v.model, seat) as f32;
        if require_streamed && dist2 > reach * reach {
            return Err(OccupancyError::TooFar);
        }
        let seats = vehicle_models::seat_count(v.model);
        if usize::from(seat) >= seats {
            return Err(OccupancyError::InvalidSeat);
        }
        // Whoever asks, a player's request or the gamemode's warp: cuffed hands do not drive.
        if seat == 0 && self.player_cuffed(player_id) {
            return Err(OccupancyError::DriverCuffed);
        }
        Ok((token, self.vehicle_seat_of(player_id)))
    }

    /// Whether vehicle `v` is locked to player `player_id`: its own lock if the gamemode set one, else the vehicle's.
    pub(crate) fn locked_for(&self, v: &Vehicle, player_id: u32) -> bool {
        self.player_vehicle_params(v.id, player_id).locked.unwrap_or(v.locked)
    }

    pub(crate) fn vehicle_jacking(&self) -> bool {
        self.vehicle_jacking
    }

    pub(crate) fn set_vehicle_jacking(&mut self, on: bool) {
        self.vehicle_jacking = on;
    }

    pub(crate) fn player_list_scope(&self) -> PlayerListScope {
        self.player_list_scope
    }

    pub(crate) fn set_player_list_scope(&mut self, scope: PlayerListScope) -> Vec<Send> {
        self.player_list_scope = scope;
        self.reconcile_streaming()
    }

    pub(crate) fn driveby_intervals(&self) -> [u16; DRIVEBY_WEAPON_COUNT] {
        self.driveby_intervals
    }

    /// The mode's drive-by fire interval of `weapon` (ms), None for its on-foot rate or a weapon without drive-by.
    pub(crate) fn driveby_interval(&self, weapon: u32) -> Option<u16> {
        weapons::driveby_index(weapon)
            .map(|i| self.driveby_intervals[i])
            .filter(|ms| *ms != DRIVEBY_ON_FOOT)
    }

    /// Sets the drive-by fire interval of a drive-by weapon (validated by the caller; DRIVEBY_ON_FOOT for its on-foot rate)
    /// and sends the table to everyone.
    pub(crate) fn set_driveby_interval(&mut self, weapon: u32, ms: u16) -> Vec<Send> {
        let Some(i) = weapons::driveby_index(weapon) else {
            return Vec::new();
        };
        self.driveby_intervals[i] = ms;
        let ids: Vec<u32> = self.clients.values().map(|c| c.player.id).collect();
        ids.into_iter()
            .filter_map(|id| self.send_driveby_intervals(id))
            .collect()
    }

    /// `DriveByIntervals` for one player. Critical: without it the client keeps the previous pace.
    pub(super) fn send_driveby_intervals(&mut self, id: u32) -> Option<Send> {
        let intervals = self.driveby_intervals;
        let (&addr, c) = self.clients.entry_by_id_mut(id)?;
        let pkt = c
            .reliable
            .enqueue_critical(self.now, |event_id| Outbound::DriveByIntervals { event_id, intervals })?;
        Some(Send::one(addr, pkt))
    }

    /// The driver a request for `seat` would take the vehicle from: None unless another player holds the driver seat;
    /// an error for a jack refused regardless of the gamemode.
    pub(crate) fn jack_target(&self, player_id: u32, vehicle_id: u32, seat: u8) -> Result<Option<u32>, OccupancyError> {
        let Some(victim) = (seat == 0)
            .then(|| self.vehicle_occupant(vehicle_id, 0))
            .flatten()
            .filter(|&driver| driver != player_id)
        else {
            return Ok(None);
        };
        let (_, current) = self.check_entry(player_id, vehicle_id, 0, true)?;
        if current.is_some() {
            return Err(OccupancyError::AlreadyInVehicle);
        }
        Ok(Some(victim))
    }

    /// Moves the driver seat from `victim` to `jacker` (`Jacked`, then `Enter`). A seat freed meanwhile is a plain enter
    /// (`Ok(None)`); another driver by now is an error.
    pub(crate) fn jack_vehicle(&mut self, jacker: u32, vehicle_id: u32, victim: u32) -> Result<Jacked, OccupancyError> {
        match self.jack_target(jacker, vehicle_id, 0)? {
            None => {
                return self
                    .seat_player(jacker, vehicle_id, 0, OCCUPANCY_ENTER, true, false)
                    .map(|out| (None, out));
            }
            Some(driver) if driver != victim => return Err(OccupancyError::SeatTaken),
            Some(_) => {}
        }
        let token = self.player_token(victim).unwrap_or(0);
        self.vehicles.set_occupant(vehicle_id, 0, None, self.now);
        if let Some(c) = self.clients.by_id_mut(victim) {
            c.player.input.settle();
        }
        let mut out = self.occupancy_to_streamed(vehicle_id, victim, token, 0, OCCUPANCY_JACKED);
        // jack_target ran every check of seat_player but the free seat.
        out.extend(
            self.seat_player(jacker, vehicle_id, 0, OCCUPANCY_ENTER, true, false)
                .expect("validated by jack_target"),
        );
        Ok((Some(victim), out))
    }

    /// Frees whatever seat `player_id` holds and tells everyone the vehicle is streamed to.
    /// Returns the vehicle, the seat and the sends, or None if the player sat nowhere.
    pub(crate) fn vacate_player(&mut self, player_id: u32) -> Option<Vacated> {
        let (vehicle_id, seat, mut out) = self.free_seat(player_id)?;
        // Out of the vehicle it is no longer kept streamed by occupancy alone.
        out.extend(self.reconcile_streaming());
        Some((vehicle_id, seat, out))
    }

    // `vacate_player` without the streaming pass, for a caller that must queue its own packet in between.
    pub(super) fn free_seat(&mut self, player_id: u32) -> Option<Vacated> {
        let (vehicle_id, seat) = self.vehicle_seat_of(player_id)?;
        let token = self.player_token(player_id).unwrap_or(0);
        self.vehicles.set_occupant(vehicle_id, seat, None, self.now);
        if let Some(c) = self.clients.by_id_mut(player_id) {
            c.player.input.settle();
        }
        let out = self.occupancy_to_streamed(vehicle_id, player_id, token, seat, OCCUPANCY_EXIT);
        Some((vehicle_id, seat, out))
    }

    /// The refusal of `addr`'s enter request, sent to that requester only.
    pub(crate) fn occupancy_deny(&mut self, addr: SocketAddr, vehicle_id: u32, seat: u8) -> Option<Send> {
        let c = self.clients.get_mut(&addr)?;
        let (player_id, token) = (c.player.id, c.conn.token);
        match c.reliable.enqueue_critical(self.now, |event_id| {
            occupancy_event(event_id, vehicle_id, player_id, token, seat, OCCUPANCY_DENY)
        }) {
            Some(pkt) => Some(Send::one(addr, pkt)),
            None => {
                warn!(from = %addr, "reliable lane overflowed - vehicle enter deny not queued, the link is torn down");
                None
            }
        }
    }

    // One occupancy change, enqueued (critical: nothing repeats it) to every client the vehicle is currently streamed
    // to.
    pub(super) fn occupancy_to_streamed(
        &mut self,
        vehicle_id: u32,
        player_id: u32,
        player_token: u32,
        seat: u8,
        kind: u8,
    ) -> Vec<Send> {
        let now = self.now;
        let mut out = Vec::new();
        for (&addr, c) in self.clients.iter_mut() {
            if !c.player.streamed_vehicles.contains(&vehicle_id) {
                continue;
            }
            match c.reliable.enqueue_critical(now, |event_id| {
                occupancy_event(event_id, vehicle_id, player_id, player_token, seat, kind)
            }) {
                Some(pkt) => out.push(Send::one(addr, pkt)),
                None => {
                    warn!(from = %addr, "reliable lane overflowed - vehicle occupancy not queued, the link is torn down")
                }
            }
        }
        out
    }

    /// Whether vehicle `vehicle_id` is currently streamed to player `player_id`.
    pub(crate) fn is_vehicle_streamed(&self, player_id: u32, vehicle_id: u32) -> bool {
        self.clients
            .by_id(player_id)
            .is_some_and(|c| c.player.streamed_vehicles.contains(&vehicle_id))
    }
}
