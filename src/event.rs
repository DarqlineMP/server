//! The game event stream (ADR 0048): every event the core raises for the resources, in the order the server committed
//! them. `Roster` holds it; `Session`, `ServerApi` and `Roster` write it, `event_dispatch` takes one event at a time.

use std::collections::VecDeque;
use std::time::Instant;

use crate::anticheat::SuspicionClass;
use crate::colshapes::ColshapeForm;
use crate::dialogs::{FormAnswer, OfferAnswer};
use crate::entrances::Passage;
use crate::ids::{
    ActorId, CheckpointId, ColshapeId, DialogId, GangZoneId, MenuId, ObjectId, OfferId, PickupId, PlayerId, RedirectId,
    VehicleId, ViewId, VoiceChannelId, WorldMarkerId, WorldWeaponId,
};
use crate::pickups::PickupBehavior;
use crate::players::PlayerLifeState;
use crate::protocol::NAME_LEN;
use crate::roster::EditTarget;
use crate::shops::ShopPlace;
use crate::vehicles::VehicleParam;
use crate::views::{ViewCloseReason, ViewValue};

/// One event for the resources. A refusable one (`VehicleEnter`, `RemoteEnter`, `SatchelDetonation`, `StealthKill`,
/// `VehicleControl`, `TrailerHitch`, `WinchLift`, `Shop`, `EntranceUse`, `Command`, `Chat`) is resolved right after its dispatch.
#[derive(Debug, Clone, PartialEq)]
pub enum GameEvent {
    /// Observe-only connect / disconnect (ADR 0048); a disconnect frees the player's slot when it is taken.
    Lifecycle(ServerEvent),
    /// A new connection in PreAuth, for the auth resource alone (ADR 0052).
    Auth(PendingAuthEvent),
    /// What the core made of a web auth assertion of a connection in PreAuth (ADR 0055).
    AuthIdentity(AuthIdentityEvent),
    /// A request over the secure control channel for the auth resource alone, from a connection in PreAuth or a player.
    AuthRequest(AuthRequestEvent),
    /// A connection in PreAuth ended without the auth resource's decision, for that resource alone (ADR 0052).
    AuthDisconnect(PendingDisconnect),
    /// A new player in PreSpawn, for the gamemode's pre-spawn flow (ADR 0023).
    Connect(PlayerId),
    Command(PlayerCommand),
    Chat(PlayerChat),
    ActionInput(PlayerActionInput),
    DialogResponse(DialogResponse),
    Menu(MenuEvent),
    Edit(EditEvent),
    Studio(Box<StudioEvent>),
    Offer(OfferEvent),
    Redirect(RedirectEvent),
    PickupTouch(PickupInteracted),
    Damage(PlayerDamage),
    Death(PlayerDeath),
    ActorDamage(ActorDamage),
    ActorDeath(ActorDeath),
    Spawn(PlayerId),
    Pause(PlayerPause),
    Voice(PlayerVoice),
    VoiceChannel(VoiceChannelChange),
    Waypoint(PlayerWaypoint),
    WeaponSwitch(PlayerWeaponSwitch),
    KeyChange(PlayerKeyChange),
    WeaponReload(PlayerWeaponReload),
    WeaponFire(PlayerWeaponFire),
    ProjectileCreate(PlayerProjectileCreate),
    Suspicion(PlayerSuspicion),
    StateChange(PlayerStateChange),
    InteriorChange(PlayerInteriorChange),
    RoleChange(PlayerRoleChange),
    StealthKill(StealthKillRequest),
    SatchelDetonation(SatchelDetonateRequest),
    VehicleEnter(VehicleEnterRequest),
    VehicleChange(PlayerVehicleChange),
    VehicleDeath(VehicleDeath),
    VehicleDamage(VehicleDamageChange),
    VehicleControl(VehicleControlRequest),
    VehicleRespawn(VehicleId),
    VehicleSyncer(VehicleSyncerChange),
    RemoteEnter(RemoteEnterRequest),
    RemoteExit(PlayerRemoteExit),
    TrailerHitch(TrailerHitchRequest),
    TrailerUnhitch(TrailerUnhitch),
    WinchLift(WinchLiftRequest),
    WinchRelease(WinchRelease),
    Shop(ShopRequest),
    ModShopLeave(ModShopLeave),
    EntranceUse(EntranceUse),
    SpectateLoss(SpectateLoss),
    PlayerStream(PlayerStreamChange),
    Checkpoint(CheckpointEvent),
    WorldMarker(WorldMarkerEvent),
    Colshape(ColshapeEvent),
    ObjectMoveEnd(ObjectId),
    ViewReady(ViewReady),
    ViewClosed(ViewClosed),
    ViewAction(ViewActionEvent),
    /// A role change or a resource's entry for the trail of staff actions, for every resource (ADR 0132 §Audit).
    Audit(Box<AuditEntry>),
}

