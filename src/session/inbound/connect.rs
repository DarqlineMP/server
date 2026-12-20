//! Admission of the connection lifecycle: the hello, the close of a connection, acks and the spawn requests.

use std::net::SocketAddr;

use tracing::{error, info};

use super::{Dropped, Handled};
use crate::event::GameEvent;
use crate::event::{AuthIdentityEvent, PendingAuthEvent};
use crate::ids::PlayerId;
use crate::protocol::AUTH_ASSERTION_LEN;
use crate::protocol::{CONNECT_REJECT_TEXT_LEN, ConnectRefusal, Outbound, PROTOCOL_VERSION};
use crate::roster::{EntityKey, Flood};
use crate::session::{CloseCode, Hello, Refusal, Send, Session};
use crate::web_auth::Rejection;

impl Session {
    /// Answers the `ClientHello` of a new game connection: its `ServerHello` and join, or the refusal it is closed with.
    /// The version and every check run again here: a gamemode handler between `hello_gate` and this call may have
    /// changed the server (a ban, a name taken, the last slot).
    pub fn client_hello(&mut self, hello: &Hello, from: SocketAddr) -> Vec<Send> {
        let now = self.roster.now();
        // Version is negotiated here only: an incompatible build gets no ServerHello (fail-closed). All later packets
        // assume a matched version.
        if hello.version != PROTOCOL_VERSION {
            self.close(from, CloseCode::Version);
            return vec![];
        }
        if self.roster.is_registered(from) {
            self.close(from, CloseCode::ProtocolError);
            return vec![];
        }
        match self.check_new_connection(hello, from) {
            Err(refusal) => return vec![self.refusal_send(from, &hello.name, refusal)],
            // Only `take_over` ends a holder: its departure reaches the resources first, and it frees the slot only then.
            Ok(admission) if admission.replaces.is_some() => {
                let refusal = Refusal {
                    reason: ConnectRefusal::NameTaken,
                    text: [0; CONNECT_REJECT_TEXT_LEN],
                    ban_seconds: 0,
                };
                return vec![self.refusal_send(from, &hello.name, refusal)];
            }
            Ok(_) => {}
        }
        let Ok(credential) = self.check_credential(hello) else {
            let refusal = Refusal {
                reason: ConnectRefusal::InvalidCredential,
                text: [0; CONNECT_REJECT_TEXT_LEN],
                ban_seconds: 0,
            };
            return vec![self.refusal_send(from, &hello.name, refusal)];
        };
        let name = hello.name;
        // A new connection waits in PreAuth when an auth resource decides (ADR 0052): a session and a slot, no player yet.
        let (id, token, joined) = if let Some(timeout) = self.auth_timeout {
            let Some((id, token)) = self
                .roster
                .register_pending(from, name, credential, hello.binding, now + timeout)
            else {
                error!(%from, "ClientHello dropped: no OS randomness for the session secret");
                self.close(from, CloseCode::Busy);
                return vec![];
            };
            self.roster.push_event(GameEvent::Auth(PendingAuthEvent {
                id: PlayerId(id),
                token,
            }));
            (id, token, None)
        } else {
            let Some((id, skin, _variant, token)) = self.roster.register(from, name, hello.binding) else {
                error!(%from, "ClientHello dropped: no OS randomness for the session secret");
                self.close(from, CloseCode::Busy);
                return vec![];
            };
            if let Some(key) = credential {
                self.roster.set_credential(from, key);
            }
            (id, token, Some(skin))
        };
        let Some(secret) = self.roster.secret(from) else {
            return vec![]; // unreachable: it was registered just above
        };
        // The world's time and weather (ADR 0010): the global clock's CURRENT value, frozen noon by default; a running
        // clock is then set free-running on the client by the RunClock of `join`.
        let (clock_h, clock_m) = self.clock.current(now, self.roster.unix_now());
        // ADR 0022: ServerHello is session-accept + server-domain global config only. Spawn-info
        // (spawn/skin/variant) is delivered by `SpawnPlayer` on the client's `RequestSpawn`; money is runtime-only
        // (`SetMoney`). The client stays in PreSpawn until it requests + is granted a spawn.
        let answer = Outbound::ServerHello {
            version: PROTOCOL_VERSION,
            id,
            token: secret,
            player_token: token,
            time_hours: clock_h,
            time_minutes: clock_m,
            weather: self.roster.world_weather(),
            driveby_intervals: self.roster.driveby_intervals(),
            garage_doors: self.roster.garage_doors(),
            client_files_port: self.client_files_port,
            control_port: self.control_port,
            auth_pending: self.roster.is_pending(from),
            voice: self.voice.plane.enabled(),
        };
        let mut sends = vec![Send::one(from, answer)];
        if let Some(skin) = joined {
            sends.extend(self.roster.join(&self.spawn, &self.clock, id, from, name, skin));
        }
        sends
    }

