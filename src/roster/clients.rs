//! One connected client (its transport `Connection`, `PlayerState`, reliable lane and flood budgets) and `Clients`,
//! the registry by address with the one lookup by player id.

use super::*;

// Player ids live in 0..MAX_PLAYERS; freed ids are reused (lowest-free first). The 1000-slot cap is server-side only;
// actually rendering that many remote puppets needs distance streaming (roadmap), which is a separate client concern.
pub(crate) const MAX_PLAYERS: usize = 1000;

// Drop a client we have not heard from for this long.
pub(super) const CLIENT_TIMEOUT: Duration = Duration::from_secs(15);
// One address's connections unless the config sets another limit: a household shares it, but 1000 slots must take
// more than a few addresses to fill.
pub(crate) const MAX_CONNECTIONS_PER_IP: usize = 5;

// The server assigns each player's skin id (the client never picks). Until a configurable skin
// set lands, everyone gets one default model id; extend SKINS to vary it by slot.
pub(super) const SKINS: [u32; 1] = [9];

// How long past the moment an honest client dies of what the server counted its `DeathReport` may take: a round trip to
// learn of it or report it, another for a lost datagram, and the report's own wait. The round trip counts as
// `HIT_SETTLE_MAX_RTT` at most.
const DEATH_REPORT_WAIT: Duration = Duration::from_secs(1);

pub(crate) fn skin_for(slot: usize) -> u32 {
    SKINS[slot % SKINS.len()]
}

// Default appearance variant. MUST be non-zero: only a non-zero variant looks the same on every client (0 =
// unspecified). The gamemode changes it via `set_skin`.
pub(crate) fn variant_for(_slot: usize) -> u16 {
    1
}

#[cfg(not(test))]
pub(super) fn new_secret(_token: u32) -> Option<u64> {
    random_nonzero()
}

// Tests name both sides of a connection from the one value `hello` returns: see `gen_of`.
#[cfg(test)]
pub(super) fn new_secret(token: u32) -> Option<u64> {
    Some(0xD1C3_0000_0000_0000 | u64::from(token))
}

/// The public generation of the connection with this test secret.
#[cfg(test)]
pub(crate) fn gen_of(secret: u64) -> u32 {
    secret as u32
}

/// Transport identity of a client: the address is the roster key; owns the connection's secret, generation and liveness
/// and validates inbound packets. Only the client ever sees `secret`; `token` is public, every recipient of a relay reads
/// it (ADR 0042).
pub(crate) struct Connection {
    pub(super) secret: u64,
    pub(super) token: u32,
    pub(super) last_seen: Instant,
    pub(super) keepalive: Option<(u32, Instant)>, // the nonce of the last ServerKeepalive and when it went, until its pong
    // The verified credential key of its Hello, None without one.
    pub(super) credential: Option<[u8; crate::protocol::CREDENTIAL_KEY_LEN]>,
    // The binding of the game connection's handshake: with the address, it names the connection to the voice relay.
    pub(super) binding: [u8; crate::protocol::BINDING_LEN],
    // The account the auth resource named at the accept; None for a guest (ADR 0132).
    pub(super) account: Option<String>,
    // The auth resource confirmed the session: its roles with `confirm` act.
    pub(super) roles_confirmed: bool,
}

impl Connection {
    // A packet of this connection arrived: the connection is alive. The game connection authenticated it.
    pub(super) fn touch(&mut self, now: Instant) {
        self.last_seen = now;
    }

    /// The connection's generation token. The decision layer stamps this as the player generation
    /// (`player_token`) onto relayed S->C packets.
    pub(crate) fn token(&self) -> u32 {
        self.token
    }
}

// Whether `c` receives the broadcasts about player `subject_id`: the subject itself or a connection it is shown to.
pub(super) fn shows(c: &Client, subject_id: u32) -> bool {
    c.player.id == subject_id || c.player.streamed_players.contains(subject_id)
}