impl GameEvent {
    /// Whether the event goes with its player when that player is removed: it needs a live player to act on (a pending
    /// input or answer, a crossing, who sees whom), and the id will name another player. Damage, death and the rest still
    /// reach the resources (docs/scripting/elements.md §Events with a removed source).
    fn leaves_with(&self, player: PlayerId) -> bool {
        match self {
            GameEvent::ActionInput(input) => input.player == player,
            GameEvent::Offer(offer) => offer.player == player,
            GameEvent::Redirect(redirect) => redirect.player == player,
            GameEvent::PlayerStream(change) => change.player == player || change.for_player == player,
            GameEvent::Checkpoint(crossing) => crossing.player == player,
            GameEvent::WorldMarker(crossing) => crossing.player == player,
            GameEvent::Colshape(crossing) => crossing.entity == ColshapeEntity::Player(player),
            GameEvent::VoiceChannel(change) => change.player == player,
            GameEvent::ViewReady(view) => view.player == player,
            GameEvent::ViewClosed(view) => view.player == player,
            GameEvent::ViewAction(action) => action.player == player,
            GameEvent::RoleChange(change) => change.player == player,
            _ => false,
        }
    }
}

/// The stream itself: first in, first out, each event with the step time it was raised in.
#[derive(Debug, Default)]
pub(crate) struct EventStream {
    events: VecDeque<(Instant, GameEvent)>,
}

impl EventStream {
    pub(crate) fn push(&mut self, at: Instant, event: GameEvent) {
        self.events.push_back((at, event));
    }

    #[cfg(test)]
    pub(crate) fn pop(&mut self) -> Option<GameEvent> {
        self.events.pop_front().map(|(_, event)| event)
    }

    /// The oldest event with the step it was raised in.
    pub(crate) fn pop_entry(&mut self) -> Option<(Instant, GameEvent)> {
        self.events.pop_front()
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.events.is_empty()
    }

    pub(crate) fn iter(&self) -> impl Iterator<Item = &GameEvent> {
        self.events.iter().map(|(_, event)| event)
    }

    /// The last waiting event raised in step `at` that `pick` matches.
    pub(crate) fn last_of_step(
        &mut self,
        at: Instant,
        mut pick: impl FnMut(&GameEvent) -> bool,
    ) -> Option<&mut GameEvent> {
        self.events
            .iter_mut()
            .rev()
            .find(|(step, event)| *step == at && pick(event))
            .map(|(_, event)| event)
    }

    /// Removes the last waiting event raised in step `at` that `pick` matches.
    pub(crate) fn remove_last_of_step(&mut self, at: Instant, mut pick: impl FnMut(&GameEvent) -> bool) {
        if let Some(i) = self.events.iter().rposition(|(step, event)| *step == at && pick(event)) {
            self.events.remove(i);
        }
    }

    pub(crate) fn retain(&mut self, mut keep: impl FnMut(&GameEvent) -> bool) {
        self.events.retain(|(_, event)| keep(event));
    }

    /// Drops what a removed player takes with it (`GameEvent::leaves_with`).
    pub(crate) fn forget_player(&mut self, player: PlayerId) {
        self.retain(|e| !e.leaves_with(player));
    }
}

