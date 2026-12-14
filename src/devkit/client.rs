//! A virtual game client: the packets a player's game sends, and what it keeps of the server's packets to send them
//! right (its spawn, position and vitals, the actions, pickups, view and offer it was shown) and to report what it was
//! told.

use std::collections::BTreeMap;
use std::net::SocketAddr;
use std::time::{Duration, Instant};

use crate::protocol::{
    CHAT_LEN, DAMAGE_ATTACKER_PLAYER, DEFAULT_DEATH_POSE, DamageReportBody, Frame, HelloCredential, Inbound,
    MAX_VIEW_FIELDS, MAX_VIEW_TEXT_LEN, NAME_LEN, Outbound, PROTOCOL_VERSION, VIEW_DATA_LEN, VIEW_FIELDS_LEN,
    VIEW_NAME_LEN, VIEW_STATUS_READY, ViewFieldValue, put_view_field, view_name_str_ok,
};
use crate::sdk::PlayerId;

/// The health a spawn gives, as the game sets it.
const SPAWN_HEALTH: f32 = 100.0;
/// The body part of a melee hit to the torso.
const TORSO: u32 = 3;
/// Bare fists.
const UNARMED: u32 = 0;

/// A line the player was shown: a server message, or a player's chat line with the sender's name.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Message {
    pub text: String,
    pub from: Option<String>,
}

/// A pickup the player was shown.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct ShownPickup {
    pub model: u32,
    pub pos: [f32; 3],
}

/// The view the player has open. Its page loads at once: there is no browser, so the client reports it ready as soon as
/// it opens and keeps the latest complete snapshot of each topic, as a page would get them.
pub(super) struct OpenView {
    pub id: u32,
    pub resource: String,
    pub entry: String,
    /// The JSON of the latest complete snapshot of each topic.
    pub topics: BTreeMap<String, String>,
    /// The revision of the latest complete snapshot of any topic: the one the page's actions carry.
    pub revision: u32,
    // The client has reported the page loaded.
    reported: bool,
    // A snapshot still arriving in parts, by topic.
    partial: BTreeMap<String, Assembly>,
}

// The parts of one topic's snapshot so far.
struct Assembly {
    revision: u32,
    parts: u8,
    next: u8,
    json: Vec<u8>,
}

/// The offer card on the player's screen.
pub(super) struct ShownOffer {
    pub id: u32,
    pub title: String,
    pub text: String,
    pub accept: String,
    pub decline: String,
    // The card's own end, by the time it arrived: the game stops drawing it and takes no answer from then on.
    until: Instant,
}

pub(super) struct Client {
    pub addr: SocketAddr,
    pub name: String,
    /// The player's id, once the server answered the hello.
    pub id: Option<PlayerId>,
    /// Why the connection ended; None while it is open.
    pub closed: Option<String>,
    /// The connect spawn was granted.
    pub spawned: bool,
    /// What the next `PlayerSync` reports.
    pub frame: Frame,
    pub messages: Vec<Message>,
    /// Declared input actions: name to id.
    pub actions: BTreeMap<String, u32>,
    pub pickups: BTreeMap<u32, ShownPickup>,
    /// The generation token of each other player shown to this one, by id.
    pub tokens: BTreeMap<u32, u32>,
    pub view: Option<OpenView>,
    offer: Option<ShownOffer>,
    // The client's reliable C->S lane: the next event id.
    next_event: u32,
    // The server's reliable S->C lane: the last event taken in order, the last one acked, and the event whose bundle the
    // current delivery is in.
    taken: u32,
    acked: u32,
    open_bundle: Option<u32>,
    seq: u32,
    damage_seq: u32,
}

/// A wire text field of `N` bytes holding `text`; None when it does not fit.
pub(super) fn field<const N: usize>(text: &str) -> Option<[u8; N]> {
    let mut out = [0u8; N];
    out.get_mut(..text.len())?.copy_from_slice(text.as_bytes());
    Some(out)
}

