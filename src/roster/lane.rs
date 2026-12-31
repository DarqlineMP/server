//! The reliable event lane: what each connection's inbound stream accepts and the events broadcast on it.

use super::*;

/// Result of accepting a `ClientChat` on the reliable lane: the sender's identity/name for the
/// broadcast, whether this event is the next in order (so it should be broadcast), and the cumulative
/// `ack` to reply to the sender (always — re-acks a duplicate so a lost ack self-heals).
pub(crate) struct ChatDelivery {
    pub(crate) sender_id: u32,
    pub(crate) name: [u8; NAME_LEN],
    pub(crate) deliver: bool,
    pub(crate) ack: u32,
}

/// Accepted `PickupTouch`: in-order flag, the ack to reply (always), and the player's last server-known position for
/// the proximity gate.
pub(crate) struct TouchDelivery {
    pub(crate) deliver: bool,
    pub(crate) ack: u32,
    pub(crate) player_id: u32,
    pub(crate) player_pos: [f32; 3],
    // Spawned and alive: only a living body in the world touches a pickup.
    pub(crate) live: bool,
}

/// Result of accepting a `ClientCommand` on the C->S reliable lane: whether this event is the next in
/// order (so the command should be dispatched), the cumulative `ack` to reply (always — re-acks a duplicate so a
/// lost ack self-heals), and the sender's id (the gamemode addresses its reply/effect to this player).
pub(crate) struct CommandDelivery {
    pub(crate) deliver: bool,
    pub(crate) ack: u32,
    pub(crate) player_id: u32,
}

/// One reliable C->S DeathReport delivery (ADR 0017): the rx-stream result plus the subject's id + generation,
/// so the death pose can be broadcast as `PlayerWasted` to the players it is shown to.
pub(crate) struct DeathDelivery {
    pub(crate) deliver: bool,
    pub(crate) ack: u32,
    pub(crate) player_id: u32,
    pub(crate) player_token: u32,
}

/// One reliable C->S ProjectileCreate delivery: the rx-stream result plus the sender's id +
/// generation, so an accepted throw can be broadcast as `RemoteProjectileCreate`. `deliver` is in-order only;
/// the gameplay validation (lifecycle/weapon/inventory/origin/velocity/cadence) is applied by the session.
pub(crate) struct ProjectileDelivery {
    pub(crate) deliver: bool,
    pub(crate) ack: u32,
    pub(crate) player_id: u32,
    pub(crate) player_token: u32,
}

impl Roster {
    /// Accepts a `ClientChat`: finds the sender's session (refreshing its liveness) and runs Go-Back-N. Returns the
    /// sender, whether this event is next in order, and the ack. None for an address without a session.
    pub(crate) fn accept_chat(&mut self, addr: SocketAddr, event_id: u32) -> Option<ChatDelivery> {
        let c = self.validate(addr)?;
        let (deliver, ack) = c.reliable.receive(event_id);
        Some(ChatDelivery {
            sender_id: c.player.id,
            name: c.player.name,
            deliver,
            ack,
        })
    }

    /// Accepts a `PickupTouch` on the same stream; also returns the player's last server-known position for the proximity
    /// gate.
    pub(crate) fn accept_touch(&mut self, addr: SocketAddr, event_id: u32) -> Option<TouchDelivery> {
        let c = self.validate(addr)?;
        let (deliver, ack) = c.reliable.receive(event_id);
        Some(TouchDelivery {
            deliver,
            ack,
            player_id: c.player.id,
            player_pos: c.player.reach_pos(),
            live: c.player.is_spawned() && c.player.is_alive(),
        })
    }

    /// The position of an existing ACTIVE server-owned pickup (for the touch proximity gate), or None
    /// if no pickup with that id exists or it is currently collected/awaiting respawn (so a touch on it is an
    /// idempotent no-op).
    pub(crate) fn active_pickup_pos(&self, id: u32) -> Option<[f32; 3]> {
        self.pickups.iter().find(|p| p.id == id && p.active).map(|p| p.pos)
    }