// --- event payloads, as the resources receive them ---

/// A connection waiting for the auth resource's decision.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PendingAuthEvent {
    /// The id the player gets once accepted.
    pub id: PlayerId,
    /// The connection's generation: a later connection on the same id is another one.
    pub token: u32,
}

/// A connection in PreAuth that ended without the auth resource's decision.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PendingDisconnect {
    pub id: PlayerId,
    pub token: u32,
    pub reason: PendingEnd,
}

/// Why a connection in PreAuth ended without a decision.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PendingEnd {
    /// The client said goodbye.
    Quit,
    /// No packet within the client timeout: nobody is there to tell.
    Timeout,
    /// The decision took longer than `[auth] timeout_seconds`.
    AuthTimeout,
    /// A ban of its address.
    Kicked,
    /// The auth resource's `player_auth` handler failed, so the core refused the connection.
    Error,
    /// A new connection that proved the same device credential took its name (ADR 0111).
    Replaced,
}

/// The outcome of one web auth assertion: the provider's id and the subject it vouches for, or why nobody is vouched
/// for (`invalid`, `audience`, `ticket`, `expired`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuthIdentityEvent {
    pub id: PlayerId,
    pub token: u32,
    pub result: Result<(String, String), &'static str>,
}

/// An auth request of the connection `id` with generation `token`. Its fields may hold a password, so they stay out of
/// the debug text.
#[derive(Clone, PartialEq, Eq)]
pub struct AuthRequestEvent {
    pub id: PlayerId,
    pub token: u32,
    pub request_id: u32,
    /// The view the client says the page belongs to.
    pub view: u32,
    pub action: String,
    pub fields: Vec<String>,
    /// The address (an IPv6 /64) of the connection when the limits per address apply to it: the password jobs the
    /// request starts count toward its share.
    pub address: Option<std::net::IpAddr>,
}

impl std::fmt::Debug for AuthRequestEvent {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AuthRequestEvent")
            .field("id", &self.id)
            .field("request_id", &self.request_id)
            .field("action", &self.action)
            .field("fields", &self.fields.len())
            .finish_non_exhaustive()
    }
}

/// A player's accepted answer to a dialog. `button` 0 = first; `item` only from a list or a table with rows; `text` only
/// from an input; `values` only from a form on its first button, by field name.
#[derive(Debug, Clone, PartialEq)]
pub struct DialogResponse {
    pub player: PlayerId,
    pub dialog: DialogId,
    pub button: u8,
    pub item: Option<u16>,
    pub text: Option<String>,
    pub values: Option<FormAnswer>,
}

/// A player's view loaded its page.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ViewReady {
    pub player: PlayerId,
    pub view: ViewId,
}

/// A player's view closed without its resource closing it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ViewClosed {
    pub player: PlayerId,
    pub view: ViewId,
    pub reason: ViewCloseReason,
}

/// An accepted action of a player's view, fields by name in the order they came.
#[derive(Debug, Clone, PartialEq)]
pub struct ViewActionEvent {
    pub player: PlayerId,
    pub view: ViewId,
    pub action: String,
    pub args: Vec<(String, ViewValue)>,
    pub revision: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MenuEventKind {
    Hover(String),
    Select(String),
    Close,
}

/// What a player did in its menu, as the server accepted it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MenuEvent {
    pub player: PlayerId,
    pub menu: MenuId,
    pub kind: MenuEventKind,
}

/// What a player of an edit session did, as the core accepted it. The session's resource decides what it means.
#[derive(Debug, Clone, PartialEq)]
pub enum EditEventKind {
    Select(EditEntity),
    Deselect,
    /// An entity named for the resource (a parent, what a reference names); the selection stays.
    Pick(EditEntity),
    /// For a vehicle `rot` is pitch, roll and heading, as `set_vehicle_rotation` takes them.
    Commit {
        entity: EditEntity,
        pos: [f32; 3],
        rot: [f32; 3],
    },
    /// A new form proposed for a colshape: of the kind it had, valid as `set_colshape_form` takes it.
    Reshape {
        colshape: ColshapeId,
        form: ColshapeForm,
    },
    /// The player died, which ends its session.
    Ended,
}

