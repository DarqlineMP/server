//! Connections in PreAuth (ADR 0052): a held slot and a session, but no player until the auth resource accepts it. They
//! live apart from `clients`, so a broadcast, a list or the streaming never reaches one; only the packets PreAuth admits
//! are taken from them. Their reliable lane carries the auth resource's view and nothing else (ADR 0055).

use std::net::SocketAddr;
use std::time::Instant;

use crate::event::{GameEvent, PendingDisconnect, PendingEnd};
use crate::ids::PlayerId;
use crate::protocol::{CREDENTIAL_KEY_LEN, KEEPALIVE_NO_RTT, NAME_LEN, Outbound};
use crate::send::Send;
use crate::web_auth::{self, Rejection};

use super::clients::CLIENT_TIMEOUT;
use super::{Client, Roster};

/// Web auth assertions one connection may send, valid or not; past them the rest are dropped.
pub(crate) const MAX_ASSERTIONS: u8 = 10;

/// One connection waiting for the auth resource's decision.
pub(crate) struct PendingAuth {
    // Its session, reliable lane and view; the accept moves them into the players as they are.
    pub(super) client: Client,
    // When the core gives up waiting for the decision.
    deadline: Instant,
    // The current web auth ticket and the index of its provider; the next assertion spends it.
    ticket: Option<(usize, String)>,
    assertions: u8,
}

/// What the auth resource may know of a pending connection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PendingSummary {
    pub(crate) addr: SocketAddr,
    pub(crate) id: u32,
    pub(crate) token: u32,
    pub(crate) name: [u8; NAME_LEN],
    pub(crate) credential: Option<[u8; CREDENTIAL_KEY_LEN]>,
}

/// The outcome of one web auth assertion of the pending connection `id` with `token`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct AssertionOutcome {
    pub(crate) id: u32,
    pub(crate) token: u32,
    /// The provider's id and the subject it vouches for, or why nobody is vouched for.
    pub(crate) result: Result<(String, String), Rejection>,
}

impl Roster {
    /// Registers `addr` in PreAuth with the verified `credential` of its Hello and the `binding` of its handshake,
    /// deciding by `deadline`; returns (id, token). None when full or without OS randomness. The caller checked that
    /// `addr` holds nothing yet.
    pub(crate) fn register_pending(
        &mut self,
        addr: SocketAddr,
        name: [u8; NAME_LEN],
        credential: Option<[u8; CREDENTIAL_KEY_LEN]>,
        binding: [u8; crate::protocol::BINDING_LEN],
        deadline: Instant,
    ) -> Option<(u32, u32)> {
        debug_assert!(!self.is_registered(addr), "{addr} already holds a slot");
        let (id, token, secret) = self.reserve_slot()?;
        let mut client = self.new_client(addr, id, token, secret, name, binding);
        client.conn.credential = credential;
        self.pending.insert(
            addr,
            PendingAuth {
                client,
                deadline,
                ticket: None,
                assertions: 0,
            },
        );
        Some((id, token))
    }

    /// Whether `addr` is in PreAuth.
    pub(crate) fn is_pending(&self, addr: SocketAddr) -> bool {
        self.pending.contains_key(&addr)
    }

    /// The pending connection of `id` while it is still the one with `token`.
    pub(crate) fn pending(&self, id: u32, token: u32) -> Option<PendingSummary> {
        self.pending
            .iter()
            .find(|(_, p)| p.client.player.id == id && p.client.conn.token == token)
            .map(|(&addr, p)| summary(addr, p))
    }

    /// Every pending connection, for the operator.
    pub(crate) fn pending_list(&self) -> Vec<PendingSummary> {
        let mut list: Vec<_> = self.pending.iter().map(|(&addr, p)| summary(addr, p)).collect();
        list.sort_by_key(|p| p.id);
        list
    }

    /// Takes a packet of the pending connection at `addr` as a sign of life; false when there is none.
    pub(crate) fn touch_pending(&mut self, addr: SocketAddr) -> bool {
        let now = self.now;
        self.pending.get_mut(&addr).map(|p| p.client.conn.touch(now)).is_some()
    }

