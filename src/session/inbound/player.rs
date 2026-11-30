//! Admission of the on-foot player packets: the movement sync, pickup touches and death reports.

use std::net::SocketAddr;

use tracing::{debug, info, warn};

use super::{Dropped, Handled};
use crate::anticheat::SuspicionClass;
use crate::event::GameEvent;
use crate::event::{
    PickupInteracted, PlayerKeyChange, PlayerPause, PlayerRemoteExit, PlayerWeaponReload, PlayerWeaponSwitch,
    RemoteExitReason,
};
use crate::ids::{PickupId, PlayerId, VehicleId};
use crate::pickups::PickupBehavior;
use crate::protocol::VEHICLE_MAX_MOVE_SPEED;
use crate::protocol::{DEFAULT_DEATH_POSE, Frame, MAX_WEAPON_STATE, NO_AIM_TARGET, Outbound, is_death_pose};
use crate::roster::PICKUP_TOUCH_RADIUS;
use crate::roster::{Flood, TouchOutcome, frame_plausible};
use crate::session::{Send, Session};
use crate::vitals::RAISE_MARGIN;

// The fields every receiver reads off a relayed frame, past what decode guarantees: a weapon state the game has, a unit
// camera direction.
fn sanitize_relayed_fields(frame: &mut Frame) {
    if frame.state > MAX_WEAPON_STATE {
        frame.state = 0;
    }
    let len = frame.cam.iter().map(|c| c * c).sum::<f32>().sqrt();
    if !len.is_finite() {
        frame.cam = [0.0; 3];
    } else if len > 0.0 {
        frame.cam = frame.cam.map(|c| c / len);
    }
}

// A velocity every receiver can write into its game, in units per step.
fn capped_velocity(vel: [f32; 3]) -> [f32; 3] {
    let len = vel.iter().map(|v| v * v).sum::<f32>().sqrt();
    if !len.is_finite() {
        [0.0; 3]
    } else if len > VEHICLE_MAX_MOVE_SPEED {
        vel.map(|v| v * VEHICLE_MAX_MOVE_SPEED / len)
    } else {
        vel
    }
}

