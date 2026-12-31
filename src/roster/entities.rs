//! Server-owned world entities: pickups, labels, blips, markers, gang zones, checkpoints, objects, actors, colshapes.

use super::*;
use crate::protocol::{Ceilings, TrafficLights};
use crate::traffic_lights::TrafficLightsView;

// Touch radius against the player's last server-known position: coarse and jitter-tolerant (the position lags a sync
// interval; the client detects tighter). A sanity gate, not anti-cheat.
pub(crate) const PICKUP_TOUCH_RADIUS: f32 = 6.0;
// How often a running clock is resynced to every client: the tick (1 s) is finer, so it fires on the first tick past it.
pub(super) const CLOCK_RESYNC_INTERVAL: Duration = Duration::from_secs(45);
// The world weather until a resource sets one: id 1, clear.
pub(crate) const DEFAULT_WEATHER: u8 = 1;

/// One server-owned world pickup. The server is the authority for which pickups exist; the
/// client mirrors this as a native pickup it creates/removes (native auto-creation is off on the client).
#[derive(Clone)]
pub(crate) struct Pickup {
    pub id: u32,
    pub model: u32,
    pub pos: [f32; 3],
    pub scale: f32,      // server-owned uniform object scale; 1.0 = stock. On the wire (PickupSync).
    pub highlight: bool, // server-owned: show the pickup highlight effect; true = stock. On the wire.
    // Grows with each move: an edit proposed at an older one is refused.
    pub rev: u32,
    // `behavior` = what an accepted touch does; `respawn` (collectible only) = delay before reactivation (None = gone);
    // `active` false while waiting to respawn (not shown, not touchable); `respawn_at` = the deadline.
    pub behavior: PickupBehavior,
    pub respawn: Option<Duration>,
    pub active: bool,
    pub respawn_at: Option<Instant>,
    // The scope this pickup lives in. Server-only (never on the wire): the client mirrors whatever
    // PickupSync it is sent, and the server decides — via this scope, `viewer`, `visibility` and distance — who gets
    // that PickupSync. Default scope (main world) for ordinary creation; `add_pickup_scoped` sets it explicitly.
    pub scope: WorldScope,
    // The only player it is shown to (None = everyone); the pickup goes with that player.
    pub viewer: Option<u32>,
    // Who among those `viewer` allows it is shown to; a touch needs it shown.
    pub visibility: PlayerVisibility,
}

impl Pickup {
    /// Whether player `player` in `scope` may hold it now; distance aside.
    pub(crate) fn shown_to(&self, player: u32, scope: WorldScope) -> bool {
        self.active && self.scope == scope && self.viewer.is_none_or(|v| v == player) && self.visibility.shows(player)
    }
}

/// Outcome of an accepted touch, handed to the gamemode as `PickupInteracted`. The core does NOT consume here: the
/// gamemode decides (e.g. declining at full vital) via `collect_pickup`. `Collectible` = an active collectible touched
/// (the client re-touches until consumed); `Static` = enter-only (latched).
pub(crate) enum TouchOutcome {
    Collectible { model: u32 },
    Static { model: u32 },
}

impl Roster {
    /// Creates a pickup in `scope` (server-only; never on the wire) and streams it to players in range. Returns id +
    /// sends. The caller checks the spec.
    pub(crate) fn add_pickup_scoped(&mut self, spec: PickupSpec, scope: WorldScope) -> (u32, Vec<Send>) {
        let id = self.next_pickup_id;
        self.next_pickup_id = self.next_pickup_id.checked_add(1).unwrap_or(1);
        let p = Pickup {
            id,
            model: spec.model,
            pos: spec.pos,
            scale: spec.scale,
            highlight: spec.highlight,
            rev: 0,
            behavior: spec.behavior,
            respawn: spec.respawn,
            active: true,
            respawn_at: None,
            scope,
            viewer: spec.viewer.map(|v| v.0),
            visibility: PlayerVisibility::all(true),
        };
        self.pickups.push(p);
        // Stream the new pickup to whoever shares its scope and is in range now — one reconcile pass.
        (id, self.reconcile_streaming())
    }

    /// Classifies an accepted touch (order and proximity already validated) for the gamemode; never consumes. Collectible:
    /// reported on every touch while active. Static: once per entry. None for no active pickup or a latched static re-touch.
    pub(crate) fn apply_pickup_touch(&mut self, id: u32, player_id: u32) -> Option<TouchOutcome> {
        let p = self.pickups.iter().find(|p| p.id == id && p.active)?;
        let model = p.model;
        match p.behavior {
            PickupBehavior::Static => {
                // While the player stays in range the client keeps re-sending; the latch makes repeats no-ops until it leaves.
                if self.static_inside.entry(id).or_default().insert(player_id) {
                    Some(TouchOutcome::Static { model })
                } else {
                    None
                }
            }
            // Reported on every accepted touch while active; the gamemode consumes (or declines) via consume_pickup.
            PickupBehavior::Collectible => Some(TouchOutcome::Collectible { model }),
        }
    }

    /// Consumes an active COLLECTIBLE on the gamemode's decision: deactivate and schedule its respawn, or drop it. None for
    /// statics and absent/consumed ids (idempotent). The effect is applied separately by the gamemode.
    pub(crate) fn consume_pickup(&mut self, id: u32) -> Option<Vec<Send>> {
        let idx = self
            .pickups
            .iter()
            .position(|p| p.id == id && p.active && p.behavior == PickupBehavior::Collectible)?;
        if let Some(delay) = self.pickups[idx].respawn {
            self.pickups[idx].active = false;
            self.pickups[idx].respawn_at = Some(self.now + delay);
        } else {
            self.pickups.remove(idx); // gone for good
        }
        // The pickup is no longer active/present, so the reconcile streams it OUT of every player that had it shown.
        Some(self.reconcile_streaming())
    }

    /// Reactivates collected pickups past their `respawn_at`; the tick's streaming reconcile then shows them, no global
    /// re-broadcast.
    pub(crate) fn reactivate_due_pickups(&mut self) {
        let now = self.now;
        for p in self
            .pickups
            .iter_mut()
            .filter(|p| !p.active && p.respawn_at.is_some_and(|t| t <= now))
        {
            p.active = true;
            p.respawn_at = None;
        }
    }

    // Clears static-pickup enter-latches for players who have left the touch radius (or disconnected), so a player who
    // walks away and returns gets a fresh interaction. The radius is the one a touch is accepted at: a player counts as
    // still inside until its last-known position passes the acceptance boundary.
    pub(super) fn clear_static_latches(&mut self) {
        let r2 = PICKUP_TOUCH_RADIUS * PICKUP_TOUCH_RADIUS;
        let positions: HashMap<u32, [f32; 3]> = self
            .clients
            .values()
            .map(|c| (c.player.id, c.player.last_pos()))
            .collect();
        let pickups = &self.pickups;
        self.static_inside.retain(|&pid, players| {
            let Some(p) = pickups.iter().find(|p| p.id == pid && p.active) else {
                return false; // pickup gone -> drop the whole latch set
            };
            players.retain(|player_id| {
                positions.get(player_id).is_some_and(|pos| {
                    let d2: f32 = (0..3).map(|i| (pos[i] - p.pos[i]).powi(2)).sum();
                    d2 <= r2 // still inside -> keep latched; left/disconnected -> drop
                })
            });
            !players.is_empty()
        });
    }

