//! HUD pages of resources (ADR 0123): a run with one announces it in `ResourceHud` after its manifest; the latest JSON
//! snapshot of each topic for all players, and of each player's own, is kept and sent to every client that does not have
//! it whenever its reliable lane has room. See docs/protocol/resources.md §ResourceHud, §HudData.

use super::screens::{SCREEN_QUEUE_RESERVE, ScreenSnapshot};
use super::*;
use crate::client_files::ClientResource;
use crate::protocol::{
    CLIENT_PATH_LEN, HUD_FLAG_CHAT, MAX_HUD_TOPICS, MAX_VIEW_DATA_PARTS, VIEW_DATA_LEN, VIEW_NAME_LEN, view_name_str_ok,
};

/// Why a snapshot for a HUD page was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HudError {
    NoHudPage,
    BadTopic,
    TooLarge,
    TooManyTopics,
    PlayerNotFound,
}

impl std::fmt::Display for HudError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            HudError::NoHudPage => f.write_str("the resource declares no [client].hud page"),
            HudError::BadTopic => f.write_str("a topic is [a-z0-9_], 1..31 bytes"),
            HudError::TooLarge => write!(
                f,
                "the snapshot is over {} KiB of JSON",
                MAX_VIEW_DATA_PARTS * VIEW_DATA_LEN / 1024
            ),
            HudError::TooManyTopics => write!(
                f,
                "a HUD page holds snapshots of at most {MAX_HUD_TOPICS} topics for all players and {MAX_HUD_TOPICS} of \
                 each player's own"
            ),
            HudError::PlayerNotFound => f.write_str("no such player"),
        }
    }
}

// A snapshot a client waits for: its resource, topic, JSON and revision.
struct Waiting {
    resource: String,
    topic: String,
    json: Arc<str>,
    rev: u32,
}

impl Roster {
    /// Announces the HUD page of `res`, if it has one, after its manifest; the client's record of what it was sent of
    /// the resource's snapshots starts over, as the page of a new run starts without them.
    pub(super) fn enqueue_hud(
        c: &mut Client,
        addr: SocketAddr,
        res: &ClientResource,
        now: Instant,
        out: &mut Vec<Send>,
    ) {
        let Some(hud) = &res.hud else {
            return;
        };
        let mut page = [0u8; CLIENT_PATH_LEN];
        page[..hud.page.len()].copy_from_slice(hud.page.as_bytes());
        let pkt = c.reliable.enqueue_critical(now, |event_id| Outbound::ResourceHud {
            event_id,
            name: super::views::name_field(&res.name),
            generation: res.generation,
            page,
            flags: if hud.chat { HUD_FLAG_CHAT } else { 0 },
        });
        out.extend(pkt.map(|p| Send::one(addr, p)));
        c.sent_hud.insert(res.name.clone(), HashMap::new());
        c.huds_seen = None;
    }

    /// Keeps `json` as the latest snapshot of `topic` for the HUD page of the running resource `resource`, for every
    /// player or for `player` alone, and sends it to each client whose lane has room now; the others get the latest one
    /// later (`reconcile_huds`).
    pub(crate) fn send_hud_data(
        &mut self,
        resource: &str,
        player: Option<u32>,
        topic: &str,
        json: &str,
    ) -> Result<Vec<Send>, HudError> {
        if !self
            .client_resources
            .iter()
            .any(|r| r.name == resource && r.hud.is_some())
        {
            return Err(HudError::NoHudPage);
        }
        if !view_name_str_ok(topic) {
            return Err(HudError::BadTopic);
        }
        if json.len().div_ceil(VIEW_DATA_LEN).max(1) > MAX_VIEW_DATA_PARTS {
            return Err(HudError::TooLarge);
        }
        let fits = |topics: Option<&BTreeMap<String, ScreenSnapshot>>| {
            topics.is_none_or(|t| t.contains_key(topic) || t.len() < MAX_HUD_TOPICS)
        };
        let now = self.now;
        let mut out = Vec::new();
        match player {
            None => {
                if !fits(self.hud_data.get(resource)) {
                    return Err(HudError::TooManyTopics);
                }
                self.hud_rev = self.hud_rev.wrapping_add(1).max(1);
                self.hud_global_rev = self.hud_rev;
                let snapshot = ScreenSnapshot {
                    json: json.into(),
                    rev: self.hud_rev,
                };
                self.hud_data
                    .entry(resource.to_string())
                    .or_default()
                    .insert(topic.to_string(), snapshot);
                self.reconcile_huds(now, &mut out);
            }
            Some(id) => {
                let (&addr, c) = self.clients.entry_by_id_mut(id).ok_or(HudError::PlayerNotFound)?;
                if !fits(c.hud_own.get(resource)) {
                    return Err(HudError::TooManyTopics);
                }
                self.hud_rev = self.hud_rev.wrapping_add(1).max(1);
                let snapshot = ScreenSnapshot {
                    json: json.into(),
                    rev: self.hud_rev,
                };
                c.hud_own
                    .entry(resource.to_string())
                    .or_default()
                    .insert(topic.to_string(), snapshot);
                c.hud_dirty = true;
                Self::reconcile_hud_client(
                    addr,
                    c,
                    &self.hud_data,
                    self.hud_rev,
                    self.hud_global_rev,
                    now,
                    &mut out,
                );
            }
        }
        Ok(out)
    }