impl Session {
    pub(super) fn player_sync(&mut self, from: SocketAddr, seq: u32, mut frame: Frame) -> Handled {
        // Ahead of the movement check, the world scans and the relay that every frame past it costs.
        if !self.roster.allow(from, Flood::PlayerFrame) {
            return Err(Dropped::rejected("over the frame rate"));
        }
        let now = self.roster.now();
        let seat_pos = self.roster.frozen_seat_pos(from);
        let (seat, carrier) = self.roster.movement_context(from, seq, &frame, now);
        // validate() finds the session and refreshes its liveness; the relay is stamped with the server's own
        // (alive, death_epoch). A frame alone neither kills nor revives the player: it only confirms a respawn the
        // server granted.
        let (
            sender_id,
            skin,
            variant,
            walk_style,
            fight_style,
            headless,
            gravity,
            damage_group,
            player_token,
            auth_alive,
            auth_epoch,
            just_spawned,
            pause_changed,
            weapon_switch,
            key_release,
            key_change,
            reload,
            aim_claim,
            suspicion,
            mut frame,
        ) = {
            let Some(client) = self.roster.validate(from) else {
                return Err(Dropped::NoSession);
            };
            // ADR 0022: drop PlayerSync until the player is Spawned (granted its connect
            // SpawnPlayer). PreSpawn liveness rides the control/handshake path, not gameplay sync.
            if !client.player.is_spawned() || !client.player.accept_sync_seq(seq) {
                return Ok(vec![]);
            }
            if !frame_plausible(&frame) {
                return Err(Dropped::ignored(
                    "outside the world, the parachute stages or the special actions",
                ));
            }
            sanitize_relayed_fields(&mut frame);
            client.player.hold_frozen(&mut frame, seat_pos);
            // A seated body goes where its vehicle does: the driver's bounds hold that.
            if seat.is_none() {
                client.player.hold_world_bounds(&mut frame);
            }
            let pause_edge = client.player.hold_paused(&mut frame, now);
            client.player.settle_physics(frame.physics_rev, now);
            let moved = client.check_movement(&mut frame, seat, carrier, now);
            let raised = client.player.observe_vitals(&frame, client.death_wait(), now);
            let suspicion = [moved, raised.map(|by| (SuspicionClass::GodMode, by, RAISE_MARGIN))];
            let outcome = client.player.observe_sync(&frame, pause_edge, now);
            // Mirror the client movement auto-cancel onto the stored animation state —
            // every client clears an interruptable non-freeze anim on these same keys (subject from
            // live input, others from this replayed frame), so the server converges without wire.
            client.player.anim_movement_cancel(frame.keys);
            let aim_claim = frame.aim_target;
            let mut relayed = frame;
            relayed.aim_target = NO_AIM_TARGET;
            relayed.physics_rev = 0;
            relayed.vital_rev = 0;
            relayed.damage_seq = 0;
            relayed.vel = capped_velocity(relayed.vel);
            if !outcome.alive {
                relayed.pos = client.player.reach_pos();
            }
            client.player.relay_weapon_state(&mut relayed);
            relayed.paused = client.player.paused();
            relayed.on_fire = client.player.on_fire();
            client.player.relay_special_action(&mut relayed);
            (relayed.hp, relayed.armor) = client.player.vital();
            (
                client.player.id,
                client.player.skin,
                client.player.variant,
                client.player.walk_style,
                client.player.fight_style,
                client.player.headless,
                client.player.gravity_live,
                client.player.damage_group,
                client.conn.token(),
                outcome.alive,
                outcome.epoch,
                outcome.just_spawned,
                outcome.pause_changed,
                outcome.weapon_switch,
                outcome.key_release,
                outcome.key_change,
                outcome.reload,
                aim_claim,
                suspicion,
                relayed,
            )
        };
        for (class, value, limit) in suspicion.into_iter().flatten() {
            self.roster.suspect(sender_id, class, value, limit, now);
        }
        // First alive frame of a new life: surface the spawn for the gamemode's loadout onto the already-alive, weaponless
        // player.
        if just_spawned {
            self.roster.push_event(GameEvent::Spawn(PlayerId(sender_id)));
        }
        if let Some((previous, current)) = weapon_switch {
            self.roster.push_event(GameEvent::WeaponSwitch(PlayerWeaponSwitch {
                player: PlayerId(sender_id),
                previous,
                current,
            }));
        }
        if let Some(previous) = key_release {
            self.roster.push_event(GameEvent::KeyChange(PlayerKeyChange {
                player: PlayerId(sender_id),
                previous,
                current: 0,
            }));
        }
        if let Some((previous, current)) = key_change {
            self.roster.push_event(GameEvent::KeyChange(PlayerKeyChange {
                player: PlayerId(sender_id),
                previous,
                current,
            }));
        }
        if let Some(weapon) = reload {
            self.roster.push_event(GameEvent::WeaponReload(PlayerWeaponReload {
                player: PlayerId(sender_id),
                weapon,
            }));
        }
        self.roster.settle_hits(sender_id, now);
        // Its body may take itself out of its RC's range by its own frames.
        let lost_rc = self
            .roster
            .remote_vehicle_of(sender_id)
            .and_then(|rc| self.roster.release_remote_out_of_range(rc).map(|lost| (rc, lost)));
        self.roster.update_aim_target(sender_id, aim_claim);
        self.roster.update_crossings_from_frame(sender_id);
        // A paused driver hands its vehicle to a syncer, a paused player stops syncing; resuming takes it back.
        let mut sends: Vec<Send> = Vec::new();
        if let Some((rc, (driver, out))) = lost_rc {
            info!("[RC] player {driver} lost RC {rc}: out of range");
            self.roster.push_event(GameEvent::RemoteExit(PlayerRemoteExit {
                player: PlayerId(driver),
                vehicle: VehicleId(rc),
                reason: RemoteExitReason::Range,
            }));
            sends.extend(out);
        }
        if let Some(paused) = pause_changed {
            info!(
                "[SYNC] player {sender_id} {}",
                if paused { "paused" } else { "resumed" }
            );
            self.roster.push_event(GameEvent::Pause(PlayerPause {
                player: PlayerId(sender_id),
                paused,
            }));
            sends.extend(self.roster.reconcile_streaming());
        }
        debug!(
            "[SYNC] PlayerSync from {from} id={sender_id} seq={seq} pos=({:.2},{:.2},{:.2}) yaw={:.1} keys={:#05x}",
            frame.pos[0], frame.pos[1], frame.pos[2], frame.yaw, frame.keys
        );

        frame.alive = auth_alive;
        frame.death_epoch = auth_epoch;
        // Death commits only on the DeathReport, so a frame may carry hp <= 0 while the server still holds the player alive.
        // Relaying alive with lethal hp would make remotes drop the puppet to 0 without a die task (the pose desync ADR 0017
        // fixes), so lethal hp is not relayed while server-alive.
        if frame.alive && frame.hp <= 0.0 {
            frame.hp = 1.0;
        }

        // Relay verbatim to the players it is shown to, stamping the sender's generation (player_token) and seq so
        // receivers can drop stale/out-of-order packets and never confuse a reused id with the old owner.
        let others = self.roster.streamed_to(sender_id);
        sends.extend(
            self.roster
                .split_by_relation(sender_id, others)
                .into_iter()
                .map(|(to, relation)| Send {
                    to,
                    packet: Outbound::RemotePlayerSync {
                        id: sender_id,
                        player_token,
                        seq,
                        frame,
                        skin,
                        variant,
                        walk_style,
                        fight_style,
                        headless,
                        damage_group,
                        relation,
                        gravity,
                    },
                }),
        );
        Ok(sends)
    }

