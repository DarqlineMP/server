//! The gameplay state of one connected player and the checks that live on it.

use super::*;

// Where a player on foot fires from: the muzzle or scope camera within reach of its last frame, which is up to a
// heartbeat and the jitter old, so its speed widens the reach. A player claims its own speed, hence the cap.
const ON_FOOT_FIRE_REACH: f32 = 5.0;
const FIRE_POSITION_LAG: f32 = 0.25;
pub(super) const MAX_FIRE_SPEED: f32 = 60.0;
// A replay runs past the shooter's end of the ray by this much.
const SHOT_REPLAY_EXTENSION: f32 = 10.0;
// How far back a shot's recipient stands for its ray: a shooter that holds back its acks gets this much and no more. A link
// slower than this leads its target by the rest.
const MAX_SHOT_REWIND: Duration = Duration::from_millis(400);
// How far from a ray a recipient stands back for it: past the reach of its body, whose trace is the only one that matters.
const SHOT_REWIND_REACH: f32 = 3.0;
// How many reports past the last accepted one the first frame of a life may fence off as the old life's.
const LIFE_REPORT_FENCE_MAX: u32 = 64;
// A blow's report and the frame that shows its loss arrive in either order, this close to each other. One blow in
// `BLOW_INTERVAL` throws, and how hard goes with what it took.
const BLOW_MATCH: Duration = Duration::from_secs(1);
const BLOW_INTERVAL: Duration = Duration::from_secs(4);
const BLOW_MIN_LOSS: f32 = 1.0;
const BLOW_BASE_SPEED: f32 = 15.0;
const BLOW_SPEED_PER_LOSS: f32 = 3.0;

// Move speed is per 1/50 s step.
pub(crate) const STEPS_PER_SECOND: f32 = 50.0;

// Each key in a change takes this long before the next change counts: frames are not rate-limited, and each key is a Lua
// dispatch. A change inside it stays owed until a frame past it (a heartbeat comes within 100 ms), so nothing stays stuck.
const KEY_EDGE_INTERVAL: Duration = Duration::from_millis(50);
// `Frame::state` of a reloading weapon.
const WEAPON_STATE_READY: u8 = 0;
const WEAPON_STATE_FIRING: u8 = 1;
const WEAPON_STATE_RELOADING: u8 = 2;
const WEAPON_STATE_MELEE_HIT: u8 = 4;
// Frame `move_state` speed bands.
const MOVE_STATE_RUN: u8 = 6;
const MOVE_STATE_SPRINT: u8 = 7;
// A reload start counts at most this often, whatever the frames' `state` flips say; no reload is shorter.
const RELOAD_EDGE_INTERVAL: Duration = Duration::from_millis(250);

// respawn policy: minimum time a player must stay dead before the server grants a respawn (the core fallback
// delay). The spawn point itself is the server's `SpawnPolicy` (spawn.rs). A gamemode may
// OVERRIDE both per-death (see RespawnDecision); absent an override this delay and the global SpawnPolicy apply.
pub(crate) const MIN_RESPAWN_TIME: Duration = Duration::from_secs(3);

// On foot, as the game moves a body: the limits are the fastest it goes, a burst past them covers jitter. A jump and a
// flight of stairs fit the rise.
const FOOT_LIMITS: MoveLimits = MoveLimits {
    speed: 9.5,
    burst: 15.0,
    rise_speed: 8.0,
    rise_burst: 8.0,
};
const JETPACK_LIMITS: MoveLimits = MoveLimits {
    speed: 30.0,
    burst: 15.0,
    rise_speed: 15.0,
    rise_burst: 8.0,
};
// Falling with a parachute item: a skydive or a canopy glides forward and never climbs.
const SKYDIVE_LIMITS: MoveLimits = MoveLimits {
    speed: 40.0,
    burst: 15.0,
    rise_speed: 2.0,
    rise_burst: 8.0,
};
const PARACHUTE_ITEM: u32 = 46;
// How much of a frame's position past the limits it takes to call it a suspicion: the rest may be a blast or a ledge.
const SPEED_OVERRUN: f32 = 12.0;
const TELEPORT_OVERRUN: f32 = 50.0;
const FLY_OVERRISE: f32 = 10.0;
// A body off the ground that has not come down by this much in this long is held up by nothing: a jump, a blast and a
// climb are all over sooner.
const HOVER_TIME: Duration = Duration::from_secs(4);
// The fastest the game lets a player's body climb in the air, m/s.
const AIR_CLIMB_MAX: f32 = 12.5;
/// How long motion that a world property started may outlast it: a flying car sheds its speed about as slowly as one
/// whose top speed was lowered, and under a light gravity a hop or a jump goes on for as long.
pub(super) const WORLD_PROPERTY_TAIL: Duration = Duration::from_secs(30);
// How many `SetVelocity` / `SetGravity` may wait for the owner's echo; past that the gamemode is told the queue is full.
pub(crate) const PHYSICS_PENDING_MAX: usize = 32;
// A command its owner acked this long ago counts as applied, echoed or not: a client applies one at its next tick or,
// for a throw, never (docs/protocol/player.md §SetVelocity).
pub(crate) const PHYSICS_ACK_GRACE: Duration = Duration::from_secs(2);
// Its client applies a throw no later than this after receiving it (docs/protocol/player.md §SetVelocity).
const THROW_APPLY_WINDOW: Duration = Duration::from_secs(1);
// And one sent this long ago, acked or not: acks that trickle in keep the reliable lane alive, but not a looser check.
// An honest lane delivers well within it.
pub(crate) const PHYSICS_SEND_LIMIT: Duration = RELIABLE_STALL_LIMIT;

// What a `SetVelocity` / `SetGravity` changes in the movement check once its owner echoes it as applied.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum PhysicsCommand {
    // A throw at this speed, m/s.
    Throw(f32),
    Gravity(f32),
}

// A sent physics command waiting for its echo.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct PendingPhysics {
    rev: u16,
    event: u32,
    sent: Instant,
    acked: Option<Instant>,
    command: PhysicsCommand,
}
const HOVER_DROP: f32 = 2.0;
// What takes a body along: the carrier a player names (ADR 0128) is no further from the body than the carrier's model
// reaches and the height of a body over it; the frame's position is near the spot it gives by a margin and the way the
// carrier goes in the time its client's copy of it lags the server's. An object carries vehicles within its longest
// reach. And the speed a blast or a ramming vehicle throws a body at.
pub(super) const CARRIER_MARGIN: f32 = 2.0;
pub(super) const CARRIER_SLACK: f32 = 3.0;
pub(super) const CARRIER_LAG: Duration = Duration::from_millis(500);
pub(super) const CARRIER_OBJECT_REACH: f32 = 60.0;
const BLOW_SPEED: f32 = 40.0;

// Held-weapon changes that reach Lua: a whole wheel at once, then a real player's pace.
pub(super) const WEAPON_SWITCH_BURST: f32 = 8.0;
pub(super) const WEAPON_SWITCH_RATE: f32 = 5.0;

// A seated player's frame stays this close to its vehicle: its copy of the vehicle lags the controller's.
const SEATED_REACH: f32 = FROZEN_SEATED_REACH;
// A claimed speed may pass what the path shows by this much, m/s: the path is a little behind a body speeding up.
const PATH_SPEED_MARGIN: f32 = 2.0;

// A pause edge counts at most this often: each hands vehicles over and reconciles all streaming.
pub(crate) const PAUSE_EDGE_INTERVAL: Duration = Duration::from_secs(1);

// How far a frozen player's own frames may take it from where it stands, in meters: the stop of a sprint or a running
// jump caught by the freeze, and that jump's height. Seated, from its vehicle's last frame.
pub(crate) const FROZEN_REACH: f32 = 8.0;
pub(crate) const FROZEN_RISE: f32 = 3.0;
pub(crate) const FROZEN_SEATED_REACH: f32 = 25.0;
// The same floor for an on_fire edge: a client flipping the bit must not make every observer light and put out its
// puppet at sync rate.
pub(crate) const FIRE_EDGE_INTERVAL: Duration = Duration::from_secs(1);
// The fastest the item of a special action is used: a sip or a puff plays longer than this.
pub(crate) const SPECIAL_USE_INTERVAL: Duration = Duration::from_secs(1);
// How much more drunk (of 255) a sip of beer and of wine makes the player.
pub(crate) const BEER_DRUNK_PER_SIP: u8 = 10;
pub(crate) const WINE_DRUNK_PER_SIP: u8 = 15;

/// How much more drunk one use of the special action's item makes the player: a sip of beer or wine.
pub(crate) fn drunk_per_use(action: u8) -> Option<u8> {
    match action {
        SPECIAL_ACTION_BEER => Some(BEER_DRUNK_PER_SIP),
        SPECIAL_ACTION_WINE => Some(WINE_DRUNK_PER_SIP),
        _ => None,
    }
}

// Per-death respawn decision (ADR 0020): how long to hold the player dead (`delay` from the death commit) and where
// to respawn (`spawn`). Set via `ServerApi::set_respawn`, consumed on the grant. Transient, not a spawn class.
#[derive(Clone, Copy)]
pub(crate) struct RespawnDecision {
    delay: Duration,
    spawn: SpawnPoint,
}

/// Gamemode-armed connect spawn-info (ADR 0023): where and in what appearance the player materializes. The connect
/// `SpawnPlayer` is granted on the client's `RequestSpawn` pull only once this is set (the gamemode owns the moment).
/// `None` = still in PreSpawn.
#[derive(Clone, Copy)]
pub(crate) struct ConnectSpawn {
    pub spawn: SpawnPoint,
    pub skin: u32,
    pub variant: u16,
}

/// Outcome of the shot inventory gate: why a `WeaponShot` is (not) backed by the server-owned
/// weapon store. Decision-layer logging mirrors `DamageOutcome`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ShotInventoryGate {
    Ok,
    NotHeld,
    NoAmmo,
}

/// Read-only summary of one connected player for the server-domain facade's lookup/list. The
/// facade (`sdk`) maps this to its public `PlayerView`; roster stays unaware of the facade's types.
pub(crate) struct PlayerSummary {
    pub id: u32,
    pub skin: u32,
    pub variant: u16,
    pub name: [u8; NAME_LEN],
    pub alive: bool,
    pub spawned: bool,  // in-world (past its connect SpawnPlayer grant) vs still PreSpawn
    pub paused: bool,   // the client's game is paused (latest PlayerSync)
    pub idle: Duration, // since its input last changed (`InputWatch`)
    pub pos: [f32; 3],  // last server-known PlayerSync position
    pub health: f32,    // last server-known PlayerSync health/armor (vital-cap pickup gate)
    pub armor: f32,
    pub money: i32,                                 // server-owned player money
    pub walk_style: u8,                             // server-owned walking style (0 = default gait)
    pub fight_style: u8,                            // server-owned fighting style
    pub headless: bool,                             // server-owned headless state
    pub damage_proof: u8,                           // server-owned damage protection classes (ADR 0133)
    pub ghost: u32,                                 // server-owned ghost mode (ADR 0135)
    pub visible: bool,                              // the gamemode's say, `set_visible`
    pub frozen: bool,                               // server-owned: the gamemode took the owner's controls away
    pub disabled_controls: u16,                     // server-owned: the controls the owner may not use (CONTROL_*)
    pub nametag: Nametag,                           // server-owned: what its nametag shows others
    pub camera: Camera,                             // server-owned: what the owner's camera shows
    pub team: Option<u32>,                          // server-owned team
    pub on_fire: bool,                              // latest PlayerSync on_fire
    pub special_action: u8,                         // server-owned special action (SPECIAL_ACTION_*)
    pub gravity: f32,                               // server-owned gravity of its body
    pub drunk_level: u8,                            // server-owned, 0 = sober
    pub stamina: u16,                               // server-owned, 0..=MAX_PLAYER_STAT
    pub lung_capacity: u16,                         // server-owned, 0..=MAX_PLAYER_STAT
    pub world_bounds: Option<([f32; 2], [f32; 2])>, // server-owned (min, max), None = the whole world
    pub heading: f32,                               // last PlayerSync heading, degrees
    pub velocity: [f32; 3],                         // last PlayerSync velocity, m/s
    pub ducked: bool,                               // last PlayerSync pose
    pub on_ground: bool,                            // last PlayerSync bIsStanding
    pub camera_front: [f32; 3],                     // last PlayerSync camera front, unit length
    pub keys: u32,                                  // held keys (`FRAME_KEYS`), as `player_key_change` last said
    pub wanted: u8,                                 // server-set wanted level
    pub scope: WorldScope,                          // virtual world and interior
    pub anim: Option<AnimState>,                    // server-held current animation (None = nothing playing)
    // The server-owned weapon inventory (ADR 0024) — native slot mirror + held weapon —
    // and the weapon skills, surfaced for readback.
    pub weapons: [Option<WeaponSlot>; WEAPON_SLOT_COUNT],
    pub armed_weapon: u32,
    pub skills: [u16; WEAPON_SKILL_COUNT],
}

/// The player's CURRENT named animation. Stored on apply; cleared by clear, death and the movement-cancel mirror; a
/// timed animation also expires (`expired`, via `current_anim`). `started_at`/`speed` drive the stream-in snapshot;
/// `progress` only mirrors the last explicit set for read-back and is not replayed.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct AnimState {
    pub(crate) lib: [u8; ANIM_NAME_LEN],
    pub(crate) name: [u8; ANIM_NAME_LEN],
    pub(crate) delta: f32,
    pub(crate) flags: u8,
    pub(crate) time_ms: u32,
    pub(crate) speed: f32,
    pub(crate) progress: f32,
    /// On the least game time of its player.
    pub(crate) started_at: Instant,
}

impl AnimState {
    /// A timed non-freeze animation ends by itself on every client at `started_at + time_ms`, so afterwards the state is
    /// stale. Freeze ignores time (the client installs it untimed). `time_ms == 0` never expires; a non-loop non-freeze one
    /// ends at its authored length, unknown to the server: a deliberate blind spot, converged by the movement-cancel mirror
    /// or a clear.
    fn expired(&self, now: Instant) -> bool {
        self.time_ms > 0
            && self.flags & ANIM_FLAG_FREEZE == 0
            && now.duration_since(self.started_at) >= Duration::from_millis(self.time_ms as u64)
    }
}

