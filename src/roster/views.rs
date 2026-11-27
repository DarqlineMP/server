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
    CLIENT_PATH_LEN, MAX_VIEW_DATA_PARTS, Outbound, RESOURCE_FILES_BODY_LEN, RESOURCE_FILES_PER_PACKET,
    RESOURCE_NAME_LEN, VIEW_DATA_LEN, VIEW_NAME_LEN, VIEW_ORIGINS_LEN, VIEW_STATUS_DOWNLOAD, VIEW_STATUS_INTEGRITY,
    VIEW_STATUS_PAGE, VIEW_STATUS_READY, VIEW_STATUS_UNAVAILABLE, padded_text, put_client_file_entry, view_name_str_ok,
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

// One `ResourceFiles` worth of entries.
struct ManifestChunk {
    total: u8,
    first: u8,
    count: u8,
    entries: [u8; RESOURCE_FILES_BODY_LEN],
}

fn manifest_chunks(res: &ClientResource) -> Vec<ManifestChunk> {
    let total = res.files.len() as u8; // <= MAX_CLIENT_FILES, checked at load
    res.files
        .chunks(RESOURCE_FILES_PER_PACKET)
        .enumerate()
        .map(|(i, files)| {
            let mut body = Vec::with_capacity(RESOURCE_FILES_BODY_LEN);
            for f in files {
                put_client_file_entry(&mut body, &f.path, f.bytes.len() as u32, &f.sha256);
            }
            let mut entries = [0u8; RESOURCE_FILES_BODY_LEN];
            entries[..body.len()].copy_from_slice(&body);
            ManifestChunk {
                total,
                first: (i * RESOURCE_FILES_PER_PACKET) as u8,
                count: files.len() as u8,
                entries,
            }
        })
        .collect()
}

impl Roster {
    // Critical, every chunk: a client missing one has no manifest and cannot open a view of the run.
    fn enqueue_manifest(
        c: &mut super::Client,
        addr: SocketAddr,
        res: &ClientResource,
        chunks: &[ManifestChunk],
        now: std::time::Instant,
        out: &mut Vec<Send>,
    ) {
        let name = name_field(&res.name);
        for chunk in chunks {
            let pkt = c.reliable.enqueue_critical(now, |event_id| Outbound::ResourceFiles {
                event_id,
                name,
                generation: res.generation,
                total: chunk.total,
                first: chunk.first,
                count: chunk.count,
                entries: Box::new(chunk.entries),
            });
            out.extend(pkt.map(|p| Send::one(addr, p)));
        }
    }

    /// Announces a run's client files to every connection; a newcomer gets them on connect.
    pub(crate) fn add_client_resource(&mut self, res: Arc<ClientResource>) -> Vec<Send> {
        self.client_resources.retain(|r| r.name != res.name);
        let chunks = manifest_chunks(&res);
        let now = self.now;
        let mut out = Vec::new();
        for (&addr, c) in self.clients.iter_mut() {
            Self::enqueue_manifest(c, addr, &res, &chunks, now, &mut out);
        }
        self.client_resources.push(res);
        out
    }

    /// Takes a run's client files back: its views close with it, on the client by the same packet.
    pub(crate) fn remove_client_resource(&mut self, name: &str) -> Vec<Send> {
        let Some(at) = self.client_resources.iter().position(|r| r.name == name) else {
            return Vec::new();
        };
        let res = self.client_resources.remove(at);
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
        let Some((&addr, c)) = self.clients.entry_by_id_mut(id) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for res in &resources {
            Self::enqueue_manifest(c, addr, res, &manifest_chunks(res), now, &mut out);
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
            Self::enqueue_manifest(c, addr, &res, &manifest_chunks(&res), now, &mut out);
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
