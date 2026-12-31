//! Admission of the reliable-lane input packets: chat, commands, actions, dialogs, menus, offers and editing.

use std::net::SocketAddr;

use tracing::{debug, info};

use super::{Dropped, Handled};
use crate::dialogs::FormValue;
use crate::dialogs::MenuOutcome;
use crate::event::GameEvent;
use crate::event::StudioEvent;
use crate::event::{
    DialogResponse, EditEntity, EditEvent, EditEventKind, MenuEvent, MenuEventKind, PlayerChat, PlayerCommand,
};
use crate::ids::{ColshapeId, DialogId, MenuId, PlayerId};
use crate::protocol::{
    CHAT_LEN, DIALOG_FORM_VALUES_LEN, DIALOG_INPUT, DIALOG_INPUT_LEN, DIALOG_LIST, DIALOG_NO_ITEM, DIALOG_TABLE,
    EditPoints, MENU_INPUT_HOVER, Outbound, VIEW_FIELDS_LEN, VIEW_NAME_LEN,
};
use crate::roster::{EditInput, Flood, MAX_PLAYERS, StudioActionIn};
use crate::session::{Send, Session};
use crate::text::{name_str, sanitize_chat};

impl Session {
    pub(super) fn client_chat(&mut self, from: SocketAddr, event_id: u32, text: [u8; CHAT_LEN]) -> Handled {
        // Reliable event lane (ADR 0007). accept_chat finds the session (refreshing its liveness) and runs the Go-Back-N
        // rx stream.
        let Some(delivery) = self.roster.accept_chat(from, event_id) else {
            return Err(Dropped::NoSession);
        };
        // ALWAYS ack the sender's stream — re-acks a duplicate so a lost ack self-heals.
        let sends = vec![Send::one(from, Outbound::ServerAck { ack: delivery.ack })];
        // Only the next in-order event becomes a `player_chat` (a duplicate/gap is dropped, just
        // acked above). Sanitize once here, then queue for the resource host: `event_dispatch` decides the default
        // broadcast (or a handler's suppression of it) after the dispatch.
        let allowed = delivery.deliver && self.roster.allow(from, Flood::Chat);
        if delivery.deliver && !allowed {
            debug!(%from, "ClientChat over the flood budget - dropped");
        }
        if let Some(clean) = allowed.then(|| sanitize_chat(&text)).flatten() {
            info!(
                "[CHAT] {} (id={}): {}",
                name_str(&delivery.name),
                delivery.sender_id,
                clean
            );
            self.roster.push_event(GameEvent::Chat(PlayerChat {
                id: PlayerId(delivery.sender_id),
                text: clean,
            }));
        }
        Ok(sends)
    }

    pub(super) fn client_command(&mut self, from: SocketAddr, event_id: u32, text: [u8; CHAT_LEN]) -> Handled {
        // A player's slash command on the SAME reliable rx stream as ClientChat. accept_command
        // finds the session (refreshing its liveness) and runs Go-Back-N. Unlike chat it is
        // NEVER broadcast — only the next in-order event goes to the gamemode as an event.
        let Some(delivery) = self.roster.accept_command(from, event_id) else {
            return Err(Dropped::NoSession);
        };
        // ALWAYS ack the sender's stream (re-acks a duplicate so a lost ack self-heals).
        let sends = vec![Send::one(from, Outbound::ServerAck { ack: delivery.ack })];
        // The command line (leading `/` already stripped client-side) is cleaned like chat, within its own flood
        // budget, and queued for the gamemode. A duplicate/gap is dropped (just acked above).
        if delivery.deliver
            && self.roster.allow(from, Flood::Command)
            && let Some(cmd) = sanitize_chat(&text)
        {
            info!(
                "[CMD] id={}: /{}",
                delivery.player_id,
                crate::console::command_for_log(&cmd)
            );
            self.roster.push_event(GameEvent::Command(PlayerCommand {
                id: PlayerId(delivery.player_id),
                text: cmd,
            }));
        }
        Ok(sends)
    }