/// Server life state to stamp onto a relayed frame (overrides the client's bit/generation), plus `just_spawned` on the
/// first alive frame of a new life, the new pause state when it changed and the held weapon change (previous, current)
/// the frame confirmed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct SyncOutcome {
    pub alive: bool,
    pub epoch: u16,
    pub just_spawned: bool,
    pub pause_changed: Option<bool>,
    pub weapon_switch: Option<(u32, u32)>,
    pub key_release: Option<u32>, // keys a freeze or death let go, ahead of `key_change`
    pub key_change: Option<(u32, u32)>, // (previous, current)
    pub reload: Option<u32>,      // the weapon whose reload just started
    pub item_used: Option<u8>,    // the special action whose item was just used (a sip or a puff)
}

/// What a pass over the players found: `(id, previous, current)` of each life state and interior that changed, `(id, keys)`
/// of each release owed.
#[derive(Default)]
pub(crate) struct PlayerChanges {
    pub states: Vec<(u32, PlayerLifeState, PlayerLifeState)>,
    pub interiors: Vec<(u32, i32, i32)>,
    pub key_releases: Vec<(u32, u32)>,
}

// How long a shot is also checked at the tier its shooter had before a skill change: the new snapshot reaches and
// applies on the client well within this.
pub(crate) const SKILL_CHANGE_GRACE: Duration = Duration::from_secs(5);

/// Gameplay state of one player. Owns id + life generation, presentation (skin/name), lifecycle
/// (alive/respawn), the latest synced position and the combat-correlation state.
pub(crate) struct PlayerState {
    pub(crate) id: u32,
    pub(crate) skin: u32,
    pub(crate) variant: u16, // opaque appearance variant (server-owned, applied via set_skin)
    pub(crate) name: [u8; NAME_LEN],
    pub(super) last_pos: [f32; 3], // most recent PlayerSync position, held to `mover` — the WeaponShot origin sanity check
    // What its frames may have moved it, and the path they did: see `check_movement`.
    pub(super) strict_checks: bool,
    pub(super) mover: MoveCheck,
    // The game time its client runs on (ADR 0139). What the game times is kept on it: on the least reading `airborne`,
    // `high_jump_until`, `fire_floor`, the stealth kill's window, the animation's start and the causes in `combat`; on
    // the most every cadence and what `mover` does.
    pub(super) clock: GameClock,
    pub(super) history: PositionHistory,
    // Off the ground since when, last seen coming down at what height.
    pub(super) airborne: Option<(Instant, f32)>,
    // The speed of the vehicle its last frame sat in, m/s; None out of a seat.
    pub(super) seat_speed: Option<f32>,
    // The speed limit of its last frame.
    pub(super) limit_speed: f32,
    // When each suspicion class last fired, by `SuspicionClass`.
    pub(super) suspected_at: [Option<Instant>; SuspicionClass::COUNT],
    // Its accepted shots, throws, aircraft launches and satchels.
    pub(crate) combat: CombatState,
    // How fast its held weapon changes reach Lua: frames have no rate limit.
    pub(super) switch_budget: RateLimit,
    // The health and armor of this life as the server counts them (ADR 0045).
    pub(super) vitals: VitalLedger,
    // Whether its client surely applies the damage multipliers it was last sent: the floor of a hit on it.
    pub(super) multiplier_delivery: DamageMultiplierDelivery,
    // A death the server counted and waits for the `DeathReport` of, then commits itself.
    pub(super) doom: Option<Doom>,
    // Where the server looks at this life by a moment (`watch_death`), and the earliest moment it is on the watch for.
    pub(super) deaths: DeathWatch,
    pub(super) death_watched: Option<Instant>,
    // The `SetHealth(0)` event of a death the server committed: no respawn grant before the client acked it, or the
    // late command would kill the new life.
    pub(super) death_fence: Option<u32>,
    // The carrier its last frame named and the server took, and that carrier's speed (ADR 0128): a frame without one
    // after it lends that speed for a while. `boarded`: the carrier the server took for the last frame before the
    // movement check, which a body the check held back still rides.
    pub(crate) carrier: Option<Carrier>,
    pub(super) carrier_speed: f32,
    pub(super) boarded: Option<Carrier>,
    // The report of a blow and the frame loss that pays for it, until both are in; the last blow that threw it.
    pub(super) blow_claim: Option<Instant>,
    pub(super) loss_at: Option<(Instant, f32)>,
    pub(super) blown_at: Option<Instant>,
    // Shots whose shooter claims to have hit it, waiting for the frames of when they reached it; and what hit it so far.
    pub(super) pending_hits: VecDeque<PendingHit>,
    pub(super) hit_ledger: HitLedger,
    pub(super) last_speed: f32, // most recent PlayerSync speed, m/s — widens the fire origin reach
    pub(super) last_melee_hit: Option<Moment>, // most recent CREDITED melee DamageReport time — coarse melee cadence
    // The pose fields the stealth-kill gate needs, recorded from every PlayerSync alongside `last_pos`.
    // The server owns the decision, so it must judge from ITS OWN view of the players, not the requester's claim.
    pub(super) last_yaw: f32, // heading in degrees — the victim's facing, for the "attacker is behind" test
    pub(super) last_move_state: u8, // eMoveState — a running/sprinting victim cannot be stealth-killed
    pub(super) last_ducked: bool, // a ducking victim cannot be stealth-killed
    pub(super) last_vel: [f32; 3], // units per step, at most VEHICLE_MAX_MOVE_SPEED long
    pub(super) last_cam: [f32; 3], // camera front, unit length; zero until a frame had a usable one
    pub(super) last_on_ground: bool,
    pub(super) keys: u32, // held keys as the gamemode sees them; a change waits for `key_free_at`
    pub(super) key_free_at: Option<Instant>, // when the next key change counts
    pub(super) key_taps: u32, // presses seen before `key_free_at`, their `player_key_change` still owed
    pub(super) released_keys: u32, // keys a freeze or death let go, their `player_key_change` still owed
    pub(super) reloading: bool, // the held weapon reloads, per the frames of this life
    pub(super) reload_edge_at: Option<Instant>, // the last reload start taken
    pub(super) aim_target: Option<(u32, u32)>, // the checked aim target of its latest frame: id and connection token
    pub(super) surfaced_state: PlayerLifeState, // what `player_state_change` last said, or the start
    pub(super) surfaced_interior: i32, // what `player_interior_change` last said, or the start
    pub(super) paused: bool, // the client's game is paused (menu open), as its frames say
    pub(super) on_fire: bool, // the client's living ped burns, as its frames say (read-only for the gamemode)
    pub(super) pause_edge_at: Option<Instant>, // the last pause edge taken: they count at most every PAUSE_EDGE_INTERVAL
    pub(super) last_frame_at: Option<Instant>, // the last frame taken, whatever it says
    pub(super) input: InputWatch,              // when its input last changed, by its frames (`player:idle_ms()`)
    pub(super) fire_edge_at: Option<Instant>,  // the last on_fire edge taken: at most every FIRE_EDGE_INTERVAL
    // A SetOnFire(true) went out this life: a new respawn grant then owes a SetOnFire(false) barrier, so a late or
    // retransmitted ignite can't light the new life.
    pub(super) ignite_sent: bool,
    pub(super) last_sync_seq: Option<u32>, // seq of the last accepted PlayerSync from this connection (None before the first)
    // Its frames relayed so far, which `Roster::thin_frame` counts by.
    pub(crate) relayed_frames: u32,
    // Where this viewer's turn falls among a subject's relayed frames (`Roster::thin_frame`): random, so a sender that
    // learns its own viewer's turn learns nothing of the others'.
    pub(crate) thin_phase: u32,
    pub(super) last_stealth_kill: Option<Instant>, // most recent ACCEPTED stealth kill by this player — attacker cadence
    // A stealth kill accepted ON this player. The victim stays alive ~2 s while the animation plays: it must not be killed
    // twice, and the death must name the attacker. Not stamped into `last_damage`: that record outlives the attempt, so a
    // kill that never completed would credit a later unrelated death, and a hit meanwhile would steal the credit.
    pub(super) stealth_pending: Option<StealthPending>,
    pub(super) last_damage_seq: u32, // last accepted DamageReport seq — drops duplicates/retransmits
    // Vehicle id -> seq of the last VehicleFrame accepted from this connection for it. Kept per vehicle, as
    // one counter numbers the frames of all its vehicles, and across control periods, so a frame delayed from an
    // earlier one cannot roll the state back when control returns.
    pub(super) vehicle_seqs: IdMap<u32, u32>,
    // Vehicle id -> the gamemode's params of that vehicle for this player alone (lock, objective marker). Dropped with the
    // player, so a reused id starts without them.
    pub(super) vehicle_params: IdMap<u32, PlayerVehicleParams>,
    // Shots credited to this victim, (attacker_id, attacker_token, shot_order, at), oldest first: each is credited once.
    // A shot correlates only within its window, so the set spans just that, at most CREDITED_SHOTS_CAP.
    pub(super) credited_shots: VecDeque<(u32, u32, u32, Instant)>,
    // (attacker_id, attacker_token, weapon, at) of the last credited fire, spray or environmental report per attacker
    // (NO_PLAYER for the environment) and weapon.
    pub(super) tick_credits: Vec<(u32, u32, u32, Instant)>,
    pub(super) lethal_tick_reported: bool, // a lethal fire, spray or environmental report was credited this life: no bypass for the next
    // The most recent accepted damage on this victim - the source of death attribution. Set on every
    // accepted DamageReport, read at the DeathReport commit, cleared on the respawn grant.
    pub(super) last_damage: Option<LastDamage>,
    // A credited explosion of the vehicle this player sat in, until VEHICLE_KILL_DEATH_WINDOW: its killer owns a death
    // inside the window unless a later accepted damage replaced it.
    pub(super) vehicle_kill: Option<(LastDamage, Instant)>,
    pub(super) death_at: Option<Instant>, // when this player first reported dead; None while alive
    // server-authoritative life state. The server — not the client's relayed frame — owns whether a player
    // is alive and which life generation it is on, so a client cannot fabricate a respawn (alive=true /
    // death_epoch++) over plain PlayerSync. See observe_sync / grant_respawn.
    pub(super) alive: bool,
    pub(super) life_epoch: u16,
    pub(super) respawning: bool,
    // Connect spawn-action gate (ADR 0022): false until the connect `SpawnPlayer` grant; `PlayerSync` is accepted only
    // once true. Survives death/respawn; reset structurally with the `Client`.
    pub(super) spawned: bool,
    // Gamemode-armed connect spawn-info (`spawn_player`). Kept after the grant so a retried `RequestSpawn` re-grants the
    // SAME info (covers a lost grant).
    pub(super) connect_spawn: Option<ConnectSpawn>,
    // ADR 0020: the gamemode's per-death respawn decision, set via the facade in `on_player_death`.
    // `None` => the core fallback (MIN_RESPAWN_TIME + global SpawnPolicy) applies. Consumed on the grant.
    pub(super) pending_respawn: Option<RespawnDecision>,
    // The spawn point RESOLVED at the grant (decision point if any, else the core SpawnPolicy point). Stored so a
    // re-sent grant in the `respawning` window carries the SAME point (idempotent: no new epoch / duplicate
    // PlayerSpawned), even though `pending_respawn` was consumed. `None` until the first grant of a life.
    pub(super) granted_spawn: Option<SpawnPoint>,
    // A one-shot spawn edge is owed: set when a life begins (register, grant_respawn) and consumed by `observe_sync` on
    // the first alive frame, so connect and respawn share one "became alive" signal.
    pub(super) spawn_pending: bool,
    // Server-owned weapon skills (0..1000 per slot). Connect seeds a neutral floor; the gamemode raises them.
    pub(super) skills: [u16; WEAPON_SKILL_COUNT],
    // The skills before the latest changes and when they were last changed: until the client has applied the new snapshot
    // its shots may still come at the old tiers (`weapon_tiers`).
    pub(super) previous_skills: Option<([u16; WEAPON_SKILL_COUNT], Instant)>,
    // Pickups currently STREAMED to this player (a create was delivered and not yet removed), each with the revision
    // its copy holds, or None when its pose is unknown (an edit refused while the pickup was not shown to it): a copy
    // that missed a move or kept a refused pose while its hide waited for room is shown again at the current revision.
    // Maintained by `reconcile_streaming`, checked by the touch path. Dropped with the player, so a reused id starts
    // empty (ADR 0021).
    pub(super) streamed: HashMap<u32, Option<u32>>,
    // The server-owned vehicles currently streamed to this player, same contract as `streamed`
    // (mutated only on a successful reliable enqueue; dropped with the `Client`). Changed only through `Viewers`.
    pub(super) streamed_vehicles: IdSet<u32>,
    // The other players shown to this one (same contract as `streamed`): every relay about a player goes only to the
    // connections that have it here. Subject ids leave every set when the subject disconnects. Changed only through
    // `Viewers`.
    pub(super) streamed_players: PlayerSet,
    // When the last paced frame of each player or vehicle went to it (`Roster::frame_viewers`), by `FrameSubject::key`. A
    // subject leaves it with the stream, so its next show gets the next frame.
    pub(super) paced_frames: IdMap<u64, Instant>,
    // Its stream center at the last streaming pass, which the frame pace measures a camera not its own from.
    pub(super) pass_center: [f32; 3],
    // Players that left `streamed_players` whose `PlayerStreamOut` did not fit the queue yet: the relays stop at once, the
    // hide is retried by the next reconcile, and a show of the player waits for it.
    pub(super) owed_stream_outs: PlayerSet,
    // Occupied vehicles that left `streamed_vehicles` with their occupants and whose packets did not fit yet.
    pub(super) owed_occupied_hides: Vec<OwedOccupiedHide>,
    // Streamed vehicles whose respawn or model change did not fit the queue: the client still holds the old copy, which
    // counts toward its pool until the next reconcile shows the new one or hides it.
    pub(super) owed_shows: HashSet<u32>,
    // Shown players whose nametag change did not fit the queue yet; the next reconcile sends their current state.
    pub(super) owed_nametags: PlayerSet,
    // Shown players whose clothes change did not fit the queue yet; the next reconcile sends their current outfit.
    pub(super) owed_clothes: PlayerSet,
    // The outfit last queued to this client for each other player it holds, until that player's stream-out is queued: a
    // resource stop sends the current one again where it holds an item of the resource.
    pub(super) held_clothes: HashMap<u32, crate::clothing::Outfit>,
    // What this player wears while its skin is the player character's (ADR 0086). Kept through death, respawn and skin
    // changes, gone with the `Client`.
    pub(crate) clothes: crate::clothing::Outfit,
    // Shown players whose chat bubble change did not fit the queue yet; the next reconcile sends their current state.
    pub(super) owed_chat_bubbles: PlayerSet,
    // Shown players whose traits or relation to this player changed and are not queued to it yet (`PlayerTraits`).
    pub(super) owed_traits: PlayerSet,
    // This player's traits changed since the last streaming pass: the players it is shown to are owed them.
    pub(super) traits_dirty: bool,
    // This player's damage group changed since the last streaming pass: it is owed the traits of every player shown to
    // it, whose relation to it changed with the group.
    pub(super) regrouped: bool,
    // The other players in this one's player list, as far as the queue took them (docs/protocol/ui.md §PlayerListEntry).
    pub(super) listed_players: PlayerSet,
    // How many rows of other players this player's list shows on screen, 0 while it is closed: the first ones of
    // `listed_players` by id get their ping (docs/protocol/ui.md §PlayerListShown).
    pub(super) list_rows_shown: u16,
    // Players that left `listed_players` whose removal did not go yet; a new row of that id waits for it.
    pub(super) owed_unlists: PlayerSet,
    // Rows whose name or color change did not fit the queue yet, this player's own among them; the next reconcile sends
    // them.
    pub(super) owed_list_rows: PlayerSet,
    // The color the mode gave this player, over its team's. Kept through death and respawn, gone with the `Client`.
    pub(super) color: Option<u32>,
    // What this player's nametag shows others. Kept through death and respawn, gone with the `Client`.
    pub(super) nametag: Nametag,
    // The text over this player, until its time. Kept through death and respawn, gone with the `Client`.
    pub(super) chat_bubble: Option<ChatBubble>,
    // Current world scope. Interior follows the teleport `area`, virtual world the facade. Reset with the `Client`.
    pub(super) scope: WorldScope,
    // Absolute money balance, KEPT by the server across respawn (unlike time); 0 on a fresh connect.
    pub(super) money: i32,
    // Wanted level last queued to the owner (`SetWanted`). The client keeps it across respawn, so the server does too; 0 on a
    // fresh connect.
    pub(super) wanted: u8,
    // Server-owned walking style (a move-anim group id; 0 = the default gait). STORED like skin: it persists across
    // respawn, the players it is shown to get it in `PlayerTraits` (a show and every change, `traits_dirty`), and the
    // owner gets it via `SetWalkingStyle`. Inside-`Client`, so disconnect/id-reuse resets it.
    pub(crate) walk_style: u8,
    // Server-owned fighting style, stored and relayed exactly like `walk_style` (owner: `SetFightingStyle`).
    pub(crate) fight_style: u8,
    // Server-owned headless state, stored and relayed like `fight_style` (owner: `SetHeadless`). Unlike it, a new respawn
    // grant clears it with a reliable `SetHeadless(false)` (session), never implicitly: the grant itself is unreliable.
    pub(crate) headless: bool,
    // The gamemode's say: hidden, the player is streamed to nobody. Its own client is not told and still sees itself.
    // A disconnect ends it, a respawn does not.
    pub(crate) hidden: bool,
    // The player has no controls (owner: `SetFrozen`): the gamemode took them away or its camera is not its own. Kept
    // through death; a new respawn grant clears it like `headless`. What its frames may report is limited by `hold_frozen`.
    pub(crate) frozen: bool,
    // The controls (`CONTROL_*`) the gamemode took away (owner: `SetDisabledControls`): kept through death and respawn,
    // gone with the `Client`. What its frames may report is limited by `hold_disabled_controls`.
    pub(crate) disabled_controls: u16,
    // The gamemode's own say in `frozen`, what `is_frozen` reads.
    pub(super) frozen_by_mode: bool,
    // The entrance markers it has to step out of first: it stands in them and was put there or has asked already. None
    // right after the server put it somewhere, until the next look at which those are.
    pub(super) entrances_held: Option<Vec<u32>>,
    // What its camera shows (owner: `SetCamera`). Kept through death, ended by a new respawn grant.
    pub(crate) camera: Camera,
    pub(super) camera_move: Option<CameraMove>,
    // Its edit session: gone with its death, departure or the end the resource asks for.
    pub(super) edit: Option<EditSession>,
    // What its Studio was last sent, to check its actions by: gone with the session.
    pub(super) studio: Option<Box<StudioCheck>>,
    // Where a frozen player stands: its position at the freeze, a teleport or a spawn; its vehicle's while seated.
    pub(super) freeze_anchor: [f32; 3],
    // Source of truth for membership: gone with the player on a departure, so a reused id starts teamless.
    pub(crate) team: Option<u32>,
    // The team's group while its friendly fire is off, kept here for the relay and the damage checks.
    pub(crate) damage_group: u32,
    // The damage classes the mode protects this player from (ADR 0133): kept through death and respawn, gone with the
    // `Client`. The owner gets `SetDamageProof`, the players it is shown to its `PlayerTraits`.
    pub(crate) damage_proof: DamageProof,
    // Whom the player and what it drives pass through (`GHOST_*` or a group, ADR 0135): kept through death and respawn,
    // gone with the `Client`. The owner gets `SetGhost`, the players it is shown to its `PlayerTraits`.
    pub(crate) ghost: u32,
    // The removals of vehicle damage-proofing this client was sent and may not have taken yet (ADR 0134).
    pub(crate) vehicle_proof_removals: VehicleProofRemovals,
    // The changes of vehicles' own gravity this client was sent and may not have taken yet (ADR 0143).
    pub(crate) vehicle_gravity_changes: VehicleGravityChanges,
    // Server-owned special action (`SPECIAL_ACTION_*`): set by the facade (`SetSpecialAction` to the owner at
    // `special_rev`), ended by death, by the respawn grant or by the owner's own frame echoing the current rev (it can
    // only report the action gone). The relay carries this value, never the frame's.
    pub(super) special_action: u8,
    pub(super) special_rev: u16,
    // How many times the owner used the item of the current action (`Frame.special_uses`), as accepted, and when the
    // last use was: the count restarts at 0 with every SetSpecialAction.
    pub(super) special_uses: u8,
    pub(super) special_use_at: Option<Instant>,
    // A non-none SetSpecialAction went out this life: a new respawn grant owes a SetSpecialAction(0) barrier, so a late
    // or retransmitted set can't reach the new life.
    pub(super) special_sent: bool,
    // Server-owned physics of the body. Gravity is relayed (puppets fall with it) and loosens the movement check; the rest
    // goes to the owner only. All are kept through death and respawn but the drunk level, which a new respawn grant clears
    // like the game does on a respawn. A disconnect resets them.
    // The body's own gravity, None to fall with its world's (ADR 0093); `gravity` is the one in force, as last sent.
    pub(crate) own_gravity: Option<f32>,
    pub(crate) gravity: f32,
    // What the owner's client runs on: `gravity` as of the last physics revision it echoed, so neither the movement
    // check nor the relay runs ahead of the owner.
    pub(crate) gravity_live: f32,
    // Until when a jump of a world of high jumps still bounds the body (ADR 0137).
    pub(crate) high_jump_until: Option<Instant>,
    // `SetVelocity` / `SetGravity` revisions: the last sent, the last the owner echoed as applied (`Frame.physics_rev`),
    // and the commands sent past that, oldest first.
    pub(super) physics_rev: u16,
    pub(super) physics_echo: u16,
    pub(super) physics_pending: VecDeque<PendingPhysics>,
    // The `TeleportPlayer` of a ground warp on its way until its client acks it: the wait for the landing starts there.
    pub(super) ground_warp_event: Option<u32>,
    pub(super) drunk_level: u8,
    pub(super) stamina: u16,
    pub(super) lung_capacity: u16,
    pub(super) world_bounds: Option<([f32; 2], [f32; 2])>,
    // The player's own time of day and weather over the world's (ADR 0010), as last sent; None follows the world.
    pub(super) own_time: Option<(u8, u8)>,
    pub(super) own_weather: Option<u8>,
    // Current named animation (see `AnimState`): stored, replayed on stream-in, read back by `get`. Unlike walk_style,
    // cleared by death.
    pub(crate) anim: Option<AnimState>,
    // Server-owned weapon inventory (ADR 0024): the 13 native slots plus the held weapon (0 = fists). Mutated only by
    // facade verbs (store-after-enqueue); the owner's `Frame` reconciles it within the current `weapon_rev` (armed within
    // the inventory, ammo only down), and each accepted `WeaponShot` decrements it, so a frozen client counter can't fake
    // infinite ammo. Death keeps it (the corpse holds its weapon); the respawn GRANT clears it, mirroring the client's clear
    // in the same delivery order.
    pub(super) weapons: [Option<WeaponSlot>; WEAPON_SLOT_COUNT],
    pub(super) armed_weapon: u32,
    // Inventory revision, bumped on every ENQUEUED weapon mutation (the packet carries it; the client echoes the last
    // applied one), so a frame racing a mutation is ignored. Never bumped without a packet, or the equality gate would close
    // forever (the spawn clear doesn't bump: an empty store is observation-proof since a frame can't add a slot). u16 so a
    // scripted burst can't wrap it within one frame's flight.
    pub(super) weapon_rev: u16,
    // The held weapon last surfaced as `player_weapon_switch`. Reset with the store at the respawn grant: a new life starts
    // unarmed, which is no switch.
    pub(super) surfaced_armed: u32,
    // The server's own spend of a held continuous weapon, so a client that freezes its ammo counter still runs dry.
    pub(super) fire_floor: Option<FireFloor>,
}

