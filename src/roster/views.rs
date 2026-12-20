//! The client parts of the running resources and the resource view of each connection. A manifest reaches every
//! connection before any view of its run can; a view is one per connection and takes actions only by the allowlist its
//! resource declared. See docs/protocol/resources.md §ResourceFiles, §ViewOpen.

use std::net::SocketAddr;
use std::sync::Arc;

use super::{Roster, Vehicle};
use crate::client_files::{ClientResource, game_models_named};
use crate::event::{GameEvent, ViewActionEvent, ViewClosed, ViewReady};
use crate::ids::{PlayerId, ViewId};
use crate::protocol::{
    CLIENT_PATH_LEN, MAX_HUD_PAGES, MAX_PED_BASE, MAX_RUNNING_CLIENT_FILES, MAX_RUNNING_CLIENT_RESOURCES,
    MAX_RUNNING_CLIENT_SIZE, MAX_RUNNING_RESOURCE_TEXTURES, MAX_VIEW_DATA_PARTS, Outbound, RESOURCE_MODEL_NUMBERS,
    RESOURCE_MODELS_BODY_LEN, RESOURCE_MODELS_PER_PACKET, RESOURCE_NAME_LEN, RESOURCE_TEXTURES_BODY_LEN, VIEW_DATA_LEN,
    VIEW_FLAG_HUD, VIEW_FLAG_VIEW_LAYER, VIEW_NAME_LEN, VIEW_ORIGINS_LEN, VIEW_STATUS_DOWNLOAD, VIEW_STATUS_INTEGRITY,
    VIEW_STATUS_PAGE, VIEW_STATUS_READY, VIEW_STATUS_UNAVAILABLE, padded_text, put_resource_model_entry,
    put_resource_texture_entry, resource_texture_entry_len, view_name_str_ok,
};
use crate::send::Send;
use crate::vehicle_models::{self, is_vehicle_model};
use crate::vehicle_tuning::ModelTuning;

/// A vehicle model of a running resource (ADR 0079): the game model it takes every rule from, its own tuning, how far it
/// reaches from its origin in meters and the game model it replaces (ADR 0081).
pub(super) struct ResourceVehicle {
    base: u16,
    tuning: Arc<ModelTuning>,
    reach: f32,
    replaces: Option<u16>,
}
use crate::views::{HudLayer, OpenView, ViewCloseReason, ViewFieldsError, ViewPage, ViewParams, read_fields};

/// A player or an actor by id, with the base of the resource ped model it wears.
pub(crate) type Wearer = (u32, u16);

/// Why a resource's view call did nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ViewError {
    PlayerNotFound,
    QueueFull,
    /// The resource has no client files running.
    NoClientFiles,
    /// The entry is not one of its client files.
    NoEntry,
    /// The resource declares no HUD page, or the connection waits in PreAuth and has none.
    NoHudPage,
    NotOpen,
    /// A revision below the view's current one.
    StaleRevision(u32),
    TooLarge,
    BadTopic,
}

/// Why a client's view input was dropped.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ViewInputError {
    /// No such view open on this connection.
    NotOpen,
    /// A second status for one view, or an action before the page loaded.
    State,
    Status,
    UnknownAction,
    /// Another revision than the view's current one.
    Stale,
    Fields(ViewFieldsError),
}

pub(super) fn name_field(name: &str) -> [u8; RESOURCE_NAME_LEN] {
    let mut field = [0u8; RESOURCE_NAME_LEN];
    field[..name.len()].copy_from_slice(name.as_bytes());
    field
}

// One `ResourceModels` worth of entries.
struct ModelsPart {
    first: u16,
    count: u8,
    entries: Box<[u8; RESOURCE_MODELS_BODY_LEN]>,
}

// One `ResourceTextures` worth of entries.
struct TexturesPart {
    first: u16,
    count: u8,
    entries: Box<[u8; RESOURCE_TEXTURES_BODY_LEN]>,
}

// The run's `ResourceTextures` parts, after its models, each as full as its body takes: none for a run without
// textures.
fn textures_parts(res: &ClientResource) -> Vec<TexturesPart> {
    let mut parts: Vec<TexturesPart> = Vec::new();
    let mut body: Vec<u8> = Vec::with_capacity(RESOURCE_TEXTURES_BODY_LEN);
    let mut first = 0;
    let close = |parts: &mut Vec<TexturesPart>, body: &mut Vec<u8>, first: usize, count: usize| {
        let mut entries = Box::new([0u8; RESOURCE_TEXTURES_BODY_LEN]);
        entries[..body.len()].copy_from_slice(body);
        body.clear();
        // <= MAX_RESOURCE_TEXTURES, checked by the manifest; a part holds at most 1088 / 6 entries.
        parts.push(TexturesPart {
            first: first as u16,
            count: count as u8,
            entries,
        });
    };
    for (i, t) in res.textures.iter().enumerate() {
        if body.len() + resource_texture_entry_len(&t.texture) > RESOURCE_TEXTURES_BODY_LEN {
            close(&mut parts, &mut body, first, i - first);
            first = i;
        }
        put_resource_texture_entry(&mut body, t.model, t.source.wire(), &t.texture);
    }
    if !body.is_empty() {
        close(&mut parts, &mut body, first, res.textures.len() - first);
    }
    parts
}