    /// A `ClientPong` of a pending connection: only liveness, the round trip is timed from the player on.
    pub(crate) fn pending_pong(&mut self, addr: SocketAddr, nonce: u32) -> Option<bool> {
        let now = self.now;
        let p = self.pending.get_mut(&addr)?;
        p.client.conn.touch(now);
        let answered = p.client.conn.keepalive.is_some_and(|(sent, _)| sent == nonce);
        if answered {
            p.client.conn.keepalive = None;
        }
        Some(answered)
    }

    /// Moves the pending connection of `id` with `token` into the players, its session and lane unchanged, as a player of
    /// `account` (None: a guest): (addr, name). None when it is gone.
    pub(crate) fn admit_pending(
        &mut self,
        id: u32,
        token: u32,
        account: Option<String>,
    ) -> Option<(SocketAddr, [u8; NAME_LEN])> {
        let addr = self.pending(id, token)?.addr;
        let mut p = self.pending.remove(&addr)?;
        let name = p.client.player.name;
        p.client.conn.account = account;
        self.clients.insert(addr, p.client);
        self.note_join(addr);
        Some((addr, name))
    }

    /// Confirms the session of the pending connection `id` with `token` for its roles with `confirm`; false when it is
    /// gone.
    pub(crate) fn confirm_pending(&mut self, id: u32, token: u32) -> bool {
        let Some(addr) = self.pending(id, token).map(|p| p.addr) else {
            return false;
        };
        if let Some(p) = self.pending.get_mut(&addr) {
            p.client.conn.roles_confirmed = true;
        }
        true
    }

    /// Confirms the session of player `id` for its roles with `confirm`: whether it was confirmed already, None without
    /// the player.
    pub(crate) fn confirm_session(&mut self, id: u32) -> Option<bool> {
        let c = self.clients.by_id_mut(id)?;
        Some(std::mem::replace(&mut c.conn.roles_confirmed, true))
    }

    /// The account of player `id` and whether its session is confirmed; None without the player.
    pub(crate) fn account_session(&self, id: u32) -> Option<(Option<&str>, bool)> {
        self.clients
            .by_id(id)
            .map(|c| (c.conn.account.as_deref(), c.conn.roles_confirmed))
    }

    /// The connected players of `account`, by id, with whether each session is confirmed.
    pub(crate) fn account_players(&self, account: &str) -> Vec<(PlayerId, bool)> {
        let mut players: Vec<_> = self
            .clients
            .values()
            .filter(|c| c.conn.account.as_deref() == Some(account))
            .map(|c| (PlayerId(c.player.id), c.conn.roles_confirmed))
            .collect();
        players.sort_by_key(|(id, _)| id.0);
        players
    }

    /// `AuthAccepted` for the player `id` just admitted: the first event after what its lane carried in PreAuth.
    pub(crate) fn send_auth_accepted(&mut self, id: u32) -> Option<Send> {
        let now = self.now;
        let (&addr, c) = self.clients.entry_by_id_mut(id)?;
        let packet = c
            .reliable
            .enqueue_critical(now, |event_id| Outbound::AuthAccepted { event_id })?;
        Some(Send::one(addr, packet))
    }

    /// Drops the pending connection at `addr` and frees its slot at once: no resource but the auth one heard of it, and
    /// its handle knows the token. Returns its (id, token).
    pub(crate) fn remove_pending(&mut self, addr: SocketAddr) -> Option<(u32, u32)> {
        let p = self.pending.remove(&addr)?;
        let id = p.client.player.id;
        self.slot_used[id as usize] = false;
        self.ended.push(addr);
        Some((id, p.client.conn.token))
    }

    /// Drops the pending connection at `addr` without a decision and tells the auth resource why. Returns its (id, token),
    /// None when it is gone.
    pub(crate) fn end_pending(&mut self, addr: SocketAddr, reason: PendingEnd) -> Option<(u32, u32)> {
        let (id, token) = self.remove_pending(addr)?;
        self.push_event(GameEvent::AuthDisconnect(PendingDisconnect {
            id: PlayerId(id),
            token,
            reason,
        }));
        Some((id, token))
    }