    pub(super) fn client_ack(&mut self, from: SocketAddr, ack: u32) -> Handled {
        // The client acks the server's S->C ChatMessage stream — drop the covered unacked events.
        if !self.roster.ack_reliable(from, ack) {
            return Err(Dropped::NoSession);
        }
        Ok(vec![])
    }

    // A web auth assertion of a connection in PreAuth (ADR 0055): checked by the core, the auth resource hears only the
    // outcome. The budget is spent first, so junk is limited too.
    pub(super) fn auth_assertion(
        &mut self,
        from: SocketAddr,
        event_id: u32,
        len: u16,
        jwt: &[u8; AUTH_ASSERTION_LEN],
    ) -> Handled {
        let Some(delivery) = self.roster.accept_command(from, event_id) else {
            return Err(Dropped::NoSession);
        };
        let sends = vec![Send::one(from, Outbound::ServerAck { ack: delivery.ack })];
        if !delivery.deliver || !self.roster.allow(from, Flood::Auth) {
            return Ok(sends);
        }
        // The decode checked it is a compact JWT of `len` bytes.
        let Some(text) = jwt.get(..usize::from(len)).and_then(|b| std::str::from_utf8(b).ok()) else {
            return Ok(sends);
        };
        let audience = self.identity.public_key_hex();
        if let Some(outcome) = self
            .roster
            .take_assertion(from, text, &audience, self.roster.unix_now())
        {
            self.roster.push_event(GameEvent::AuthIdentity(AuthIdentityEvent {
                id: PlayerId(outcome.id),
                token: outcome.token,
                result: outcome.result.map_err(Rejection::as_str),
            }));
        }
        Ok(sends)
    }

    pub(super) fn client_pong(&mut self, from: SocketAddr, nonce: u32) -> Handled {
        match self.roster.pong(from, nonce) {
            None => Err(Dropped::NoSession),
            Some(true) => Ok(vec![]),
            // A pong that lost the race to the next keepalive is honest; any other nonce samples nothing either.
            Some(false) => Err(Dropped::ignored("not the last keepalive's nonce")),
        }
    }

    pub(super) fn respawn_request(&mut self, from: SocketAddr) -> Handled {
        let now = self.roster.now();
        // Respawn policy for a timer-repeated request:
        // - while a grant is in flight (respawning), re-send the SAME grant at the stored spawn (no new epoch), covering a lost
        //   RespawnPlayer;
        // - otherwise grant only if dead for at least the required delay (the gamemode's per-death decision, else
        //   MIN_RESPAWN_TIME + SpawnPolicy); grant_respawn bumps the epoch, so duplicates can't double-grant.
        // A NEW grant also broadcasts PlayerSpawned to the others (ADR 0017); a re-send doesn't (the queued edge is retransmitted).
        // The fallback spawn is resolved before the mutable roster borrow.
        let fallback = self.spawn.select();
        let outcome = {
            let Some(client) = self.roster.validate(from) else {
                return Err(Dropped::NoSession);
            };
            if client.player.is_respawning() {
                // Re-send the in-flight grant at the point resolved on the first grant (stored), so a lost
                // RespawnPlayer self-heals to the SAME spot. A flood of requests must not buy a send each.
                if !client.allow(Flood::GrantResend, now) {
                    return Ok(vec![]);
                }
                let spawn = client.player.granted_spawn().unwrap_or(fallback);
                let life = client.player.life_epoch();
                Some((false, false, client.player.id, client.conn.token(), spawn, life))
            } else if client.player.respawn_eligible(now) && !client.respawn_fenced() {
                // New grant: the gamemode's per-death point if set, else the core spawn policy.
                let spawn = client.player.pending_respawn_spawn().unwrap_or(fallback);
                let (epoch, interior_changes) = client.player.grant_respawn(spawn, now);
                info!(
                    "[NET] RespawnPlayer granted to {from} id={} life_epoch={epoch}",
                    client.player.id
                );
                Some((
                    true,
                    interior_changes,
                    client.player.id,
                    client.conn.token(),
                    spawn,
                    epoch,
                ))
            } else {
                None
            }
        };
        let Some((new_grant, interior_changes, subject_id, subject_token, spawn, life)) = outcome else {
            return Ok(vec![]);
        };
        // Ahead of the grant, so the client has the floor when it lands.
        let mut sends: Vec<Send> = self
            .roster
            .stream_objects_to(subject_id, spawn.pos, spawn.interior, 1)
            .into_iter()
            .collect();
        let grant = Outbound::RespawnPlayer {
            spawn: spawn.pos,
            heading: spawn.wire_heading(),
            area: spawn.interior,
            life,
        };
        sends.extend(
            self.roster
                .grant_behind_objects(subject_id, spawn.pos, spawn.interior, grant),
        );
        if new_grant {
            // What the last life left in the interior it died in stays there (the re-sent grant moves nothing).
            if interior_changes {
                sends.extend(self.roster.fence_scope_change(subject_id));
            }
            sends.extend(self.roster.respawn_presentation_resets(subject_id));
            // The grant may have moved the player to another interior: stream its new scope first, so the
            // spawn edge reaches the players it is shown to now.
            sends.extend(self.roster.reconcile_streaming());
            sends.extend(self.roster.broadcast_spawned(
                subject_id,
                subject_token,
                from,
                spawn.pos,
                spawn.wire_heading(),
            ));
            // No spawn here: the client revives itself and confirms with an alive frame, where the spawn hook fires.
        }
        Ok(sends)
    }

