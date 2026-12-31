//! Test-only seams of the wire plane: what the behavioral suite sets or reads on a connection, a hit or a lane without a
//! packet path. World state is read through the facade, `Session::api`.

use std::net::SocketAddr;
use std::time::{Duration, Instant};

use super::Session;
use crate::dialogs::OfferResponseError;
use crate::event::GameEvent;
use crate::protocol::NAME_LEN;
use crate::protocol::Ray;
use crate::roster::{DamageClaim, DamageOutcome, DeathContext, Unlifted};
use crate::send::Send;
use crate::spawn::SpawnPoint;

impl Session {
    /// Holds the players connecting from now on, and all frames, to the limits that take real time to stay within.
    pub(crate) fn enable_strict_checks(&mut self) {
        self.roster.enable_strict_checks();
    }

    /// Gives `addr` a slot without a handshake: `(id, skin, variant, token)` as a `ClientHello` would; None when full.
    pub(crate) fn register(&mut self, addr: SocketAddr, name: [u8; NAME_LEN]) -> Option<(u32, u32, u16, u32)> {
        self.roster.register(addr, name, crate::test_support::TEST_BINDING)
    }

    /// Whether `addr` holds a slot, as a player or waiting for the auth resource.
    pub(crate) fn is_registered(&self, addr: SocketAddr) -> bool {
        self.roster.is_registered(addr)
    }

    /// The generation of player `id`'s connection that a packet naming it carries.
    pub(crate) fn player_token(&self, id: u32) -> Option<u32> {
        self.roster.player_token(id)
    }

    /// When the server last heard from the connection at `addr`.
    pub(crate) fn last_seen_for_test(&self, addr: &SocketAddr) -> Option<Instant> {
        self.roster.last_seen_for_test(addr)
    }

    /// Gives the player at `addr` a measured round trip.
    pub(crate) fn set_rtt_for_test(&mut self, addr: &SocketAddr, rtt: Duration) {
        self.roster.set_rtt_for_test(addr, rtt);
    }

    /// The connections player `subject_id` is shown to; never the subject itself.
    pub(crate) fn streamed_to(&self, subject_id: u32) -> Vec<SocketAddr> {
        self.roster.streamed_to(subject_id)
    }

    /// The last S->C reliable event queued to the client at `addr`.
    pub(crate) fn sent_events(&self, addr: &SocketAddr) -> u32 {
        self.roster.sent_events(addr)
    }

    /// The text of every `ServerMessage` the client at `addr` has not acked yet, oldest first.
    pub(crate) fn unacked_messages(&self, addr: &SocketAddr) -> Vec<String> {
        self.roster.unacked_messages(addr)
    }

    /// How many bundles the player's droppable queue still takes.
    pub(crate) fn reliable_room(&self, player_id: u32) -> usize {
        self.roster.reliable_room(player_id)
    }

    /// Fills the player's droppable queue until exactly `room` events still fit.
    pub(crate) fn fill_reliable_tx(&mut self, player_id: u32, room: usize) {
        self.roster.fill_reliable_tx(player_id, room);
    }

    /// Fills the player's droppable queue, so the next event it is sent finds no room.
    pub(crate) fn saturate_reliable_tx(&mut self, player_id: u32) {
        self.roster.saturate_reliable_tx(player_id);
    }

    /// Leaves `pickup_id` in the player's streamed set, as a hide that found no room in the queue does.
    pub(crate) fn keep_pickup_streamed(&mut self, player_id: u32, pickup_id: u32) {
        self.roster.keep_pickup_streamed(player_id, pickup_id);
    }

    /// Leaves `vehicle_id` in the player's streamed set, as a hide that found no room in the queue does.
    pub(crate) fn keep_vehicle_streamed(&mut self, player_id: u32, vehicle_id: u32) {
        self.roster.keep_vehicle_streamed(player_id, vehicle_id);
    }

    /// The level of the player's open menu: its id on the wire and the names of its items.
    pub(crate) fn menu_level_for_test(&self, player_id: u32) -> Option<(u32, Vec<String>)> {
        self.roster.menu_level_for_test(player_id)
    }

    pub(crate) fn scope_for_test(&self, player_id: u32) -> crate::world_scope::WorldScope {
        self.roster.scope_for_test(player_id)
    }

