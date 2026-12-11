//! Textures (ADR 0087) and effects (ADR 0107) of one vehicle, player, actor or object: each entity's sets, taken off when
//! its model changes and told to every client the entity is shown to whenever the client's copy of a set is not the
//! current one, and the images and screens (ADR 0108) of the running resources with the numbers they hold. See
//! docs/protocol/world.md §EntityTextures, §EntityEffects, docs/protocol/resources.md §ResourceImages,
//! §ResourceScreens.

use super::*;
use crate::client_files::ClientResource;
use crate::protocol::{
    ENTITY_ACTOR, ENTITY_OBJECT, ENTITY_PLAYER, ENTITY_TEXTURES_BODY_LEN, ENTITY_VEHICLE, MAX_RUNNING_RESOURCE_IMAGES,
    RESOURCE_IMAGES_BODY_LEN, RESOURCE_IMAGES_PER_PACKET, TEXTURE_TARGET_MATERIAL, TEXTURE_TARGET_NAME,
    TEXTURE_TARGET_PAINTJOB, put_entity_texture_entry, put_resource_image_entry,
};

/// An entity that holds textures.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum EntityKey {
    Vehicle(u32),
    Player(u32),
    Actor(u32),
    Object(u32),
}

/// What a texture or an effect of an entity is on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum TextureTarget {
    /// A texture of a game model, by the name resources give it.
    Name(String),
    /// A material of a resource model, by its glb name: each client finds it in the model it draws.
    Material(String),
    /// The livery of a vehicle's body; textures only.
    Paintjob,
}

/// The two layers of what an entity draws over its model (ADR 0087, ADR 0107).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SurfaceLayer {
    /// Images and screens in place of textures.
    Textures,
    /// Effects over the surfaces.
    Effects,
}

/// One texture or effect of an entity: what it is on, as the script named it, and the image or screen it draws, or the
/// effect.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct EntitySurface {
    pub(crate) name: String,
    pub(crate) target: TextureTarget,
    pub(crate) number: u16,
}

/// The textures or the effects of one entity; `rev` is unique to this set.
#[derive(Debug, Clone)]
pub(crate) struct EntitySurfaceSet {
    pub(crate) rev: u32,
    pub(crate) entries: Vec<EntitySurface>,
}

/// An image or a screen of a running resource and the number it holds.
pub(crate) struct ResourceImage {
    pub(crate) resource: String,
    pub(crate) name: String,
    pub(crate) number: u16,
}

fn surfaces_packet(
    layer: SurfaceLayer,
    key: EntityKey,
    token: u32,
    entries: &[EntitySurface],
    event_id: u32,
) -> Outbound {
    let (kind, id) = match key {
        EntityKey::Vehicle(id) => (ENTITY_VEHICLE, id),
        EntityKey::Player(id) => (ENTITY_PLAYER, id),
        EntityKey::Actor(id) => (ENTITY_ACTOR, id),
        EntityKey::Object(id) => (ENTITY_OBJECT, id),
    };
    let mut body = Vec::with_capacity(ENTITY_TEXTURES_BODY_LEN);
    for t in entries {
        match &t.target {
            TextureTarget::Name(name) => put_entity_texture_entry(&mut body, t.number, TEXTURE_TARGET_NAME, name),
            TextureTarget::Material(name) => {
                put_entity_texture_entry(&mut body, t.number, TEXTURE_TARGET_MATERIAL, name)
            }
            TextureTarget::Paintjob => put_entity_texture_entry(&mut body, t.number, TEXTURE_TARGET_PAINTJOB, ""),
        }
    }
    let mut body_field = Box::new([0u8; ENTITY_TEXTURES_BODY_LEN]);
    body_field[..body.len()].copy_from_slice(&body);
    let player_token = if kind == ENTITY_PLAYER { token } else { 0 };
    // <= MAX_ENTITY_TEXTURES and MAX_ENTITY_EFFECTS, checked by the facade.
    let count = entries.len() as u8;
    match layer {
        SurfaceLayer::Textures => Outbound::EntityTextures {
            event_id,
            kind,
            id,
            player_token,
            count,
            entries: body_field,
        },
        SurfaceLayer::Effects => Outbound::EntityEffects {
            event_id,
            kind,
            id,
            player_token,
            count,
            entries: body_field,
        },
    }
}