/// One connected client: its transport `Connection`, its `PlayerState`, and its reliable event-lane
/// endpoint. 1:1, keyed by address. `reliable` is delivery (separate SRP from `Connection`'s identity /
/// validation) — the reliable chat stream in both directions for this connection (ADR 0007).
pub(crate) struct Client {
    pub(crate) conn: Connection,
    pub(crate) player: PlayerState,
    pub(crate) reliable: ReliableEndpoint<Outbound>,
    pub(super) flood: FloodGuard,
    // Declared input actions this connection last reported down: a press and a release must alternate.
    pub(super) actions_down: HashSet<u32>,
    // The dialog this connection may answer; a show replaces it, an answer or a hide clears it.
    pub(super) dialog: Option<OpenDialog>,
    // What the client has of an open table dialog; `dialog` decides what an answer may contain.
    pub(super) modal_table: Option<ShownTable>,
    // The fields of an open form, by which its answer is read; set only while `dialog` is that form.
    pub(super) modal_form: Option<Vec<(String, FormRule)>>,
    // The passive table on the screen: a slot of its own, so a held key never touches a dialog waiting for an answer.
    pub(super) passive_table: Option<ShownTable>,
    // The menu on the screen: it takes no input capture, so a dialog can stand over it.
    pub(super) menu: Option<OpenMenu>,
    // The offer on the screen: one at a time, the next is refused until this one has its answer or its time is up.
    pub(super) offer: Option<OpenOffer>,
    // The move to another server waiting for the player's answer (ADR 0125); a newer one replaces it.
    pub(super) redirect: Option<u32>,
    // The waypoint on its map: what its client reported last, or what a resource set after that.
    pub(super) waypoint: Option<[f32; 2]>,
    // The waypoint the resources know of: `player_waypoint` catches up with `waypoint` as the flood budget allows.
    pub(super) waypoint_told: Option<[f32; 2]>,
    // The labels, blips, markers and checkpoints shown to it.
    pub(super) shown_elements: Shown,
    // The objects shown to it, id -> the revision it has.
    pub(super) shown_objects: HashMap<u32, ShownObject>,
    // The actors shown to it and the copy it has of each.
    pub(super) shown_actors: HashMap<u32, HeldActor>,
    // The world weapons shown to it and the copy it has of each.
    pub(super) shown_world_weapons: HashMap<u32, HeldWorldWeapon>,
    // The effects played for it.
    pub(super) shown_effects: HashSet<u32>,
    // The sounds played for it.
    pub(super) shown_sounds: HashSet<u32>,
    // The revision of the textures it was last sent of each entity, while that set is not empty (ADR 0087).
    pub(super) sent_textures: HashMap<super::entity_textures::EntityKey, u32>,
    // The same of each entity's effects (ADR 0107).
    pub(super) sent_effects: HashMap<super::entity_textures::EntityKey, u32>,
    // The revision of the values it was last sent of each effect a script changed, by number, and the effect revision
    // of its last pass, none when that pass was cut short (ADR 0107).
    pub(super) sent_effect_values: HashMap<u16, u32>,
    pub(super) effects_seen: Option<u32>,
    // The revision of the snapshot it was last sent of each topic of each page screen and of the camera it was last
    // given of each camera screen it has one of, by screen number (ADR 0108); and the screen revision and scope of
    // its last pass, none when that pass was cut short.
    pub(super) sent_screen_data: HashMap<u16, HashMap<String, u32>>,
    pub(super) sent_screen_cameras: HashMap<u16, u32>,
    pub(super) screens_seen: Option<(u32, crate::world_scope::WorldScope)>,
    // Its own snapshots of each topic of each HUD page, by resource name (ADR 0123); the revision it was last sent of each
    // topic of each HUD page announced to it; the revision of the last snapshot for all players at its last whole pass;
    // and whether it has a change of its own not sent yet.
    pub(super) hud_own: HashMap<String, BTreeMap<String, super::screens::ScreenSnapshot>>,
    pub(super) sent_hud: HashMap<String, HashMap<String, u32>>,
    pub(super) huds_seen: Option<u32>,
    pub(super) hud_dirty: bool,
    // The revision and the player generation (0 for an actor) of the animation replacements it was last sent of each
    // player and actor, while that set is not empty (ADR 0088).
    pub(super) sent_replacements: HashMap<super::entity_textures::EntityKey, (u32, u32)>,
    // The replacements and textures of game models a script showed or hid for it (ADR 0081).
    pub(super) look_choices: HashMap<super::looks::LookKey, bool>,
    // The generation and the set of the last `ResourceLooks` it was sent of each run, by resource name.
    pub(super) sent_looks: HashMap<String, (u32, super::looks::LookBits)>,
    pub(super) held_spawn_grant: Option<HeldSpawnGrant>,
    pub(super) hud: HudState,
    // The resource view on the screen: one at a time, a new one replaces it.
    pub(super) view: Option<OpenView>,
    // What its last streaming reconcile read of it and whether that left work for a later pass.
    pub(super) stream: ViewerStream,
}