    pub(super) fn request_spawn(&mut self, from: SocketAddr) -> Handled {
        let now = self.roster.now();
        // Connect spawn is gamemode-gated (ADR 0023): grant SpawnPlayer only once `spawn_player` armed it; until then the
        // request is dropped, but validate() refreshed liveness, so it doubles as the PreSpawn keepalive. Idempotent across
        // retries.
        let Some(client) = self.roster.validate(from) else {
            return Err(Dropped::NoSession);
        };
        // Gate on the connect-spawn window (idempotent retry, like the respawn window): drop once confirmed or
        // while dead/respawning, so a stray/late RequestSpawn is not a second spawn path — death/respawn owns
        // its own RespawnRequest/RespawnPlayer pair.
        if !client.player.awaiting_connect_spawn() {
            return Ok(vec![]);
        }
        // A repeat while the grant is in flight sends it again and streams the player anew: a flood of them must not
        // buy a pass each.
        if client.player.is_spawned() && !client.allow(Flood::GrantResend, now) {
            return Ok(vec![]);
        }
        // Gamemode gate: no SpawnPlayer until `spawn_player` armed the connect spawn-info. A bare pull (not yet
        // armed) is the PreSpawn keepalive — liveness was refreshed above, nothing to send.
        let skin = client.player.skin;
        let Some(cs) = client.player.grant_connect_spawn(now) else {
            return Ok(vec![]);
        };
        let player = client.player.id;
        if cs.skin != skin {
            self.roster.drop_entity_surfaces(EntityKey::Player(player));
        }
        // Ahead of the grant, so the client has the floor when it lands.
        let mut sends: Vec<Send> = self
            .roster
            .stream_objects_to(player, cs.spawn.pos, cs.spawn.interior, 1)
            .into_iter()
            .collect();
        // The other players' current animations reach the newcomer with their stream-in (`stream_on_join`).
        let grant = Outbound::SpawnPlayer {
            spawn: cs.spawn.pos,
            heading: cs.spawn.wire_heading(),
            area: cs.spawn.interior,
            skin: cs.skin,
            variant: cs.variant,
        };
        sends.extend(
            self.roster
                .grant_behind_objects(player, cs.spawn.pos, cs.spawn.interior, grant),
        );
        // The grant put the player in the spawn point's interior: stream what that scope shows.
        sends.extend(self.roster.reconcile_streaming());
        Ok(sends)
    }

    /// The game connection of `from` closed: its session ends at once, a connection in PreAuth without a decision.
    pub fn closed(&mut self, from: SocketAddr) -> Vec<Send> {
        if self.roster.is_pending(from) {
            self.roster.end_pending(from, crate::event::PendingEnd::Quit);
            return vec![];
        }
        match self.roster.disconnect(from) {
            Some((id, player_token)) => self.leave_sends(id, player_token),
            None => vec![],
        }
    }
}