    /// The touch gate: only a player the pickup is streamed to may touch it, so a hidden or stale touch is rejected.
    pub(crate) fn is_pickup_streamed(&self, player_id: u32, pickup_id: u32) -> bool {
        self.clients
            .by_id(player_id)
            .is_some_and(|c| c.player.streamed.contains_key(&pickup_id))
    }

    /// Live check on top of `is_pickup_streamed`: a hide that couldn't be queued leaves a foreign or hidden pickup in
    /// `streamed`, so the scope and the visibility are re-derived from live state.
    pub(crate) fn pickup_shown_live(&self, player_id: u32, pickup_id: u32) -> bool {
        let Some(scope) = self.clients.by_id(player_id).map(|c| c.player.scope) else {
            return false;
        };
        self.pickups
            .iter()
            .any(|p| p.id == pickup_id && p.shown_to(player_id, scope))
    }

    /// Accepts a `ClientCommand`, and `VehicleEnter`/`VehicleExit`: in-order flag, ack and sender id.
    pub(crate) fn accept_vehicle_request(&mut self, addr: SocketAddr, event_id: u32) -> Option<CommandDelivery> {
        self.accept_command(addr, event_id)
    }

    pub(crate) fn accept_command(&mut self, addr: SocketAddr, event_id: u32) -> Option<CommandDelivery> {
        let c = self.validate(addr)?;
        let (deliver, ack) = c.reliable.receive(event_id);
        Some(CommandDelivery {
            deliver,
            ack,
            player_id: c.player.id,
        })
    }

    /// Accepts a `DeathReport` on the connection's C->S reliable rx stream (ADR 0017), same stream as
    /// chat/command/touch. Finds the sender's session (refreshing its liveness) and runs Go-Back-N; returns
    /// the subject's id + generation (`player_token`) so the caller can broadcast `PlayerWasted`.
    pub(crate) fn accept_death(&mut self, addr: SocketAddr, event_id: u32) -> Option<DeathDelivery> {
        let now = self.now;
        let c = self.validate(addr)?;
        let (in_order, ack) = c.reliable.receive(event_id);
        // `deliver` (= broadcast PlayerWasted) requires BOTH the next in-order reliable event AND a fresh death
        // commit (ADR 0017; the health ledger can commit a death too, ADR 0045), so a duplicate/spurious report or
        // one for an already-dead player commits nothing and is not re-broadcast. The ack is always returned.
        let deliver = in_order && c.player.commit_reported_death(now);
        Some(DeathDelivery {
            deliver,
            ack,
            player_id: c.player.id,
            player_token: c.conn.token,
        })
    }

    /// Accepts a `ProjectileCreate` (Go-Back-N only; gameplay validation is the session's). Returns the sender's id +
    /// generation for the relay.
    pub(crate) fn accept_projectile(&mut self, addr: SocketAddr, event_id: u32) -> Option<ProjectileDelivery> {
        let c = self.validate(addr)?;
        let (deliver, ack) = c.reliable.receive(event_id);
        Some(ProjectileDelivery {
            deliver,
            ack,
            player_id: c.player.id,
            player_token: c.conn.token,
        })
    }

    /// Applies a `ClientAck` (cumulative) to the connection's tx stream — drops the acked ChatMessages.
    /// Finds the sender's session and refreshes its liveness, so a client that only receives chat stays alive.
    pub(crate) fn ack_reliable(&mut self, addr: SocketAddr, ack: u32) -> bool {
        let now = self.now;
        let Some(c) = self.validate(addr) else {
            return false;
        };
        c.reliable.ack(ack, now);
        c.player.note_physics_acks(|event| c.reliable.acked(event), now);
        c.player.note_warp_ack(|event| c.reliable.acked(event), now);
        c.shown_elements.note_sea_acks(|event| c.reliable.acked(event), now);
        c.shown_elements.note_world_acks(|event| c.reliable.acked(event), now);
        c.note_game_speed(now);
        c.player.vitals.note_acks(|event| c.reliable.acked(event), now);
        c.player.damage_proof.note_acks(|event| c.reliable.acked(event), now);
        c.player
            .vehicle_proof_removals
            .note_acks(|event| c.reliable.acked(event), now);
        c.player
            .vehicle_gravity_changes
            .note_acks(|event| c.reliable.acked(event), now);
        c.player
            .multiplier_delivery
            .note_acks(|event| c.reliable.acked(event), now);
        true
    }