/// The text of a zero-padded wire field.
pub(super) fn text_of(bytes: &[u8]) -> String {
    let end = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
    String::from_utf8_lossy(&bytes[..end]).into_owned()
}

impl Client {
    pub(super) fn new(addr: SocketAddr, name: &str) -> Client {
        Client {
            addr,
            name: name.to_string(),
            id: None,
            closed: None,
            spawned: false,
            frame: Frame {
                hp: SPAWN_HEALTH,
                ..Frame::default()
            },
            messages: Vec::new(),
            actions: BTreeMap::new(),
            pickups: BTreeMap::new(),
            tokens: BTreeMap::new(),
            view: None,
            offer: None,
            next_event: 1,
            taken: 0,
            acked: 0,
            open_bundle: None,
            seq: 0,
            damage_seq: 0,
        }
    }

    /// The `ClientHello` of a guest without a password; None for a name over the wire field.
    pub(super) fn hello(&self) -> Option<Inbound> {
        Some(Inbound::ClientHello {
            version: PROTOCOL_VERSION,
            name: field::<NAME_LEN>(&self.name)?,
            password_proof: [0; 32],
            credential: HelloCredential::NONE,
        })
    }

    pub(super) fn is_open(&self) -> bool {
        self.closed.is_none() && self.id.is_some()
    }

    fn event(&mut self) -> u32 {
        let id = self.next_event;
        self.next_event += 1;
        id
    }

    /// A chat line; None when it is over the wire field.
    pub(super) fn chat(&mut self, text: &str) -> Option<Inbound> {
        let text = field::<CHAT_LEN>(text)?;
        Some(Inbound::ClientChat {
            event_id: self.event(),
            text,
        })
    }

    /// A command typed without its slash; None when it is over the wire field.
    pub(super) fn command(&mut self, text: &str) -> Option<Inbound> {
        let text = field::<CHAT_LEN>(text)?;
        Some(Inbound::ClientCommand {
            event_id: self.event(),
            text,
        })
    }

    pub(super) fn action(&mut self, action_id: u32, pressed: bool) -> Inbound {
        Inbound::ActionInput {
            event_id: self.event(),
            action_id,
            pressed,
        }
    }

    /// An action of the open view at the revision of its latest snapshot, with `fields` as (name, value). Fails with the
    /// reason when no view is open or the action does not fit the wire, which the game checks before it sends one.
    pub(super) fn view_action(&mut self, name: &str, fields: &[(String, ViewFieldValue)]) -> Result<Inbound, String> {
        let view = self.view.as_ref().ok_or("no view is open")?;
        let (view_id, revision) = (view.id, view.revision);
        if !view_name_str_ok(name) {
            return Err(format!(
                "the action name '{name}' is not 1 to 31 bytes of a-z, 0-9 and _"
            ));
        }
        let action = field::<VIEW_NAME_LEN>(name).ok_or("the action name is too long")?;
        if fields.len() > MAX_VIEW_FIELDS {
            return Err(format!("an action takes at most {MAX_VIEW_FIELDS} fields"));
        }
        let mut bytes = Vec::new();
        for (field_name, value) in fields {
            if !view_name_str_ok(field_name) {
                return Err(format!(
                    "the field name '{field_name}' is not 1 to 31 bytes of a-z, 0-9 and _"
                ));
            }
            match value {
                ViewFieldValue::Number(n) if !n.is_finite() => {
                    return Err(format!("field '{field_name}' is not a finite number"));
                }
                ViewFieldValue::String(s) if s.len() > MAX_VIEW_TEXT_LEN => {
                    return Err(format!("field '{field_name}' is over {MAX_VIEW_TEXT_LEN} bytes"));
                }
                _ => {}
            }
            put_view_field(&mut bytes, field_name, *value);
        }
        let mut buffer = [0u8; VIEW_FIELDS_LEN];
        buffer
            .get_mut(..bytes.len())
            .ok_or("the action's fields are too long")?
            .copy_from_slice(&bytes);
        Ok(Inbound::ViewAction {
            event_id: self.event(),
            view_id,
            revision,
            action,
            count: fields.len() as u8,
            fields: buffer,
        })
    }