impl Client {
    /// Spends one event of `kind` from this connection's budget; false when the budget is used up.
    pub(crate) fn allow(&mut self, kind: Flood, now: Instant) -> bool {
        let flood = &mut self.flood;
        match kind {
            Flood::Chat => flood.chat.allow(now),
            Flood::Command => flood.command.allow(now),
            Flood::Action => flood.action.allow(now),
            Flood::Vehicle => flood.vehicle.allow(now),
            Flood::Dialog => flood.dialog.allow(now),
            Flood::MenuHover => flood.menu_hover.allow(now),
            Flood::Menu => flood.menu.allow(now),
            Flood::Offer => flood.offer.allow(now),
            Flood::Redirect => flood.redirect.allow(now),
            Flood::EntityEdit => flood.entity_edit.allow(now),
            Flood::Studio => flood.studio.allow(now),
            Flood::View => flood.view.allow(now),
            Flood::Auth => flood.auth.allow(now),
            Flood::PlayerFrame => flood.player_frames.allow(now),
            Flood::GrantResend => flood.grant_resend.allow(now),
            Flood::ActorHit => flood.actor_hit.allow(now),
        }
    }

    /// Whether a respawn grant waits: the `SetHealth(0)` of a death the server committed, or a `TeleportPlayer`, is still
    /// unacked. A teleport that left before the death reaches the dead client, which drops it; one still on its way at
    /// the grant would take the respawned player away from its spawn.
    pub(crate) fn respawn_fenced(&self) -> bool {
        self.player.death_fence.is_some_and(|e| !self.reliable.acked(e))
            || self
                .reliable
                .newest_unacked(|p| matches!(p, Outbound::TeleportPlayer { .. }))
                .is_some()
    }

    /// How long the server waits for this victim's `DeathReport` past the moment an honest client dies: its round trip,
    /// twice (one to learn of the death or report it, one for a lost datagram), and `DEATH_REPORT_WAIT`.
    pub(crate) fn death_wait(&self) -> Duration {
        self.reliable.rtt().unwrap_or(UNMEASURED_RTT).min(HIT_SETTLE_MAX_RTT) * 2 + DEATH_REPORT_WAIT
    }

    /// Takes the game speeds the client may run at now (ADR 0139).
    pub(super) fn note_game_speed(&mut self, now: Instant) {
        self.player.note_game_speed(self.shown_elements.game_speed(now), now);
    }

    /// `PlayerState::check_movement` with the water and the world properties the client may run.
    pub(crate) fn check_movement(
        &mut self,
        frame: &mut Frame,
        seat: Option<([f32; 3], f32)>,
        carrier: f32,
        now: Instant,
    ) -> Option<(SuspicionClass, f32, f32)> {
        self.note_game_speed(now);
        self.player
            .note_world_properties(self.shown_elements.world_properties(now), now);
        let seas = self.shown_elements.sea_levels(SeaWitness::Frame, now);
        self.player.check_movement(frame, seat, carrier, seas, now)
    }
}

// A spawn grant waiting for the objects of the point it lands on.
#[derive(Clone)]
pub(super) struct HeldSpawnGrant {
    pub(super) pos: [f32; 3],
    pub(super) interior: i32,
    // The last of those objects and of the models' and surfaces' properties on the queue, once all of those objects are on
    // it. Fixed then, so objects streamed or properties set later cannot put the grant off.
    pub(super) after_event: Option<u32>,
    pub(super) packet: Outbound,
}