    pub(crate) fn vehicle_scope_for_test(&self, vehicle_id: u32) -> crate::world_scope::WorldScope {
        self.roster.vehicle(vehicle_id).expect("vehicle").scope
    }

    /// Runs the streaming pass the step runs, alone.
    pub(crate) fn reconcile_streaming(&mut self) -> Vec<Send> {
        self.roster.reconcile_streaming()
    }

    /// Puts `event` on the stream for the resources, as the packet that raises it would.
    pub(crate) fn push_event(&mut self, event: GameEvent) {
        self.roster.push_event(event);
    }

    /// Spawns the player at `addr` at `pos`, past its landing: the state a first frame there leaves behind.
    pub(crate) fn place_for_test(&mut self, addr: &SocketAddr, pos: [f32; 3]) {
        self.roster.place_for_test(addr, pos);
    }

    /// Gives the player at `addr` a walked path, each point this long ago, oldest first.
    pub(crate) fn set_path_for_test(&mut self, addr: &SocketAddr, path: &[(Duration, [f32; 3])]) {
        self.roster.set_path_for_test(addr, path);
    }

    /// Grants the player at `addr` a respawn at `spawn`, as its death's respawn does.
    pub(crate) fn grant_respawn_for_test(&mut self, addr: &SocketAddr, spawn: SpawnPoint) {
        self.roster.grant_respawn_for_test(addr, spawn);
    }

    /// The weapon revision the player at `addr` was last told.
    pub(crate) fn player_weapon_rev_for_test(&self, addr: &SocketAddr) -> u16 {
        self.roster.player_weapon_rev_for_test(addr)
    }

    /// How many other players' outfits the server keeps as sent to the client at `addr`.
    pub(crate) fn held_outfits_for_test(&self, addr: &SocketAddr) -> usize {
        self.roster.held_outfits_for_test(addr)
    }

    /// How many physics sets to the player at `addr` wait for its client's ack.
    pub(crate) fn pending_physics_for_test(&self, addr: &SocketAddr) -> usize {
        self.roster.pending_physics_for_test(addr)
    }

    /// Spends the fire pace of the player at `addr` for `weapon`; false if it had none left.
    pub(crate) fn spend_fire_pace_for_test(&mut self, addr: &SocketAddr, weapon: u32, pace: Duration) -> bool {
        self.roster.spend_fire_pace_for_test(addr, weapon, pace)
    }

    /// Arms `thrown` satchels of the player at `addr`; returns how many it holds.
    pub(crate) fn satchel_origins_for_test(&mut self, addr: &SocketAddr, thrown: usize) -> usize {
        self.roster.satchel_origins_for_test(addr, thrown)
    }

    /// The frames of vehicle `id` took it along `path` (how long ago, position, rotation), ending where it is.
    pub(crate) fn set_vehicle_path_for_test(&mut self, id: u32, path: &[(Duration, [f32; 3], [f32; 4])]) {
        self.roster.set_vehicle_path_for_test(id, path);
    }

    /// The vehicle's frames have taken it along at `speed` m/s up to now.
    pub(crate) fn drive_vehicle_for_test(&mut self, id: u32, speed: f32) {
        self.roster.drive_vehicle_for_test(id, speed);
    }

    /// Spends no time waiting on the vehicle's budget: its burst alone decides the next frame.
    pub(crate) fn enable_vehicle_burst_for_test(&mut self, id: u32) {
        self.roster.enable_vehicle_burst_for_test(id);
    }

    /// Where the movement check of vehicle `id` holds it.
    pub(crate) fn vehicle_mover_pos_for_test(&self, id: u32) -> [f32; 3] {
        self.roster.vehicle_mover_pos_for_test(id)
    }

    /// Sets vehicle `id` on fire now, as its controller's frame below the burn health would.
    pub(crate) fn burn_vehicle_for_test(&mut self, id: u32) {
        self.roster.burn_vehicle_for_test(id);
    }

    /// Puts vehicle `id`'s part at `part`, so a test need not move it there at the game's pace.
    pub(crate) fn put_vehicle_part(&mut self, id: u32, part: u16) {
        self.roster.put_vehicle_part(id, part);
    }

    /// Hangs `vehicle_id` on the winch of `heli_id`, as an allowed pickup does.
    pub(crate) fn lift(&mut self, vehicle_id: u32, heli_id: u32) -> Vec<Send> {
        self.roster.lift(vehicle_id, heli_id)
    }