    /// Ends the pending connections that went quiet or whose decision is overdue: (addr, why). One whose packets `waiting`
    /// names is not quiet.
    pub(crate) fn prune_pending(&mut self, waiting: impl Fn(&SocketAddr) -> bool) -> Vec<(SocketAddr, PendingEnd)> {
        let now = self.now;
        let ended: Vec<_> = self
            .pending
            .iter()
            .filter_map(|(&addr, p)| {
                if now.duration_since(p.client.conn.last_seen) > CLIENT_TIMEOUT && !waiting(&addr) {
                    Some((addr, PendingEnd::Timeout))
                } else if now >= p.deadline {
                    Some((addr, PendingEnd::AuthTimeout))
                } else {
                    None
                }
            })
            .collect();
        for &(addr, reason) in &ended {
            self.end_pending(addr, reason);
        }
        ended
    }

    /// The addresses in PreAuth.
    pub(crate) fn pending_addrs(&self) -> Vec<SocketAddr> {
        self.pending.keys().copied().collect()
    }

    /// Slots held by players and pending connections: what a full server counts.
    pub(crate) fn occupied_slots(&self) -> usize {
        self.clients.len() + self.pending.len()
    }

    /// Whether `id` names a configured auth site.
    pub(crate) fn auth_provider(&self, id: &str) -> Option<usize> {
        self.auth_providers.iter().position(|p| p.id == id)
    }

    /// The origin of the configured auth site `id`.
    pub(crate) fn auth_provider_origin(&self, id: &str) -> Option<String> {
        self.auth_providers
            .iter()
            .find(|p| p.id == id)
            .map(|p| p.origin.clone())
    }

    /// A fresh web auth ticket of `provider` for the pending connection `id` with `token`, replacing its last one. None
    /// when it is gone, the provider is unknown or the OS gives no randomness.
    pub(crate) fn issue_ticket(&mut self, id: u32, token: u32, provider: &str) -> Option<String> {
        let provider = self.auth_provider(provider)?;
        let addr = self.pending(id, token)?.addr;
        let ticket = web_auth::new_ticket()?;
        self.pending.get_mut(&addr)?.ticket = Some((provider, ticket.clone()));
        Some(ticket)
    }

    /// Takes a web auth assertion of the pending connection at `addr`, made for the game server `audience` at `unix_now`.
    /// Any assertion spends the connection's ticket: one ticket, one attempt. None past `MAX_ASSERTIONS` or when it is
    /// gone.
    pub(crate) fn take_assertion(
        &mut self,
        addr: SocketAddr,
        jwt: &str,
        audience: &str,
        unix_now: u64,
    ) -> Option<AssertionOutcome> {
        let p = self.pending.get_mut(&addr)?;
        if p.assertions >= MAX_ASSERTIONS {
            return None;
        }
        p.assertions += 1;
        let ticket = p.ticket.take();
        let (id, token) = (p.client.player.id, p.client.conn.token);
        let result = web_auth::verify(jwt, &self.auth_providers, audience, unix_now).and_then(|claims| match ticket {
            Some((provider, ref ticket))
                if provider == claims.provider && web_auth::ticket_eq(ticket, &claims.nonce) =>
            {
                Ok((self.auth_providers[provider].id.clone(), claims.subject))
            }
            _ => Err(Rejection::Ticket),
        });
        Some(AssertionOutcome { id, token, result })
    }

    // Keepalives keep a pending client's link checked like any other.
    pub(super) fn pending_keepalives(&mut self, nonces: &mut impl Iterator<Item = Option<u32>>) -> Vec<Send> {
        let now = self.now;
        self.pending
            .iter_mut()
            .map(|(&addr, p)| {
                let nonce = nonces.next().flatten();
                p.client.conn.keepalive = nonce.map(|n| (n, now));
                Send::one(
                    addr,
                    Outbound::ServerKeepalive {
                        nonce: nonce.unwrap_or(0),
                        rtt_ms: KEEPALIVE_NO_RTT,
                    },
                )
            })
            .collect()
    }
}

fn summary(addr: SocketAddr, p: &PendingAuth) -> PendingSummary {
    PendingSummary {
        addr,
        id: p.client.player.id,
        token: p.client.conn.token,
        name: p.client.player.name,
        credential: p.client.conn.credential,
    }
}
