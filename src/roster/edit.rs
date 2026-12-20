//! Editing sessions: what a player edits and the free camera it flies.

use super::*;

/// What a session edits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum EditTarget {
    Object(u32),
    Vehicle(u32),
    Pickup(u32),
    GangZone(u32),
    Colshape(u32),
}

impl EditTarget {
    /// Its `EntityEdit.kind` and id.
    pub(super) fn wire(self) -> (u8, u32) {
        match self {
            EditTarget::Object(id) => (EDIT_KIND_OBJECT, id),
            EditTarget::Vehicle(id) => (EDIT_KIND_VEHICLE, id),
            EditTarget::Pickup(id) => (EDIT_KIND_PICKUP, id),
            EditTarget::GangZone(id) => (EDIT_KIND_GANG_ZONE, id),
            EditTarget::Colshape(id) => (EDIT_KIND_COLSHAPE, id),
        }
    }
}

/// A player's edit session. See docs/protocol/editor.md §EntityEdit.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct EditSession {
    pub(super) grid: f32,
    pub(super) angle: f32,
    pub(super) pick: bool,
    pub(super) selected: Option<EditTarget>,
    pub(super) front: [f32; 3],
    pub(super) camera_seq: Option<u32>, // of the last report taken; each session starts over
    pub(super) polygon: Option<PolygonCommit>,
}

/// The parts of a polygon colshape's commit taken so far: every part repeats the commit's fields and goes on from
/// where the one before it ended.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct PolygonCommit {
    id: u32,
    rev: u32,
    pos: [f32; 3],
    rot: [f32; 3],
    points: u16,
    taken: Vec<[f32; 2]>,
}

/// What a commit's part makes of the points of its colshape.
enum Gathered {
    /// All of them, none for a form without points.
    Whole(Vec<[f32; 2]>),
    /// More parts are to come.
    Part,
    /// It does not go on from the parts before it: the commit is refused.
    Broken,
}

/// Takes a part of a colshape's commit into `slot`: a first part starts it over, any other has to go on from the parts
/// taken.
fn gather_points(
    slot: &mut Option<PolygonCommit>,
    id: u32,
    rev: u32,
    pos: [f32; 3],
    rot: [f32; 3],
    points: &EditPoints,
) -> Gathered {
    let taken = slot.take();
    if points.points() == 0 {
        return Gathered::Whole(Vec::new());
    }
    let mut commit = match taken {
        _ if points.first() == 0 => PolygonCommit {
            id,
            rev,
            pos,
            rot,
            points: points.points(),
            taken: Vec::with_capacity(usize::from(points.points())),
        },
        Some(c)
            if (c.id, c.rev, c.pos, c.rot, c.points) == (id, rev, pos, rot, points.points())
                && c.taken.len() == usize::from(points.first()) =>
        {
            c
        }
        _ => return Gathered::Broken,
    };
    commit.taken.extend_from_slice(points.part());
    if commit.taken.len() < usize::from(commit.points) {
        *slot = Some(commit);
        return Gathered::Part;
    }
    Gathered::Whole(commit.taken)
}

impl EditSession {
    /// The state of the session; `camera` only on the state that opens it.
    pub(super) fn packet(&self, event_id: u32, camera: Option<([f32; 3], [f32; 3])>) -> Outbound {
        let (selected_kind, selected) = self.selected.map_or((EDIT_KIND_OBJECT, 0), EditTarget::wire);
        Outbound::EditState {
            event_id,
            active: true,
            grid: self.grid,
            angle: self.angle,
            pick: self.pick,
            selected_kind,
            selected,
            camera,
        }
    }
}

/// Why a session was not opened or changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum EditError {
    PlayerNotFound,
    NotAlive,
    Seated,
    AlreadyOpen,
    NotOpen,
    ObjectNotFound,
    VehicleNotFound,
    PickupNotFound,
    GangZoneNotFound,
    ColshapeNotFound,
    QueueFull,
}