// The least a continuous weapon spends while its fire is held: the game spends a round per fired frame, far above this at
// any playable frame rate. A product floor, not a game value.
pub(super) const CONTINUOUS_FIRE_ROUNDS_PER_SEC: f32 = 10.0;
// The most fire-held time one frame interval credits: a lost frame that released the fire must not count as holding it.
pub(super) const CONTINUOUS_FIRE_MAX_STEP: Duration = Duration::from_millis(250);

// Fire-held time on one weapon since `total` was its store total under inventory rev `rev`; the store may hold at most
// `total` minus the floor spend of that time. A frame below that ceiling (an honest one) wins through the usual min.
#[derive(Clone, Copy)]
pub(super) struct FirePace {
    pub(super) debt: f32, // s
    pub(super) at: Instant,
    pub(super) weapon: u32,
}

// A shot whose shooter claims to have hit a player, until its moment has passed on the victim's side.
#[derive(Clone, Copy)]
pub(super) struct PendingHit {
    pub(super) shooter: u32,
    pub(super) ray: Ray,
    pub(super) damage: f32,
    pub(super) at: Instant,
    // Where the victim stood for the ray.
    pub(super) rewound: [f32; 3],
}

// How long what a hit took can take to show in the frames of `c`.
pub(super) fn hit_wait(c: &Client) -> Duration {
    c.reliable.rtt().unwrap_or(UNMEASURED_RTT).min(HIT_SETTLE_MAX_RTT) + HIT_SETTLE_SLACK
}

// How long before the server got it a shot of `c` was aimed at what `c` then saw: what the server relayed a round trip ago
// is what it was looking at when it fired, half a round trip ago.
pub(crate) fn shot_view_age(c: &Client) -> Duration {
    c.reliable.rtt().unwrap_or(Duration::ZERO).min(MAX_SHOT_REWIND)
}

// Where the body of `c` stood for rays aimed at `when`: only one they can matter to, where its frames are. A seated body
// does not stand back: the caller says.
pub(super) fn rewound_body(c: &Client, when: Instant, rays: &[Ray]) -> Option<[f32; 3]> {
    if !c.player.in_world() || c.player.mover.warping() {
        return None;
    }
    let pos = c.player.history.at(when)?;
    near_rays(pos, rays, SHOT_REWIND_REACH).then_some(pos)
}

// Whether `pos` is within `reach` of any of `rays`, each taken on past its end.
pub(super) fn near_rays(pos: [f32; 3], rays: &[Ray], reach: f32) -> bool {
    rays.iter()
        .any(|&(start, end)| dist2_to_segment(pos, start, extended_ray(start, end)) <= reach * reach)
}

// `pos`, no further than `reach` from `center`.
pub(super) fn within_reach(pos: [f32; 3], center: [f32; 3], reach: f32) -> [f32; 3] {
    let dist = dist2(pos, center).sqrt();
    if dist <= reach {
        return pos;
    }
    let share = reach / dist;
    [0, 1, 2].map(|i| center[i] + (pos[i] - center[i]) * share)
}

// Puts `pos` back inside `bounds` (min, max) and drops the speed that points out past an edge it crossed. True if it
// was outside.
pub(super) fn hold_in_bounds(pos: &mut [f32; 3], vel: &mut [f32; 3], (min, max): ([f32; 2], [f32; 2])) -> bool {
    let mut held = false;
    for i in 0..2 {
        if pos[i] < min[i] {
            (pos[i], vel[i], held) = (min[i], vel[i].max(0.0), true);
        } else if pos[i] > max[i] {
            (pos[i], vel[i], held) = (max[i], vel[i].min(0.0), true);
        }
    }
    held
}

// Where a client holding `bounds` puts something at `pos`: past an edge, at the edge.
pub(super) fn within_bounds(mut pos: [f32; 3], bounds: Option<([f32; 2], [f32; 2])>) -> [f32; 3] {
    if let Some(bounds) = bounds {
        hold_in_bounds(&mut pos, &mut [0.0; 3], bounds);
    }
    pos
}

// `start`-`end` as a receiver replays it: past the shooter's end of the ray.
pub(super) fn extended_ray(start: [f32; 3], end: [f32; 3]) -> [f32; 3] {
    let len = dist2(start, end).sqrt();
    if len <= 0.0 {
        return end;
    }
    let scale = (len + SHOT_REPLAY_EXTENSION) / len;
    [0, 1, 2].map(|i| start[i] + (end[i] - start[i]) * scale)
}