    /// Moves pickup `id` (the caller checks `pos`) under a new revision: every player it is streamed to is shown it again
    /// there, then the stream follows the new place. None for no such pickup.
    pub(crate) fn set_pickup_position(&mut self, id: u32, pos: [f32; 3]) -> Option<Vec<Send>> {
        let p = self.pickups.iter_mut().find(|p| p.id == id)?;
        p.pos = pos;
        p.rev = p.rev.wrapping_add(1);
        let p = &*p;
        let now = self.now;
        let mut out = Vec::new();
        // As in `resend_pickup_pose`; the reconcile below shows and hides the rest.
        let shown = |c: &Client| c.player.streamed.contains_key(&id) && p.shown_to(c.player.id, c.player.scope);
        // Critical, so it is not refused at the soft cap; past the hard cap the link drops. A copy skipped here keeps
        // its old revision in `streamed`, so the stream shows it again once it is shown to that player.
        for (&addr, c) in self.clients.iter_mut().filter(|(_, c)| shown(c)) {
            if let Some(packet) = c
                .reliable
                .enqueue_critical(now, |event_id| pickup_event(event_id, p, true))
            {
                c.player.streamed.insert(id, Some(p.rev));
                out.push(Send::one(addr, packet));
            }
        }
        out.extend(self.reconcile_streaming());
        Some(out)
    }

    /// Removes a server-owned pickup (if present) and enqueues a remove `PickupSync` to everyone.
    /// Returns the (addr, packet) sends, or None if no such pickup id (the facade maps None to `PickupNotFound`).
    pub(crate) fn remove_pickup(&mut self, id: u32) -> Option<Vec<Send>> {
        let idx = self.pickups.iter().position(|p| p.id == id)?;
        self.pickups.remove(idx);
        self.static_inside.remove(&id); // drop any enter-latch (no-op for collectibles)
        // The pickup is gone, so the reconcile streams it OUT of every player that had it shown.
        Some(self.reconcile_streaming())
    }

    pub(crate) fn pickup(&self, id: u32) -> Option<&Pickup> {
        self.pickups.iter().find(|p| p.id == id)
    }

    /// The only player pickup `id` is shown to, `Some(None)` for everyone; None for no such pickup.
    pub(crate) fn pickup_viewer(&self, id: u32) -> Option<Option<u32>> {
        self.pickups.iter().find(|p| p.id == id).map(|p| p.viewer)
    }

    /// Shows or hides pickup `id` for one player, or for everyone, which drops the per-player choices; the stream
    /// follows at once. None for no such pickup.
    pub(crate) fn set_pickup_visible(&mut self, id: u32, player: Option<u32>, visible: bool) -> Option<Vec<Send>> {
        let p = self.pickups.iter_mut().find(|p| p.id == id)?;
        match player {
            Some(player) => p.visibility.set_for(player, visible),
            None => p.visibility = PlayerVisibility::all(visible),
        }
        // The pickup left the players it is hidden from: shown again, it is a new entry even to one who never moved.
        if let Some(inside) = self.static_inside.get_mut(&id) {
            inside.retain(|&player| p.visibility.shows(player));
        }
        Some(self.reconcile_streaming())
    }

    /// Removes the pickups shown only to a departed player and its choices on the others. No client holds them but its
    /// own, which is gone, so nothing is sent.
    pub(super) fn forget_player_pickups(&mut self, player: u32) {
        let static_inside = &mut self.static_inside;
        self.pickups.retain(|p| {
            let keep = p.viewer != Some(player);
            if !keep {
                static_inside.remove(&p.id);
            }
            keep
        });
        for p in &mut self.pickups {
            p.visibility.forget(player);
        }
    }

    pub(crate) fn add_label(&mut self, spec: LabelSpec) -> Option<(u32, Vec<Send>)> {
        let id = self.world_elements.add_label(spec)?;
        Some((id, self.reconcile_streaming()))
    }

    pub(crate) fn add_blip(&mut self, mut spec: BlipSpec) -> Option<(u32, Vec<Send>)> {
        // A viewer the entity is not streamed to has only this position until the first refresh.
        let place = match spec.attach {
            Attach::None => spec.pos,
            Attach::Vehicle(vehicle) => self.vehicle(vehicle)?.pos,
            Attach::Player(player) => self.clients.by_id(player)?.player.last_pos,
        };
        // Outside the world a client's decoder refuses the blip, which would stall its reliable lane.
        if pos_in_world(place) {
            spec.pos = place;
        }
        let id = self.world_elements.add_blip(spec, self.now)?;
        Some((id, self.reconcile_streaming()))
    }

    pub(crate) fn add_marker(&mut self, mut spec: MarkerSpec) -> Option<(u32, Vec<Send>)> {
        // As a blip: a viewer the entity is not streamed to has only this position until the first refresh.
        let place = match spec.attach {
            Attach::None => spec.pos,
            Attach::Vehicle(vehicle) => self.vehicle(vehicle)?.pos,
            Attach::Player(player) => self.clients.by_id(player)?.player.last_pos,
        };
        if pos_in_world(place) {
            spec.pos = place;
        }
        let id = self.world_elements.add_marker(spec, self.now)?;
        Some((id, self.reconcile_streaming()))
    }

    pub(crate) fn remove_marker(&mut self, id: u32) -> Option<Vec<Send>> {
        self.world_elements
            .remove_marker(id)
            .then(|| self.reconcile_streaming())
    }

    pub(crate) fn marker_spec(&self, id: u32) -> Option<MarkerSpec> {
        self.world_elements.marker(id)
    }

    pub(crate) fn edit_marker(&mut self, id: u32, edit: impl FnOnce(&mut MarkerSpec)) -> Option<Vec<Send>> {
        self.world_elements
            .edit_marker(id, edit)
            .then(|| self.reconcile_streaming())
    }

    pub(crate) fn add_gang_zone(&mut self, spec: GangZoneSpec, everyone: bool) -> Option<(u32, Vec<Send>)> {
        let id = self.world_elements.add_gang_zone(spec, everyone)?;
        Some((id, self.reconcile_streaming()))
    }

    pub(crate) fn add_building_removal(&mut self, spec: BuildingRemovalSpec) -> Option<(u32, Vec<Send>)> {
        let id = self.world_elements.add_building_removal(spec)?;
        Some((id, self.reconcile_streaming()))
    }

    pub(crate) fn remove_building_removal(&mut self, id: u32) -> Option<Vec<Send>> {
        self.world_elements
            .remove_building_removal(id)
            .then(|| self.reconcile_streaming())
    }

    pub(crate) fn building_removal_exists(&self, id: u32) -> bool {
        self.world_elements.building_removal_exists(id)
    }

    pub(crate) fn add_sea_level(&mut self, level: f32, scope: WorldScope) -> Option<(u32, Vec<Send>)> {
        let id = self.world_elements.add_sea_level(level, scope)?;
        Some((id, self.reconcile_streaming()))
    }

    pub(crate) fn remove_sea_level(&mut self, id: u32) -> Option<Vec<Send>> {
        self.world_elements
            .remove_sea_level(id)
            .then(|| self.reconcile_streaming())
    }

    /// Takes its client's word that it applied the sea level of the `WaterLevel` with event id `level_event`; false if
    /// no level waiting for that word was sent under that id.
    pub(crate) fn accept_water_applied(&mut self, addr: SocketAddr, level_event: u32) -> bool {
        let now = self.now;
        self.clients
            .get_mut(&addr)
            .is_some_and(|c| c.shown_elements.note_sea_applied(level_event, now))
    }