/// A change to a session; `None` leaves the field.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct EditUpdate {
    pub grid: Option<f32>,
    pub angle: Option<f32>,
    pub pick: Option<bool>,
    pub selected: Option<Option<EditTarget>>,
}

/// An `EntityEdit`'s (player, proposal) if accepted, and what goes out for it.
pub(crate) type EditOutcome = (Option<(u32, EditInput)>, Vec<Send>);

/// What an accepted `EntityEdit` proposes to the session's resource.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum EditInput {
    Select(EditTarget),
    Deselect,
    Pick(EditTarget),
    Commit {
        target: EditTarget,
        pos: [f32; 3],
        rot: [f32; 3],
    },
    Reshape {
        id: u32,
        form: ColshapeForm,
    },
}

impl Roster {
    /// Opens the player's edit session: its camera flies free and its controls are taken until the session ends. Only a
    /// living player on foot: its death would end it at once, and a seat would leave its vehicle to a syncer.
    /// `camera`, a position and a view direction, is where the camera starts; None leaves it where the player looks.
    pub(crate) fn begin_edit(
        &mut self,
        id: u32,
        grid: f32,
        angle: f32,
        camera: Option<([f32; 3], [f32; 3])>,
    ) -> Result<Vec<Send>, EditError> {
        let seated = self.vehicle_seat_of(id).is_some();
        let (players, vehicles) = (self.player_places(), self.vehicle_places());
        let now = self.now;
        let (&addr, c) = self.clients.entry_by_id_mut(id).ok_or(EditError::PlayerNotFound)?;
        if !c.player.is_spawned() || !c.player.alive {
            return Err(EditError::NotAlive);
        }
        if seated {
            return Err(EditError::Seated);
        }
        if c.player.edit.is_some() {
            return Err(EditError::AlreadyOpen);
        }
        if c.reliable.droppable_room() < 3 {
            return Err(EditError::QueueFull);
        }
        let edit = EditSession {
            grid,
            angle,
            pick: false,
            selected: None,
            front: camera.map_or([1.0, 0.0, 0.0], |(_, front)| front),
            camera_seq: None,
            polygon: None,
        };
        let start = camera;
        let camera = Camera::Free {
            pos: start.map_or_else(|| c.player.stream_center(&players, &vehicles), |(pos, _)| pos),
        };
        let mut out = Vec::new();
        out.extend(sync_camera_controls(addr, c, true, now));
        let camera_packet = c
            .reliable
            .enqueue_critical(now, |event_id| camera.packet(event_id, 0))
            .ok_or(EditError::QueueFull)?;
        c.player.show_camera(camera);
        c.player.camera_move = None;
        out.push(Send::one(addr, camera_packet));
        let state = c
            .reliable
            .enqueue_critical(now, |event_id| edit.packet(event_id, start))
            .ok_or(EditError::QueueFull)?;
        c.player.edit = Some(edit);
        c.player.studio = None;
        out.push(Send::one(addr, state));
        out.extend(self.reconcile_streaming());
        Ok(out)
    }

    /// Closes the session: the camera and, unless `set_frozen` holds them, the controls return. None without one.
    pub(crate) fn end_edit(&mut self, id: u32) -> Option<Vec<Send>> {
        let now = self.now;
        let (&addr, c) = self.clients.entry_by_id_mut(id)?;
        c.player.edit.take()?;
        c.player.studio = None;
        let mut out = Vec::new();
        out.extend(
            c.reliable
                .enqueue_critical(now, |event_id| Outbound::EditState {
                    event_id,
                    active: false,
                    grid: 0.0,
                    angle: 0.0,
                    pick: false,
                    selected_kind: EDIT_KIND_OBJECT,
                    selected: 0,
                    camera: None,
                })
                .map(|packet| Send::one(addr, packet)),
        );
        out.extend(
            c.reliable
                .enqueue_critical(now, |event_id| Camera::Own.packet(event_id, 0))
                .map(|packet| Send::one(addr, packet)),
        );
        c.player.show_camera(Camera::Own);
        let taken = c.player.frozen_by_mode;
        out.extend(sync_camera_controls(addr, c, taken, now));
        out.extend(self.reconcile_streaming());
        Some(out)
    }

