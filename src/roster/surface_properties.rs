//! Properties of the game's surfaces (ADR 0110): each resource holds at most one value a surface, the latest set
//! applies, and every client writes it to its game's table of surfaces.

use super::*;
use crate::protocol::{
    MAX_SURFACE_PROPERTIES, SURFACE_PROPERTIES_BODY_LEN, SURFACE_PROPERTIES_PER_PACKET, SurfaceProperties,
    put_surface_properties_entry,
};

/// Properties a resource set for a surface.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct SurfaceValue {
    surface: u8,
    owner: u32,
    properties: SurfaceProperties,
}

/// The properties past `MAX_SURFACE_PROPERTIES` values were refused; nothing changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct TooManySurfaceProperties;

impl Roster {
    /// The properties `surface` has now: the latest set; None while it keeps the game's.
    pub(crate) fn surface_properties(&self, surface: u8) -> Option<SurfaceProperties> {
        self.surface_properties
            .iter()
            .rev()
            .find(|p| p.surface == surface)
            .map(|p| p.properties)
    }

    /// Gives `surface` the properties (checked by the caller) in the name of `owner`, in place of the ones `owner` set
    /// before, as the latest; every connection gets them when the surface's properties change.
    pub(crate) fn set_surface_properties(
        &mut self,
        surface: u8,
        owner: u32,
        properties: SurfaceProperties,
    ) -> Result<Vec<Send>, TooManySurfaceProperties> {
        let held = self
            .surface_properties
            .iter()
            .position(|p| p.surface == surface && p.owner == owner);
        if held.is_none() && self.surface_properties.len() >= MAX_SURFACE_PROPERTIES {
            return Err(TooManySurfaceProperties);
        }
        let before = self.surface_properties(surface);
        if let Some(i) = held {
            self.surface_properties.remove(i);
        }
        self.surface_properties.push(SurfaceValue {
            surface,
            owner,
            properties,
        });
        let now = self.surface_properties(surface);
        if now == before {
            return Ok(Vec::new());
        }
        Ok(self.send_surface_changes(&[(surface, now.unwrap_or_default())]))
    }

    /// Takes away the properties `owner` set for `surface`, if any: the ones set before apply again, or the game's.
    pub(crate) fn reset_surface_properties(&mut self, surface: u8, owner: u32) -> Vec<Send> {
        self.remove_surface_properties(&BTreeSet::from([surface]), |p| p.surface == surface && p.owner == owner)
    }

    /// Takes away every value `owner` set: `owner` stopped.
    pub(crate) fn reset_surface_properties_of(&mut self, owner: u32) -> Vec<Send> {
        let surfaces: BTreeSet<u8> = self
            .surface_properties
            .iter()
            .filter(|p| p.owner == owner)
            .map(|p| p.surface)
            .collect();
        self.remove_surface_properties(&surfaces, |p| p.owner == owner)
    }

    /// Every surface's properties in force, for one player after its connect, before it enters the world.
    pub(crate) fn send_surface_properties(&mut self, id: u32) -> Vec<Send> {
        let surfaces: BTreeSet<u8> = self.surface_properties.iter().map(|p| p.surface).collect();
        let all: Vec<(u8, SurfaceProperties)> = surfaces
            .into_iter()
            .filter_map(|s| self.surface_properties(s).map(|p| (s, p)))
            .collect();
        let now = self.now;
        let Some((&addr, c)) = self.clients.entry_by_id_mut(id) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        enqueue_surface_properties(c, addr, &all, now, &mut out);
        out
    }

    /// The changes a resource dispatch made, in parts to every connection: called at the end of its stream batch.
    pub(crate) fn flush_surface_changes(&mut self) -> Vec<Send> {
        let changes: Vec<(u8, SurfaceProperties)> = std::mem::take(&mut self.surface_changes).into_iter().collect();
        self.broadcast_surface_properties(&changes)
    }

    // Removes the values `gone` takes, of the surfaces `surfaces`, and sends the surfaces whose properties in force
    // changed.
    fn remove_surface_properties(
        &mut self,
        surfaces: &BTreeSet<u8>,
        gone: impl Fn(&SurfaceValue) -> bool,
    ) -> Vec<Send> {
        let before: Vec<(u8, Option<SurfaceProperties>)> =
            surfaces.iter().map(|&s| (s, self.surface_properties(s))).collect();
        self.surface_properties.retain(|p| !gone(p));
        let changed: Vec<(u8, SurfaceProperties)> = before
            .into_iter()
            .filter_map(|(s, was)| {
                let now = self.surface_properties(s);
                (now != was).then(|| (s, now.unwrap_or_default()))
            })
            .collect();
        self.send_surface_changes(&changed)
    }

    // Inside a resource dispatch the changes wait for its end, the latest of each surface, as model physics do; outside
    // it they go at once, in parts of many surfaces.
    fn send_surface_changes(&mut self, entries: &[(u8, SurfaceProperties)]) -> Vec<Send> {
        if entries.is_empty() {
            return Vec::new();
        }
        if self.stream_batch_active() {
            self.surface_changes.extend(entries.iter().copied());
            return Vec::new();
        }
        self.broadcast_surface_properties(entries)
    }

    fn broadcast_surface_properties(&mut self, entries: &[(u8, SurfaceProperties)]) -> Vec<Send> {
        // Every resource dispatch ends its stream batch here, mostly with no changes: no walk over the connections.
        if entries.is_empty() {
            return Vec::new();
        }
        let now = self.now;
        let mut out = Vec::new();
        for (&addr, c) in self.clients.iter_mut() {
            enqueue_surface_properties(c, addr, entries, now, &mut out);
        }
        out
    }
}

// Critical: a dropped part leaves a player's vehicles, shots and steps on other surfaces than everyone else's.
fn enqueue_surface_properties(
    c: &mut Client,
    addr: SocketAddr,
    entries: &[(u8, SurfaceProperties)],
    now: Instant,
    out: &mut Vec<Send>,
) {
    for part in entries.chunks(SURFACE_PROPERTIES_PER_PACKET) {
        let mut body = Vec::with_capacity(SURFACE_PROPERTIES_BODY_LEN);
        for (surface, properties) in part {
            put_surface_properties_entry(&mut body, *surface, properties);
        }
        body.resize(SURFACE_PROPERTIES_BODY_LEN, 0);
        let entries: [u8; SURFACE_PROPERTIES_BODY_LEN] = body.try_into().expect("part fits the body");
        let pkt = c
            .reliable
            .enqueue_critical(now, |event_id| Outbound::SurfaceProperties {
                event_id,
                count: part.len() as u8,
                entries: Box::new(entries),
            });
        out.extend(pkt.map(|p| Send::one(addr, p)));
    }
}