    /// The sea level of `scope`, None for the game's own (ADR 0072).
    pub(crate) fn sea_level(&self, scope: WorldScope) -> Option<f32> {
        self.world_elements.sea_level(scope)
    }

    pub(crate) fn add_world_gravity(&mut self, gravity: f32, scope: WorldScope) -> Option<(u32, Vec<Send>)> {
        let id = self.world_elements.add_world_gravity(gravity, scope)?;
        Some((id, self.reconcile_streaming()))
    }

    pub(crate) fn remove_world_gravity(&mut self, id: u32) -> Option<Vec<Send>> {
        self.world_elements
            .remove_world_gravity(id)
            .then(|| self.reconcile_streaming())
    }

    /// The gravity of `scope`, None for the game's own (ADR 0093).
    pub(crate) fn world_gravity(&self, scope: WorldScope) -> Option<f32> {
        self.world_elements.world_gravity(scope)
    }

    pub(crate) fn replace_world_gravity(&mut self, id: u32, gravity: f32) -> Option<Vec<Send>> {
        self.world_elements
            .replace_world_gravity(id, gravity)
            .then(|| self.reconcile_streaming())
    }

    pub(crate) fn world_gravity_scope(&self, id: u32) -> Option<WorldScope> {
        self.world_elements.world_gravity_scope(id)
    }

    pub(crate) fn add_world_properties(&mut self, properties: u8, scope: WorldScope) -> Option<(u32, Vec<Send>)> {
        let id = self.world_elements.add_world_properties(properties, scope)?;
        Some((id, self.reconcile_streaming()))
    }

    pub(crate) fn remove_world_properties(&mut self, id: u32) -> Option<Vec<Send>> {
        self.world_elements
            .remove_world_properties(id)
            .then(|| self.reconcile_streaming())
    }

    pub(crate) fn replace_world_properties(&mut self, id: u32, properties: u8) -> Option<Vec<Send>> {
        self.world_elements
            .replace_world_properties(id, properties)
            .then(|| self.reconcile_streaming())
    }

    /// The properties on in `scope`, `WORLD_PROPERTY_*` bits (ADR 0137).
    pub(crate) fn world_properties(&self, scope: WorldScope) -> u8 {
        self.world_elements.world_properties(scope)
    }

    pub(crate) fn world_properties_scope(&self, id: u32) -> Option<WorldScope> {
        self.world_elements.world_properties_scope(id)
    }

    pub(crate) fn add_world_ceilings(&mut self, ceilings: Ceilings, scope: WorldScope) -> Option<(u32, Vec<Send>)> {
        let id = self.world_elements.add_world_ceilings(ceilings, scope)?;
        Some((id, self.reconcile_streaming()))
    }

    pub(crate) fn remove_world_ceilings(&mut self, id: u32) -> Option<Vec<Send>> {
        self.world_elements
            .remove_world_ceilings(id)
            .then(|| self.reconcile_streaming())
    }

    pub(crate) fn replace_world_ceilings(&mut self, id: u32, ceilings: Ceilings) -> Option<Vec<Send>> {
        self.world_elements
            .replace_world_ceilings(id, ceilings)
            .then(|| self.reconcile_streaming())
    }

    /// The flight ceilings of `scope` (ADR 0138).
    pub(crate) fn world_ceilings(&self, scope: WorldScope) -> Ceilings {
        self.world_elements.world_ceilings(scope)
    }

    pub(crate) fn world_ceilings_scope(&self, id: u32) -> Option<WorldScope> {
        self.world_elements.world_ceilings_scope(id)
    }

    pub(crate) fn add_world_game_speed(&mut self, speed: f32, scope: WorldScope) -> Option<(u32, Vec<Send>)> {
        let id = self.world_elements.add_world_game_speed(speed, scope)?;
        Some((id, self.reconcile_streaming()))
    }

    pub(crate) fn remove_world_game_speed(&mut self, id: u32) -> Option<Vec<Send>> {
        self.world_elements
            .remove_world_game_speed(id)
            .then(|| self.reconcile_streaming())
    }

    /// The game speed of `scope`, None for the game's own (ADR 0139).
    pub(crate) fn world_game_speed(&self, scope: WorldScope) -> Option<f32> {
        self.world_elements.world_game_speed(scope)
    }

    pub(crate) fn replace_world_game_speed(&mut self, id: u32, speed: f32) -> Option<Vec<Send>> {
        self.world_elements
            .replace_world_game_speed(id, speed)
            .then(|| self.reconcile_streaming())
    }

    pub(crate) fn world_game_speed_scope(&self, id: u32) -> Option<WorldScope> {
        self.world_elements.world_game_speed_scope(id)
    }

    pub(crate) fn add_traffic_lights(&mut self, lights: TrafficLights, scope: WorldScope) -> Option<(u32, Vec<Send>)> {
        let id = self.world_elements.add_traffic_lights(lights, scope)?;
        Some((id, self.reconcile_streaming()))
    }

    pub(crate) fn remove_traffic_lights(&mut self, id: u32) -> Option<Vec<Send>> {
        self.world_elements
            .remove_traffic_lights(id)
            .then(|| self.reconcile_streaming())
    }

    pub(crate) fn replace_traffic_lights(&mut self, id: u32, lights: TrafficLights) -> Option<Vec<Send>> {
        self.world_elements
            .replace_traffic_lights(id, lights)
            .then(|| self.reconcile_streaming())
    }

    pub(crate) fn traffic_lights_scope(&self, id: u32) -> Option<WorldScope> {
        self.world_elements.traffic_lights_scope(id)
    }

    /// What the traffic lights of `scope` show now (ADR 0142).
    pub(crate) fn traffic_lights_view(&self, scope: WorldScope) -> TrafficLightsView {
        self.world_elements.traffic_lights_view(scope, self.now)
    }

    pub(crate) fn stopped_traffic_lights(&self) -> TrafficLights {
        self.world_elements.stopped_traffic_lights(self.now)
    }

    pub(crate) fn add_checkpoint(&mut self, spec: CheckpointSpec) -> Option<(u32, Vec<Send>)> {
        let player = spec.player;
        let id = self.world_elements.add_checkpoint(spec)?;
        self.update_crossings_of(player);
        Some((id, self.reconcile_streaming()))
    }

    /// Creates a world marker; the players already inside get their enter now.
    pub(crate) fn add_world_marker(&mut self, spec: WorldMarkerSpec) -> Option<(u32, Vec<Send>)> {
        let id = self.world_elements.add_world_marker(spec)?;
        self.update_world_marker_crossings(spec.viewer);
        Some((id, self.reconcile_streaming()))
    }

    pub(crate) fn remove_world_marker(&mut self, id: u32) -> Option<Vec<Send>> {
        self.world_elements
            .remove_world_marker(id)
            .then(|| self.reconcile_streaming())
    }

    pub(crate) fn world_marker_spec(&self, id: u32) -> Option<WorldMarkerSpec> {
        self.world_elements.world_marker(id)
    }

    pub(crate) fn world_marker_players(&self, id: u32) -> Option<Vec<u32>> {
        self.world_elements.world_marker_players(id)
    }

    /// Changes the world marker; who is inside is checked again at once. None if it is gone.
    pub(crate) fn edit_world_marker(&mut self, id: u32, edit: impl FnOnce(&mut WorldMarkerSpec)) -> Option<Vec<Send>> {
        if !self.world_elements.edit_world_marker(id, edit) {
            return None;
        }
        let viewer = self.world_elements.world_marker(id)?.viewer;
        self.update_world_marker_crossings(viewer);
        Some(self.reconcile_streaming())
    }

