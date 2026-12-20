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
use crate::protocol::{
    DEFAULT_DEATH_POSE, FRAME_KEYS, Frame, MAX_WEAPON_STATE, NO_AIM_TARGET, Outbound, REPLAYED_KEYS, is_death_pose,
};
use crate::roster::PICKUP_TOUCH_RADIUS;
use crate::roster::{Flood, FrameSubject, TouchOutcome, drunk_per_use, frame_plausible};
use crate::session::{Send, Session};
use crate::vitals::RAISE_MARGIN;

// The fields every receiver reads off a relayed frame, past what decode guarantees: the keys with a meaning, a weapon
// state the game has, a unit camera direction.
fn sanitize_relayed_fields(frame: &mut Frame) {
    frame.keys &= FRAME_KEYS;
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
        let (seat, carried) = self.roster.movement_context(from, seq, &frame, now);
        let seat_of = self.roster.vehicle_seat_at(from);
        // validate() finds the session and refreshes its liveness; the relay is stamped with the server's own
        // (alive, death_epoch). A frame alone neither kills nor revives the player: it only confirms a respawn the
        // server granted.
        let (
            sender_id,
            player_token,
            auth_alive,
            just_spawned,
            pause_changed,
            weapon_switch,
            key_release,
            key_change,
            reload,
            aim_claim,
            suspicion,
            relayed_count,
            drunk_raise,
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
            client.player.hold_busy_hands(&mut frame);
            client.player.hold_disabled_controls(&mut frame);
            // A body on a carrier the server took stands where the server's carrier puts it (ADR 0128).
            frame.carrier = carried.map(|c| c.carrier);
            if let Some(c) = carried {
                frame.pos = c.pos;
            }
            // A seated body goes where its vehicle does: the driver's bounds hold that.
            if seat.is_none() {
                let carried_to = frame.pos;
                client.player.hold_world_bounds(&mut frame);
                if frame.pos != carried_to {
                    frame.carrier = None;
                }
            }
            let pause_edge = client.player.hold_paused(&mut frame, now);
            client.player.settle_physics(frame.physics_rev, now);
            let warp_held = client.player.held_by_warp();
            let carrier_speed = carried.filter(|_| frame.carrier.is_some()).map_or(0.0, |c| c.speed);
            let taken = frame.carrier;
            let checked_from = frame.pos;
            let moved = client.check_movement(&mut frame, seat, carrier_speed, now);
            // A body the check held back is not where its carrier puts it, but rides on toward it; a warp takes it away.
            let warped = client.player.held_by_warp();
            if frame.pos != checked_from || warped {
                frame.carrier = None;
            }
            let boarded = taken.filter(|_| !warped);
            client.player.settle_carrier(boarded, frame.carrier, carrier_speed, now);
            let raised = client.player.observe_vitals(&frame, client.death_wait(), now);
            let suspicion = [moved, raised.map(|by| (SuspicionClass::GodMode, by, RAISE_MARGIN))];
            let lane = (client.reliable.sent(), |event| client.reliable.acked(event));
            let seated = seat_of
                .zip(seat)
                .map(|((_, index), (vehicle_pos, _))| (index, vehicle_pos));
            client
                .player
                .observe_input(&frame, seated, warp_held || warped, lane, now);
            let outcome = client.player.observe_sync(&frame, pause_edge, now);
            // Mirror the client movement auto-cancel onto the stored animation state —
            // every client clears an interruptable non-freeze anim on these same keys (subject from
            // live input, others from this replayed frame), so the server converges without wire.
            client.player.anim_movement_cancel(frame.keys);
            let aim_claim = frame.aim_target;
            let mut relayed = frame;
            relayed.keys &= REPLAYED_KEYS;
            relayed.aim_target = NO_AIM_TARGET;
            relayed.physics_rev = 0;
            relayed.vital_rev = 0;
            relayed.damage_seq = 0;
            relayed.vel = capped_velocity(relayed.vel);
            if !outcome.alive {
                relayed.pos = client.player.reach_pos();
                relayed.carrier = None;
            }
            client.player.relay_weapon_state(&mut relayed);
            relayed.paused = client.player.paused();
            relayed.on_fire = client.player.on_fire();
            client.player.relay_special_action(&mut relayed);
            let drunk_raise = outcome.item_used.and_then(drunk_per_use);
            (relayed.hp, relayed.armor) = client.player.vital();
            client.player.relayed_frames = client.player.relayed_frames.wrapping_add(1);
            (
                client.player.id,
                client.conn.token(),
                outcome.alive,
                outcome.just_spawned,
                outcome.pause_changed,
                outcome.weapon_switch,
                outcome.key_release,
                outcome.key_change,
                outcome.reload,
                aim_claim,
                suspicion,
                client.player.relayed_frames,
                drunk_raise,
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
        if let Some(step) = drunk_raise {
            sends.extend(self.roster.raise_drunk_level(sender_id, step));
        }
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
        // Death commits only on the DeathReport, so a frame may carry hp <= 0 while the server still holds the player alive.
        // Relaying alive with lethal hp would make remotes drop the puppet to 0 without a die task (the pose desync ADR 0017
        // fixes), so lethal hp is not relayed while server-alive.
        if frame.alive && frame.hp <= 0.0 {
            frame.hp = 1.0;
        }

        // Relay verbatim to the players it is shown to, stamping the sender's generation (player_token) and seq so
        // receivers can drop stale/out-of-order packets and never confuse a reused id with the old owner. A viewer far
        // away, or any while the loop is behind, gets only some of the frames that change nothing it replays as an edge.
        let edge = just_spawned
            || pause_changed.is_some()
            || weapon_switch.is_some()
            || key_release.is_some_and(|previous| previous & REPLAYED_KEYS != 0)
            || key_change.is_some_and(|(previous, current)| (previous ^ current) & REPLAYED_KEYS != 0)
            || reload.is_some();
        let others = self
            .roster
            .frame_viewers(FrameSubject::Player(sender_id), None, frame.pos, relayed_count, edge);
        if !others.is_empty() {
            sends.push(Send {
                to: others,
                packet: Outbound::RemotePlayerSync {
                    id: sender_id,
                    player_token,
                    seq,
                    frame,
                },
            });
        }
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
                } else if !self.roster.pickup_shown_live(delivery.player_id, pickup_id) {
                    // A hide that hit a full queue leaves a stale `streamed` entry after a scope change or a hide;
                    // re-derive both from live state so a foreign or hidden pickup is not collected.
                    warn!(%from, pickup_id, "PickupTouch rejected: pickup not shown to this player in its scope");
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