/// A value of a Studio action, typed as its field takes it.
#[derive(Debug, Clone, PartialEq)]
pub enum StudioValueArg {
    None,
    Number(f64),
    Integer(i64),
    Toggle(bool),
    Text(String),
    /// 0xRRGGBB, or none.
    Color(Option<u32>),
}

/// What a player did in the Studio of its edit session, as the core accepted it. See docs/protocol/editor.md
/// §StudioAction.
#[derive(Debug, Clone, PartialEq)]
pub struct StudioAction {
    pub action: &'static str,
    pub target: String,
    pub key: String,
    pub value: StudioValueArg,
    pub models: Vec<u16>,
    /// `select_group`: the entities it selects, each shown to the player; whose they are is the dispatcher's check.
    pub entities: Vec<EditEntity>,
    pub pos: [f32; 3],
    pub rot: [f32; 3],
}

#[derive(Debug, Clone, PartialEq)]
pub struct StudioEvent {
    pub player: PlayerId,
    pub action: StudioAction,
}

#[derive(Debug, Clone, PartialEq)]
pub struct EditEvent {
    pub player: PlayerId,
    pub kind: EditEventKind,
}

/// An entity an edit session works on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EditEntity {
    Object(ObjectId),
    Vehicle(VehicleId),
    Pickup(PickupId),
    GangZone(GangZoneId),
    Colshape(ColshapeId),
}

impl From<EditTarget> for EditEntity {
    fn from(target: EditTarget) -> Self {
        match target {
            EditTarget::Object(id) => EditEntity::Object(ObjectId(id)),
            EditTarget::Vehicle(id) => EditEntity::Vehicle(VehicleId(id)),
            EditTarget::Pickup(id) => EditEntity::Pickup(PickupId(id)),
            EditTarget::GangZone(id) => EditEntity::GangZone(GangZoneId(id)),
            EditTarget::Colshape(id) => EditEntity::Colshape(ColshapeId(id)),
        }
    }
}

/// How an offer ended for the resource that showed it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OfferEvent {
    pub player: PlayerId,
    pub offer: OfferId,
    pub answer: OfferAnswer,
}

/// The player's answer to a move to another server, for the resource that offered it (ADR 0125).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RedirectEvent {
    pub player: PlayerId,
    pub redirect: RedirectId,
    pub accepted: bool,
}

/// A player entered or left its checkpoint, as the server tracks its position.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CheckpointEvent {
    pub player: PlayerId,
    pub checkpoint: CheckpointId,
    pub entered: bool,
}

/// A player entered or left a world marker, as the server tracks its position.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WorldMarkerEvent {
    pub player: PlayerId,
    pub marker: WorldMarkerId,
    pub entered: bool,
}

/// What crossed a colshape.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ColshapeEntity {
    Player(PlayerId),
    Vehicle(VehicleId),
}

/// A player or vehicle entered or left a colshape, as the server tracks its position.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ColshapeEvent {
    pub colshape: ColshapeId,
    pub entity: ColshapeEntity,
    pub entered: bool,
}

/// Why a player left: `Quit` (its connection closed), `Timeout` (liveness), `Kicked` (facade), `Overflow` (the critical reliable
/// stream hit its hard cap: a dead link a timeout would miss), `Replaced` (a new connection that proved the same device
/// credential took its name, ADR 0111). The kick reason is logged at the call site.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DisconnectReason {
    Quit,
    Timeout,
    Kicked,
    Overflow,
    Replaced,
}

/// Observe-only lifecycle event, emitted after the fact into the event stream (ADR 0048): logged, and a
/// departure raises `player_disconnect`. Not a wire type.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ServerEvent {
    /// A new player finished registering.
    PlayerConnected {
        id: PlayerId,
        name: [u8; NAME_LEN],
        skin: u32,
    },
    /// A player was removed (graceful bye, timeout prune, or server-initiated kick).
    PlayerDisconnected { id: PlayerId, reason: DisconnectReason },
}