    // The crossings of the players a world marker of `viewer` may concern: that one player, or everyone.
    fn update_world_marker_crossings(&mut self, viewer: Option<u32>) {
        let players: Vec<u32> = match viewer {
            Some(player) => vec![player],
            None => self.clients.values().map(|c| c.player.id).collect(),
        };
        for player in players {
            self.update_crossings_of(player);
        }
    }

    pub(crate) fn remove_label(&mut self, id: u32) -> Option<Vec<Send>> {
        self.world_elements.remove_label(id).then(|| self.reconcile_streaming())
    }

    pub(crate) fn remove_blip(&mut self, id: u32) -> Option<Vec<Send>> {
        self.world_elements.remove_blip(id).then(|| self.reconcile_streaming())
    }

    pub(crate) fn remove_gang_zone(&mut self, id: u32) -> Option<Vec<Send>> {
        self.world_elements
            .remove_gang_zone(id)
            .then(|| self.reconcile_streaming())
    }

    pub(crate) fn remove_checkpoint(&mut self, id: u32) -> Option<Vec<Send>> {
        self.world_elements
            .remove_checkpoint(id)
            .then(|| self.reconcile_streaming())
    }

    pub(super) fn object_parents(&self) -> ObjectParents {
        let mut parents = ObjectParents::default();
        self.object_parents_into(&mut parents);
        parents
    }

    /// `object_parents` into the room of an earlier pass.
    pub(super) fn object_parents_into(&self, parents: &mut ObjectParents) {
        parents.players.clear();
        parents.players.extend(self.clients.values().map(|c| {
            let rot = rotation_of_heading(c.player.last_yaw);
            (c.player.id, ParentPlace::new(c.player.last_pos, c.player.scope, rot))
        }));
        parents.vehicles.clear();
        parents.vehicles.extend(
            self.vehicles
                .iter()
                .map(|v| (v.id, ParentPlace::new(v.pos, v.scope, v.rot))),
        );
    }

    pub(crate) fn add_object(&mut self, spec: ObjectSpec) -> Result<(u32, Vec<Send>), ObjectEditError> {
        self.objects.check_new_parent(spec.model, spec.parent)?;
        let id = self.objects.add(spec).ok_or(ObjectEditError::NotFound)?;
        Ok((id, self.reconcile_streaming()))
    }

    pub(crate) fn remove_object(&mut self, id: u32) -> Option<Vec<Send>> {
        self.objects.remove(id).then(|| self.reconcile_streaming())
    }

    /// Creates an actor and shows it to whoever shares its scope and is in range. None at the limit.
    pub(crate) fn add_actor(&mut self, spec: ActorSpec) -> Option<(u32, Vec<Send>)> {
        let id = self.actors.add(spec)?;
        Some((id, self.reconcile_streaming()))
    }

    pub(crate) fn remove_actor(&mut self, id: u32) -> Option<Vec<Send>> {
        let seat = self.actors.spec(id)?.seat;
        if !self.actors.remove(id) {
            return None;
        }
        if let Some(s) = seat {
            self.note_actors_aboard(s.vehicle);
        }
        Some(self.reconcile_streaming())
    }

    pub(crate) fn actor_spec(&self, id: u32) -> Option<ActorSpec> {
        self.actors.spec(id)
    }

    pub(crate) fn add_world_weapon(&mut self, spec: WorldWeaponSpec) -> Option<(u32, Vec<Send>)> {
        let id = self.world_weapons.add(spec)?;
        Some((id, self.reconcile_streaming()))
    }

    pub(crate) fn remove_world_weapon(&mut self, id: u32) -> Option<Vec<Send>> {
        self.world_weapons.remove(id).then(|| self.reconcile_streaming())
    }

    pub(crate) fn world_weapon_spec(&self, id: u32) -> Option<WorldWeaponSpec> {
        self.world_weapons.spec(id)
    }

    /// Changes world weapon `id` under a new revision. None for no such weapon.
    pub(crate) fn edit_world_weapon(
        &mut self,
        id: u32,
        change: impl FnOnce(&mut WorldWeaponSpec),
    ) -> Option<Vec<Send>> {
        let now = self.now;
        self.world_weapons
            .edit(id, change, now)
            .then(|| self.reconcile_streaming())
    }

    /// Fires one single shot of world weapon `id` on the copies of the players it is shown to. None for no such weapon.
    pub(crate) fn fire_world_weapon(&mut self, id: u32) -> Option<Vec<Send>> {
        let now = self.now;
        self.world_weapons.fire(id, now).then(|| self.reconcile_streaming())
    }

    /// Creates an effect and plays it for whoever shares its scope and is in range. An attached one needs its entity.
    pub(crate) fn add_effect(&mut self, spec: EffectSpec) -> Result<(u32, Vec<Send>), EffectLimit> {
        let id = self.effects.add(spec)?;
        Ok((id, self.reconcile_streaming()))
    }

    pub(crate) fn remove_effect(&mut self, id: u32) -> Option<Vec<Send>> {
        self.effects.remove(id).then(|| self.reconcile_streaming())
    }

    /// Effect `id` as it is now; None once removed or ended.
    pub(crate) fn effect_spec(&self, id: u32) -> Option<EffectSpec> {
        self.effects.spec(id, self.now)
    }

    /// Creates a sound and plays it for whoever shares its scope and is in its earshot. An attached one needs its entity.
    pub(crate) fn add_sound(&mut self, spec: SoundSpec) -> Result<(u32, Vec<Send>), SoundLimit> {
        let id = self.sounds.add(spec)?;
        Ok((id, self.reconcile_streaming()))
    }

    pub(crate) fn remove_sound(&mut self, id: u32) -> Option<Vec<Send>> {
        self.sounds.remove(id).then(|| self.reconcile_streaming())
    }

    /// Sound `id`; None once removed, also with its entity.
    pub(crate) fn sound_spec(&self, id: u32) -> Option<SoundSpec> {
        self.sounds
            .spec(id)
            .filter(|s| s.attach.is_none_or(|e| self.sound_entity_exists(e)))
            .cloned()
    }

    pub(crate) fn sound_entity_exists(&self, entity: SoundEntity) -> bool {
        match entity {
            SoundEntity::Player(id) => self.player_exists(id),
            SoundEntity::Vehicle(id) => self.vehicle(id).is_some(),
            SoundEntity::Object(id) => self.objects.contains(id),
            SoundEntity::Actor(id) => self.actors.spec(id).is_some(),
        }
    }

    /// Removes every effect of `owner`.
    pub(crate) fn remove_effects_of(&mut self, owner: EffectOwner) -> Vec<Send> {
        if self.effects.remove_owner(owner) {
            self.reconcile_streaming()
        } else {
            Vec::new()
        }
    }

    pub(super) fn vehicle_places(&self) -> VehiclePlaces {
        self.vehicles.iter().map(|v| (v.id, (v.pos, v.scope))).collect()
    }

    pub(super) fn player_places(&self) -> IdMap<u32, ([f32; 3], WorldScope)> {
        self.clients
            .values()
            .map(|c| (c.player.id, (c.player.last_pos, c.player.scope)))
            .collect()
    }