    /// Lets `vehicle_id` go from the winch carrying it.
    pub(crate) fn unlift(&mut self, vehicle_id: u32) -> Option<Unlifted> {
        self.roster.unlift(vehicle_id)
    }

    /// Moves the damage revision of the gamemode's sets to `rev`.
    pub(crate) fn set_damage_rev(&mut self, rev: u32) {
        self.roster.set_damage_rev(rev);
    }

    /// Moves the weapon properties revision to `rev`.
    pub(crate) fn force_weapon_properties_rev(&mut self, rev: u16) {
        self.roster.force_weapon_properties_rev(rev);
    }

    /// How the weapon properties at revision `rev` scale the shot bounds of the player at `addr`: `(range, interval)`.
    pub(crate) fn shot_scales(&self, addr: SocketAddr, weapon: u32, rev: u16, now: Instant) -> Option<(f32, f32)> {
        self.roster.shot_scales(addr, weapon, rev, now)
    }

    /// The client's last accepted DamageReport seq (0 = none): whether a report was taken.
    pub(crate) fn last_damage_seq(&self, addr: &SocketAddr) -> u32 {
        self.roster.last_damage_seq(addr)
    }

    /// Whom the death of the player at `victim` in this pose would be credited to.
    pub(crate) fn death_context(&self, victim: SocketAddr, pose_weapon: u32, pose_anim_group: u16) -> DeathContext {
        self.roster.death_context(victim, pose_weapon, pose_anim_group)
    }

    /// Takes a damage report from the victim at `victim` past its packet checks.
    pub(crate) fn report_damage(&mut self, victim: SocketAddr, claim: DamageClaim) -> DamageOutcome {
        self.roster.report_damage(victim, claim)
    }

    /// A victim's dedup of credited shots alone: whether report `seq` naming `shot` would credit.
    pub(crate) fn credit_shot(&mut self, victim: &SocketAddr, seq: u32, shot: (u32, u32, u32)) -> bool {
        self.roster.credit_shot(victim, seq, shot)
    }

    /// The shot of `shooter` hit player `victim`, as an accepted `WeaponShot` notes it.
    pub(crate) fn note_hit(&mut self, victim: u32, shooter: u32, weapon: u32, ray: Ray) {
        self.roster.note_hit(victim, shooter, weapon, ray);
    }

    /// The shot of `shooter` hit vehicle `id`, as an accepted `WeaponShot` notes it.
    pub(crate) fn note_vehicle_hit(&mut self, id: u32, shooter: u32, weapon: u32, ray: Ray) {
        self.roster.note_vehicle_hit(id, shooter, weapon, ray);
    }

    /// A blast or a vehicle hit the player at `addr`, as its client reports.
    pub(crate) fn note_blow(&mut self, addr: SocketAddr, now: Instant) {
        self.roster.note_blow(addr, now);
    }

    /// How many hits on the player at `addr` wait for judgment.
    pub(crate) fn pending_hits_for_test(&self, addr: &SocketAddr) -> usize {
        self.roster.pending_hits_for_test(addr)
    }

    /// Judges the hits on player `id` whose moment has passed by `now`.
    pub(crate) fn settle_hits(&mut self, id: u32, now: Instant) {
        self.roster.settle_hits(id, now);
    }

    /// Judges what frames do not bring in by `now`: the hits on silent bodies and the vehicles' ledgers.
    pub(crate) fn settle_quiet_hits(&mut self, now: Instant) {
        self.roster.settle_quiet_hits(now);
    }

    /// Accepts a `PickupTouch` from `addr` on its reliable lane; returns where the server holds the player for the
    /// proximity gate.
    pub(crate) fn accept_touch(&mut self, addr: SocketAddr, event_id: u32) -> Option<[f32; 3]> {
        self.roster.accept_touch(addr, event_id).map(|t| t.player_pos)
    }

    /// Takes the connection's answer to its open offer as of `now`.
    pub(crate) fn accept_offer_response(
        &mut self,
        addr: SocketAddr,
        offer_id: u32,
        accept: u8,
        now: Instant,
    ) -> Result<(), OfferResponseError> {
        self.roster.accept_offer_response(addr, offer_id, accept, now)
    }
}
