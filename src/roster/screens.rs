//! Screens of resources (ADR 0108): each run's screens hold numbers among its images, announced in `ResourceScreens`;
//! the latest JSON snapshot of each topic of a page screen is kept and sent to every client that does not have it, and
//! the camera of a camera screen to every client in its world scope, whenever its reliable lane has room. See
//! docs/protocol/resources.md §ResourceScreens, §ScreenData, §ScreenCamera.

use super::*;
use crate::client_files::ClientResource;
use crate::protocol::{
    MAX_SCREEN_TOPICS, MAX_VIEW_DATA_PARTS, RESOURCE_SCREENS_BODY_LEN, RESOURCE_SCREENS_PER_PACKET, VIEW_DATA_LEN,
    VIEW_NAME_LEN, put_resource_screen_entry, view_name_str_ok,
};

// Queue room snapshots and cameras of screens leave free: a scoreboard must not hold up the chat line or the teleport
// behind it.
pub(crate) const SCREEN_QUEUE_RESERVE: usize = 32;

/// Where the camera of a camera screen stands (ADR 0108) and the world scope it shows: only players in that scope get it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ScreenCamera {
    pub pos: [f32; 3],
    pub look_at: [f32; 3],
    /// The horizontal field of view, in degrees.
    pub fov: f32,
    pub scope: WorldScope,
}

/// The camera of a camera screen; `rev` is unique to its last change among the changes of screens.
#[derive(Debug, Clone, Copy)]
pub(crate) struct PlacedCamera {
    camera: ScreenCamera,
    rev: u32,
}

// A change of the screens a client waits for.
enum ScreenChange<'a> {
    // The camera of a camera screen, or none to take back the one the client has.
    Camera(u16, Option<PlacedCamera>),
    Snapshot(u16, &'a str, &'a ScreenSnapshot),
}

/// The latest snapshot of one topic of a screen; `rev` is unique to it.
#[derive(Debug, Clone)]
pub(crate) struct ScreenSnapshot {
    pub(crate) json: Arc<str>,
    pub(crate) rev: u32,
}

/// Why a snapshot for a screen was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScreenError {
    UnknownScreen,
    BadTopic,
    TooLarge,
    TooManyTopics,
    /// A snapshot for a camera screen, or a camera for a page screen.
    WrongSource,
}

impl std::fmt::Display for ScreenError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ScreenError::UnknownScreen => f.write_str("no screen of that name"),
            ScreenError::BadTopic => f.write_str("a topic is [a-z0-9_], 1..31 bytes"),
            ScreenError::TooLarge => write!(
                f,
                "the snapshot is over {} KiB of JSON",
                MAX_VIEW_DATA_PARTS * VIEW_DATA_LEN / 1024
            ),
            ScreenError::TooManyTopics => write!(f, "a screen holds snapshots of at most {MAX_SCREEN_TOPICS} topics"),
            ScreenError::WrongSource => f.write_str("a page screen takes snapshots and a camera screen a camera"),
        }
    }
}

impl Roster {
    /// The number screen `screen` of the running resource `resource` holds, and whether it is a camera's.
    pub(crate) fn resource_screen(&self, resource: &str, screen: &str) -> Option<(u16, bool)> {
        let res = self.client_resources.iter().find(|r| r.name == resource)?;
        let camera = res.screens.iter().find(|s| s.name == screen)?.page.is_none();
        Some((self.resource_image(resource, screen)?, camera))
    }

    // The run's `ResourceScreens` packets, right after its manifest: none for a run without screens.
    pub(super) fn screens_packets(&self, res: &ClientResource) -> Vec<(u8, u8, Box<[u8; RESOURCE_SCREENS_BODY_LEN]>)> {
        res.screens
            .chunks(RESOURCE_SCREENS_PER_PACKET)
            .enumerate()
            .map(|(i, screens)| {
                let mut body = Vec::with_capacity(RESOURCE_SCREENS_BODY_LEN);
                for s in screens {
                    let number = self.resource_image(&res.name, &s.name).expect("numbered when added");
                    put_resource_screen_entry(&mut body, number, s.width, s.height, s.page.as_deref());
                }
                let mut entries = Box::new([0u8; RESOURCE_SCREENS_BODY_LEN]);
                entries[..body.len()].copy_from_slice(&body);
                // <= MAX_RESOURCE_SCREENS, checked by the manifest.
                ((i * RESOURCE_SCREENS_PER_PACKET) as u8, screens.len() as u8, entries)
            })
            .collect()
    }