    /// Sits actor `id` in `seat` of `vehicle_id`, or stands it at its own place with `None`. The seat must be one of the
    /// vehicle's own (a train's carriages are not) and free of players and other actors; the vehicle may be a wreck.
    pub(crate) fn seat_actor(&mut self, id: u32, seat: Option<(u32, u8)>) -> Result<Vec<Send>, ActorSeatError> {
        let current = self.actors.spec(id).ok_or(ActorSeatError::ActorNotFound)?.seat;
        if let Some((vehicle_id, seat)) = seat {
            let v = self.vehicle(vehicle_id).ok_or(ActorSeatError::VehicleNotFound)?;
            let own_seats = vehicle_models::seat_count(v.model)
                - vehicle_models::train_carriages(v.model) * vehicle_models::TRAIN_CARRIAGE_SEATS;
            if usize::from(seat) >= own_seats {
                return Err(ActorSeatError::InvalidSeat);
            }
            let held = current
                == Some(ActorSeat {
                    vehicle: vehicle_id,
                    seat,
                });
            if !held
                && (self.vehicle_occupant(vehicle_id, seat).is_some()
                    || self.actors.in_seat(vehicle_id, seat).is_some())
            {
                return Err(ActorSeatError::SeatTaken);
            }
        }
        let seat = seat.map(|(vehicle, seat)| ActorSeat { vehicle, seat });
        if current == seat {
            return Ok(Vec::new());
        }
        self.actors.edit(id, |spec| spec.seat = seat);
        for vehicle in [current, seat].into_iter().flatten() {
            self.note_actors_aboard(vehicle.vehicle);
        }
        Ok(self.reconcile_streaming())
    }

    // Follows a change of the actors seated in vehicle `vehicle_id` for its idle count.
    pub(super) fn note_actors_aboard(&mut self, vehicle_id: u32) {
        let aboard = self.actors.any_in(vehicle_id);
        self.vehicles.set_actors_aboard(vehicle_id, aboard, self.now);
    }

    pub(crate) fn actor_life(&self, id: u32) -> Option<ActorLife> {
        self.actors.life(id)
    }

    /// Sets the health and armor of living actor `id`; health 0 kills it, raising `actor_death` with the last damage of
    /// its life. None for no such actor, Some(None) for a dead one.
    pub(crate) fn set_actor_vitals(
        &mut self,
        id: u32,
        health: Option<f32>,
        armor: Option<f32>,
    ) -> Option<Option<Vec<Send>>> {
        let Some(died) = self.actors.set_vitals(id, health, armor)? else {
            return Some(None);
        };
        if !died {
            return Some(Some(Vec::new()));
        }
        let last = self.actors.life(id).and_then(|life| life.last_damage);
        let killer = last
            .map(|d| d.attacker)
            .filter(|&(attacker, token)| self.clients.by_id(attacker).is_some_and(|c| c.conn.token == token))
            .map(|(attacker, _)| PlayerId(attacker));
        self.push_event(GameEvent::ActorDeath(ActorDeath {
            actor: ActorId(id),
            killer,
            weapon: last.map_or(0, |d| d.weapon),
            body_part: last.map_or(0, |d| d.body_part),
        }));
        Some(Some(self.reconcile_streaming()))
    }

    /// Stands actor `id` up with full health, or restores a living one's. None for no such actor.
    pub(crate) fn respawn_actor(&mut self, id: u32) -> Option<Vec<Send>> {
        self.actors.respawn(id, self.now).then(|| self.reconcile_streaming())
    }

    /// The animation actor `id` still plays. The outer None is no such actor.
    pub(crate) fn actor_anim(&self, id: u32) -> Option<Option<ActorAnim>> {
        self.actors.anim(id, self.now)
    }

    /// Changes actor `id` and shows it again to whoever holds it. None for no such actor.
    pub(crate) fn edit_actor(&mut self, id: u32, change: impl FnOnce(&mut ActorSpec)) -> Option<Vec<Send>> {
        let model = self.actors.spec(id)?.model;
        if !self.actors.edit(id, change) {
            return None;
        }
        if self.actors.spec(id).is_some_and(|spec| spec.model != model) {
            self.drop_entity_surfaces(EntityKey::Actor(id));
        }
        Some(self.reconcile_streaming())
    }

    /// Starts `anim` on actor `id` now, or clears its animation with `None`. None for no such actor.
    pub(crate) fn set_actor_anim(&mut self, id: u32, anim: Option<ActorAnim>) -> Option<Vec<Send>> {
        if !self.actors.set_anim(id, anim, self.now) {
            return None;
        }
        self.run_actor_anims();
        Some(self.reconcile_streaming())
    }

    /// Clears the animation of actor `id`, one that ended by itself too. None for no such actor.
    pub(crate) fn clear_actor_anim(&mut self, id: u32) -> Option<Vec<Send>> {
        let had = self.actors.clear_anim(id)?;
        Some(if had { self.reconcile_streaming() } else { Vec::new() })
    }

    // The scope player `id` would be in at `interior`.
    fn scope_at(&self, id: u32, interior: i32) -> Option<WorldScope> {
        self.clients.by_id(id).map(|c| WorldScope {
            virtual_world: c.player.scope.virtual_world,
            interior,
            instance: 0,
        })
    }

    /// How many actors player `id` holds that it would not hold at `pos` in `interior`.
    pub(super) fn actors_stale_at(&self, id: u32, pos: [f32; 3], interior: i32) -> usize {
        match (self.clients.by_id(id), self.scope_at(id, interior)) {
            (Some(c), Some(scope)) => {
                let placed = self.actors.places(&self.vehicle_places());
                self.actors
                    .stale_at(pos, scope, &placed, &c.shown_actors, &mut Vec::new())
                    .len()
            }
            _ => 0,
        }
    }

    /// Hides from player `id` the actors it would not hold at `pos` in `interior`: on its stream ahead of a teleport there,
    /// so none stands in the destination when it lands.
    pub(crate) fn hide_actors_away_from(&mut self, id: u32, pos: [f32; 3], interior: i32) -> Vec<Send> {
        let now = self.now;
        let mut out = Vec::new();
        let Some(scope) = self.scope_at(id, interior) else {
            return out;
        };
        let placed = self.actors.places(&self.vehicle_places());
        let actors = &self.actors;
        if let Some((&addr, c)) = self.clients.entry_by_id_mut(id) {
            let stale = actors.stale_at(pos, scope, &placed, &c.shown_actors, &mut Vec::new());
            Actors::hide(&stale, &mut c.shown_actors, &mut c.reliable, addr, now, &mut out);
        }
        out
    }

    fn run_actor_anims(&mut self) {
        let (vehicles, world) = (&self.vehicles, &self.world_elements);
        let speed_of = |vehicle: Option<u32>, scope: WorldScope| {
            let scope = vehicle.and_then(|id| vehicles.get(id)).map_or(scope, |v| v.scope);
            world.world_game_speed(scope).unwrap_or(GAME_SPEED)
        };
        self.actors.run_anims(speed_of, self.now);
    }

    /// Drops the actor animations that ended by now; the next streaming pass shows those actors without them.
    pub(crate) fn expire_actor_anims(&mut self) {
        self.run_actor_anims();
        self.actors.expire_anims(self.now);
    }

    pub(crate) fn has_object_room(&self) -> bool {
        self.objects.has_room()
    }

    pub(crate) fn object_room(&self) -> usize {
        self.objects.room()
    }

    pub(crate) fn vehicle_room(&self) -> usize {
        MAX_ELEMENTS.saturating_sub(self.vehicles.len())
    }

    pub(crate) fn pickup_room(&self) -> usize {
        MAX_ELEMENTS.saturating_sub(self.pickups.len())
    }

    pub(crate) fn element_room(&self) -> crate::world_elements::ElementRoom {
        self.world_elements.room()
    }