    pub(super) fn action_input(&mut self, from: SocketAddr, event_id: u32, action_id: u32, pressed: bool) -> Handled {
        let Some(delivery) = self.roster.accept_command(from, event_id) else {
            return Err(Dropped::NoSession);
        };
        let sends = vec![Send::one(from, Outbound::ServerAck { ack: delivery.ack })];
        // Any state of a connected player: an action is only a key, what it may do is the gamemode's. A release
        // spends no budget: alternation bounds it by the presses, and losing one would leave the action held.
        if delivery.deliver
            && (!pressed || self.roster.allow(from, Flood::Action))
            && let Err(e) = self.roster.accept_action_input(from, action_id, pressed)
        {
            debug!(%from, action_id, pressed, ?e, "ActionInput dropped");
        }
        Ok(sends)
    }

    pub(super) fn dialog_response(
        &mut self,
        from: SocketAddr,
        event_id: u32,
        dialog_id: u32,
        rev: u32,
        button: u8,
        item: u16,
        text: [u8; DIALOG_INPUT_LEN],
    ) -> Handled {
        let Some(delivery) = self.roster.accept_command(from, event_id) else {
            return Err(Dropped::NoSession);
        };
        let mut sends = vec![Send::one(from, Outbound::ServerAck { ack: delivery.ack })];
        // Any state of a connected player: a dialog may be shown before the spawn. The budget is spent first, so
        // junk answers are limited too.
        if !delivery.deliver || !self.roster.allow(from, Flood::Dialog) {
            return Ok(sends);
        }
        let Some(text_len) = text.iter().position(|&b| b == 0) else {
            debug!(%from, dialog_id, "DialogResponse dropped: text fills the field");
            return Ok(sends);
        };
        // A lossy decode would triple invalid bytes past the field, so a script could not rely on its size.
        if std::str::from_utf8(&text[..text_len]).is_err() {
            debug!(%from, dialog_id, "DialogResponse dropped: text is not UTF-8");
            return Ok(sends);
        }
        match self
            .roster
            .accept_dialog_response(from, dialog_id, rev, button, item, text_len)
        {
            Ok((player, kind, close)) => {
                sends.extend(close);
                self.roster.push_event(GameEvent::DialogResponse(DialogResponse {
                    player: PlayerId(player),
                    dialog: DialogId(dialog_id),
                    button,
                    item: (item != DIALOG_NO_ITEM && (kind == DIALOG_LIST || kind == DIALOG_TABLE)).then_some(item),
                    text: (kind == DIALOG_INPUT).then(|| sanitize_chat(&text).unwrap_or_default()),
                    values: None,
                }));
            }
            Err(e) => debug!(%from, dialog_id, ?e, "DialogResponse dropped"),
        }
        Ok(sends)
    }

    pub(super) fn dialog_form_response(
        &mut self,
        from: SocketAddr,
        event_id: u32,
        dialog_id: u32,
        button: u8,
        count: u8,
        values: [u8; DIALOG_FORM_VALUES_LEN],
    ) -> Handled {
        let Some(delivery) = self.roster.accept_command(from, event_id) else {
            return Err(Dropped::NoSession);
        };
        let sends = vec![Send::one(from, Outbound::ServerAck { ack: delivery.ack })];
        // The budget of DialogResponse, spent first for the same reasons.
        if !delivery.deliver || !self.roster.allow(from, Flood::Dialog) {
            return Ok(sends);
        }
        match self
            .roster
            .accept_form_response(from, dialog_id, button, count, &values)
        {
            Ok((player, mut answers)) => {
                for (_, value) in answers.iter_mut().flatten() {
                    if let FormValue::Text(text) = value {
                        *text = sanitize_chat(text.as_bytes()).unwrap_or_default();
                    }
                }
                self.roster.push_event(GameEvent::DialogResponse(DialogResponse {
                    player: PlayerId(player),
                    dialog: DialogId(dialog_id),
                    button,
                    item: None,
                    text: None,
                    values: answers,
                }));
            }
            Err(e) => debug!(%from, dialog_id, ?e, "DialogFormResponse dropped"),
        }
        Ok(sends)
    }

    pub(super) fn view_status(&mut self, from: SocketAddr, event_id: u32, view_id: u32, status: u8) -> Handled {
        let Some(delivery) = self.roster.accept_command(from, event_id) else {
            return Err(Dropped::NoSession);
        };
        let sends = vec![Send::one(from, Outbound::ServerAck { ack: delivery.ack })];
        if !delivery.deliver || !self.roster.allow(from, Flood::View) {
            return Ok(sends);
        }
        if let Err(e) = self.roster.accept_view_status(from, view_id, status) {
            debug!(%from, view_id, status, ?e, "ViewStatus dropped");
        }
        Ok(sends)
    }

