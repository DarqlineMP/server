//! Edit sessions and map documents (ADR 0043).

use std::time::Duration;

use crate::effects::EffectOwner;

use crate::event::EditEntity;
use crate::ids::{
    BlipId, BuildingRemovalId, ColshapeId, EffectId, GangZoneId, LabelId, MarkerId, ObjectId, PickupId, PlayerId,
    VehicleId,
};
use crate::maps::{MapDocument, MapModel, MapObject, MapPickup, MapVehicle};
use crate::objects::{ObjectParent, ObjectSpec};
use crate::pickups::PickupSpec;
use crate::protocol::VEHICLE_FULL_HEALTH;
use crate::protocol::{StudioFormHead, StudioItem, StudioRow, StudioRowsHead, StudioState};
use crate::protocol::{edit_camera_ok, edit_snap_ok};
use crate::roster::{EditError, EditTarget, EditUpdate, StudioError};
use crate::send::Send;
use crate::vehicles::{VehicleParam, VehicleSpec};
use crate::world_elements::Attach;
use crate::world_scope::WorldScope;

use super::ServerApi;
use super::effects::EffectParams;
use super::elements::{BlipParams, BuildingRemovalParams, GangZoneParams, LabelParams, MarkerParams};
use super::error::ApiError;

/// What `load_map` created, in the document's order of each section.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoadedMap {
    pub objects: Vec<ObjectId>,
    pub vehicles: Vec<VehicleId>,
    pub pickups: Vec<PickupId>,
    pub labels: Vec<LabelId>,
    pub blips: Vec<BlipId>,
    pub markers: Vec<MarkerId>,
    pub gang_zones: Vec<GangZoneId>,
    pub building_removals: Vec<BuildingRemovalId>,
    pub effects: Vec<EffectId>,
    pub colshapes: Vec<ColshapeId>,
}

impl From<EditEntity> for EditTarget {
    fn from(entity: EditEntity) -> Self {
        match entity {
            EditEntity::Object(id) => EditTarget::Object(id.0),
            EditEntity::Vehicle(id) => EditTarget::Vehicle(id.0),
            EditEntity::Pickup(id) => EditTarget::Pickup(id.0),
            EditEntity::GangZone(id) => EditTarget::GangZone(id.0),
            EditEntity::Colshape(id) => EditTarget::Colshape(id.0),
        }
    }
}

/// A change to an edit session: `None` leaves the field, `selected` `Some(None)` clears the selection.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct EditParams {
    pub grid: Option<f32>,
    pub angle: Option<f32>,
    pub pick: Option<bool>,
    pub selected: Option<Option<EditEntity>>,
    /// `begin_edit` only: where the camera starts, a position and a view direction.
    pub camera: Option<([f32; 3], [f32; 3])>,
}