    pub(super) fn enqueue_screens(
        c: &mut Client,
        addr: SocketAddr,
        res: &ClientResource,
        parts: &[(u8, u8, Box<[u8; RESOURCE_SCREENS_BODY_LEN]>)],
        now: Instant,
        out: &mut Vec<Send>,
    ) {
        for (first, count, entries) in parts {
            let pkt = c.reliable.enqueue_critical(now, |event_id| Outbound::ResourceScreens {
                event_id,
                name: super::views::name_field(&res.name),
                generation: res.generation,
                total: res.screens.len() as u8,
                first: *first,
                count: *count,
                entries: entries.clone(),
            });
            out.extend(pkt.map(|p| Send::one(addr, p)));
        }
    }

    /// Keeps `json` as the latest snapshot of `topic` for screen `screen` of the running resource `resource` and sends
    /// it to every client whose lane has room now; the others get the latest one later (`reconcile_screens`).
    pub(crate) fn send_screen_data(
        &mut self,
        resource: &str,
        screen: &str,
        topic: &str,
        json: &str,
    ) -> Result<Vec<Send>, ScreenError> {
        let (number, camera) = self
            .resource_screen(resource, screen)
            .ok_or(ScreenError::UnknownScreen)?;
        if camera {
            return Err(ScreenError::WrongSource);
        }
        if !view_name_str_ok(topic) {
            return Err(ScreenError::BadTopic);
        }
        if json.len().div_ceil(VIEW_DATA_LEN).max(1) > MAX_VIEW_DATA_PARTS {
            return Err(ScreenError::TooLarge);
        }
        let topics = self.screen_data.entry(number).or_default();
        if !topics.contains_key(topic) && topics.len() >= MAX_SCREEN_TOPICS {
            return Err(ScreenError::TooManyTopics);
        }
        self.screen_rev = self.screen_rev.wrapping_add(1).max(1);
        topics.insert(
            topic.to_string(),
            ScreenSnapshot {
                json: json.into(),
                rev: self.screen_rev,
            },
        );
        let mut out = Vec::new();
        self.reconcile_screens(self.now, &mut out);
        Ok(out)
    }