    pub(super) fn view_action(
        &mut self,
        from: SocketAddr,
        event_id: u32,
        view_id: u32,
        revision: u32,
        action: [u8; VIEW_NAME_LEN],
        count: u8,
        fields: [u8; VIEW_FIELDS_LEN],
    ) -> Handled {
        let Some(delivery) = self.roster.accept_command(from, event_id) else {
            return Err(Dropped::NoSession);
        };
        let sends = vec![Send::one(from, Outbound::ServerAck { ack: delivery.ack })];
        // Spent first, valid or not: junk costs the same as a real action.
        if !delivery.deliver || !self.roster.allow(from, Flood::View) {
            return Ok(sends);
        }
        if let Err(e) = self
            .roster
            .accept_view_action(from, view_id, revision, &action, count, &fields)
        {
            debug!(%from, view_id, revision, ?e, "ViewAction dropped");
        }
        Ok(sends)
    }

    pub(super) fn offer_response(&mut self, from: SocketAddr, event_id: u32, offer_id: u32, accept: u8) -> Handled {
        let now = self.roster.now();
        let Some(delivery) = self.roster.accept_command(from, event_id) else {
            return Err(Dropped::NoSession);
        };
        let sends = vec![Send::one(from, Outbound::ServerAck { ack: delivery.ack })];
        // Any state of a connected player, as a dialog. The budget is spent first, so junk is limited too.
        if !delivery.deliver || !self.roster.allow(from, Flood::Offer) {
            return Ok(sends);
        }
        if let Err(e) = self.roster.accept_offer_response(from, offer_id, accept, now) {
            debug!(%from, offer_id, ?e, "OfferResponse dropped");
        }
        Ok(sends)
    }

    pub(super) fn redirect_response(
        &mut self,
        from: SocketAddr,
        event_id: u32,
        redirect_id: u32,
        accept: u8,
    ) -> Handled {
        let Some(delivery) = self.roster.accept_command(from, event_id) else {
            return Err(Dropped::NoSession);
        };
        let sends = vec![Send::one(from, Outbound::ServerAck { ack: delivery.ack })];
        // Any state of a connected player, as an offer. The budget is spent first, so junk is limited too.
        if !delivery.deliver || !self.roster.allow(from, Flood::Redirect) {
            return Ok(sends);
        }
        if let Err(e) = self.roster.accept_redirect_response(from, redirect_id, accept) {
            debug!(%from, redirect_id, ?e, "RedirectResponse dropped");
        }
        Ok(sends)
    }

    pub(super) fn player_waypoint(&mut self, from: SocketAddr, event_id: u32, active: u8, pos: [f32; 2]) -> Handled {
        let Some(delivery) = self.roster.accept_command(from, event_id) else {
            return Err(Dropped::NoSession);
        };
        let sends = vec![Send::one(from, Outbound::ServerAck { ack: delivery.ack })];
        if !delivery.deliver {
            return Ok(sends);
        }
        if let Err(e) = self.roster.accept_waypoint(from, active, pos) {
            debug!(%from, active, ?e, "PlayerWaypoint dropped");
        }
        Ok(sends)
    }

    pub(super) fn player_list_shown(&mut self, from: SocketAddr, event_id: u32, rows: u16) -> Handled {
        let Some(delivery) = self.roster.accept_command(from, event_id) else {
            return Err(Dropped::NoSession);
        };
        let sends = vec![Send::one(from, Outbound::ServerAck { ack: delivery.ack })];
        // Any state of a connected player, with no flood budget: it only sets a number, and the pings it asks for
        // go with the keepalive, at most one datagram a second however often the list opens.
        if !delivery.deliver {
            return Ok(sends);
        }
        if usize::from(rows) >= MAX_PLAYERS {
            debug!(%from, rows, "PlayerListShown dropped: more rows than other players");
        } else {
            self.roster.set_list_rows_shown(from, rows);
        }
        Ok(sends)
    }