#[derive(Clone, Copy)]
pub(super) struct FireFloor {
    pub(super) weapon: u32,
    pub(super) rev: u16,
    pub(super) total: u32,
    pub(super) held: Duration,
    // The last frame that held the fire; None while released.
    pub(super) held_at: Option<Instant>,
}

/// Neutral zero skill floor at connect, so every client agrees on a newcomer; per-slot values come from the gamemode
/// (`set_weapon_skill`) with no protocol change.
pub(super) fn skills_for(_id: u32) -> [u16; WEAPON_SKILL_COUNT] {
    [0; WEAPON_SKILL_COUNT]
}

/// The skill tier a player with `skills` fires `weapon` at.
pub(super) fn tier_of(skills: &[u16; WEAPON_SKILL_COUNT], weapon: u32) -> u8 {
    weapons::skill_tier(weapon, weapons::skill_slot(weapon).map_or(0, |slot| skills[slot]))
}

impl PlayerState {
    /// The most recent synced position (the WeaponShot origin check reads it).
    pub(crate) fn last_pos(&self) -> [f32; 3] {
        self.last_pos
    }

    /// Where it reaches things from (pickups, checkpoints, colshapes): a frozen body has only where it stands, whatever
    /// its frames' allowance for a stop or a fall.
    pub(crate) fn reach_pos(&self) -> [f32; 3] {
        if self.frozen { self.freeze_anchor } else { self.last_pos }
    }

    /// How fast its path says it moves, m a game second, to what it claims: what a projectile it throws takes along.
    pub(crate) fn fire_speed(&self) -> f32 {
        self.last_speed.min(MAX_FIRE_SPEED)
    }

    /// How far from its last synced position this player, on foot, may fire a shot or a projectile from.
    pub(crate) fn fire_reach(&self) -> f32 {
        ON_FOOT_FIRE_REACH + self.moved_in(FIRE_POSITION_LAG)
    }

    /// How far it may have moved in `secs` of real time, m, by its last speed.
    pub(super) fn moved_in(&self, secs: f32) -> f32 {
        self.last_speed.min(MAX_FIRE_SPEED) * secs * self.clock.speed().fastest
    }

    /// `(health, armor)` as the server counts them: what Lua reads, the relay carries and the pickup gate compares.
    pub(crate) fn vital(&self) -> (f32, f32) {
        self.vitals.get()
    }

    /// Streamed to nobody: the gamemode said so, or a free camera flies instead of the body.
    pub(crate) fn is_hidden(&self) -> bool {
        self.hidden || self.edit.is_some()
    }

    /// Server-authoritative life state (the server-domain facade's read view).
    pub(crate) fn is_alive(&self) -> bool {
        self.alive
    }

    /// Admits a PlayerSync `seq`: false for a duplicate or a frame a newer one overtook (UDP reorder), which must not roll
    /// the pause, position or life state back.
    pub(super) fn sync_seq_fresh(&self, seq: u32) -> bool {
        self.last_sync_seq.is_none_or(|last| seq_newer(seq, last))
    }

    pub(crate) fn accept_sync_seq(&mut self, seq: u32) -> bool {
        if self.last_sync_seq.is_some_and(|last| !seq_newer(seq, last)) {
            return false;
        }
        self.last_sync_seq = Some(seq);
        true
    }

    /// Where its world is streamed around: what its camera shows, not where its body stands.
    pub(super) fn stream_center(
        &self,
        players: &IdMap<u32, ([f32; 3], WorldScope)>,
        vehicles: &IdMap<u32, ([f32; 3], WorldScope)>,
    ) -> [f32; 3] {
        match self.camera {
            Camera::Own => self.last_pos,
            Camera::Fixed { pos, .. } => self.camera_move.map_or(pos, |m| m.center(pos)),
            Camera::Spectate { target, .. } => {
                let place = match target {
                    CameraTarget::Player { id, .. } => players.get(&id),
                    CameraTarget::Vehicle(id) => vehicles.get(&id),
                };
                place.map_or(self.last_pos, |p| p.0)
            }
            Camera::Free { pos } => pos,
        }
    }

    /// Where the frame pace measures the distance to a subject from: its body under its own camera, else its stream
    /// center at the last pass.
    pub(super) fn frame_center(&self) -> [f32; 3] {
        match self.camera {
            Camera::Own => self.last_pos,
            _ => self.pass_center,
        }
    }

    /// Whether its camera may show `pos` (ADR 0035): within a cone around the camera front of its latest frame, from
    /// behind `followed`, what its camera follows (its body, or the RC it drives). Always under a camera not its own,
    /// while dead or respawning (the death camera circles the body until the new life's first frame) and before a frame
    /// told where its camera looks: there is no front to go by.
    pub(super) fn may_see(&self, followed: [f32; 3], pos: [f32; 3]) -> bool {
        let front = self.last_cam;
        if !matches!(self.camera, Camera::Own) || !self.alive || self.respawning || front == [0.0; 3] {
            return true;
        }
        let to: [f32; 3] = std::array::from_fn(|i| pos[i] - followed[i] + front[i] * VIEW_APEX_BEHIND);
        let along: f32 = to.iter().zip(front).map(|(t, f)| t * f).sum();
        let length2: f32 = to.iter().map(|t| t * t).sum();
        along >= 0.0 && along * along >= VIEW_HALF_ANGLE_COS * VIEW_HALF_ANGLE_COS * length2
    }

    /// It controls no vehicle: its game is paused, or it is frozen. A vehicle it drives goes to a syncer.
    pub(super) fn inactive(&self) -> bool {
        self.paused || self.frozen
    }

    pub(super) fn move_limits(&self, frame: &Frame, now: Instant) -> MoveLimits {
        let limits = if self.special_action == SPECIAL_ACTION_JETPACK {
            JETPACK_LIMITS
        } else if frame.parachute_stage > 0 && !frame.on_ground && self.held_slot(PARACHUTE_ITEM).is_some() {
            SKYDIVE_LIMITS
        } else {
            FOOT_LIMITS
        };
        // A jump leaves the ground at the same speed whatever the gravity: a lighter body climbs for longer, no faster.
        // One pulled up speeds up to the game's climb limit. A high jump climbs at that limit from its second step: the
        // game's gravity ends it 4.7 m up, within the limits, and a lighter one lets it go on.
        let scale = self.gravity_scale();
        let high_jump = self.high_jump_until.is_some_and(|until| self.clock.least(now) < until);
        if scale > 0.0 && !(high_jump && scale < 1.0) {
            limits
        } else {
            MoveLimits {
                rise_speed: limits.rise_speed.max(AIR_CLIMB_MAX),
                ..limits
            }
        }
    }

    // The body's gravity over the game's.
    pub(super) fn gravity_scale(&self) -> f32 {
        self.gravity_live / DEFAULT_GRAVITY
    }

    // The revision of the next physics command, unless too many wait for the owner; `queue_physics` commits it once
    // the command is enqueued.
    pub(super) fn next_physics_rev(&self) -> Option<u16> {
        (self.physics_pending.len() < PHYSICS_PENDING_MAX).then(|| self.physics_rev.wrapping_add(1))
    }

    pub(super) fn queue_physics(&mut self, rev: u16, event: u32, command: PhysicsCommand, now: Instant) {
        self.physics_rev = rev;
        self.physics_pending.push_back(PendingPhysics {
            rev,
            event,
            sent: now,
            acked: None,
            command,
        });
    }

    // Notes when the owner acked each pending command: `PHYSICS_ACK_GRACE` runs from there.
    pub(super) fn note_physics_acks(&mut self, acked: impl Fn(u32) -> bool, now: Instant) {
        for p in self.physics_pending.iter_mut().filter(|p| p.acked.is_none()) {
            if acked(p.event) {
                p.acked = Some(now);
            }
        }
    }

    // A command counts in the movement check from now. Its client applied a throw at some moment from the send to the
    // arrival of its ack (an ack only bounds the delivery), or to now for an echo before any ack; one neither acked nor
    // echoed it most likely never had.
    pub(super) fn apply_physics(&mut self, p: PendingPhysics, echoed: bool, now: Instant) {
        match p.command {
            PhysicsCommand::Throw(speed) => {
                // An echo proves it applied by now, whatever its ack allows.
                let window = p.acked.map(|t| t + THROW_APPLY_WINDOW);
                let latest = match (window, echoed) {
                    (Some(window), true) => window.min(now),
                    (None, true) => now,
                    (Some(window), false) => window,
                    (None, false) => p.sent,
                };
                let (earliest, latest) = self.clock.span(p.sent, latest, now);
                self.mover.throw(speed, earliest, latest, self.clock.moment(now));
            }
            PhysicsCommand::Gravity(gravity) => {
                self.traits_dirty |= self.gravity_live.to_bits() != gravity.to_bits();
                self.gravity_live = gravity;
            }
        }
        self.airborne = None;
        self.physics_echo = p.rev;
    }

    /// Takes the physics revision a frame echoes: what the commands up to it change counts, in their order. An echo not
    /// past the last one, or past the last sent, changes nothing; a command acked `PHYSICS_ACK_GRACE` ago, or sent
    /// `PHYSICS_SEND_LIMIT` ago, counts anyway.
    pub(crate) fn settle_physics(&mut self, echo: u16, now: Instant) {
        let base = self.physics_echo;
        // How far past the last echo this one reaches: none for one not past it or past the last sent.
        let reach = Some(echo.wrapping_sub(base))
            .filter(|&r| r <= self.physics_rev.wrapping_sub(base))
            .unwrap_or(0);
        while let Some(&p) = self.physics_pending.front()
            && (p.rev.wrapping_sub(base) <= reach
                || p.acked
                    .is_some_and(|t| now.saturating_duration_since(t) >= PHYSICS_ACK_GRACE)
                || now.saturating_duration_since(p.sent) >= PHYSICS_SEND_LIMIT)
        {
            self.physics_pending.pop_front();
            self.apply_physics(p, p.rev.wrapping_sub(base) <= reach, now);
        }
        if reach > self.physics_echo.wrapping_sub(base) {
            self.physics_echo = echo;
        }
    }

    // A throw its client has not applied yet means nothing once the body is put somewhere or sits down.
    pub(super) fn drop_pending_throws(&mut self) {
        self.physics_pending
            .retain(|p| !matches!(p.command, PhysicsCommand::Throw(_)));
    }

    /// Holds a living body's frame to what it can have done since the last, before anything reads the position: seated
    /// (`seat`: its vehicle's position and speed), within reach of its vehicle; else no further than its limits and
    /// `carrier` (the speed of the carrier the frame names and the server took, m/s) let it. Returns what the claim
    /// amounts to, for the gamemode.
    // Whether `check_movement` takes this player's frames to its mover. Its own `alive` buys nothing: a death commits only
    // on its report, and until then a frame goes out as alive.
    fn judges_movement(&self) -> bool {
        self.alive && self.strict_checks
    }

    /// Takes the world properties (`WORLD_PROPERTY_*` bits) its client may run now.
    pub(crate) fn note_world_properties(&mut self, properties: u8, now: Instant) {
        if properties & WORLD_PROPERTY_HIGH_JUMP != 0 {
            self.high_jump_until = Some(self.clock.least(now) + WORLD_PROPERTY_TAIL);
        }
    }

    /// The movement check holds the body at a server move on its way: its frames show where it was before it.
    pub(crate) fn held_by_warp(&self) -> bool {
        self.judges_movement() && self.mover.warping()
    }

    /// Takes the carrier the server accepted for the body after the movement check, or none, and its speed (m/s). A body
    /// without one keeps the speed of the carrier it last stood on for a while; a claim the server refused lends nothing.
    /// `boarded` is the carrier the server took for the frame before the check: its next frame naming it again need not
    /// fit what the body does on its own.
    pub(crate) fn settle_carrier(
        &mut self,
        boarded: Option<Carrier>,
        carrier: Option<Carrier>,
        speed: f32,
        now: Instant,
    ) {
        if carrier.is_none() && self.carrier_speed > 0.0 && self.judges_movement() {
            self.mover.kick(self.carrier_speed, self.clock.moment(now));
        }
        self.boarded = boarded;
        self.carrier = carrier;
        self.carrier_speed = if carrier.is_some() { speed } else { 0.0 };
    }

    /// Whether a frame's position fits what the body may do on its own since the last frame, without what carries it.
    pub(crate) fn fits_on_its_own(&self, frame: &Frame, now: Instant) -> bool {
        !self.judges_movement()
            || self
                .mover
                .fits(frame.pos, &self.move_limits(frame, now), self.clock.moment(now))
    }

    pub(crate) fn check_movement(
        &mut self,
        frame: &mut Frame,
        seat: Option<([f32; 3], f32)>,
        carrier: f32,
        seas: impl IntoIterator<Item = Option<f32>>,
        now: Instant,
    ) -> Option<(SuspicionClass, f32, f32)> {
        if !self.judges_movement() {
            return None;
        }
        if let Some((vehicle_pos, speed)) = seat {
            frame.pos = within_reach(frame.pos, vehicle_pos, SEATED_REACH);
            self.drop_pending_throws();
            self.mover.place(frame.pos, self.clock.moment(now));
            self.seat_speed = Some(speed);
            self.airborne = None;
            self.carrier_speed = 0.0;
            return None;
        }
        // Off its carrier, a jump or a fall keeps the carrier's speed for a while.
        if carrier == 0.0 && self.carrier_speed > 0.0 {
            self.mover.kick(self.carrier_speed, self.clock.moment(now));
        }
        // Out of its seat: it starts from there, at the speed the vehicle had.
        if let Some(speed) = self.seat_speed.take() {
            self.mover
                .place(self.within_world_bounds(self.last_pos), self.clock.moment(now));
            self.mover.kick(speed, self.clock.moment(now));
        }
        let limits = self.move_limits(frame, now);
        // A faster limit ended: the speed it allowed does not end with it.
        if limits.speed < self.limit_speed {
            self.mover.kick(self.limit_speed, self.clock.moment(now));
        }
        self.limit_speed = limits.speed;
        let moved = self
            .mover
            .step(frame.pos, frame.on_ground, &limits, carrier, self.clock.moment(now));
        frame.pos = moved.pos;
        let hung = self.observe_air(frame, carrier, seas, now);
        if moved.jump >= TELEPORT_OVERRUN {
            Some((SuspicionClass::Teleport, moved.jump, TELEPORT_OVERRUN))
        } else if moved.overrun >= SPEED_OVERRUN {
            Some((SuspicionClass::Speed, moved.overrun, SPEED_OVERRUN))
        } else if moved.overrise >= FLY_OVERRISE {
            Some((SuspicionClass::Fly, moved.overrise, FLY_OVERRISE))
        } else {
            hung.map(|secs| (SuspicionClass::Fly, secs, HOVER_TIME.as_secs_f32()))
        }
    }