fn enqueue_textures(
    c: &mut super::Client,
    addr: SocketAddr,
    res: &ClientResource,
    now: std::time::Instant,
    out: &mut Vec<Send>,
) {
    for part in textures_parts(res) {
        let pkt = c.reliable.enqueue_critical(now, |event_id| Outbound::ResourceTextures {
            event_id,
            name: name_field(&res.name),
            generation: res.generation,
            total: res.textures.len() as u16,
            first: part.first,
            count: part.count,
            entries: part.entries.clone(),
        });
        out.extend(pkt.map(|p| Send::one(addr, p)));
    }
}

impl Roster {
    // The run's `ResourceModels` parts, after its manifest: none for a run without models.
    fn models_parts(&self, res: &ClientResource) -> Vec<ModelsPart> {
        res.models
            .chunks(RESOURCE_MODELS_PER_PACKET)
            .enumerate()
            .map(|(i, models)| {
                let mut body = Vec::with_capacity(RESOURCE_MODELS_BODY_LEN);
                for m in models {
                    let number = self.resource_model(&res.name, &m.name).expect("numbered when added");
                    put_resource_model_entry(&mut body, number, m.base, m.file, m.replaces.unwrap_or(0));
                }
                let mut entries = Box::new([0u8; RESOURCE_MODELS_BODY_LEN]);
                entries[..body.len()].copy_from_slice(&body);
                ModelsPart {
                    // <= MAX_RESOURCE_MODELS, checked by the manifest.
                    first: (i * RESOURCE_MODELS_PER_PACKET) as u16,
                    count: models.len() as u8,
                    entries,
                }
            })
            .collect()
    }

    fn enqueue_models(
        c: &mut super::Client,
        addr: SocketAddr,
        res: &ClientResource,
        parts: &[ModelsPart],
        now: std::time::Instant,
        out: &mut Vec<Send>,
    ) {
        for part in parts {
            let pkt = c.reliable.enqueue_critical(now, |event_id| Outbound::ResourceModels {
                event_id,
                name: name_field(&res.name),
                generation: res.generation,
                total: res.models.len() as u16,
                first: part.first,
                count: part.count,
                entries: part.entries.clone(),
            });
            out.extend(pkt.map(|p| Send::one(addr, p)));
        }
    }

    /// The number model `model` of the running resource `resource` holds.
    pub(crate) fn resource_model(&self, resource: &str, model: &str) -> Option<u16> {
        self.resource_models
            .iter()
            .find(|(r, m, _)| r == resource && m == model)
            .map(|&(_, _, n)| n)
    }

    /// The (resource, model) names of the running resource model that holds `number`.
    pub(crate) fn resource_model_name(&self, number: u16) -> Option<(String, String)> {
        self.resource_models
            .iter()
            .find(|&&(_, _, n)| n == number)
            .map(|(r, m, _)| (r.clone(), m.clone()))
    }

    /// The numbers the models of the running resource `resource` hold.
    pub(crate) fn resource_model_numbers(&self, resource: &str) -> Vec<u16> {
        self.resource_models
            .iter()
            .filter(|(r, _, _)| r == resource)
            .map(|&(_, _, n)| n)
            .collect()
    }

    pub(crate) fn is_resource_model(&self, model: u16) -> bool {
        self.objects.is_resource_model(model)
    }

    pub(crate) fn is_timed_resource_model(&self, model: u16) -> bool {
        self.objects.is_timed_resource_model(model)
    }

    /// The game vehicle model the running resource vehicle model `model` (ADR 0079) takes every rule from.
    pub(crate) fn resource_vehicle_base(&self, model: u16) -> Option<u16> {
        self.resource_vehicles.get(&model).map(|r| r.base)
    }

    /// The number and name of each running resource vehicle model.
    pub(crate) fn resource_vehicle_models(&self) -> impl Iterator<Item = (u16, &str)> {
        self.resource_models
            .iter()
            .filter(|(_, _, number)| self.resource_vehicles.contains_key(number))
            .map(|(_, model, number)| (*number, model.as_str()))
    }

    /// The own tuning of the running resource vehicle model `model` (ADR 0079): its paintjobs and the frames parts go on.
    pub(crate) fn resource_vehicle_tuning(&self, model: u16) -> Option<&Arc<ModelTuning>> {
        self.resource_vehicles.get(&model).map(|r| &r.tuning)
    }