    /// Sends each client what it lacks of the HUD pages' snapshots while its lane keeps `SCREEN_QUEUE_RESERVE` free.
    pub(super) fn reconcile_huds(&mut self, now: Instant, out: &mut Vec<Send>) {
        let (latest, global) = (self.hud_rev, self.hud_global_rev);
        for (&addr, c) in self.clients.iter_mut() {
            Self::reconcile_hud_client(addr, c, &self.hud_data, latest, global, now, out);
        }
    }

    // For one client: of each topic of each HUD page announced to it, the newer of the snapshot for all players and its
    // own, when it was not sent that one; each whole, the oldest first; from the first that does not fit on, the rest
    // waits for a later pass, so a topic that changes every step does not take the room an older one waits for. A client
    // that had a whole pass since the last change for all players and has no own change since is passed over.
    fn reconcile_hud_client(
        addr: SocketAddr,
        c: &mut Client,
        data: &HashMap<String, BTreeMap<String, ScreenSnapshot>>,
        latest: u32,
        global: u32,
        now: Instant,
        out: &mut Vec<Send>,
    ) {
        if c.huds_seen == Some(global) && !c.hud_dirty {
            return;
        }
        // Revisions wrap: the oldest is the farthest behind the latest.
        let age = |rev: u32| latest.wrapping_sub(rev);
        let mut waiting = Vec::new();
        for (resource, sent) in &c.sent_hud {
            let all = data.get(resource);
            let own = c.hud_own.get(resource);
            let mut topics: BTreeSet<&String> = all.into_iter().flat_map(|t| t.keys()).collect();
            topics.extend(own.into_iter().flat_map(|t| t.keys()));
            for topic in topics {
                let newest = [all.and_then(|t| t.get(topic)), own.and_then(|t| t.get(topic))]
                    .into_iter()
                    .flatten()
                    .min_by_key(|s| age(s.rev))
                    .expect("the topic is in one of them");
                if sent.get(topic) != Some(&newest.rev) {
                    waiting.push(Waiting {
                        resource: resource.clone(),
                        topic: topic.clone(),
                        json: newest.json.clone(),
                        rev: newest.rev,
                    });
                }
            }
        }
        waiting.sort_by_key(|w| std::cmp::Reverse(age(w.rev)));
        let mut whole = true;
        for w in waiting {
            let parts = w.json.len().div_ceil(VIEW_DATA_LEN).max(1);
            if c.reliable.droppable_room() < parts + SCREEN_QUEUE_RESERVE {
                whole = false;
                break;
            }
            let bytes = w.json.as_bytes();
            let mut topic = [0u8; VIEW_NAME_LEN];
            topic[..w.topic.len()].copy_from_slice(w.topic.as_bytes());
            let name = super::views::name_field(&w.resource);
            for part in 0..parts {
                let chunk = bytes
                    .get(part * VIEW_DATA_LEN..((part + 1) * VIEW_DATA_LEN).min(bytes.len()))
                    .unwrap_or_default();
                let mut part_data = [0u8; VIEW_DATA_LEN];
                part_data[..chunk.len()].copy_from_slice(chunk);
                let pkt = c.reliable.enqueue(now, |event_id| Outbound::HudData {
                    event_id,
                    name,
                    topic,
                    part: part as u8,
                    parts: parts as u8,
                    len: chunk.len() as u16,
                    data: Box::new(part_data),
                });
                out.extend(pkt.map(|p| Send::one(addr, p)));
            }
            if let Some(sent) = c.sent_hud.get_mut(&w.resource) {
                sent.insert(w.topic, w.rev);
            }
        }
        c.huds_seen = whole.then_some(global);
        c.hud_dirty = !whole;
    }

    // The snapshots of the HUD page of the running resource `name` go, and so does every client's record of them: the
    // run's `ResourceRemove` takes the page off the clients.
    pub(super) fn release_hud(&mut self, name: &str) {
        self.hud_data.remove(name);
        for c in self.clients.values_mut() {
            c.sent_hud.remove(name);
            c.hud_own.remove(name);
        }
    }
}