// A droppable packet refused or a critical one past the hard cap (the session then ends the connection) is not sent.
pub(super) fn enqueue_hud(
    addr: SocketAddr,
    c: &mut Client,
    packets: Vec<HudPacket>,
    now: Instant,
    sends: &mut Vec<Send>,
) {
    // Rows replayed after a clear rebuild the list: losing one would take down an entry its owner still holds.
    let rebuilds = packets.iter().any(HudPacket::opens_rebuild);
    for packet in packets {
        let build = |event_id| packet.outbound(event_id);
        let sent = if rebuilds || packet.is_critical() {
            c.reliable.enqueue_critical(now, build)
        } else {
            c.reliable.enqueue(now, build)
        };
        sends.extend(sent.map(|pkt| Send::one(addr, pkt)));
    }
}

/// A class of C->S events limited per connection: each relays to others or wakes the gamemode.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Flood {
    Chat,
    Command,
    /// Presses and releases of declared input actions.
    Action,
    /// Vehicle enter, exit, control and damage reports.
    Vehicle,
    /// Answers to dialogs, valid or not.
    Dialog,
    /// Moves over the items of a menu, valid or not.
    MenuHover,
    /// Picks and steps back in a menu, valid or not.
    Menu,
    /// Answers to offers, valid or not.
    Offer,
    /// Answers to moves to another server, valid or not.
    Redirect,
    /// Picks and commits of an edit session, valid or not.
    EntityEdit,
    /// Actions of a Studio, valid or not.
    Studio,
    /// Actions of a resource view, valid or not.
    View,
    /// Web auth assertions of a connection in PreAuth, valid or not (ADR 0055).
    Auth,
    /// Position frames (`PlayerSync`), valid or not.
    PlayerFrame,
    /// Repeats of a spawn or respawn request while its grant is in flight, each of which sends the grant again.
    GrantResend,
    /// A player's hits on actors (`ActorDamage`), valid or not.
    ActorHit,
}

// `ActorDamage`s a connection sends at once and a second.
const ACTOR_HITS_BURST: f32 = 64.0;
const ACTOR_HITS: f32 = 120.0;

// `PlayerSync`s a client sends a second at most: one per pass of its 16 ms send loop, so half a second holds 32.
const PLAYER_FRAMES: f32 = 64.0;

// A grant in flight goes out again as often as the client repeats its request, once a second; the second repeat in the
// burst takes a request that jitter brought early.
const GRANT_RESENDS: f32 = 1.0;
const GRANT_RESEND_BURST: f32 = 2.0;

// Siren switches a pilot makes a second, and at once, over all the vehicles it drives: a short horn press each, so a
// driver tapping it stays well within.
const SIREN_SWITCHES: f32 = 4.0;
const SIREN_SWITCH_BURST: f32 = 2.0;

// `VehicleFrame`s a vehicle's driver (or remote driver) sends a second, and its syncer: a client sends the vehicle it
// drives every 33 ms and one it syncs every 100 ms.
pub(super) const VEHICLE_FRAMES_DRIVEN: f32 = 31.0;
pub(super) const VEHICLE_FRAMES_SYNCED: f32 = 10.5;
// A client sends the frames of at most this many vehicles it syncs every 100 ms, however many it is the syncer of: the
// connection's allowance is one driven vehicle and these, so a syncer of a whole car park cannot multiply it.
const VEHICLE_FRAMES_SYNCED_AT_ONCE: f32 = 8.0;
const VEHICLE_FRAMES_PER_CONNECTION: f32 =
    VEHICLE_FRAMES_DRIVEN + VEHICLE_FRAMES_SYNCED_AT_ONCE * VEHICLE_FRAMES_SYNCED;

