//! Animation blocks of the running resources and the clips of the game a player or an actor plays a resource's clip in
//! place of (ADR 0088): the blocks with the numbers they hold, told to clients with each start, and each player's and
//! actor's set of replacements, told to every client it is shown to whenever the client's copy is not the current one.
//! See docs/protocol/resources.md §ResourceAnimations, docs/protocol/world.md §AnimationReplacements.

use super::*;
use crate::client_files::ClientResource;
use crate::protocol::{
    ANIMATION_REPLACEMENTS_BODY_LEN, ENTITY_ACTOR, ENTITY_PLAYER, MAX_RESOURCE_ANIMATION_BLOCKS,
    MAX_RUNNING_ANIMATION_CLIPS, RESOURCE_ANIMATIONS_BODY_LEN, padded_text, put_animation_replacement_entry,
    put_resource_animation_entry,
};

/// An animation block of a running resource, the number it holds and its clips in the file's order.
pub(crate) struct ResourceAnimationBlock {
    pub(crate) resource: String,
    pub(crate) name: String,
    pub(crate) number: u16,
    pub(crate) clips: Vec<String>,
}

/// A clip of the game a player or an actor plays a clip of a resource block in place of: the game's block and clip as
/// the script named them, the block's number and the clip's index in it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct AnimationReplacement {
    pub(crate) lib: String,
    pub(crate) name: String,
    pub(crate) block: u16,
    pub(crate) clip: u16,
}

/// The replacements of one player or actor, for the player's connection generation (0 for an actor); `rev` is unique to
/// this set.
#[derive(Debug, Clone)]
pub(crate) struct ReplacementSet {
    token: u32,
    rev: u32,
    entries: Vec<AnimationReplacement>,
}

fn replacements_packet(key: EntityKey, token: u32, entries: &[AnimationReplacement], event_id: u32) -> Outbound {
    let (kind, id) = match key {
        EntityKey::Actor(id) => (ENTITY_ACTOR, id),
        EntityKey::Player(id) | EntityKey::Vehicle(id) | EntityKey::Object(id) => (ENTITY_PLAYER, id),
    };
    let mut body = Vec::with_capacity(ANIMATION_REPLACEMENTS_BODY_LEN);
    for e in entries {
        put_animation_replacement_entry(&mut body, &e.lib, &e.name, e.block, e.clip);
    }
    let mut out = Box::new([0u8; ANIMATION_REPLACEMENTS_BODY_LEN]);
    out[..body.len()].copy_from_slice(&body);
    Outbound::AnimationReplacements {
        event_id,
        kind,
        id,
        player_token: token,
        // <= MAX_ANIMATION_REPLACEMENTS, checked by the facade.
        count: entries.len() as u8,
        entries: out,
    }
}

// Whether a library field names a block of `resource`: `<resource>.<block>`, letter case ignored.
fn names_block_of(lib: &[u8; ANIM_NAME_LEN], resource: &str) -> bool {
    padded_text(lib)
        .and_then(|lib| lib.split_once('.'))
        .is_some_and(|(r, _)| r.eq_ignore_ascii_case(resource))
}

impl Roster {
    /// The connection generation of player `key`, 0 for an actor; None when the player or actor is gone or `key` is a
    /// vehicle.
    fn replacement_owner(&self, key: EntityKey) -> Option<u32> {
        match key {
            EntityKey::Player(id) => self.clients.by_id(id).map(|c| c.conn.token),
            EntityKey::Actor(id) => self.actors.spec(id).map(|_| 0),
            EntityKey::Vehicle(_) | EntityKey::Object(_) => None,
        }
    }

    /// The block number and clip index of `<resource>.<block>` `lib` and clip `clip`, letter case ignored; None when no
    /// running resource has that block or the block has no such clip.
    pub(crate) fn resource_clip(&self, lib: &str, clip: &str) -> Option<(u16, u16)> {
        let (resource, block) = lib.split_once('.')?;
        let b = self
            .resource_anim_blocks
            .iter()
            .find(|b| b.resource.eq_ignore_ascii_case(resource) && b.name.eq_ignore_ascii_case(block))?;
        let index = b.clips.iter().position(|c| c.eq_ignore_ascii_case(clip))?;
        // < MAX_ANIMATION_BLOCK_CLIPS, checked when the block was read.
        Some((b.number, index as u16))
    }

    /// `<resource>.<block>/<clip>` of clip `clip` of the block that holds number `block`.
    pub(crate) fn resource_clip_name(&self, block: u16, clip: u16) -> Option<String> {
        let b = self.resource_anim_blocks.iter().find(|b| b.number == block)?;
        let clip = b.clips.get(usize::from(clip))?;
        Some(format!("{}.{}/{clip}", b.resource, b.name))
    }