    /// The live effects of `owner`, oldest first.
    pub(crate) fn effects_of(&self, owner: EffectOwner) -> Vec<u32> {
        self.effects.of(owner, self.now)
    }

    pub(crate) fn effect_room(&self, owner: EffectOwner) -> usize {
        self.effects.room(owner)
    }

    pub(crate) fn colshape_room(&self) -> usize {
        self.colshapes.room()
    }

    /// A whole map's objects, shown in one pass afterwards. The caller has checked them and the room.
    pub(crate) fn add_objects(&mut self, specs: impl IntoIterator<Item = ObjectSpec>) -> Option<Vec<u32>> {
        specs.into_iter().map(|spec| self.objects.add(spec)).collect()
    }

    pub(crate) fn object_exists(&self, id: u32) -> bool {
        self.objects.contains(id)
    }

    pub(crate) fn object_carries(&self, id: u32) -> bool {
        self.objects.carries(id)
    }

    pub(crate) fn object_spec(&self, id: u32) -> Option<ObjectSpec> {
        self.objects.spec(id)
    }

    pub(crate) fn object_pose(&self, id: u32) -> Option<([f32; 3], [f32; 3])> {
        self.objects.pose(id, self.now)
    }

    /// The running movement; Some(None) while object `id` stands, None if it is gone.
    pub(crate) fn object_movement(&self, id: u32) -> Option<Option<ObjectMovement>> {
        self.objects.movement(id)
    }

    pub(crate) fn object_moving(&self, id: u32) -> Option<bool> {
        self.objects.is_moving(id)
    }

    pub(crate) fn object_broken(&self, id: u32) -> Option<bool> {
        self.objects.is_broken(id)
    }

    pub(crate) fn object_scale(&self, id: u32) -> Option<f32> {
        self.objects.scale(id)
    }

    pub(crate) fn object_has_collision(&self, id: u32) -> Option<bool> {
        self.objects.has_collision(id)
    }

    /// Whether it changed, and what tells the viewers.
    pub(crate) fn set_object_collision(&mut self, id: u32, on: bool) -> Result<(bool, Vec<Send>), ObjectEditError> {
        let changed = self.objects.set_collision(id, on, self.now)?;
        Ok((
            changed,
            if changed {
                self.reconcile_streaming()
            } else {
                Vec::new()
            },
        ))
    }

    pub(crate) fn object_material(&self, id: u32, slot: u8) -> Option<Option<ObjectMaterial>> {
        self.objects.material(id, slot)
    }

    /// Whether it changed, and what tells the viewers.
    pub(crate) fn set_object_material(
        &mut self,
        id: u32,
        slot: u8,
        look: Option<ObjectMaterial>,
    ) -> Result<(bool, Vec<Send>), ObjectEditError> {
        let changed = self.objects.set_material(id, slot, look)?;
        Ok((
            changed,
            if changed {
                self.reconcile_streaming()
            } else {
                Vec::new()
            },
        ))
    }

    pub(crate) fn object_looks_room(
        &self,
        sizes: impl IntoIterator<Item = (u16, f32)>,
        sources: impl IntoIterator<Item = u16>,
    ) -> bool {
        self.objects.looks_room(sizes, sources)
    }

    pub(crate) fn object_size_room(&self, model: u16, scale: f32, except: Option<u32>) -> bool {
        self.objects.size_room(model, scale, except)
    }

    /// Whether it changed, and what tells the viewers.
    pub(crate) fn set_object_scale(&mut self, id: u32, scale: f32) -> Result<(bool, Vec<Send>), ObjectEditError> {
        let changed = self.objects.set_scale(id, scale, self.now)?;
        Ok((
            changed,
            if changed {
                self.reconcile_streaming()
            } else {
                Vec::new()
            },
        ))
    }

    /// Whether it changed, and what tells the viewers.
    pub(crate) fn set_object_model(&mut self, id: u32, model: u16) -> Result<(bool, Vec<Send>), ObjectEditError> {
        let changed = self.objects.set_model(id, model, self.now)?;
        if !changed {
            return Ok((false, Vec::new()));
        }
        self.drop_entity_surfaces(EntityKey::Object(id));
        Ok((true, self.reconcile_streaming()))
    }

    /// Whether it changed, and what tells the viewers.
    pub(crate) fn set_object_broken(&mut self, id: u32, on: bool) -> Result<(bool, Vec<Send>), ObjectEditError> {
        let changed = self.objects.set_broken(id, on, self.now)?;
        Ok((
            changed,
            if changed {
                self.reconcile_streaming()
            } else {
                Vec::new()
            },
        ))
    }

    pub(crate) fn set_object_position(&mut self, id: u32, pos: [f32; 3]) -> Option<Vec<Send>> {
        self.objects
            .set_position(id, pos, self.now)
            .then(|| self.reconcile_streaming())
    }

    pub(crate) fn set_object_rotation(&mut self, id: u32, rot: [f32; 3]) -> Option<Vec<Send>> {
        self.objects
            .set_rotation(id, rot, self.now)
            .then(|| self.reconcile_streaming())
    }

    pub(crate) fn move_object(
        &mut self,
        id: u32,
        to: [f32; 3],
        rot_to: Option<[f32; 3]>,
        duration: Duration,
    ) -> Result<Vec<Send>, ObjectEditError> {
        let now = self.now;
        let (_, rot_now) = self.objects.pose(id, now).ok_or(ObjectEditError::NotFound)?;
        self.objects
            .start_move(id, to, rot_to.unwrap_or(rot_now), duration, now)?;
        Ok(self.reconcile_streaming())
    }

    /// Some(whether it was moving), None if no such object.
    pub(crate) fn stop_object(&mut self, id: u32) -> Option<(bool, Vec<Send>)> {
        let was_moving = self.objects.stop_move(id, self.now)?;
        Some((was_moving, self.reconcile_streaming()))
    }

    pub(crate) fn attach_object(
        &mut self,
        id: u32,
        parent: ObjectParent,
        pos: [f32; 3],
        rot: [f32; 3],
    ) -> Result<Vec<Send>, ObjectEditError> {
        self.objects.attach(id, parent, pos, rot, self.now)?;
        Ok(self.reconcile_streaming())
    }

    pub(crate) fn attach_object_in_place(
        &mut self,
        id: u32,
        parent: ObjectParent,
    ) -> Result<Vec<Send>, ObjectEditError> {
        let parents = self.object_parents();
        self.objects.attach_in_place(id, parent, &parents, self.now)?;
        Ok(self.reconcile_streaming())
    }

    /// Some(whether it was attached), None if no such object.
    pub(crate) fn detach_object(&mut self, id: u32) -> Option<(bool, Vec<Send>)> {
        let parents = self.object_parents();
        let was_attached = self.objects.detach(id, &parents, self.now)?;
        Some((was_attached, self.reconcile_streaming()))
    }

    pub(crate) fn advance_objects(&mut self) {
        self.objects.advance(self.now);
        for id in self.objects.drain_move_ends() {
            self.events.push(self.now, GameEvent::ObjectMoveEnd(ObjectId(id)));
        }
    }