// Far above what a player types or a client sends (vehicle damage goes out at most ten times a second), far below what
// fills the others' reliable queues. Vehicle frames are limited per vehicle at the rate the client sends them and per
// connection.
pub(super) struct FloodGuard {
    pub(super) chat: RateLimit,
    pub(super) command: RateLimit,
    pub(super) action: RateLimit,
    pub(super) vehicle: RateLimit,
    pub(super) dialog: RateLimit,
    pub(super) menu_hover: RateLimit,
    pub(super) menu: RateLimit,
    pub(super) offer: RateLimit,
    pub(super) redirect: RateLimit,
    pub(super) entity_edit: RateLimit,
    pub(super) studio: RateLimit,
    pub(super) view: RateLimit,
    pub(super) auth: RateLimit,
    pub(super) waypoint: RateLimit,
    pub(super) edit_camera: RateLimit,
    pub(super) checkpoint: RateLimit,
    pub(super) colshape: RateLimit,
    pub(super) colshape_scan: RateLimit,
    pub(super) vehicle_frames: IdMap<u32, RateLimit>,
    pub(super) vehicle_frames_total: RateLimit,
    pub(super) siren: RateLimit,
    pub(super) player_frames: RateLimit,
    pub(super) grant_resend: RateLimit,
    pub(super) actor_hit: RateLimit,
}

impl FloodGuard {
    pub(super) fn new(now: Instant) -> Self {
        Self {
            chat: RateLimit::new(5.0, 2.0, now),
            command: RateLimit::new(10.0, 4.0, now),
            // A press and a release per key, a few keys a second: far above hands, far below a flood of Lua handlers.
            action: RateLimit::new(20.0, 10.0, now),
            vehicle: RateLimit::new(30.0, 15.0, now),
            // An answer takes a human decision; a script reopening a dialog at once still fits.
            dialog: RateLimit::new(5.0, 2.0, now),
            // The client sends a settled item at most 10 times a second, however fast the list runs.
            menu_hover: RateLimit::new(20.0, 12.0, now),
            // Far above hands. What a step sends is bounded by the ack it waits for (`OpenMenu::level_event`).
            menu: RateLimit::new(10.0, 5.0, now),
            // One answer closes an offer and the next takes a resource's show, so this only bounds junk.
            offer: RateLimit::new(5.0, 2.0, now),
            // One answer closes a move and the next takes a resource's call, so this only bounds junk.
            redirect: RateLimit::new(5.0, 2.0, now),
            // A pick and a commit per drag, far above hands.
            entity_edit: RateLimit::new(20.0, 10.0, now),
            // An edit on Enter or blur, a page of the list per scroll, a placement per click: far above hands.
            studio: RateLimit::new(30.0, 20.0, now),
            // A page sends an edit on Enter or blur and a hover per settled item: far above hands.
            view: RateLimit::new(20.0, 10.0, now),
            // A login form submitted by hand: a few at once, then one per two seconds.
            auth: RateLimit::new(3.0, 0.5, now),
            // `player_waypoint` events: a click on the map or the game taking the waypoint off on arrival, far above hands.
            // A change past it is told later, the latest only.
            waypoint: RateLimit::new(5.0, 2.0, now),
            // The client reports at most 5 times a second.
            edit_camera: RateLimit::new(10.0, 6.0, now),
            // Crossings a body can make, with room for a whole set created around it.
            checkpoint: RateLimit::new(20.0, 4.0, now),
            // Crossings of its player and the vehicles it controls: a fast car through a row of zones, with room for a
            // pile created around them.
            colshape: RateLimit::new(64.0, 16.0, now),
            // A check walks every colshape, and position frames come at up to `PLAYER_FRAMES` a second. Often enough that a
            // fast vehicle does not skip a zone; the tick covers what this leaves out.
            colshape_scan: RateLimit::new(40.0, 30.0, now),
            vehicle_frames: IdMap::default(),
            vehicle_frames_total: RateLimit::jittered(VEHICLE_FRAMES_PER_CONNECTION, now),
            siren: RateLimit::new(SIREN_SWITCH_BURST, SIREN_SWITCHES, now),
            player_frames: RateLimit::jittered(PLAYER_FRAMES, now),
            grant_resend: RateLimit::new(GRANT_RESEND_BURST, GRANT_RESENDS, now),
            // A shotgun's pellets on a crowd at once, a minigun's bullets and a fire's sums: far above a game, far below a
            // flood that scans every actor.
            actor_hit: RateLimit::new(ACTOR_HITS_BURST, ACTOR_HITS, now),
        }
    }
}