    pub(super) fn death_report(
        &mut self,
        from: SocketAddr,
        event_id: u32,
        weapon: u8,
        anim_group: u16,
        anim: u16,
    ) -> Handled {
        // A victim's death + pose on the C->S reliable lane (ADR 0017), same stream as ClientChat/Command.
        // accept_death finds the session (refreshing liveness) and runs Go-Back-N.
        let Some(delivery) = self.roster.accept_death(from, event_id) else {
            return Err(Dropped::NoSession);
        };
        // ALWAYS ack the sender's stream (re-acks a duplicate so a lost ack self-heals).
        let mut sends = vec![Send::one(from, Outbound::ServerAck { ack: delivery.ack })];
        // Only the next in-order event broadcasts the death pose to the players it is shown to as PlayerWasted (the
        // actuation edge for their puppets). A duplicate/gap is dropped (just acked above). Life-STATE
        // (alive) still rides the relayed Frame.
        if delivery.deliver {
            // Every receiver plays the pose: one the game never produces is replaced.
            let pose = if is_death_pose(weapon, anim_group, anim) {
                (weapon, anim_group, anim)
            } else {
                warn!(%from, weapon, anim_group, anim, "DeathReport with an unknown pose - default pose relayed");
                DEFAULT_DEATH_POSE
            };
            sends.extend(self.announce_death(from, delivery.player_id, delivery.player_token, pose));
        }
        Ok(sends)
    }

    pub(super) fn water_applied(&mut self, from: SocketAddr, event_id: u32, level_event: u32) -> Handled {
        let Some(delivery) = self.roster.accept_command(from, event_id) else {
            return Err(Dropped::NoSession);
        };
        let sends = vec![Send::one(from, Outbound::ServerAck { ack: delivery.ack })];
        if delivery.deliver && !self.roster.accept_water_applied(from, level_event) {
            debug!(%from, level_event, "WaterApplied names no sea level sent to it");
        }
        Ok(sends)
    }

    pub(super) fn pickup_touch(&mut self, from: SocketAddr, event_id: u32, pickup_id: u32) -> Handled {
        // Client-detected pickup touch on the C->S reliable lane, same stream as ClientChat.
        // accept_touch finds the session (refreshing liveness), runs the Go-Back-N rx
        // stream and hands back the player's last server-known position.
        let Some(delivery) = self.roster.accept_touch(from, event_id) else {
            return Err(Dropped::NoSession);
        };
        // ALWAYS ack the sender's stream — re-acks a duplicate so a lost ack self-heals.
        let sends = vec![Send::one(from, Outbound::ServerAck { ack: delivery.ack })];
        // Process only the next in-order event (a duplicate/gap is dropped, just acked above).
        if delivery.deliver && delivery.live {
            // Validate: the pickup must still exist AND be active, and the player's last SERVER-known
            // position (never the client's) must be close enough. A retransmit after the pickup is gone /
            // already collected finds no active id -> no-op (idempotent).
            if let Some(pos) = self.roster.active_pickup_pos(pickup_id) {
                let d2: f32 = (0..3).map(|i| (delivery.player_pos[i] - pos[i]).powi(2)).sum();
                if d2 > PICKUP_TOUCH_RADIUS * PICKUP_TOUCH_RADIUS {
                    warn!(%from, pickup_id, "PickupTouch rejected: player too far from pickup");
                } else if !self.roster.is_pickup_streamed(delivery.player_id, pickup_id) {
                    // A touch is accepted only from the player the pickup is currently streamed to.
                    // A pickup the player was never shown (or has since been streamed out) is rejected even
                    // though it is active and the player is nominally in range — a stale/hidden touch.
                    warn!(%from, pickup_id, "PickupTouch rejected: pickup not streamed to this player");
                } else if !self.roster.pickup_scope_matches(delivery.player_id, pickup_id) {
                    // A hide that hit a full queue leaves a stale `streamed` entry after a scope change; re-derive the scope from live
                    // state so a foreign touch is rejected.
                    warn!(%from, pickup_id, "PickupTouch rejected: pickup not in player's current scope");
                } else {
                    // The core classifies the touch and surfaces it; consuming a collectible is the gamemode's decision via
                    // `collect_pickup` (ADR 0019).
                    let (behavior, model) = match self.roster.apply_pickup_touch(pickup_id, delivery.player_id) {
                        Some(TouchOutcome::Collectible { model }) => (PickupBehavior::Collectible, model),
                        Some(TouchOutcome::Static { model }) => (PickupBehavior::Static, model),
                        None => return Ok(sends), // raced with remove/respawn, or static re-touch already latched
                    };
                    self.roster.push_event(GameEvent::PickupTouch(PickupInteracted {
                        player: PlayerId(delivery.player_id),
                        pickup: PickupId(pickup_id),
                        behavior,
                        model,
                    }));
                    info!("[PICKUP] id={pickup_id} touched by {from} (model={model}, {behavior:?})");
                }
            }
        }
        Ok(sends)
    }
}
