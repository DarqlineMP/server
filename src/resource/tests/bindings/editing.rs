//! Edit sessions and map documents.

use crate::test_support::Harness;
use std::cell::RefCell;
use std::rc::Rc;

use super::*;
use crate::protocol::{
    CAMERA_FREE, CAMERA_OWN, COLSHAPE_CYLINDER, COLSHAPE_MAX_SIZE, COLSHAPE_PART_POINTS, COLSHAPE_POLYGON, EDIT_COMMIT,
    EDIT_DESELECT, EDIT_KIND_COLSHAPE, EDIT_KIND_GANG_ZONE, EDIT_KIND_OBJECT, EDIT_KIND_PICKUP, EDIT_KIND_VEHICLE,
    EDIT_PICK, EDIT_SELECT, EditPoints,
};
use crate::resource::ResourceId;
use crate::sdk::{CameraView, ColshapeId, EditEntity, EditParams, GangZoneId, ObjectId, PickupId, VehicleId};

struct Fixture {
    h: Harness,
    editor: ResourceId,
    other: ResourceId,
    log: Rc<RefCell<Vec<String>>>,
    next_event: u32,
    sends: Vec<crate::session::Send>,
}

const EDITOR: &str = r#"
        apply = true
        local function name(entity)
            if not entity then return "none" end
            if tostring(entity):match("^pickup:") then return "pickup" end
            if tostring(entity):match("^gang_zone:") then return "zone" end
            if tostring(entity):match("^colshape:") then return "shape" end
            return entity:model()
        end
        dlmp.add_event_handler("entity_select", dlmp.root, function(player, entity, mode)
            probe("select " .. name(entity) .. " " .. mode)
        end)
        dlmp.add_event_handler("entity_edit", dlmp.root, function(player, entity, x, y, z, rx, ry, rz)
            if name(entity) == "shape" then
                -- A colshape's edit is its form, as create_colshape takes it; a polygon's names its points.
                probe("shape " .. x.kind .. " " .. (x.points and #x.points or math.floor(x.x or x.min_x)))
                if y ~= nil then probe("shape args") end
                if apply then entity:set_form(x) end
                return
            end
            probe("edit " .. math.floor(x))
            if name(entity) == "zone" then
                -- A zone's edit is its min corner, then its max corner.
                if rx == nil or ry ~= nil then probe("zone args") end
                if apply then entity:set_area(x, y, z, rx) end
            elseif apply and name(entity) == "pickup" then
                entity:set_position(x, y, z)
            elseif apply and entity:model() < 1000 then
                dlmp.set_vehicle_position(entity, x, y, z)
                dlmp.set_vehicle_rotation(entity, rx, ry, rz)
            elseif apply then
                entity:set_position(x, y, z)
                entity:set_rotation(rx, ry, rz)
            end
        end)
        dlmp.add_event_handler("edit_end", dlmp.root, function(player) probe("end") end)
        function place(x, y, z) own = dlmp.create_object({ model = 3095, x = x, y = y, z = z }) return true end
        function place_car(x, y, z)
            car = dlmp.create_vehicle({ model = 411, x = x, y = y, z = z })
            return (dlmp.set_vehicle_frozen(car, true))
        end
        function place_free(model, x, y, z)
            local free = dlmp.create_vehicle({ model = model, x = x, y = y, z = z })
            return free ~= nil and dlmp.set_vehicle_frozen(free, true) and dlmp.set_vehicle_frozen(free, false)
        end
        function select_car() return (dlmp.update_edit(dlmp.get_player(0), { selected = car })) end
        function place_pickup(x, y, z)
            pickup = dlmp.create_pickup({ model = 1240, x = x, y = y, z = z })
            return pickup ~= nil
        end
        function select_pickup() return (dlmp.update_edit(dlmp.get_player(0), { selected = pickup })) end
        function place_zone(x, y, visible)
            zone = dlmp.create_gang_zone({ min_x = x, min_y = y, max_x = x + 10, max_y = y + 10, visible = visible })
            return zone ~= nil
        end
        function select_zone() return (dlmp.update_edit(dlmp.get_player(0), { selected = zone })) end
        function place_shape(x, y, z, shown)
            shape = dlmp.create_colshape({ kind = "cylinder", x = x, y = y, z = z, radius = 4, height = 6 })
            return shape ~= nil and (not shown or shape:show(dlmp.get_player(0)) == true)
        end
        function place_polygon(x, y, z)
            shape = dlmp.create_colshape({
                kind = "polygon",
                points = { { x = x, y = y }, { x = x + 8, y = y }, { x = x + 8, y = y + 8 }, { x = x, y = y + 8 } },
                min_z = z - 2,
                max_z = z + 4,
            })
            return shape ~= nil and shape:show(dlmp.get_player(0)) == true
        end
        function select_shape() return (dlmp.update_edit(dlmp.get_player(0), { selected = shape })) end
        function hide_shape() return (shape:hide(dlmp.get_player(0))) end
        function show_shape_to(id) return (shape:show(dlmp.get_player(id))) end
        function hide_zone() return (zone:hide(dlmp.get_player(0))) end
        function to_interior(i)
            local p = dlmp.get_player(0)
            local x, y, z = p:position()
            return (p:teleport({ x = x, y = y, z = z, interior = i }))
        end
        function begin() return (dlmp.begin_edit(dlmp.get_player(0), { grid = 1.0, angle = 15.0 })) end
        function finish() return (dlmp.end_edit(dlmp.get_player(0))) end
        function pick() return (dlmp.update_edit(dlmp.get_player(0), { pick = true })) end
        function select_own() return (dlmp.update_edit(dlmp.get_player(0), { selected = own })) end
        function camera() return dlmp.get_player(0):edit_camera() ~= nil end
        function fixed() return (dlmp.set_camera(dlmp.get_player(0), 0, 0, 10, 1, 1, 10)) end
        function no_apply() apply = false return true end
    "#;

// A colshape shown: id, revision, form, a and b.
type ShownShape = (u32, u32, u8, [f32; 3], [f32; 3]);

impl Fixture {
    fn new() -> Self {
        let mut h = Harness::new();
        connect(&mut h.session, host_addr(1));
        spawn_player(&mut h.session, host_addr(1), 0);
        let ((editor, log), other) = {
            let (started, _) = h.run_in_dispatch(|h| {
                    let editor = start_probed(h, "editor", EDITOR);
                    let other = start_probed(h,
                        "other",
                        "function place(x, y, z) dlmp.create_object({ model = 3095, x = x, y = y, z = z }) return true end
                         function place_car(x, y, z)
                             local car = dlmp.create_vehicle({ model = 411, x = x, y = y, z = z })
                             return (dlmp.set_vehicle_frozen(car, true))
                         end
                         function place_pickup(x, y, z)
                             return dlmp.create_pickup({ model = 1240, x = x, y = y, z = z }) ~= nil
                         end
                         function place_zone(x, y, visible)
                             return dlmp.create_gang_zone({
                                 min_x = x, min_y = y, max_x = x + 10, max_y = y + 10, visible = visible,
                             }) ~= nil
                         end
                         function place_shape(x, y, z)
                             local shape = dlmp.create_colshape({ kind = 'cylinder', x = x, y = y, z = z, radius = 4, height = 6 })
                             return shape ~= nil and shape:show(dlmp.get_player(0)) == true
                         end
                         function steal() return (dlmp.end_edit(dlmp.get_player(0))) end",
                    );
                    (editor, other.0)
                });
            started
        };
        Fixture {
            h,
            editor,
            other,
            log,
            next_event: 1,
            sends: Vec::new(),
        }
    }

    fn call(&mut self, id: ResourceId, code: &str) -> bool {
        let (ok, sends) = self.h.run_in_dispatch(|h| {
            matches!(
                h.vm_of(id).expect("vm").load(code).eval::<mlua::Value>(),
                Ok(mlua::Value::Boolean(true))
            )
        });
        self.sends = sends;
        ok
    }

    fn spawn_at(&mut self, offset: f32) -> [f32; 3] {
        let at = self.h.session.api().spawn_point().pos;
        [at[0] + offset, at[1], at[2]]
    }

    // Shows an object of the resource near the player; its id and revision.
    fn object(&mut self, id: ResourceId, offset: f32) -> (u32, u32) {
        let at = self.spawn_at(offset);
        assert!(self.call(id, &format!("return place({}, {}, {})", at[0], at[1], at[2])));
        self.shown().expect("shown")
    }

    // Shows a frozen vehicle of the resource near the player; its id and pose revision.
    fn vehicle(&mut self, id: ResourceId, offset: f32) -> (u32, u32) {
        let at = self.spawn_at(offset);
        assert!(self.call(id, &format!("return place_car({}, {}, {})", at[0], at[1], at[2])));
        let vehicle = self.transform().expect("the freeze goes out").0;
        let rev = self
            .h
            .session
            .api()
            .vehicle_pose_rev(VehicleId(vehicle))
            .expect("known");
        (vehicle, u32::from(rev))
    }

    // A vehicle of model `model` of the resource near the player, not frozen; its id.
    fn free_vehicle(&mut self, id: ResourceId, model: u16, offset: f32) -> u32 {
        let at = self.spawn_at(offset);
        assert!(self.call(
            id,
            &format!("return place_free({model}, {}, {}, {})", at[0], at[1], at[2])
        ));
        self.transform().expect("the freeze goes out").0
    }

    // A pickup of the resource near the player; its id and revision.
    fn pickup(&mut self, id: ResourceId, offset: f32) -> (u32, u32) {
        let at = self.spawn_at(offset);
        assert!(self.call(id, &format!("return place_pickup({}, {}, {})", at[0], at[1], at[2])));
        let (pickup, rev, _) = self.pickup_shown().expect("streamed to the player");
        (pickup, rev)
    }

    // A gang zone of the resource by the player, shown to everyone unless `hidden`; its id and revision.
    fn zone(&mut self, id: ResourceId, offset: f32, hidden: bool) -> (u32, u32) {
        let at = self.spawn_at(offset);
        let visible = !hidden;
        assert!(self.call(id, &format!("return place_zone({}, {}, {visible})", at[0], at[1])));
        let zone = *self
            .h
            .host
            .registries
            .borrow()
            .owned
            .ids_of::<crate::sdk::GangZoneId>(id)
            .last()
            .expect("made");
        let rev = self.h.session.api().gang_zone_rev(zone).expect("known");
        (zone.0, rev)
    }

    // A cylinder of the resource by the player, its outline shown to it unless `hidden`; its id and revision.
    fn shape(&mut self, id: ResourceId, offset: f32, hidden: bool) -> (u32, u32) {
        let at = self.spawn_at(offset);
        let shown = !hidden;
        assert!(self.call(
            id,
            &format!("return place_shape({}, {}, {}, {shown})", at[0], at[1], at[2])
        ));
        self.last_shape(id)
    }

    // A square polygon of the resource by the player, its outline shown to it; its id and revision.
    fn polygon(&mut self, id: ResourceId, offset: f32) -> (u32, u32) {
        let at = self.spawn_at(offset);
        assert!(self.call(id, &format!("return place_polygon({}, {}, {})", at[0], at[1], at[2])));
        self.last_shape(id)
    }

    // The colshape the resource made last: its id and revision.
    fn last_shape(&mut self, id: ResourceId) -> (u32, u32) {
        let shape = self
            .h
            .host
            .registries
            .borrow()
            .owned
            .ids_of::<crate::sdk::ColshapeId>(id)
            .last()
            .copied()
            .expect("made");
        let rev = self.h.session.api().colshape_rev(shape).expect("known");
        (shape.0, rev)
    }

    // A colshape `id` shown since the last call, to whom.
    fn shape_shown_to(&self, id: u32) -> Vec<SocketAddr> {
        self.sends
                .iter()
                .filter(|send| {
                    matches!(send.packet, Outbound::ColshapeShape { colshape_id, active: true, .. } if colshape_id == id)
                })
                .flat_map(|send| send.to.clone())
                .collect()
    }

    // The last colshape shown: id, revision, form, a and b.
    fn shape_shown(&self) -> Option<ShownShape> {
        self.sends.iter().rev().find_map(|send| match send.packet {
            Outbound::ColshapeShape {
                colshape_id,
                active: true,
                rev,
                form,
                a,
                b,
                ..
            } => Some((colshape_id, rev, form, a, b)),
            _ => None,
        })
    }

    // The server's pass of a tick: what a refusal left stale goes out here.
    fn tick(&mut self) {
        self.sends = self.h.session.tick();
    }

    // A zone `id` shown since the last call, to whom.
    fn zone_shown_to(&self, id: u32) -> Vec<SocketAddr> {
        self.sends
            .iter()
            .filter(|send| matches!(send.packet, Outbound::GangZone { zone_id, active: true, .. } if zone_id == id))
            .flat_map(|send| send.to.clone())
            .collect()
    }

    // The last zone shown: id, revision, min and max.
    fn zone_shown(&self) -> Option<(u32, u32, [f32; 2], [f32; 2])> {
        self.sends.iter().rev().find_map(|send| match send.packet {
            Outbound::GangZone {
                zone_id,
                active: true,
                rev,
                min,
                max,
                ..
            } => Some((zone_id, rev, min, max)),
            _ => None,
        })
    }

    // The last pickup shown: id, revision, position.
    fn pickup_shown(&self) -> Option<(u32, u32, [f32; 3])> {
        self.sends.iter().rev().find_map(|send| match send.packet {
            Outbound::PickupSync {
                pickup_id,
                active: true,
                rev,
                pos,
                ..
            } => Some((pickup_id, rev, pos)),
            _ => None,
        })
    }

    // The last VehicleTransform sent: vehicle id, pose revision, position.
    fn transform(&self) -> Option<(u32, u16, [f32; 3])> {
        self.sends.iter().rev().find_map(|send| match send.packet {
            Outbound::VehicleTransform {
                vehicle_id,
                pose_rev,
                pos,
                ..
            } => Some((vehicle_id, pose_rev, pos)),
            _ => None,
        })
    }

    fn shown(&self) -> Option<(u32, u32)> {
        self.sends.iter().rev().find_map(|send| match send.packet {
            Outbound::ObjectState {
                object_id,
                rev,
                active: true,
                ..
            } => Some((object_id, rev)),
            _ => None,
        })
    }

    fn edit(&mut self, action: u8, object_id: u32, rev: u32, pos: [f32; 3], rot: [f32; 3]) {
        self.edit_entity(action, EDIT_KIND_OBJECT, object_id, rev, pos, rot);
    }

    fn edit_entity(&mut self, action: u8, kind: u8, id: u32, rev: u32, pos: [f32; 3], rot: [f32; 3]) {
        self.edit_points(action, kind, id, rev, pos, rot, EditPoints::default());
    }

    // A commit's part of the points of polygon `id` at `rev` from its floor up to its roof.
    #[allow(clippy::too_many_arguments)]
    fn commit_part(
        &mut self,
        id: u32,
        rev: u32,
        floor: f32,
        roof: f32,
        points: usize,
        first: usize,
        part: &[[f32; 2]],
    ) {
        let part = EditPoints::new(points as u16, first as u16, part).expect("a part the wire carries");
        let (pos, rot) = ([0.0, 0.0, floor], [0.0, 0.0, roof]);
        self.edit_points(EDIT_COMMIT, EDIT_KIND_COLSHAPE, id, rev, pos, rot, part);
    }

    // A polygon commit: its points in as many parts as the wire takes.
    fn commit_polygon(&mut self, id: u32, rev: u32, floor: f32, roof: f32, points: &[[f32; 2]]) {
        for (i, part) in points.chunks(COLSHAPE_PART_POINTS).enumerate() {
            self.commit_part(id, rev, floor, roof, points.len(), i * COLSHAPE_PART_POINTS, part);
        }
    }

    // The parts of the last polygon shown: its revision, floor, roof and points.
    fn polygon_shown(&self) -> Option<(u32, f32, f32, Vec<[f32; 2]>)> {
        let mut out: Option<(u32, f32, f32, Vec<[f32; 2]>)> = None;
        for send in &self.sends {
            if let Outbound::ColshapeShape {
                active: true,
                form: COLSHAPE_POLYGON,
                a,
                b,
                rev,
                first,
                ref part,
                ..
            } = send.packet
            {
                match out.as_mut() {
                    Some(shown) if first > 0 && shown.0 == rev => shown.3.extend_from_slice(part),
                    _ => out = Some((rev, a[2], b[2], part.clone())),
                }
            }
        }
        out
    }

    #[allow(clippy::too_many_arguments)]
    fn edit_points(
        &mut self,
        action: u8,
        kind: u8,
        id: u32,
        rev: u32,
        pos: [f32; 3],
        rot: [f32; 3],
        points: EditPoints,
    ) {
        let event_id = self.next_event;
        self.next_event += 1;
        self.sends = self.h.session.handle(
            Inbound::EntityEdit {
                event_id,
                action,
                kind,
                id,
                rev,
                pos,
                rot,
                points,
            },
            host_addr(1),
        );
        self.sends.extend(crate::event_dispatch::after_packet(
            &mut self.h.session,
            &mut self.h.host,
        ));
    }

    fn pick(&mut self, object_id: u32) {
        self.edit(EDIT_SELECT, object_id, 0, [0.0; 3], [0.0; 3]);
    }

    fn log(&self) -> Vec<String> {
        std::mem::take(&mut *self.log.borrow_mut())
    }
}

#[test]
fn a_session_takes_the_camera_and_the_controls_and_gives_them_back() {
    let mut f = Fixture::new();
    let editor = f.editor;
    assert!(f.call(editor, "return begin()"));
    let kinds: Vec<_> = f
        .sends
        .iter()
        .filter_map(|send| match send.packet {
            Outbound::SetFrozen { frozen, .. } => Some(format!("frozen {frozen}")),
            Outbound::SetCamera { mode, .. } => Some(format!("camera {mode}")),
            Outbound::EditState { active, .. } => Some(format!("edit {active}")),
            _ => None,
        })
        .collect();
    assert_eq!(
        kinds,
        ["frozen true", format!("camera {CAMERA_FREE}").as_str(), "edit true"]
    );
    assert!(!f.call(editor, "return begin()"), "one session a player");
    assert!(!f.call(editor, "return fixed()"), "the session flies the camera");
    let other = f.other;
    assert!(!f.call(other, "return steal()"), "only the resource that opened it");
    assert!(f.call(editor, "return finish()"));
    let kinds: Vec<_> = f
        .sends
        .iter()
        .filter_map(|send| match send.packet {
            Outbound::SetFrozen { frozen, .. } => Some(format!("frozen {frozen}")),
            Outbound::SetCamera { mode, .. } => Some(format!("camera {mode}")),
            Outbound::EditState { active, .. } => Some(format!("edit {active}")),
            _ => None,
        })
        .collect();
    assert_eq!(
        kinds,
        ["edit false", format!("camera {CAMERA_OWN}").as_str(), "frozen false"]
    );
    assert!(!f.call(editor, "return finish()"), "nothing left to end");
}

#[test]
fn nothing_counts_without_a_session() {
    let mut f = Fixture::new();
    let editor = f.editor;
    let (object, rev) = f.object(editor, 10.0);
    f.pick(object);
    f.edit(EDIT_COMMIT, object, rev, [1.0; 3], [0.0; 3]);
    assert!(f.log().is_empty());
    assert!(!f.call(editor, "return camera()"));
    f.h.session.handle(
        Inbound::EditCamera {
            seq: 1,
            pos: [1.0; 3],
            front: [1.0, 0.0, 0.0],
        },
        host_addr(1),
    );
    assert!(!f.call(editor, "return camera()"));
    assert_eq!(
        f.h.session.api().player(PlayerId(0)).expect("known").camera,
        CameraView::Own
    );
}

#[test]
fn a_commit_goes_through_only_on_the_selected_object_and_its_revision() {
    let mut f = Fixture::new();
    let editor = f.editor;
    let (object, rev) = f.object(editor, 10.0);
    assert!(f.call(editor, "return begin()"));
    let pos = f.spawn_at(20.0);
    let rot = [0.0, 0.0, 30.0];

    f.edit(EDIT_COMMIT, object, rev, pos, rot);
    assert!(f.log().is_empty(), "not selected");
    assert_eq!(f.shown().map(|s| s.0), Some(object), "the proposed pose goes away");

    f.pick(object);
    assert_eq!(f.log(), ["select 3095 select"]);

    for (bad_pos, bad_rot) in [
        ([f32::NAN, 0.0, 0.0], rot),
        ([f32::INFINITY, 0.0, 0.0], rot),
        ([90_000.0, 0.0, 0.0], rot),
        (pos, [f32::NAN, 0.0, 0.0]),
        (pos, [9000.0, 0.0, 0.0]),
    ] {
        f.edit(EDIT_COMMIT, object, rev, bad_pos, bad_rot);
        assert!(f.log().is_empty());
        assert_eq!(f.shown().map(|s| s.0), Some(object));
    }
    f.edit(EDIT_COMMIT, object, rev + 1, pos, rot);
    assert!(f.log().is_empty(), "stale revision");

    f.edit(EDIT_COMMIT, object, rev, pos, rot);
    assert_eq!(f.log(), [format!("edit {}", pos[0] as i32)]);
    let (_, new_rev) = f.shown().expect("the applied pose goes out");
    assert_ne!(new_rev, rev);
    let (at, turned) = f.h.session.api().object_pose(ObjectId(object)).expect("there");
    assert_eq!((at, turned), (pos, rot));

    let to = f.spawn_at(5.0);
    f.edit(EDIT_COMMIT, object, rev, to, rot);
    assert!(f.log().is_empty(), "the old revision is spent");

    f.edit_entity(EDIT_DESELECT, 7, 0, 0, [0.0; 3], [0.0; 3]);
    assert!(f.log().is_empty(), "an unknown kind deselects nothing");
    f.edit(EDIT_DESELECT, 0, 0, [0.0; 3], [0.0; 3]);
    assert_eq!(f.log(), ["select none select"]);
    f.edit(EDIT_COMMIT, object, new_rev, pos, rot);
    assert!(f.log().is_empty(), "no longer selected");
}

#[test]
fn a_vehicle_commit_goes_through_only_on_the_selected_vehicle_and_its_revision() {
    let mut f = Fixture::new();
    let editor = f.editor;
    let (vehicle, rev) = f.vehicle(editor, 10.0);
    assert!(f.call(editor, "return begin()"));
    let pos = f.spawn_at(20.0);
    let rot = [5.0, -10.0, 90.0];

    f.edit_entity(EDIT_COMMIT, EDIT_KIND_VEHICLE, vehicle, rev, pos, rot);
    assert!(f.log().is_empty(), "not selected");
    let (_, resent, _) = f.transform().expect("the proposed pose goes away");
    assert_eq!(u32::from(resent), rev, "the same revision: a refusal moves nothing");
    assert!(
        f.sends.iter().all(|send| send.to == [host_addr(1)]),
        "only the proposer hears of it"
    );

    f.edit_entity(EDIT_SELECT, EDIT_KIND_VEHICLE, vehicle, 0, [0.0; 3], [0.0; 3]);
    assert_eq!(f.log(), ["select 411 select"]);
    assert!(
        f.h.session.api().vehicle_pose_rev(VehicleId(vehicle)) == Some(rev as u16),
        "a pick moves nothing"
    );

    for (bad_pos, bad_rot) in [
        ([f32::NAN, 0.0, 0.0], rot),
        ([f32::INFINITY, 0.0, 0.0], rot),
        ([90_000.0, 0.0, 0.0], rot),
        (pos, [f32::NAN, 0.0, 0.0]),
        (pos, [0.0, 9000.0, 0.0]),
    ] {
        f.edit_entity(EDIT_COMMIT, EDIT_KIND_VEHICLE, vehicle, rev, bad_pos, bad_rot);
        assert!(f.log().is_empty());
        assert_eq!(f.transform().map(|t| t.1), Some(rev as u16), "taken back");
    }
    f.edit_entity(EDIT_COMMIT, EDIT_KIND_VEHICLE, vehicle, rev + 1, pos, rot);
    assert!(f.log().is_empty(), "a revision not given yet");
    f.edit_entity(EDIT_COMMIT, EDIT_KIND_OBJECT, vehicle, rev, pos, rot);
    assert!(f.log().is_empty(), "the vehicle's id as an object");
    assert_eq!(
        f.h.session.api().vehicle_pose_rev(VehicleId(vehicle)),
        Some(rev as u16),
        "no refusal moved it"
    );

    f.edit_entity(EDIT_COMMIT, EDIT_KIND_VEHICLE, vehicle, rev, pos, rot);
    assert_eq!(f.log(), [format!("edit {}", pos[0] as i32)]);
    let (_, moved_rev, at) = f.transform().expect("the applied pose goes out");
    assert_eq!(at, pos);
    assert!(u32::from(moved_rev) > rev);
    let vehicle_now = f.h.session.api().vehicle(VehicleId(vehicle)).expect("known");
    assert_eq!(vehicle_now.pos, pos);
    for (got, want) in vehicle_now.rotation.iter().zip(rot) {
        assert!((got - want).abs() < 0.01, "{:?}", vehicle_now.rotation);
    }

    let to = f.spawn_at(5.0);
    f.edit_entity(EDIT_COMMIT, EDIT_KIND_VEHICLE, vehicle, rev, to, rot);
    assert!(f.log().is_empty(), "the old revision is spent");
}

#[test]
fn a_pickup_commit_goes_through_only_on_the_selected_pickup_and_its_revision() {
    let mut f = Fixture::new();
    let editor = f.editor;
    let (pickup, rev) = f.pickup(editor, 5.0);
    let start = f.spawn_at(5.0);
    assert!(f.call(editor, "return begin()"));
    let pos = f.spawn_at(8.0);

    f.edit_entity(EDIT_COMMIT, EDIT_KIND_PICKUP, pickup, rev, pos, [0.0; 3]);
    assert!(f.log().is_empty(), "not selected");
    assert_eq!(
        f.pickup_shown(),
        Some((pickup, rev, start)),
        "the proposed pose goes away"
    );
    assert!(
        f.sends.iter().all(|send| send.to == [host_addr(1)]),
        "only the proposer hears of it"
    );

    f.edit_entity(EDIT_SELECT, EDIT_KIND_PICKUP, pickup, 0, [0.0; 3], [0.0; 3]);
    assert_eq!(f.log(), ["select pickup select"]);

    for (bad_pos, bad_rot) in [
        ([f32::NAN, 0.0, 0.0], [0.0; 3]),
        ([f32::INFINITY, 0.0, 0.0], [0.0; 3]),
        ([4100.0, 0.0, 0.0], [0.0; 3]),
        ([0.0, 0.0, -300.0], [0.0; 3]),
        (pos, [0.0, 0.0, 90.0]),
        (pos, [f32::NAN, 0.0, 0.0]),
    ] {
        f.edit_entity(EDIT_COMMIT, EDIT_KIND_PICKUP, pickup, rev, bad_pos, bad_rot);
        assert!(f.log().is_empty(), "{bad_pos:?} {bad_rot:?}");
        assert_eq!(f.pickup_shown(), Some((pickup, rev, start)), "taken back");
    }
    f.edit_entity(EDIT_COMMIT, EDIT_KIND_PICKUP, pickup, rev + 1, pos, [0.0; 3]);
    assert!(f.log().is_empty(), "a revision not given yet");
    f.edit_entity(EDIT_COMMIT, EDIT_KIND_VEHICLE, pickup, rev, pos, [0.0; 3]);
    assert!(f.log().is_empty(), "the id of the pickup as a vehicle");
    assert_eq!(
        f.h.session.api().pickup_pose_rev(PickupId(pickup)),
        Some(rev),
        "no refusal moved it"
    );

    f.edit_entity(EDIT_COMMIT, EDIT_KIND_PICKUP, pickup, rev, pos, [0.0; 3]);
    assert_eq!(f.log(), [format!("edit {}", pos[0] as i32)]);
    let (_, moved_rev, at) = f.pickup_shown().expect("the applied pose goes out");
    assert_eq!((moved_rev, at), (rev + 1, pos));

    f.edit_entity(EDIT_COMMIT, EDIT_KIND_PICKUP, pickup, rev, start, [0.0; 3]);
    assert!(f.log().is_empty(), "the old revision is spent");
    assert!(
        f.call(editor, "return select_pickup()"),
        "the resource selects a pickup"
    );
}

#[test]
fn only_the_resources_own_pickups_in_reach_can_be_picked() {
    let mut f = Fixture::new();
    let (editor, other) = (f.editor, f.other);
    let (foreign, foreign_rev) = f.pickup(other, 5.0);
    assert!(f.call(editor, "return begin()"));
    f.edit_entity(EDIT_SELECT, EDIT_KIND_PICKUP, foreign, 0, [0.0; 3], [0.0; 3]);
    assert!(f.log().is_empty(), "another resource's pickup");
    let to = f.spawn_at(8.0);
    f.edit_entity(EDIT_COMMIT, EDIT_KIND_PICKUP, foreign, foreign_rev, to, [0.0; 3]);
    assert!(f.log().is_empty());
    assert_eq!(f.h.session.api().pickup_pose_rev(PickupId(foreign)), Some(foreign_rev));

    let (far, _) = f.pickup(editor, 5.0);
    let at = f.spawn_at(5.0);
    let moved =
        f.h.session
            .api()
            .set_pickup_position(PickupId(far), [at[0] - 2000.0, at[1], at[2]]);
    assert!(moved.is_ok());
    f.edit_entity(EDIT_SELECT, EDIT_KIND_PICKUP, far, 0, [0.0; 3], [0.0; 3]);
    assert!(f.log().is_empty(), "not streamed to the player");
    f.edit_entity(EDIT_SELECT, EDIT_KIND_PICKUP, 999_999, 0, [0.0; 3], [0.0; 3]);
    assert!(f.log().is_empty(), "no such pickup");

    let (hidden, _) = f.pickup(editor, 5.0);
    f.h.session.saturate_reliable_tx(0);
    let hide = f.h.session.api().set_pickup_visible(PickupId(hidden), None, false);
    assert!(hide.is_ok());
    assert!(
        f.h.session.api().is_pickup_streamed(PlayerId(0), PickupId(hidden)),
        "the hide found no room"
    );
    f.edit_entity(EDIT_SELECT, EDIT_KIND_PICKUP, hidden, 0, [0.0; 3], [0.0; 3]);
    assert!(f.log().is_empty(), "hidden from the player");
}

#[test]
fn a_pose_refused_while_the_pickup_is_hidden_goes_away_when_it_is_shown_again() {
    let mut f = Fixture::new();
    let editor = f.editor;
    let (pickup, rev) = f.pickup(editor, 5.0);
    let start = f.spawn_at(5.0);
    assert!(f.call(editor, "return begin()"));
    f.edit_entity(EDIT_SELECT, EDIT_KIND_PICKUP, pickup, 0, [0.0; 3], [0.0; 3]);
    assert_eq!(f.log(), ["select pickup select"]);

    f.h.session.saturate_reliable_tx(0);
    let hide = f.h.session.api().set_pickup_visible(PickupId(pickup), None, false);
    assert!(hide.is_ok());
    let proposed = f.spawn_at(8.0);
    f.edit_entity(EDIT_COMMIT, EDIT_KIND_PICKUP, pickup, rev, proposed, [0.0; 3]);
    assert!(f.log().is_empty(), "refused: hidden from the player");
    assert_eq!(f.pickup_shown(), None, "nothing is sent while it is hidden");

    f.h.session.handle(Inbound::ClientAck { ack: 10_000 }, host_addr(1));
    let shown = f.h.session.api().set_pickup_visible(PickupId(pickup), None, true);
    f.sends = shown.expect("shown");
    assert_eq!(
        f.pickup_shown(),
        Some((pickup, rev, start)),
        "the copy that kept the proposed pose is shown again where the pickup is"
    );
}

#[test]
fn a_gang_zone_commit_goes_through_only_on_the_selected_zone_and_its_revision() {
    let mut f = Fixture::new();
    let editor = f.editor;
    let (zone, rev) = f.zone(editor, 5.0, false);
    let (_, _, start_min, start_max) = f.zone_shown().expect("shown to the player");
    // Another viewer of the zone: everyone in the world sees it.
    connect(&mut f.h.session, host_addr(2));
    spawn_player(&mut f.h.session, host_addr(2), 1);
    f.tick();
    assert!(f.call(editor, "return begin()"));
    let at = f.spawn_at(20.0);
    let (min, max) = ([at[0], at[1], 0.0], [at[0] + 30.0, at[1] + 15.0, 0.0]);

    f.edit_entity(EDIT_COMMIT, EDIT_KIND_GANG_ZONE, zone, rev, min, max);
    assert!(f.log().is_empty(), "not selected");
    assert!(f.zone_shown_to(zone).is_empty(), "a refusal costs no pass of its own");
    f.tick();
    assert_eq!(
        f.zone_shown(),
        Some((zone, rev, start_min, start_max)),
        "the proposed rectangle goes away"
    );
    assert_eq!(f.zone_shown_to(zone), [host_addr(1)], "only the proposer hears of it");

    f.edit_entity(EDIT_SELECT, EDIT_KIND_GANG_ZONE, zone, 0, [0.0; 3], [0.0; 3]);
    assert_eq!(f.log(), ["select zone select"]);

    for (name, bad_min, bad_max) in [
        ("a height", [min[0], min[1], 1.0], max),
        ("a max height", min, [max[0], max[1], 1.0]),
        ("min equal to max", min, [min[0], max[1], 0.0]),
        ("min past max", max, min),
        ("NaN", [f32::NAN, min[1], 0.0], max),
        ("infinite", min, [f32::INFINITY, max[1], 0.0]),
        ("outside the world", min, [7000.0, max[1], 0.0]),
    ] {
        f.edit_entity(EDIT_COMMIT, EDIT_KIND_GANG_ZONE, zone, rev, bad_min, bad_max);
        assert!(f.log().is_empty(), "{name}");
        f.tick();
        assert_eq!(
            f.zone_shown(),
            Some((zone, rev, start_min, start_max)),
            "{name}: taken back"
        );
    }
    f.edit_entity(EDIT_COMMIT, EDIT_KIND_GANG_ZONE, zone, rev + 1, min, max);
    assert!(f.log().is_empty(), "a revision not given yet");
    f.edit_entity(EDIT_COMMIT, EDIT_KIND_PICKUP, zone, rev, min, max);
    assert!(f.log().is_empty(), "the id of the zone as a pickup");
    assert_eq!(
        f.h.session.api().gang_zone_rev(GangZoneId(zone)),
        Some(rev),
        "no refusal changed it"
    );

    f.edit_entity(EDIT_COMMIT, EDIT_KIND_GANG_ZONE, zone, rev, min, max);
    assert_eq!(f.log(), [format!("edit {}", min[0].floor() as i32)]);
    assert_eq!(
        f.zone_shown(),
        Some((zone, rev + 1, [min[0], min[1]], [max[0], max[1]])),
        "the applied rectangle goes out"
    );

    f.edit_entity(EDIT_COMMIT, EDIT_KIND_GANG_ZONE, zone, rev, min, max);
    assert!(f.log().is_empty(), "the old revision is spent");
    assert!(f.call(editor, "return select_zone()"), "the resource selects a zone");
}

#[test]
fn only_the_resources_own_zones_shown_to_the_player_can_be_picked() {
    let mut f = Fixture::new();
    let (editor, other) = (f.editor, f.other);
    let (foreign, foreign_rev) = f.zone(other, 5.0, false);
    assert!(f.call(editor, "return begin()"));
    f.edit_entity(EDIT_SELECT, EDIT_KIND_GANG_ZONE, foreign, 0, [0.0; 3], [0.0; 3]);
    assert!(f.log().is_empty(), "another resource's zone");
    assert!(
        f.sends
            .iter()
            .any(|send| matches!(send.packet, Outbound::EditState { selected: 0, .. })),
        "the client drops its selection"
    );
    let at = f.spawn_at(20.0);
    let (min, max) = ([at[0], at[1], 0.0], [at[0] + 30.0, at[1] + 15.0, 0.0]);
    f.edit_entity(EDIT_COMMIT, EDIT_KIND_GANG_ZONE, foreign, foreign_rev, min, max);
    assert!(f.log().is_empty());
    assert_eq!(f.h.session.api().gang_zone_rev(GangZoneId(foreign)), Some(foreign_rev));

    // Selected by the resource, never by the client: still the other resource's.
    let selected = EditParams {
        selected: Some(Some(EditEntity::GangZone(GangZoneId(foreign)))),
        ..EditParams::default()
    };
    f.h.session.api().update_edit(PlayerId(0), selected).expect("open");
    f.edit_entity(EDIT_COMMIT, EDIT_KIND_GANG_ZONE, foreign, foreign_rev, min, max);
    assert!(f.log().is_empty(), "a commit on another resource's zone");
    assert_eq!(f.h.session.api().gang_zone_rev(GangZoneId(foreign)), Some(foreign_rev));

    let (hidden, hidden_rev) = f.zone(editor, 6.0, true);
    f.edit_entity(EDIT_SELECT, EDIT_KIND_GANG_ZONE, hidden, 0, [0.0; 3], [0.0; 3]);
    assert!(f.log().is_empty(), "not shown to the player");
    f.edit_entity(EDIT_COMMIT, EDIT_KIND_GANG_ZONE, hidden, hidden_rev, min, max);
    f.tick();
    assert!(f.zone_shown_to(hidden).is_empty(), "a refusal shows no hidden zone");
    f.edit_entity(EDIT_COMMIT, EDIT_KIND_GANG_ZONE, 999_999, 1, min, max);
    f.tick();
    assert!(f.zone_shown_to(999_999).is_empty(), "nor one that is not there");

    let (own, own_rev) = f.zone(editor, 7.0, false);
    f.h.session.api().set_virtual_world(PlayerId(0), 7).expect("known");
    f.edit_entity(EDIT_SELECT, EDIT_KIND_GANG_ZONE, own, 0, [0.0; 3], [0.0; 3]);
    assert!(f.log().is_empty(), "a zone of another world");
    f.edit_entity(EDIT_COMMIT, EDIT_KIND_GANG_ZONE, own, own_rev, min, max);
    f.tick();
    assert!(
        f.zone_shown_to(own).is_empty(),
        "a refusal shows no zone of another world"
    );
    f.h.session.api().set_virtual_world(PlayerId(0), 0).expect("known");
    assert!(f.call(editor, "return to_interior(3)"));
    f.edit_entity(EDIT_SELECT, EDIT_KIND_GANG_ZONE, own, 0, [0.0; 3], [0.0; 3]);
    assert!(f.log().is_empty(), "a zone of another interior");
    assert!(f.call(editor, "return to_interior(0)"));
    f.edit_entity(EDIT_SELECT, EDIT_KIND_GANG_ZONE, 999_999, 0, [0.0; 3], [0.0; 3]);
    assert!(f.log().is_empty(), "no such zone");
    f.edit_entity(EDIT_PICK, EDIT_KIND_GANG_ZONE, own, 0, [0.0; 3], [0.0; 3]);
    assert!(f.log().is_empty(), "a pick nobody asked for");
    f.edit_entity(EDIT_SELECT, EDIT_KIND_GANG_ZONE, own, 0, [0.0; 3], [0.0; 3]);
    assert_eq!(f.log(), ["select zone select"]);

    // Hidden from the player after its pick: the commit checks again, and the refusal shows nothing.
    assert!(f.call(editor, "return hide_zone()"));
    f.tick();
    f.edit_entity(EDIT_COMMIT, EDIT_KIND_GANG_ZONE, own, own_rev, min, max);
    assert!(f.log().is_empty(), "hidden since its pick");
    f.tick();
    assert!(f.zone_shown_to(own).is_empty());
    assert_eq!(f.h.session.api().gang_zone_rev(GangZoneId(own)), Some(own_rev));
}

#[test]
fn a_colshape_commit_goes_through_only_on_the_selected_shape_of_its_kind_and_revision() {
    let mut f = Fixture::new();
    let editor = f.editor;
    let (shape, rev) = f.shape(editor, 5.0, false);
    let (_, _, form, start_a, start_b) = f.shape_shown().expect("shown to the player");
    assert_eq!((form, start_b), (COLSHAPE_CYLINDER, [4.0, 6.0, 0.0]));
    // Another player, shown nothing: an outline goes only to whom the resource shows it.
    connect(&mut f.h.session, host_addr(2));
    spawn_player(&mut f.h.session, host_addr(2), 1);
    f.tick();
    assert!(f.shape_shown_to(shape).is_empty());
    assert!(f.call(editor, "return begin()"));
    let at = f.spawn_at(20.0);
    let (base, size) = (at, [7.0, 3.0, 0.0]);

    f.edit_entity(EDIT_COMMIT, EDIT_KIND_COLSHAPE, shape, rev, base, size);
    assert!(f.log().is_empty(), "not selected");
    assert!(f.shape_shown_to(shape).is_empty(), "a refusal costs no pass of its own");
    f.tick();
    assert_eq!(
        f.shape_shown(),
        Some((shape, rev, COLSHAPE_CYLINDER, start_a, start_b)),
        "the proposed form goes away"
    );
    assert_eq!(f.shape_shown_to(shape), [host_addr(1)], "only the proposer hears of it");

    f.edit_entity(EDIT_SELECT, EDIT_KIND_COLSHAPE, shape, 0, [0.0; 3], [0.0; 3]);
    assert_eq!(f.log(), ["select shape select"]);

    for (name, bad_base, bad_size) in [
        (
            "a box's max on a cylinder",
            base,
            [base[0] + 5.0, base[1] + 5.0, base[2] + 5.0],
        ),
        ("a sphere's fields on a cylinder", base, [7.0, 0.0, 0.0]),
        ("a radius of 0", base, [0.0, 3.0, 0.0]),
        ("a negative height", base, [7.0, -3.0, 0.0]),
        ("a radius past the limit", base, [COLSHAPE_MAX_SIZE + 1.0, 3.0, 0.0]),
        ("NaN", [f32::NAN, base[1], base[2]], size),
        ("infinite", base, [f32::INFINITY, 3.0, 0.0]),
        ("outside the world", [7000.0, base[1], base[2]], size),
    ] {
        f.edit_entity(EDIT_COMMIT, EDIT_KIND_COLSHAPE, shape, rev, bad_base, bad_size);
        assert!(f.log().is_empty(), "{name}");
        f.tick();
        assert_eq!(
            f.shape_shown(),
            Some((shape, rev, COLSHAPE_CYLINDER, start_a, start_b)),
            "{name}: taken back"
        );
    }
    let points = vec![[base[0], base[1]]; COLSHAPE_PART_POINTS];
    f.commit_part(shape, rev, base[2], base[2] + 3.0, 200, 0, &points);
    assert!(f.log().is_empty(), "points on a cylinder");
    f.tick();
    assert_eq!(
        f.shape_shown(),
        Some((shape, rev, COLSHAPE_CYLINDER, start_a, start_b)),
        "points on a cylinder: taken back with their first part"
    );
    f.edit_entity(EDIT_COMMIT, EDIT_KIND_COLSHAPE, shape, rev + 1, base, size);
    assert!(f.log().is_empty(), "a revision not given yet");
    f.edit_entity(EDIT_COMMIT, EDIT_KIND_GANG_ZONE, shape, rev, base, size);
    assert!(f.log().is_empty(), "the id of the colshape as a gang zone");
    assert_eq!(
        f.h.session.api().colshape_rev(ColshapeId(shape)),
        Some(rev),
        "no refusal changed it"
    );

    f.edit_entity(EDIT_COMMIT, EDIT_KIND_COLSHAPE, shape, rev, base, size);
    assert_eq!(f.log(), [format!("shape cylinder {}", base[0].floor() as i32)]);
    assert_eq!(
        f.shape_shown(),
        Some((shape, rev + 1, COLSHAPE_CYLINDER, base, size)),
        "the applied form goes out"
    );
    assert_eq!(f.shape_shown_to(shape), [host_addr(1)]);

    f.edit_entity(EDIT_COMMIT, EDIT_KIND_COLSHAPE, shape, rev, base, size);
    assert!(f.log().is_empty(), "the old revision is spent");
    assert!(
        f.call(editor, "return select_shape()"),
        "the resource selects a colshape"
    );
}

#[test]
fn a_polygon_commit_comes_in_parts_and_may_add_or_remove_points() {
    let mut f = Fixture::new();
    let editor = f.editor;
    let (shape, rev) = f.polygon(editor, 5.0);
    let (_, floor, roof, square) = f.polygon_shown().expect("shown to the player");
    assert_eq!(square.len(), 4);
    assert!(f.call(editor, "return begin()"));
    f.edit_entity(EDIT_SELECT, EDIT_KIND_COLSHAPE, shape, 0, [0.0; 3], [0.0; 3]);
    assert_eq!(f.log(), ["select shape select"]);
    let at = f.spawn_at(5.0);
    let ring = |n: usize, r: f32| -> Vec<[f32; 2]> {
        (0..n)
            .map(|i| {
                let angle = i as f32 / n as f32 * std::f32::consts::TAU;
                [at[0] + r * angle.cos(), at[1] + r * angle.sin()]
            })
            .collect()
    };
    let round = ring(200, 20.0);

    // A part that does not go on from the one before it.
    f.commit_part(shape, rev, floor, roof, 200, 128, &round[128..]);
    assert!(f.log().is_empty(), "no first part");
    f.tick();
    assert_eq!(
        f.polygon_shown(),
        Some((rev, floor, roof, square.clone())),
        "taken back"
    );
    f.commit_part(shape, rev, floor, roof, 200, 0, &round[..128]);
    f.commit_part(shape, rev, floor - 1.0, roof, 200, 128, &round[128..]);
    assert!(f.log().is_empty(), "a part with another floor");
    f.tick();
    assert_eq!(
        f.polygon_shown(),
        Some((rev, floor, roof, square.clone())),
        "taken back"
    );

    f.commit_part(shape, rev, floor, roof, 200, 0, &round[..128]);
    assert!(
        f.log().is_empty() && f.polygon_shown().is_none(),
        "the first of two parts waits"
    );
    f.commit_part(shape, rev, floor, roof, 200, 128, &round[128..]);
    assert_eq!(f.log(), ["shape polygon 200"], "a corner added");
    assert_eq!(
        f.polygon_shown(),
        Some((rev + 1, floor, roof, round.clone())),
        "in two parts"
    );

    let notch = vec![round[0], round[50], round[100], [at[0], at[1]], round[150]];
    f.commit_polygon(shape, rev + 1, floor, roof + 2.0, &notch);
    assert_eq!(f.log(), ["shape polygon 5"], "corners removed, a roof raised");
    assert_eq!(f.polygon_shown(), Some((rev + 2, floor, roof + 2.0, notch.clone())));

    let refused: [(&str, f32, f32, Vec<[f32; 2]>); 4] = [
        (
            "edges that cross",
            floor,
            roof,
            vec![round[0], round[100], round[50], round[150]],
        ),
        ("a roof under the floor", roof, floor, notch.clone()),
        (
            "a point outside the world",
            floor,
            roof,
            vec![round[0], round[50], [7000.0, at[1]]],
        ),
        ("NaN", floor, roof, vec![round[0], round[50], [f32::NAN, at[1]]]),
    ];
    for (name, low, high, points) in refused {
        f.commit_polygon(shape, rev + 2, low, high, &points);
        assert!(f.log().is_empty(), "{name}");
        f.tick();
        assert_eq!(
            f.polygon_shown(),
            Some((rev + 2, floor, roof + 2.0, notch.clone())),
            "{name}: taken back"
        );
    }
    f.edit_entity(
        EDIT_COMMIT,
        EDIT_KIND_COLSHAPE,
        shape,
        rev + 2,
        [0.0, 0.0, floor],
        [0.0, 0.0, roof],
    );
    assert!(f.log().is_empty(), "a polygon without points");
}

#[test]
fn a_part_the_limit_drops_breaks_its_polygon_commit() {
    let mut f = Fixture::new();
    let editor = f.editor;
    let (shape, rev) = f.polygon(editor, 5.0);
    let (_, floor, roof, _) = f.polygon_shown().expect("shown to the player");
    assert!(f.call(editor, "return begin()"));
    let at = f.spawn_at(5.0);
    let ring = |r: f32| -> Vec<[f32; 2]> {
        (0..200)
            .map(|i| {
                let angle = i as f32 / 200.0 * std::f32::consts::TAU;
                [at[0] + r * angle.cos(), at[1] + r * angle.sin()]
            })
            .collect()
    };
    let (first, second) = (ring(20.0), ring(19.0));
    // 19 of the 20 at once; the first part takes the last one.
    for _ in 0..19 {
        f.edit_entity(EDIT_SELECT, EDIT_KIND_COLSHAPE, shape, 0, [0.0; 3], [0.0; 3]);
    }
    assert_eq!(f.log().len(), 19, "every selection within the limit");
    f.commit_part(shape, rev, floor, roof, 200, 0, &first[..128]);
    // The first commit's last part and the second's first one both go over the limit.
    f.commit_part(shape, rev, floor, roof, 200, 128, &first[128..]);
    f.commit_part(shape, rev, floor, roof, 200, 0, &second[..128]);
    assert!(f.log().is_empty(), "over the limit");
    f.h.session.advance(std::time::Duration::from_secs(3));
    f.commit_part(shape, rev, floor, roof, 200, 128, &second[128..]);
    assert!(f.log().is_empty(), "the halves of two commits do not join");
    f.commit_polygon(shape, rev, floor, roof, &second);
    assert_eq!(f.log(), ["shape polygon 200"], "a whole commit after it");
}

#[test]
fn only_the_resources_own_colshapes_shown_to_the_player_can_be_picked() {
    let mut f = Fixture::new();
    let (editor, other) = (f.editor, f.other);
    let (foreign, foreign_rev) = f.shape(other, 5.0, false);
    assert!(f.call(editor, "return begin()"));
    f.edit_entity(EDIT_SELECT, EDIT_KIND_COLSHAPE, foreign, 0, [0.0; 3], [0.0; 3]);
    assert!(f.log().is_empty(), "another resource's colshape");
    assert!(
        f.sends
            .iter()
            .any(|send| matches!(send.packet, Outbound::EditState { selected: 0, .. })),
        "the client drops its selection"
    );
    let (base, size) = (f.spawn_at(20.0), [7.0, 3.0, 0.0]);
    let selected = EditParams {
        selected: Some(Some(EditEntity::Colshape(ColshapeId(foreign)))),
        ..EditParams::default()
    };
    f.h.session.api().update_edit(PlayerId(0), selected).expect("open");
    f.edit_entity(EDIT_COMMIT, EDIT_KIND_COLSHAPE, foreign, foreign_rev, base, size);
    assert!(f.log().is_empty(), "a commit on another resource's colshape");
    assert_eq!(f.h.session.api().colshape_rev(ColshapeId(foreign)), Some(foreign_rev));

    let (hidden, hidden_rev) = f.shape(editor, 6.0, true);
    f.edit_entity(EDIT_SELECT, EDIT_KIND_COLSHAPE, hidden, 0, [0.0; 3], [0.0; 3]);
    assert!(f.log().is_empty(), "not shown to the player");
    f.edit_entity(EDIT_COMMIT, EDIT_KIND_COLSHAPE, hidden, hidden_rev, base, size);
    f.tick();
    assert!(
        f.shape_shown_to(hidden).is_empty(),
        "a refusal shows no hidden colshape"
    );
    f.edit_entity(EDIT_COMMIT, EDIT_KIND_COLSHAPE, 999_999, 1, base, size);
    f.tick();
    assert!(f.shape_shown_to(999_999).is_empty(), "nor one that is not there");

    let (own, own_rev) = f.shape(editor, 7.0, false);
    f.h.session.api().set_virtual_world(PlayerId(0), 7).expect("known");
    f.edit_entity(EDIT_SELECT, EDIT_KIND_COLSHAPE, own, 0, [0.0; 3], [0.0; 3]);
    assert!(f.log().is_empty(), "a colshape of another world");
    f.edit_entity(EDIT_COMMIT, EDIT_KIND_COLSHAPE, own, own_rev, base, size);
    f.tick();
    assert!(
        f.shape_shown_to(own).is_empty(),
        "a refusal shows no colshape of another world"
    );
    f.h.session.api().set_virtual_world(PlayerId(0), 0).expect("known");
    assert!(f.call(editor, "return to_interior(3)"));
    f.edit_entity(EDIT_SELECT, EDIT_KIND_COLSHAPE, own, 0, [0.0; 3], [0.0; 3]);
    assert!(f.log().is_empty(), "a colshape of another interior");
    assert!(f.call(editor, "return to_interior(0)"));
    f.edit_entity(EDIT_PICK, EDIT_KIND_COLSHAPE, own, 0, [0.0; 3], [0.0; 3]);
    assert!(f.log().is_empty(), "a pick nobody asked for");
    f.edit_entity(EDIT_SELECT, EDIT_KIND_COLSHAPE, own, 0, [0.0; 3], [0.0; 3]);
    assert_eq!(f.log(), ["select shape select"]);

    // Hidden from the player after its pick: the commit checks again, and the refusal shows nothing.
    assert!(f.call(editor, "return hide_shape()"));
    f.tick();
    f.edit_entity(EDIT_COMMIT, EDIT_KIND_COLSHAPE, own, own_rev, base, size);
    assert!(f.log().is_empty(), "hidden since its pick");
    f.tick();
    assert!(f.shape_shown_to(own).is_empty());
    assert_eq!(f.h.session.api().colshape_rev(ColshapeId(own)), Some(own_rev));

    // Shown to another player only: not to the one who proposes.
    connect(&mut f.h.session, host_addr(2));
    spawn_player(&mut f.h.session, host_addr(2), 1);
    let (theirs, theirs_rev) = f.shape(editor, 8.0, true);
    assert!(f.call(editor, "return show_shape_to(1)"));
    assert_eq!(f.shape_shown_to(theirs), [host_addr(2)]);
    f.edit_entity(EDIT_SELECT, EDIT_KIND_COLSHAPE, theirs, 0, [0.0; 3], [0.0; 3]);
    assert!(f.log().is_empty(), "shown to another player");
    f.edit_entity(EDIT_COMMIT, EDIT_KIND_COLSHAPE, theirs, theirs_rev, base, size);
    assert!(f.log().is_empty());
    assert_eq!(f.h.session.api().colshape_rev(ColshapeId(theirs)), Some(theirs_rev));
}

#[test]
fn a_colshape_proposal_the_resource_leaves_is_taken_back() {
    let mut f = Fixture::new();
    let editor = f.editor;
    let (shape, rev) = f.shape(editor, 5.0, false);
    let (_, _, _, start_a, start_b) = f.shape_shown().expect("shown");
    assert!(f.call(editor, "return begin() and no_apply() and select_shape()"));
    let base = f.spawn_at(20.0);
    f.edit_entity(EDIT_COMMIT, EDIT_KIND_COLSHAPE, shape, rev, base, [7.0, 3.0, 0.0]);
    assert_eq!(f.log().len(), 1);
    f.tick();
    assert_eq!(
        f.shape_shown(),
        Some((shape, rev, COLSHAPE_CYLINDER, start_a, start_b)),
        "the same colshape again"
    );
}

#[test]
fn a_gang_zone_proposal_the_resource_leaves_is_taken_back() {
    let mut f = Fixture::new();
    let editor = f.editor;
    let (zone, rev) = f.zone(editor, 5.0, false);
    let (_, _, start_min, start_max) = f.zone_shown().expect("shown");
    assert!(f.call(editor, "return begin() and no_apply() and select_zone()"));
    let at = f.spawn_at(20.0);
    f.edit_entity(
        EDIT_COMMIT,
        EDIT_KIND_GANG_ZONE,
        zone,
        rev,
        [at[0], at[1], 0.0],
        [at[0] + 5.0, at[1] + 5.0, 0.0],
    );
    assert_eq!(f.log().len(), 1);
    f.tick();
    assert_eq!(
        f.zone_shown(),
        Some((zone, rev, start_min, start_max)),
        "the same zone again"
    );
}

#[test]
fn a_vehicle_proposal_the_resource_leaves_is_taken_back() {
    let mut f = Fixture::new();
    let editor = f.editor;
    let (vehicle, _) = f.vehicle(editor, 10.0);
    let start = f.transform().expect("frozen").2;
    assert!(f.call(editor, "return begin() and no_apply() and select_car()"));
    let rev = u32::from(f.h.session.api().vehicle_pose_rev(VehicleId(vehicle)).expect("known"));
    let to = f.spawn_at(20.0);
    f.edit_entity(EDIT_COMMIT, EDIT_KIND_VEHICLE, vehicle, rev, to, [0.0; 3]);
    assert_eq!(f.log().len(), 1);
    let (_, resent, at) = f.transform().expect("the same pose again");
    assert_eq!((u32::from(resent), at), (rev, start));
}

#[test]
fn only_the_resources_own_free_vehicles_can_be_picked() {
    let mut f = Fixture::new();
    let (editor, other) = (f.editor, f.other);
    let (foreign, _) = f.vehicle(other, 10.0);
    assert!(f.call(editor, "return begin()"));

    f.edit_entity(EDIT_SELECT, EDIT_KIND_VEHICLE, foreign, 0, [0.0; 3], [0.0; 3]);
    assert!(f.log().is_empty(), "another resource's vehicle");
    assert!(
        f.sends
            .iter()
            .any(|send| matches!(send.packet, Outbound::EditState { selected: 0, .. })),
        "the client drops its selection"
    );
    let foreign_rev = f.h.session.api().vehicle_pose_rev(VehicleId(foreign)).expect("known");
    let to = f.spawn_at(20.0);
    f.edit_entity(
        EDIT_COMMIT,
        EDIT_KIND_VEHICLE,
        foreign,
        u32::from(foreign_rev),
        to,
        [0.0; 3],
    );
    assert!(f.log().is_empty());
    assert_eq!(
        f.h.session.api().vehicle_pose_rev(VehicleId(foreign)),
        Some(foreign_rev),
        "a refused commit moves no one's vehicle"
    );
    f.h.session.api().set_virtual_world(PlayerId(0), 7).expect("known");
    f.edit_entity(
        EDIT_COMMIT,
        EDIT_KIND_VEHICLE,
        foreign,
        u32::from(foreign_rev),
        to,
        [0.0; 3],
    );
    assert!(f.transform().is_none(), "nothing about a vehicle of another world");
    f.h.session.api().set_virtual_world(PlayerId(0), 0).expect("known");
    f.edit_entity(EDIT_SELECT, EDIT_KIND_VEHICLE, 999_999, 0, [0.0; 3], [0.0; 3]);
    assert!(f.log().is_empty(), "no such vehicle");
    f.edit_entity(EDIT_SELECT, 7, foreign, 0, [0.0; 3], [0.0; 3]);
    assert!(f.log().is_empty(), "no such kind");

    let (own, _) = f.vehicle(editor, 12.0);
    f.edit_entity(EDIT_PICK, EDIT_KIND_VEHICLE, own, 0, [0.0; 3], [0.0; 3]);
    assert!(f.log().is_empty(), "a pick nobody asked for");

    connect(&mut f.h.session, host_addr(2));
    spawn_player(&mut f.h.session, host_addr(2), 1);
    f.h.session
        .api()
        .put_player_in_vehicle(PlayerId(1), VehicleId(own), 1)
        .expect("a free seat");
    f.edit_entity(EDIT_SELECT, EDIT_KIND_VEHICLE, own, 0, [0.0; 3], [0.0; 3]);
    assert!(f.log().is_empty(), "someone sits in it");

    f.h.session
        .api()
        .remove_player_from_vehicle(PlayerId(1))
        .expect("seated");
    let rc = f.free_vehicle(editor, 441, 3.0);
    f.h.session
        .api()
        .set_remote_vehicle(PlayerId(1), VehicleId(rc))
        .expect("in reach");
    f.edit_entity(EDIT_SELECT, EDIT_KIND_VEHICLE, rc, 0, [0.0; 3], [0.0; 3]);
    assert!(f.log().is_empty(), "someone drives it from outside");

    let (tractor, trailer) = (f.free_vehicle(editor, 403, 14.0), f.free_vehicle(editor, 435, 22.0));
    f.h.session
        .api()
        .attach_trailer(VehicleId(trailer), VehicleId(tractor))
        .expect("a pair the game hitches");
    f.edit_entity(EDIT_SELECT, EDIT_KIND_VEHICLE, trailer, 0, [0.0; 3], [0.0; 3]);
    assert!(f.log().is_empty(), "it is towed");
    f.h.session.api().detach_trailer(VehicleId(trailer)).expect("towed");
    f.edit_entity(EDIT_SELECT, EDIT_KIND_VEHICLE, trailer, 0, [0.0; 3], [0.0; 3]);
    assert_eq!(f.log().len(), 1, "a free trailer is picked");
}

#[test]
fn a_proposal_the_resource_leaves_is_taken_back() {
    let mut f = Fixture::new();
    let editor = f.editor;
    let (object, rev) = f.object(editor, 10.0);
    assert!(f.call(editor, "return begin() and no_apply()"));
    f.pick(object);
    f.log();
    let to = f.spawn_at(20.0);
    f.edit(EDIT_COMMIT, object, rev, to, [0.0; 3]);
    assert_eq!(f.log().len(), 1);
    assert_eq!(f.shown(), Some((object, rev)), "the same state again");
}

#[test]
fn only_the_resources_own_shown_objects_can_be_picked() {
    let mut f = Fixture::new();
    let (editor, other) = (f.editor, f.other);
    let (foreign, rev) = f.object(other, 10.0);
    assert!(f.call(editor, "return begin()"));

    f.pick(foreign);
    assert!(f.log().is_empty(), "another resource's object");
    assert!(
        f.sends
            .iter()
            .any(|send| matches!(send.packet, Outbound::EditState { selected: 0, .. })),
        "the client drops its selection"
    );
    let to = f.spawn_at(20.0);
    f.edit(EDIT_COMMIT, foreign, rev, to, [0.0; 3]);
    assert!(f.log().is_empty());

    f.pick(999_999);
    assert!(f.log().is_empty(), "no such object");

    let (own, own_rev) = f.object(editor, 12.0);
    f.h.session.api().set_virtual_world(PlayerId(0), 7).expect("known");
    f.pick(own);
    assert!(f.log().is_empty(), "another world");
    let to = f.spawn_at(20.0);
    f.edit(EDIT_COMMIT, own, own_rev, to, [0.0; 3]);
    assert!(f.log().is_empty());
}

#[test]
fn a_pick_needs_the_resource_to_ask() {
    let mut f = Fixture::new();
    let editor = f.editor;
    let (object, _) = f.object(editor, 10.0);
    assert!(f.call(editor, "return begin()"));
    f.edit(EDIT_PICK, object, 0, [0.0; 3], [0.0; 3]);
    assert!(f.log().is_empty());
    assert!(f.call(editor, "return pick()"));
    f.edit(EDIT_PICK, object, 0, [0.0; 3], [0.0; 3]);
    assert_eq!(f.log(), ["select 3095 pick"]);
    f.edit(EDIT_PICK, object, 0, [0.0; 3], [0.0; 3]);
    assert!(f.log().is_empty(), "one pick per ask");

    // Any kind is picked: what it means is the resource's.
    let (car, _) = f.vehicle(editor, 12.0);
    assert!(f.call(editor, "return pick()"));
    // Another resource's entity is refused, and the pick and the selection stay as the resource left them.
    let (foreign, _) = f.zone(f.other, 5.0, false);
    f.edit_entity(EDIT_PICK, EDIT_KIND_GANG_ZONE, foreign, 0, [0.0; 3], [0.0; 3]);
    assert!(f.log().is_empty(), "another resource's zone");
    let states: Vec<bool> = f
        .sends
        .iter()
        .filter_map(|send| match send.packet {
            Outbound::EditState { pick, .. } => Some(pick),
            _ => None,
        })
        .collect();
    assert_eq!(states, [true], "the pick is still asked for");
    f.edit_entity(EDIT_PICK, EDIT_KIND_VEHICLE, car, 0, [0.0; 3], [0.0; 3]);
    assert_eq!(f.log().len(), 1);
}

#[test]
fn edits_are_limited_per_connection() {
    let mut f = Fixture::new();
    let editor = f.editor;
    let (object, _) = f.object(editor, 10.0);
    assert!(f.call(editor, "return begin()"));
    for _ in 0..100 {
        f.pick(object);
    }
    let accepted = f.log().len();
    assert!((1..=25).contains(&accepted), "{accepted}");
}

#[test]
fn the_camera_report_moves_the_stream_and_nothing_else() {
    let mut f = Fixture::new();
    let editor = f.editor;
    let (object, _) = f.object(editor, 10.0);
    assert!(f.call(editor, "return begin()"));
    let far = f.spawn_at(2000.0);
    let seq = std::cell::Cell::new(0u32);
    let report = |f: &mut Fixture, pos, front| {
        seq.set(seq.get() + 1);
        f.h.session.handle(
            Inbound::EditCamera {
                seq: seq.get(),
                pos,
                front,
            },
            host_addr(1),
        )
    };
    for (pos, front) in [
        ([f32::NAN, 0.0, 0.0], [1.0, 0.0, 0.0]),
        ([200_000.0, 0.0, 0.0], [1.0, 0.0, 0.0]),
        (far, [0.0, 0.0, 0.0]),
        (far, [f32::NAN, 0.0, 0.0]),
    ] {
        report(&mut f, pos, front);
        let hidden = f.h.session.tick().iter().any(
            |send| matches!(send.packet, Outbound::ObjectState { object_id, active: false, .. } if object_id == object),
        );
        assert!(!hidden, "{pos:?} {front:?}");
    }
    let body = f.h.session.api().player(PlayerId(0)).expect("known").pos;
    report(&mut f, far, [2.0, 0.0, 0.0]);
    let hidden = f.h.session.tick().iter().any(
        |send| matches!(send.packet, Outbound::ObjectState { object_id, active: false, .. } if object_id == object),
    );
    assert!(hidden, "the object is out of the camera's stream");
    assert_eq!(f.h.session.api().player(PlayerId(0)).expect("known").pos, body);
    assert_eq!(f.h.session.api().edit_camera(PlayerId(0)), Some((far, [1.0, 0.0, 0.0])));
}

#[test]
fn a_death_ends_the_session_and_tells_the_resource() {
    let mut f = Fixture::new();
    let editor = f.editor;
    assert!(f.call(editor, "return begin()"));
    let event_id = f.next_event;
    f.sends = f.h.session.handle(
        Inbound::DeathReport {
            event_id,
            weapon: 0,
            anim_group: 0,
            anim: 0,
        },
        host_addr(1),
    );
    f.sends
        .extend(crate::event_dispatch::after_packet(&mut f.h.session, &mut f.h.host));
    assert_eq!(f.log(), ["end"]);
    assert!(!f.h.session.api().has_edit_session(PlayerId(0)));
    assert_eq!(
        f.h.session.api().player(PlayerId(0)).expect("known").camera,
        CameraView::Own
    );
    assert!(
        f.sends
            .iter()
            .any(|send| matches!(send.packet, Outbound::EditState { active: false, .. }))
    );
}

#[test]
fn a_stop_ends_the_session_and_leaves_no_objects() {
    let mut f = Fixture::new();
    let editor = f.editor;
    let (object, _) = f.object(editor, 10.0);
    assert!(f.call(editor, "return begin()"));
    let (stopped, sends) = f.h.run_in_dispatch(|h| h.stop_resource(editor));
    stopped.expect("stopped");
    assert!(
        sends
            .iter()
            .any(|send| matches!(send.packet, Outbound::EditState { active: false, .. }))
    );
    assert!(!f.h.session.api().has_edit_session(PlayerId(0)));
    assert!(!f.h.session.api().object_exists(ObjectId(object)));
}

#[test]
fn a_departure_leaves_a_new_player_of_the_id_without_a_session() {
    let mut f = Fixture::new();
    let editor = f.editor;
    assert!(f.call(editor, "return begin()"));
    f.h.session.closed(host_addr(1));
    connect(&mut f.h.session, host_addr(2));
    spawn_player(&mut f.h.session, host_addr(2), 0);
    assert!(!f.h.session.api().has_edit_session(PlayerId(0)));
    let (stopped, sends) = f.h.run_in_dispatch(|h| h.stop_resource(editor));
    stopped.expect("stopped");
    assert!(
        !sends
            .iter()
            .any(|send| matches!(send.packet, Outbound::EditState { .. })),
        "the stale entry touches nobody"
    );
}

#[test]
fn a_console_line_reaches_the_one_resource_that_holds_it_until_its_stop() {
    let mut h = Harness::new();
    let (holder, log) = {
        h.run_in_dispatch(|h| {
            start_probed(
                h,
                "holder",
                r#"dlmp.add_console_command("grant", function(a, b) probe(a .. "/" .. b) end)"#,
            )
        })
        .0
    };
    let taken = {
        h.run_in_dispatch(|h| {
            let (other, _) = start_probed(h, "other", "ok, err = dlmp.add_console_command('grant', print)");
            super::super::eval_bool(h, other, "return ok == nil and err ~= nil")
        })
        .0
    };
    assert!(taken, "one resource holds a name");
    let core_refused = {
        h.run_in_dispatch(|h| {
            let (other, _) = start_probed(
                h,
                "squatter",
                "ok, err = dlmp.add_console_command('players', print)
                 ok2 = dlmp.add_console_command('password', print)",
            );
            super::super::eval_bool(h, other, "return ok == nil and err ~= nil and ok2 == nil")
        })
        .0
    };
    assert!(core_refused, "the core's words are not for resources");
    assert!(crate::event_dispatch::console_command(&mut h.session, &mut h.host, "players").is_none());
    assert!(crate::event_dispatch::console_command(&mut h.session, &mut h.host, "nobody 1").is_none());
    assert!(crate::event_dispatch::console_command(&mut h.session, &mut h.host, "grant 1 arena").is_some());
    assert_eq!(*log.borrow(), ["1/arena"]);
    h.run_in_dispatch(|h| h.stop_resource(holder)).0.expect("stopped");
    assert!(crate::event_dispatch::console_command(&mut h.session, &mut h.host, "grant 1 arena").is_none());
}

const MAP_SCRIPT: &str = r#"
        function doc()
            return {
                version = 1,
                object = {
                    { id = "child", model = 3095, pos = { 0, 0, 1 }, rot = { 0, 0, 0 }, parent = "base" },
                    { id = "base", model = 3095, pos = { 100, 100, 10 }, rot = { 0, 0, 45 }, interior = 3 },
                },
                point = {
                    { id = "s1", kind = "spawn", pos = { 1, 2, 3 }, heading = 90, attrs = { team = 1 } },
                    { id = "c1", kind = "checkpoint", pos = { 4, 5, 6 } },
                },
                vehicle = {
                    {
                        id = "car", model = 562, pos = { 110, 100, 10 }, rot = { 0, 0, 90 }, interior = 3,
                        colors = { 1, 2 }, paintjob = 1, components = { 1010 }, plate = "DLMP", locked = true,
                        health = 800, frozen = true, respawn_delay = 60, attrs = { team = 2 },
                    },
                },
                pickup = {
                    {
                        id = "hp", model = 1240, pos = { 120, 100, 10 }, interior = 3, respawn_delay = 30, scale = 2,
                        attrs = { effect = "health" },
                    },
                },
                label = { { id = "sign", pos = { 130, 100, 11 }, text = "Shop", attrs = { shop = 1 } } },
                blip = { { id = "dot", pos = { 130, 100, 10 }, icon = 5, color = 0xFF0000 } },
                marker = { { id = "goal", pos = { 140, 100, 10 }, icon = "flag", text = "Goal" } },
                gang_zone = { { id = "turf", min = { 100, 100 }, max = { 150, 120 }, alpha = 200, attrs = { team = 3 } } },
                building_removal = {
                    { id = "house", model = 17697, pos = { 2494.3, -1696.2, 17.1 }, radius = 2, attrs = { note = "arena" } },
                },
                colshape = {
                    { id = "gate", kind = "box", min = { 100, 100, 5 }, max = { 110, 104, 9 }, attrs = { opens = "door" } },
                },
                notes = { steps = { "open", "close" } },
            }
        end
        function save() return (dlmp.save_map("arena", doc())) end
        function bad_save(name, d) return (dlmp.save_map(name, d)) end
        function round_trip()
            local d = dlmp.read_map("arena")
            return d.notes.steps[2] == "close" and d.saved_at > 0 and #d.object == 2 and #dlmp.list_maps() == 1
        end
        function load()
            map, err = dlmp.load_map("arena", { virtual_world = 5 })
            return map ~= nil
        end
        function check()
            local spawns = map:points("spawn")
            local base, child = map:object("base"), map:object("child")
            local vehicles = map:vehicles()
            return #spawns == 1 and spawns[1].attrs.team == 1 and #map:points() == 2 and base ~= nil and child ~= nil
                and map:object("none") == nil and map:vehicle("car") == vehicles[1].vehicle and #vehicles == 1
                and vehicles[1].id == "car" and vehicles[1].respawn_delay == nil and vehicles[1].vehicle:respawn_delay() == 60 and vehicles[1].attrs.team == 2
                and map:vehicle("none") == nil and map:pickup("hp") == map:pickups()[1].pickup
                and map:pickups()[1].id == "hp" and map:pickups()[1].attrs.effect == "health" and map:pickup("car") == nil
                and map:label("sign") == map:labels()[1].label and map:labels()[1].attrs.shop == 1
                and map:blip("dot") == map:blips()[1].blip and map:blips()[1].id == "dot"
                and map:marker("goal") == map:markers()[1].marker and #map:markers() == 1 and map:label("dot") == nil
                and map:label("sign"):set_text("Shop!") == true and map:blip("dot"):set_color(0x00FF00) == true
                and map:marker("goal"):set_text("Goal!") == true
                and map:gang_zone("turf") == map:gang_zones()[1].gang_zone and map:gang_zones()[1].attrs.team == 3
                and map:gang_zone("goal") == nil and map:gang_zone("turf"):set_area(90, 90, 160, 130) == true
                and map:colshape("gate") == map:colshapes()[1].colshape and map:colshapes()[1].attrs.opens == "door"
                and map:colshape("turf") == nil and map:colshape("gate"):form().max_z == 9
                and map:building_removal("house") == map:building_removals()[1].building_removal
                and map:building_removals()[1].attrs.note == "arena" and map:building_removal("turf") == nil
        end
        function hp_id() return map:pickup("hp"):id() end
        function car_id() return map:vehicle("car"):id() end
        function base_id() return map:object("base"):id() end
        function child_id() return map:object("child"):id() end
        function unload()
            local sign, dot, goal, turf = map:label("sign"), map:blip("dot"), map:marker("goal"), map:gang_zone("turf")
            local gate, house = map:colshape("gate"), map:building_removal("house")
            map:unload()
            map:unload()
            return map:object("base") == nil and map:vehicle("car") == nil and map:pickup("hp") == nil
                and map:label("sign") == nil and #map:blips() == 0 and map:marker("goal") == nil
                and sign:set_text("x") == nil and dot:set_color(0) == nil and goal:set_text("x") == nil
                and #map:gang_zones() == 0 and turf:set_color(0) == nil
                and #map:colshapes() == 0 and gate:form() == nil
                and #map:building_removals() == 0 and dlmp.restore_buildings(house) == nil
        end
        function failed_reason() return err end
    "#;

#[test]
fn a_mode_hands_a_checkpoint_of_the_map_to_a_player_and_unload_takes_it() {
    let dir = map_resource(
        "laps",
        r#"
            function save()
                return (dlmp.save_map("laps", {
                    version = 1,
                    checkpoint = {
                        { id = "r1", kind = "race", pos = { 10, 20, 5 }, radius = 6, next = "r2", attrs = { lap = 1 } },
                        { id = "r2", kind = "race_finish", pos = { 30, 20, 5 }, interior = 3 },
                    },
                }))
            end
            function load()
                map = dlmp.load_map("laps", { virtual_world = 5 })
                return map ~= nil
            end
            function check()
                local list, r1 = map:checkpoints(), map:checkpoint("r1")
                return #list == 2 and r1.kind == "race" and r1.next == "r2" and r1.radius == 6 and r1.attrs.lap == 1
                    and map:checkpoint("r2").next == nil and map:checkpoint("r2").interior == 3
                    and map:checkpoint("none") == nil
            end
            function give()
                given = map:give_checkpoint("r1", dlmp.get_player(0))
                local none, err = map:give_checkpoint("none", dlmp.get_player(0))
                return given ~= nil and none == nil and err ~= nil
            end
            function unload()
                map:unload()
                return given:player() == nil
            end
        "#,
    );
    let mut h = Harness::new();
    connect(&mut h.session, host_addr(1));
    spawn_player(&mut h.session, host_addr(1), 0);
    let id = { h.run_in_dispatch(|h| h.start_resource_from_dir(&dir)).0.expect("start") };
    assert!(eval(&mut h, id, "return save()"));
    assert!(eval(&mut h, id, "return load()"));
    assert!(eval(&mut h, id, "return check()"));
    h.session.api().set_virtual_world(PlayerId(0), 5).expect("known");
    let (ok, sends) = h.run_in_dispatch(|h| {
        h.vm_of(id)
            .expect("vm")
            .load("return give()")
            .eval::<bool>()
            .expect("runs")
    });
    assert!(ok);
    let shown: Vec<_> = sends
        .iter()
        .filter_map(|send| match send.packet {
            Outbound::Checkpoint {
                active: true,
                kind,
                pos,
                next,
                radius,
                ..
            } => Some((kind, pos, next, radius)),
            _ => None,
        })
        .collect();
    assert_eq!(
        shown,
        [(
            crate::protocol::CHECKPOINT_RACE,
            [10.0, 20.0, 5.0],
            [30.0, 20.0, 5.0],
            6.0
        )],
        "in the map's world, pointing at its next"
    );
    let given = h
        .host
        .registries
        .borrow()
        .owned
        .ids_of::<crate::sdk::CheckpointId>(id)
        .first()
        .copied()
        .expect("owned by the resource");
    assert_eq!(h.session.api().checkpoint_player(given), Some(PlayerId(0)));
    assert!(eval(&mut h, id, "return unload()"));
    assert!(
        h.host
            .registries
            .borrow()
            .owned
            .every::<crate::sdk::CheckpointId>()
            .is_empty()
    );
}

#[test]
fn a_map_saves_reads_loads_and_unloads_with_its_extra_sections() {
    let dir = map_resource("arena_ok", MAP_SCRIPT);
    let mut h = Harness::new();
    let id = { h.run_in_dispatch(|h| h.start_resource_from_dir(&dir)).0.expect("start") };
    assert!(eval(&mut h, id, "return save()"));
    assert!(eval(&mut h, id, "return round_trip()"));
    assert!(eval(&mut h, id, "return load()"));
    assert!(eval(&mut h, id, "return check()"));
    let object_of = |h: &mut Harness, code: &str| {
        ObjectId(
            h.run_in_dispatch(|h| h.vm_of(id).expect("vm").load(code).eval::<u32>().expect("id"))
                .0,
        )
    };
    let base = object_of(&mut h, "return base_id()");
    let child = object_of(&mut h, "return child_id()");
    let scope = h.session.api().object_scope(base).expect("there");
    assert_eq!((scope.virtual_world, scope.interior), (5, 3));
    assert_eq!(h.session.api().object_pose(child).expect("there").0, [0.0, 0.0, 1.0]);
    let car = {
        VehicleId(
            h.run_in_dispatch(|h| {
                h.vm_of(id)
                    .expect("vm")
                    .load("return car_id()")
                    .eval::<u32>()
                    .expect("id")
            })
            .0,
        )
    };
    let view = h.session.api().vehicle(car).expect("loaded");
    assert_eq!((view.model, view.pos, view.colors), (562, [110.0, 100.0, 10.0], [1, 2]));
    assert!((view.heading - 90.0).abs() < 0.01);
    assert!(view.frozen && view.locked);
    assert_eq!(view.health, 800.0);
    assert_eq!(h.host.owned_vehicle_count(id), 1);
    let hp = {
        PickupId(
            h.run_in_dispatch(|h| {
                h.vm_of(id)
                    .expect("vm")
                    .load("return hp_id()")
                    .eval::<u32>()
                    .expect("id")
            })
            .0,
        )
    };
    assert_eq!(h.session.api().pickup_pose_rev(hp), Some(0), "loaded");
    assert!(eval(&mut h, id, "return unload()"));
    assert_eq!(
        h.session.api().pickup_pose_rev(hp),
        None,
        "the unload takes its pickups"
    );
    assert_eq!(h.host.owned_vehicle_count(id), 0, "the unload takes its vehicles");
    assert!(h.session.api().vehicle(car).is_none());
    assert!(eval(&mut h, id, "return load()"), "again after an unload");
    h.run_in_dispatch(|h| h.stop_resource(id)).0.expect("stopped");
    assert_eq!(h.session.api().object_room(), crate::objects::MAX_OBJECTS);
}

#[test]
fn a_maps_effects_stop_with_the_resource_that_loaded_it() {
    let dir = map_resource(
        "fx_map",
        r#"
        function load()
            assert(dlmp.save_map("fx", { version = 1, effect = { { id = "jet", preset = "fountain", pos = { 1, 2, 3 } } } }))
            map = assert(dlmp.load_map("fx"))
            return map:effect("jet"):id()
        end
    "#,
    );
    let mut h = Harness::new();
    let id = { h.run_in_dispatch(|h| h.start_resource_from_dir(&dir)).0.expect("start") };
    let effect = crate::sdk::EffectId(
        h.run_in_dispatch(|h| {
            h.vm_of(id)
                .expect("vm")
                .load("return load()")
                .eval::<u32>()
                .expect("id")
        })
        .0,
    );
    assert!(h.session.api().effect(effect).is_some(), "the map plays it");
    h.run_in_dispatch(|h| h.stop_resource(id)).0.expect("stopped");
    assert!(h.session.api().effect(effect).is_none(), "the stop takes it");
}

#[test]
fn a_bad_save_or_load_refuses_and_keeps_what_there_is() {
    let dir = map_resource("arena_bad", MAP_SCRIPT);
    let mut h = Harness::new();
    let id = { h.run_in_dispatch(|h| h.start_resource_from_dir(&dir)).0.expect("start") };
    assert!(eval(&mut h, id, "return save()"));
    for code in [
        "return bad_save('arena', { version = 1, object = { { id = 'a', model = 400, pos = { 0, 0, 0 }, rot = { 0, 0, 0 } } } })",
        "return bad_save('arena', { version = 1, scenario = { rule = { { id = 'r' } } } })",
        "return bad_save('arena', { version = 1, extra = print })",
        "return bad_save('arena', { version = 1, extra = 0 / 0 })",
        "return bad_save('../arena', { version = 1 })",
    ] {
        assert!(!eval(&mut h, id, &format!("{code} == true or false")), "{code}");
    }
    assert!(eval(&mut h, id, "return round_trip()"), "the map stands");

    // A hand-edited file cannot get past what `create_object` checks, and creates nothing.
    let path = dir.join("maps").join("arena.toml");
    let good = std::fs::read_to_string(&path).expect("written");

    // An empty list and an empty table of a section the editor does not know stay what they are.
    std::fs::write(&path, format!("steps = []\n{good}\n[meta]\n")).expect("fixture");
    assert!(eval(
        &mut h,
        id,
        r#"return dlmp.save_map("arena", dlmp.read_map("arena"))"#
    ));
    let saved: toml::Table = std::fs::read_to_string(&path).expect("saved").parse().expect("toml");
    assert_eq!(saved.get("steps"), Some(&toml::Value::Array(Vec::new())));
    assert_eq!(saved.get("meta"), Some(&toml::Value::Table(toml::Table::new())));

    std::fs::write(&path, good.replace("3095", "400")).expect("fixture");
    let room = h.session.api().object_room();
    assert!(!eval(&mut h, id, "return load()"));
    assert_eq!(h.session.api().object_room(), room);
    std::fs::write(&path, "version = ").expect("fixture");
    assert!(!eval(&mut h, id, "return load()"));
    std::fs::write(&path, &good).expect("fixture");

    // No room for the whole map: nothing of it. One streaming pass for the lot, as a resource dispatch runs.
    h.session.api().begin_stream_batch();
    for i in 0..room - 1 {
        h.session
            .api()
            .add_object(crate::sdk::ObjectParams {
                model: 3095,
                pos: [i as f32 * 0.001, 0.0, 0.0],
                rot: [0.0; 3],
                stream_distance: 100.0,
                parent: None,
                viewer: None,
                scope: crate::sdk::WorldScope::default(),
                scale: 1.0,
                collision: true,
            })
            .expect("room");
    }
    h.session.api().end_stream_batch();
    assert!(!eval(&mut h, id, "return load()"));
    assert_eq!(h.session.api().object_room(), 1);
}

#[test]
fn a_resource_from_memory_has_no_maps() {
    let mut h = Harness::new();
    let id = h.run_in_dispatch(|h| start_probed(h, "mem", MAP_SCRIPT)).0.0;
    assert!(!eval(&mut h, id, "return save() == true"));
    assert!(eval(&mut h, id, "return #dlmp.list_maps() == 0"));
}

const SPAWN_SCRIPT: &str = r#"
        function save()
            return (dlmp.save_map("yard", {
                version = 1,
                object = {
                    { id = "bag", model = 1550, pos = { 10, 0, 5 }, rot = { 0, 0, 0 }, spawn = false },
                    { id = "base", model = 3095, pos = { 20, 0, 5 }, rot = { 0, 0, 0 } },
                    { id = "child", model = 3095, pos = { 0, 0, 1 }, rot = { 0, 0, 0 }, parent = "base" },
                },
                vehicle = { { id = "car", model = 562, pos = { 30, 0, 5 }, rot = { 0, 0, 90 }, spawn = false, attrs = { lap = 1 } } },
                pickup = { { id = "hp", model = 1240, pos = { 40, 0, 5 } } },
            }))
        end
        function load()
            map = assert(dlmp.load_map("yard", { virtual_world = 7 }))
            return map:object("bag") == nil and map:vehicle("car") == nil and #map:vehicles() == 0
                and map:object("base") ~= nil and map:pickup("hp") ~= nil
        end
        function spawn(id)
            local e, err = map:spawn(id)
            return e and e:id() or err
        end
        function refused(id)
            local e, err = map:spawn(id)
            local ok, err2 = map:despawn(id)
            return e == nil and type(err) == "string" and ok == nil and type(err2) == "string"
        end
        function despawn(id) return map:despawn(id) == true end
        function refused_carrying(id)
            local e, err = map:spawn(id)
            local ok, err2 = map:despawn(id)
            return e == nil and err:find("hang on") ~= nil and ok == nil and err2:find("hang on") ~= nil
        end
        function car_listed() return #map:vehicles() == 1 and map:vehicles()[1].attrs.lap == 1 end
        function unload() map:unload() return true end
    "#;

fn number(h: &mut Harness, id: ResourceId, code: &str) -> u32 {
    h.run_in_dispatch(|h| h.vm_of(id).expect("vm").load(code).eval::<u32>().expect("an id"))
        .0
}

#[test]
fn a_waiting_entity_comes_with_map_spawn_and_goes_with_despawn() {
    let dir = map_resource("yard", SPAWN_SCRIPT);
    let mut h = Harness::new();
    let id = { h.run_in_dispatch(|h| h.start_resource_from_dir(&dir)).0.expect("start") };
    assert!(eval(&mut h, id, "return save()"));
    let file: toml::Table = std::fs::read_to_string(dir.join("maps").join("yard.toml"))
        .expect("saved")
        .parse()
        .expect("toml");
    assert_eq!(
        file.get("version"),
        Some(&toml::Value::Integer(2)),
        "save_map writes the version it needs"
    );
    let objects = h.session.api().object_room();
    assert!(eval(&mut h, id, "return load()"));
    assert_eq!(h.session.api().object_room(), objects - 2, "the bag waits");
    assert_eq!(h.host.owned_vehicle_count(id), 0);

    let car = VehicleId(number(&mut h, id, "return spawn('car')"));
    let view = h.session.api().vehicle(car).expect("spawned");
    assert_eq!(view.pos, [30.0, 0.0, 5.0]);
    assert!((view.heading - 90.0).abs() < 0.01);
    assert_eq!(h.host.owned_vehicle_count(id), 1);
    assert!(eval(&mut h, id, "return car_listed()"));
    let again = VehicleId(number(&mut h, id, "return spawn('car')"));
    assert_ne!(again, car, "a second spawn makes it anew");
    assert!(h.session.api().vehicle(car).is_none(), "and takes the live one");
    assert_eq!(h.host.owned_vehicle_count(id), 1);
    assert!(eval(
        &mut h,
        id,
        "return despawn('car') and despawn('car') and map:vehicle('car') == nil"
    ));
    assert!(h.session.api().vehicle(again).is_none());
    assert_eq!(h.host.owned_vehicle_count(id), 0);

    let bag = ObjectId(number(&mut h, id, "return spawn('bag')"));
    let scope = h.session.api().object_scope(bag).expect("spawned");
    assert_eq!(scope.virtual_world, 7, "in the map's world");
    assert_eq!(h.session.api().object_pose(bag).expect("there").0, [10.0, 0.0, 5.0]);
    let hp = PickupId(number(&mut h, id, "return map:pickup('hp'):id()"));
    let fresh = PickupId(number(&mut h, id, "return spawn('hp')"));
    assert_ne!(fresh, hp, "a placed entity starts over too");
    assert_eq!(h.session.api().pickup_pose_rev(hp), None);
    assert_eq!(h.host.owned_pickup_count(id), 1);

    for name in ["child", "base", "none"] {
        assert!(eval(&mut h, id, &format!("return refused('{name}')")), "{name}");
    }
    assert!(eval(&mut h, id, "return unload()"));
    assert!(
        h.session.api().object_scope(bag).is_none(),
        "the unload takes what was spawned"
    );
    assert_eq!(h.host.owned_pickup_count(id), 0);
    assert_eq!(h.session.api().object_room(), objects);
}

#[test]
fn a_map_object_that_carries_what_the_mode_attached_is_not_spawned_over_it() {
    let dir = map_resource("yard_hold", SPAWN_SCRIPT);
    let mut h = Harness::new();
    let id = { h.run_in_dispatch(|h| h.start_resource_from_dir(&dir)).0.expect("start") };
    assert!(eval(&mut h, id, "return save() and load()"));
    assert!(eval(
        &mut h,
        id,
        "lamp = dlmp.create_object({ model = 1238, x = 0, y = 0, z = 0 })
         bag = map:spawn('bag')
         return lamp:attach(bag, 0, 0, 1) == true"
    ));
    let lamp = ObjectId(number(&mut h, id, "return lamp:id()"));
    assert!(eval(&mut h, id, "return refused_carrying('bag')"));
    assert!(h.session.api().object_pose(lamp).is_some(), "the attached object stays");
    assert!(eval(&mut h, id, "return lamp:detach() == true and despawn('bag')"));
    assert!(h.session.api().object_pose(lamp).is_some());
}

#[test]
fn a_scenario_goes_through_read_map_and_save_map_and_the_version_follows_it() {
    let dir = map_resource(
        "heist_lua",
        r#"
        function save()
            return (dlmp.save_map("heist", {
                version = 1,
                scenario = {
                    var = { { name = "open", type = "flag" } },
                    rule = {
                        { id = "r1", when = { event = "join" }, ["do"] = { { action = "set_var", var = "open", value = true } } },
                    },
                },
            }))
        end
        function resave_without_rules()
            local d = dlmp.read_map("heist")
            local same = d.scenario.rule[1]["do"][1].value == true
            table.remove(d.scenario.rule, 1)
            return same and dlmp.save_map("heist", d) == true
        end
        function drop_scenario()
            local d = dlmp.read_map("heist")
            d.scenario = nil
            return dlmp.save_map("heist", d) == true
        end
    "#,
    );
    let mut h = Harness::new();
    let id = { h.run_in_dispatch(|h| h.start_resource_from_dir(&dir)).0.expect("start") };
    let saved = |dir: &std::path::Path| -> toml::Table {
        std::fs::read_to_string(dir.join("maps").join("heist.toml"))
            .expect("saved")
            .parse()
            .expect("toml")
    };
    assert!(eval(&mut h, id, "return save()"));
    assert_eq!(saved(&dir).get("version"), Some(&toml::Value::Integer(2)));
    assert!(
        eval(&mut h, id, "return resave_without_rules()"),
        "an emptied list saves"
    );
    let doc = crate::maps::parse_document(&saved(&dir)).expect("valid");
    let scenario = doc.scenario.expect("kept");
    assert!(scenario.rules.is_empty());
    assert_eq!(scenario.vars.len(), 1);
    assert!(eval(&mut h, id, "return drop_scenario()"));
    assert_eq!(
        saved(&dir).get("version"),
        Some(&toml::Value::Integer(1)),
        "back to the lowest version"
    );
}

#[test]
fn load_map_reads_the_draft_only_when_asked() {
    let dir = map_resource(
        "drafts",
        r#"
        function save() return (dlmp.save_map("lab", { version = 1, point = { { id = "p", kind = "spawn", pos = { 1, 2, 3 } } } }, { autosave = true })) end
        function load(opts) return dlmp.load_map("lab", opts) ~= nil end
    "#,
    );
    let mut h = Harness::new();
    let id = { h.run_in_dispatch(|h| h.start_resource_from_dir(&dir)).0.expect("start") };
    assert!(eval(&mut h, id, "return save()"));
    assert!(!eval(&mut h, id, "return load()"), "the map itself was never saved");
    assert!(eval(&mut h, id, "return load({ autosave = true })"));
}

#[test]
fn an_imported_map_takes_an_edit_and_loads_with_it() {
    let dir = map_resource(
        "imported",
        r#"
        function edit()
            local doc = assert(dlmp.read_map("yard"))
            doc.object[1].pos = { 110, 120, 15 }
            return (dlmp.save_map("yard", doc))
        end
        function load()
            map = assert(dlmp.load_map("yard", { virtual_world = 4 }))
            local x, y, z = map:object("o1"):position()
            return x == 110 and y == 120 and z == 15 and map:object("o2") ~= nil and #map:building_removals() == 1
        end
    "#,
    );
    let source = "CreateObject(1337, 100.0, 100.0, 10.0, 0.0, 0.0, 90.0);\n\
                  CreateObject(1225, 105.0, 100.0, 10.0, 0.0, 0.0, 0.0);\n\
                  RemoveBuildingForPlayer(playerid, 17697, 2494.3, -1696.2, 17.1, 0.25);\n";
    crate::map_import::import(&dir, "yard", source, None).expect("import");
    let mut h = Harness::new();
    let id = { h.run_in_dispatch(|h| h.start_resource_from_dir(&dir)).0.expect("start") };
    assert!(eval(&mut h, id, "return edit()"));
    assert!(eval(&mut h, id, "return load()"));
}