    /// How far vehicle `v` reaches from its origin, in meters: its game model's box, or the larger model a client may show
    /// for it: its own resource model (ADR 0079) or a running replacement of its game model (ADR 0081).
    pub(crate) fn vehicle_reach(&self, v: &Vehicle) -> f32 {
        let game = vehicle_models::reach(v.model).unwrap_or(0.0);
        self.resource_vehicles
            .iter()
            .filter(|&(&number, r)| number == v.look || r.replaces == Some(v.model))
            .map(|(_, r)| r.reach)
            .fold(game, f32::max)
    }

    /// The extras vehicles of `model` have: a running resource vehicle model's own frames (ADR 0079), else the game
    /// model's.
    pub(crate) fn vehicle_extra_count(&self, model: u16) -> u8 {
        self.resource_vehicle_tuning(model)
            .map_or_else(|| vehicle_models::extra_count(model), |own| own.extra_count())
    }

    /// The base skin of the running resource ped model `model` (ADR 0080).
    pub(crate) fn resource_ped_base(&self, model: u32) -> Option<u16> {
        u16::try_from(model)
            .ok()
            .and_then(|m| self.resource_peds.get(&m).copied())
    }

    /// The players and the actors that wear a ped model of the running resource `resource`, each with the model's base.
    pub(crate) fn wearers_of_resource_peds(&self, resource: &str) -> (Vec<Wearer>, Vec<Wearer>) {
        let numbers = self.resource_model_numbers(resource);
        let base_of = |model: u32| {
            u16::try_from(model)
                .ok()
                .filter(|m| numbers.contains(m))
                .and_then(|m| self.resource_peds.get(&m).copied())
        };
        let players = self
            .clients
            .iter()
            .filter_map(|(_, c)| base_of(c.player.skin).map(|base| (c.player.id, base)))
            .collect();
        let actors = self
            .actors
            .all_models()
            .into_iter()
            .filter_map(|(id, model)| base_of(model).map(|base| (id, base)))
            .collect();
        (players, actors)
    }

    /// Spawns armed with a ped model of the running resource `resource`, and spawn grants held for their floor, spawn in
    /// the model's base instead.
    pub(crate) fn rebase_armed_spawns(&mut self, resource: &str) {
        let numbers = self.resource_model_numbers(resource);
        let base_of = |skin: u32| {
            u16::try_from(skin)
                .ok()
                .filter(|m| numbers.contains(m))
                .and_then(|m| self.resource_peds.get(&m).copied())
                .map(u32::from)
        };
        for (_, c) in self.clients.iter_mut() {
            if let Some(cs) = c.player.connect_spawn.as_mut()
                && let Some(base) = base_of(cs.skin)
            {
                cs.skin = base;
            }
            if let Some(held) = c.held_spawn_grant.as_mut()
                && let Outbound::SpawnPlayer { skin, .. } = &mut held.packet
                && let Some(base) = base_of(*skin)
            {
                *skin = base;
            }
        }
    }

    /// The vehicles that look as a model of the running resource `resource`.
    pub(crate) fn vehicles_of_resource_models(&self, resource: &str) -> Vec<u32> {
        let numbers = self.resource_model_numbers(resource);
        self.vehicles
            .iter()
            .filter(|v| numbers.contains(&v.look))
            .map(|v| v.id)
            .collect()
    }

    /// The objects of the models of the running resource `resource`.
    pub(crate) fn objects_of_resource_models(&self, resource: &str) -> Vec<u32> {
        self.objects.of_models(&self.resource_model_numbers(resource))
    }

    // Critical: a client without it has no manifest and cannot open a view of the run.
    fn enqueue_manifest(
        c: &mut super::Client,
        addr: SocketAddr,
        res: &ClientResource,
        now: std::time::Instant,
        out: &mut Vec<Send>,
    ) {
        // A run of camera screens alone has no files to fetch.
        if res.files.is_empty() {
            return;
        }
        let pkt = c.reliable.enqueue_critical(now, |event_id| Outbound::ResourceFiles {
            event_id,
            name: name_field(&res.name),
            generation: res.generation,
            // <= MAX_CLIENT_FILES, checked at load.
            files: res.files.len() as u16,
            size: res.manifest.len() as u32,
            sha256: res.manifest_sha256,
        });
        out.extend(pkt.map(|p| Send::one(addr, p)));
    }

    // The numbers the models of `res` would take: those no other run holds, in order.
    fn free_model_numbers(&self, res: &ClientResource) -> Vec<u16> {
        let held: std::collections::HashSet<u16> = self
            .resource_models
            .iter()
            .filter(|(r, _, _)| *r != res.name)
            .map(|&(_, _, n)| n)
            .collect();
        RESOURCE_MODEL_NUMBERS
            .iter()
            .flat_map(|&(first, last)| first..=last)
            .filter(|n| !held.contains(n))
            .take(res.models.len())
            .collect()
    }