impl Roster {
    /// The model entity `key` has now; None when it is gone.
    pub(crate) fn entity_model(&self, key: EntityKey) -> Option<u32> {
        match key {
            EntityKey::Vehicle(id) => self.vehicles.get(id).map(|v| u32::from(v.look)),
            EntityKey::Player(id) => self.clients.by_id(id).map(|c| c.player.skin),
            EntityKey::Actor(id) => self.actors.spec(id).map(|s| s.model),
            EntityKey::Object(id) => self.objects.spec(id).map(|s| u32::from(s.model)),
        }
    }

    fn surface_sets(&self, layer: SurfaceLayer) -> &HashMap<EntityKey, EntitySurfaceSet> {
        match layer {
            SurfaceLayer::Textures => &self.entity_textures,
            SurfaceLayer::Effects => &self.entity_effects,
        }
    }

    fn surface_sets_mut(&mut self, layer: SurfaceLayer) -> &mut HashMap<EntityKey, EntitySurfaceSet> {
        match layer {
            SurfaceLayer::Textures => &mut self.entity_textures,
            SurfaceLayer::Effects => &mut self.entity_effects,
        }
    }

    /// The textures or effects of entity `key`; empty for none.
    pub(crate) fn entity_surfaces(&self, layer: SurfaceLayer, key: EntityKey) -> &[EntitySurface] {
        self.surface_sets(layer).get(&key).map_or(&[], |set| &set.entries)
    }

    /// Gives entity `key` the textures or effects `entries`, empty for none; the clients it is shown to get them from the
    /// next streaming pass. False when the entity is gone.
    pub(crate) fn set_entity_surfaces(
        &mut self,
        layer: SurfaceLayer,
        key: EntityKey,
        entries: Vec<EntitySurface>,
    ) -> bool {
        if self.entity_model(key).is_none() {
            return false;
        }
        if entries.is_empty() {
            self.surface_sets_mut(layer).remove(&key);
        } else {
            self.texture_rev = self.texture_rev.wrapping_add(1).max(1);
            let rev = self.texture_rev;
            self.surface_sets_mut(layer)
                .insert(key, EntitySurfaceSet { rev, entries });
        }
        true
    }

    /// Takes off every texture and effect of entity `key`: at every change of its model, even one undone in the same
    /// step (ADR 0087, ADR 0107), and when its player leaves, so the next player of the id does not inherit them. The
    /// clients that had them get the empty sets from the next streaming pass.
    pub(crate) fn drop_entity_surfaces(&mut self, key: EntityKey) {
        self.entity_textures.remove(&key);
        self.entity_effects.remove(&key);
    }

    /// Takes off every texture or effect of `layer` that shows one of `numbers`, from whichever entity.
    pub(super) fn remove_entity_surfaces(&mut self, layer: SurfaceLayer, numbers: &HashSet<u16>) {
        if numbers.is_empty() {
            return;
        }
        let changed: Vec<EntityKey> = self
            .surface_sets(layer)
            .iter()
            .filter(|(_, set)| set.entries.iter().any(|t| numbers.contains(&t.number)))
            .map(|(&key, _)| key)
            .collect();
        for key in changed {
            let set = self.surface_sets(layer).get(&key).expect("listed above");
            let kept: Vec<EntitySurface> = set
                .entries
                .iter()
                .filter(|t| !numbers.contains(&t.number))
                .cloned()
                .collect();
            if kept.is_empty() {
                self.surface_sets_mut(layer).remove(&key);
            } else {
                self.texture_rev = self.texture_rev.wrapping_add(1).max(1);
                let rev = self.texture_rev;
                self.surface_sets_mut(layer)
                    .insert(key, EntitySurfaceSet { rev, entries: kept });
            }
        }
    }

    /// Takes off every texture that shows an image or a screen of the running resource `resource`, from whichever
    /// entity.
    pub(crate) fn remove_textures_of_resource(&mut self, resource: &str) {
        let numbers: HashSet<u16> = self
            .resource_images
            .iter()
            .filter(|i| i.resource == resource)
            .map(|i| i.number)
            .collect();
        self.remove_entity_surfaces(SurfaceLayer::Textures, &numbers);
    }

