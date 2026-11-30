//! The client parts of the running resources and the resource view of each connection. A manifest reaches every
//! connection before any view of its run can; a view is one per connection and takes actions only by the allowlist its
//! resource declared. See docs/protocol/resources.md §ResourceFiles, §ViewOpen.

use std::net::SocketAddr;
use std::sync::Arc;

use super::Roster;
use crate::client_files::ClientResource;
use crate::event::{GameEvent, ViewActionEvent, ViewClosed, ViewReady};
use crate::ids::{PlayerId, ViewId};
use crate::protocol::{
    CLIENT_PATH_LEN, MAX_RUNNING_CLIENT_FILES, MAX_RUNNING_CLIENT_RESOURCES, MAX_RUNNING_CLIENT_SIZE,
    MAX_VIEW_DATA_PARTS, Outbound, RESOURCE_MODEL_NUMBERS, RESOURCE_MODELS_BODY_LEN, RESOURCE_MODELS_PER_PACKET,
    RESOURCE_NAME_LEN, VIEW_DATA_LEN, VIEW_NAME_LEN, VIEW_ORIGINS_LEN, VIEW_STATUS_DOWNLOAD, VIEW_STATUS_INTEGRITY,
    VIEW_STATUS_PAGE, VIEW_STATUS_READY, VIEW_STATUS_UNAVAILABLE, padded_text, put_resource_model_entry,
    view_name_str_ok,
};
use crate::send::Send;
use crate::views::{OpenView, ViewCloseReason, ViewFieldsError, ViewParams, read_fields};

/// Why a resource's view call did nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ViewError {
    PlayerNotFound,
    QueueFull,
    /// The resource has no client files running.
    NoClientFiles,
    /// The entry is not one of its client files.
    NoEntry,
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

fn name_field(name: &str) -> [u8; RESOURCE_NAME_LEN] {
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
                    put_resource_model_entry(&mut body, number, m.base, m.file);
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

    /// Whether the model numbers and the client file limits other runs leave hold `res`; why not when they do not.
    pub(crate) fn resource_models_fit(&self, res: &ClientResource) -> Result<(), &'static str> {
        if self.free_model_numbers(res).len() < res.models.len() {
            return Err("the running resources hold every resource model number");
        }
        let others = || self.client_resources.iter().filter(|r| r.name != res.name);
        if others().count() + 1 > MAX_RUNNING_CLIENT_RESOURCES {
            return Err("the server runs as many resources with client files as a client holds");
        }
        if others().map(|r| r.files.len()).sum::<usize>() + res.files.len() > MAX_RUNNING_CLIENT_FILES {
            return Err("the running resources would pass the client file limit of the server");
        }
        if others().map(|r| r.size()).sum::<u64>() + res.size() > MAX_RUNNING_CLIENT_SIZE {
            return Err("the running resources would pass the client file size limit of the server");
        }
        Ok(())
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
            self.objects.set_resource_model(number, Some(m.reach));
        }
        self.client_resources.retain(|r| r.name != res.name);
        let models = self.models_parts(&res);
        let now = self.now;
        let mut out = Vec::new();
        for (&addr, c) in self.clients.iter_mut() {
            Self::enqueue_manifest(c, addr, &res, now, &mut out);
            Self::enqueue_models(c, addr, &res, &models, now, &mut out);
        }
        self.client_resources.push(res);
        Some(out)
    }

    fn release_resource_models(&mut self, resource: &str) {
        for number in self.resource_model_numbers(resource) {
            self.objects.set_resource_model(number, None);
        }
        self.resource_models.retain(|(r, _, _)| r != resource);
    }

    /// Takes a run's client files back: its views close with it, on the client by the same packet.
    pub(crate) fn remove_client_resource(&mut self, name: &str) -> Vec<Send> {
        let Some(at) = self.client_resources.iter().position(|r| r.name == name) else {
            return Vec::new();
        };
        let res = self.client_resources.remove(at);
        self.release_resource_models(name);
        let field = name_field(name);
        let now = self.now;
        let mut out = Vec::new();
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
        let Some((&addr, c)) = self.clients.entry_by_id_mut(id) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for (res, models) in resources.iter().zip(&models) {
            Self::enqueue_manifest(c, addr, res, now, &mut out);
            Self::enqueue_models(c, addr, res, models, now, &mut out);
        }
        out
    }

    /// Opens `params` on the client of the player or of the connection in PreAuth `id`, replacing the open view (whose
    /// resource hears `replaced`). Critical, as a dialog is. A connection in PreAuth gets the resource's manifest first, as
    /// no other is announced to it, and the auth sites the view may `fetch` (ADR 0055).
    pub(crate) fn open_view(&mut self, id: u32, params: &ViewParams) -> Result<(u32, Vec<Send>), ViewError> {
        let res = self
            .client_resources
            .iter()
            .find(|r| r.name == params.resource)
            .ok_or(ViewError::NoClientFiles)?
            .clone();
        if res.file(&params.entry).is_none() {
            return Err(ViewError::NoEntry);
        }
        let view_id = self.next_view_id;
        let now = self.now;
        let pending = self.clients.by_id(id).is_none();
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
        entry[..params.entry.len()].copy_from_slice(params.entry.as_bytes());
        let pkt = c
            .reliable
            .enqueue_critical(now, |event_id| Outbound::ViewOpen {
                event_id,
                view_id,
                name: name_field(&res.name),
                generation: res.generation,
                entry,
                input: params.input.wire(),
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
