//! Moves to another server a resource offers a player (ADR 0125): the client asks the player and answers; the server
//! keeps no timer, as the client's card counts down only while the player can answer it.

use super::*;
use crate::event::RedirectEvent;
use crate::ids::RedirectId;
use crate::protocol::{MAX_PASSWORD_BYTES, REDIRECT_HOST_LEN};

/// Why a move was not offered.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RedirectError {
    NoPlayer,
    QueueFull,
}

/// Why a `RedirectResponse` was dropped.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RedirectResponseError {
    NotOpen,
    Value,
}

impl Roster {
    /// Offers the player a move; the open one, if any, is replaced and gets no answer. The fields are checked
    /// (`protocol::redirect_offer_ok`) by the caller.
    pub(crate) fn redirect(
        &mut self,
        id: u32,
        host: Box<[u8; REDIRECT_HOST_LEN]>,
        port: u16,
        password: [u8; MAX_PASSWORD_BYTES],
    ) -> Result<(u32, Send), RedirectError> {
        let redirect_id = self.next_redirect_id;
        let (&addr, c) = self.clients.entry_by_id_mut(id).ok_or(RedirectError::NoPlayer)?;
        let packet = c
            .reliable
            .enqueue(self.now, |event_id| Outbound::RedirectOffer {
                event_id,
                redirect_id,
                host: host.clone(),
                port,
                password,
            })
            .ok_or(RedirectError::QueueFull)?;
        c.redirect = Some(redirect_id);
        self.next_redirect_id = redirect_id.checked_add(1).unwrap_or(1);
        Ok((redirect_id, Send::one(addr, packet)))
    }

    /// Whether the resource that offered the move has still to hear of it: it is open, or it was answered and the
    /// answer waits its turn.
    pub(crate) fn redirect_is_pending(&self, id: u32, redirect_id: u32) -> bool {
        self.clients.by_id(id).is_some_and(|c| c.redirect == Some(redirect_id))
            || self.events.iter().any(|e| {
                matches!(e, GameEvent::Redirect(r) if r.player == PlayerId(id) && r.redirect == RedirectId(redirect_id))
            })
    }

    /// Takes the connection's answer to its open move.
    pub(crate) fn accept_redirect_response(
        &mut self,
        addr: SocketAddr,
        redirect_id: u32,
        accept: u8,
    ) -> Result<(), RedirectResponseError> {
        let c = self.clients.get_mut(&addr).ok_or(RedirectResponseError::NotOpen)?;
        if c.redirect != Some(redirect_id) {
            return Err(RedirectResponseError::NotOpen);
        }
        let accepted = match accept {
            0 => false,
            1 => true,
            _ => return Err(RedirectResponseError::Value),
        };
        c.redirect = None;
        self.events.push(
            self.now,
            GameEvent::Redirect(RedirectEvent {
                player: PlayerId(c.player.id),
                redirect: RedirectId(redirect_id),
                accepted,
            }),
        );
        Ok(())
    }
}
