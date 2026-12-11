//! Which replacements, textures and effects of the game's models each player sees (ADR 0081, ADR 0107): a manifest
//! declares one for every player or for the players a script chooses, a script shows or hides it for one player, and each
//! client is sent the set of every run that replaces, retextures or puts an effect on a game model whenever its copy is
//! not the current one. A texture and an effect of the same game model's texture are one choice. See
//! docs/protocol/resources.md §ResourceLooks.

use super::*;
use crate::client_files::ClientResource;
use crate::protocol::{RESOURCE_LOOKS_BITS_LEN, RESOURCE_LOOKS_EFFECT_BITS_LEN};

/// A replacement or a texture of a game model, by the key that has one holder among the running resources (ADR 0092).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) enum LookKey {
    /// The replacement of a game model (ADR 0081).
    Replacement(u16),
    /// The texture of a game model, by its name (ADR 0082), with the image and the effect (ADR 0107) on it.
    Texture(u16, String),
}

/// The bits of one run's `ResourceLooks`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct LookBits {
    models: [u8; RESOURCE_LOOKS_BITS_LEN],
    textures: [u8; RESOURCE_LOOKS_BITS_LEN],
    effects: [u8; RESOURCE_LOOKS_EFFECT_BITS_LEN],
}

fn set_bit(bits: &mut [u8], i: usize) {
    bits[i / 8] |= 1 << (i % 8);
}

// Whether the run declares anything a player sees or not: a run without it is sent no `ResourceLooks`.
fn has_looks(res: &ClientResource) -> bool {
    !res.textures.is_empty()
        || res.models.iter().any(|m| m.replaces.is_some())
        || res.effects.iter().any(|e| e.target.is_some())
}

// What `choices` make of the run's replacements and textures, each shown by its declaration where no choice names it.
fn look_bits(res: &ClientResource, choices: &HashMap<LookKey, bool>) -> LookBits {
    let mut bits = LookBits {
        models: [0; RESOURCE_LOOKS_BITS_LEN],
        textures: [0; RESOURCE_LOOKS_BITS_LEN],
        effects: [0; RESOURCE_LOOKS_EFFECT_BITS_LEN],
    };
    for (i, m) in res.models.iter().enumerate() {
        if let Some(game) = m.replaces
            && choices.get(&LookKey::Replacement(game)).copied().unwrap_or(!m.chosen)
        {
            set_bit(&mut bits.models, i);
        }
    }
    for (i, t) in res.textures.iter().enumerate() {
        if choices
            .get(&LookKey::Texture(t.model, t.texture.clone()))
            .copied()
            .unwrap_or(!t.chosen)
        {
            set_bit(&mut bits.textures, i);
        }
    }
    for (i, e) in res.effects.iter().enumerate() {
        if let Some((model, texture)) = &e.target
            && choices
                .get(&LookKey::Texture(*model, texture.clone()))
                .copied()
                .unwrap_or(!e.chosen)
        {
            set_bit(&mut bits.effects, i);
        }
    }
    bits
}

impl Roster {
    // Whether a running resource declares `key`, and whether it shows it to every player until a script chooses: for a
    // texture, as its image says where one has an image, whichever resource declares its effect.
    fn look_declared(&self, key: &LookKey) -> Option<bool> {
        let runs = &self.client_resources;
        match key {
            LookKey::Replacement(game) => runs
                .iter()
                .find_map(|r| r.models.iter().find(|m| m.replaces == Some(*game)).map(|m| !m.chosen)),
            LookKey::Texture(model, texture) => runs
                .iter()
                .find_map(|r| {
                    r.textures
                        .iter()
                        .find(|t| t.model == *model && t.texture == *texture)
                        .map(|t| !t.chosen)
                })
                .or_else(|| {
                    runs.iter().find_map(|r| {
                        r.effects
                            .iter()
                            .find(|e| e.target.as_ref().is_some_and(|(m, t)| m == model && t == texture))
                            .map(|e| !e.chosen)
                    })
                }),
        }
    }

    /// Shows the replacement or texture `key` to player `id`, or hides it. None when the player is not found, Some(false)
    /// when no running resource declares `key`. A choice lasts until the player leaves or no running resource declares
    /// `key` any more.
    pub(crate) fn show_look(&mut self, id: u32, key: LookKey, shown: bool) -> Option<bool> {
        if self.look_declared(&key).is_none() {
            return self.clients.by_id(id).map(|_| false);
        }
        let (_, c) = self.clients.entry_by_id_mut(id)?;
        if c.look_choices.insert(key, shown) != Some(shown) {
            self.looks_changed = true;
        }
        Some(true)
    }

    /// Whether player `id` sees the replacement or texture `key`. None when the player is not found or no running
    /// resource declares `key`.
    pub(crate) fn look_shown(&self, id: u32, key: &LookKey) -> Option<bool> {
        let declared = self.look_declared(key)?;
        let c = self.clients.by_id(id)?;
        Some(c.look_choices.get(key).copied().unwrap_or(declared))
    }

    /// The run of `res` begins or a connection is told of the running runs: their sets go out on the next pass.
    pub(super) fn looks_to_send(&mut self) {
        self.looks_changed = true;
    }

    /// The choices of every player for what the stopped run `res` declares go with it, save those of a texture whose image
    /// or effect another running resource declares; every client's copy of its set goes too.
    pub(super) fn forget_looks(&mut self, res: &ClientResource) {
        let keys: HashSet<LookKey> = res
            .models
            .iter()
            .filter_map(|m| m.replaces.map(LookKey::Replacement))
            .chain(
                res.textures
                    .iter()
                    .map(|t| LookKey::Texture(t.model, t.texture.clone())),
            )
            .chain(
                res.effects
                    .iter()
                    .filter_map(|e| e.target.clone().map(|(m, t)| LookKey::Texture(m, t))),
            )
            .filter(|key| self.look_declared(key).is_none())
            .collect();
        for c in self.clients.values_mut() {
            c.look_choices.retain(|k, _| !keys.contains(k));
            c.sent_looks.remove(&res.name);
        }
    }

    /// Sends each client the set of every run that replaces or retextures whose copy it does not have. Critical: nothing
    /// repeats it, and a client shows nothing of a run until its set arrives.
    pub(super) fn reconcile_resource_looks(&mut self, now: Instant, out: &mut Vec<Send>) {
        if !std::mem::take(&mut self.looks_changed) {
            return;
        }
        let runs: Vec<&Arc<ClientResource>> = self.client_resources.iter().filter(|r| has_looks(r)).collect();
        for (&addr, c) in self.clients.iter_mut() {
            for res in &runs {
                let bits = look_bits(res, &c.look_choices);
                if c.sent_looks
                    .get(&res.name)
                    .is_some_and(|(generation, sent)| *generation == res.generation && *sent == bits)
                {
                    continue;
                }
                let pkt = c.reliable.enqueue_critical(now, |event_id| Outbound::ResourceLooks {
                    event_id,
                    name: views::name_field(&res.name),
                    generation: res.generation,
                    models: Box::new(bits.models),
                    textures: Box::new(bits.textures),
                    effects: Box::new(bits.effects),
                });
                match pkt {
                    Some(pkt) => {
                        c.sent_looks.insert(res.name.clone(), (res.generation, bits));
                        out.push(Send::one(addr, pkt));
                    }
                    None => {
                        warn!(from = %addr, "reliable lane overflowed - resource looks not queued, the link is torn down")
                    }
                }
            }
        }
    }
}