/// The keys a player holds changed, from its frames, within 20 keys a second; a bit per key in `PLAYER_KEY_NAMES` order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlayerKeyChange {
    pub player: PlayerId,
    pub previous: u32,
    pub current: u32,
}

/// A player's claims stopped adding up: `value` against `limit`, in the class's own unit. Raised once per class within
/// `SUSPICION_INTERVAL`; the gamemode picks the sanction.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PlayerSuspicion {
    pub player: PlayerId,
    pub class: SuspicionClass,
    pub value: f32,
    pub limit: f32,
    /// How many players' shots it rests on; 0 if none do.
    pub witnesses: u32,
}

/// The weapon a player holds started reloading, from its frames.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlayerWeaponReload {
    pub player: PlayerId,
    pub weapon: u32,
}

/// A stealth kill that passed the rules; carried out unless a `player_stealth_kill` handler refuses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StealthKillRequest {
    pub attacker: PlayerId,
    pub victim: PlayerId,
    /// The victim's connection: a kill must not land on a later occupant of the id.
    pub victim_token: u32,
}

/// A player's life state changed since the last pass.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlayerStateChange {
    pub player: PlayerId,
    pub previous: PlayerLifeState,
    pub current: PlayerLifeState,
}

/// A player's interior changed since the last pass.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlayerInteriorChange {
    pub player: PlayerId,
    pub previous: i32,
    pub current: i32,
}

/// A role of a connected player's account changed, or started to act in the player's session (ADR 0132).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlayerRoleChange {
    pub player: PlayerId,
    pub role: String,
    /// Whether the account holds the role after the change.
    pub held: bool,
    pub reason: RoleChangeReason,
}

/// One entry of the trail of staff actions (ADR 0132 §Audit): what the server logs as `[AUDIT]` and passes to `audit`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuditEntry {
    /// The calendar of the step, in unix seconds.
    pub time: u64,
    /// `role_add`, `role_remove`, `role_expire` or `"<resource>:<action>"`.
    pub action: String,
    pub issuer: AuditIssuer,
    pub target: Option<AuditTarget>,
    /// Empty when none was given.
    pub reason: String,
    /// The change, for a role entry.
    pub role: Option<AuditRole>,
    /// A resource entry's data, as JSON.
    pub data: Option<String>,
}

/// Who acted, as an audit entry names them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuditIssuer {
    /// `"console"`, `"operator"`, `"player"`, `"server"` (a role's end) or `"resource"` (an entry without an issuer).
    pub kind: &'static str,
    /// `console`, the operator's or the player's name, `server`, or the resource's name.
    pub name: String,
    pub account: Option<String>,
    pub player: Option<PlayerId>,
}

/// Whom an audit entry is about: an account, and the player when the action named a connected one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuditTarget {
    pub account: Option<String>,
    pub name: Option<String>,
    pub player: Option<PlayerId>,
}

/// The role change an audit entry records.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuditRole {
    pub role: String,
    /// The end in unix seconds, None for good; for a removal, the end the role had.
    pub ends_at: Option<u64>,
    /// The account's roles before and after the change, the one with a rank first.
    pub before: Vec<String>,
    pub after: Vec<String>,
}

/// Why a player's role changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RoleChangeReason {
    Granted,
    Revoked,
    Expired,
    /// The auth resource confirmed the session, and the role with `confirm` acts in it now.
    Confirmed,
}

impl RoleChangeReason {
    /// The name `player_role_change` passes.
    pub fn name(self) -> &'static str {
        match self {
            RoleChangeReason::Granted => "granted",
            RoleChangeReason::Revoked => "revoked",
            RoleChangeReason::Expired => "expired",
            RoleChangeReason::Confirmed => "confirmed",
        }
    }
}

/// A player's key of a declared input action went down or up.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlayerActionInput {
    pub player: PlayerId,
    pub name: String,
    pub pressed: bool,
    /// Whether the player's client sent it; false for the release the server raises when it takes a held action back,
    /// which is not a request of the player.
    pub from_client: bool,
}

