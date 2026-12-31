//! The game's interior entrances (ADR 0141): which are open, and the way through one after the gamemode was asked.

use tracing::info;

use super::{ApiError, ServerApi};
use crate::entrances::{self, Door};
use crate::event::EntranceUse;
use crate::send::Send;

/// Where a player who went through an entrance stands.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EntranceLanding {
    pub pos: [f32; 3],
    /// Degrees.
    pub heading: f32,
    pub interior: i32,
}

impl From<&Door> for EntranceLanding {
    fn from(door: &Door) -> Self {
        Self {
            pos: door.landing,
            heading: door.heading,
            interior: door.interior,
        }
    }
}

/// One of the game's interior entrances.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EntranceView {
    /// From 1.
    pub id: u32,
    /// The name the game shows for the place, empty when it has none.
    pub name: &'static str,
    /// The marker outside.
    pub pos: [f32; 3],
    /// The interior that marker is in: 0 on the street.
    pub interior: i32,
    /// Where one lands going in, and coming out.
    pub inside: EntranceLanding,
    pub outside: EntranceLanding,
    pub open: bool,
}

impl ServerApi<'_> {
    /// The game's interior entrances, in the order of their ids.
    pub fn entrances(&self) -> Vec<EntranceView> {
        (1..=entrances::all().len() as u32)
            .filter_map(|id| self.entrance(id))
            .collect()
    }

    pub fn entrance(&self, id: u32) -> Option<EntranceView> {
        let index = entrance_index(id)?;
        let entrance = entrances::all()[usize::from(index)];
        Some(EntranceView {
            id,
            name: entrance.name,
            pos: entrance.outside.center,
            interior: entrance.outside.interior,
            inside: (&entrance.inside).into(),
            outside: (&entrance.outside).into(),
            open: self.roster.entrance_open(index),
        })
    }

    /// Opens or shuts the entrances `ids`, or every one (None), to everyone. An id of none changes nothing at all.
    pub fn set_entrances_open(&mut self, open: bool, ids: Option<&[u32]>) -> Result<Vec<Send>, ApiError> {
        let entrances: Vec<u16> = match ids {
            Some(ids) => ids
                .iter()
                .map(|&id| entrance_index(id).ok_or(ApiError::EntranceNotFound(id)))
                .collect::<Result<_, _>>()?,
            None => (0..entrances::all().len() as u16).collect(),
        };
        Ok(self.roster.set_entrances_open(&entrances, open))
    }

    /// Whether the player of the request can still go through: asked before the gamemode is, which may charge for it.
    pub(crate) fn entrance_use_holds(&self, request: &EntranceUse) -> bool {
        self.roster.entrance_use_holds(request)
    }

    /// Puts the player of an `allowed` request through if it still stands there; a refused one stays, and is asked about
    /// again once it has stepped out of the marker.
    pub(crate) fn resolve_entrance_use(&mut self, request: EntranceUse, allowed: bool) -> Vec<Send> {
        let (player, passage) = (request.player.0, request.passage);
        let id = passage.entrance + 1;
        if !allowed || !self.roster.entrance_use_holds(&request) {
            info!("[ENTRANCE] player {player} not let through entrance {id}");
            return Vec::new();
        }
        match self.roster.go_through(player, passage) {
            Ok(out) => {
                info!(
                    leaving = passage.leaving,
                    "[ENTRANCE] player {player} through entrance {id}"
                );
                out
            }
            Err(e) => {
                let why = ApiError::reliable(request.player)(e);
                info!("[ENTRANCE] player {player} not moved through entrance {id}: {why}");
                Vec::new()
            }
        }
    }
}

fn entrance_index(id: u32) -> Option<u16> {
    let index = u16::try_from(id.checked_sub(1)?).ok()?;
    (usize::from(index) < entrances::all().len()).then_some(index)
}