/// The connected clients by address, and the one lookup by player id every cross-player operation goes through.
pub(super) struct Clients {
    by_addr: HashMap<SocketAddr, Client>,
    // Where each registered id lives, by id. Exact because a client's `player.id` never changes while it is registered.
    addr_of: Box<[Option<SocketAddr>]>,
}

impl Default for Clients {
    fn default() -> Self {
        Self {
            by_addr: HashMap::new(),
            addr_of: vec![None; MAX_PLAYERS].into_boxed_slice(),
        }
    }
}

impl Clients {
    /// The address of player `id`.
    pub(super) fn addr_of(&self, id: u32) -> Option<SocketAddr> {
        *self.addr_of.get(id as usize)?
    }

    pub(super) fn by_id(&self, id: u32) -> Option<&Client> {
        self.entry_by_id(id).map(|(_, c)| c)
    }

    pub(super) fn by_id_mut(&mut self, id: u32) -> Option<&mut Client> {
        self.entry_by_id_mut(id).map(|(_, c)| c)
    }

    pub(super) fn entry_by_id(&self, id: u32) -> Option<(&SocketAddr, &Client)> {
        let entry = self.by_addr.get_key_value(&self.addr_of(id)?)?;
        debug_assert_eq!(entry.1.player.id, id, "id index out of sync");
        Some(entry)
    }

    pub(super) fn entry_by_id_mut(&mut self, id: u32) -> Option<(&SocketAddr, &mut Client)> {
        let addr = self.addr_of.get(id as usize)?.as_ref()?;
        let c = self.by_addr.get_mut(addr)?;
        debug_assert_eq!(c.player.id, id, "id index out of sync");
        Some((addr, c))
    }

    pub(super) fn get(&self, addr: &SocketAddr) -> Option<&Client> {
        self.by_addr.get(addr)
    }

    pub(super) fn get_mut(&mut self, addr: &SocketAddr) -> Option<&mut Client> {
        self.by_addr.get_mut(addr)
    }

    pub(super) fn contains_key(&self, addr: &SocketAddr) -> bool {
        self.by_addr.contains_key(addr)
    }

    /// Registers `client` at `addr`; its id must be free.
    pub(super) fn insert(&mut self, addr: SocketAddr, client: Client) -> Option<Client> {
        let id = client.player.id;
        debug_assert!(self.addr_of(id).is_none_or(|a| a == addr), "id {id} already registered");
        let old = self.by_addr.insert(addr, client);
        if let Some(old) = &old {
            self.addr_of[old.player.id as usize] = None;
        }
        self.addr_of[id as usize] = Some(addr);
        old
    }

    pub(super) fn remove(&mut self, addr: &SocketAddr) -> Option<Client> {
        let c = self.by_addr.remove(addr)?;
        self.addr_of[c.player.id as usize] = None;
        Some(c)
    }

    pub(super) fn len(&self) -> usize {
        self.by_addr.len()
    }

    pub(super) fn keys(&self) -> hash_map::Keys<'_, SocketAddr, Client> {
        self.by_addr.keys()
    }

    pub(super) fn values(&self) -> hash_map::Values<'_, SocketAddr, Client> {
        self.by_addr.values()
    }

    pub(super) fn values_mut(&mut self) -> hash_map::ValuesMut<'_, SocketAddr, Client> {
        self.by_addr.values_mut()
    }

    pub(super) fn iter(&self) -> hash_map::Iter<'_, SocketAddr, Client> {
        self.by_addr.iter()
    }

    pub(super) fn iter_mut(&mut self) -> hash_map::IterMut<'_, SocketAddr, Client> {
        self.by_addr.iter_mut()
    }
}

impl std::ops::Index<&SocketAddr> for Clients {
    type Output = Client;

    fn index(&self, addr: &SocketAddr) -> &Client {
        &self.by_addr[addr]
    }
}
