//! The clothing of the player character (ADR 0086): each player's outfit, told to it and to the players it is shown to,
//! and the clothing items of the running resources with the numbers they hold. See docs/protocol/player.md
//! §PlayerClothes, docs/protocol/resources.md §ResourceClothes.

use super::*;
use crate::client_files::ClientResource;
use crate::clothing::Outfit;
use crate::protocol::{
    FIRST_RESOURCE_ITEM, MAX_RESOURCE_ITEMS, RESOURCE_CLOTHES_BODY_LEN, RESOURCE_CLOTHES_PER_PACKET,
    put_resource_clothing_entry,
};

/// A clothing item of a running resource and the number it holds.
pub(crate) struct ResourceItem {
    pub(crate) resource: String,
    pub(crate) name: String,
    pub(crate) number: u16,
    pub(crate) slot: u8,
}

/// A player or an actor by id, with the outfit it wears once the items of a resource going are taken off.
pub(crate) type Undressed = (u32, Outfit);

fn clothes_packet(id: u32, player_token: u32, items: Outfit, event_id: u32) -> Outbound {
    Outbound::PlayerClothes {
        id,
        player_token,
        event_id,
        items,
    }
}

impl Roster {
    /// The outfit of player `id`.
    pub(crate) fn clothes(&self, id: u32) -> Option<Outfit> {
        self.clients.by_id(id).map(|c| c.player.clothes)
    }

    /// Stores the outfit and sends it to the player, then to the players it is shown to. The stored state changes only
    /// once the owner's packet is queued, as a skin does; a viewer whose queue is full gets it from the next reconcile.
    pub(crate) fn set_clothes(&mut self, id: u32, outfit: Outfit) -> Result<Vec<Send>, ReliableSendError> {
        let now = self.now;
        let (&addr, c) = self
            .clients
            .entry_by_id_mut(id)
            .ok_or(ReliableSendError::PlayerNotFound)?;
        let token = c.conn.token;
        let pkt = c
            .reliable
            .enqueue(now, |event_id| clothes_packet(id, token, outfit, event_id))
            .ok_or(ReliableSendError::QueueFull)?;
        c.player.clothes = outfit;
        let mut out = vec![Send::one(addr, pkt)];
        out.extend(self.send_clothes_to_viewers(id));
        Ok(out)
    }

    /// Stores the outfit and sends it to the player on the critical lane edge: the item numbers of a resource that goes
    /// are freed right after, so the change must reach the player even over a full queue. The players it is shown to get
    /// it from `resend_outfits_with_items_critical`. Empty when the player is gone.
    pub(crate) fn set_clothes_critical(&mut self, id: u32, outfit: Outfit) -> Vec<Send> {
        let now = self.now;
        let Some((&addr, c)) = self.clients.entry_by_id_mut(id) else {
            return Vec::new();
        };
        let token = c.conn.token;
        c.player.clothes = outfit;
        c.reliable
            .enqueue_critical(now, |event_id| clothes_packet(id, token, outfit, event_id))
            .map(|pkt| Send::one(addr, pkt))
            .into_iter()
            .collect()
    }

    /// Sends a player's current outfit on the critical lane edge to each client whose copy of the player may still wear
    /// an item of the running resource `resource`: the outfit last queued to it holds one, and the player is shown to it
    /// or its hide still waits for room. Called before the resource's `ResourceRemove`, so no client keeps an item of the
    /// resource on a copy once its number is free.
    pub(crate) fn resend_outfits_with_items_critical(&mut self, resource: &str) -> Vec<Send> {
        let numbers: std::collections::HashSet<u16> = self
            .resource_items
            .iter()
            .filter(|i| i.resource == resource)
            .map(|i| i.number)
            .collect();
        if numbers.is_empty() {
            return Vec::new();
        }
        let now = self.now;
        let outfits: HashMap<u32, (u32, Outfit)> = self
            .clients
            .values()
            .map(|c| (c.player.id, (c.conn.token, c.player.clothes)))
            .collect();
        let mut out = Vec::new();
        for (&addr, viewer) in self.clients.iter_mut() {
            let p = &viewer.player;
            let stale: Vec<u32> = p
                .held_clothes
                .iter()
                .filter(|(_, held)| held.iter().any(|n| numbers.contains(n)))
                .map(|(&id, _)| id)
                .filter(|&id| {
                    p.streamed_players.contains(id)
                        || p.owed_stream_outs.contains(id)
                        || p.owed_occupied_hides.iter().any(|b| b.players.contains(&id))
                })
                .collect();
            for id in stale {
                let Some(&(token, outfit)) = outfits.get(&id) else {
                    continue;
                };
                let Some(pkt) = viewer
                    .reliable
                    .enqueue_critical(now, |event_id| clothes_packet(id, token, outfit, event_id))
                else {
                    continue;
                };
                viewer.player.held_clothes.insert(id, outfit);
                viewer.player.owed_clothes.remove(id);
                out.push(Send::one(addr, pkt));
            }
        }
        out
    }