    /// A game model that a model of `res` replaces and a model of another running resource replaces too (ADR 0081): the
    /// number, the name of the model of `res`, and the resource and model that replace it already.
    pub(crate) fn replaced_already(&self, res: &ClientResource) -> Option<(u16, String, String, String)> {
        res.models.iter().find_map(|m| {
            let number = m.replaces?;
            self.client_resources
                .iter()
                .filter(|r| r.name != res.name)
                .find_map(|r| {
                    r.models
                        .iter()
                        .find(|o| o.replaces == Some(number))
                        .map(|o| (number, m.name.clone(), r.name.clone(), o.name.clone()))
                })
        })
    }

    /// Why `res` cannot run beside the other running resources' textures, effects and replacements (ADR 0082,
    /// ADR 0107), naming both: a texture or an effect of a game model's texture another resource retextures or puts an
    /// effect on, a texture or an effect of a game model another resource replaces, or a replacement of a game model
    /// another resource retextures or puts an effect on.
    pub(crate) fn retexture_conflict(&self, res: &ClientResource) -> Option<String> {
        let others = || self.client_resources.iter().filter(|r| r.name != res.name);
        for e in &res.effects {
            let Some((model, texture)) = &e.target else { continue };
            for other in others() {
                if let Some(o) = other.effects.iter().find(|o| o.target.as_ref() == e.target.as_ref()) {
                    return Some(format!(
                        "effect '{}' of '{}' draws on '{texture}' of {}, which effect '{}' of the running resource \
                         '{}' draws on",
                        e.name,
                        res.name,
                        game_models_named(*model),
                        o.name,
                        other.name
                    ));
                }
                if let Some(m) = other.models.iter().find(|m| m.replaces == Some(*model)) {
                    return Some(format!(
                        "effect '{}' of '{}' draws on game model {model}, which model '{}' of the running resource \
                         '{}' replaces",
                        e.name, res.name, m.name, other.name
                    ));
                }
            }
        }
        for t in &res.textures {
            for other in others() {
                if let Some(o) = other
                    .textures
                    .iter()
                    .find(|o| o.model == t.model && o.texture == t.texture)
                {
                    return Some(format!(
                        "texture '{}' of '{}' retextures '{}' of {}, which texture '{}' of the running resource '{}' \
                         retextures",
                        t.name,
                        res.name,
                        t.texture,
                        game_models_named(t.model),
                        o.name,
                        other.name
                    ));
                }
                if let Some(m) = other.models.iter().find(|m| m.replaces == Some(t.model)) {
                    return Some(format!(
                        "texture '{}' of '{}' retextures game model {}, which model '{}' of the running resource '{}' \
                         replaces",
                        t.name, res.name, t.model, m.name, other.name
                    ));
                }
            }
        }
        for m in &res.models {
            let Some(number) = m.replaces else { continue };
            for other in others() {
                if let Some(o) = other.textures.iter().find(|o| o.model == number) {
                    return Some(format!(
                        "model '{}' of '{}' replaces game model {number}, which texture '{}' of the running resource \
                         '{}' retextures",
                        m.name, res.name, o.name, other.name
                    ));
                }
                if let Some(o) = other
                    .effects
                    .iter()
                    .find(|o| o.target.as_ref().is_some_and(|(m, _)| *m == number))
                {
                    return Some(format!(
                        "model '{}' of '{}' replaces game model {number}, which effect '{}' of the running resource \
                         '{}' draws on",
                        m.name, res.name, o.name, other.name
                    ));
                }
            }
        }
        None
    }