/// A player slash command (leading `/` stripped, e.g. `"give 24 100"`); never broadcast, handed to the gamemode.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlayerCommand {
    pub id: PlayerId,
    pub text: String,
}

/// A plain chat line for the `player_chat` event; already sanitized (UTF-8, no control codes, trimmed, non-empty). The
/// resource may reply and cancel the default broadcast.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlayerChat {
    pub id: PlayerId,
    pub text: String,
}

/// An accepted pickup touch (ADR 0019): the core owns existence/respawn and validated the touch; the gamemode decides
/// the effect. Carries `behavior` (a `Collectible` it may consume via `collect_pickup`, or a `Static`) and `model`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PickupInteracted {
    pub player: PlayerId,
    pub pickup: PickupId,
    pub behavior: PickupBehavior,
    pub model: u32,
}

/// A death, exactly once per life (ADR 0017); the gamemode reacts via `set_respawn` (ADR 0020). `killer`/`weapon`/
/// `body_part` come from the victim's last accepted damage (ADR 0029); `killer = None` when unattributed, then `weapon` is
/// the pose weapon and `body_part` 0.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlayerDeath {
    pub player: PlayerId,
    pub killer: Option<PlayerId>,
    /// The static actor whose shot killed; `killer` is then `None`.
    pub actor: Option<ActorId>,
    /// The world weapon whose shot killed; `killer` is then `None`.
    pub world_weapon: Option<WorldWeaponId>,
    pub weapon: u32,
    pub body_part: u32,
}

/// A player's accepted hit on a vulnerable static actor (ADR 0124): `amount` is the health and armor it took.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ActorDamage {
    pub actor: ActorId,
    pub attacker: PlayerId,
    pub weapon: u32,
    pub body_part: u32,
    pub amount: f32,
}

/// A static actor's health ran out: by a player's hit (`killer`, its last damage) or the gamemode's health command (the
/// last damage of its life, if any).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ActorDeath {
    pub actor: ActorId,
    pub killer: Option<PlayerId>,
    pub weapon: u32,
    pub body_part: u32,
}

/// A player-initiated seat change: an accepted enter (`entered`) or exit, or a seat freed by the occupant's death.
/// Server puts/removals and disconnects don't surface here. A jack is the driver's exit (`other` = jacker), then the
/// jacker's enter (`other` = that driver).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlayerVehicleChange {
    pub player: PlayerId,
    pub vehicle: VehicleId,
    pub seat: u8,
    pub entered: bool,
    pub other: Option<PlayerId>,
}

/// A player's game paused (menu open) or resumed, as its `PlayerSync` reports. While paused its body is frozen and its
/// input neutral.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlayerPause {
    pub player: PlayerId,
    pub paused: bool,
}

/// A player started or stopped speaking in voice chat: the server takes its voice frames, or took the last one a moment
/// ago.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlayerVoice {
    pub player: PlayerId,
    pub speaking: bool,
}

/// A resource added a player to a voice channel (`joined`) or took it out. Removing the channel and the player's
/// disconnect raise none.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VoiceChannelChange {
    pub channel: VoiceChannelId,
    pub player: PlayerId,
    pub joined: bool,
}

/// The waypoint on a player's map changed: set at `pos` (x, y) or, None, taken off. Only the player's own change, not a
/// resource's `set_waypoint`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PlayerWaypoint {
    pub player: PlayerId,
    pub pos: Option<[f32; 2]>,
}

/// The weapon a player holds changed (its own switch, a pickup or a gamemode weapon call), once its `PlayerSync` confirms
/// it. A respawn's unarmed start is not one. `0` = fists.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlayerWeaponSwitch {
    pub player: PlayerId,
    pub previous: u32,
    pub current: u32,
}