impl ServerApi<'_> {
    /// Opens the player's edit session. Its camera flies free and its controls are taken until `end_edit`, its death or its
    /// departure. `grid` in meters and `angle` in degrees are the tool's snap, 0 = none.
    /// `camera`, a position and a view direction, is where the session's camera starts; None leaves it where the player
    /// looks.
    pub fn begin_edit(
        &mut self,
        id: PlayerId,
        grid: f32,
        angle: f32,
        camera: Option<([f32; 3], [f32; 3])>,
    ) -> Result<Vec<Send>, ApiError> {
        if !edit_snap_ok(grid, angle) {
            return Err(ApiError::InvalidEdit("the snap is out of range"));
        }
        if camera.is_some_and(|(pos, front)| !edit_camera_ok(pos, front)) {
            return Err(ApiError::InvalidEdit(
                "the camera is out of the world or has no direction",
            ));
        }
        self.roster
            .begin_edit(id.0, grid, angle, camera)
            .map_err(|e| Self::edit_error(id, e))
    }

    /// Closes the session. Without one: no sends.
    pub fn end_edit(&mut self, id: PlayerId) -> Vec<Send> {
        self.roster.end_edit(id.0).unwrap_or_default()
    }

    pub fn update_edit(&mut self, id: PlayerId, params: EditParams) -> Result<Vec<Send>, ApiError> {
        let grid = params.grid.unwrap_or(0.0);
        let angle = params.angle.unwrap_or(0.0);
        if !edit_snap_ok(grid, angle) {
            return Err(ApiError::InvalidEdit("the snap is out of range"));
        }
        let update = EditUpdate {
            grid: params.grid,
            angle: params.angle,
            pick: params.pick,
            selected: params.selected.map(|s| s.map(EditTarget::from)),
        };
        self.roster
            .update_edit(id.0, update)
            .map_err(|e| Self::edit_error(id, e))
    }

    #[cfg(test)]
    pub(crate) fn object_room(&self) -> usize {
        self.roster.object_room()
    }

    #[cfg(test)]
    pub(crate) fn object_scope(&self, id: ObjectId) -> Option<WorldScope> {
        self.roster.object_spec(id.0).map(|s| s.scope)
    }

    pub fn has_edit_session(&self, id: PlayerId) -> bool {
        self.roster.has_edit_session(id.0)
    }

    /// Where the player's session camera was last reported and where it looks, by the client's word; None without one.
    pub fn edit_camera(&self, id: PlayerId) -> Option<([f32; 3], [f32; 3])> {
        self.roster.edit_camera(id.0)
    }

    /// Sends the object to the player again: what a commit proposed leaves its copy, applied or not.
    pub fn resend_object(&mut self, id: PlayerId, object: ObjectId) -> Vec<Send> {
        self.roster.resend_object(id.0, object.0)
    }

    /// Sends the player the vehicle's pose again, unless it moved since the proposal at `rev` (the move went out to every
    /// copy): what a commit proposed leaves the editor's copy, applied or not.
    pub fn resend_vehicle_pose(&mut self, id: PlayerId, vehicle: VehicleId, rev: u16) -> Vec<Send> {
        if self.roster.vehicle_pose_rev(vehicle.0) != Some(rev) {
            return Vec::new();
        }
        self.roster.resend_vehicle_pose(id.0, vehicle.0).into_iter().collect()
    }

    /// Sends the player the pickup again, unless it moved since the proposal at `rev`, as `resend_vehicle_pose`.
    pub fn resend_pickup_pose(&mut self, id: PlayerId, pickup: PickupId, rev: u32) -> Vec<Send> {
        if self.roster.pickup_pose_rev(pickup.0) != Some(rev) {
            return Vec::new();
        }
        self.roster.resend_pickup_pose(id.0, pickup.0).into_iter().collect()
    }

    /// Refuses a click on an entity the session's resource does not own. A selection goes to none; a pick leaves the
    /// selection as it was and the pick still asked for, as the resource left them.
    pub fn refuse_edit_pick(&mut self, id: PlayerId, entity: EditEntity, pick: bool) -> Vec<Send> {
        if pick {
            let update = EditUpdate {
                pick: Some(true),
                ..EditUpdate::default()
            };
            return self.roster.update_edit(id.0, update).unwrap_or_default();
        }
        let update = EditUpdate {
            selected: Some(None),
            ..EditUpdate::default()
        };
        let mut sends = self.roster.update_edit(id.0, update).unwrap_or_default();
        match entity {
            EditEntity::Object(object) => sends.extend(self.resend_object(id, object)),
            EditEntity::Vehicle(vehicle) => sends.extend(self.roster.resend_vehicle_pose(id.0, vehicle.0)),
            EditEntity::Pickup(pickup) => sends.extend(self.roster.resend_pickup_pose(id.0, pickup.0)),
            EditEntity::GangZone(zone) => self.roster.resend_gang_zone(id.0, zone.0),
            EditEntity::Colshape(shape) => self.roster.resend_colshape(id.0, shape.0),
        }
        sends
    }

    /// The next tick shows the player the zone again, unless it changed since the proposal at `rev` (the change went
    /// out to every copy), as `resend_vehicle_pose`.
    pub fn resend_gang_zone(&mut self, id: PlayerId, zone: GangZoneId, rev: u32) {
        if self.roster.gang_zone_rev(zone.0) == Some(rev) {
            self.roster.resend_gang_zone(id.0, zone.0);
        }
    }

    pub fn gang_zone_rev(&self, id: GangZoneId) -> Option<u32> {
        self.roster.gang_zone_rev(id.0)
    }

    /// As `resend_gang_zone`, for a colshape's form.
    pub fn resend_colshape(&mut self, id: PlayerId, shape: ColshapeId, rev: u32) {
        if self.roster.colshape_rev(shape.0) == Some(rev) {
            self.roster.resend_colshape(id.0, shape.0);
        }
    }

    pub fn colshape_rev(&self, id: ColshapeId) -> Option<u32> {
        self.roster.colshape_rev(id.0)
    }

    /// Opens, updates or closes the Studio of the player's session (docs/protocol/editor.md §StudioState).
    pub fn studio_state(&mut self, id: PlayerId, state: StudioState) -> Result<Vec<Send>, ApiError> {
        self.roster
            .studio_state(id.0, state)
            .map_err(|e| Self::studio_error(id, e))
    }

    /// Sends a page of the scene list of the player's Studio (§StudioRows).
    pub fn studio_rows(
        &mut self,
        id: PlayerId,
        head: StudioRowsHead,
        rows: Vec<StudioRow>,
    ) -> Result<Vec<Send>, ApiError> {
        self.roster
            .studio_rows(id.0, head, rows)
            .map_err(|e| Self::studio_error(id, e))
    }

    /// Sends the inspector's form of the player's Studio (§StudioForm); an empty id clears it.
    pub fn studio_form(
        &mut self,
        id: PlayerId,
        head: StudioFormHead,
        items: Vec<StudioItem>,
    ) -> Result<Vec<Send>, ApiError> {
        self.roster
            .studio_form(id.0, head, items)
            .map_err(|e| Self::studio_error(id, e))
    }

    /// Answers an action of the player's Studio (§StudioAnswer).
    pub fn studio_answer(&mut self, id: PlayerId, key: &str, ok: bool, text: &str) -> Result<Vec<Send>, ApiError> {
        self.roster
            .studio_answer(id.0, key, ok, text)
            .map_err(|e| Self::studio_error(id, e))
    }

    /// The keys of the scene list's groups the player's Studio was last told; empty while it is not open.
    pub fn studio_groups(&self, id: PlayerId) -> Vec<String> {
        self.roster.studio_groups(id.0)
    }

    fn studio_error(id: PlayerId, error: StudioError) -> ApiError {
        match error {
            StudioError::PlayerNotFound => ApiError::PlayerNotFound(id),
            StudioError::NoSession => ApiError::InvalidEdit("the player has no session"),
            StudioError::NotOpen => ApiError::InvalidEdit("the player's Studio is not open"),
            StudioError::Invalid => ApiError::InvalidEdit("the Studio message breaks a limit of the protocol"),
            StudioError::QueueFull => ApiError::ReliableQueueFull,
        }
    }

    fn edit_error(id: PlayerId, error: EditError) -> ApiError {
        match error {
            EditError::PlayerNotFound => ApiError::PlayerNotFound(id),
            EditError::NotAlive => ApiError::InvalidEdit("the player is not alive"),
            EditError::Seated => ApiError::InvalidEdit("the player is in a vehicle"),
            EditError::AlreadyOpen => ApiError::InvalidEdit("the player already has a session"),
            EditError::NotOpen => ApiError::InvalidEdit("the player has no session"),
            EditError::ObjectNotFound => ApiError::InvalidEdit("no such object"),
            EditError::VehicleNotFound => ApiError::InvalidEdit("no such vehicle"),
            EditError::PickupNotFound => ApiError::InvalidEdit("no such pickup"),
            EditError::GangZoneNotFound => ApiError::InvalidEdit("no such gang zone"),
            EditError::ColshapeNotFound => ApiError::InvalidEdit("no such colshape"),
            EditError::QueueFull => ApiError::ReliableQueueFull,
        }
    }

    pub fn pickup_pose_rev(&self, id: PickupId) -> Option<u32> {
        self.roster.pickup_pose_rev(id.0)
    }

    /// Creates what a checked map document places in `scope`, whose interior each entity replaces: all of it or none.
    pub fn load_map(
        &mut self,
        document: &MapDocument,
        scope: WorldScope,
        owner: EffectOwner,
    ) -> Result<(LoadedMap, Vec<Send>), ApiError> {
        // A resource model is found among the running resources before anything is made, as every other check.
        let models = document
            .objects
            .iter()
            .map(|o| match &o.model {
                MapModel::Game(model) => Some(*model),
                MapModel::Resource { resource, model } => self.roster.resource_model(resource, model),
            })
            .collect::<Option<Vec<u16>>>()
            .ok_or(ApiError::InvalidPrimitive(
                "a map object names a model of a resource that is not running",
            ))?;
        // Every limited family is checked before anything is made: each add queues its reliable shows at once, and a
        // rollback could not take those back, so the clients would see part of the map come and go.
        let room = self.roster.element_room();
        let fits = self.roster.object_room() >= document.objects.len()
            && self.roster.vehicle_room() >= document.vehicles.len()
            && self.roster.pickup_room() >= document.pickups.len()
            && room.labels >= document.labels.len()
            && room.blips >= document.blips.len()
            && room.markers >= document.markers.len()
            && room.gang_zones >= document.gang_zones.len()
            && room.building_removals >= document.building_removals.len()
            && self.roster.colshape_room() >= document.colshapes.len()
            && self.roster.effect_room(owner) >= document.effects.len()
            && self.roster.object_looks_room(
                document.objects.iter().zip(&models).map(|(o, &model)| (model, o.scale)),
                document
                    .objects
                    .iter()
                    .flat_map(|o| o.materials.iter().filter_map(|m| m.source.map(|(model, _)| model))),
            );
        if !fits {
            return Err(ApiError::TooManyPrimitives);
        }
        let mut ids: Vec<ObjectId> = Vec::with_capacity(document.objects.len());
        for (object, &model) in document.objects.iter().zip(&models) {
            let spec = ObjectSpec {
                model,
                pos: object.pos,
                rot: object.rot,
                stream_distance: object.stream_distance,
                parent: object.parent.map(|at| ObjectParent::Object(ids[at].0)),
                viewer: None,
                scope: WorldScope {
                    virtual_world: scope.virtual_world,
                    interior: object.interior,
                    instance: 0,
                },
                scale: object.scale,
                collision: object.collision,
            };
            let added = self.roster.add_objects([spec]).ok_or(ApiError::TooManyPrimitives)?;
            ids.extend(added.into_iter().map(ObjectId));
        }
        let mut sends = Vec::new();
        // The document passed its material checks and the world has room for its looks: checked above.
        for (object, id) in document.objects.iter().zip(&ids) {
            for material in &object.materials {
                if let Ok((_, out)) = self.roster.set_object_material(id.0, material.slot, Some(*material)) {
                    sends.extend(out);
                }
            }
        }
        let mut loaded = LoadedMap {
            objects: ids,
            vehicles: Vec::with_capacity(document.vehicles.len()),
            pickups: Vec::with_capacity(document.pickups.len()),
            labels: Vec::with_capacity(document.labels.len()),
            blips: Vec::with_capacity(document.blips.len()),
            markers: Vec::with_capacity(document.markers.len()),
            gang_zones: Vec::with_capacity(document.gang_zones.len()),
            building_removals: Vec::with_capacity(document.building_removals.len()),
            colshapes: Vec::with_capacity(document.colshapes.len()),
            effects: Vec::with_capacity(document.effects.len()),
        };
        let mut place = |api: &mut Self, loaded: &mut LoadedMap| -> Result<(), ApiError> {
            for vehicle in &document.vehicles {
                let (id, v) = api.load_map_vehicle(vehicle, scope.virtual_world)?;
                loaded.vehicles.push(id);
                sends.extend(v);
            }
            for pickup in &document.pickups {
                let (id, v) = api.load_map_pickup(pickup, scope.virtual_world)?;
                loaded.pickups.push(id);
                sends.extend(v);
            }
            let scope_of = |interior| WorldScope {
                virtual_world: scope.virtual_world,
                interior,
                instance: 0,
            };
            for label in &document.labels {
                let (id, v) = api.add_label(LabelParams {
                    text: label.text.clone(),
                    color: label.color,
                    pos: label.pos,
                    draw_distance: label.draw_distance,
                    attach: Attach::None,
                    viewer: None,
                    scope: scope_of(label.interior),
                })?;
                loaded.labels.push(id);
                sends.extend(v);
            }
            for blip in &document.blips {
                let (id, v) = api.add_blip(BlipParams {
                    sprite: blip.icon,
                    color: blip.color,
                    pos: blip.pos,
                    attach: Attach::None,
                    viewer: None,
                    scope: scope_of(blip.interior),
                    size: blip.size,
                    pulse: blip.pulse,
                    short_range: blip.short_range,
                    draw_distance: blip.draw_distance,
                })?;
                loaded.blips.push(id);
                sends.extend(v);
            }
            for marker in &document.markers {
                let (id, v) = api.add_marker(MarkerParams {
                    icon: marker.icon,
                    color: marker.color,
                    text: marker.text.clone(),
                    pos: marker.pos,
                    attach: Attach::None,
                    viewer: None,
                    scope: scope_of(marker.interior),
                })?;
                loaded.markers.push(id);
                sends.extend(v);
            }
            for zone in &document.gang_zones {
                let (id, v) = api.add_gang_zone(GangZoneParams {
                    min: zone.min,
                    max: zone.max,
                    color: zone.color,
                    alpha: zone.alpha,
                    visible: true,
                    scope: scope_of(zone.interior),
                })?;
                loaded.gang_zones.push(id);
                sends.extend(v);
            }
            for removal in &document.building_removals {
                let (id, v) = api.add_building_removal(BuildingRemovalParams {
                    model: removal.model,
                    pos: removal.pos,
                    radius: removal.radius,
                    scope: scope_of(removal.interior),
                })?;
                loaded.building_removals.push(id);
                sends.extend(v);
            }
            for shape in &document.colshapes {
                loaded
                    .colshapes
                    .push(api.add_colshape(shape.form.clone(), scope_of(shape.interior))?);
            }
            for effect in &document.effects {
                let (id, v) = api.add_effect(
                    owner,
                    EffectParams {
                        kind: effect.kind,
                        pos: effect.pos,
                        attach: Attach::None,
                        duration_ms: None,
                        scope: scope_of(effect.interior),
                    },
                )?;
                loaded.effects.push(id);
                sends.extend(v);
            }
            Ok(())
        };
        if let Err(e) = place(self, &mut loaded) {
            // The document and the room were checked: only a bug gets here, and a half-made map is worse than none.
            for id in &loaded.effects {
                let _ = self.roster.remove_effect(id.0);
            }
            for id in &loaded.colshapes {
                let _ = self.roster.remove_colshape(id.0);
            }
            for id in &loaded.building_removals {
                let _ = self.roster.remove_building_removal(id.0);
            }
            for id in &loaded.gang_zones {
                let _ = self.roster.remove_gang_zone(id.0);
            }
            for id in &loaded.markers {
                let _ = self.roster.remove_marker(id.0);
            }
            for id in &loaded.blips {
                let _ = self.roster.remove_blip(id.0);
            }
            for id in &loaded.labels {
                let _ = self.roster.remove_label(id.0);
            }
            for id in &loaded.pickups {
                let _ = self.roster.remove_pickup(id.0);
            }
            for id in &loaded.vehicles {
                let _ = self.roster.remove_vehicle(id.0);
            }
            for id in loaded.objects.iter().rev() {
                let _ = self.roster.remove_object(id.0);
            }
            return Err(e);
        }
        sends.extend(self.roster.reconcile_streaming());
        Ok((loaded, sends))
    }

    /// Creates a standalone object of a checked map document in `virtual_world`, as `load_map` places it: what
    /// `Map:spawn` makes (ADR 0077). An attached object or one that carries others is refused.
    pub fn spawn_map_object(
        &mut self,
        object: &MapObject,
        virtual_world: u32,
    ) -> Result<(ObjectId, Vec<Send>), ApiError> {
        if object.parent.is_some() {
            return Err(ApiError::InvalidPrimitive(
                "an attached map object cannot be spawned alone",
            ));
        }
        let model = match &object.model {
            MapModel::Game(model) => Some(*model),
            MapModel::Resource { resource, model } => self.roster.resource_model(resource, model),
        }
        .ok_or(ApiError::InvalidPrimitive(
            "a map object names a model of a resource that is not running",
        ))?;
        let sources = object.materials.iter().filter_map(|m| m.source.map(|(model, _)| model));
        if !self.roster.has_object_room() || !self.roster.object_looks_room([(model, object.scale)], sources) {
            return Err(ApiError::TooManyPrimitives);
        }
        let spec = ObjectSpec {
            model,
            pos: object.pos,
            rot: object.rot,
            stream_distance: object.stream_distance,
            parent: None,
            viewer: None,
            scope: WorldScope {
                virtual_world,
                interior: object.interior,
                instance: 0,
            },
            scale: object.scale,
            collision: object.collision,
        };
        let (id, mut sends) = self
            .roster
            .add_object(spec)
            .map_err(|e| Self::object_error(ObjectId(0), e))?;
        // The room for the looks was checked above.
        for material in &object.materials {
            if let Ok((_, out)) = self.roster.set_object_material(id, material.slot, Some(*material)) {
                sends.extend(out);
            }
        }
        Ok((ObjectId(id), sends))
    }

    /// Creates a vehicle of a checked map document in `virtual_world`, as `load_map` places it.
    pub fn spawn_map_vehicle(
        &mut self,
        v: &MapVehicle,
        virtual_world: u32,
    ) -> Result<(VehicleId, Vec<Send>), ApiError> {
        self.load_map_vehicle(v, virtual_world)
    }

    /// Creates a pickup of a checked map document in `virtual_world`, as `load_map` places it.
    pub fn spawn_map_pickup(&mut self, p: &MapPickup, virtual_world: u32) -> Result<(PickupId, Vec<Send>), ApiError> {
        self.load_map_pickup(p, virtual_world)
    }

    fn load_map_pickup(&mut self, p: &MapPickup, virtual_world: u32) -> Result<(PickupId, Vec<Send>), ApiError> {
        let spec = PickupSpec {
            model: p.model,
            pos: p.pos,
            scale: p.scale,
            highlight: p.highlight,
            behavior: p.behavior,
            respawn: (p.respawn_delay > 0).then(|| Duration::from_secs(u64::from(p.respawn_delay))),
            viewer: None,
        };
        let scope = WorldScope {
            virtual_world,
            interior: p.interior,
            instance: 0,
        };
        self.add_pickup_scoped(spec, scope)
    }

    fn load_map_vehicle(&mut self, v: &MapVehicle, virtual_world: u32) -> Result<(VehicleId, Vec<Send>), ApiError> {
        let spec = VehicleSpec {
            model: v.model,
            pos: v.pos,
            heading: v.rot[2],
            colors: v.colors,
            clockwise: true,
            variant: None,
            dirt: None,
            damage_proof: false,
        };
        let scope = WorldScope {
            virtual_world,
            interior: v.interior,
            instance: 0,
        };
        let (id, mut sends) = self.add_vehicle_scoped(spec, scope)?;
        let mut apply = || -> Result<(), ApiError> {
            if v.rot[0] != 0.0 || v.rot[1] != 0.0 {
                sends.extend(self.set_vehicle_rotation(id, v.rot[0], v.rot[1], v.rot[2])?);
            }
            if v.paintjob.is_some() {
                sends.extend(self.set_vehicle_paintjob(id, v.paintjob)?);
            }
            for &component in &v.components {
                sends.extend(self.add_vehicle_component(id, component)?);
            }
            if v.plate.is_some() {
                sends.extend(self.set_vehicle_plate(id, v.plate.as_deref())?);
            }
            if v.locked {
                sends.extend(self.set_vehicle_param(id, VehicleParam::Locked, true)?);
            }
            if let Some(has) = v.siren {
                sends.extend(self.set_vehicle_has_siren(id, has)?);
            }
            if v.health != VEHICLE_FULL_HEALTH {
                sends.extend(self.set_vehicle_health(id, v.health)?);
            }
            if v.frozen {
                sends.extend(self.set_vehicle_frozen(id, true)?);
            }
            self.set_vehicle_respawn_delay(id, v.respawn_delay)?;
            Ok(())
        };
        match apply() {
            Ok(()) => Ok((id, sends)),
            Err(e) => {
                let _ = self.roster.remove_vehicle(id.0);
                Err(e)
            }
        }
    }

    /// The revision of the last gamemode transform of `vehicle`, None for an unknown vehicle.
    pub fn vehicle_pose_rev(&self, vehicle: VehicleId) -> Option<u16> {
        self.roster.vehicle_pose_rev(vehicle.0)
    }
}