    // Drops the sets of the entities that are gone: a removal leaves them to this pass.
    fn drop_gone_entity_surfaces(&mut self) {
        for layer in [SurfaceLayer::Textures, SurfaceLayer::Effects] {
            let gone: Vec<EntityKey> = self
                .surface_sets(layer)
                .keys()
                .copied()
                .filter(|&key| self.entity_model(key).is_none())
                .collect();
            for key in gone {
                self.surface_sets_mut(layer).remove(&key);
            }
        }
    }

    /// Sends each client the current textures and effects of every entity shown to it whose set it does not have: a
    /// new or changed set, and an empty one where it was told of a set that is gone. A client keeps an entity's sets
    /// while the entity is hidden from it, so only a change is sent; an entity that is gone gets its empty sets at once,
    /// so no client keeps them. Critical, as a vehicle's tuning is: nothing repeats them.
    pub(super) fn reconcile_entity_surfaces(&mut self, now: Instant, out: &mut Vec<Send>) {
        self.drop_gone_entity_surfaces();
        for layer in [SurfaceLayer::Textures, SurfaceLayer::Effects] {
            self.reconcile_surface_layer(layer, now, out);
        }
    }

    fn reconcile_surface_layer(&mut self, layer: SurfaceLayer, now: Instant, out: &mut Vec<Send>) {
        fn sent_of(c: &Client, layer: SurfaceLayer) -> &HashMap<EntityKey, u32> {
            match layer {
                SurfaceLayer::Textures => &c.sent_textures,
                SurfaceLayer::Effects => &c.sent_effects,
            }
        }
        let gone: HashSet<EntityKey> = self
            .clients
            .values()
            .flat_map(|c| sent_of(c, layer).keys().copied())
            .filter(|&key| self.entity_model(key).is_none())
            .collect();
        let sets = match layer {
            SurfaceLayer::Textures => &self.entity_textures,
            SurfaceLayer::Effects => &self.entity_effects,
        };
        if sets.is_empty() && self.clients.values().all(|c| sent_of(c, layer).is_empty()) {
            return;
        }
        let tokens: HashMap<u32, u32> = self.clients.values().map(|c| (c.player.id, c.conn.token)).collect();
        for (&addr, c) in self.clients.iter_mut() {
            let mut keys: Vec<EntityKey> = sets.keys().copied().collect();
            keys.extend(sent_of(c, layer).keys().filter(|k| !sets.contains_key(k)));
            for key in keys {
                let current = sets.get(&key);
                let rev = current.map_or(0, |s| s.rev);
                if sent_of(c, layer).get(&key).copied().unwrap_or(0) == rev {
                    continue;
                }
                let shown = gone.contains(&key)
                    || match key {
                        EntityKey::Vehicle(id) => c.player.streamed_vehicles.contains(&id),
                        EntityKey::Player(id) => c.player.id == id || c.player.streamed_players.contains(id),
                        EntityKey::Actor(id) => c.shown_actors.contains_key(&id),
                        EntityKey::Object(id) => c.shown_objects.contains_key(&id),
                    };
                // A player that left is told of with the generation the client had: its set goes with the player.
                let token = match key {
                    EntityKey::Player(_) if gone.contains(&key) => None,
                    EntityKey::Player(id) => tokens.get(&id).copied(),
                    _ => Some(0),
                };
                let sent = match layer {
                    SurfaceLayer::Textures => &mut c.sent_textures,
                    SurfaceLayer::Effects => &mut c.sent_effects,
                };
                if gone.contains(&key) && token.is_none() {
                    sent.remove(&key);
                    continue;
                }
                let (true, Some(token)) = (shown, token) else {
                    continue;
                };
                let entries = current.map_or(&[][..], |s| &s.entries[..]);
                match c
                    .reliable
                    .enqueue_critical(now, |event_id| surfaces_packet(layer, key, token, entries, event_id))
                {
                    Some(pkt) => {
                        let sent = match layer {
                            SurfaceLayer::Textures => &mut c.sent_textures,
                            SurfaceLayer::Effects => &mut c.sent_effects,
                        };
                        if rev == 0 {
                            sent.remove(&key);
                        } else {
                            sent.insert(key, rev);
                        }
                        out.push(Send::one(addr, pkt));
                    }
                    None => {
                        warn!(from = %addr, "reliable lane overflowed - entity textures or effects not queued, the link is torn down")
                    }
                }
            }
        }
    }

