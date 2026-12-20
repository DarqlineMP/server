//! Places in the world: distances from players and vehicles, and the players and vehicles near a point.

use std::fmt;

use crate::ids::{PlayerId, VehicleId};
use crate::world_scope::WorldScope;

use super::ServerApi;
use super::error::ApiError;

/// A player or a vehicle: what a distance is measured from or to, and what gives a nearby query its world scope.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WorldEntity {
    Player(PlayerId),
    Vehicle(VehicleId),
}

impl fmt::Display for WorldEntity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Player(id) => write!(f, "player id {}", id.0),
            Self::Vehicle(id) => write!(f, "vehicle id {}", id.0),
        }
    }
}

/// The world scope a nearby query looks in: given, or the one an entity is in when the query runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NearScope {
    Given(WorldScope),
    Of(WorldEntity),
}

/// The offset in meters from point `b` to point `a`.
fn offset(a: [f32; 3], b: [f64; 3]) -> [f64; 3] {
    std::array::from_fn(|i| f64::from(a[i]) - b[i])
}

/// The distance in meters between two points.
fn distance(a: [f32; 3], b: [f64; 3]) -> f64 {
    let [x, y, z] = offset(a, b);
    x.hypot(y).hypot(z)
}

/// The ids of `places` in `scope` within `radius` meters of `point`, nearest first, then by id.
fn near(
    places: impl Iterator<Item = (u32, [f32; 3], WorldScope)>,
    point: [f64; 3],
    radius: f64,
    scope: WorldScope,
) -> Vec<u32> {
    let mut found: Vec<(f64, u32)> = places
        .filter(|&(_, _, s)| s == scope)
        .filter_map(|(id, pos, _)| {
            let d = distance(pos, point);
            // A distance just past the radius can round to it exactly; the squares tell the two apart.
            let inside =
                d < radius || (d == radius && offset(pos, point).iter().map(|o| o * o).sum::<f64>() <= radius * radius);
            inside.then_some((d, id))
        })
        .collect();
    found.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
    found.into_iter().map(|(_, id)| id).collect()
}

impl ServerApi<'_> {
    /// Where `entity` is and the world scope it is in. A player stands where its latest frame put it and has no place
    /// before its first spawn (`PlayerNotSpawned`); a vehicle is at `VehicleView::pos`.
    pub fn entity_place(&self, entity: WorldEntity) -> Result<([f32; 3], WorldScope), ApiError> {
        match entity {
            WorldEntity::Player(id) => {
                let player = self.roster.player_summary(id.0).ok_or(ApiError::PlayerNotFound(id))?;
                if !player.spawned {
                    return Err(ApiError::PlayerNotSpawned(id));
                }
                Ok((player.pos, player.scope))
            }
            WorldEntity::Vehicle(id) => {
                let vehicle = self.roster.vehicle(id.0).ok_or(ApiError::VehicleNotFound(id))?;
                Ok((vehicle.pos, vehicle.scope))
            }
        }
    }

    /// The distance in meters from `entity` to the point `to`, which has no world scope.
    pub fn distance_to_point(&self, entity: WorldEntity, to: [f64; 3]) -> Result<f64, ApiError> {
        let (pos, _) = self.entity_place(entity)?;
        Ok(distance(pos, to))
    }

    /// The distance in meters between two entities of one world scope: `EntitiesApart` when their virtual worlds or
    /// interiors differ, as no distance joins them in the game.
    pub fn distance_between(&self, a: WorldEntity, b: WorldEntity) -> Result<f64, ApiError> {
        let (from, from_scope) = self.entity_place(a)?;
        let (to, to_scope) = self.entity_place(b)?;
        if from_scope != to_scope {
            return Err(ApiError::EntitiesApart(a, b));
        }
        Ok(distance(from, to.map(f64::from)))
    }

    /// The spawned players in `scope` within `radius` meters of `point`, the radius included, nearest first and then by
    /// id. A player stands where its latest frame put it. A scope taken from an entity fails as `entity_place` does.
    pub fn players_near(&self, point: [f64; 3], radius: f64, scope: NearScope) -> Result<Vec<PlayerId>, ApiError> {
        let scope = self.near_scope(scope)?;
        Ok(near(self.roster.spawned_player_positions(), point, radius, scope)
            .into_iter()
            .map(PlayerId)
            .collect())
    }

    /// The vehicles in `scope` within `radius` meters of `point`, the radius included, nearest first and then by id. A
    /// scope taken from an entity fails as `entity_place` does.
    pub fn vehicles_near(&self, point: [f64; 3], radius: f64, scope: NearScope) -> Result<Vec<VehicleId>, ApiError> {
        let scope = self.near_scope(scope)?;
        Ok(near(self.roster.vehicle_positions(), point, radius, scope)
            .into_iter()
            .map(VehicleId)
            .collect())
    }

    fn near_scope(&self, scope: NearScope) -> Result<WorldScope, ApiError> {
        match scope {
            NearScope::Given(scope) => Ok(scope),
            NearScope::Of(entity) => self.entity_place(entity).map(|(_, scope)| scope),
        }
    }
}