    // How long in game time this body has hung in the air with nothing to hold it up, once that is too long. A frame that
    // says it stands on the ground is taken at its word: the server has no collision world. `seas` are the sea levels its
    // client may show.
    pub(super) fn observe_air(
        &mut self,
        frame: &Frame,
        carrier: f32,
        seas: impl IntoIterator<Item = Option<f32>>,
        now: Instant,
    ) -> Option<f32> {
        // A warp on its way holds the frame at its target, wherever the body is: a ground warp's in the air.
        let held = frame.on_ground
            || self.mover.warping()
            || self.special_action == SPECIAL_ACTION_JETPACK
            || self.frozen
            || self.current_anim(now).is_some()
            || carrier > 0.0
            || seas.into_iter().any(|sea| water::may_be_in_water(frame.pos, sea));
        if held {
            self.airborne = None;
            return None;
        }
        let z = frame.pos[2];
        let now = self.clock.least(now);
        let Some((since, top)) = self.airborne else {
            self.airborne = Some((now, z));
            return None;
        };
        if z <= top - HOVER_DROP {
            self.airborne = Some((now, z));
            return None;
        }
        let hung = now.saturating_duration_since(since);
        // A lighter body takes longer to come down; one without gravity, or pulled up, never does.
        let scale = self.gravity_scale();
        if scale <= 0.0 {
            return None;
        }
        let limit = Duration::try_from_secs_f32(HOVER_TIME.as_secs_f32() / scale.min(1.0)).ok()?;
        (hung >= limit).then_some(hung.as_secs_f32())
    }

    /// A blast or a vehicle hit it, says its client: its next frames may fly once they show what that took.
    pub(crate) fn note_blow(&mut self, now: Instant) {
        self.blow_claim = Some(now);
        self.settle_blow(now);
    }

    pub(super) fn settle_blow(&mut self, now: Instant) {
        let recent = |t: Instant| now.saturating_duration_since(t) <= BLOW_MATCH;
        let (Some(claim), Some((loss_at, loss))) = (self.blow_claim, self.loss_at) else {
            return;
        };
        if !(recent(claim) && recent(loss_at))
            || self
                .blown_at
                .is_some_and(|t| self.clock.most(now).saturating_duration_since(t) < BLOW_INTERVAL)
        {
            return;
        }
        (self.blow_claim, self.loss_at, self.blown_at) = (None, None, Some(self.clock.most(now)));
        self.mover.kick(
            (BLOW_BASE_SPEED + loss * BLOW_SPEED_PER_LOSS).min(BLOW_SPEED),
            self.clock.moment(now),
        );
        self.airborne = None;
    }

    // The server put it at `pos`: the path and the budget start over there once the client lands.
    pub(super) fn warp_to(&mut self, pos: [f32; 3], now: Instant) {
        self.warp_with(pos, false, now);
    }

    /// As `warp_to`, onto the ground under `pos`, told by the `TeleportPlayer` `event`: its client finds the height.
    pub(super) fn warp_to_ground(&mut self, pos: [f32; 3], event: u32, now: Instant) {
        self.warp_with(pos, true, now);
        self.ground_warp_event = Some(event);
    }

    // The client acked the teleport of the ground warp on its way: its deadline starts.
    pub(super) fn note_warp_ack(&mut self, acked: impl Fn(u32) -> bool, now: Instant) {
        if self.ground_warp_event.is_some_and(acked) {
            self.ground_warp_event = None;
            self.mover.delivered(now);
        }
    }

    fn warp_with(&mut self, pos: [f32; 3], ground: bool, now: Instant) {
        let pos = self.within_world_bounds(pos);
        self.drop_pending_throws();
        self.input.settle();
        self.last_pos = pos;
        self.freeze_anchor = pos;
        self.ground_warp_event = None;
        if ground {
            self.mover.warp_to_ground(pos, self.clock.moment(now));
        } else {
            self.mover.warp(pos, self.clock.moment(now));
        }
        self.history.restart(now);
        self.seat_speed = None;
        self.limit_speed = 0.0;
        self.carrier = None;
        self.carrier_speed = 0.0;
        self.boarded = None;
        self.blow_claim = None;
        self.loss_at = None;
        self.airborne = None;
        self.entrances_held = None;
        self.pending_hits.clear();
        self.hit_ledger.reset();
    }

    /// Takes a frame's vitals into the server's count, in its client's order, before anything reads them. Returns how far
    /// the frame tried to pass the count: nothing in the game heals a player without the server.
    pub(crate) fn observe_vitals(&mut self, frame: &Frame, death_wait: Duration, now: Instant) -> Option<f32> {
        if !self.strict_checks {
            self.vitals.mirror((frame.hp, frame.armor));
            return None;
        }
        if !self.in_life() {
            return None;
        }
        let taken = self
            .vitals
            .frame((frame.hp, frame.armor), frame.vital_rev, frame.damage_seq, now);
        self.book_loss(taken.lost, death_wait, now);
        // The frame may wait for its report.
        self.watch_death();
        taken.raised
    }

    /// Takes a victim's damage report into the count at its place in its client's order.
    pub(super) fn count_report(
        &mut self,
        report: ReportVitals,
        credited: bool,
        floor: f32,
        death_wait: Duration,
        now: Instant,
    ) {
        if self.in_life() && self.strict_checks {
            let lost = self.vitals.report(report, credited, floor, now);
            self.book_loss(lost, death_wait, now);
        }
    }

    /// A frame that waited for its report past the wait counts without it.
    pub(super) fn settle_vitals(&mut self, death_wait: Duration, now: Instant) {
        if self.in_life() && self.strict_checks {
            let lost = self.vitals.settle(now);
            self.book_loss(lost, death_wait, now);
        }
    }

    // What the count lost pays for the hits and the blow that took it; at 0 health the player is dying.
    pub(super) fn book_loss(&mut self, lost: f32, death_wait: Duration, now: Instant) {
        if lost > 0.0 {
            self.hit_ledger.lost(lost, now);
        }
        if lost >= BLOW_MIN_LOSS {
            self.loss_at = Some((now, lost));
            self.settle_blow(now);
        }
        if self.vitals.get().0 <= 0.0 {
            self.doom(now + death_wait, DEFAULT_DEATH_POSE);
        }
    }

    // In a life its client lives too: spawned, alive, and past the first frame of the life.
    pub(super) fn in_life(&self) -> bool {
        self.spawned && self.alive && !self.respawning && !self.spawn_pending
    }

    /// Whether a health or armor command may go to this player: its life is on and not counted out. Its client would drop
    /// the command, or apply it to a life the server no longer counts.
    pub(crate) fn takes_vital_commands(&self) -> bool {
        self.in_life() && self.doom.is_none()
    }

    /// Whether a teleport may go to this player: not from a death the server counts until its client confirms the new
    /// life. Its client cannot move a dead player without ending the death, so it drops a teleport that arrives then.
    pub(crate) fn takes_teleport(&self) -> bool {
        self.alive && !self.respawning && self.doom.is_none()
    }

    // The server counted this life out: past `deadline` without a `DeathReport` it commits the death itself, in `pose`.
    // Of two such deaths the earlier stands: a stealth kill's long wait must not stretch a death the health count gave.
    pub(super) fn doom(&mut self, deadline: Instant, pose: (u8, u16, u16)) {
        self.count_out(Doom {
            deadline,
            pose,
            plays: None,
        });
    }

    // As `doom`, `wait` of real time after `delay` of game time, whatever speeds the game runs at until then.
    pub(super) fn doom_after(&mut self, delay: Duration, wait: Duration, pose: (u8, u16, u16), now: Instant) {
        let played = self.clock.least(now) + delay;
        self.count_out(Doom {
            deadline: self.clock.least_reaches(played, now) + wait,
            pose,
            plays: Some((played, wait)),
        });
    }

    fn count_out(&mut self, doom: Doom) {
        if self.in_life() && self.doom.is_none_or(|d| doom.deadline < d.deadline) {
            self.doom = Some(doom);
            self.watch_death();
        }
    }

    /// Takes the game speeds its client may run at now. A counted death that waits for game time comes at the new ones.
    pub(super) fn note_game_speed(&mut self, speed: GameSpeed, now: Instant) {
        let before = self.clock.speed();
        self.clock.observe(speed, now);
        if speed == before {
            return;
        }
        if let Some(doom) = &mut self.doom
            && let Some((played, wait)) = doom.plays
            && self.clock.least(now) < played
        {
            doom.deadline = self.clock.least_reaches(played, now) + wait;
            self.watch_death();
        }
    }

    /// Puts this life on the death watch for the first moment the server must look at it: a frame's wait for its report
    /// running out, or a counted death's deadline.
    pub(super) fn watch_death(&mut self) {
        let settles = self
            .vitals
            .settles_at()
            .filter(|_| self.in_life() && self.strict_checks);
        let Some(at) = [settles, self.doom.map(|d| d.deadline)].into_iter().flatten().min() else {
            return;
        };
        if self.death_watched.is_none_or(|watched| at < watched) {
            self.death_watched = Some(at);
            self.deaths.push(at, self.id);
        }
    }

    /// The pose of a death the server counted and still waits for.
    pub(crate) fn doom_pose(&self) -> Option<(u8, u16, u16)> {
        self.doom.map(|d| d.pose)
    }

    /// True if `class` may fire again; it then counts as fired.
    pub(crate) fn may_suspect(&mut self, class: SuspicionClass, now: Instant) -> bool {
        let at = &mut self.suspected_at[class as usize];
        if at.is_some_and(|t| now.saturating_duration_since(t) < SUSPICION_INTERVAL) {
            return false;
        }
        *at = Some(now);
        // The body held back after a jump is still far from its claim: that is the same jump, not a speed.
        match class {
            SuspicionClass::Teleport => self.suspected_at[SuspicionClass::Speed as usize] = Some(now),
            SuspicionClass::VehicleTeleport => self.suspected_at[SuspicionClass::VehicleSpeed as usize] = Some(now),
            _ => {}
        }
        true
    }

    /// What a frozen player's frame may report, before anything reads it: no input, and a body within reach of where it
    /// stands (`seat_pos`: the vehicle it sits in). A fall is free. Past the reach the rest of the frame still counts, at
    /// the edge of the reach and without speed.
    pub(crate) fn hold_frozen(&mut self, frame: &mut Frame, seat_pos: Option<[f32; 3]>) {
        // `inactive` keeps it from controlling any vehicle, so a seat cannot carry it anywhere by its own frames.
        if !self.frozen {
            return;
        }
        frame.keys = 0;
        // The mover holds every frame at the warp's target until it lands: a frame pulled into reach here would land it.
        // A ground warp lands where its client found the ground, and the player is held there.
        if seat_pos.is_none() && self.judges_movement() && self.mover.warping() {
            if self.mover.lands_on_ground(frame.pos, frame.on_ground) {
                self.freeze_anchor[2] = frame.pos[2];
            }
            return;
        }
        let (reach, rise) = match seat_pos {
            Some(pos) => {
                self.freeze_anchor = pos;
                (FROZEN_SEATED_REACH, FROZEN_SEATED_REACH)
            }
            None => (FROZEN_REACH, FROZEN_RISE),
        };
        let [ax, ay, az] = self.freeze_anchor;
        let (dx, dy) = (frame.pos[0] - ax, frame.pos[1] - ay);
        let dist = (dx * dx + dy * dy).sqrt();
        let top = az + rise;
        if dist <= reach && frame.pos[2] <= top {
            return;
        }
        if dist > reach {
            frame.pos[0] = ax + dx / dist * reach;
            frame.pos[1] = ay + dy / dist * reach;
        }
        frame.pos[2] = frame.pos[2].min(top);
        frame.vel = [0.0; 3];
        frame.move_state = 0;
    }

    /// Holds a living body's frame inside its world bounds, before anything reads the position: past an edge it counts at
    /// the edge, without the speed that took it out.
    pub(crate) fn hold_world_bounds(&self, frame: &mut Frame) {
        let Some(bounds) = self.world_bounds else {
            return;
        };
        if self.alive {
            hold_in_bounds(&mut frame.pos, &mut frame.vel, bounds);
        }
    }

    /// Whether its world bounds let the player be at `pos`.
    pub(crate) fn world_bounds_allow(&self, pos: [f32; 3]) -> bool {
        self.within_world_bounds(pos) == pos
    }

    pub(super) fn within_world_bounds(&self, pos: [f32; 3]) -> [f32; 3] {
        within_bounds(pos, self.world_bounds)
    }

    // New world bounds may leave the body outside: its client moves it to the edge, and the movement check starts there.
    pub(super) fn rebase_in_world_bounds(&mut self, now: Instant) {
        let held = self.within_world_bounds(self.last_pos);
        if held == self.last_pos {
            return;
        }
        self.input.settle();
        self.last_pos = held;
        if self.mover.warping() {
            self.mover.rewarp(held, self.clock.moment(now));
        } else {
            self.mover.place(held, self.clock.moment(now));
        }
    }

    /// Takes the pause edge of a frame, before anything reads it: a paused player's input is neutral, whatever the frame
    /// says (its body still moves, the world runs under the menu). Returns the edge, at most one every PAUSE_EDGE_INTERVAL.
    pub(crate) fn hold_paused(&mut self, frame: &mut Frame, now: Instant) -> Option<bool> {
        let pause_changed = (frame.paused != self.paused
            && self
                .pause_edge_at
                .is_none_or(|t| now.saturating_duration_since(t) >= PAUSE_EDGE_INTERVAL))
        .then_some(frame.paused);
        if let Some(paused) = pause_changed {
            self.paused = paused;
            self.pause_edge_at = Some(now);
        }
        if self.paused {
            frame.keys = 0;
        }
        pause_changed
    }

