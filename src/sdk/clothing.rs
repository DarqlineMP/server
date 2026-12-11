//! Clothing of the player character (ADR 0086): what players and actors wear, by body slot.

use crate::clothing::{Outfit, SLOT_NAMES, default_item, game_item, game_item_entry, slot_number};
use crate::ids::{ActorId, PlayerId};
use crate::send::Send;

use super::ServerApi;
use super::error::ApiError;

impl ServerApi<'_> {
    // The number and the slot of item `item`: a game item by its name, a running resource's as `<resource>.<item>`.
    fn clothing_item(&self, item: &str) -> Result<(u16, u8), ApiError> {
        let found = match item.split_once('.') {
            Some((resource, name)) => self
                .roster
                .resource_item(resource, name)
                .and_then(|n| self.roster.resource_item_entry(n).map(|(slot, _, _)| (n, slot))),
            None => game_item(item).and_then(|n| game_item_entry(n).map(|(_, slot)| (n, slot))),
        };
        found.ok_or(ApiError::UnknownClothingItem)
    }

    fn clothing_slot(slot: &str) -> Result<u8, ApiError> {
        slot_number(slot).ok_or(ApiError::UnknownClothingSlot)
    }

    // An outfit as Lua reads it: the name of each slot's item, by slot name, without the empty slots.
    fn outfit_names(&self, outfit: &Outfit) -> Vec<(&'static str, String)> {
        outfit
            .iter()
            .enumerate()
            .filter(|&(_, &item)| item != 0)
            .filter_map(|(slot, &item)| {
                let name = match game_item_entry(item) {
                    Some((name, _)) => name.to_string(),
                    None => {
                        let (_, resource, name) = self.roster.resource_item_entry(item)?;
                        format!("{resource}.{name}")
                    }
                };
                Some((SLOT_NAMES[slot], name))
            })
            .collect()
    }

    /// Puts `item` on the player in its slot, replacing what the slot held. The player sees it while its skin is 0.
    pub fn wear_clothes(&mut self, id: PlayerId, item: &str) -> Result<Vec<Send>, ApiError> {
        let (number, slot) = self.clothing_item(item)?;
        let mut outfit = self.roster.clothes(id.0).ok_or(ApiError::PlayerNotFound(id))?;
        outfit[usize::from(slot)] = number;
        self.roster.set_clothes(id.0, outfit).map_err(ApiError::reliable(id))
    }

    /// Gives the player's `slot` its default: the default outfit's item for the torso, hair, legs and shoes, nothing for
    /// the others.
    pub fn remove_clothes(&mut self, id: PlayerId, slot: &str) -> Result<Vec<Send>, ApiError> {
        let slot = Self::clothing_slot(slot)?;
        let mut outfit = self.roster.clothes(id.0).ok_or(ApiError::PlayerNotFound(id))?;
        outfit[usize::from(slot)] = default_item(slot);
        self.roster.set_clothes(id.0, outfit).map_err(ApiError::reliable(id))
    }

    /// The player's items by slot name; empty slots are left out.
    pub fn clothes(&self, id: PlayerId) -> Option<Vec<(&'static str, String)>> {
        self.roster.clothes(id.0).map(|outfit| self.outfit_names(&outfit))
    }

    /// `wear_clothes` for an actor.
    pub fn wear_actor_clothes(&mut self, id: ActorId, item: &str) -> Result<Vec<Send>, ApiError> {
        let (number, slot) = self.clothing_item(item)?;
        self.roster
            .edit_actor(id.0, |spec| spec.clothes[usize::from(slot)] = number)
            .ok_or(ApiError::ActorNotFound(id))
    }

    /// `remove_clothes` for an actor.
    pub fn remove_actor_clothes(&mut self, id: ActorId, slot: &str) -> Result<Vec<Send>, ApiError> {
        let slot = Self::clothing_slot(slot)?;
        self.roster
            .edit_actor(id.0, |spec| spec.clothes[usize::from(slot)] = default_item(slot))
            .ok_or(ApiError::ActorNotFound(id))
    }

    /// `clothes` for an actor.
    pub fn actor_clothes(&self, id: ActorId) -> Option<Vec<(&'static str, String)>> {
        self.roster
            .actor_spec(id.0)
            .map(|spec| self.outfit_names(&spec.clothes))
    }
}