/// A vehicle that died: its controlling player's accepted `VehicleExplode`, once per life of the
/// vehicle. The gamemode respawns it (`respawn_vehicle`), or the core does once it has stood unused for its respawn delay
/// (`set_vehicle_respawn_delay`). `killer`: the player credited with an explosion, also the killer of everyone who died
/// inside.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VehicleDeath {
    pub vehicle: VehicleId,
    pub cause: VehicleDeathCause,
    pub killer: Option<PlayerId>,
}

/// Why a player stopped driving its RC on its own or by the core (a gamemode release raises nothing).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RemoteExitReason {
    /// The player pressed the exit key.
    Exit,
    /// The RC got farther from the player's body than the RC range.
    Range,
}

/// A player stopped driving RC `vehicle` (`player_remote_exit`); observe-only, the RC is already let go.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlayerRemoteExit {
    pub player: PlayerId,
    pub vehicle: VehicleId,
    pub reason: RemoteExitReason,
}

/// A player pressed its detonator with a live satchel; its satchels blow up unless a `player_detonate_satchels` handler
/// refuses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SatchelDetonateRequest {
    pub player: PlayerId,
}

/// A player on foot asks to drive RC `vehicle` by its key; handed over unless a `player_remote_enter` handler refuses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RemoteEnterRequest {
    pub player: PlayerId,
    pub vehicle: VehicleId,
}

/// A driver asks to switch the engine, lights or lock of its vehicle (its client's key). The core
/// applies it unless a `vehicle_control` handler refuses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VehicleControlRequest {
    pub vehicle: VehicleId,
    pub player: PlayerId,
    pub param: VehicleParam,
    pub on: bool,
}

/// A player's request for a seat it may take, before it takes it: applied unless a `vehicle_start_enter` handler (or,
/// for the driver seat another player holds, a `vehicle_jack` handler) refuses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VehicleEnterRequest {
    pub vehicle: VehicleId,
    pub player: PlayerId,
    pub seat: u8,
    /// The driver it would take the vehicle from.
    pub jacked: Option<PlayerId>,
    /// The vehicle's life when the player asked: a respawn before the request is resolved refuses it.
    pub epoch: u8,
}

/// The player syncing a vehicle without a driver changed (`None` = nobody syncs it). `previous` is None when the vehicle
/// had no syncer or that player has left.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VehicleSyncerChange {
    pub vehicle: VehicleId,
    pub syncer: Option<PlayerId>,
    pub previous: Option<PlayerId>,
}

/// What a spectate camera follows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SpectateTarget {
    Player(PlayerId),
    Vehicle(VehicleId),
}

impl From<PlayerId> for SpectateTarget {
    fn from(id: PlayerId) -> Self {
        SpectateTarget::Player(id)
    }
}

impl From<VehicleId> for SpectateTarget {
    fn from(id: VehicleId) -> Self {
        SpectateTarget::Vehicle(id)
    }
}

/// A spectate that ended by itself: its target left the server or was removed (None), or it is not in the spectator's
/// world.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SpectateLoss {
    pub player: PlayerId,
    pub target: Option<SpectateTarget>,
}

/// A player was shown to or hidden from another: the server's decision, whatever the client has built by then.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlayerStreamChange {
    pub player: PlayerId,
    pub for_player: PlayerId,
    pub shown: bool,
}

/// A request for the driver seat another player holds; applied unless a `vehicle_jack` handler refuses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VehicleJackRequest {
    pub vehicle: VehicleId,
    pub jacker: PlayerId,
    pub victim: PlayerId,
}

/// A hitch the controller of `tractor` made on its copy; applied unless a `trailer_attach` handler refuses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TrailerHitchRequest {
    pub trailer: VehicleId,
    pub tractor: VehicleId,
    pub player: PlayerId,
    /// The lives the player reported, checked again when the request is applied.
    pub trailer_epoch: u8,
    pub tractor_epoch: u8,
}

/// An accepted unhitch the controller of `tractor` made on its copy, for `trailer_detach`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TrailerUnhitch {
    pub trailer: VehicleId,
    pub tractor: VehicleId,
    pub player: PlayerId,
}