    /// Takes the input of an accepted frame for the idle count, after every hold and check on the frame and before
    /// `observe_sync` confirms a new life: `seat` is the seat it sits in and where the server has that vehicle,
    /// `warp_held` whether a server move on its way held the frame or ended with it, `sent` and `acked` what its
    /// reliable lane holds.
    pub(crate) fn observe_input(
        &mut self,
        frame: &Frame,
        seat: Option<(u8, [f32; 3])>,
        warp_held: bool,
        (sent, acked): (u32, impl Fn(u32) -> bool),
        now: Instant,
    ) {
        if warp_held || (self.spawn_pending && frame.alive) {
            self.input.settle_from(now);
        }
        let own_camera = self.camera == Camera::Own;
        // A frame from the menu shows no input even while PAUSE_EDGE_INTERVAL holds back its pause edge.
        let sample = (self.in_world() && frame.alive && !self.paused && !frame.paused).then(|| {
            let moves_itself = !self.frozen && !warp_held && frame.carrier.is_none();
            // A driver's moves are its vehicle's, by the frames of that vehicle: its body's frames show it seated only
            // once its client has the vehicle there.
            let pos = match seat {
                None => Some(frame.pos),
                Some((0, vehicle_pos)) => Some(vehicle_pos),
                Some(_) => None,
            };
            InputSample {
                keys: (!self.frozen).then_some(frame.keys),
                camera: (seat.is_none() && own_camera && frame.cam != [0.0; 3]).then_some(frame.cam),
                pos: pos.filter(|_| moves_itself),
            }
        });
        self.input.observe(sample, &Lane { sent, acked }, now);
    }

    /// The server changed what its camera shows.
    pub(super) fn show_camera(&mut self, camera: Camera) {
        self.camera = camera;
        self.input.settle();
    }

    /// The server took its body away (a freeze, a death): what its last frames held and aimed at is gone, and comes back
    /// only with a fresh frame. The keys' release goes out with its next frame or pass.
    pub(super) fn release_control(&mut self) {
        self.released_keys |= self.keys;
        self.keys = 0;
        self.key_taps = 0;
        self.aim_target = None;
    }

    /// Records the position and returns the SERVER's life state to stamp onto the relayed frame. Death commits only from
    /// the reliable `DeathReport` (ADR 0017) and revival only from a granted respawn; the frame's `alive` is overridden.
    /// While `respawning`, lingering corpse frames keep the prior dead generation, so remotes don't recreate early; the first
    /// alive frame commits the new generation. `just_spawned` marks the first alive frame of a new life, where the caller
    /// fires the spawn hook (the loadout lands once the player is really in the world).
    pub(crate) fn observe_sync(&mut self, frame: &Frame, pause_changed: Option<bool>, now: Instant) -> SyncOutcome {
        let client_alive = frame.alive;
        self.last_frame_at = Some(now);
        // Only a living body moves the player: a corpse's frames (and those of the respawn window) would let a dead
        // player reach pickups, vehicles and victims from wherever it claims to lie.
        if self.alive && client_alive {
            self.last_pos = frame.pos;
            self.history.push(frame.pos, now);
            // Its speed is its claim, to no more than its path shows. The claim is in game time, the path in real time.
            let claimed = frame.vel.iter().map(|v| v * v).sum::<f32>().sqrt() * STEPS_PER_SECOND;
            let shown = self.history.speed(now) / self.clock.speed().slowest;
            self.last_speed = claimed.min(shown + PATH_SPEED_MARGIN);
            // Keep the pose the stealth-kill gate judges from, with the same freshness as the position.
            self.last_yaw = frame.yaw;
            self.last_move_state = frame.move_state;
            self.last_ducked = frame.ducked;
            // A finite frame can still overflow these squares: such a claim keeps the last value.
            let speed = frame.vel.iter().map(|v| v * v).sum::<f32>().sqrt();
            if speed.is_finite() {
                let scale = VEHICLE_MAX_MOVE_SPEED / speed.max(VEHICLE_MAX_MOVE_SPEED);
                self.last_vel = frame.vel.map(|v| v * scale);
            }
            self.last_on_ground = frame.on_ground;
            let cam_len = frame.cam.iter().map(|v| v * v).sum::<f32>().sqrt();
            if cam_len.is_finite() && cam_len > 0.5 {
                self.last_cam = frame.cam.map(|v| v / cam_len);
            }
        }
        // A dead body holds nothing down, whatever its frames say. A taken pause lets go at once: its edge has its own limit.
        let key_release = (self.released_keys != 0).then_some(std::mem::take(&mut self.released_keys));
        let keys = if self.alive && client_alive {
            frame.keys & FRAME_KEYS
        } else {
            0
        };
        // A tap can be a single frame's bit: a press the limit holds back stays owed, or the next frame would erase it.
        // A dead or paused player owes none: a tap before the menu must not fire after it.
        self.key_taps = if self.alive && client_alive && !self.paused {
            self.key_taps | (keys & !self.keys)
        } else {
            0
        };
        let wanted = keys | self.key_taps;
        let key_change = (wanted != self.keys
            && (pause_changed == Some(true) || self.key_free_at.is_none_or(|t| now >= t)))
        .then_some((self.keys, wanted));
        if key_change.is_some() {
            self.key_free_at = Some(now + KEY_EDGE_INTERVAL * (self.keys ^ wanted).count_ones());
            self.keys = wanted;
            self.key_taps = 0;
        }
        // Only a living body burns: a corpse or respawn-window frame puts the fire out at once, unthrottled.
        if !(self.alive && client_alive) {
            self.on_fire = false;
        } else if frame.on_fire != self.on_fire
            && self
                .fire_edge_at
                .is_none_or(|t| now.saturating_duration_since(t) >= FIRE_EDGE_INTERVAL)
        {
            self.on_fire = frame.on_fire;
            self.fire_edge_at = Some(now);
        }
        // The owner can only report its special action gone (a dropped jetpack), and only for the current rev: a frame
        // from before the set, or one claiming an action, changes nothing. The cuffs restrain it, so only the server takes
        // them off.
        if self.alive
            && client_alive
            && !self.respawning
            && !self.cuffed()
            && frame.special_rev == self.special_rev
            && frame.special_action == SPECIAL_ACTION_NONE
        {
            self.special_action = SPECIAL_ACTION_NONE;
        }
        // A use of the action's item counts from a frame of the current rev that still shows the action, at most once per
        // SPECIAL_USE_INTERVAL: uses a faster client claims merge into the next one.
        let mut item_used = None;
        if self.alive
            && client_alive
            && !self.respawning
            && frame.special_rev == self.special_rev
            && special_action_holds_item(self.special_action)
            && frame.special_action == self.special_action
            && frame.special_uses != self.special_uses
            && self
                .special_use_at
                .is_none_or(|t| self.clock.most(now).saturating_duration_since(t) >= SPECIAL_USE_INTERVAL)
        {
            self.special_uses = frame.special_uses;
            self.special_use_at = Some(self.clock.most(now));
            item_used = Some(self.special_action);
        }
        // Gate on the server's own `alive` too: a player can die before its first alive frame, leaving spawn_pending set,
        // and a stale or forged alive frame must not surface a spawn for a player the server holds dead.
        let just_spawned = self.alive && client_alive && self.spawn_pending;
        if just_spawned {
            self.spawn_pending = false;
            // Reports up to the seq the new life's first frame carries are the old life's, however late they come. A
            // client claiming more only refuses its own next reports, and no more than `LIFE_REPORT_FENCE_MAX` of them.
            let fence = frame
                .damage_seq
                .min(self.last_damage_seq.saturating_add(LIFE_REPORT_FENCE_MAX));
            self.last_damage_seq = self.last_damage_seq.max(fence);
        }
        let held = frame.weapon as u32;
        let firing_continuous = self.alive
            && client_alive
            && !self.cuffed()
            && is_continuous_damage_weapon(held)
            && frame.keys & KEY_FIRE != 0
            && matches!(self.shot_inventory_gate(held), ShotInventoryGate::Ok);
        if firing_continuous {
            self.record_area_cause(held, frame.pos, now);
        }
        self.spend_continuous_fire(firing_continuous.then_some(held), now);
        // Reconcile the weapon store only from a frame of the CURRENT life (both alive, not the respawn window) that echoes the
        // CURRENT rev.
        let mut weapon_switch = None;
        if self.alive && client_alive && !self.respawning && frame.weapon_rev == self.weapon_rev {
            self.observe_weapon_state(frame.weapon as u32, frame.clip, frame.total);
            // A change past the budget stays owed: the next frame finds it still different.
            if self.armed_weapon != self.surfaced_armed && self.switch_budget.allow(now) {
                weapon_switch = Some((self.surfaced_armed, self.armed_weapon));
                self.surfaced_armed = self.armed_weapon;
            }
        }
        let reload = self.observe_reload(frame, client_alive, now);
        if self.respawning {
            if client_alive {
                self.respawning = false; // client confirmed the authorized new life: commit the new generation
                return SyncOutcome {
                    alive: self.alive,
                    epoch: self.life_epoch,
                    just_spawned,
                    pause_changed,
                    weapon_switch,
                    key_release,
                    key_change,
                    reload,
                    item_used: None,
                };
            } else {
                // Granted but unconfirmed: keep relaying the prior DEAD generation (life_epoch was bumped at
                // grant) so a still-in-flight corpse frame can't trip the remote's epoch-keyed recreate early.
                return SyncOutcome {
                    alive: false,
                    epoch: self.life_epoch.wrapping_sub(1),
                    just_spawned,
                    pause_changed,
                    weapon_switch,
                    key_release,
                    key_change,
                    reload,
                    item_used: None,
                };
            }
        }
        SyncOutcome {
            alive: self.alive,
            epoch: self.life_epoch,
            just_spawned,
            pause_changed,
            weapon_switch,
            key_release,
            key_change,
            reload,
            item_used,
        }
    }

    /// The weapon whose reload this frame started: a non-melee weapon it holds with ammo left, in a frame of the current life
    /// and inventory revision, at most every RELOAD_EDGE_INTERVAL. Only `state` is the sender's word.
    pub(super) fn observe_reload(&mut self, frame: &Frame, client_alive: bool, now: Instant) -> Option<u32> {
        let current = self.alive && client_alive && !self.respawning && frame.weapon_rev == self.weapon_rev;
        let held = frame.weapon as u32;
        let control = self.in_control();
        let reloading = current
            && frame.state == WEAPON_STATE_RELOADING
            && held == self.armed_weapon
            && !is_melee_weapon(held)
            && matches!(self.shot_inventory_gate(held), ShotInventoryGate::Ok);
        // A reload seen without control raises nothing, now or when control returns: it may have begun before.
        let started = reloading
            && control
            && !self.reloading
            && self
                .reload_edge_at
                .is_none_or(|t| self.clock.most(now).saturating_duration_since(t) >= RELOAD_EDGE_INTERVAL);
        if started {
            self.reload_edge_at = Some(self.clock.most(now));
        }
        self.reloading = reloading && (self.reloading || started || !control);
        started.then_some(held)
    }

    /// In the world and alive, its spawn confirmed.
    pub(super) fn in_world(&self) -> bool {
        self.is_spawned() && self.alive && !self.spawn_pending
    }

    /// It has control of its body: what its keys and aim say count.
    pub(super) fn in_control(&self) -> bool {
        self.in_world() && !self.paused && !self.frozen
    }

    /// What it is doing in the world, `seat` being the one it holds. A granted spawn counts once its client confirms it,
    /// like `player_spawn`.
    pub(super) fn life_state(&self, seat: Option<u8>) -> PlayerLifeState {
        if !self.is_spawned() {
            return PlayerLifeState::PreSpawn;
        }
        // A spectate camera lives through a death, and `player_death` tells of the body.
        if matches!(self.camera, Camera::Spectate { .. }) {
            return PlayerLifeState::Spectating;
        }
        if !self.alive || (self.spawn_pending && self.respawning) {
            return PlayerLifeState::Dead;
        }
        if self.spawn_pending {
            return PlayerLifeState::PreSpawn;
        }
        match seat {
            Some(0) => PlayerLifeState::Driver,
            Some(_) => PlayerLifeState::Passenger,
            None => PlayerLifeState::OnFoot,
        }
    }

    pub(super) fn summary(&self, now: Instant) -> PlayerSummary {
        PlayerSummary {
            id: self.id,
            skin: self.skin,
            variant: self.variant,
            name: self.name,
            alive: self.is_alive(),
            spawned: self.is_spawned(),
            paused: self.paused(),
            idle: self.input.idle(now),
            pos: self.last_pos(),
            health: self.vital().0,
            armor: self.vital().1,
            money: self.money,
            walk_style: self.walk_style,
            fight_style: self.fight_style,
            headless: self.headless,
            damage_proof: self.damage_proof.classes(),
            ghost: self.ghost,
            visible: !self.hidden,
            frozen: self.frozen_by_mode,
            disabled_controls: self.disabled_controls,
            nametag: self.nametag,
            camera: self.camera,
            team: self.team,
            on_fire: self.on_fire,
            special_action: self.special_action,
            gravity: self.gravity,
            drunk_level: self.drunk_level,
            stamina: self.stamina,
            lung_capacity: self.lung_capacity,
            world_bounds: self.world_bounds,
            heading: self.last_yaw,
            velocity: self.last_vel.map(|v| v * STEPS_PER_SECOND),
            ducked: self.last_ducked,
            on_ground: self.last_on_ground,
            camera_front: self.last_cam,
            keys: self.keys,
            wanted: self.wanted,
            scope: self.scope,
            anim: self.current_anim(now),
            weapons: self.weapon_store().0,
            armed_weapon: self.weapon_store().1,
            skills: self.skills,
        }
    }

    /// The client's game is paused (its latest PlayerSync).
    pub(crate) fn paused(&self) -> bool {
        self.paused
    }

    /// The server's special action is the cuffs: the player's hands take no weapon, blow or kill.
    pub(crate) fn cuffed(&self) -> bool {
        self.special_action == SPECIAL_ACTION_CUFFED
    }

    /// A seat ends the special action, as the owner's client drops it there; the cuffs stay on a passenger.
    pub(super) fn take_seat(&mut self, seat: u8) {
        if !(self.cuffed() && seat != 0) {
            self.special_action = SPECIAL_ACTION_NONE;
            self.special_uses = 0;
            self.special_use_at = None;
        }
    }