    /// Whether the model numbers and the client file limits other runs leave hold `res`; why not when they do not.
    pub(crate) fn resource_models_fit(&self, res: &ClientResource) -> Result<(), &'static str> {
        if self.replaced_already(res).is_some() {
            return Err("a running resource replaces a game model this one replaces");
        }
        if self.retexture_conflict(res).is_some() {
            return Err(
                "a running resource retextures, puts an effect on or replaces a game model this one retextures, puts \
                 an effect on or replaces",
            );
        }
        if self.free_model_numbers(res).len() < res.models.len() {
            return Err("the running resources hold every resource model number");
        }
        if self.free_item_numbers(res).len() < res.clothes.len() {
            return Err("the running resources hold every resource clothing item number");
        }
        if !self.resource_images_fit(res) {
            return Err("the running resources would pass the image limit of the server");
        }
        if !self.resource_effects_fit(res) {
            return Err("the running resources would pass the effect limit of the server");
        }
        if !self.resource_animations_fit(res) {
            return Err("the running resources would pass the animation block or clip limit of the server");
        }
        let others = || self.client_resources.iter().filter(|r| r.name != res.name);
        if res.hud.is_some() && others().filter(|r| r.hud.is_some()).count() >= MAX_HUD_PAGES {
            return Err("the server runs as many resources with a HUD page as it allows");
        }
        if res.hud.as_ref().is_some_and(|h| h.chat) && others().any(|r| r.hud.as_ref().is_some_and(|h| h.chat)) {
            return Err("a running resource draws the chat in its HUD page already");
        }
        if others().count() + 1 > MAX_RUNNING_CLIENT_RESOURCES {
            return Err("the server runs as many resources with client files as a client holds");
        }
        if others().map(|r| r.files.len()).sum::<usize>() + res.files.len() > MAX_RUNNING_CLIENT_FILES {
            return Err("the running resources would pass the client file limit of the server");
        }
        if others().map(|r| r.size()).sum::<u64>() + res.size() > MAX_RUNNING_CLIENT_SIZE {
            return Err("the running resources would pass the client file size limit of the server");
        }
        if others().map(|r| r.textures.len()).sum::<usize>() + res.textures.len() > MAX_RUNNING_RESOURCE_TEXTURES {
            return Err("the running resources would pass the texture limit of the server");
        }
        Ok(())
    }

    /// The generation of the running start of `resource` when its client files hold `path`.
    pub(crate) fn client_file_generation(&self, resource: &str, path: &str) -> Option<u32> {
        let res = self.client_resources.iter().find(|r| r.name == resource)?;
        res.file(path).map(|_| res.generation)
    }

    /// Announces a run's client files to every connection, then its models with the numbers they take; a newcomer gets
    /// them on connect. A run of the same name must be removed first. None, with nothing announced, when the resource
    /// models in use leave too few numbers or the running resources too little of the client file limits.
    pub(crate) fn add_client_resource(&mut self, res: Arc<ClientResource>) -> Option<Vec<Send>> {
        self.resource_models_fit(&res).ok()?;
        let free = self.free_model_numbers(&res);
        debug_assert!(
            self.resource_model_numbers(&res.name).is_empty(),
            "the old run was removed"
        );
        for (m, &number) in res.models.iter().zip(&free) {
            self.resource_models.push((res.name.clone(), m.name.clone(), number));
            if is_vehicle_model(m.base) {
                let tuning = m.tuning.clone().unwrap_or_default();
                self.resource_vehicles.insert(
                    number,
                    ResourceVehicle {
                        base: m.base,
                        tuning: Arc::new(tuning),
                        reach: m.reach,
                        replaces: m.replaces,
                    },
                );
            } else if m.base <= MAX_PED_BASE {
                self.resource_peds.insert(number, m.base);
            } else {
                self.objects.set_resource_model(
                    number,
                    Some(crate::objects::ResourceObjectModel {
                        reach: m.reach,
                        breakable: m.breakable,
                        timed: m.timed,
                        replaces: m.replaces,
                    }),
                );
            }
        }
        self.number_resource_items(&res);
        self.number_resource_images(&res);
        self.number_resource_animations(&res);
        self.number_resource_effects(&res);
        self.client_resources.retain(|r| r.name != res.name);
        let models = self.models_parts(&res);
        let clothes = self.clothes_packets(&res);
        let images = self.images_packets(&res);
        let screens = self.screens_packets(&res);
        let animations = self.animations_packet(&res);
        let effects = self.effects_parts(&res);
        let now = self.now;
        let mut out = Vec::new();
        for (&addr, c) in self.clients.iter_mut() {
            Self::enqueue_manifest(c, addr, &res, now, &mut out);
            Self::enqueue_hud(c, addr, &res, now, &mut out);
            Self::enqueue_screens(c, addr, &res, &screens, now, &mut out);
            Self::enqueue_models(c, addr, &res, &models, now, &mut out);
            enqueue_textures(c, addr, &res, now, &mut out);
            Self::enqueue_clothes(c, addr, &res, &clothes, now, &mut out);
            Self::enqueue_images(c, addr, &res, &images, now, &mut out);
            Self::enqueue_animations(c, addr, &res, animations.as_deref(), now, &mut out);
            Self::enqueue_effects(c, addr, &res, &effects, now, &mut out);
        }
        self.client_resources.push(res);
        self.looks_to_send();
        self.reconcile_resource_looks(now, &mut out);
        Some(out)
    }

    /// Puts `res`, the running run of its name with its models compiled again (ADR 0074), in that run's place and
    /// announces its renewed manifest to every connection; the model numbers stay. The objects of its models reach as far
    /// as the new models do. Fails when no run of the name runs or the running resources' files would pass the server's
    /// limits.
    pub(crate) fn reload_client_resource(&mut self, res: Arc<ClientResource>) -> Result<Vec<Send>, &'static str> {
        let at = self
            .client_resources
            .iter()
            .position(|r| r.name == res.name)
            .ok_or("the resource has no client files running")?;
        let others = || self.client_resources.iter().filter(|r| r.name != res.name);
        if others().map(|r| r.files.len()).sum::<usize>() + res.files.len() > MAX_RUNNING_CLIENT_FILES {
            return Err("the running resources would pass the client file limit of the server");
        }
        if others().map(|r| r.size()).sum::<u64>() + res.size() > MAX_RUNNING_CLIENT_SIZE {
            return Err("the running resources would pass the client file size limit of the server");
        }
        for m in &res.models {
            let Some(number) = self.resource_model(&res.name, &m.name) else {
                continue;
            };
            if let Some(own) = self.resource_vehicles.get_mut(&number) {
                own.reach = m.reach;
            } else if !is_vehicle_model(m.base) && m.base > MAX_PED_BASE {
                self.objects.set_resource_model(
                    number,
                    Some(crate::objects::ResourceObjectModel {
                        reach: m.reach,
                        breakable: m.breakable,
                        timed: m.timed,
                        replaces: m.replaces,
                    }),
                );
            }
        }
        self.client_resources[at] = res.clone();
        let now = self.now;
        let mut out = Vec::new();
        for (&addr, c) in self.clients.iter_mut() {
            Self::enqueue_manifest(c, addr, &res, now, &mut out);
        }
        Ok(out)
    }

    fn release_resource_models(&mut self, resource: &str) {
        for number in self.resource_model_numbers(resource) {
            if self.resource_vehicles.remove(&number).is_some() {
                debug_assert!(
                    self.vehicles.iter().all(|v| v.look != number),
                    "its vehicles went first"
                );
            } else if self.resource_peds.remove(&number).is_none() {
                self.objects.set_resource_model(number, None);
            }
        }
        self.resource_models.retain(|(r, _, _)| r != resource);
    }

    /// Takes a run's client files back: its views close with it, on the client by the same packet.
    pub(crate) fn remove_client_resource(&mut self, name: &str) -> Vec<Send> {
        let Some(at) = self.client_resources.iter().position(|r| r.name == name) else {
            return Vec::new();
        };
        // Its clips stop on every player and actor and its replacements go, whichever resource set them (ADR 0088); each
        // client gives the game's clips back and unloads the blocks with the run's ResourceRemove.
        let mut out = self.stop_animations_of_resource(name);
        let res = self.client_resources.remove(at);
        // Its images come off every entity, whichever resource set them (ADR 0087); clients get the change from the
        // next streaming pass and draw the model's look for a number they no longer know until then.
        self.remove_textures_of_resource(name);
        self.release_screen_data(&res);
        self.release_hud(name);
        self.forget_looks(&res);
        self.release_resource_models(name);
        self.release_resource_items(name);
        self.release_resource_images(name);
        self.release_resource_animations(name);
        self.release_resource_effects(name);
        let field = name_field(name);
        let now = self.now;
        for (&addr, c) in self.clients.iter_mut() {
            if c.view.as_ref().is_some_and(|v| v.resource == name) {
                c.view = None;
            }
            let pkt = c.reliable.enqueue_critical(now, |event_id| Outbound::ResourceRemove {
                event_id,
                name: field,
                generation: res.generation,
            });
            out.extend(pkt.map(|p| Send::one(addr, p)));
        }
        out
    }

    /// The manifests of the running resources for one player after its connect.
    pub(crate) fn send_client_resources(&mut self, id: u32) -> Vec<Send> {
        let now = self.now;
        let resources = self.client_resources.clone();
        let models: Vec<_> = resources.iter().map(|res| self.models_parts(res)).collect();
        let clothes: Vec<_> = resources.iter().map(|res| self.clothes_packets(res)).collect();
        let images: Vec<_> = resources.iter().map(|res| self.images_packets(res)).collect();
        let screens: Vec<_> = resources.iter().map(|res| self.screens_packets(res)).collect();
        let animations: Vec<_> = resources.iter().map(|res| self.animations_packet(res)).collect();
        let effects: Vec<_> = resources.iter().map(|res| self.effects_parts(res)).collect();
        let Some((&addr, c)) = self.clients.entry_by_id_mut(id) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for ((((((res, models), clothes), images), screens), animations), effects) in resources
            .iter()
            .zip(&models)
            .zip(&clothes)
            .zip(&images)
            .zip(&screens)
            .zip(&animations)
            .zip(&effects)
        {
            Self::enqueue_manifest(c, addr, res, now, &mut out);
            Self::enqueue_hud(c, addr, res, now, &mut out);
            Self::enqueue_screens(c, addr, res, screens, now, &mut out);
            Self::enqueue_models(c, addr, res, models, now, &mut out);
            enqueue_textures(c, addr, res, now, &mut out);
            Self::enqueue_clothes(c, addr, res, clothes, now, &mut out);
            Self::enqueue_images(c, addr, res, images, now, &mut out);
            Self::enqueue_animations(c, addr, res, animations.as_deref(), now, &mut out);
            Self::enqueue_effects(c, addr, res, effects, now, &mut out);
        }
        self.looks_to_send();
        self.reconcile_resource_looks(now, &mut out);
        // The cameras of its scope and the screens' latest snapshots, after their screens; the effects' latest values
        // after their effects.
        self.reconcile_screens(now, &mut out);
        self.reconcile_huds(now, &mut out);
        self.reconcile_effect_values(now, &mut out);
        out
    }

    /// Opens `params` on the client of the player or of the connection in PreAuth `id`, replacing the open view (whose
    /// resource hears `replaced`). Critical, as a dialog is. A connection in PreAuth gets the resource's manifest first, as
    /// no other is announced to it, and the auth sites the view may `fetch` (ADR 0055); it has no HUD page to focus.
    pub(crate) fn open_view(&mut self, id: u32, params: &ViewParams) -> Result<(u32, Vec<Send>), ViewError> {
        let res = self
            .client_resources
            .iter()
            .find(|r| r.name == params.resource)
            .ok_or(ViewError::NoClientFiles)?
            .clone();
        let pending = self.clients.by_id(id).is_none();
        let (entry_path, flags) = match &params.page {
            ViewPage::Entry(entry) if res.file(entry).is_some() => (entry.as_str(), 0),
            ViewPage::Entry(_) => return Err(ViewError::NoEntry),
            ViewPage::Hud(layer) => match &res.hud {
                Some(hud) if !pending => (
                    hud.page.as_str(),
                    match layer {
                        HudLayer::Hud => VIEW_FLAG_HUD,
                        HudLayer::View => VIEW_FLAG_HUD | VIEW_FLAG_VIEW_LAYER,
                    },
                ),
                _ => return Err(ViewError::NoHudPage),
            },
        };
        let view_id = self.next_view_id;
        let now = self.now;
        let mut origins = [0u8; VIEW_ORIGINS_LEN];
        if pending {
            let list: Vec<&str> = self.auth_providers.iter().map(|p| p.origin.as_str()).collect();
            let text = list.join("\n");
            origins[..text.len()].copy_from_slice(text.as_bytes());
        }
        let (addr, c) = self.session_by_id_mut(id).ok_or(ViewError::PlayerNotFound)?;
        let mut out = Vec::new();
        if pending {
            Self::enqueue_manifest(c, addr, &res, now, &mut out);
        }
        let mut entry = [0u8; CLIENT_PATH_LEN];
        entry[..entry_path.len()].copy_from_slice(entry_path.as_bytes());
        let pkt = c
            .reliable
            .enqueue_critical(now, |event_id| Outbound::ViewOpen {
                event_id,
                view_id,
                name: name_field(&res.name),
                generation: res.generation,
                entry,
                input: params.input.wire(),
                flags,
                origins: Box::new(origins),
            })
            .ok_or(ViewError::QueueFull)?;
        out.push(Send::one(addr, pkt));
        let replaced = c.view.replace(OpenView {
            id: view_id,
            resource: res.name.clone(),
            actions: Arc::new(params.actions.clone()),
            revision: 0,
            ready: false,
        });
        let player = PlayerId(c.player.id);
        self.next_view_id = self.next_view_id.checked_add(1).unwrap_or(1);
        if let Some(old) = replaced {
            self.push_event(GameEvent::ViewClosed(ViewClosed {
                player,
                view: ViewId(old.id),
                reason: ViewCloseReason::Replaced,
            }));
        }
        Ok((view_id, out))
    }

    /// Closes the player's view, or only `view` if that is the open one.
    pub(crate) fn close_view(&mut self, id: u32, view: Option<u32>) -> Option<Send> {
        let now = self.now;
        let (addr, c) = self.session_by_id_mut(id)?;
        let open = c.view.as_ref()?;
        if view.is_some_and(|v| v != open.id) {
            return None;
        }
        let view_id = open.id;
        c.view = None;
        let pkt = c
            .reliable
            .enqueue_critical(now, |event_id| Outbound::ViewClose { event_id, view_id })?;
        Some(Send::one(addr, pkt))
    }

    pub(crate) fn view_is_open(&self, id: u32, view: u32) -> bool {
        self.session_by_id(id)
            .is_some_and(|c| c.view.as_ref().is_some_and(|v| v.id == view))
    }

    /// Sends the JSON snapshot of `topic` to the open `view`, raising its revision to `revision` if given. All its parts
    /// or none: a part dropped from a full queue would leave the page a snapshot it cannot read.
    pub(crate) fn send_view_data(
        &mut self,
        id: u32,
        view: u32,
        topic: &str,
        json: &str,
        revision: Option<u32>,
    ) -> Result<Vec<Send>, ViewError> {
        if !view_name_str_ok(topic) {
            return Err(ViewError::BadTopic);
        }
        let bytes = json.as_bytes();
        let parts = bytes.len().div_ceil(VIEW_DATA_LEN).max(1);
        if parts > MAX_VIEW_DATA_PARTS {
            return Err(ViewError::TooLarge);
        }
        let now = self.now;
        let (addr, c) = self.session_by_id_mut(id).ok_or(ViewError::PlayerNotFound)?;
        let open = c.view.as_mut().filter(|v| v.id == view).ok_or(ViewError::NotOpen)?;
        let revision = match revision {
            Some(r) if r < open.revision => return Err(ViewError::StaleRevision(open.revision)),
            Some(r) => r,
            None => open.revision,
        };
        if c.reliable.droppable_room() < parts {
            return Err(ViewError::QueueFull);
        }
        open.revision = revision;
        let mut topic_field = [0u8; VIEW_NAME_LEN];
        topic_field[..topic.len()].copy_from_slice(topic.as_bytes());
        let mut out = Vec::with_capacity(parts);
        for part in 0..parts {
            let chunk = bytes
                .get(part * VIEW_DATA_LEN..((part + 1) * VIEW_DATA_LEN).min(bytes.len()))
                .unwrap_or_default();
            let mut data = [0u8; VIEW_DATA_LEN];
            data[..chunk.len()].copy_from_slice(chunk);
            let pkt = c.reliable.enqueue(now, |event_id| Outbound::ViewData {
                event_id,
                view_id: view,
                revision,
                topic: topic_field,
                part: part as u8,
                parts: parts as u8,
                len: chunk.len() as u16,
                data: Box::new(data),
            });
            out.extend(pkt.map(|p| Send::one(addr, p)));
        }
        Ok(out)
    }

    /// The client's report on its open view: loaded once, or failed (the client closed it already).
    pub(crate) fn accept_view_status(
        &mut self,
        addr: SocketAddr,
        view_id: u32,
        status: u8,
    ) -> Result<(), ViewInputError> {
        let reason = match status {
            VIEW_STATUS_READY => None,
            VIEW_STATUS_DOWNLOAD => Some(ViewCloseReason::Download),
            VIEW_STATUS_INTEGRITY => Some(ViewCloseReason::Integrity),
            VIEW_STATUS_UNAVAILABLE => Some(ViewCloseReason::Unavailable),
            VIEW_STATUS_PAGE => Some(ViewCloseReason::Page),
            _ => return Err(ViewInputError::Status),
        };
        let c = self.session_mut(&addr).ok_or(ViewInputError::NotOpen)?;
        let player = PlayerId(c.player.id);
        let open = c
            .view
            .as_mut()
            .filter(|v| v.id == view_id)
            .ok_or(ViewInputError::NotOpen)?;
        let view = ViewId(view_id);
        match reason {
            None if open.ready => return Err(ViewInputError::State),
            None => {
                open.ready = true;
                self.push_event(GameEvent::ViewReady(ViewReady { player, view }));
            }
            Some(reason) => {
                c.view = None;
                self.push_event(GameEvent::ViewClosed(ViewClosed { player, view, reason }));
            }
        }
        Ok(())
    }

    /// An action of the open, loaded view by its allowlist and schema, at the view's revision.
    pub(crate) fn accept_view_action(
        &mut self,
        addr: SocketAddr,
        view_id: u32,
        revision: u32,
        action: &[u8; VIEW_NAME_LEN],
        count: u8,
        fields: &[u8],
    ) -> Result<(), ViewInputError> {
        let c = self.session_mut(&addr).ok_or(ViewInputError::NotOpen)?;
        let player = PlayerId(c.player.id);
        let open = c
            .view
            .as_ref()
            .filter(|v| v.id == view_id)
            .ok_or(ViewInputError::NotOpen)?;
        if !open.ready {
            return Err(ViewInputError::State);
        }
        let name = padded_text(action).ok_or(ViewInputError::UnknownAction)?;
        let spec = open
            .actions
            .iter()
            .find(|a| a.name == name)
            .ok_or(ViewInputError::UnknownAction)?;
        if revision != open.revision {
            return Err(ViewInputError::Stale);
        }
        let args = read_fields(spec, count, fields).map_err(ViewInputError::Fields)?;
        let action = spec.name.clone();
        self.push_event(GameEvent::ViewAction(ViewActionEvent {
            player,
            view: ViewId(view_id),
            action,
            args,
            revision,
        }));
        Ok(())
    }
}