    // Sends the subject's outfit to the players it is shown to. One whose queue is full gets it from the next reconcile.
    fn send_clothes_to_viewers(&mut self, id: u32) -> Vec<Send> {
        let now = self.now;
        let Some(c) = self.clients.by_id(id) else {
            return Vec::new();
        };
        let (token, outfit) = (c.conn.token, c.player.clothes);
        let mut out = Vec::new();
        for (&addr, viewer) in self.clients.iter_mut() {
            if viewer.player.id == id || !viewer.player.streamed_players.contains(id) {
                continue;
            }
            match viewer
                .reliable
                .enqueue(now, |event_id| clothes_packet(id, token, outfit, event_id))
            {
                Some(pkt) => {
                    viewer.player.owed_clothes.remove(id);
                    viewer.player.held_clothes.insert(id, outfit);
                    out.push(Send::one(addr, pkt));
                }
                None => {
                    viewer.player.owed_clothes.insert(id);
                    warn!(from = %addr, "reliable tx queue full - clothes delayed for this recipient");
                }
            }
        }
        out
    }

    /// The number clothing item `item` of the running resource `resource` holds.
    pub(crate) fn resource_item(&self, resource: &str, item: &str) -> Option<u16> {
        self.resource_items
            .iter()
            .find(|i| i.resource == resource && i.name == item)
            .map(|i| i.number)
    }

    /// The slot and the (resource, item) names of the running resource item that holds `number`.
    pub(crate) fn resource_item_entry(&self, number: u16) -> Option<(u8, &str, &str)> {
        self.resource_items
            .iter()
            .find(|i| i.number == number)
            .map(|i| (i.slot, i.resource.as_str(), i.name.as_str()))
    }

    // The numbers the items of `res` would take: those no other run holds, in order.
    pub(super) fn free_item_numbers(&self, res: &ClientResource) -> Vec<u16> {
        let held: std::collections::HashSet<u16> = self
            .resource_items
            .iter()
            .filter(|i| i.resource != res.name)
            .map(|i| i.number)
            .collect();
        (FIRST_RESOURCE_ITEM..FIRST_RESOURCE_ITEM + MAX_RESOURCE_ITEMS as u16)
            .filter(|n| !held.contains(n))
            .take(res.clothes.len())
            .collect()
    }

    // Gives the items of `res` the numbers `free_item_numbers` found.
    pub(super) fn number_resource_items(&mut self, res: &ClientResource) {
        let free = self.free_item_numbers(res);
        for (item, &number) in res.clothes.iter().zip(&free) {
            self.resource_items.push(ResourceItem {
                resource: res.name.clone(),
                name: item.name.clone(),
                number,
                slot: item.slot,
            });
        }
    }

    pub(super) fn release_resource_items(&mut self, resource: &str) {
        self.resource_items.retain(|i| i.resource != resource);
    }

    // The run's `ResourceClothes` packets, after its textures: none for a run without clothing items.
    pub(super) fn clothes_packets(&self, res: &ClientResource) -> Vec<(u16, u8, Box<[u8; RESOURCE_CLOTHES_BODY_LEN]>)> {
        res.clothes
            .chunks(RESOURCE_CLOTHES_PER_PACKET)
            .enumerate()
            .map(|(i, items)| {
                let mut body = Vec::with_capacity(RESOURCE_CLOTHES_BODY_LEN);
                for item in items {
                    let number = self.resource_item(&res.name, &item.name).expect("numbered when added");
                    put_resource_clothing_entry(&mut body, number, item.slot, item.file);
                }
                let mut entries = Box::new([0u8; RESOURCE_CLOTHES_BODY_LEN]);
                entries[..body.len()].copy_from_slice(&body);
                // <= MAX_RESOURCE_ITEMS, checked by the manifest.
                ((i * RESOURCE_CLOTHES_PER_PACKET) as u16, items.len() as u8, entries)
            })
            .collect()
    }

    pub(super) fn enqueue_clothes(
        c: &mut Client,
        addr: SocketAddr,
        res: &ClientResource,
        parts: &[(u16, u8, Box<[u8; RESOURCE_CLOTHES_BODY_LEN]>)],
        now: Instant,
        out: &mut Vec<Send>,
    ) {
        for (first, count, entries) in parts {
            let pkt = c.reliable.enqueue_critical(now, |event_id| Outbound::ResourceClothes {
                event_id,
                name: super::views::name_field(&res.name),
                generation: res.generation,
                total: res.clothes.len() as u16,
                first: *first,
                count: *count,
                entries: entries.clone(),
            });
            out.extend(pkt.map(|p| Send::one(addr, p)));
        }
    }

    /// The players and the actors that wear an item of the running resource `resource`, each with the outfit it wears
    /// once the slots of those items hold their defaults.
    pub(crate) fn wearers_of_resource_items(&self, resource: &str) -> (Vec<Undressed>, Vec<Undressed>) {
        let numbers: Vec<u16> = self
            .resource_items
            .iter()
            .filter(|i| i.resource == resource)
            .map(|i| i.number)
            .collect();
        let undress = |outfit: Outfit| {
            let mut changed = false;
            let mut after = outfit;
            for (slot, item) in after.iter_mut().enumerate() {
                if numbers.contains(item) {
                    *item = crate::clothing::default_item(slot as u8);
                    changed = true;
                }
            }
            changed.then_some(after)
        };
        let players = self
            .clients
            .values()
            .filter_map(|c| undress(c.player.clothes).map(|o| (c.player.id, o)))
            .collect();
        let actors = self
            .actors
            .all_clothes()
            .into_iter()
            .filter_map(|(id, outfit)| undress(outfit).map(|o| (id, o)))
            .collect();
        (players, actors)
    }
}