    /// What the frame of a player whose hands the server's special action keeps busy (an item, the cuffs, urinating) may
    /// report, before anything reads it: neither fire nor aim, and the fists.
    pub(crate) fn hold_busy_hands(&self, frame: &mut Frame) {
        let busy = special_action_holds_item(self.special_action)
            || matches!(self.special_action, SPECIAL_ACTION_CUFFED | SPECIAL_ACTION_URINATE);
        if busy {
            frame.keys &= !(KEY_FIRE | KEY_AIM);
            frame.weapon = 0;
        }
    }

    /// What the frame of a player with disabled controls may report, before anything reads it: none of their keys, no
    /// sprint, no crouch it was not already in, no firing weapon.
    pub(crate) fn hold_disabled_controls(&self, frame: &mut Frame) {
        frame.keys &= !control_keys(self.disabled_controls);
        if self.control_disabled(CONTROL_SPRINT) && frame.move_state == MOVE_STATE_SPRINT {
            frame.move_state = MOVE_STATE_RUN;
        }
        // A crouch the player was in when it lost the control lasts until it stands up.
        if self.control_disabled(CONTROL_CROUCH) && frame.ducked && !self.last_ducked {
            frame.ducked = false;
        }
        if self.control_disabled(CONTROL_FIRE) && matches!(frame.state, WEAPON_STATE_FIRING | WEAPON_STATE_MELEE_HIT) {
            frame.state = WEAPON_STATE_READY;
        }
    }

    /// The gamemode disabled `controls`: their keys are let go at once and a press of theirs still owed is dropped.
    /// Returns the keys before and after when one of them was down.
    pub(super) fn drop_control_keys(&mut self, controls: u16) -> Option<(u32, u32)> {
        let keys = control_keys(controls);
        self.key_taps &= !keys;
        let previous = self.keys;
        if previous & keys == 0 {
            return None;
        }
        self.keys &= !keys;
        Some((previous, self.keys))
    }

    /// Whether the gamemode took any of `controls` (`CONTROL_*`) away from the player.
    pub(crate) fn control_disabled(&self, controls: u16) -> bool {
        self.disabled_controls & controls != 0
    }

    /// The client's living ped burns (its frames, edge-throttled).
    pub(crate) fn on_fire(&self) -> bool {
        self.on_fire
    }

    /// Puts the server's special action on a relayed frame with the item uses it accepted; the sender's jetpack controls
    /// ride only with a jetpack, clamped to the game's range.
    pub(crate) fn relay_special_action(&self, frame: &mut Frame) {
        frame.special_action = self.special_action;
        frame.special_uses = if special_action_holds_item(self.special_action) {
            self.special_uses
        } else {
            0
        };
        if self.special_action == SPECIAL_ACTION_JETPACK {
            frame.jet_strafe = frame.jet_strafe.clamp(-JET_STRAFE_MAX, JET_STRAFE_MAX);
            frame.jet_angle = frame.jet_angle.clamp(-JET_ANGLE_MAX, JET_ANGLE_MAX);
        } else {
            frame.jet_thrust = 0;
            frame.jet_stop = false;
            frame.jet_strafe = 0.0;
            frame.jet_angle = 0.0;
        }
    }

    /// ADR 0022: true once the connect `SpawnPlayer` has been granted (the player left PreSpawn and
    /// materialized). `PlayerSync` is dropped until then.
    pub(crate) fn is_spawned(&self) -> bool {
        self.spawned
    }

    // --- server-owned weapon inventory (ADR 0024) ---------------------------------------

    /// The slot content currently holding `weapon`, if any. Type-keyed (not slot-keyed): a replaced slot no
    /// longer "holds" the evicted type.
    pub(super) fn held_slot_mut(&mut self, weapon: u32) -> Option<&mut WeaponSlot> {
        weapons::slot_for(weapon)
            .and_then(|s| self.weapons[s].as_mut())
            .filter(|w| w.weapon_type == weapon)
    }

    pub(crate) fn held_slot(&self, weapon: u32) -> Option<&WeaponSlot> {
        weapons::slot_for(weapon)
            .and_then(|s| self.weapons[s].as_ref())
            .filter(|w| w.weapon_type == weapon)
    }

    /// The inventory weapon a projectile is spent from: a thrown one (16/17/18/39) is the held weapon; a rocket (19) comes
    /// from whichever launcher holds the heavy slot (36 if held, else 35). Both are valid: an unlocked heat-seek launcher
    /// fires a plain rocket 19; the locked missile (20) is a different type and never
    /// comes here. Returns 35 when nothing is held, so the gate reports `NotHeld`.
    pub(crate) fn projectile_backing_weapon(&self, projectile: u32) -> u32 {
        match projectile {
            19 => {
                if self.held_slot(36).is_some() {
                    36
                } else {
                    35
                }
            }
            20 => 36,
            _ => projectile,
        }
    }

    /// Read-only inventory + held weapon for the facade view.
    pub(crate) fn weapon_store(&self) -> ([Option<WeaponSlot>; WEAPON_SLOT_COUNT], u32) {
        (self.weapons, self.armed_weapon)
    }

    /// The rev value the NEXT enqueued weapon mutation will carry. The caller stamps it on the packet, then
    /// commits the matching `apply_*` (which sets `weapon_rev` to it) only after a successful enqueue.
    pub(crate) fn next_weapon_rev(&self) -> u16 {
        self.weapon_rev.wrapping_add(1)
    }

    /// Give with the game's own ammo semantics (ADR 0024): re-giving the same weapon ADDS ammo; a different weapon in a
    /// shared-ammo slot (shotguns, SMGs, assault rifles) carries the displaced total over; other slots replace. Without this a
    /// shared-slot swap would leave the store below the client's pooled total, and the downward-only frame merge could never
    /// recover it. Capped at MAX_WEAPON_AMMO (the u16 echo). The clip is seeded from `clip` (the player's clip size of the
    /// weapon) and converges from the owner's frames. `set_as_current` arms it, except the parachute.
    pub(crate) fn apply_give_weapon(&mut self, weapon: u32, ammo: u32, clip: u32, set_as_current: bool, rev: u16) {
        if let Some(slot) = weapons::slot_for(weapon) {
            let carried = match self.weapons[slot] {
                Some(prev) if prev.weapon_type == weapon || weapons::slot_shares_ammo(slot) => prev.total_ammo,
                _ => 0,
            };
            let total = ammo.saturating_add(carried).min(MAX_WEAPON_AMMO);
            self.weapons[slot] = Some(WeaponSlot {
                weapon_type: weapon,
                total_ammo: total,
                clip_ammo: total.min(clip),
            });
            const WEAPON_PARACHUTE: u32 = 46;
            if set_as_current && weapon != WEAPON_PARACHUTE {
                self.armed_weapon = weapon;
            }
        }
        self.weapon_rev = rev;
    }

    /// Take: drops the weapon if held (recipient-side it is a no-op otherwise — the rev still
    /// advances, because the packet was sent and the client echoes its rev after the no-op apply too).
    pub(crate) fn apply_take_weapon(&mut self, weapon: u32, rev: u16) {
        if let Some(s) = weapons::slot_for(weapon)
            && self.weapons[s].is_some_and(|w| w.weapon_type == weapon)
        {
            self.weapons[s] = None;
            if self.armed_weapon == weapon {
                self.armed_weapon = 0; // the client falls back to fists
            }
        }
        self.weapon_rev = rev;
    }

    /// Set-ammo: absolute total; explicit `clip` is clamped to the new total, an unspecified
    /// one keeps the old clip under the same clamp (mirroring the client's clip<=total behavior).
    pub(crate) fn apply_set_ammo(&mut self, weapon: u32, ammo: u32, clip: Option<u16>, rev: u16) {
        if let Some(w) = self.held_slot_mut(weapon) {
            w.total_ammo = ammo;
            w.clip_ammo = clip.map_or(w.clip_ammo, u32::from).min(ammo);
        }
        self.weapon_rev = rev;
    }

    pub(crate) fn apply_clear_weapons(&mut self, rev: u16) {
        self.weapons = [None; WEAPON_SLOT_COUNT];
        self.armed_weapon = 0;
        self.weapon_rev = rev;
    }

    /// Set-armed: 0 arms fists; a held type arms it; an unheld type is a recipient-side
    /// no-op the store mirrors by not changing `armed_weapon`.
    pub(crate) fn apply_set_armed(&mut self, weapon: u32, rev: u16) {
        if weapon == 0 {
            self.armed_weapon = 0;
        } else if self.held_slot(weapon).is_some() {
            self.armed_weapon = weapon;
        }
        self.weapon_rev = rev;
    }

    /// Frame reconcile with the CURRENT rev only (ADR 0024): armed moves within the inventory, the active weapon's ammo
    /// only DOWN; an observation can spend but never grant or refill. The clip moves freely under the total (a reload).
    pub(super) fn observe_weapon_state(&mut self, weapon: u32, clip: u16, total: u16) {
        if weapon == 0 {
            self.armed_weapon = 0; // fists: always legitimate
            return;
        }
        let Some(w) = self.held_slot_mut(weapon) else {
            return; // not in the server inventory: a stale post-take frame or a fabricated weapon — ignore
        };
        w.total_ammo = w.total_ammo.min(u32::from(total));
        w.clip_ammo = u32::from(clip).min(w.total_ammo);
        self.armed_weapon = weapon;
    }

    /// The skill tier the player fires `weapon` at, by its server-owned skills (as its client's game picks it).
    pub(crate) fn weapon_tier(&self, weapon: u32) -> u8 {
        tier_of(&self.skills, weapon)
    }

    /// The tiers a shot of `weapon` arriving at `now` may have been fired at: the current one, and the one before the
    /// latest skill changes for `SKILL_CHANGE_GRACE` after them.
    pub(crate) fn weapon_tiers(&self, weapon: u32, now: Instant) -> (u8, Option<u8>) {
        let previous = self
            .previous_skills
            .filter(|(_, at)| now.duration_since(*at) < SKILL_CHANGE_GRACE)
            .map(|(skills, _)| tier_of(&skills, weapon));
        (self.weapon_tier(weapon), previous)
    }

    /// Shot inventory gate: the shooter must hold the weapon with ammo left. Checked BEFORE the
    /// geometry/rate gates; the decrement happens in `consume_shot_ammo` only once the shot is fully accepted.
    pub(crate) fn shot_inventory_gate(&self, weapon: u32) -> ShotInventoryGate {
        match self.held_slot(weapon) {
            None => ShotInventoryGate::NotHeld,
            Some(w) if w.total_ammo == 0 => ShotInventoryGate::NoAmmo,
            Some(_) => ShotInventoryGate::Ok,
        }
    }

    /// Accepted shot: one ammo down (one trigger pull, multi-pellet included), and firing proves holding, so strict "shot
    /// weapon == stored armed" is deliberately not required (the shot can outrun the frame after a switch).
    pub(crate) fn consume_shot_ammo(&mut self, weapon: u32) {
        if let Some(w) = self.held_slot_mut(weapon) {
            w.total_ammo = w.total_ammo.saturating_sub(1);
            w.clip_ammo = w.clip_ammo.saturating_sub(1).min(w.total_ammo);
        }
        self.armed_weapon = weapon;
    }

    /// Credits the interval since the last fire-held frame to the continuous weapon it held and caps that weapon's store at
    /// the floor spend; `firing` is the continuous weapon this frame holds the fire of. A store mutation (new rev) or another
    /// weapon starts a fresh floor from the store as it is.
    pub(super) fn spend_continuous_fire(&mut self, firing: Option<u32>, now: Instant) {
        let now = self.clock.least(now);
        if self.fire_floor.is_some_and(|f| f.rev != self.weapon_rev) {
            self.fire_floor = None;
        }
        if let Some(mut f) = self.fire_floor {
            if let Some(at) = f.held_at {
                f.held += now.saturating_duration_since(at).min(CONTINUOUS_FIRE_MAX_STEP);
            }
            let spent = (f.held.as_secs_f32() * CONTINUOUS_FIRE_ROUNDS_PER_SEC) as u32;
            if let Some(w) = self.held_slot_mut(f.weapon) {
                w.total_ammo = w.total_ammo.min(f.total.saturating_sub(spent));
                w.clip_ammo = w.clip_ammo.min(w.total_ammo);
            }
            f.held_at = None;
            self.fire_floor = Some(f);
        }
        if let Some(weapon) = firing {
            match &mut self.fire_floor {
                Some(f) if f.weapon == weapon => f.held_at = Some(now),
                _ => {
                    let total = self.held_slot(weapon).map_or(0, |w| w.total_ammo);
                    self.fire_floor = Some(FireFloor {
                        weapon,
                        rev: self.weapon_rev,
                        total,
                        held: Duration::ZERO,
                        held_at: Some(now),
                    });
                }
            }
        }
    }

    /// The weapon part of a relayed frame from the server store (ADR 0024): a weapon outside the inventory shows as the held
    /// one, the ammo is the store's, and the fire of a weapon with no ammo left is dropped, so the others' copies of the
    /// sender neither wield nor fire what the server never gave it.
    pub(crate) fn relay_weapon_state(&self, frame: &mut Frame) {
        let reported = u32::from(frame.weapon);
        let weapon = if reported == 0 || self.held_slot(reported).is_some() {
            reported
        } else {
            self.armed_weapon
        };
        let slot = self.held_slot(weapon);
        // Ids fit: the store holds only weapon types (<= 46) and u16 ammo (`MAX_WEAPON_AMMO`).
        frame.weapon = weapon as u8;
        frame.clip = slot.map_or(0, |w| w.clip_ammo as u16);
        frame.total = slot.map_or(0, |w| w.total_ammo as u16);
        if weapons::clip_size_for(weapon) > 0 && slot.is_none_or(|w| w.total_ammo == 0) {
            frame.keys &= !KEY_FIRE;
        }
    }

    /// What the players it is shown to show on its copy besides the frame.
    pub(super) fn traits(&self) -> PlayerTraits {
        PlayerTraits {
            skin: self.skin,
            variant: self.variant,
            walk_style: self.walk_style,
            fight_style: self.fight_style,
            headless: self.headless,
            damage_group: self.damage_group,
            gravity: self.gravity_live,
            damage_proof: self.damage_proof.classes(),
            ghost: self.ghost,
        }
    }