    /// Chat line to every player `to` accepts, each on its own stream; a full queue skips that recipient (no event_id
    /// consumed).
    pub(crate) fn send_chat(
        &mut self,
        sender_id: u32,
        name: [u8; NAME_LEN],
        color: u32,
        text: [u8; CHAT_LEN],
        to: impl Fn(u32) -> bool,
    ) -> Vec<Send> {
        let now = self.now;
        let mut out = Vec::with_capacity(self.clients.len());
        for (&addr, c) in self.clients.iter_mut() {
            if !to(c.player.id) {
                continue;
            }
            match c.reliable.enqueue(now, |event_id| Outbound::ChatMessage {
                id: sender_id,
                event_id,
                name,
                color,
                text: Box::new(text),
            }) {
                Some(pkt) => out.push(Send::one(addr, pkt)),
                None => warn!(from = %addr, "reliable tx queue full - chat dropped for this recipient"),
            }
        }
        out
    }

    /// `PlayerWasted` to every connection the victim is shown to (the victim already played its death), the edge for the
    /// puppet's death animation (ADR 0017). A later show of a dead player is the late-join corpse path.
    pub(crate) fn broadcast_wasted(
        &mut self,
        subject_id: u32,
        subject_token: u32,
        except: SocketAddr,
        weapon: u8,
        anim_group: u16,
        anim: u16,
    ) -> Vec<Send> {
        let now = self.now;
        let mut out = Vec::with_capacity(self.clients.len());
        for (&addr, c) in self.clients.iter_mut() {
            if addr == except || !c.player.streamed_players.contains(subject_id) {
                continue;
            }
            // Critical: a lost PlayerWasted would leave the puppet frozen alive. `None` = that recipient overflowed (a dead link
            // the session prunes).
            if let Some(pkt) = c.reliable.enqueue_critical(now, |event_id| Outbound::PlayerWasted {
                id: subject_id,
                player_token: subject_token,
                event_id,
                weapon,
                anim_group,
                anim,
            }) {
                out.push(Send::one(addr, pkt));
            }
        }
        out
    }

    /// `RemoteProjectileCreate` to every connection the sender is shown to; plain reliable enqueue: a lost create costs
    /// one client one projectile, not a lifecycle edge.
    pub(crate) fn broadcast_projectile(
        &mut self,
        sender: &ProjectileDelivery,
        except: SocketAddr,
        projectile: ProjectileRelay,
    ) -> Vec<Send> {
        let now = self.now;
        let (rev, group) = (self.damage_rev, self.damage_group_of(sender.player_id));
        let mut out = Vec::with_capacity(self.clients.len());
        for (&addr, c) in self.clients.iter_mut() {
            if addr == except || !c.player.streamed_players.contains(sender.player_id) {
                continue;
            }
            let teammate = same_damage_group(group, c.player.damage_group);
            match c.reliable.enqueue(now, |event_id| Outbound::RemoteProjectileCreate {
                id: sender.player_id,
                player_token: sender.player_token,
                event_id,
                weapon: projectile.weapon,
                origin: projectile.origin,
                velocity: projectile.velocity,
                forward: projectile.forward,
                launcher: projectile.launcher,
                target: projectile.target,
                relation: Relation { rev, teammate },
            }) {
                Some(pkt) => out.push(Send::one(addr, pkt)),
                None => warn!(from = %addr, "reliable tx queue full - projectile dropped for this recipient"),
            }
        }
        out
    }
}