    /// The offer card on the screen at `now`.
    pub(super) fn shown_offer(&self, now: Instant) -> Option<&ShownOffer> {
        self.offer.as_ref().filter(|offer| now < offer.until)
    }

    /// The answer at `now` to the offer on the screen, which the card then leaves; None when no offer is shown.
    pub(super) fn answer_offer(&mut self, accept: bool, now: Instant) -> Option<Inbound> {
        let offer = self.offer.take_if(|offer| now < offer.until)?;
        Some(Inbound::OfferResponse {
            event_id: self.event(),
            offer_id: offer.id,
            accept: u8::from(accept),
        })
    }

    pub(super) fn pickup_touch(&mut self, pickup_id: u32) -> Inbound {
        Inbound::PickupTouch {
            event_id: self.event(),
            pickup_id,
        }
    }

    /// The report of a lethal punch by `killer` (id, token), which the game sends ahead of the death.
    pub(super) fn lethal_punch(&mut self, killer: (u32, u32)) -> Inbound {
        self.damage_seq += 1;
        self.frame.damage_seq = self.damage_seq;
        let (hp, armor) = (self.frame.hp.max(0.0), self.frame.armor.max(0.0));
        Inbound::LethalDamageReport {
            event_id: self.event(),
            report: DamageReportBody {
                damage_seq: self.damage_seq,
                attacker_id: killer.0,
                attacker_token: killer.1,
                shot_order: 0,
                weapon: UNARMED,
                body_part: TORSO,
                requested_damage: hp + armor,
                applied_hp_delta: -hp,
                applied_armor_delta: -armor,
                hp_after: 0.0,
                armor_after: 0.0,
                vital_rev: self.frame.vital_rev,
                attacker_kind: DAMAGE_ATTACKER_PLAYER,
            },
        }
    }

    /// The death report; from here the client's frames report a dead body.
    pub(super) fn death(&mut self) -> Inbound {
        self.frame.alive = false;
        self.frame.hp = 0.0;
        self.frame.armor = 0.0;
        self.frame.vel = [0.0; 3];
        let (weapon, anim_group, anim) = DEFAULT_DEATH_POSE;
        Inbound::DeathReport {
            event_id: self.event(),
            weapon,
            anim_group,
            anim,
        }
    }

    pub(super) fn sync(&mut self) -> Inbound {
        self.seq += 1;
        Inbound::PlayerSync {
            seq: self.seq,
            frame: self.frame,
        }
    }

    /// What the game sends on its own in a slice of time: the ack of the server's events, then its spawn request until
    /// the spawn is granted, or its frame and, while dead, its respawn request.
    pub(super) fn periodic(&mut self) -> Vec<Inbound> {
        if !self.is_open() {
            return Vec::new();
        }
        let mut out = Vec::new();
        if self.taken > self.acked {
            self.acked = self.taken;
            out.push(Inbound::ClientAck { ack: self.taken });
        }
        // Only the open view's page loads: a view replaced or closed before it gets no report.
        let loaded = self.view.as_mut().filter(|v| !v.reported).map(|v| {
            v.reported = true;
            v.id
        });
        if let Some(view_id) = loaded {
            let event_id = self.event();
            out.push(Inbound::ViewStatus {
                event_id,
                view_id,
                status: VIEW_STATUS_READY,
            });
        }
        if !self.spawned {
            out.push(Inbound::RequestSpawn);
            return out;
        }
        // The server set no health left: the game kills the body and reports the death.
        if self.frame.alive && self.frame.hp <= 0.0 {
            out.push(self.death());
        }
        out.push(self.sync());
        if !self.frame.alive {
            out.push(Inbound::RespawnRequest);
        }
        out
    }

    /// A new hand-off of the server's packets: no bundle of an earlier one continues in it.
    pub(super) fn begin_delivery(&mut self) {
        self.open_bundle = None;
    }