    /// The replacements of player or actor `key`; empty for none.
    pub(crate) fn animation_replacements(&self, key: EntityKey) -> &[AnimationReplacement] {
        match self.anim_replacements.get(&key) {
            Some(set) if self.replacement_owner(key) == Some(set.token) => &set.entries,
            _ => &[],
        }
    }

    /// Gives player or actor `key` the replacements `entries`, empty for none; the clients it is shown to get them from
    /// the next streaming pass. False when it is gone.
    pub(crate) fn set_animation_replacements(&mut self, key: EntityKey, entries: Vec<AnimationReplacement>) -> bool {
        let Some(token) = self.replacement_owner(key) else {
            return false;
        };
        if entries.is_empty() {
            self.anim_replacements.remove(&key);
        } else {
            self.replacement_rev = self.replacement_rev.wrapping_add(1).max(1);
            self.anim_replacements.insert(
                key,
                ReplacementSet {
                    token,
                    rev: self.replacement_rev,
                    entries,
                },
            );
        }
        true
    }

    /// Stops what the blocks of the running resource `resource` play (ADR 0088): the animation of every player and actor
    /// that plays one of its clips, and every replacement by one of them.
    pub(super) fn stop_animations_of_resource(&mut self, resource: &str) -> Vec<Send> {
        let numbers: HashSet<u16> = self
            .resource_anim_blocks
            .iter()
            .filter(|b| b.resource == resource)
            .map(|b| b.number)
            .collect();
        if numbers.is_empty() {
            return Vec::new();
        }
        let mut out = Vec::new();
        let players: Vec<u32> = self
            .clients
            .values()
            .filter(|c| c.player.anim.is_some_and(|a| names_block_of(&a.lib, resource)))
            .map(|c| c.player.id)
            .collect();
        for id in players {
            out.extend(self.broadcast_clear_animations(id));
        }
        let now = self.now;
        let actors: Vec<u32> = self
            .actors
            .all_models()
            .into_iter()
            .map(|(id, _)| id)
            .filter(|&id| {
                self.actors
                    .anim(id, now)
                    .flatten()
                    .is_some_and(|a| names_block_of(&a.lib, resource))
            })
            .collect();
        for id in actors {
            out.extend(self.clear_actor_anim(id).unwrap_or_default());
        }
        let changed: Vec<EntityKey> = self
            .anim_replacements
            .iter()
            .filter(|(_, set)| set.entries.iter().any(|e| numbers.contains(&e.block)))
            .map(|(&key, _)| key)
            .collect();
        for key in changed {
            let set = self.anim_replacements.get_mut(&key).expect("listed above");
            set.entries.retain(|e| !numbers.contains(&e.block));
            if set.entries.is_empty() {
                self.anim_replacements.remove(&key);
            } else {
                self.replacement_rev = self.replacement_rev.wrapping_add(1).max(1);
                set.rev = self.replacement_rev;
            }
        }
        out
    }

    /// Sends each client the current replacements of every player and actor shown to it whose set it does not have: a
    /// new or changed set, and an empty one where it was told of a set that is gone. A client keeps a set while its
    /// player or actor is hidden from it, so only a change is sent; one that is gone gets its empty set at once, so no
    /// client keeps it. Critical: nothing repeats it.
    pub(super) fn reconcile_animation_replacements(&mut self, now: Instant, out: &mut Vec<Send>) {
        let stale: Vec<EntityKey> = self
            .anim_replacements
            .iter()
            .filter(|&(&key, set)| self.replacement_owner(key) != Some(set.token))
            .map(|(&key, _)| key)
            .collect();
        for key in stale {
            self.anim_replacements.remove(&key);
        }
        let sets = &self.anim_replacements;
        if sets.is_empty() && self.clients.values().all(|c| c.sent_replacements.is_empty()) {
            return;
        }
        let tokens: HashMap<u32, u32> = self.clients.values().map(|c| (c.player.id, c.conn.token)).collect();
        let actors: HashSet<u32> = self.actors.all_models().into_iter().map(|(id, _)| id).collect();
        for (&addr, c) in self.clients.iter_mut() {
            let mut keys: Vec<EntityKey> = sets.keys().copied().collect();
            keys.extend(c.sent_replacements.keys().filter(|k| !sets.contains_key(k)));
            for key in keys {
                let current = sets.get(&key);
                let rev = current.map_or(0, |s| s.rev);
                let live = match key {
                    EntityKey::Player(id) => tokens.get(&id).copied(),
                    EntityKey::Actor(id) => actors.contains(&id).then_some(0),
                    EntityKey::Vehicle(_) | EntityKey::Object(_) => None,
                };
                // A player the client was told of left, or this is a later connection of its id: the client dropped
                // the set with the leave.
                if let (EntityKey::Player(_), Some(&(_, sent_token))) = (key, c.sent_replacements.get(&key))
                    && live != Some(sent_token)
                {
                    c.sent_replacements.remove(&key);
                }
                if c.sent_replacements.get(&key).map_or(0, |&(sent, _)| sent) == rev {
                    continue;
                }
                // An actor that is gone gets its empty set at once, shown or not.
                let (token, shown) = match (key, live) {
                    (EntityKey::Player(id), Some(token)) => {
                        (token, c.player.id == id || c.player.streamed_players.contains(id))
                    }
                    (EntityKey::Actor(id), Some(_)) => (0, c.shown_actors.contains_key(&id)),
                    (EntityKey::Actor(_), None) => (0, true),
                    _ => continue,
                };
                if !shown {
                    continue;
                }
                let entries = current.map_or(&[][..], |s| &s.entries[..]);
                match c
                    .reliable
                    .enqueue_critical(now, |event_id| replacements_packet(key, token, entries, event_id))
                {
                    Some(pkt) => {
                        if rev == 0 {
                            c.sent_replacements.remove(&key);
                        } else {
                            c.sent_replacements.insert(key, (rev, token));
                        }
                        out.push(Send::one(addr, pkt));
                    }
                    None => {
                        warn!(from = %addr, "reliable lane overflowed - animation replacements not queued, the link is torn down")
                    }
                }
            }
        }
    }