    pub(super) fn entity_edit(
        &mut self,
        from: SocketAddr,
        event_id: u32,
        action: u8,
        kind: u8,
        id: u32,
        rev: u32,
        pos: [f32; 3],
        rot: [f32; 3],
        points: &EditPoints,
    ) -> Handled {
        let Some(delivery) = self.roster.accept_command(from, event_id) else {
            return Err(Dropped::NoSession);
        };
        let mut sends = vec![Send::one(from, Outbound::ServerAck { ack: delivery.ack })];
        if !delivery.deliver {
            return Ok(sends);
        }
        if !self.roster.allow(from, Flood::EntityEdit) {
            self.roster.break_polygon_commit(from);
            return Ok(sends);
        }
        let (input, packets) = self
            .roster
            .accept_entity_edit(from, action, kind, id, rev, pos, rot, points);
        sends.extend(packets);
        match input {
            Some((player, input)) => self.roster.push_event(GameEvent::Edit(EditEvent {
                player: PlayerId(player),
                kind: match input {
                    EditInput::Select(target) => EditEventKind::Select(EditEntity::from(target)),
                    EditInput::Deselect => EditEventKind::Deselect,
                    EditInput::Pick(target) => EditEventKind::Pick(EditEntity::from(target)),
                    EditInput::Commit { target, pos, rot } => EditEventKind::Commit {
                        entity: EditEntity::from(target),
                        pos,
                        rot,
                    },
                    EditInput::Reshape { id, form } => EditEventKind::Reshape {
                        colshape: ColshapeId(id),
                        form,
                    },
                },
            })),
            None => debug!(%from, action, kind, id, rev, "EntityEdit dropped"),
        }
        Ok(sends)
    }

    pub(super) fn studio_action(&mut self, from: SocketAddr, event_id: u32, action: StudioActionIn) -> Handled {
        let Some(delivery) = self.roster.accept_command(from, event_id) else {
            return Err(Dropped::NoSession);
        };
        let mut sends = vec![Send::one(from, Outbound::ServerAck { ack: delivery.ack })];
        if !delivery.deliver || !self.roster.allow(from, Flood::Studio) {
            return Ok(sends);
        }
        let (input, packets) = self.roster.accept_studio_action(from, action);
        sends.extend(packets);
        match input {
            Some((player, action)) => self.roster.push_event(GameEvent::Studio(Box::new(StudioEvent {
                player: PlayerId(player),
                action,
            }))),
            None => debug!(%from, action = action.action, "StudioAction dropped"),
        }
        Ok(sends)
    }

    pub(super) fn edit_camera(&mut self, from: SocketAddr, seq: u32, pos: [f32; 3], front: [f32; 3]) -> Handled {
        if self.roster.validate(from).is_none() {
            return Err(Dropped::NoSession);
        }
        self.roster.accept_edit_camera(from, seq, pos, front);
        Ok(vec![])
    }

    pub(super) fn menu_input(
        &mut self,
        from: SocketAddr,
        event_id: u32,
        menu_id: u32,
        action: u8,
        item: u16,
    ) -> Handled {
        let Some(delivery) = self.roster.accept_command(from, event_id) else {
            return Err(Dropped::NoSession);
        };
        let mut sends = vec![Send::one(from, Outbound::ServerAck { ack: delivery.ack })];
        // Any state of a connected player, as a dialog. The budget is spent first, so junk is limited too.
        let flood = if action == MENU_INPUT_HOVER {
            Flood::MenuHover
        } else {
            Flood::Menu
        };
        if !delivery.deliver || !self.roster.allow(from, flood) {
            return Ok(sends);
        }
        match self.roster.accept_menu_input(from, menu_id, action, item) {
            Ok((player, menu, outcome, packets)) => {
                sends.extend(packets);
                // The menu of a mod shop is the server's own (ADR 0140): no resource hears of it.
                if let Some(shown) = self.api().shop_menu_input(player, menu, &outcome) {
                    sends.extend(shown);
                    return Ok(sends);
                }
                let kind = match outcome {
                    MenuOutcome::Hover(name) => Some(MenuEventKind::Hover(name)),
                    MenuOutcome::Select(name) => Some(MenuEventKind::Select(name)),
                    MenuOutcome::Closed => Some(MenuEventKind::Close),
                    MenuOutcome::Moved => None,
                };
                if let Some(kind) = kind {
                    self.roster.push_event(GameEvent::Menu(MenuEvent {
                        player: PlayerId(player),
                        menu: MenuId(menu),
                        kind,
                    }));
                }
            }
            Err(e) => debug!(%from, menu_id, ?e, "MenuInput dropped"),
        }
        Ok(sends)
    }
}