    /// Arms the connect spawn-info (ADR 0023). Only in PreSpawn (respawn owns re-spawning); re-arming before the grant is
    /// allowed. False if already spawned.
    pub(crate) fn arm_connect_spawn(&mut self, spawn: SpawnPoint, skin: u32, variant: u16) -> bool {
        if self.spawned {
            return false;
        }
        self.connect_spawn = Some(ConnectSpawn { spawn, skin, variant });
        true
    }

    /// Commits the connect spawn: adopt the armed appearance, enter the spawn point's interior at the point and mark the
    /// player Spawned. `None` if nothing is armed (the request is just a PreSpawn keepalive). Idempotent across retries.
    pub(crate) fn grant_connect_spawn(&mut self, now: Instant) -> Option<ConnectSpawn> {
        let cs = self.connect_spawn?;
        self.traits_dirty |= self.skin != cs.skin || self.variant != cs.variant;
        self.skin = cs.skin;
        self.variant = cs.variant;
        // A retry of the grant must not take back what the gamemode gave since the first.
        if !self.spawned {
            self.vitals.start_life();
        }
        self.spawned = true;
        // A PreSpawn player holds no seat or RC, so entering another interior vacates nothing.
        (self.scope.interior, self.scope.instance) = (cs.spawn.interior, 0);
        self.warp_to(cs.spawn.pos, now);
        Some(cs)
    }

    /// True only while the connect spawn awaits its first alive confirmation (alive, spawn_pending, not respawning):
    /// re-grant SpawnPlayer while true, drop it after, so this is no second spawn path outside the state machine.
    pub(crate) fn awaiting_connect_spawn(&self) -> bool {
        self.alive && self.spawn_pending && !self.respawning
    }

    /// The LIVE current animation, gated by the timed expiry. THE read path for every consumer: an animation that ran out
    /// on the clients must be invisible here.
    pub(crate) fn current_anim(&self, now: Instant) -> Option<AnimState> {
        self.anim.filter(|a| !a.expired(self.clock.least(now)))
    }

    /// `current_anim` with how much game time it has played.
    pub(super) fn playing_anim(&self, now: Instant) -> Option<(AnimState, Duration)> {
        self.current_anim(now)
            .map(|a| (a, self.clock.least(now).saturating_duration_since(a.started_at)))
    }

    /// Mirrors the client movement cancel onto the stored animation: every client clears an interruptable non-freeze anim
    /// when the subject holds a movement key, and the server sees the same keys in each frame, so stored state converges.
    pub(crate) fn anim_movement_cancel(&mut self, keys: u32) {
        // The four direction-level bits of `Frame.keys` (forward/backward/left/right) — the same mask the
        // client policy cancels on.
        const MOVE_KEYS_MASK: u32 = 0x000F;
        if let Some(a) = &self.anim
            && a.flags & (ANIM_FLAG_FREEZE | ANIM_FLAG_DONT_INTERRUPT) == 0
            && keys & MOVE_KEYS_MASK != 0
        {
            self.anim = None;
        }
    }

    /// Commits the victim-authoritative death from a `DeathReport`, the SOLE death-commit path (ADR 0017). Only the first
    /// commit per life counts and nothing commits while respawning. True only for the committing call, so `PlayerWasted` goes
    /// out once.
    pub(crate) fn commit_death(&mut self, now: Instant) -> bool {
        // Before its connect spawn the player is in no world to die in (ADR 0023).
        if self.spawned && self.alive && !self.respawning {
            self.alive = false;
            self.doom = None;
            self.release_control();
            self.death_at = Some(now);
            // Hits it may not have shown the loss of: it felt them, it died.
            self.pending_hits.clear();
            self.hit_ledger.reset();
            self.on_fire = false; // a corpse does not burn: the death hook already reads it out
            // Death ends the special action on every copy (the owner drops it with its death, the relay with the
            // server's value).
            self.special_action = SPECIAL_ACTION_NONE;
            // Death ends the stored animation everywhere (the death pose replaces it on every
            // client), so drop the server state too - a stream-in must not replay a corpse's anim.
            self.anim = None;
            true
        } else {
            false
        }
    }

    /// Commits the death its victim reported. A report in the respawn window comes from the granted life: the client asks
    /// for a respawn only once the server has acked the report of the death before, so it applied the grant and died again
    /// before a frame of the new life arrived. That life raises no spawn event.
    pub(crate) fn commit_reported_death(&mut self, now: Instant) -> bool {
        self.respawning = false;
        self.commit_death(now)
    }

    /// respawn policy gate: dead AND has stayed dead at least the required delay. The delay is the gamemode's
    /// per-death decision if one was set, else the core `MIN_RESPAWN_TIME` fallback.
    pub(crate) fn respawn_eligible(&self, now: Instant) -> bool {
        let delay = self.pending_respawn.map_or(MIN_RESPAWN_TIME, |d| d.delay);
        self.spawned && self.death_at.is_some_and(|t| now.saturating_duration_since(t) >= delay)
    }

    /// Records the gamemode's per-death respawn decision (delay + spawn). Overrides the core fallback
    /// until consumed on the grant.
    pub(crate) fn set_respawn(&mut self, delay: Duration, spawn: SpawnPoint) {
        self.pending_respawn = Some(RespawnDecision { delay, spawn });
    }

    /// The spawn point the gamemode chose for this death, if any (else the caller uses the core
    /// SpawnPolicy point). Read at the grant to resolve where to respawn.
    pub(crate) fn pending_respawn_spawn(&self) -> Option<SpawnPoint> {
        self.pending_respawn.map(|d| d.spawn)
    }

    /// The spawn point resolved at the in-flight grant, for an idempotent re-send in the `respawning`
    /// window. `None` if no grant has happened this life (the caller falls back to the core SpawnPolicy point).
    pub(crate) fn granted_spawn(&self) -> Option<SpawnPoint> {
        self.granted_spawn
    }

    /// The generation of the current life, raised by each respawn grant.
    pub(crate) fn life_epoch(&self) -> u16 {
        self.life_epoch
    }

    /// True while a respawn is granted but unconfirmed (no first alive=true yet). A repeated request in
    /// this window re-sends the SAME grant (UDP may have lost the first one).
    pub(crate) fn is_respawning(&self) -> bool {
        self.respawning
    }

    /// Authorized respawn: alive with a NEW life generation and reset combat correlation, so a previous life's shot/credit
    /// can't carry over. `spawn` (gamemode decision or SpawnPolicy) is stored so a re-sent grant carries the same point; the
    /// per-death decision is consumed. Returns the new life epoch and whether the spawn is in another interior.
    pub(crate) fn grant_respawn(&mut self, spawn: SpawnPoint, now: Instant) -> (u16, bool) {
        let interior_changes = self.scope.interior != spawn.interior || self.scope.instance != 0;
        self.alive = true;
        self.life_epoch = self.life_epoch.wrapping_add(1);
        self.death_at = None;
        self.respawning = true; // awaiting the client's alive=true confirmation; re-send a lost grant until then
        self.spawn_pending = true; // owe a spawn edge, fired on the confirming alive=true (same as connect)
        self.granted_spawn = Some(spawn);
        // The new life starts in the spawn point's interior (the client sets its area from the grant) at the spawn, so
        // streaming follows it there at once. The death already took it out of its seat and RC; the virtual world stays.
        (self.scope.interior, self.scope.instance) = (spawn.interior, 0);
        self.warp_to(spawn.pos, now);
        self.pending_respawn = None; // consumed: the grant locks in delay (elapsed) and spawn (stored above)
        self.death_fence = None;
        self.combat.start_life();
        self.vitals.start_life();
        self.last_melee_hit = None;
        self.last_stealth_kill = None;
        self.stealth_pending = None; // a new life is not the doomed victim of the old one
        self.credited_shots.clear();
        self.last_damage = None; // a new life starts with no kill attribution
        self.vehicle_kill = None;
        self.tick_credits.clear();
        self.lethal_tick_reported = false;
        // Clear the store at the grant, not at the alive confirm: a give between the two then lands after the clear on both
        // sides in delivery order. `weapon_rev` stays (no packet carries this mutation).
        self.weapons = [None; WEAPON_SLOT_COUNT];
        self.armed_weapon = 0;
        self.surfaced_armed = 0;
        self.fire_floor = None;
        // The old life's fire is not this one's: the first alive frame is taken unthrottled.
        self.on_fire = false;
        self.fire_edge_at = None;
        (self.life_epoch, interior_changes)
    }

    // Melee cadence check, read-only: the claim happens after the victim's dedup commits, so rejected spam advances no
    // state and the window runs from the last CREDITED hit.
    // A swing takes game time; a blow `summed` by its client comes in real time.
    pub(super) fn melee_cadence_ok(&self, min_interval: Duration, summed: bool, now: Instant) -> bool {
        self.last_melee_hit.is_none_or(|last| {
            let since = if summed {
                now.saturating_duration_since(last.real)
            } else {
                self.clock.most(now).saturating_duration_since(last.game)
            };
            since >= min_interval
        })
    }

    /// Read views for the stealth-kill gate (the fields are private to `PlayerState`).
    pub(crate) fn last_yaw(&self) -> f32 {
        self.last_yaw
    }

    pub(crate) fn last_move_state(&self) -> u8 {
        self.last_move_state
    }

    pub(crate) fn last_ducked(&self) -> bool {
        self.last_ducked
    }

    pub(crate) fn armed_weapon(&self) -> u32 {
        self.armed_weapon
    }

    pub(super) fn stealth_cadence_ok(&self, min_interval: Duration, now: Instant) -> bool {
        self.last_stealth_kill
            .is_none_or(|t| self.clock.most(now).saturating_duration_since(t) >= min_interval)
    }

    pub(super) fn record_stealth_kill(&mut self, now: Instant) {
        self.last_stealth_kill = Some(self.clock.most(now));
    }

    /// The accepted stealth kill that still owns this player as its victim (its animation has not yet killed the
    /// ped): blocks a second kill and, while live, attributes the death. `None` once the window lapses.
    pub(super) fn stealth_pending(&self, now: Instant) -> Option<StealthPending> {
        self.stealth_pending.filter(|p| self.clock.least(now) < p.until)
    }

    // An accepted damage: the last damager, and it ends a pending vehicle kill.
    pub(super) fn record_damage(&mut self, damage: LastDamage) {
        self.last_damage = Some(damage);
        self.vehicle_kill = None;
    }

    pub(super) fn vehicle_kill(&self, now: Instant) -> Option<LastDamage> {
        self.vehicle_kill.filter(|&(_, until)| now < until).map(|(d, _)| d)
    }

    pub(super) fn reserve_stealth_victim(
        &mut self,
        window: Duration,
        attacker_id: u32,
        attacker_token: u32,
        now: Instant,
    ) {
        self.stealth_pending = Some(StealthPending {
            until: self.clock.least(now) + window,
            attacker_id,
            attacker_token,
        });
    }

    // Record a credited melee hit's time, opening the cadence window for the next one.
    pub(super) fn record_melee_hit(&mut self, now: Instant) {
        self.last_melee_hit = Some(self.clock.moment(now));
    }

    // DamageReport idempotency: credit an attacker shot to this victim at most once and never reprocess a stale/duplicate
    // damage_seq (shot_order 0 relies on damage_seq alone). Both guards checked before committing.
    pub(super) fn accept_damage(
        &mut self,
        seq: u32,
        attacker_id: u32,
        attacker_token: u32,
        shot_order: u32,
        now: Instant,
    ) -> bool {
        if seq <= self.last_damage_seq {
            return false; // stale/duplicate damage_seq
        }
        if shot_order != 0 {
            while self
                .credited_shots
                .front()
                .is_some_and(|c| now.saturating_duration_since(c.3) > SHOT_CORRELATION_WINDOW)
            {
                self.credited_shots.pop_front();
            }
            let shot = (attacker_id, attacker_token, shot_order);
            if self.credited_shots.iter().any(|c| (c.0, c.1, c.2) == shot) {
                return false; // this exact attacker shot was already credited to this victim
            }
            if self.credited_shots.len() == CREDITED_SHOTS_CAP {
                return false; // a flood of distinct shots within the window
            }
        }
        self.last_damage_seq = seq;
        if shot_order != 0 {
            self.credited_shots
                .push_back((attacker_id, attacker_token, shot_order, now));
        }
        true
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn accept_shot(
        &mut self,
        order: u32,
        weapon: u32,
        ray: Ray,
        min_interval: Duration,
        pace: Option<Duration>,
        view_age: Duration,
        damage: (f32, f32),
        now: Instant,
    ) -> bool {
        self.combat.accept_shot(
            self.strict_checks,
            self.scope,
            order,
            weapon,
            ray,
            min_interval,
            pace,
            view_age,
            damage,
            self.clock.moment(now),
        )
    }

    pub(crate) fn accept_vehicle_volley(
        &mut self,
        order: u32,
        gun_weapon: Option<(u32, f32)>,
        rays: &[Ray],
        min_interval: Duration,
        now: Instant,
    ) -> bool {
        self.combat.accept_vehicle_volley(
            self.strict_checks,
            self.scope,
            order,
            gun_weapon,
            rays,
            min_interval,
            self.clock.moment(now),
        )
    }

    pub(crate) fn accept_throw(&mut self, min_interval: Duration, now: Instant) -> bool {
        self.combat.accept_throw(min_interval, self.clock.most(now))
    }

    pub(crate) fn accept_ordnance(&mut self, now: Instant) -> bool {
        self.combat.accept_ordnance(self.clock.most(now))
    }

    pub(crate) fn record_area_cause(&mut self, weapon: u32, origin: [f32; 3], now: Instant) {
        self.combat
            .record_area_cause(self.scope, weapon, origin, self.clock.least(now))
    }

    pub(crate) fn record_launch_cause(
        &mut self,
        weapon: u32,
        origin: [f32; 3],
        launch_speed: f32,
        target: Option<(u32, u8)>,
        now: Instant,
    ) {
        self.combat
            .record_launch_cause(self.scope, weapon, origin, launch_speed, target, self.clock.least(now))
    }

    pub(crate) fn record_cannon_cause(&mut self, ray: Ray, now: Instant) {
        self.combat.record_cannon_cause(self.scope, ray, self.clock.least(now))
    }
}