    /// Streams to a player what it will stand on at `pos`, ahead of the teleport or spawn that puts it there: `keep_free`
    /// places of its queue stay for what follows on the stream, that teleport or spawn among them.
    pub(crate) fn stream_objects_to(&mut self, id: u32, pos: [f32; 3], interior: i32, keep_free: usize) -> Vec<Send> {
        let now = self.now;
        let parents = self.object_parents();
        let placed = self.objects.places(&parents, now);
        let mut out = Vec::new();
        let objects = &self.objects;
        if let Some((&addr, c)) = self.clients.entry_by_id_mut(id) {
            let viewer = ObjectViewer {
                id,
                pos,
                scope: WorldScope {
                    virtual_world: c.player.scope.virtual_world,
                    interior,
                    instance: 0,
                },
                streamed_players: &c.player.streamed_players,
                streamed_vehicles: &c.player.streamed_vehicles,
            };
            objects.reconcile(
                viewer,
                &placed,
                &mut c.shown_objects,
                &mut c.reliable,
                addr,
                now,
                &mut out,
                ObjectPass::Landing { keep_free },
            );
        }
        out
    }

    // What a player at `pos` should hold: how many of them it does not hold yet, and their ids.
    pub(super) fn objects_wanted_at(&self, id: u32, pos: [f32; 3], interior: i32) -> (usize, HashSet<u32>) {
        let now = self.now;
        let parents = self.object_parents();
        let placed = self.objects.places(&parents, now);
        let Some(c) = self.clients.by_id(id) else {
            return (0, HashSet::new());
        };
        let viewer = ObjectViewer {
            id,
            pos,
            scope: WorldScope {
                virtual_world: c.player.scope.virtual_world,
                interior,
                instance: 0,
            },
            streamed_players: &c.player.streamed_players,
            streamed_vehicles: &c.player.streamed_vehicles,
        };
        self.objects.wanted_by(&viewer, &placed, &c.shown_objects)
    }

    /// A spawn grant to send now, or None when it is held: it travels outside the reliable queue and must not overtake the
    /// floor at `pos` it lands on. `release_spawn_grants` sends a held one. A repeated request for the same point keeps the wait.
    pub(crate) fn grant_behind_objects(
        &mut self,
        id: u32,
        pos: [f32; 3],
        interior: i32,
        packet: Outbound,
    ) -> Option<Send> {
        self.flush_stream_batch(); // the floor still missing is counted against the objects shown
        let c = self.clients.by_id_mut(id)?;
        let after_event = c
            .held_spawn_grant
            .as_ref()
            .filter(|held| held.pos == pos && held.interior == interior)
            .and_then(|held| held.after_event);
        c.held_spawn_grant = Some(HeldSpawnGrant {
            pos,
            interior,
            after_event,
            packet,
        });
        self.advance_held_grant(id)
    }

    // The held grant of `id` if its floor and the physical properties of models and surfaces are on the client by now: all
    // of the floor on the queue, and that part and every ModelPhysics and SurfaceProperties queued by then acked.
    pub(super) fn advance_held_grant(&mut self, id: u32) -> Option<Send> {
        let mut held = self.clients.by_id(id)?.held_spawn_grant.clone()?;
        let wanted = if held.after_event.is_none() {
            Some(self.objects_wanted_at(id, held.pos, held.interior))
        } else {
            None
        };
        let (&addr, c) = self.clients.entry_by_id_mut(id)?;
        if let Some((missing, ids)) = wanted {
            if missing > 0 {
                return None;
            }
            let floor = c.reliable.newest_unacked(
                |p| matches!(p, Outbound::ObjectState { object_id, active: true, .. } if ids.contains(object_id)),
            );
            // The map's objects at the spawn move by the models' properties, and the player steps, drives and shoots on
            // the surfaces. Properties queued later reach the client as after a spawn, so a resource that keeps changing
            // them cannot hold the grant.
            let properties = c
                .reliable
                .newest_unacked(|p| matches!(p, Outbound::ModelPhysics { .. } | Outbound::SurfaceProperties { .. }));
            held.after_event = floor.max(properties);
        }
        if held.after_event.is_some_and(|event| !c.reliable.acked(event)) {
            c.held_spawn_grant = Some(held);
            return None;
        }
        c.held_spawn_grant = None;
        Some(Send::one(addr, held.packet))
    }

    /// The held spawn grants whose floor is on the client. One the player no longer waits for is dropped.
    pub(crate) fn release_spawn_grants(&mut self) -> Vec<Send> {
        let mut holding = Vec::new();
        for c in self.clients.values_mut() {
            if c.held_spawn_grant.is_none() {
                continue;
            }
            if c.player.is_respawning() || c.player.awaiting_connect_spawn() {
                holding.push(c.player.id);
            } else {
                c.held_spawn_grant = None;
            }
        }
        holding
            .into_iter()
            .filter_map(|id| self.advance_held_grant(id))
            .collect()
    }

    pub(crate) fn blip_spec(&self, id: u32) -> Option<BlipSpec> {
        self.world_elements.blip(id)
    }

    pub(crate) fn label_spec(&self, id: u32) -> Option<LabelSpec> {
        self.world_elements.label(id)
    }

    pub(crate) fn gang_zone_spec(&self, id: u32) -> Option<GangZoneSpec> {
        self.world_elements.gang_zone(id).cloned()
    }

    /// Whether the gang zone's show and hide choices show it to `player`, its scope aside; None if it is gone.
    pub(crate) fn gang_zone_shows(&self, id: u32, player: u32) -> Option<bool> {
        self.world_elements.gang_zone_shows(id, player)
    }

    pub(crate) fn edit_label(&mut self, id: u32, edit: impl FnOnce(&mut LabelSpec)) -> Option<Vec<Send>> {
        self.world_elements
            .edit_label(id, edit)
            .then(|| self.reconcile_streaming())
    }

    pub(crate) fn edit_blip(&mut self, id: u32, edit: impl FnOnce(&mut BlipSpec)) -> Option<Vec<Send>> {
        self.world_elements
            .edit_blip(id, edit)
            .then(|| self.reconcile_streaming())
    }

    pub(crate) fn edit_gang_zone(&mut self, id: u32, edit: impl FnOnce(&mut GangZoneSpec)) -> Option<Vec<Send>> {
        self.world_elements
            .edit_gang_zone(id, edit)
            .then(|| self.reconcile_streaming())
    }

    pub(crate) fn set_gang_zone_visible(&mut self, id: u32, player: Option<u32>, visible: bool) -> Option<Vec<Send>> {
        self.world_elements
            .set_gang_zone_visible(id, player, visible)
            .then(|| self.reconcile_streaming())
    }

    pub(crate) fn checkpoint_inside(&self, id: u32) -> Option<bool> {
        self.world_elements.checkpoint_inside(id)
    }

    pub(crate) fn checkpoint_player(&self, id: u32) -> Option<u32> {
        self.world_elements.checkpoint_player(id)
    }