    /// Takes one packet the server sent to this client, arriving at `now`. A reliable event is taken once and in order
    /// (the packets of one bundle share its id); a repeat is dropped, as the game drops it.
    pub(super) fn receive(&mut self, packet: &Outbound, now: Instant) {
        if let Some(event_id) = packet.event_id() {
            if event_id == self.taken + 1 {
                self.taken = event_id;
                self.open_bundle = Some(event_id);
            } else if self.open_bundle != Some(event_id) {
                return;
            }
        }
        self.apply(packet, now);
    }

    fn apply(&mut self, packet: &Outbound, now: Instant) {
        match packet {
            Outbound::ServerHello { id, .. } => self.id = Some(PlayerId(*id)),
            Outbound::ConnectReject { text, .. } => self.close(text_of(text)),
            Outbound::KickNotify { reason } => self.close(text_of(reason)),
            Outbound::SpawnPlayer { spawn, .. } => {
                self.spawned = true;
                self.revive(*spawn);
            }
            Outbound::RespawnPlayer { spawn, .. } => self.revive(*spawn),
            Outbound::TeleportPlayer { pos, .. } => {
                self.frame.pos = *pos;
                self.frame.vel = [0.0; 3];
            }
            Outbound::SetHealth { value, rev, .. } => {
                self.frame.hp = *value;
                self.frame.vital_rev = *rev;
            }
            Outbound::SetArmor { value, rev, .. } => {
                self.frame.armor = *value;
                self.frame.vital_rev = *rev;
            }
            Outbound::GiveHealth { amount, max, rev, .. } => {
                if self.frame.hp < *max {
                    self.frame.hp = (self.frame.hp + amount).min(*max);
                }
                self.frame.vital_rev = *rev;
            }
            Outbound::GiveArmor { amount, max, rev, .. } => {
                if self.frame.armor < *max {
                    self.frame.armor = (self.frame.armor + amount).min(*max);
                }
                self.frame.vital_rev = *rev;
            }
            Outbound::ServerMessage { text, .. } => self.messages.push(Message {
                text: text_of(&text[..]),
                from: None,
            }),
            Outbound::ChatMessage { name, text, .. } => self.messages.push(Message {
                text: text_of(&text[..]),
                from: Some(text_of(name)),
            }),
            Outbound::ActionDeclare { action_id, name, .. } => {
                self.actions.insert(text_of(name), *action_id);
            }
            Outbound::ActionRemove { action_id, .. } => self.actions.retain(|_, id| id != action_id),
            Outbound::PickupSync {
                pickup_id,
                active,
                model,
                pos,
                ..
            } => {
                if *active {
                    self.pickups.insert(
                        *pickup_id,
                        ShownPickup {
                            model: *model,
                            pos: *pos,
                        },
                    );
                } else {
                    self.pickups.remove(pickup_id);
                }
            }
            Outbound::RemotePlayerSync { id, player_token, .. } => {
                self.tokens.insert(*id, *player_token);
            }
            Outbound::PlayerLeave { id, .. } => {
                self.tokens.remove(id);
            }
            Outbound::ViewOpen {
                view_id, name, entry, ..
            } => {
                self.view = Some(OpenView {
                    id: *view_id,
                    resource: text_of(name),
                    entry: text_of(entry),
                    topics: BTreeMap::new(),
                    revision: 0,
                    reported: false,
                    partial: BTreeMap::new(),
                });
            }
            Outbound::ViewClose { view_id, .. } if self.view.as_ref().is_some_and(|v| v.id == *view_id) => {
                self.view = None;
            }
            Outbound::ViewData {
                view_id,
                revision,
                topic,
                part,
                parts,
                len,
                data,
                ..
            } => {
                if let Some(view) = self.view.as_mut().filter(|v| v.id == *view_id) {
                    view.take_part(
                        text_of(topic),
                        *revision,
                        *part,
                        *parts,
                        &data[..usize::from(*len).min(VIEW_DATA_LEN)],
                    );
                }
            }
            Outbound::OfferShow {
                offer_id,
                remaining_ms,
                title,
                text,
                accept,
                decline,
                ..
            } => {
                self.offer = Some(ShownOffer {
                    id: *offer_id,
                    title: text_of(title),
                    text: text_of(&text[..]),
                    accept: text_of(accept),
                    decline: text_of(decline),
                    until: now + Duration::from_millis(u64::from(*remaining_ms)),
                });
            }
            Outbound::OfferHide { offer_id, .. } if self.offer.as_ref().is_some_and(|o| o.id == *offer_id) => {
                self.offer = None;
            }
            _ => {}
        }
    }

