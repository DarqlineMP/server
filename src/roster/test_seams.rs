//! Test-only seams: state the behavioral suite sets or reads without a packet path.

use super::*;

impl Roster {
    /// Gives the player at `addr` a walked path, each point this long ago, oldest first.
    #[cfg(test)]
    pub(crate) fn set_path_for_test(&mut self, addr: &SocketAddr, path: &[(Duration, [f32; 3])]) {
        let c = self.clients.get_mut(addr).expect("connected");
        let now = self.now;
        c.player.history = PositionHistory::default();
        for &(ago, pos) in path {
            c.player.history.push(pos, now.checked_sub(ago).expect("uptime"));
            c.player.last_pos = pos;
        }
    }

    /// The frames of vehicle `id` took it along `path` (how long ago, position, rotation), ending where it is.
    #[cfg(test)]
    pub(crate) fn set_vehicle_path_for_test(&mut self, id: u32, path: &[(Duration, [f32; 3], [f32; 4])]) {
        let now = self.now;
        let history = self.vehicle_poses.entry(id).or_default();
        *history = PoseHistory::default();
        for &(ago, pos, rot) in path {
            history.push(Pose { pos, rot }, now.checked_sub(ago).expect("uptime"));
        }
        if let (Some(v), Some(&(_, pos, rot))) = (self.vehicles.get_mut(id), path.last()) {
            (v.pos, v.rot) = (pos, rot);
        }
    }

    /// Gives the player at `addr` a measured round trip.
    #[cfg(test)]
    pub(crate) fn set_rtt_for_test(&mut self, addr: &SocketAddr, rtt: Duration) {
        self.clients
            .get_mut(addr)
            .expect("connected")
            .reliable
            .set_rtt_for_test(rtt);
    }

    /// Holds the players connecting from now on, and all frames, to the limits that take real time to stay within.
    #[cfg(test)]
    pub(crate) fn enable_strict_checks(&mut self) {
        self.strict_checks = true;
    }

    /// Spawns the player at `addr` at `pos`, past its landing: the state a first frame there leaves behind.
    #[cfg(test)]
    pub(crate) fn place_for_test(&mut self, addr: &SocketAddr, pos: [f32; 3]) {
        let c = self.clients.get_mut(addr).expect("connected");
        c.player.last_pos = pos;
        c.player.freeze_anchor = pos;
        c.player.mover.place(pos, self.now);
        c.player.spawn_pending = false;
        c.player.vitals.start_life();
    }

    #[cfg(test)]
    pub(crate) fn spend_fire_pace_for_test(&mut self, addr: &SocketAddr, weapon: u32, pace: Duration) -> bool {
        let now = self.now;
        let player = &mut self.clients.get_mut(addr).expect("connected").player;
        let game = player.clock.most(now);
        player.combat.spend_fire_pace(weapon, pace, game)
    }

    #[cfg(test)]
    pub(crate) fn vehicle_mover_pos_for_test(&self, id: u32) -> [f32; 3] {
        self.vehicles.get(id).expect("vehicle").mover.pos()
    }

    #[cfg(test)]
    pub(crate) fn satchel_origins_for_test(&mut self, addr: &SocketAddr, thrown: usize) -> usize {
        let player = &mut self.clients.get_mut(addr).expect("connected").player;
        for i in 0..thrown {
            player.combat.arm_satchel([i as f32, 0.0, 0.0]);
        }
        player.combat.satchel_count()
    }

    #[cfg(test)]
    pub(crate) fn pending_hits_for_test(&self, addr: &SocketAddr) -> usize {
        self.clients.get(addr).expect("connected").player.pending_hits.len()
    }

    #[cfg(test)]
    pub(crate) fn grant_respawn_for_test(&mut self, addr: &SocketAddr, spawn: SpawnPoint) {
        self.clients
            .get_mut(addr)
            .expect("connected")
            .player
            .grant_respawn(spawn, self.now);
    }

    /// The vehicle's frames have taken it along at `speed` m/s up to now.
    #[cfg(test)]
    pub(crate) fn drive_vehicle_for_test(&mut self, id: u32, speed: f32) {
        let now = self.now;
        let v = self.vehicles.get_mut(id).expect("vehicle");
        let span = Duration::from_millis(400);
        let from = [v.pos[0] - speed * span.as_secs_f32(), v.pos[1], v.pos[2]];
        v.path.clear();
        v.path
            .push(from, now.checked_sub(span).expect("backdate within the clock range"));
        v.path.push(v.pos, now);
        v.moved_at = Some(now);
    }

    /// The level of the player's open menu: its id on the wire and the names of its items.
    #[cfg(test)]
    pub(crate) fn menu_level_for_test(&self, id: u32) -> Option<(u32, Vec<String>)> {
        let menu = self.clients.by_id(id)?.menu.as_ref()?;
        let names = menu.level().entries.iter().map(|e| e.name.clone()).collect();
        Some((menu.level_id, names))
    }

    #[cfg(test)]
    pub(crate) fn scope_for_test(&self, id: u32) -> WorldScope {
        self.clients.by_id(id).expect("connected").player.scope
    }

    #[cfg(test)]
    pub(crate) fn held_outfits_for_test(&self, addr: &SocketAddr) -> usize {
        self.clients[addr].player.held_clothes.len()
    }

    #[cfg(test)]
    pub(crate) fn player_weapon_rev_for_test(&self, addr: &SocketAddr) -> u16 {
        self.clients[addr].player.weapon_rev
    }

    #[cfg(test)]
    pub(crate) fn pending_physics_for_test(&self, addr: &SocketAddr) -> usize {
        self.clients[addr].player.physics_pending.len()
    }