    pub(crate) fn update_edit(&mut self, id: u32, update: EditUpdate) -> Result<Vec<Send>, EditError> {
        match update.selected {
            Some(Some(EditTarget::Object(object))) if !self.objects.contains(object) => {
                return Err(EditError::ObjectNotFound);
            }
            Some(Some(EditTarget::Vehicle(vehicle))) if self.vehicles.get(vehicle).is_none() => {
                return Err(EditError::VehicleNotFound);
            }
            Some(Some(EditTarget::Pickup(pickup))) if !self.pickups.iter().any(|p| p.id == pickup) => {
                return Err(EditError::PickupNotFound);
            }
            Some(Some(EditTarget::GangZone(zone))) if self.world_elements.gang_zone_rev(zone).is_none() => {
                return Err(EditError::GangZoneNotFound);
            }
            Some(Some(EditTarget::Colshape(shape))) if !self.colshapes.exists(shape) => {
                return Err(EditError::ColshapeNotFound);
            }
            _ => {}
        }
        let now = self.now;
        let (&addr, c) = self.clients.entry_by_id_mut(id).ok_or(EditError::PlayerNotFound)?;
        let mut edit = c.player.edit.clone().ok_or(EditError::NotOpen)?;
        edit.grid = update.grid.unwrap_or(edit.grid);
        edit.angle = update.angle.unwrap_or(edit.angle);
        edit.pick = update.pick.unwrap_or(edit.pick);
        edit.selected = update.selected.unwrap_or(edit.selected);
        let packet = c
            .reliable
            .enqueue(now, |event_id| edit.packet(event_id, None))
            .ok_or(EditError::QueueFull)?;
        c.player.edit = Some(edit);
        Ok(vec![Send::one(addr, packet)])
    }

    /// Where the player's session camera was last reported, and where it looks.
    pub(crate) fn edit_camera(&self, id: u32) -> Option<([f32; 3], [f32; 3])> {
        let c = self.clients.by_id(id)?;
        let edit = c.player.edit.as_ref()?;
        match c.player.camera {
            Camera::Free { pos } => Some((pos, edit.front)),
            _ => None,
        }
    }

    pub(crate) fn has_edit_session(&self, id: u32) -> bool {
        self.clients.by_id(id).is_some_and(|c| c.player.edit.is_some())
    }

    /// Drops the parts of a polygon's commit gathered for the connection at `addr`: after a part the limit dropped, the
    /// next parts must not complete it with the points of another commit.
    pub(crate) fn break_polygon_commit(&mut self, addr: SocketAddr) {
        if let Some(edit) = self.clients.get_mut(&addr).and_then(|c| c.player.edit.as_mut()) {
            edit.polygon = None;
        }
    }

