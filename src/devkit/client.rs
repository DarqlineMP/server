//! A virtual game client: the packets a player's game sends, and what it keeps of the server's packets to send them
//! right (its spawn, position and vitals, the actions and pickups it was shown) and to report what it was told.

use std::collections::BTreeMap;
use std::net::SocketAddr;

use crate::protocol::{
    CHAT_LEN, DEFAULT_DEATH_POSE, DamageReportBody, Frame, HelloCredential, Inbound, NAME_LEN, Outbound,
    PROTOCOL_VERSION,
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

    /// Takes one packet the server sent to this client. A reliable event is taken once and in order (the packets of
    /// one bundle share its id); a repeat is dropped, as the game drops it.
    pub(super) fn receive(&mut self, packet: &Outbound) {
        if let Some(event_id) = packet.event_id() {
            if event_id == self.taken + 1 {
                self.taken = event_id;
                self.open_bundle = Some(event_id);
            } else if self.open_bundle != Some(event_id) {
                return;
            }
        }
        self.apply(packet);
    }

    fn apply(&mut self, packet: &Outbound) {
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

    /// The connection ended for `reason`; the first reason stays.
    pub(super) fn close(&mut self, reason: String) {
        self.closed.get_or_insert(reason);
    }
}