    /// Spends no time waiting on the vehicle's budget: its burst alone decides the next frame.
    #[cfg(test)]
    pub(crate) fn enable_vehicle_burst_for_test(&mut self, id: u32) {
        let v = self.vehicles.get_mut(id).expect("vehicle");
        v.mover.place(v.pos, self.now);
    }

    #[cfg(test)]
    pub(crate) fn last_seen_for_test(&self, addr: &SocketAddr) -> Option<Instant> {
        self.clients.get(addr).map(|c| c.conn.last_seen)
    }

    /// The client's last accepted DamageReport seq (0 = none / unknown) — the observable accept/reject signal.
    #[cfg(test)]
    pub(crate) fn last_damage_seq(&self, addr: &SocketAddr) -> u32 {
        self.clients.get(addr).map(|c| c.player.last_damage_seq).unwrap_or(0)
    }

    /// A victim's dedup of credited shots alone, without correlation: whether report `seq` naming `shot` would credit.
    #[cfg(test)]
    pub(crate) fn credit_shot(&mut self, victim: &SocketAddr, seq: u32, shot: (u32, u32, u32)) -> bool {
        self.clients
            .get_mut(victim)
            .is_some_and(|c| c.player.accept_damage(seq, shot.0, shot.1, shot.2, self.now))
    }

    /// Sets vehicle `id` on fire now, as its controller's frame below the burn health would; it may blow up once it has
    /// burned `VEHICLE_MIN_BURN`.
    #[cfg(test)]
    pub(crate) fn burn_vehicle_for_test(&mut self, id: u32) {
        let now = self.now;
        if let Some(v) = self.vehicles.get_mut(id) {
            v.put_health(v.health.min(VEHICLE_BURN_HEALTH - 1.0), now);
        }
    }

    /// Puts vehicle `id`'s part at `part`, so a test need not move it there at the game's pace.
    #[cfg(test)]
    pub(crate) fn put_vehicle_part(&mut self, id: u32, part: u16) {
        if let Some(v) = self.vehicles.get_mut(id) {
            v.part = part;
            v.part_target = part;
        }
    }

    /// The last S->C reliable event queued to a client: what a throw sent after receiving everything echoes.
    #[cfg(test)]
    pub(crate) fn sent_events(&self, addr: &SocketAddr) -> u32 {
        self.clients[addr].reliable.sent()
    }

    /// The text of every `ServerMessage` the client at `addr` has not acked yet, oldest first.
    #[cfg(test)]
    pub(crate) fn unacked_messages(&self, addr: &SocketAddr) -> Vec<String> {
        self.clients[addr]
            .reliable
            .unacked()
            .filter_map(|packet| match packet {
                Outbound::ServerMessage { text, .. } => {
                    let end = text.iter().position(|&b| b == 0).unwrap_or(text.len());
                    Some(String::from_utf8_lossy(&text[..end]).into_owned())
                }
                _ => None,
            })
            .collect()
    }

    /// Fills a player's reliable tx queue to `MAX_PENDING_RELIABLE` so a test can exercise the queue-full path
    /// (a stream-out that cannot be enqueued leaves a stale `streamed` entry). The filler payloads are
    /// never sent — they only occupy the queue so the next `enqueue` refuses.
    #[cfg(test)]
    pub(crate) fn is_player_streamed(&self, viewer: u32, subject: u32) -> bool {
        self.clients
            .by_id(viewer)
            .is_some_and(|c| c.player.streamed_players.contains(subject))
    }

    #[cfg(test)]
    pub(crate) fn saturate_reliable_tx(&mut self, player_id: u32) {
        self.fill_reliable_tx(player_id, 0);
    }

    /// Test-only: leaves `pickup_id` in the player's streamed set, as a hide that found no room in the queue does.
    #[cfg(test)]
    pub(crate) fn keep_pickup_streamed(&mut self, player_id: u32, pickup_id: u32) {
        let rev = self.pickups.iter().find(|p| p.id == pickup_id).map_or(0, |p| p.rev);
        if let Some(c) = self.clients.by_id_mut(player_id) {
            c.player.streamed.entry(pickup_id).or_insert(Some(rev));
        }
    }

    /// Test-only: leaves `vehicle_id` in the player's streamed set, as a hide that found no room in the queue does.
    #[cfg(test)]
    pub(crate) fn keep_vehicle_streamed(&mut self, player_id: u32, vehicle_id: u32) {
        if let Some(c) = self.clients.by_id_mut(player_id) {
            self.viewers.show_vehicle(&mut c.player, vehicle_id);
        }
    }

    /// Test-only: how many bundles the player's droppable queue still takes.
    #[cfg(test)]
    pub(crate) fn reliable_room(&self, player_id: u32) -> usize {
        self.clients.by_id(player_id).map_or(0, |c| c.reliable.droppable_room())
    }

    /// Test-only: fills the player's droppable queue until exactly `room` events still fit.
    #[cfg(test)]
    pub(crate) fn fill_reliable_tx(&mut self, player_id: u32, room: usize) {
        if let Some(c) = self.clients.by_id_mut(player_id) {
            let now = self.now;
            // One filler per bundle, sealed: what comes next takes a bundle of its own.
            while c.reliable.droppable_room() > room {
                c.reliable
                    .enqueue(now, |event_id| Outbound::ServerAck { ack: event_id });
                c.reliable.seal();
            }
        }
    }

    /// Whether `player_id` is currently enter-latched inside static pickup `pickup_id` — the
    /// observable for the enter-only / leave-clear behavior.
    #[cfg(test)]
    pub(crate) fn static_latched(&self, pickup_id: u32, player_id: u32) -> bool {
        self.static_inside
            .get(&pickup_id)
            .is_some_and(|s| s.contains(&player_id))
    }
}