    pub(crate) fn checkpoint_ids(&self) -> impl Iterator<Item = u32> + '_ {
        self.world_elements.checkpoint_ids()
    }

    /// Creates a colshape; what is already inside gets its enter in the next pass.
    pub(crate) fn add_colshape(&mut self, form: ColshapeForm, scope: WorldScope) -> Option<u32> {
        let id = self.colshapes.add(form, scope)?;
        // Only the new one: the rest are up to date, and a resource may create thousands in a row.
        let players: Vec<u32> = self.clients.values().map(|c| c.player.id).collect();
        for player in players {
            self.scan_player_colshapes(player, ColshapePass::Newest);
        }
        for vehicle in self.vehicle_ids() {
            self.scan_vehicle_colshapes(vehicle, ColshapePass::Newest);
        }
        Some(id)
    }

    /// None if it is gone. An outline shown to someone is hidden at once; one shown to nobody costs no pass.
    pub(crate) fn remove_colshape(&mut self, id: u32) -> Option<Vec<Send>> {
        let shown = self.colshapes.remove(id)?;
        Some(if shown { self.reconcile_streaming() } else { Vec::new() })
    }

    /// Gives the colshape a new form; who is inside is checked again at once. None if it is gone.
    pub(crate) fn set_colshape_form(&mut self, id: u32, form: ColshapeForm) -> Option<Vec<Send>> {
        let scope = self.colshapes.scope(id)?;
        self.colshapes.set_form(id, form);
        // Only what is in its scope: anything else is outside it whatever its form.
        let players: Vec<u32> = self
            .clients
            .values()
            .filter(|c| c.player.scope == scope)
            .map(|c| c.player.id)
            .collect();
        for player in players {
            self.scan_player_colshapes(player, ColshapePass::Only(id));
        }
        let vehicles: Vec<u32> = self
            .vehicles
            .iter()
            .filter(|v| v.scope == scope)
            .map(|v| v.id)
            .collect();
        for vehicle in vehicles {
            self.scan_vehicle_colshapes(vehicle, ColshapePass::Only(id));
        }
        Some(self.reconcile_streaming())
    }

    /// Shows or hides the colshape's form to one player; None if it is gone.
    pub(crate) fn set_colshape_shown(&mut self, id: u32, player: u32, shown: bool) -> Option<Vec<Send>> {
        self.colshapes
            .set_shown(id, player, shown)
            .then(|| self.reconcile_streaming())
    }

    pub(crate) fn colshape_form(&self, id: u32) -> Option<ColshapeForm> {
        self.colshapes.form(id)
    }

    pub(crate) fn colshape_rev(&self, id: u32) -> Option<u32> {
        self.colshapes.rev(id)
    }

    pub(crate) fn colshape_exists(&self, id: u32) -> bool {
        self.colshapes.exists(id)
    }

    pub(crate) fn colshape_players(&self, id: u32) -> Option<Vec<u32>> {
        self.colshapes.players(id)
    }

    pub(crate) fn colshape_vehicles(&self, id: u32) -> Option<Vec<u32>> {
        self.colshapes.vehicles(id)
    }

    // The crossings a colshape update recorded go into the stream at once.
    pub(super) fn flush_colshape_crossings(&mut self) {
        for c in self.colshapes.drain_crossings() {
            self.events.push(
                self.now,
                GameEvent::Colshape(ColshapeEvent {
                    colshape: ColshapeId(c.colshape),
                    entity: match c.collider {
                        Collider::Player(id) => ColshapeEntity::Player(PlayerId(id)),
                        Collider::Vehicle(id) => ColshapeEntity::Vehicle(VehicleId(id)),
                    },
                    entered: c.entered,
                }),
            );
        }
    }

    /// Records the colshape crossings of one vehicle from its last server-known position.
    pub(crate) fn update_vehicle_crossings_of(&mut self, id: u32) {
        self.scan_vehicle_colshapes(id, ColshapePass::All);
    }

    // A wreck is outside all. Its crossings spend the budget of the connection that names its position: a syncer's over a
    // seated driver, as that one is paused; without either only the gamemode moves it.
    pub(super) fn scan_vehicle_colshapes(&mut self, id: u32, pass: ColshapePass) {
        let Some(v) = self.vehicles.get(id) else {
            return;
        };
        let controller = v.syncer.or(v.occupants[0]);
        let mut flood = controller.and_then(|player| {
            let c = self.clients.by_id_mut(player)?;
            Some(&mut c.flood.colshape)
        });
        let budget = flood.as_mut().map_or(usize::MAX, |f| f.left(self.now) as usize);
        let crossed = self
            .colshapes
            .update(pass, Collider::Vehicle(id), v.pos, v.scope, !v.wrecked, budget);
        if let Some(flood) = flood {
            flood.spend(crossed as f32);
        }
        self.flush_colshape_crossings();
    }

    /// `update_crossings_of` for a position frame: colshapes only as often as `colshape_scan` lets it.
    pub(crate) fn update_crossings_from_frame(&mut self, id: u32) {
        let Some(c) = self.clients.by_id_mut(id) else {
            return;
        };
        let scan = c.flood.colshape_scan.allow(self.now);
        self.update_crossings(id, scan);
    }

    /// Records the checkpoint, world marker, colshape and entrance crossings of one player from its last server-known
    /// position.
    pub(crate) fn update_crossings_of(&mut self, id: u32) {
        self.update_crossings(id, true);
    }

    pub(super) fn update_crossings(&mut self, id: u32, scan_colshapes: bool) {
        let Some(c) = self.clients.by_id_mut(id) else {
            return;
        };
        // Position frames have no rate limit and each crossing wakes Lua. Spent budget only delays the check: the state
        // stays as it was, and a later frame or the tick finds the crossing still true or not.
        let budget = c.flood.checkpoint.left(self.now) as usize;
        let live = c.player.is_spawned() && c.player.is_alive();
        let (pos, scope) = (c.player.reach_pos(), c.player.scope);
        let crossed = self.world_elements.update_crossings(id, pos, scope, live, budget);
        c.flood.checkpoint.spend(crossed as f32);
        for c in self.world_elements.drain_crossings() {
            self.events.push(
                self.now,
                GameEvent::Checkpoint(CheckpointEvent {
                    player: PlayerId(c.player),
                    checkpoint: CheckpointId(c.checkpoint),
                    entered: c.entered,
                }),
            );
        }
        for c in self.world_elements.drain_world_marker_crossings() {
            self.events.push(
                self.now,
                GameEvent::WorldMarker(WorldMarkerEvent {
                    player: PlayerId(c.player),
                    marker: WorldMarkerId(c.marker),
                    entered: c.entered,
                }),
            );
        }
        if scan_colshapes {
            self.scan_player_colshapes(id, ColshapePass::All);
        }
        self.update_entrance_of(id);
    }

    pub(super) fn scan_player_colshapes(&mut self, id: u32, pass: ColshapePass) {
        let Some(c) = self.clients.by_id_mut(id) else {
            return;
        };
        let budget = c.flood.colshape.left(self.now) as usize;
        let live = c.player.is_spawned() && c.player.is_alive();
        let collider = Collider::Player(id);
        let crossed = self
            .colshapes
            .update(pass, collider, c.player.reach_pos(), c.player.scope, live, budget);
        c.flood.colshape.spend(crossed as f32);
        self.flush_colshape_crossings();
    }

    /// Same for every player and vehicle: death, a wreck, a respawn, a scope change and a gamemode move have no frame of
    /// their own.
    pub(crate) fn update_all_crossings(&mut self) {
        let ids: Vec<u32> = self.clients.values().map(|c| c.player.id).collect();
        for id in ids {
            self.update_crossings_of(id);
        }
        for id in self.vehicle_ids() {
            self.update_vehicle_crossings_of(id);
        }
    }

    pub(crate) fn garage_doors(&self) -> u64 {
        self.garage_doors
    }

    /// Opens or shuts garage `id` (validated by the caller) for the gamemode and sends the doors to everyone; nothing goes
    /// out when the door is already so. The door of an open shop is the shop's (`sync_garage_doors`).
    pub(crate) fn set_garage_open(&mut self, id: u32, open: bool) -> Vec<Send> {
        if id >= GARAGE_COUNT {
            return Vec::new();
        }
        self.mode_garage_doors = if open {
            self.mode_garage_doors | (1 << id)
        } else {
            self.mode_garage_doors & !(1 << id)
        };
        self.sync_garage_doors()
    }
}