    fn revive(&mut self, at: [f32; 3]) {
        self.frame.pos = at;
        self.frame.vel = [0.0; 3];
        self.frame.alive = true;
        self.frame.hp = SPAWN_HEALTH;
        self.frame.armor = 0.0;
    }

    /// The connection ended for `reason`; the first reason stays. The game takes its view and offer card down with it.
    pub(super) fn close(&mut self, reason: String) {
        self.closed.get_or_insert(reason);
        self.view = None;
        self.offer = None;
    }
}

impl OpenView {
    // Part `part` of `parts` of the snapshot of `topic` at `revision`. A part 0 starts the snapshot over, the last one
    // completes it, and a part out of order drops the assembly: the latest complete snapshot stays.
    fn take_part(&mut self, topic: String, revision: u32, part: u8, parts: u8, bytes: &[u8]) {
        if part == 0 {
            let assembly = Assembly {
                revision,
                parts,
                next: 0,
                json: Vec::new(),
            };
            self.partial.insert(topic.clone(), assembly);
        }
        let complete = match self.partial.get_mut(&topic) {
            Some(a) if a.revision == revision && a.parts == parts && a.next == part => {
                a.json.extend_from_slice(bytes);
                a.next += 1;
                a.next == parts
            }
            _ => {
                self.partial.remove(&topic);
                return;
            }
        };
        if complete && let Some(assembly) = self.partial.remove(&topic) {
            self.topics
                .insert(topic, String::from_utf8_lossy(&assembly.json).into_owned());
            self.revision = self.revision.max(revision);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn view() -> OpenView {
        OpenView {
            id: 1,
            resource: "probe".to_string(),
            entry: "ui/index.html".to_string(),
            topics: BTreeMap::new(),
            revision: 0,
            reported: true,
            partial: BTreeMap::new(),
        }
    }

    #[test]
    fn a_snapshot_assembles_its_parts_in_order() {
        let mut v = view();
        v.take_part("state".to_string(), 2, 0, 3, b"{\"a\":");
        v.take_part("state".to_string(), 2, 1, 3, b"[1,");
        assert!(v.topics.is_empty(), "an incomplete snapshot is not shown");
        v.take_part("state".to_string(), 2, 2, 3, b"2]}");
        assert_eq!(v.topics["state"], "{\"a\":[1,2]}");
        assert_eq!(v.revision, 2);
    }

    #[test]
    fn a_part_out_of_order_drops_the_assembly_and_keeps_the_last_snapshot() {
        let mut v = view();
        v.take_part("state".to_string(), 1, 0, 1, b"{}");
        v.take_part("state".to_string(), 2, 0, 3, b"{\"a\":");
        v.take_part("state".to_string(), 2, 2, 3, b"2]}");
        v.take_part("state".to_string(), 2, 1, 3, b"[1,");
        assert_eq!((v.topics["state"].as_str(), v.revision), ("{}", 1), "a skipped part");
        v.take_part("state".to_string(), 3, 0, 2, b"{\"a\":");
        v.take_part("state".to_string(), 3, 1, 3, b"1}");
        assert_eq!(
            (v.topics["state"].as_str(), v.revision),
            ("{}", 1),
            "another part count"
        );
        v.take_part("state".to_string(), 4, 0, 2, b"{\"a\":");
        v.take_part("state".to_string(), 5, 1, 2, b"1}");
        assert_eq!((v.topics["state"].as_str(), v.revision), ("{}", 1), "another revision");
    }
}