/// A winch pickup the controller of `heli` made on its copy; applied unless a `winch_attach` handler refuses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WinchLiftRequest {
    pub vehicle: VehicleId,
    pub heli: VehicleId,
    pub player: PlayerId,
    /// The lives the player reported, checked again when the request is applied.
    pub vehicle_epoch: u8,
    pub heli_epoch: u8,
}

/// An accepted letting go the controller of `heli` made on its copy, for `winch_detach`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WinchRelease {
    pub vehicle: VehicleId,
    pub heli: VehicleId,
    pub player: PlayerId,
}

/// A driver at a mod shop or a Pay'n'Spray, or buying in one (ADR 0140); carried out unless a handler of its event
/// refuses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ShopRequest {
    pub vehicle: VehicleId,
    /// The life it was in, checked again when the request is carried out.
    pub epoch: u8,
    pub player: PlayerId,
    pub act: ShopAct,
}

/// What a shop is about to do. A price is what the shop shows, for the gamemode to charge.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShopAct {
    /// Let the vehicle into mod shop `shop` (`mod_shop_enter`).
    Enter { shop: usize },
    /// Fit a part (`vehicle_mod`).
    Part { component: u16, price: u32 },
    /// Apply a paintjob (`vehicle_paintjob`).
    Paintjob { paintjob: u8, price: u32 },
    /// Paint the vehicle (`vehicle_respray`).
    Colors {
        colors: [u8; 2],
        price: u32,
        place: ShopPlace,
    },
}

/// A vehicle came out of mod shop `shop`, for `mod_shop_leave`. `player` drove it in; None once it left the server.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ModShopLeave {
    pub vehicle: VehicleId,
    pub player: Option<PlayerId>,
    pub shop: usize,
}

/// A player on foot walked into the marker of an open interior entrance (ADR 0141); it goes through unless a
/// `player_use_entrance` handler refuses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EntranceUse {
    pub player: PlayerId,
    /// Its session, checked again when the request is carried out.
    pub token: u32,
    pub(crate) passage: Passage,
}

/// How a vehicle died. A drowned vehicle is a wreck like a blown-up one (no entry, no damage
/// sync) but keeps its look and its last health.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VehicleDeathCause {
    Exploded,
    Drowned,
}

/// A vehicle's visible damage changed: an accepted report from its controlling `player` that differs from the stored
/// status. Gamemode-set statuses don't surface.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VehicleDamageChange {
    pub vehicle: VehicleId,
    pub player: PlayerId,
}

/// Accepted damage, one per validated `DamageReport` (ADR 0029), routed before deaths. `attacker` is the validated live
/// attacker (`Option` for uniformity with deaths). `amount` = total hp + armor loss, always > 0. Observe-only: visible HP
/// stays victim-reported.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PlayerDamage {
    pub victim: PlayerId,
    pub attacker: Option<PlayerId>,
    /// The static actor whose shot it was; `attacker` is then `None`.
    pub actor: Option<ActorId>,
    /// The world weapon whose shot it was; `attacker` is then `None`.
    pub world_weapon: Option<WorldWeaponId>,
    pub weapon: u32,
    pub body_part: u32,
    pub amount: f32,
}

/// What the ray of an accepted shot ended on, as far as the server could check its shooter's claim.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShotTarget {
    Player(PlayerId),
    Vehicle(VehicleId),
    Object(ObjectId),
}

/// Accepted weapon shot, one per relayed `WeaponShot` (passed inventory, range, cadence and order checks). `start`/`end`
/// = the resolved ray, `order` = the shooter's shot counter.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PlayerWeaponFire {
    pub player: PlayerId,
    pub weapon: u32,
    pub start: [f32; 3],
    pub end: [f32; 3],
    pub order: u32,
    /// `None`: the world, nothing, or a claim that did not hold.
    pub hit: Option<ShotTarget>,
}

/// Accepted projectile, one per relayed `ProjectileCreate`. `origin` = spawn point, `order` = the reliable event id.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PlayerProjectileCreate {
    pub player: PlayerId,
    pub weapon: u32,
    pub origin: [f32; 3],
    pub order: u32,
}