    /// The number image or screen `image` of the running resource `resource` holds.
    pub(crate) fn resource_image(&self, resource: &str, image: &str) -> Option<u16> {
        self.resource_images
            .iter()
            .find(|i| i.resource == resource && i.name == image)
            .map(|i| i.number)
    }

    /// The (resource, image) names of the running image or screen that holds `number`.
    pub(crate) fn resource_image_name(&self, number: u16) -> Option<(&str, &str)> {
        self.resource_images
            .iter()
            .find(|i| i.number == number)
            .map(|i| (i.resource.as_str(), i.name.as_str()))
    }

    /// The glb material names of the running resource model `number`; None for a game model.
    pub(crate) fn resource_model_materials(&self, number: u16) -> Option<&[Option<String>]> {
        let (resource, model) = self.resource_model_name(number)?;
        let res = self.client_resources.iter().find(|r| r.name == resource)?;
        res.models
            .iter()
            .find(|m| m.name == model)
            .map(|m| &m.material_names[..])
    }

    // Whether the images and screens of `res` fit beside those of the other running resources.
    pub(super) fn resource_images_fit(&self, res: &ClientResource) -> bool {
        let others = self.resource_images.iter().filter(|i| i.resource != res.name).count();
        others + res.images.len() + res.screens.len() <= MAX_RUNNING_RESOURCE_IMAGES
    }

    // Gives the images and screens of `res` numbers no image or screen held before: the numbers go round 1..=65535 and
    // skip the held ones, so a client that still has a set naming an image of a stopped run does not draw another run's
    // image by it.
    pub(super) fn number_resource_images(&mut self, res: &ClientResource) {
        let names = res
            .images
            .iter()
            .map(|i| &i.name)
            .chain(res.screens.iter().map(|s| &s.name));
        for name in names {
            let mut number = self.next_image;
            while number == 0 || self.resource_images.iter().any(|i| i.number == number) {
                number = number.wrapping_add(1);
            }
            self.next_image = number.wrapping_add(1);
            self.resource_images.push(ResourceImage {
                resource: res.name.clone(),
                name: name.clone(),
                number,
            });
        }
    }

    pub(super) fn release_resource_images(&mut self, resource: &str) {
        self.resource_images.retain(|i| i.resource != resource);
    }

    // The run's `ResourceImages` packets, after its clothing items: none for a run without images.
    pub(super) fn images_packets(&self, res: &ClientResource) -> Vec<(u16, u16, Box<[u8; RESOURCE_IMAGES_BODY_LEN]>)> {
        res.images
            .chunks(RESOURCE_IMAGES_PER_PACKET)
            .enumerate()
            .map(|(i, images)| {
                let mut body = Vec::with_capacity(RESOURCE_IMAGES_BODY_LEN);
                for image in images {
                    let number = self
                        .resource_image(&res.name, &image.name)
                        .expect("numbered when added");
                    put_resource_image_entry(&mut body, number, image.file);
                }
                let mut entries = Box::new([0u8; RESOURCE_IMAGES_BODY_LEN]);
                entries[..body.len()].copy_from_slice(&body);
                // <= MAX_RESOURCE_IMAGES, checked by the manifest.
                ((i * RESOURCE_IMAGES_PER_PACKET) as u16, images.len() as u16, entries)
            })
            .collect()
    }

    pub(super) fn enqueue_images(
        c: &mut Client,
        addr: SocketAddr,
        res: &ClientResource,
        parts: &[(u16, u16, Box<[u8; RESOURCE_IMAGES_BODY_LEN]>)],
        now: Instant,
        out: &mut Vec<Send>,
    ) {
        for (first, count, entries) in parts {
            let pkt = c.reliable.enqueue_critical(now, |event_id| Outbound::ResourceImages {
                event_id,
                name: super::views::name_field(&res.name),
                generation: res.generation,
                total: res.images.len() as u16,
                first: *first,
                count: *count,
                entries: entries.clone(),
            });
            out.extend(pkt.map(|p| Send::one(addr, p)));
        }
    }
}