    // Whether the animation blocks of `res` fit beside those of the other running resources.
    pub(super) fn resource_animations_fit(&self, res: &ClientResource) -> bool {
        let others = self.resource_anim_blocks.iter().filter(|b| b.resource != res.name);
        let (blocks, clips) = others.fold((0, 0), |(n, c), b| (n + 1, c + b.clips.len()));
        blocks + res.animations.len() <= MAX_RESOURCE_ANIMATION_BLOCKS
            && clips + res.animations.iter().map(|b| b.clips.len()).sum::<usize>() <= MAX_RUNNING_ANIMATION_CLIPS
    }

    // Gives the blocks of `res` numbers no block held before: the numbers go round 1..=65535 and skip the held ones, so a
    // client that still has a set naming a block of a stopped run does not play another run's block by it.
    pub(super) fn number_resource_animations(&mut self, res: &ClientResource) {
        for block in &res.animations {
            let mut number = self.next_anim_block;
            while number == 0 || self.resource_anim_blocks.iter().any(|b| b.number == number) {
                number = number.wrapping_add(1);
            }
            self.next_anim_block = number.wrapping_add(1);
            self.resource_anim_blocks.push(ResourceAnimationBlock {
                resource: res.name.clone(),
                name: block.name.clone(),
                number,
                clips: block.clips.clone(),
            });
        }
    }

    pub(super) fn release_resource_animations(&mut self, resource: &str) {
        self.resource_anim_blocks.retain(|b| b.resource != resource);
    }

    // The run's `ResourceAnimations` entries, after its images: none for a run without animation blocks.
    pub(super) fn animations_packet(&self, res: &ClientResource) -> Option<Box<[u8; RESOURCE_ANIMATIONS_BODY_LEN]>> {
        if res.animations.is_empty() {
            return None;
        }
        let mut body = Vec::with_capacity(RESOURCE_ANIMATIONS_BODY_LEN);
        for block in &res.animations {
            let number = self
                .resource_anim_blocks
                .iter()
                .find(|b| b.resource == res.name && b.name == block.name)
                .expect("numbered when added")
                .number;
            put_resource_animation_entry(&mut body, number, block.file, &block.name);
        }
        let mut entries = Box::new([0u8; RESOURCE_ANIMATIONS_BODY_LEN]);
        entries[..body.len()].copy_from_slice(&body);
        Some(entries)
    }

    pub(super) fn enqueue_animations(
        c: &mut Client,
        addr: SocketAddr,
        res: &ClientResource,
        entries: Option<&[u8; RESOURCE_ANIMATIONS_BODY_LEN]>,
        now: Instant,
        out: &mut Vec<Send>,
    ) {
        let Some(entries) = entries else {
            return;
        };
        let pkt = c
            .reliable
            .enqueue_critical(now, |event_id| Outbound::ResourceAnimations {
                event_id,
                name: super::views::name_field(&res.name),
                generation: res.generation,
                // <= MAX_RESOURCE_ANIMATION_BLOCKS, checked by the manifest.
                count: res.animations.len() as u8,
                entries: Box::new(*entries),
            });
        out.extend(pkt.map(|p| Send::one(addr, p)));
    }
}