    /// An `EntityEdit` of the connection at `addr`, an accepted proposal or none, with what a refusal sends: a commit
    /// gets the entity's state again, so the proposed pose goes away; a pick gets the session's state, so its mark does.
    /// A part of a polygon's commit before its last is taken without either.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn accept_entity_edit(
        &mut self,
        addr: SocketAddr,
        action: u8,
        kind: u8,
        id: u32,
        rev: u32,
        pos: [f32; 3],
        rot: [f32; 3],
        points: &EditPoints,
    ) -> EditOutcome {
        let now = self.now;
        let Some(c) = self.clients.get_mut(&addr) else {
            return (None, Vec::new());
        };
        let Some(mut edit) = c.player.edit.clone() else {
            return (None, Vec::new());
        };
        let player = c.player.id;
        if action == EDIT_DESELECT && edit_kind_ok(kind) {
            edit.selected = None;
            c.player.edit = Some(edit);
            return (Some((player, EditInput::Deselect)), Vec::new());
        }
        let input = match kind {
            EDIT_KIND_OBJECT => {
                // Shown to this player, so in its scope, within its stream and past any viewer of the object.
                let spec = self.objects.spec(id).filter(|spec| {
                    c.shown_objects.contains_key(&id) && (spec.parent.is_some() || spec.scope == c.player.scope)
                });
                spec.and_then(|spec| match action {
                    EDIT_SELECT => Some(EditInput::Select(EditTarget::Object(id))),
                    EDIT_PICK => edit.pick.then_some(EditInput::Pick(EditTarget::Object(id))),
                    EDIT_COMMIT => {
                        let place_ok = if spec.parent.is_some() {
                            object_offset_ok(pos)
                        } else {
                            pos_in_world(pos)
                        };
                        (edit.selected == Some(EditTarget::Object(id))
                            && self.objects.rev(id) == Some(rev)
                            && place_ok
                            && object_rotation_ok(rot))
                        .then_some(EditInput::Commit {
                            target: EditTarget::Object(id),
                            pos,
                            rot,
                        })
                    }
                    _ => None,
                })
            }
            EDIT_KIND_VEHICLE => {
                // Streamed to this player in its scope; a train, a wreck, a vehicle with someone in it or one in use
                // without a seat (a driven RC, a towed trailer, a winched load) is not edited.
                let vehicle = self.vehicles.get(id).filter(|v| {
                    c.player.streamed_vehicles.contains(&id)
                        && v.scope == c.player.scope
                        && v.train.is_none()
                        && !v.wrecked
                        && v.occupants.iter().all(Option::is_none)
                        && v.remote.is_none()
                        && v.towed_by.is_none()
                        && v.lifted_by.is_none()
                });
                vehicle.and_then(|v| match action {
                    EDIT_SELECT => Some(EditInput::Select(EditTarget::Vehicle(id))),
                    EDIT_PICK => edit.pick.then_some(EditInput::Pick(EditTarget::Vehicle(id))),
                    EDIT_COMMIT => (edit.selected == Some(EditTarget::Vehicle(id))
                        && u32::from(v.pose_rev) == rev
                        && pos_in_world(pos)
                        && object_rotation_ok(rot))
                    .then_some(EditInput::Commit {
                        target: EditTarget::Vehicle(id),
                        pos,
                        rot,
                    }),
                    _ => None,
                })
            }
            EDIT_KIND_PICKUP => {
                // Streamed to this player, so in range, and shown to it in its scope (re-checked live). A pickup has no
                // turn.
                let pickup = self
                    .pickups
                    .iter()
                    .find(|p| p.id == id && c.player.streamed.contains_key(&id) && p.shown_to(player, c.player.scope));
                pickup.and_then(|p| match action {
                    EDIT_SELECT => Some(EditInput::Select(EditTarget::Pickup(id))),
                    EDIT_PICK => edit.pick.then_some(EditInput::Pick(EditTarget::Pickup(id))),
                    EDIT_COMMIT => (edit.selected == Some(EditTarget::Pickup(id))
                        && p.rev == rev
                        && pickup_pos_in_world(pos)
                        && rot == [0.0; 3])
                        .then_some(EditInput::Commit {
                            target: EditTarget::Pickup(id),
                            pos,
                            rot,
                        }),
                    _ => None,
                })
            }
            EDIT_KIND_GANG_ZONE => {
                // Shown to this player, so visible to it and in its scope (re-checked live). A zone has no height: the
                // commit carries its min corner in `pos` and its max corner in `rot`, the third of each 0.
                let zone = self
                    .world_elements
                    .gang_zone_for(id, player)
                    .filter(|(spec, _)| c.shown_elements.has_gang_zone(id) && spec.scope == c.player.scope);
                zone.and_then(|(_, zone_rev)| match action {
                    EDIT_SELECT => Some(EditInput::Select(EditTarget::GangZone(id))),
                    EDIT_PICK => edit.pick.then_some(EditInput::Pick(EditTarget::GangZone(id))),
                    EDIT_COMMIT => (edit.selected == Some(EditTarget::GangZone(id))
                        && zone_rev == rev
                        && pos[2] == 0.0
                        && rot[2] == 0.0
                        && gang_zone_area_ok([pos[0], pos[1]], [rot[0], rot[1]]))
                    .then_some(EditInput::Commit {
                        target: EditTarget::GangZone(id),
                        pos,
                        rot,
                    }),
                    _ => None,
                })
            }
            EDIT_KIND_COLSHAPE => {
                // Shown to this player and in its scope (re-checked live). The commit carries the form in `ColshapeShape`
                // terms, `a` in `pos`, `b` in `rot` and a polygon's points in parts, of the kind it has now: a proposal
                // does not change its kind, a polygon's may change how many points it has.
                let shape = self
                    .colshapes
                    .shown_for(id, player, c.player.scope)
                    .filter(|_| c.shown_elements.has_colshape(id));
                match (shape, action) {
                    (Some(_), EDIT_SELECT) => Some(EditInput::Select(EditTarget::Colshape(id))),
                    (Some(_), EDIT_PICK) => edit.pick.then_some(EditInput::Pick(EditTarget::Colshape(id))),
                    // Points on another form are refused with their first part, not gathered up to their last.
                    (Some((kind, shape_rev)), EDIT_COMMIT)
                        if edit.selected == Some(EditTarget::Colshape(id))
                            && shape_rev == rev
                            && (kind == COLSHAPE_POLYGON) == (points.points() != 0) =>
                    {
                        match gather_points(&mut edit.polygon, id, rev, pos, rot, points) {
                            Gathered::Whole(points) => ColshapeForm::from_wire(kind, pos, rot, points)
                                .filter(ColshapeForm::is_valid)
                                .map(|form| EditInput::Reshape { id, form }),
                            Gathered::Part => {
                                c.player.edit = Some(edit);
                                return (None, Vec::new());
                            }
                            Gathered::Broken => None,
                        }
                    }
                    _ => None,
                }
            }
            _ => None,
        };
        match input {
            Some(input) => {
                match input {
                    EditInput::Select(target) => edit.selected = Some(target),
                    EditInput::Pick(_) => edit.pick = false,
                    EditInput::Commit { .. } | EditInput::Reshape { .. } | EditInput::Deselect => {}
                }
                c.player.edit = Some(edit);
                (Some((player, input)), Vec::new())
            }
            None if action == EDIT_COMMIT && kind == EDIT_KIND_OBJECT => {
                c.shown_objects.remove(&id);
                (None, self.reconcile_streaming())
            }
            None if action == EDIT_COMMIT && kind == EDIT_KIND_VEHICLE => {
                (None, self.resend_vehicle_pose(player, id).into_iter().collect())
            }
            None if action == EDIT_COMMIT && kind == EDIT_KIND_PICKUP => {
                (None, self.resend_pickup_pose(player, id).into_iter().collect())
            }
            // The tick's reconcile sends it: a refusal costs no pass of its own.
            None if action == EDIT_COMMIT && kind == EDIT_KIND_GANG_ZONE => {
                c.shown_elements.stale_gang_zone(id);
                (None, Vec::new())
            }
            None if action == EDIT_COMMIT && kind == EDIT_KIND_COLSHAPE => {
                edit.polygon = None;
                c.player.edit = Some(edit);
                c.shown_elements.stale_colshape(id);
                (None, Vec::new())
            }
            None if action == EDIT_SELECT || action == EDIT_PICK => {
                let packet = c.reliable.enqueue(now, |event_id| edit.packet(event_id, None));
                (None, packet.map(|packet| Send::one(addr, packet)).into_iter().collect())
            }
            None => (None, Vec::new()),
        }
    }

    /// Sends player `player` the pose the server holds for vehicle `id`, at its current revision: a pose proposed on its
    /// copy goes away. Only to that player and only for a vehicle streamed to it: other copies and the revision stay, so a
    /// refused proposal moves nothing anywhere.
    pub(crate) fn resend_vehicle_pose(&mut self, player: u32, id: u32) -> Option<Send> {
        let v = *self.vehicles.get(id)?;
        let now = self.now;
        let (&addr, c) = self.clients.entry_by_id_mut(player)?;
        if !c.player.streamed_vehicles.contains(&id) {
            return None;
        }
        let packet = c.reliable.enqueue_critical(now, |event_id| {
            v.transform_event(event_id, VEHICLE_TRANSFORM_POS | VEHICLE_TRANSFORM_ROT)
        })?;
        Some(Send::one(addr, packet))
    }

    /// Sends player `player` the pickup `id` the server holds, at its current revision: a pose proposed on its copy goes
    /// away. Only to that player and only for a pickup streamed to it, as `resend_vehicle_pose`.
    pub(crate) fn resend_pickup_pose(&mut self, player: u32, id: u32) -> Option<Send> {
        let p = self.pickups.iter().find(|p| p.id == id)?;
        let now = self.now;
        let (&addr, c) = self.clients.entry_by_id_mut(player)?;
        if !c.player.streamed.contains_key(&id) {
            return None;
        }
        // A hide the queue could not take leaves the id in `streamed`: the scope, the visibility and the life are
        // checked live. Such a copy keeps the proposed pose, so a show before the hide gets through sends it anew.
        if !p.shown_to(player, c.player.scope) {
            c.player.streamed.insert(id, None);
            return None;
        }
        // Critical: the client holds the proposed pose until a PickupSync of this pickup comes.
        let packet = c
            .reliable
            .enqueue_critical(now, |event_id| pickup_event(event_id, p, true))?;
        c.player.streamed.insert(id, Some(p.rev));
        Some(Send::one(addr, packet))
    }

    /// The next tick shows player `player` the gang zone `id` again if it is still shown to it: a rectangle proposed on
    /// its copy goes away. The other copies stay.
    pub(crate) fn resend_gang_zone(&mut self, player: u32, id: u32) {
        if let Some(c) = self.clients.by_id_mut(player) {
            c.shown_elements.stale_gang_zone(id);
        }
    }

    pub(crate) fn gang_zone_rev(&self, id: u32) -> Option<u32> {
        self.world_elements.gang_zone_rev(id)
    }

    /// As `resend_gang_zone`, for a colshape's form.
    pub(crate) fn resend_colshape(&mut self, player: u32, id: u32) {
        if let Some(c) = self.clients.by_id_mut(player) {
            c.shown_elements.stale_colshape(id);
        }
    }

    pub(crate) fn gang_zone_area(&self, id: u32) -> Option<([f32; 2], [f32; 2])> {
        self.world_elements.gang_zone_area(id)
    }

    /// Takes the report of the session camera of the validated connection at `addr`: its stream center, never
    /// authority. Dropped without a session.
    pub(crate) fn accept_edit_camera(&mut self, addr: SocketAddr, seq: u32, pos: [f32; 3], front: [f32; 3]) {
        let now = self.now;
        let Some(c) = self.clients.get_mut(&addr) else {
            return;
        };
        let Some(mut edit) = c.player.edit.clone() else {
            return;
        };
        if !c.flood.edit_camera.allow(now) || !camera_point_ok(pos) {
            return;
        }
        let length = front.iter().map(|v| v * v).sum::<f32>().sqrt();
        if !length.is_finite() || length < 0.5 {
            return;
        }
        // Wrap-safe: a late or repeated datagram must not pull the stream back to where the camera was.
        if edit.camera_seq.is_some_and(|last| seq.wrapping_sub(last) as i32 <= 0) {
            return;
        }
        let front = front.map(|v| v / length);
        // The client repeats an unmoved camera every second, and its first report may not match the start the server
        // knows: only a report that differs from the last one is the player flying it.
        let flew = edit.camera_seq.is_some() && (c.player.camera != Camera::Free { pos } || edit.front != front);
        edit.camera_seq = Some(seq);
        edit.front = front;
        c.player.edit = Some(edit);
        c.player.camera = Camera::Free { pos };
        if flew {
            c.player.input.note(now);
        }
    }

    /// Sends the object to the player again, whatever it holds: its copy may stand where a proposal left it.
    pub(crate) fn resend_object(&mut self, id: u32, object: u32) -> Vec<Send> {
        if let Some(c) = self.clients.by_id_mut(id) {
            c.shown_objects.remove(&object);
        }
        self.reconcile_streaming()
    }
}
