//! Inbound packet admission: one function per client-to-server packet, named after it, checks the sender and
//! the values against the server's state before anything is applied or relayed. The rules per packet are the
//! packet table of the anti-cheat plan; `handle` only routes and logs what was dropped.

use std::borrow::Cow;
use std::net::SocketAddr;

use tracing::{debug, warn};

use super::{Send, Session};
use crate::protocol::Inbound;
use crate::roster::{ActorDamageClaim, StudioActionIn};

// An admission function takes its packet's fields as arguments, however many the packet has.
#[allow(clippy::too_many_arguments)]
pub(super) mod combat;
mod connect;
mod player;
#[allow(clippy::too_many_arguments)]
mod ui;
#[allow(clippy::too_many_arguments)]
mod vehicles;

/// What an admission function returns: the sends of an accepted packet, or why the whole packet was dropped.
type Handled = Result<Vec<Send>, Dropped>;

/// Why a whole inbound packet was dropped; `handle` logs it once with the packet's kind and sender.
enum Dropped {
    /// No session at the address: its connection has not said hello yet, or the session already ended.
    NoSession,
    /// A rule an honest client keeps is broken.
    Rejected(Cow<'static, str>),
    /// An honest client sends it in a race the server already settled.
    Ignored(Cow<'static, str>),
}

impl Dropped {
    fn rejected(reason: impl Into<Cow<'static, str>>) -> Self {
        Self::Rejected(reason.into())
    }

    fn ignored(reason: impl Into<Cow<'static, str>>) -> Self {
        Self::Ignored(reason.into())
    }

    fn log(&self, kind: &str, from: SocketAddr, id: Option<u32>) {
        match self {
            Self::NoSession => warn!(%from, "{kind} from a connection without a session - dropped"),
            Self::Rejected(reason) => warn!(%from, ?id, "{kind} {reason} - dropped"),
            Self::Ignored(reason) => debug!(%from, ?id, "{kind} {reason} - dropped"),
        }
    }
}

impl Session {
    /// Decides the response to one datagram packet from the game connection of `from`.
    pub fn handle(&mut self, packet: Inbound, from: SocketAddr) -> Vec<Send> {
        if self.roster.is_pending(from) {
            let (kind, handled) = self.pending_packet(&packet, from);
            return handled.unwrap_or_else(|dropped| {
                dropped.log(kind, from, None);
                vec![]
            });
        }
        let (kind, handled) = match packet {
            // The hello travels in the hello frame only (`Session::client_hello`).
            Inbound::ClientHello { .. } => ("ClientHello", Err(Dropped::rejected("outside the hello frame"))),
            Inbound::PlayerSync { seq, frame } => ("PlayerSync", self.player_sync(from, seq, frame)),
            Inbound::ClientChat { event_id, text } => ("ClientChat", self.client_chat(from, event_id, text)),
            Inbound::ClientCommand { event_id, text } => ("ClientCommand", self.client_command(from, event_id, text)),
            Inbound::ActionInput {
                event_id,
                action_id,
                pressed,
            } => ("ActionInput", self.action_input(from, event_id, action_id, pressed)),
            Inbound::DialogResponse {
                event_id,
                dialog_id,
                rev,
                button,
                item,
                text,
            } => (
                "DialogResponse",
                self.dialog_response(from, event_id, dialog_id, rev, button, item, text),
            ),
            Inbound::DialogFormResponse {
                event_id,
                dialog_id,
                button,
                count,
                values,
            } => (
                "DialogFormResponse",
                self.dialog_form_response(from, event_id, dialog_id, button, count, values),
            ),
            Inbound::ViewStatus {
                event_id,
                view_id,
                status,
            } => ("ViewStatus", self.view_status(from, event_id, view_id, status)),
            Inbound::ViewAction {
                event_id,
                view_id,
                revision,
                action,
                count,
                fields,
            } => (
                "ViewAction",
                self.view_action(from, event_id, view_id, revision, action, count, fields),
            ),
            Inbound::AuthAssertion { .. } => (
                "AuthAssertion",
                Err(Dropped::ignored("only a connection in PreAuth signs in")),
            ),
            Inbound::OfferResponse {
                event_id,
                offer_id,
                accept,
            } => ("OfferResponse", self.offer_response(from, event_id, offer_id, accept)),
            Inbound::RedirectResponse {
                event_id,
                redirect_id,
                accept,
            } => (
                "RedirectResponse",
                self.redirect_response(from, event_id, redirect_id, accept),
            ),
            Inbound::PlayerWaypoint { event_id, active, pos } => {
                ("PlayerWaypoint", self.player_waypoint(from, event_id, active, pos))
            }
            Inbound::PlayerListShown { event_id, rows } => {
                ("PlayerListShown", self.player_list_shown(from, event_id, rows))
            }
            Inbound::WaterApplied { event_id, level_event } => {
                ("WaterApplied", self.water_applied(from, event_id, level_event))
            }
            Inbound::EntityEdit {
                event_id,
                action,
                kind,
                id,
                rev,
                pos,
                rot,
                ref points,
            } => (
                "EntityEdit",
                self.entity_edit(from, event_id, action, kind, id, rev, pos, rot, points),
            ),
            Inbound::StudioAction {
                event_id,
                action,
                rev,
                target,
                key,
                value,
                models,
                entities,
                pos,
                rot,
            } => (
                "StudioAction",
                self.studio_action(
                    from,
                    event_id,
                    StudioActionIn {
                        action,
                        rev,
                        target,
                        key,
                        value,
                        models,
                        entities,
                        pos,
                        rot,
                    },
                ),
            ),
            Inbound::EditCamera { seq, pos, front } => ("EditCamera", self.edit_camera(from, seq, pos, front)),
            Inbound::MenuInput {
                event_id,
                menu_id,
                action,
                item,
            } => ("MenuInput", self.menu_input(from, event_id, menu_id, action, item)),
            Inbound::DeathReport {
                event_id,
                weapon,
                anim_group,
                anim,
            } => (
                "DeathReport",
                self.death_report(from, event_id, weapon, anim_group, anim),
            ),
            Inbound::ClientAck { ack } => ("ClientAck", self.client_ack(from, ack)),
            Inbound::ClientPong { nonce } => ("ClientPong", self.client_pong(from, nonce)),
            Inbound::WeaponShot {
                order,
                weapon,
                start,
                end,
                props_rev,
                hit,
            } => (
                "WeaponShot",
                self.weapon_shot(from, order, weapon, start, end, props_rev, hit),
            ),
            Inbound::VehicleShot {
                order,
                vehicle_id,
                count,
                rays,
                props_rev,
            } => (
                "VehicleShot",
                self.vehicle_shot(from, order, vehicle_id, count, rays, props_rev),
            ),
            Inbound::ProjectileCreate {
                event_id,
                weapon,
                origin,
                velocity,
                forward,
                from_vehicle,
                target,
                seen_event,
            } => (
                "ProjectileCreate",
                self.projectile_create(
                    from,
                    event_id,
                    weapon,
                    origin,
                    velocity,
                    forward,
                    from_vehicle,
                    target,
                    seen_event,
                ),
            ),
            Inbound::SatchelDetonate { event_id } => ("SatchelDetonate", self.satchel_detonate(from, event_id)),
            Inbound::StealthKillRequest {
                event_id,
                target_id,
                target_token,
            } => (
                "StealthKillRequest",
                self.stealth_kill_request(from, event_id, target_id, target_token),
            ),
            Inbound::LethalDamageReport { event_id, report } => {
                ("LethalDamageReport", self.lethal_damage_report(from, event_id, report))
            }
            Inbound::DamageReport(body) => ("DamageReport", self.damage_report(from, body)),
            Inbound::ActorDamage {
                actor_id,
                shot_order,
                weapon,
                body_part,
                amount,
            } => (
                "ActorDamage",
                self.actor_damage(
                    from,
                    ActorDamageClaim {
                        actor: actor_id,
                        shot_order,
                        weapon: u32::from(weapon),
                        body_part: u32::from(body_part),
                        amount,
                    },
                ),
            ),
            Inbound::RespawnRequest => ("RespawnRequest", self.respawn_request(from)),
            Inbound::RequestSpawn => ("RequestSpawn", self.request_spawn(from)),
            Inbound::VehicleEnter {
                event_id,
                vehicle_id,
                seat,
            } => ("VehicleEnter", self.vehicle_enter(from, event_id, vehicle_id, seat)),
            Inbound::VehicleFrame { seq, vehicle_id, state } => {
                ("VehicleFrame", self.vehicle_frame(from, seq, vehicle_id, state))
            }
            Inbound::VehicleExit { event_id, vehicle_id } => {
                ("VehicleExit", self.vehicle_exit(from, event_id, vehicle_id))
            }
            Inbound::VehicleRemoteExit { event_id, vehicle_id } => (
                "VehicleRemoteExit",
                self.vehicle_remote_exit(from, event_id, vehicle_id),
            ),
            Inbound::VehicleRemoteEnter { event_id, vehicle_id } => (
                "VehicleRemoteEnter",
                self.vehicle_remote_enter(from, event_id, vehicle_id),
            ),
            Inbound::VehicleExplode {
                event_id,
                vehicle_id,
                epoch,
                cause,
                attacker,
            } => (
                "VehicleExplode",
                self.vehicle_explode(from, event_id, vehicle_id, epoch, cause, attacker),
            ),
            Inbound::VehicleDamage {
                event_id,
                vehicle_id,
                epoch,
                status,
                damage_rev,
            } => (
                "VehicleDamage",
                self.vehicle_damage(from, event_id, vehicle_id, epoch, status, damage_rev),
            ),
            Inbound::VehicleControl {
                event_id,
                vehicle_id,
                control,
                value,
            } => (
                "VehicleControl",
                self.vehicle_control(from, event_id, vehicle_id, control, value),
            ),
            Inbound::VehicleTow {
                event_id,
                trailer,
                tractor,
            } => ("VehicleTow", self.vehicle_tow(from, event_id, trailer, tractor)),
            Inbound::VehicleWinch {
                event_id,
                vehicle,
                heli,
            } => ("VehicleWinch", self.vehicle_winch(from, event_id, vehicle, heli)),
            Inbound::PickupTouch { event_id, pickup_id } => {
                ("PickupTouch", self.pickup_touch(from, event_id, pickup_id))
            }
        };
        handled.unwrap_or_else(|dropped| {
            dropped.log(kind, from, self.roster.id_at(from));
            vec![]
        })
    }

    // A connection in PreAuth (ADR 0052) has no player: only what keeps its link alive or ends it is taken, the rest is
    // dropped before it can observe or change anything.
    fn pending_packet(&mut self, packet: &Inbound, from: SocketAddr) -> (&'static str, Handled) {
        let alive = |session: &mut Self| {
            if session.roster.touch_pending(from) {
                Ok(vec![])
            } else {
                Err(Dropped::NoSession)
            }
        };
        match *packet {
            // The client's keepalive until it is spawned; no spawn is granted to a connection without a player.
            Inbound::RequestSpawn => ("RequestSpawn", alive(self)),
            // Its lane carries the auth resource's view (ADR 0055).
            Inbound::ClientAck { ack } => ("ClientAck", self.client_ack(from, ack)),
            Inbound::ViewStatus {
                event_id,
                view_id,
                status,
            } => ("ViewStatus", self.view_status(from, event_id, view_id, status)),
            Inbound::ViewAction {
                event_id,
                view_id,
                revision,
                action,
                count,
                fields,
            } => (
                "ViewAction",
                self.view_action(from, event_id, view_id, revision, action, count, fields),
            ),
            Inbound::AuthAssertion { event_id, len, ref jwt } => {
                ("AuthAssertion", self.auth_assertion(from, event_id, len, jwt))
            }
            Inbound::ClientPong { nonce } => (
                "ClientPong",
                match self.roster.pending_pong(from, nonce) {
                    None => Err(Dropped::NoSession),
                    Some(true) => Ok(vec![]),
                    Some(false) => Err(Dropped::ignored("not the last keepalive's nonce")),
                },
            ),
            _ => ("packet", Err(Dropped::ignored("from a connection in PreAuth"))),
        }
    }
}