    /// Sends each client what it lacks of the screens while its lane keeps `SCREEN_QUEUE_RESERVE` free. The cameras of
    /// other scopes go back first: a camera shows only to the players of its scope. The cameras of its scope and the
    /// latest snapshots it does not have follow, each snapshot whole, the oldest change first; from the first that does
    /// not fit on, the rest waits for a later pass, so neither a topic or camera that changes every step nor a smaller
    /// change takes the room an older one waits for. A client that had a whole pass since the last change, in the scope
    /// it is in now, is passed over.
    pub(super) fn reconcile_screens(&mut self, now: Instant, out: &mut Vec<Send>) {
        let latest = self.screen_rev;
        let (cameras, data) = (&self.screen_cameras, &self.screen_data);
        for (&addr, c) in self.clients.iter_mut() {
            let scope = c.player.scope;
            if c.screens_seen == Some((latest, scope)) {
                continue;
            }
            let mut changes: Vec<ScreenChange> = c
                .sent_screen_cameras
                .keys()
                .filter(|number| cameras.get(number).is_none_or(|p| p.camera.scope != scope))
                .map(|&number| ScreenChange::Camera(number, None))
                .collect();
            let given = cameras
                .iter()
                .filter(|(number, p)| p.camera.scope == scope && c.sent_screen_cameras.get(number) != Some(&p.rev))
                .map(|(&number, p)| (p.rev, ScreenChange::Camera(number, Some(*p))));
            let snapshots = data
                .iter()
                .flat_map(|(&number, topics)| topics.iter().map(move |(topic, s)| (number, topic, s)))
                .filter(|(number, topic, s)| {
                    c.sent_screen_data.get(number).and_then(|t| t.get(topic.as_str())) != Some(&s.rev)
                })
                .map(|(number, topic, s)| (s.rev, ScreenChange::Snapshot(number, topic, s)));
            let mut waiting: Vec<(u32, ScreenChange)> = given.chain(snapshots).collect();
            // Revisions wrap: the oldest is the farthest behind the latest.
            waiting.sort_by_key(|&(rev, _)| std::cmp::Reverse(latest.wrapping_sub(rev)));
            changes.extend(waiting.into_iter().map(|(_, change)| change));
            let mut whole = true;
            for change in changes {
                let parts = match &change {
                    ScreenChange::Camera(..) => 1,
                    ScreenChange::Snapshot(_, _, s) => s.json.len().div_ceil(VIEW_DATA_LEN).max(1),
                };
                if c.reliable.droppable_room() < parts + SCREEN_QUEUE_RESERVE {
                    whole = false;
                    break;
                }
                match change {
                    ScreenChange::Camera(number, placed) => {
                        let camera = placed.map(|p| p.camera);
                        let Some(pkt) = c.reliable.enqueue(now, |event_id| Outbound::ScreenCamera {
                            event_id,
                            screen: number,
                            active: camera.is_some(),
                            pos: camera.map_or([0.0; 3], |cam| cam.pos),
                            look_at: camera.map_or([0.0; 3], |cam| cam.look_at),
                            fov: camera.map_or(0.0, |cam| cam.fov),
                        }) else {
                            whole = false;
                            break;
                        };
                        out.push(Send::one(addr, pkt));
                        match placed {
                            Some(p) => c.sent_screen_cameras.insert(number, p.rev),
                            None => c.sent_screen_cameras.remove(&number),
                        };
                    }
                    ScreenChange::Snapshot(number, topic, snapshot) => {
                        let bytes = snapshot.json.as_bytes();
                        let mut topic_field = [0u8; VIEW_NAME_LEN];
                        topic_field[..topic.len()].copy_from_slice(topic.as_bytes());
                        for part in 0..parts {
                            let chunk = bytes
                                .get(part * VIEW_DATA_LEN..((part + 1) * VIEW_DATA_LEN).min(bytes.len()))
                                .unwrap_or_default();
                            let mut part_data = [0u8; VIEW_DATA_LEN];
                            part_data[..chunk.len()].copy_from_slice(chunk);
                            let pkt = c.reliable.enqueue(now, |event_id| Outbound::ScreenData {
                                event_id,
                                screen: number,
                                topic: topic_field,
                                part: part as u8,
                                parts: parts as u8,
                                len: chunk.len() as u16,
                                data: Box::new(part_data),
                            });
                            out.extend(pkt.map(|p| Send::one(addr, p)));
                        }
                        c.sent_screen_data
                            .entry(number)
                            .or_default()
                            .insert(topic.to_string(), snapshot.rev);
                    }
                }
            }
            // A pass cut short leaves no mark: the client may come back to the scope of an older mark before the next
            // pass, without the cameras this one took back.
            c.screens_seen = whole.then_some((latest, scope));
        }
    }

    /// Places the camera of camera screen `screen` of the running resource `resource` and sends it to every client in
    /// its world scope, now or once its lane has room (`reconcile_screens`). The camera it had leaves the clients
    /// of its old scope. Placing it where it stands sends nothing.
    pub(crate) fn set_screen_camera(
        &mut self,
        resource: &str,
        screen: &str,
        camera: ScreenCamera,
    ) -> Result<Vec<Send>, ScreenError> {
        let (number, is_camera) = self
            .resource_screen(resource, screen)
            .ok_or(ScreenError::UnknownScreen)?;
        if !is_camera {
            return Err(ScreenError::WrongSource);
        }
        if self.screen_cameras.get(&number).is_some_and(|p| p.camera == camera) {
            return Ok(Vec::new());
        }
        self.screen_rev = self.screen_rev.wrapping_add(1).max(1);
        self.screen_cameras.insert(
            number,
            PlacedCamera {
                camera,
                rev: self.screen_rev,
            },
        );
        let mut out = Vec::new();
        self.reconcile_screens(self.now, &mut out);
        Ok(out)
    }

    // The snapshots and cameras of the screens of the running resource `resource` go, and so does every client's record
    // of them: the run's `ResourceRemove` takes the screens off the clients.
    pub(super) fn release_screen_data(&mut self, res: &ClientResource) {
        let numbers: HashSet<u16> = res
            .screens
            .iter()
            .filter_map(|s| self.resource_image(&res.name, &s.name))
            .collect();
        self.screen_data.retain(|number, _| !numbers.contains(number));
        self.screen_cameras.retain(|number, _| !numbers.contains(number));
        for c in self.clients.values_mut() {
            c.sent_screen_data.retain(|number, _| !numbers.contains(number));
            c.sent_screen_cameras.retain(|number, _| !numbers.contains(number));
        }
    }
}
