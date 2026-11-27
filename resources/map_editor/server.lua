-- The map editor: builds map documents in-game with the public SDK. Not started by default: `resource start map_editor`,
-- then on the server console `editor <player id> <map name>` hands one player a session. `editor_end <player id>` takes it back.
-- The session's panels, the Studio, are this resource's page in `ui/`: the player needs a client build with the browser.
-- A mode loads what it makes with `dlmp.load_map` after the file is copied to its own `maps/` folder.

local catalog = require("catalog")
local vehicle_catalog = require("vehicles")
local pickup_catalog = require("pickups")

local MAX_UNDO = 256
local AUTOSAVE_MS = 60000
local FIRST_WORLD = 1000000 -- out of the way of any mode's worlds: a session's drafts are seen by nobody
local DEFAULT_GRID = 1.0
local GRID_STEPS = { 1.0, 0.1, 0.01 } -- the grid key goes down this list and wraps; the Snap form sets any other step
local DEFAULT_ANGLE = 15.0
local PREVIEW_MIN = 3.0
local PREVIEW_RADII = 1.3 -- just outside the model
local PREVIEW_MAX = 40.0 -- a big model further than this may be past its own draw distance: better inside it than none
local PREVIEW_TURN_MS = 7000
local PREVIEW_ASIDE = 0.15 -- of its distance, to the right: the menu takes the screen's left
local POINT_MODEL = 1318 -- a floating arrow: a point, a label, a blip and a marker have no model of their own
local POINT_VEHICLE = 560 -- what stands on every vehicle spawn point: the map keeps no model for one
local POINT_VEHICLE_COLOR = 1
local FACING_AHEAD = 0.6 -- meters from a spawn point to the arrow that lies along its heading
local TAG_DISTANCE = 100.0
local POINT_KINDS = { "spawn", "vehicle_spawn", "checkpoint", "zone" }
local KNOWN_SECTIONS = {
    version = true,
    saved_at = true,
    object = true,
    point = true,
    vehicle = true,
    pickup = true,
    label = true,
    blip = true,
    marker = true,
    gang_zone = true,
    colshape = true,
    checkpoint = true,
}
local LIMITS = {
    object = 2000,
    point = 512,
    vehicle = 256,
    pickup = 256,
    label = 256,
    blip = 256,
    marker = 256,
    gang_zone = 256,
    colshape = 256,
    checkpoint = 512,
}
-- A label, a blip and a marker: the arrow is the handle, and the copy of what the map shows moves with it.
local MARKS = { "label", "blip", "marker" }
local WHITE = 0xFFFFFF
local DEFAULT_LABEL_DISTANCE = 20
local MAX_LABEL_DISTANCE = 300
local MAX_LABEL_TEXT = 255
local MAX_MARKER_TEXT = 63
local MAX_BLIP_ICON = 63
local MIN_BLIP_SIZE = 0.25
local MAX_BLIP_SIZE = 4
local MAX_BLIP_DISTANCE = 20000
local MARKER_ICONS = {
    "pin",
    "target",
    "flag",
    "star",
    "skull",
    "person",
    "car",
    "house",
    "money",
    "heart",
    "shield",
    "food",
    "water",
    "energy",
    "fuel",
    "warning",
    "lock",
    "unlock",
}
local ZONE_SIZE = 100 -- meters, a new zone's side
local DEFAULT_ZONE_ALPHA = 128
local MAX_ZONE_ALPHA = 255
local SHAPE_KINDS = { "box", "sphere", "cylinder" }
-- A form as create_colshape takes it, by kind.
local SHAPE_KEYS = {
    sphere = { "x", "y", "z", "radius" },
    cylinder = { "x", "y", "z", "radius", "height" },
    box = { "min_x", "min_y", "min_z", "max_x", "max_y", "max_z" },
}
local SHAPE_SIZE = 4 -- meters across a new colshape
local MAX_SHAPE_SIZE = 12000
local CHECKPOINT_KINDS = { "normal", "race", "race_finish", "air", "air_finish" }
local DEFAULT_CHECKPOINT_RADIUS = 3
local MIN_CHECKPOINT_RADIUS = 0.1
local MAX_CHECKPOINT_RADIUS = 100
local DEFAULT_CHECKPOINT_COLOR = 0xFF0000
local SHOWN_CHECKPOINTS = 16 -- what a player can be given at once
local CHECKPOINT_REFRESH_MS = 1000
local MARK_DEFAULTS = {
    label = { text = "Label", color = WHITE, draw_distance = DEFAULT_LABEL_DISTANCE },
    blip = { icon = 0, color = WHITE, size = 1, pulse = false, short_range = false }, -- no draw_distance: any distance
    marker = { icon = "pin", text = "" }, -- no color: the theme's
}
local VEHICLE_REACH = 8.0 -- a model's size is unknown until it loads: most fit at this distance
local MAX_VEHICLE_COLOR = 127
local MAX_VEHICLE_HEALTH = 100000
local FULL_VEHICLE_HEALTH = 1000
local MAX_RESPAWN_DELAY = 86400
local PAINTJOBS = { "none", "1", "2", "3" }
local BEHAVIORS = { "collectible", "static" }
local MIN_PICKUP_SCALE = 0.1
local MAX_PICKUP_SCALE = 10
local PICKUP_EXTENT = 4095 -- the client holds a pickup's place in an int16 of 1/8 m
local PICKUP_RADIUS = 0.5
local SIRENS = { "the model's own", "yes", "no" }
local MAX_MAP_NAME = 64
local WORLD_EXTENT = 6000
local WORLD_MIN_Z = -200
local WORLD_MAX_Z = 4000
local MAX_ATTACH_OFFSET = 1000

-- Sessions by player id; locks[map name] = the player's name.
local sessions = {}
local locks = {}

-- The Studio view: a page of this resource's client files beside the native tool. See push_studio.
local push_studio

local function round(v)
    return math.floor(v * 10000 + 0.5) / 10000
end

local function say(player, text)
    player:send_message("[editor] " .. text)
end

-- A dialog outlives its session: the player can answer one after death or after the map went to someone else. Hiding
-- closes whatever the player has open, so the end of a session hides only the one it left standing.
local function show_dialog(session, spec, callback)
    local ok, err = dlmp.show_dialog(session.player, spec, function(...)
        session.dialog_shown = false
        if sessions[session.id] == session then
            callback(...)
            push_studio(session)
        end
    end)
    session.dialog_shown = ok == true
    return ok, err
end

-- Fits a text in `max` bytes, whole characters only.
local function fit(text, max)
    if #text <= max then
        return text
    end
    local keep = max - 3
    while keep > 0 and (text:byte(keep + 1) & 0xC0) == 0x80 do
        keep = keep - 1
    end
    return text:sub(1, keep) .. "..."
end

-- A form's text field is one line: no control characters (C0, DEL and C1).
local function strip_controls(text)
    return (text:gsub("%c", ""):gsub("\xC2[\x80-\x9F]", ""))
end

local function kind_of(record)
    return record.gang_zone and "gang_zone"
        or record.colshape and "colshape"
        or record.checkpoint and "checkpoint"
        or record.mark
        or record.point and "point"
        or record.vehicle and "vehicle"
        or record.pickup and "pickup"
        or "object"
end

-- A vehicle spawn point is shown as a vehicle: its handle is one.
local function has_vehicle(record)
    return record.vehicle or record.point and record.kind == "vehicle_spawn"
end

local ID_PREFIX = {
    object = "o",
    point = "p",
    vehicle = "v",
    pickup = "k",
    label = "l",
    blip = "b",
    marker = "m",
    gang_zone = "z",
    colshape = "c",
    checkpoint = "r",
}

local function has_room(session, kind)
    local count = 0
    for _, record in pairs(session.records) do
        if kind_of(record) == kind then
            count = count + 1
        end
    end
    if count >= LIMITS[kind] then
        say(session.player, "the map is at its limit of " .. LIMITS[kind] .. " " .. kind .. "s")
        return false
    end
    return true
end

local function next_id(session, prefix)
    session.next_number = session.next_number + 1
    return prefix .. session.next_number
end

-- Entities ---------------------------------------------------------------------------------------------------------

-- The copy is frozen: the pose the player sees is the one the map keeps. Its health stays full, or it would burn out in
-- the editor; the map's value goes to the file.
local function place_vehicle(session, record)
    local handle, err = dlmp.create_vehicle({
        model = record.model,
        x = record.pos[1],
        y = record.pos[2],
        z = record.pos[3],
        heading = record.rot[3],
        color1 = record.colors[1],
        color2 = record.colors[2],
        virtual_world = session.world,
        interior = record.interior,
    })
    if not handle then
        return nil, err
    end
    local function check(ok, why)
        if not ok then
            error(tostring(why), 0)
        end
    end
    local placed, why = pcall(function()
        check(dlmp.set_vehicle_frozen(handle, true))
        check(dlmp.set_vehicle_rotation(handle, record.rot[1], record.rot[2], record.rot[3]))
        if record.paintjob then
            check(dlmp.set_vehicle_paintjob(handle, record.paintjob))
        end
        for _, component in ipairs(record.components) do
            check(dlmp.add_vehicle_component(handle, component))
        end
        if record.plate then
            check(dlmp.set_vehicle_plate(handle, record.plate))
        end
        check(dlmp.set_vehicle_locked(handle, record.locked))
        if record.siren ~= nil then
            check(dlmp.set_vehicle_has_siren(handle, record.siren))
        end
    end)
    if not placed then
        dlmp.destroy_vehicle(handle)
        return nil, why
    end
    record.handle = handle
    session.by_handle[tostring(handle)] = record
    return true
end

-- The copy never respawns: the editor collects nothing. The map's touch policy and delay go to the file.
local function place_pickup(session, record)
    local handle, err = dlmp.create_pickup({
        model = record.model,
        x = record.pos[1],
        y = record.pos[2],
        z = record.pos[3],
        scale = record.scale,
        highlight = record.highlight,
        behavior = "static",
        virtual_world = session.world,
        interior = record.interior,
    })
    if not handle then
        return nil, err
    end
    record.handle = handle
    session.by_handle[tostring(handle)] = record
    return true
end

-- The copy is shown to the player alone, in the session's world.
local function show_mark(session, record)
    local spec = {
        x = record.pos[1],
        y = record.pos[2],
        z = record.pos[3],
        color = record.color,
        player = session.player,
        virtual_world = session.world,
        interior = record.interior,
    }
    if record.mark == "label" then
        spec.text = record.text
        spec.draw_distance = record.draw_distance
        return dlmp.create_label(spec)
    end
    spec.icon = record.icon
    if record.mark == "blip" then
        spec.size = record.size
        spec.pulse = record.pulse
        spec.short_range = record.short_range
        spec.draw_distance = record.draw_distance
        return dlmp.create_blip(spec)
    end
    spec.text = record.text
    return dlmp.create_marker(spec)
end

local DESTROY_MARK = { label = dlmp.destroy_label, blip = dlmp.destroy_blip, marker = dlmp.destroy_marker }

-- A zone has nothing in the world: the player sees it on the radar and edits it on the map. Its copy is shown to the
-- player alone.
local function place_zone(session, record)
    local zone, err = dlmp.create_gang_zone({
        min_x = record.min[1],
        min_y = record.min[2],
        max_x = record.max[1],
        max_y = record.max[2],
        color = record.color,
        alpha = record.alpha,
        visible = false,
        virtual_world = session.world,
        interior = record.interior,
    })
    if not zone then
        return nil, err
    end
    local shown, why = zone:show(session.player)
    if not shown then
        dlmp.destroy_gang_zone(zone)
        return nil, why
    end
    record.handle = zone
    session.by_handle[tostring(zone)] = record
    return true
end

local function copy_form(form)
    local out = { kind = form.kind }
    for _, key in ipairs(SHAPE_KEYS[form.kind]) do
        out[key] = form[key]
    end
    return out
end

-- A colshape has nothing in the world either: the client draws its outline to the player alone, who edits it there.
local function place_shape(session, record)
    local spec = copy_form(record.form)
    spec.virtual_world = session.world
    spec.interior = record.interior
    local shape, err = dlmp.create_colshape(spec)
    if not shape then
        return nil, err
    end
    local shown, why = shape:show(session.player)
    if not shown then
        dlmp.destroy_colshape(shape)
        return nil, why
    end
    record.handle = shape
    session.by_handle[tostring(shape)] = record
    return true
end

local function checkpoint_tag(record)
    return "checkpoint " .. record.id .. (record.next and (" -> " .. record.next) or "")
end

-- A checkpoint is one player's: the map keeps a template. Its handle in the editor is a sphere of its radius, outlined to
-- the player alone; the real one is shown by `refresh_checkpoints`.
local function place_checkpoint(session, record)
    local shape, err = dlmp.create_colshape({
        kind = "sphere",
        x = record.pos[1],
        y = record.pos[2],
        z = record.pos[3],
        radius = record.radius,
        virtual_world = session.world,
        interior = record.interior,
    })
    if not shape then
        return nil, err
    end
    local shown, why = shape:show(session.player)
    if not shown then
        dlmp.destroy_colshape(shape)
        return nil, why
    end
    record.handle = shape
    session.by_handle[tostring(shape)] = record
    record.label = dlmp.create_label({
        text = checkpoint_tag(record),
        x = record.pos[1],
        y = record.pos[2],
        z = record.pos[3] + 1.0,
        draw_distance = TAG_DISTANCE,
        player = session.player,
        virtual_world = session.world,
        interior = record.interior,
    })
    return true
end

local function drop_native(record)
    if record.native then
        dlmp.destroy_checkpoint(record.native)
        record.native = nil
    end
end

-- The real checkpoints the player sees: the selected one and the nearest to the camera, SHOWN_CHECKPOINTS in all. `all`
-- makes them again, as after an edit: a race checkpoint points at its next one.
local function refresh_checkpoints(session, all)
    local x, y, z = session.player:edit_camera()
    local list = {}
    for _, record in pairs(session.records) do
        if record.checkpoint then
            local d = x and (record.pos[1] - x) ^ 2 + (record.pos[2] - y) ^ 2 + (record.pos[3] - z) ^ 2 or 0
            list[#list + 1] = { record = record, d = record == session.selected and -1 or d }
        end
    end
    table.sort(list, function(a, b)
        return a.d < b.d
    end)
    -- The ones that leave go first: their room is what the new ones take.
    for i, entry in ipairs(list) do
        if i > SHOWN_CHECKPOINTS or all then
            drop_native(entry.record)
        end
    end
    for i, entry in ipairs(list) do
        local record = entry.record
        if i <= SHOWN_CHECKPOINTS and not record.native then
            local next = record.next and session.records[record.next]
            local to = next and next.checkpoint and next.pos or record.pos
            -- Another resource may hold the player's room: then this one is not shown, and the handle still is.
            record.native = dlmp.create_checkpoint({
                player = session.player,
                kind = record.kind,
                x = record.pos[1],
                y = record.pos[2],
                z = record.pos[3],
                next_x = to[1],
                next_y = to[2],
                next_z = to[3],
                radius = record.radius,
                color = record.color,
                virtual_world = session.world,
                interior = record.interior,
            })
        end
    end
end

-- Frozen, as a map's vehicle is: the pose the player sees is the one the map keeps.
local function place_point_vehicle(session, record)
    local handle, err = dlmp.create_vehicle({
        model = POINT_VEHICLE,
        x = record.pos[1],
        y = record.pos[2],
        z = record.pos[3],
        heading = record.rot[3],
        color1 = POINT_VEHICLE_COLOR,
        color2 = POINT_VEHICLE_COLOR,
        virtual_world = session.world,
        interior = record.interior,
    })
    if not handle then
        return nil, err
    end
    local frozen, why = dlmp.set_vehicle_frozen(handle, true)
    if not frozen then
        dlmp.destroy_vehicle(handle)
        return nil, why
    end
    return handle
end

-- The record takes its handle, and a name where the handle alone does not tell what it is.
---@param handle Object|Vehicle
local function hold_handle(session, record, handle)
    record.handle = handle
    session.by_handle[tostring(handle)] = record
    -- A blip is seen on the radar only: in the world its arrow needs a name.
    local tag = record.point and record.kind or record.mark == "blip" and "blip"
    if tag then
        record.label = dlmp.create_label({
            text = tag .. "\n" .. record.id,
            x = record.pos[1],
            y = record.pos[2],
            z = record.pos[3] + 1.0,
            draw_distance = TAG_DISTANCE,
            player = session.player,
            virtual_world = session.world,
            interior = record.interior,
        })
    end
    return true
end

local function place_record(session, record)
    if record.gang_zone then
        return place_zone(session, record)
    end
    if record.colshape then
        return place_shape(session, record)
    end
    if record.checkpoint then
        return place_checkpoint(session, record)
    end
    if record.vehicle then
        return place_vehicle(session, record)
    end
    if record.pickup then
        return place_pickup(session, record)
    end
    if has_vehicle(record) then
        local vehicle, err = place_point_vehicle(session, record)
        if not vehicle then
            return nil, err
        end
        return hold_handle(session, record, vehicle)
    end
    local parent = record.parent and session.records[record.parent]
    local spec = {
        model = (record.point or record.mark) and POINT_MODEL or record.model,
        x = record.pos[1],
        y = record.pos[2],
        z = record.pos[3],
        rx = record.rot[1],
        ry = record.rot[2],
        rz = record.rot[3],
        stream_distance = record.stream_distance,
    }
    if parent then
        spec.attach_to = parent.handle
    else
        spec.virtual_world = session.world
        spec.interior = record.interior
    end
    local handle, err = dlmp.create_object(spec)
    if not handle then
        return nil, err
    end
    -- A spawn point's second arrow lies flat and points where the player will look. It turns with the handle.
    if record.point and record.kind == "spawn" then
        local facing, why = dlmp.create_object({ model = POINT_MODEL, attach_to = handle, y = FACING_AHEAD, rx = 90 })
        if not facing then
            dlmp.destroy_object(handle)
            return nil, why
        end
        record.facing = facing
        session.by_handle[tostring(facing)] = record
    end
    if record.mark then
        local shown, why = show_mark(session, record)
        if not shown then
            dlmp.destroy_object(handle)
            return nil, why
        end
        record.shown = shown
    end
    return hold_handle(session, record, handle)
end

local function unplace_record(session, record)
    if record.facing then
        session.by_handle[tostring(record.facing)] = nil
        dlmp.destroy_object(record.facing)
        record.facing = nil
    end
    if record.handle then
        session.by_handle[tostring(record.handle)] = nil
        if has_vehicle(record) then
            dlmp.destroy_vehicle(record.handle)
        elseif record.pickup then
            dlmp.destroy_pickup(record.handle)
        elseif record.gang_zone then
            dlmp.destroy_gang_zone(record.handle)
        elseif record.colshape or record.checkpoint then
            dlmp.destroy_colshape(record.handle)
        else
            dlmp.destroy_object(record.handle)
        end
        record.handle = nil
    end
    drop_native(record)
    if record.label then
        dlmp.destroy_label(record.label)
        record.label = nil
    end
    if record.shown then
        DESTROY_MARK[record.mark](record.shown)
        record.shown = nil
    end
end

local function children_of(session, id)
    local out = {}
    for _, record in pairs(session.records) do
        if record.parent == id then
            out[#out + 1] = record
        end
    end
    return out
end

-- The record with all that hangs on it, parents first.
local function subtree(session, record, out)
    out = out or {}
    out[#out + 1] = record
    for _, child in ipairs(children_of(session, record.id)) do
        subtree(session, child, out)
    end
    return out
end

local function copy_record(record)
    local copy = {}
    for k, v in pairs(record) do
        if k ~= "handle" and k ~= "label" and k ~= "shown" and k ~= "native" and k ~= "facing" then
            copy[k] = v
        end
    end
    if record.gang_zone then
        copy.min = { record.min[1], record.min[2] }
        copy.max = { record.max[1], record.max[2] }
        return copy
    end
    if record.colshape then
        copy.form = copy_form(record.form)
        return copy
    end
    if record.checkpoint then
        copy.pos = { record.pos[1], record.pos[2], record.pos[3] }
        return copy
    end
    copy.pos = { record.pos[1], record.pos[2], record.pos[3] }
    copy.rot = { record.rot[1], record.rot[2], record.rot[3] }
    return copy
end

local function add_record(session, record)
    local ok, err = place_record(session, record)
    if not ok then
        return nil, err
    end
    session.records[record.id] = record
    return true
end

local function remove_tree(session, record)
    local tree = subtree(session, record)
    for i = #tree, 1, -1 do
        session.records[tree[i].id] = nil
        unplace_record(session, tree[i])
    end
end

local function restore_tree(session, snapshot)
    for _, saved in ipairs(snapshot) do
        local ok, err = add_record(session, copy_record(saved))
        if not ok then
            return nil, err
        end
    end
    return true
end

local function select_record(session, record)
    local before = session.selected
    session.selected = record
    if (record and record.checkpoint) or (before and before.checkpoint) then
        refresh_checkpoints(session, false)
    end
    local result, err = dlmp.update_edit(session.player, { selected = record and record.handle or false })
    if not result then
        say(session.player, "cannot select: " .. tostring(err))
    end
end

-- A zone's pose is its two corners, a colshape's its form; one the server refuses leaves it as it was.
local function apply_pose(session, record, pose)
    if record.checkpoint then
        local radius = math.min(MAX_CHECKPOINT_RADIUS, math.max(MIN_CHECKPOINT_RADIUS, pose.radius))
        local ok, err = record.handle:set_form({
            kind = "sphere",
            x = pose.pos[1],
            y = pose.pos[2],
            z = pose.pos[3],
            radius = radius,
        })
        if ok then
            record.pos = { pose.pos[1], pose.pos[2], pose.pos[3] }
            record.radius = radius
            if record.label then
                record.label:set_position(pose.pos[1], pose.pos[2], pose.pos[3] + 1.0)
            end
        end
        return ok, err
    end
    if record.colshape then
        local ok, err = record.handle:set_form(pose.form)
        if ok then
            record.form = copy_form(pose.form)
        end
        return ok, err
    end
    if record.gang_zone then
        local ok, err = record.handle:set_area(pose.min[1], pose.min[2], pose.max[1], pose.max[2])
        if ok then
            record.min = { pose.min[1], pose.min[2] }
            record.max = { pose.max[1], pose.max[2] }
        end
        return ok, err
    end
    record.pos = { pose.pos[1], pose.pos[2], pose.pos[3] }
    -- A point has its heading only: a tilt would show what the map does not keep.
    record.rot = record.point and { 0, 0, pose.rot[3] } or { pose.rot[1], pose.rot[2], pose.rot[3] }
    if has_vehicle(record) then
        dlmp.set_vehicle_position(record.handle, pose.pos[1], pose.pos[2], pose.pos[3])
        dlmp.set_vehicle_rotation(record.handle, record.rot[1], record.rot[2], record.rot[3])
        if record.label then
            record.label:set_position(pose.pos[1], pose.pos[2], pose.pos[3] + 1.0)
        end
        return
    end
    if record.pickup then
        record.rot = { 0, 0, 0 }
        record.handle:set_position(pose.pos[1], pose.pos[2], pose.pos[3])
        return
    end
    -- A mark has no turn: its arrow stands back upright.
    if record.mark then
        record.rot = { 0, 0, 0 }
        record.handle:set_position(pose.pos[1], pose.pos[2], pose.pos[3])
        record.handle:set_rotation(0, 0, 0)
        record.shown:set_position(pose.pos[1], pose.pos[2], pose.pos[3])
        if record.label then
            record.label:set_position(pose.pos[1], pose.pos[2], pose.pos[3] + 1.0)
        end
        return
    end
    if record.parent ~= pose.parent then
        record.parent = pose.parent
        if pose.parent then
            record.handle:attach(
                session.records[pose.parent].handle,
                pose.pos[1],
                pose.pos[2],
                pose.pos[3],
                pose.rot[1],
                pose.rot[2],
                pose.rot[3]
            )
            return
        end
        record.handle:detach()
    end
    record.handle:set_position(pose.pos[1], pose.pos[2], pose.pos[3])
    record.handle:set_rotation(record.rot[1], record.rot[2], record.rot[3])
    if record.label then
        record.label:set_position(pose.pos[1], pose.pos[2], pose.pos[3] + 1.0)
    end
end

local function pose_of(record)
    if record.checkpoint then
        return { pos = { record.pos[1], record.pos[2], record.pos[3] }, radius = record.radius }
    end
    if record.colshape then
        return { form = copy_form(record.form) }
    end
    if record.gang_zone then
        return { min = { record.min[1], record.min[2] }, max = { record.max[1], record.max[2] } }
    end
    return {
        pos = { record.pos[1], record.pos[2], record.pos[3] },
        rot = { record.rot[1], record.rot[2], record.rot[3] },
        parent = record.parent,
    }
end

-- What the forms of a kind edit. The tables in it are replaced, never changed in place: undo steps share them.
local PARAMS = {
    vehicle = { "colors", "paintjob", "components", "plate", "locked", "siren", "health", "frozen", "respawn_delay" },
    pickup = { "behavior", "respawn_delay", "scale", "highlight" },
    label = { "text", "color", "draw_distance" },
    blip = { "icon", "color", "size", "pulse", "short_range", "draw_distance" },
    marker = { "icon", "text", "color" },
    gang_zone = { "color", "alpha" },
    colshape = {},
    checkpoint = { "kind", "radius", "color", "next" },
}

local function params_of(record)
    local params = {}
    for _, key in ipairs(PARAMS[kind_of(record)]) do
        params[key] = record[key]
    end
    return params
end

-- A new set goes on a new copy: some of it, a part or a paintjob taken off, has no setter of its own. A set the server
-- refuses leaves the old one.
local function set_params(session, record, params)
    local keys = PARAMS[kind_of(record)]
    local before = params_of(record)
    local selected = session.selected == record
    unplace_record(session, record)
    for _, key in ipairs(keys) do
        record[key] = params[key]
    end
    local ok, err = place_record(session, record)
    if not ok then
        for _, key in ipairs(keys) do
            record[key] = before[key]
        end
        place_record(session, record)
    end
    if selected then
        select_record(session, record)
    end
    return ok, err
end

-- Undo -------------------------------------------------------------------------------------------------------------

-- Whether the step moves a checkpoint, or changes one another may point at.
local function touches_checkpoint(session, step)
    local record = step.id and session.records[step.id] or step.snapshot and step.snapshot[1]
    return record ~= nil and record.checkpoint == true
end

local function push_undo(session, step)
    session.undo[#session.undo + 1] = step
    if #session.undo > MAX_UNDO then
        table.remove(session.undo, 1)
    end
    session.redo = {}
    session.dirty = true
    session.draft_dirty = true
    session.doc_rev = session.doc_rev + 1
    if touches_checkpoint(session, step) then
        refresh_checkpoints(session, true)
    end
end

local function run_step(session, step, direction)
    if step.kind == "pose" then
        local record = session.records[step.id]
        if record then
            apply_pose(session, record, direction == "undo" and step.before or step.after)
        end
    elseif step.kind == "attrs" then
        local record = session.records[step.id]
        if record then
            record.attrs = direction == "undo" and step.before or step.after
        end
    elseif step.kind == "params" then
        local record = session.records[step.id]
        if record then
            set_params(session, record, direction == "undo" and step.before or step.after)
        end
    elseif (step.kind == "add") == (direction == "redo") then
        if restore_tree(session, step.snapshot) then
            select_record(session, session.records[step.snapshot[1].id])
        end
    else
        local record = session.records[step.snapshot[1].id]
        if record then
            if session.selected == record then
                select_record(session, nil)
            end
            remove_tree(session, record)
        end
    end
    session.dirty = true
    session.draft_dirty = true
    session.doc_rev = session.doc_rev + 1
    if touches_checkpoint(session, step) then
        refresh_checkpoints(session, true)
    end
end

local function undo(session)
    local step = table.remove(session.undo)
    if step then
        run_step(session, step, "undo")
        session.redo[#session.redo + 1] = step
    end
end

local function redo(session)
    local step = table.remove(session.redo)
    if step then
        run_step(session, step, "redo")
        session.undo[#session.undo + 1] = step
    end
end

local function snapshot_of(session, record)
    local out = {}
    for _, member in ipairs(subtree(session, record)) do
        out[#out + 1] = copy_record(member)
    end
    return out
end

local function delete_selected(session)
    local record = session.selected
    if not record then
        return
    end
    local snapshot = snapshot_of(session, record)
    select_record(session, nil)
    remove_tree(session, record)
    push_undo(session, { kind = "remove", snapshot = snapshot })
end

local function duplicate_selected(session)
    local source = session.selected
    if not source then
        return
    end
    if not has_room(session, kind_of(source)) then
        return
    end
    local copy = copy_record(source)
    copy.id = next_id(session, ID_PREFIX[kind_of(source)])
    local step = session.grid > 0 and session.grid or 1.0
    if copy.gang_zone then
        copy.min[1], copy.max[1] = copy.min[1] + step, copy.max[1] + step
    elseif copy.colshape and copy.form.kind == "box" then
        copy.form.min_x, copy.form.max_x = copy.form.min_x + step, copy.form.max_x + step
    elseif copy.colshape then
        copy.form.x = copy.form.x + step
    elseif not source.parent then
        copy.pos[1] = copy.pos[1] + step
    end
    local ok, err = add_record(session, copy)
    if not ok then
        say(session.player, "cannot duplicate: " .. tostring(err))
        return
    end
    push_undo(session, { kind = "add", snapshot = { copy_record(copy) } })
    select_record(session, copy)
end

-- Documents --------------------------------------------------------------------------------------------------------

local function document_of(session)
    ---@type table<string, any>
    local doc = { version = 1 }
    for key, value in pairs(session.extra) do
        doc[key] = value
    end
    local objects, points, vehicles, pickups, zones, shapes, checkpoints = {}, {}, {}, {}, {}, {}, {}
    local marks = { label = {}, blip = {}, marker = {} }
    for _, record in pairs(session.records) do
        local pos = record.pos and { round(record.pos[1]), round(record.pos[2]), round(record.pos[3]) }
        if record.checkpoint then
            -- A deleted checkpoint leaves nothing to point at.
            local next = record.next and session.records[record.next]
            checkpoints[#checkpoints + 1] = {
                id = record.id,
                kind = record.kind,
                pos = pos,
                radius = round(record.radius),
                color = record.color,
                next = next and next.checkpoint and record.next or nil,
                interior = record.interior,
                attrs = record.attrs,
            }
        elseif record.colshape then
            local f = record.form
            local entry = { id = record.id, kind = f.kind, interior = record.interior, attrs = record.attrs }
            if f.kind == "box" then
                entry.min = { round(f.min_x), round(f.min_y), round(f.min_z) }
                entry.max = { round(f.max_x), round(f.max_y), round(f.max_z) }
            else
                local at = { round(f.x), round(f.y), round(f.z) }
                if f.kind == "sphere" then
                    entry.center = at
                else
                    entry.base = at
                    entry.height = round(f.height)
                end
                entry.radius = round(f.radius)
            end
            shapes[#shapes + 1] = entry
        elseif record.gang_zone then
            zones[#zones + 1] = {
                id = record.id,
                min = { round(record.min[1]), round(record.min[2]) },
                max = { round(record.max[1]), round(record.max[2]) },
                color = record.color,
                alpha = record.alpha,
                interior = record.interior,
                attrs = record.attrs,
            }
        elseif record.mark then
            local entry = { id = record.id, pos = pos, interior = record.interior, attrs = record.attrs }
            for _, key in ipairs(PARAMS[record.mark]) do
                entry[key] = record[key]
            end
            local list = marks[record.mark]
            list[#list + 1] = entry
        elseif record.pickup then
            pickups[#pickups + 1] = {
                id = record.id,
                model = record.model,
                pos = pos,
                interior = record.interior,
                behavior = record.behavior,
                respawn_delay = record.respawn_delay,
                scale = record.scale,
                highlight = record.highlight,
                attrs = record.attrs,
            }
        elseif record.vehicle then
            vehicles[#vehicles + 1] = {
                id = record.id,
                model = record.model,
                pos = pos,
                rot = { round(record.rot[1]), round(record.rot[2]), round(record.rot[3]) },
                interior = record.interior,
                colors = record.colors,
                paintjob = record.paintjob,
                -- An empty Lua table would go to the file as a table, not as a list.
                components = #record.components > 0 and record.components or nil,
                plate = record.plate,
                locked = record.locked,
                siren = record.siren,
                health = record.health,
                frozen = record.frozen,
                respawn_delay = record.respawn_delay,
                attrs = record.attrs,
            }
        elseif record.point then
            points[#points + 1] = {
                id = record.id,
                kind = record.kind,
                pos = pos,
                heading = round(record.rot[3]),
                interior = record.interior,
                attrs = record.attrs,
            }
        else
            local entry = {
                id = record.id,
                model = record.model,
                pos = pos,
                rot = { round(record.rot[1]), round(record.rot[2]), round(record.rot[3]) },
                stream_distance = record.stream_distance,
            }
            if record.parent then
                entry.parent = record.parent
            else
                entry.interior = record.interior
            end
            objects[#objects + 1] = entry
        end
    end
    local by_id = function(a, b)
        return a.id < b.id
    end
    table.sort(objects, by_id)
    table.sort(points, by_id)
    table.sort(vehicles, by_id)
    table.sort(pickups, by_id)
    if #objects > 0 then
        doc.object = objects
    end
    if #points > 0 then
        doc.point = points
    end
    if #vehicles > 0 then
        doc.vehicle = vehicles
    end
    if #pickups > 0 then
        doc.pickup = pickups
    end
    for _, mark in ipairs(MARKS) do
        if #marks[mark] > 0 then
            table.sort(marks[mark], by_id)
            doc[mark] = marks[mark]
        end
    end
    if #zones > 0 then
        table.sort(zones, by_id)
        doc.gang_zone = zones
    end
    if #shapes > 0 then
        table.sort(shapes, by_id)
        doc.colshape = shapes
    end
    if #checkpoints > 0 then
        table.sort(checkpoints, by_id)
        doc.checkpoint = checkpoints
    end
    return doc
end

local function number_of(id)
    return tonumber(id:match("(%d+)$")) or 0
end

-- Fills the session from a document, parents ahead of children. All or nothing: a later save would drop what is left out.
local function load_document(session, doc)
    session.extra = {}
    for key, value in pairs(doc) do
        if not KNOWN_SECTIONS[key] then
            session.extra[key] = value
        end
    end
    local pending = {}
    for _, entry in ipairs(doc.object or {}) do
        pending[#pending + 1] = {
            id = entry.id,
            model = entry.model,
            pos = entry.pos,
            rot = entry.rot,
            interior = entry.interior or 0,
            parent = entry.parent,
            stream_distance = entry.stream_distance,
        }
    end
    for _, entry in ipairs(doc.vehicle or {}) do
        pending[#pending + 1] = {
            id = entry.id,
            vehicle = true,
            model = entry.model,
            pos = entry.pos,
            rot = entry.rot or { 0, 0, 0 },
            interior = entry.interior or 0,
            colors = entry.colors or { 0, 0 },
            paintjob = entry.paintjob,
            components = entry.components or {},
            plate = entry.plate,
            locked = entry.locked == true,
            siren = entry.siren,
            health = entry.health or FULL_VEHICLE_HEALTH,
            frozen = entry.frozen == true,
            respawn_delay = entry.respawn_delay or 0,
            attrs = entry.attrs,
        }
    end
    for _, entry in ipairs(doc.pickup or {}) do
        pending[#pending + 1] = {
            id = entry.id,
            pickup = true,
            model = entry.model,
            pos = entry.pos,
            rot = { 0, 0, 0 },
            interior = entry.interior or 0,
            behavior = entry.behavior or "collectible",
            respawn_delay = entry.respawn_delay or 0,
            scale = entry.scale or 1,
            highlight = entry.highlight ~= false,
            attrs = entry.attrs,
        }
    end
    for _, mark in ipairs(MARKS) do
        for _, entry in ipairs(doc[mark] or {}) do
            ---@type table<string, any>
            local record = {
                id = entry.id,
                mark = mark,
                pos = entry.pos,
                rot = { 0, 0, 0 },
                interior = entry.interior or 0,
                attrs = entry.attrs,
            }
            for key, value in pairs(MARK_DEFAULTS[mark]) do
                record[key] = value
            end
            for _, key in ipairs(PARAMS[mark]) do
                if entry[key] ~= nil then
                    record[key] = entry[key]
                end
            end
            -- The file may hold what `create_marker` drops; the record keeps what is shown.
            if mark == "marker" then
                record.text = strip_controls(record.text):match("^%s*(.-)%s*$")
            end
            pending[#pending + 1] = record
        end
    end
    for _, entry in ipairs(doc.gang_zone or {}) do
        pending[#pending + 1] = {
            id = entry.id,
            gang_zone = true,
            min = entry.min,
            max = entry.max,
            color = entry.color or WHITE,
            alpha = entry.alpha or DEFAULT_ZONE_ALPHA,
            interior = entry.interior or 0,
            attrs = entry.attrs,
        }
    end
    for _, entry in ipairs(doc.checkpoint or {}) do
        pending[#pending + 1] = {
            id = entry.id,
            checkpoint = true,
            pos = entry.pos,
            kind = entry.kind or "normal",
            radius = entry.radius or DEFAULT_CHECKPOINT_RADIUS,
            color = entry.color or DEFAULT_CHECKPOINT_COLOR,
            next = entry.next,
            interior = entry.interior or 0,
            attrs = entry.attrs,
        }
    end
    for _, entry in ipairs(doc.colshape or {}) do
        local form
        if entry.kind == "box" then
            form = {
                kind = "box",
                min_x = entry.min[1],
                min_y = entry.min[2],
                min_z = entry.min[3],
                max_x = entry.max[1],
                max_y = entry.max[2],
                max_z = entry.max[3],
            }
        else
            local at = entry.kind == "sphere" and entry.center or entry.base
            form = { kind = entry.kind, x = at[1], y = at[2], z = at[3], radius = entry.radius, height = entry.height }
        end
        pending[#pending + 1] = {
            id = entry.id,
            colshape = true,
            form = form,
            interior = entry.interior or 0,
            attrs = entry.attrs,
        }
    end
    for _, entry in ipairs(doc.point or {}) do
        pending[#pending + 1] = {
            id = entry.id,
            point = true,
            kind = entry.kind,
            pos = entry.pos,
            rot = { 0, 0, entry.heading or 0 },
            interior = entry.interior or 0,
            attrs = entry.attrs,
        }
    end
    while #pending > 0 do
        local left = {}
        for _, record in ipairs(pending) do
            session.next_number = math.max(session.next_number, number_of(record.id))
            if record.parent and not session.records[record.parent] then
                left[#left + 1] = record
            else
                local ok, err = add_record(session, record)
                if not ok then
                    return nil, kind_of(record) .. " " .. record.id .. " not placed: " .. tostring(err)
                end
            end
        end
        if #left == #pending then
            return nil, #left .. " objects have no parent in the map"
        end
        pending = left
    end
    return true
end

local function retire_draft(session)
    local ok, err = dlmp.save_map(session.map, { version = 1, discarded = true }, { autosave = true })
    if not ok then
        say(session.player, "the old autosave stays and may be offered again: " .. tostring(err))
    end
end

local function save(session)
    local ok, err = dlmp.save_map(session.map, document_of(session))
    if not ok then
        say(session.player, "NOT saved: " .. tostring(err))
        return false
    end
    session.dirty = false
    session.draft_dirty = false
    say(session.player, "saved " .. session.map)
    -- The map holds all of it now. Any draft after this is newer, also within the same second of `saved_at`.
    retire_draft(session)
    return true
end

local function autosave(session)
    if not session.draft_dirty then
        return
    end
    local ok, err = dlmp.save_map(session.map, document_of(session), { autosave = true })
    if ok then
        session.draft_dirty = false
    else
        say(session.player, "autosave failed: " .. tostring(err))
    end
end

-- Ending a session -------------------------------------------------------------------------------------------------

local function clear_preview(session)
    if session.preview_timer then
        session.preview_timer:cancel()
        session.preview_timer = nil
    end
    if session.preview then
        if session.preview_at.vehicle then
            dlmp.destroy_vehicle(session.preview)
        elseif session.preview_at.pickup then
            dlmp.destroy_pickup(session.preview)
        else
            dlmp.destroy_object(session.preview)
        end
        session.preview = nil
        session.preview_at = nil
    end
end

-- Everything goes: the map stays in its file and the draft. The player may be gone already.
local function close_session(session)
    autosave(session)
    if session.dialog_shown then
        dlmp.hide_dialog(session.player)
    end
    if session.view then
        session.view:close()
        session.view = nil
    end
    clear_preview(session)
    if session.timer then
        session.timer:cancel()
    end
    if session.checkpoint_timer then
        session.checkpoint_timer:cancel()
    end
    for _, record in pairs(session.records) do
        if record.label then
            dlmp.destroy_label(record.label)
        end
        drop_native(record)
        if record.shown then
            DESTROY_MARK[record.mark](record.shown)
        end
    end
    -- Children first: a parent's removal takes them along.
    for _, record in pairs(session.records) do
        if record.handle and has_vehicle(record) then
            dlmp.destroy_vehicle(record.handle)
        elseif record.handle and record.pickup then
            dlmp.destroy_pickup(record.handle)
        elseif record.handle and record.gang_zone then
            dlmp.destroy_gang_zone(record.handle)
        elseif record.handle and (record.colshape or record.checkpoint) then
            dlmp.destroy_colshape(record.handle)
        elseif record.handle and not record.parent then
            dlmp.destroy_object(record.handle)
        end
    end
    locks[session.map] = nil
    sessions[session.id] = nil
end

local function end_session(session)
    local player = session.player
    close_session(session)
    dlmp.end_edit(player)
    player:set_virtual_world(session.previous_world)
    if session.previous_interior ~= player:interior() then
        local x, y, z = player:position()
        player:teleport({ x = x, y = y, z = z, interior = session.previous_interior })
    end
end

-- Adding ----------------------------------------------------------------------------------------------------------

local function reach_of(radius)
    return math.min(PREVIEW_MAX, math.max(PREVIEW_MIN, radius * PREVIEW_RADII))
end

local function ahead_of_camera(session, radius)
    local x, y, z, fx, fy, fz = session.player:edit_camera()
    if not x then
        return nil
    end
    local reach = reach_of(radius)
    return x + fx * reach, y + fy * reach, z + fz * reach
end

-- Where a model of this size is shown and then placed: ahead of the camera, clear of the menu.
local function preview_spot(session, radius)
    local x, y, z = ahead_of_camera(session, radius)
    if not x then
        return nil
    end
    local _, _, _, fx, fy = session.player:edit_camera()
    local flat = math.sqrt(fx * fx + fy * fy)
    if flat < 0.001 then
        return x, y, z
    end
    local aside = reach_of(radius) * PREVIEW_ASIDE / flat
    return x + fy * aside, y - fx * aside, z
end

local function spin_preview(session)
    local at = session.preview_at
    session.preview:set_rotation(0, 0, 0)
    session.preview:move(at.x, at.y, at.z, PREVIEW_TURN_MS, 0, 0, 360)
end

local function preview_model(session, entry)
    clear_preview(session)
    local x, y, z = preview_spot(session, entry.radius)
    if not x then
        return
    end
    session.preview = dlmp.create_object({
        model = entry.id,
        x = x,
        y = y,
        z = z,
        player = session.player,
        virtual_world = session.world,
        interior = session.interior,
    })
    if session.preview then
        session.preview_at = { model = entry.id, x = x, y = y, z = z }
        spin_preview(session)
    end
end

-- Seen from its side, nose to the right: the menu covers the screen's left.
local function vehicle_heading(session)
    local _, _, _, fx, fy = session.player:edit_camera()
    return math.deg(math.atan(-fx, fy)) - 90
end

local function preview_vehicle(session, entry)
    clear_preview(session)
    local x, y, z = preview_spot(session, VEHICLE_REACH / PREVIEW_RADII)
    if not (x and y and z) then
        return
    end
    local vehicle = dlmp.create_vehicle({
        model = entry.id,
        x = x,
        y = y,
        z = z,
        heading = vehicle_heading(session),
        virtual_world = session.world,
        interior = session.interior,
    })
    if not vehicle then
        return
    end
    dlmp.set_vehicle_frozen(vehicle, true)
    session.preview = vehicle
    session.preview_at = { model = entry.id, vehicle = true, x = x, y = y, z = z }
end

local function preview_pickup(session, entry)
    clear_preview(session)
    local x, y, z = preview_spot(session, PICKUP_RADIUS)
    if not (x and y and z) then
        return
    end
    local pickup = dlmp.create_pickup({
        model = entry.id,
        x = x,
        y = y,
        z = z,
        behavior = "static",
        virtual_world = session.world,
        interior = session.interior,
    })
    if pickup then
        session.preview = pickup
        session.preview_at = { model = entry.id, pickup = true, x = x, y = y, z = z }
    end
end

local function preview_now(session, entry)
    if entry.vehicle then
        preview_vehicle(session, entry)
    elseif entry.pickup then
        preview_pickup(session, entry)
    else
        preview_model(session, entry)
    end
end

local function add_object(session, model, radius)
    if not has_room(session, "object") then
        return
    end
    local at = session.preview_at
    local x, y, z
    if at and not at.vehicle and not at.pickup and at.model == model then
        x, y, z = at.x, at.y, at.z
    else
        x, y, z = preview_spot(session, radius)
    end
    clear_preview(session)
    if not x then
        return
    end
    local record = {
        id = next_id(session, "o"),
        model = model,
        pos = { x, y, z },
        rot = { 0, 0, 0 },
        interior = session.interior,
    }
    local ok, err = add_record(session, record)
    if not ok then
        say(session.player, "cannot add: " .. tostring(err))
        return
    end
    push_undo(session, { kind = "add", snapshot = { copy_record(record) } })
    select_record(session, record)
end

local function add_vehicle(session, model)
    if not has_room(session, "vehicle") then
        return
    end
    local at = session.preview_at
    local x, y, z
    if at and at.vehicle and at.model == model then
        x, y, z = at.x, at.y, at.z
    else
        x, y, z = preview_spot(session, VEHICLE_REACH / PREVIEW_RADII)
    end
    local heading = x and vehicle_heading(session)
    clear_preview(session)
    if not x then
        return
    end
    local record = {
        id = next_id(session, "v"),
        vehicle = true,
        model = model,
        pos = { x, y, z },
        rot = { 0, 0, round(heading) },
        interior = session.interior,
        colors = { 0, 0 },
        components = {},
        locked = false,
        health = FULL_VEHICLE_HEALTH,
        frozen = false,
        respawn_delay = 0,
    }
    local ok, err = add_record(session, record)
    if not ok then
        say(session.player, "cannot add: " .. tostring(err))
        return
    end
    push_undo(session, { kind = "add", snapshot = { copy_record(record) } })
    select_record(session, record)
end

local function add_pickup(session, model)
    if not has_room(session, "pickup") then
        return
    end
    local at = session.preview_at
    local x, y, z
    if at and at.pickup and at.model == model then
        x, y, z = at.x, at.y, at.z
    else
        x, y, z = preview_spot(session, PICKUP_RADIUS)
    end
    clear_preview(session)
    if not x then
        return
    end
    local record = {
        id = next_id(session, ID_PREFIX.pickup),
        pickup = true,
        model = model,
        pos = { x, y, z },
        rot = { 0, 0, 0 },
        interior = session.interior,
        behavior = "collectible",
        respawn_delay = 0,
        scale = 1,
        highlight = true,
    }
    local ok, err = add_record(session, record)
    if not ok then
        say(session.player, "cannot add: " .. tostring(err))
        return
    end
    push_undo(session, { kind = "add", snapshot = { copy_record(record) } })
    select_record(session, record)
end

-- A point or a mark has no size: it goes just ahead of the camera, or as far as `radius` asks. True when it is added.
local function add_ahead(session, record, radius)
    local kind = kind_of(record)
    if not has_room(session, kind) then
        return false
    end
    local x, y, z = ahead_of_camera(session, radius or 1.0)
    if not x then
        return false
    end
    record.id = next_id(session, ID_PREFIX[kind])
    record.pos = { x, y, z }
    record.rot = { 0, 0, 0 }
    record.interior = session.interior
    local ok, err = add_record(session, record)
    if not ok then
        say(session.player, "cannot add: " .. tostring(err))
        return false
    end
    push_undo(session, { kind = "add", snapshot = { copy_record(record) } })
    select_record(session, record)
    return true
end

local function add_point(session, kind)
    add_ahead(session, { point = true, kind = kind }, kind == "vehicle_spawn" and VEHICLE_REACH / PREVIEW_RADII or nil)
end

local function add_mark(session, mark)
    local record = { mark = mark }
    for key, value in pairs(MARK_DEFAULTS[mark]) do
        record[key] = value
    end
    return add_ahead(session, record)
end

-- Under the camera, its corners on every step of the map's grid: the map (the M key) shows where it is.
local function add_zone(session)
    if not has_room(session, "gang_zone") then
        return false
    end
    local x, y = ahead_of_camera(session, 1.0)
    if not x then
        return false
    end
    local step = ZONE_SIZE / 2
    x, y = math.floor(x / step + 0.5) * step, math.floor(y / step + 0.5) * step
    local half = ZONE_SIZE / 2
    local record = {
        gang_zone = true,
        id = next_id(session, ID_PREFIX.gang_zone),
        min = { x - half, y - half },
        max = { x + half, y + half },
        color = WHITE,
        alpha = DEFAULT_ZONE_ALPHA,
        interior = session.interior,
    }
    local ok, err = add_record(session, record)
    if not ok then
        say(session.player, "cannot add: " .. tostring(err))
        return false
    end
    push_undo(session, { kind = "add", snapshot = { copy_record(record) } })
    select_record(session, record)
    say(session.player, "gang zone " .. record.id .. ": press M for the map, where you move and resize it")
    return true
end

-- Ahead of the camera on the session's grid, a normal one of the default radius.
local function add_checkpoint(session)
    if not has_room(session, "checkpoint") then
        return false
    end
    local x, y, z = ahead_of_camera(session, DEFAULT_CHECKPOINT_RADIUS)
    if not x then
        return false
    end
    local step = session.grid > 0 and session.grid or 1.0
    local record = {
        checkpoint = true,
        id = next_id(session, ID_PREFIX.checkpoint),
        pos = {
            math.floor(x / step + 0.5) * step,
            math.floor(y / step + 0.5) * step,
            math.floor(z / step + 0.5) * step,
        },
        kind = "normal",
        radius = DEFAULT_CHECKPOINT_RADIUS,
        color = DEFAULT_CHECKPOINT_COLOR,
        interior = session.interior,
    }
    local ok, err = add_record(session, record)
    if not ok then
        say(session.player, "cannot add: " .. tostring(err))
        return false
    end
    push_undo(session, { kind = "add", snapshot = { copy_record(record) } })
    select_record(session, record)
    return true
end

-- Ahead of the camera on the session's grid, SHAPE_SIZE across.
local function add_shape(session, kind)
    if not has_room(session, "colshape") then
        return false
    end
    local x, y, z = ahead_of_camera(session, SHAPE_SIZE)
    if not x then
        return false
    end
    local step = session.grid > 0 and session.grid or 1.0
    x, y, z = math.floor(x / step + 0.5) * step, math.floor(y / step + 0.5) * step, math.floor(z / step + 0.5) * step
    local half = SHAPE_SIZE / 2
    local form
    if kind == "box" then
        form = {
            kind = "box",
            min_x = x - half,
            min_y = y - half,
            min_z = z - half,
            max_x = x + half,
            max_y = y + half,
            max_z = z + half,
        }
    elseif kind == "sphere" then
        form = { kind = "sphere", x = x, y = y, z = z, radius = half }
    else
        form = { kind = "cylinder", x = x, y = y, z = z - half, radius = half, height = SHAPE_SIZE }
    end
    local record = {
        colshape = true,
        id = next_id(session, ID_PREFIX.colshape),
        form = form,
        interior = session.interior,
    }
    local ok, err = add_record(session, record)
    if not ok then
        say(session.player, "cannot add: " .. tostring(err))
        return false
    end
    push_undo(session, { kind = "add", snapshot = { copy_record(record) } })
    select_record(session, record)
    say(session.player, "colshape " .. record.id .. ": the move tool moves it, the rotate tool sizes it by its faces")
    return true
end

local function models_of(category)
    if category.list then
        return category.list
    end
    local list = {}
    for i = 1, #category.models, 3 do
        list[#list + 1] = { id = category.models[i], name = category.models[i + 1], radius = category.models[i + 2] }
    end
    category.list = list
    return list
end

local vehicle_list

local function vehicles_of()
    if not vehicle_list then
        vehicle_list = {}
        for i = 1, #vehicle_catalog, 2 do
            vehicle_list[#vehicle_list + 1] = { id = vehicle_catalog[i], name = vehicle_catalog[i + 1], vehicle = true }
        end
    end
    return vehicle_list
end

local pickup_lists = {}

-- `group` is "items" or "weapons" of the pickup catalog.
local function pickups_of(group)
    if not pickup_lists[group] then
        local list = {}
        local source = pickup_catalog[group]
        for i = 1, #source, 2 do
            list[#list + 1] = { id = source[i], name = source[i + 1], pickup = true }
        end
        pickup_lists[group] = list
    end
    return pickup_lists[group]
end

local SHAPE_LABELS = {
    x = "X",
    y = "Y",
    z = "Z",
    radius = "Radius",
    height = "Height",
    min_x = "Min X",
    min_y = "Min Y",
    min_z = "Min Z",
    max_x = "Max X",
    max_y = "Max Y",
    max_z = "Max Z",
}

-- Nil when a word is not a part id.
local function parse_components(text)
    local components = {}
    for word in text:gmatch("%S+") do
        local component = tonumber(word)
        if not component or component ~= math.floor(component) then
            return nil
        end
        components[#components + 1] = math.tointeger(component)
    end
    return components
end

local function color_text(color)
    return color and string.format("%06X", color) or ""
end

-- False when the text is not RRGGBB in hex; an empty one is no color.
local function parse_color(text)
    if text == "" then
        return true, nil
    end
    if not text:match("^%x%x%x%x%x%x$") then
        return false
    end
    return true, tonumber(text, 16)
end

local function index_of(list, value)
    for i, item in ipairs(list) do
        if item == value then
            return i
        end
    end
    return 1
end

-- From a step the form set, the key goes to the next smaller one on the list: 0.5 to 0.1, off to 1.
local function cycle_grid(session)
    local next_step = GRID_STEPS[1]
    for _, step in ipairs(GRID_STEPS) do
        if step < session.grid - 1e-6 then
            next_step = step
            break
        end
    end
    session.grid = next_step
    dlmp.update_edit(session.player, { grid = session.grid })
end

local function start_attach(session)
    if not session.selected then
        say(session.player, "select the object to attach first")
        return
    end
    if kind_of(session.selected) ~= "object" then
        say(session.player, "only an object can be attached")
        return
    end
    session.attaching = session.selected
    dlmp.update_edit(session.player, { pick_parent = true })
    say(session.player, "click the new parent")
end

-- An object carries the one attached unless it is that one or hangs on it.
local function can_carry(session, parent, record)
    if kind_of(parent) ~= "object" then
        return false
    end
    local at = parent
    while at do
        if at == record then
            return false
        end
        at = at.parent and session.records[at.parent]
    end
    return true
end

-- The parent is picked in the world or in the Studio's tree: the same checks for both.
local function finish_attach(session, parent)
    local record = session.attaching
    session.attaching = nil
    if not record or session.records[record.id] ~= record then
        return
    end
    if kind_of(parent) ~= "object" then
        say(session.player, "only an object can carry an object")
        return
    end
    if not can_carry(session, parent, record) then
        say(session.player, "an object cannot hang on itself or on what hangs on it")
        return
    end
    local before = pose_of(record)
    local ok, err = record.handle:attach_in_place(parent.handle)
    if not ok then
        say(session.player, "cannot attach: " .. tostring(err))
        return
    end
    record.parent = parent.id
    record.pos = { record.handle:position() }
    record.rot = { record.handle:rotation() }
    push_undo(session, { kind = "pose", id = record.id, before = before, after = pose_of(record) })
    say(session.player, record.id .. " now hangs on " .. parent.id)
end

local function detach_selected(session)
    local record = session.selected
    if not record or not record.parent then
        say(session.player, "the selection is not attached")
        return
    end
    local before = pose_of(record)
    record.handle:detach()
    record.parent = nil
    record.pos = { record.handle:position() }
    record.rot = { record.handle:rotation() }
    push_undo(session, { kind = "pose", id = record.id, before = before, after = pose_of(record) })
end

-- The Studio -------------------------------------------------------------------------------------------------------

-- The page beside the native tool: it shows the session and proposes actions, each checked here against the session.
-- One table holds this part: the main chunk is at Lua's limit of 200 locals.
local studio = {
    -- What the page may propose. `end` asks before it drops changes.
    ACTIONS = {
        undo = {},
        redo = {},
        save = {},
        ["end"] = {},
        set_snap = { grid = { type = "number", min = 0, max = 1000 }, angle = { type = "number", min = 0, max = 360 } },
        select = { id = { type = "string", max_len = 16 } },
        attach_to = { id = { type = "string", max_len = 16 } },
        tree_page = {
            group = { type = "string", optional = true, max_len = 16 },
            page = { type = "integer", optional = true, min = 0, max = 1000 },
            around = { type = "string", optional = true, max_len = 16 },
        },
        tree_search = { text = { type = "string", max_len = 32 } },
        add = {
            kind = { type = "string", max_len = 16 },
            model = { type = "integer", optional = true, min = 0, max = 65535 },
            form = { type = "string", optional = true, max_len = 16 },
        },
        catalog_hover = { kind = { type = "string", max_len = 16 }, model = { type = "integer", min = 0, max = 65535 } },
        catalog_leave = {},
        set_field = {
            id = { type = "string", max_len = 16 },
            field = { type = "string", max_len = 16 },
            number = { type = "number", optional = true },
            text = { type = "string", optional = true, max_len = 255 },
            flag = { type = "boolean", optional = true },
        },
        set_attr = {
            id = { type = "string", max_len = 16 },
            key = { type = "string", max_len = 32 },
            value = { type = "string", max_len = 64 },
        },
        remove_attr = { id = { type = "string", max_len = 16 }, key = { type = "string", max_len = 32 } },
        duplicate = { id = { type = "string", max_len = 16 } },
        delete = { id = { type = "string", max_len = 16 } },
        attach_begin = { id = { type = "string", max_len = 16 } },
        attach_cancel = {},
        detach = { id = { type = "string", max_len = 16 } },
        set_interior = { interior = { type = "integer", min = 0, max = 255 } },
    },
    CLOSED = {
        replaced = "another view took the screen",
        download = "its files could not be fetched",
        integrity = "its files did not match",
        unavailable = "this client build has no browser",
        page = "its page failed",
    },
    -- The tree's groups, in its order.
    KINDS = { "object", "vehicle", "pickup", "point", "label", "blip", "marker", "gang_zone", "colshape", "checkpoint" },
    PAGE = 50, -- rows of a tree page, also of a search
    NAME = 48, -- bytes of a row's name: a page stays well under a snapshot's 16 KiB
    catalog = {}, -- by kind, then model id
    -- The inspector's group of a kind's own parameters.
    TITLES = {
        vehicle = "Vehicle",
        pickup = "Pickup",
        label = "Label",
        blip = "Blip",
        marker = "Marker",
        gang_zone = "Gang zone",
        checkpoint = "Checkpoint",
    },
    ATTRS = 32, -- attributes of one entity
}

local function one_of(list, value)
    for _, item in ipairs(list) do
        if item == value then
            return true
        end
    end
    return false
end

-- A model the page may add or preview: one of the Lua catalogs, whatever the page lists. Any object model makes a
-- pickup too.
function studio.entry(kind, model)
    local index = studio.catalog[kind]
    if not index then
        index = {}
        if kind == "object" then
            for _, category in ipairs(catalog) do
                for _, entry in ipairs(models_of(category)) do
                    index[entry.id] = entry
                end
            end
        elseif kind == "vehicle" then
            for _, entry in ipairs(vehicles_of()) do
                index[entry.id] = entry
            end
        elseif kind == "pickup" then
            for _, group in ipairs({ "items", "weapons" }) do
                for _, entry in ipairs(pickups_of(group)) do
                    index[entry.id] = entry
                end
            end
        else
            return nil
        end
        studio.catalog[kind] = index
    end
    local entry = model and index[model]
    if not entry and kind == "pickup" and model then
        local object = studio.entry("object", model)
        entry = object and { id = object.id, name = object.name, pickup = true }
    end
    return entry
end

function studio.name_of(record)
    local kind = kind_of(record)
    if kind == "object" or kind == "vehicle" or kind == "pickup" then
        local entry = studio.entry(kind, record.model)
        return entry and entry.name or tostring(record.model)
    elseif kind == "label" or kind == "marker" then
        return record.text or ""
    elseif kind == "blip" then
        return "icon " .. tostring(record.icon)
    elseif kind == "point" or kind == "checkpoint" then
        return record.kind or ""
    elseif kind == "colshape" then
        return record.form.kind
    end
    return ""
end

function studio.state(session)
    local groups = {}
    for _, kind in ipairs(studio.KINDS) do
        groups[kind] = 0
    end
    local count = 0
    for _, record in pairs(session.records) do
        local kind = kind_of(record)
        groups[kind] = groups[kind] + 1
        count = count + 1
    end
    local record = session.selected
    return {
        map = session.map,
        started = session.started == true,
        dirty = session.dirty,
        undo = #session.undo,
        redo = #session.redo,
        grid = session.grid,
        angle = session.angle,
        interior = session.interior,
        count = count,
        groups = groups,
        -- F2 hides the panels: the whole screen is the tool's.
        studio_hidden = session.studio_hidden == true,
        pick_parent = session.attaching ~= nil,
        selected = record and {
            kind = kind_of(record),
            id = record.id,
            name = studio.name_of(record),
            parent = record.parent or false,
        } or false,
    }
end

-- Plain data as one text, its keys in order: a snapshot goes only when it changed.
function studio.key(value)
    if type(value) == "string" then
        return string.format("%q", value)
    elseif type(value) ~= "table" then
        return tostring(value)
    end
    local names = {}
    for name in pairs(value) do
        names[#names + 1] = name
    end
    table.sort(names)
    local parts = {}
    for i, name in ipairs(names) do
        parts[i] = name .. "=" .. studio.key(value[name])
    end
    return "{" .. table.concat(parts, ",") .. "}"
end

-- Each entry point ends with this. The session goes at the document's revision: an action made on a page that has not
-- seen a change of the document is refused, while the selection leaves the revision as it is. The client gives the page
-- the theme.
push_studio = function(session)
    local view = session.view
    if not view or sessions[session.id] ~= session then
        return
    end
    local state = studio.state(session)
    local state_key = studio.key(state) .. "@" .. session.doc_rev
    if state_key ~= session.sent_state then
        local ok, err = view:send("session", state, session.doc_rev)
        session.sent_state = ok and state_key or nil
        if not ok then
            print("editor: the Studio's session did not go: " .. tostring(err))
        end
    end
    local inspector = studio.inspector(session)
    local inspector_key = studio.key(inspector)
    if inspector_key ~= session.sent_inspector then
        local ok, err = view:send("inspector", inspector)
        session.sent_inspector = ok and inspector_key or nil
        if not ok then
            print("editor: the Studio's inspector did not go: " .. tostring(err))
        end
    end
end

-- A group in the tree's order: by number, an object's children right after it.
function studio.group(session, kind)
    local roots, children = {}, {}
    for _, record in pairs(session.records) do
        if kind_of(record) == kind then
            local parent = record.parent and session.records[record.parent]
            if parent and kind_of(parent) == kind then
                local list = children[parent.id] or {}
                children[parent.id] = list
                list[#list + 1] = record
            else
                roots[#roots + 1] = record
            end
        end
    end
    local function by_number(a, b)
        return number_of(a.id) < number_of(b.id)
    end
    table.sort(roots, by_number)
    -- A stack, not recursion: a chain of attached objects may run as deep as the map's limit.
    local rows, stack = {}, {}
    for i = #roots, 1, -1 do
        stack[#stack + 1] = { record = roots[i], depth = 0 }
    end
    while #stack > 0 do
        local row = table.remove(stack)
        rows[#rows + 1] = row
        local list = children[row.record.id]
        if list then
            table.sort(list, by_number)
            for i = #list, 1, -1 do
                stack[#stack + 1] = { record = list[i], depth = row.depth + 1 }
            end
        end
    end
    return rows
end

-- A row as the page shows it; while a parent is picked, one that cannot carry the attached is off.
function studio.row(session, row)
    local record = row.record
    return {
        id = record.id,
        kind = kind_of(record),
        name = fit((studio.name_of(record):gsub("%c", " ")), studio.NAME),
        depth = row.depth > 0 and row.depth or nil,
        off = session.attaching and not can_carry(session, record, session.attaching) or nil,
    }
end

function studio.send_tree(session, data)
    data.picking = session.attaching ~= nil
    local ok, err = session.view:send("tree", data)
    if not ok then
        print("editor: the Studio's tree did not go: " .. tostring(err))
    end
end

-- One page of a group, or the page of the group that holds `around`.
function studio.tree_page(session, args)
    local kind, page = args.group, args.page or 0
    local around = args.around and session.records[args.around]
    if args.around and not around then
        return
    end
    if around then
        kind = kind_of(around)
    elseif not one_of(studio.KINDS, kind) then
        return
    end
    local rows = studio.group(session, kind)
    if around then
        for i, row in ipairs(rows) do
            if row.record == around then
                page = (i - 1) // studio.PAGE
                break
            end
        end
    end
    page = math.max(0, math.min(page, math.ceil(#rows / studio.PAGE) - 1))
    local out = {}
    for i = page * studio.PAGE + 1, math.min(#rows, (page + 1) * studio.PAGE) do
        out[#out + 1] = studio.row(session, rows[i])
    end
    studio.send_tree(session, { group = kind, page = page, total = #rows, rows = out, around = args.around })
end

-- The first page of what matches a part of the name or the whole id, and how many match in all.
function studio.tree_search(session, text)
    local needle = text:lower():match("^%s*(.-)%s*$")
    if needle == "" then
        return
    end
    local out, total = {}, 0
    for _, kind in ipairs(studio.KINDS) do
        for _, row in ipairs(studio.group(session, kind)) do
            local record = row.record
            if record.id == needle or studio.name_of(record):lower():find(needle, 1, true) then
                total = total + 1
                if #out < studio.PAGE then
                    out[#out + 1] = studio.row(session, { record = record, depth = 0 })
                end
            end
        end
    end
    studio.send_tree(session, { search = text, total = total, rows = out })
end

-- The pickup catalog goes once, at the open: it is short and has no file of its own.
function studio.pickups()
    local out = {}
    for _, group in ipairs({ "items", "weapons" }) do
        local list = {}
        for _, entry in ipairs(pickups_of(group)) do
            list[#list + 1] = { entry.id, entry.name }
        end
        out[group] = list
    end
    return out
end

function studio.add(session, args)
    local kind, form = args.kind, args.form
    if kind == "object" or kind == "vehicle" or kind == "pickup" then
        local entry = studio.entry(kind, args.model)
        if not entry then
            return
        end
        if kind == "object" then
            add_object(session, entry.id, entry.radius)
        elseif kind == "vehicle" then
            add_vehicle(session, entry.id)
        else
            add_pickup(session, entry.id)
        end
    elseif kind == "point" and one_of(POINT_KINDS, form) then
        add_point(session, form)
    elseif one_of(MARKS, kind) then
        add_mark(session, kind)
    elseif kind == "gang_zone" then
        add_zone(session)
    elseif kind == "colshape" and one_of(SHAPE_KINDS, form) then
        add_shape(session, form)
    elseif kind == "checkpoint" then
        add_checkpoint(session)
    end
end

-- The preview stands where a click on the row then adds the model; the same one again stays as it is.
function studio.hover(session, args)
    local entry = studio.entry(args.kind, args.model)
    local at = session.preview_at
    if not entry then
        return
    end
    if at and at.model == entry.id and not at.vehicle == not entry.vehicle and not at.pickup == not entry.pickup then
        return
    end
    preview_now(session, entry)
end

-- A change of one value of the pose, the rest as it is. The returned setter gives why it was not applied, or nothing.
function studio.pose_set(session, record, change)
    return function(value)
        local before = pose_of(record)
        local after = pose_of(record)
        local why = change(after, value)
        if why then
            return why
        end
        local _, err = apply_pose(session, record, after)
        if err then
            return tostring(err)
        end
        push_undo(session, { kind = "pose", id = record.id, before = before, after = pose_of(record) })
    end
end

-- A change of one of the kind's parameters: `change` sets it on a copy, as the forms do.
function studio.params_set(session, record, change)
    return function(value)
        local before = params_of(record)
        local after = params_of(record)
        local why = change(after, value)
        if why then
            return why
        end
        local ok, err = set_params(session, record, after)
        if not ok then
            return tostring(err)
        end
        push_undo(session, { kind = "params", id = record.id, before = before, after = after })
    end
end

-- What the inspector shows of a record and `set_field` takes, in order: the pose, then the kind's parameters. Each
-- field's `set` gets a value already of its type and in its range.
function studio.fields(session, record)
    local out = {}
    local function add(field)
        out[#out + 1] = field
        return field
    end
    local function number(group, name, label, value, min, max, set, axis)
        return add({
            group = group,
            name = name,
            label = label,
            type = "number",
            value = round(value),
            min = min,
            max = max,
            axis = axis,
            set = set,
        })
    end
    local function pose(change)
        return studio.pose_set(session, record, change)
    end
    local function param(change)
        return studio.params_set(session, record, function(after, value)
            change(after, value)
        end)
    end

    if record.gang_zone then
        for _, corner in ipairs({
            { "min_x", "West X", "min", 1 },
            { "min_y", "South Y", "min", 2 },
            { "max_x", "East X", "max", 1 },
            { "max_y", "North Y", "max", 2 },
        }) do
            local name, label, side, index = corner[1], corner[2], corner[3], corner[4]
            number(
                "Corners",
                name,
                label,
                record[side][index],
                -WORLD_EXTENT,
                WORLD_EXTENT,
                pose(function(after, value)
                    after[side][index] = value
                    if not (after.min[1] < after.max[1] and after.min[2] < after.max[2]) then
                        return "west must be below east and south below north"
                    end
                end)
            )
        end
    elseif record.colshape then
        local form = record.form
        for _, key in ipairs(SHAPE_KEYS[form.kind]) do
            local sized = key == "radius" or key == "height"
            local low = sized and 0.1 or key:sub(-1) == "z" and WORLD_MIN_Z or -WORLD_EXTENT
            local high = sized and MAX_SHAPE_SIZE or key:sub(-1) == "z" and WORLD_MAX_Z or WORLD_EXTENT
            local label = form.kind == "cylinder" and key == "z" and "Base Z" or SHAPE_LABELS[key]
            number(
                "Shape: " .. form.kind,
                key,
                label,
                form[key],
                low,
                high,
                pose(function(after, value)
                    after.form[key] = value
                end)
            )
        end
    else
        local reach = record.parent and MAX_ATTACH_OFFSET or record.pickup and PICKUP_EXTENT or WORLD_EXTENT
        local low_z = record.parent and -MAX_ATTACH_OFFSET or WORLD_MIN_Z
        local high_z = record.parent and MAX_ATTACH_OFFSET or WORLD_MAX_Z
        local group = record.parent and ("Position, relative to " .. record.parent) or "Position"
        for i, axis in ipairs({ "x", "y", "z" }) do
            number(
                group,
                axis,
                axis:upper(),
                record.pos[i],
                i == 3 and low_z or -reach,
                i == 3 and high_z or reach,
                pose(function(after, value)
                    after.pos[i] = value
                end),
                axis
            )
        end
        -- A pickup, a mark and a checkpoint have no turn; a point has its heading only.
        if not (record.pickup or record.mark or record.checkpoint) then
            for i, axis in ipairs({ "x", "y", "z" }) do
                if not record.point or i == 3 then
                    local label = record.vehicle and ({ "Pitch", "Roll", "Heading" })[i]
                        or record.point and "Heading"
                        or axis:upper()
                    number(
                        "Rotation",
                        "r" .. axis,
                        label,
                        record.rot[i],
                        -3600,
                        3600,
                        pose(function(after, value)
                            after.rot[i] = value
                        end),
                            -- A lone heading is a row under its own name, not a cell of an axis triple.
                        not record.point and axis or nil
                    )
                end
            end
        end
    end

    local kind = kind_of(record)
    local group = studio.TITLES[kind]
    local function whole(name, label, value, max, change)
        local field = number(group, name, label, value, 0, max, param(change))
        field.int = true
    end
    local function choice(name, label, options, value, change)
        add({
            group = group,
            name = name,
            label = label,
            type = "select",
            options = options,
            value = value,
            set = param(change),
        })
    end
    local function flag(name, label, value, change)
        add({ group = group, name = name, label = label, type = "flag", value = value == true, set = param(change) })
    end
    local function text(name, label, value, max_len, set)
        add({ group = group, name = name, label = label, type = "text", value = value, max_len = max_len, set = set })
    end
    local function color(name, label, value, empty)
        add({
            group = group,
            name = name,
            label = label,
            type = "color",
            value = color_text(value),
            max_len = 6,
            set = param(function(after, picked)
                after[name] = picked or empty
            end),
        })
    end

    if kind == "vehicle" then
        whole("color1", "Color 1", record.colors[1], MAX_VEHICLE_COLOR, function(after, value)
            after.colors = { value, after.colors[2] }
        end)
        whole("color2", "Color 2", record.colors[2], MAX_VEHICLE_COLOR, function(after, value)
            after.colors = { after.colors[1], value }
        end)
        choice(
            "paintjob",
            "Paintjob",
            PAINTJOBS,
            record.paintjob and PAINTJOBS[record.paintjob + 2] or PAINTJOBS[1],
            function(after, value)
                local index = index_of(PAINTJOBS, value)
                after.paintjob = index > 1 and index - 2 or nil
            end
        )
        text(
            "components",
            "Parts",
            table.concat(record.components, " "),
            96,
            studio.params_set(session, record, function(after, value)
                after.components = parse_components(value)
                if not after.components then
                    return "parts are ids by spaces, for example 1010 1079"
                end
            end)
        )
        text(
            "plate",
            "Plate",
            record.plate or "",
            8,
            param(function(after, value)
                after.plate = value ~= "" and value or nil
            end)
        )
        flag("locked", "Locked", record.locked, function(after, value)
            after.locked = value
        end)
        choice(
            "siren",
            "Siren",
            SIRENS,
            record.siren == nil and SIRENS[1] or record.siren and SIRENS[2] or SIRENS[3],
            function(after, value)
                after.siren = ({ nil, true, false })[index_of(SIRENS, value)]
            end
        )
        number(
            group,
            "health",
            "Health",
            record.health,
            0,
            MAX_VEHICLE_HEALTH,
            param(function(after, value)
                after.health = value
            end)
        )
        flag("frozen", "Frozen", record.frozen, function(after, value)
            after.frozen = value
        end)
        whole("respawn_delay", "Respawn, s", record.respawn_delay, MAX_RESPAWN_DELAY, function(after, value)
            after.respawn_delay = value
        end)
    elseif kind == "pickup" then
        choice("behavior", "Touch", BEHAVIORS, record.behavior, function(after, value)
            after.behavior = value
            -- A static pickup is never taken, so it never comes back.
            if value == "static" then
                after.respawn_delay = 0
            end
        end)
        local delay = number(
            group,
            "respawn_delay",
            "Respawn, s",
            record.respawn_delay,
            0,
            MAX_RESPAWN_DELAY,
            studio.params_set(session, record, function(after, value)
                if after.behavior == "static" and value ~= 0 then
                    return "a static pickup is never taken: it has no respawn"
                end
                after.respawn_delay = value
            end)
        )
        delay.int = true
        number(
            group,
            "scale",
            "Scale",
            record.scale,
            MIN_PICKUP_SCALE,
            MAX_PICKUP_SCALE,
            param(function(after, value)
                after.scale = value
            end)
        )
        flag("highlight", "Highlight", record.highlight, function(after, value)
            after.highlight = value
        end)
    elseif kind == "label" then
        -- One line: `\n` in it stands for a line break.
        text(
            "text",
            "Text",
            strip_controls((record.text:gsub("\n", "\\n"))),
            MAX_LABEL_TEXT,
            studio.params_set(session, record, function(after, value)
                after.text = (value:gsub("\\n", "\n"))
                if #after.text > MAX_LABEL_TEXT then
                    return "up to " .. MAX_LABEL_TEXT .. " bytes"
                end
            end)
        )
        number(
            group,
            "draw_distance",
            "Seen from, m",
            record.draw_distance,
            0.1,
            MAX_LABEL_DISTANCE,
            param(function(after, value)
                after.draw_distance = value
            end)
        )
        color("color", "Color", record.color, WHITE)
    elseif kind == "blip" then
        whole("icon", "Radar icon", record.icon, MAX_BLIP_ICON, function(after, value)
            after.icon = value
        end)
        color("color", "Color", record.color, WHITE)
        number(
            group,
            "size",
            "Size",
            record.size,
            MIN_BLIP_SIZE,
            MAX_BLIP_SIZE,
            param(function(after, value)
                after.size = value
            end)
        )
        flag("pulse", "Pulses on the map", record.pulse, function(after, value)
            after.pulse = value
        end)
        flag("short_range", "Radar only nearby", record.short_range, function(after, value)
            after.short_range = value
        end)
        -- 0 is any distance; a distance under 1 is the server's to refuse, which keeps the old one.
        number(
            group,
            "draw_distance",
            "Seen from, m (0 any)",
            record.draw_distance or 0,
            0,
            MAX_BLIP_DISTANCE,
            param(function(after, value)
                after.draw_distance = value ~= 0 and value or nil
            end)
        )
    elseif kind == "marker" then
        choice("icon", "Icon", MARKER_ICONS, record.icon, function(after, value)
            after.icon = value
        end)
        text(
            "text",
            "Text",
            record.text or "",
            MAX_MARKER_TEXT,
            param(function(after, value)
                after.text = value
            end)
        )
        color("color", "Color", record.color, nil)
    elseif kind == "gang_zone" then
        color("color", "Color", record.color, WHITE)
        whole("alpha", "Opacity", record.alpha, MAX_ZONE_ALPHA, function(after, value)
            after.alpha = value
        end)
    elseif kind == "checkpoint" then
        choice("kind", "Kind", CHECKPOINT_KINDS, record.kind, function(after, value)
            after.kind = value
        end)
        number(
            group,
            "radius",
            "Radius, m",
            record.radius,
            MIN_CHECKPOINT_RADIUS,
            MAX_CHECKPOINT_RADIUS,
            param(function(after, value)
                after.radius = value
            end)
        )
        color("color", "Color", record.color, DEFAULT_CHECKPOINT_COLOR)
        text(
            "next",
            "Next",
            record.next or "",
            16,
            studio.params_set(session, record, function(after, value)
                local next = value:match("^%s*(.-)%s*$")
                if next == "" then
                    after.next = nil
                elseif next == record.id or not (session.records[next] and session.records[next].checkpoint) then
                    return "no other checkpoint " .. next .. " in the map"
                else
                    after.next = next
                end
            end)
        )
    end
    return out
end

-- The selected record as the inspector shows it: its fields, and the attributes of what is not an object.
function studio.inspector(session)
    local record = session.selected
    if not record then
        return { id = false }
    end
    local fields = {}
    for i, field in ipairs(studio.fields(session, record)) do
        fields[i] = {
            group = field.group,
            name = field.name,
            label = field.label,
            type = field.type,
            value = field.value,
            min = field.min,
            max = field.max,
            int = field.int,
            axis = field.axis,
            max_len = field.max_len,
            options = field.options,
        }
    end
    ---@type table|false
    local attrs = false
    if kind_of(record) ~= "object" then
        attrs = {}
        for key, value in pairs(record.attrs or {}) do
            attrs[#attrs + 1] = { key, tostring(value) }
        end
        table.sort(attrs, function(a, b)
            return a[1] < b[1]
        end)
    end
    return { id = record.id, kind = kind_of(record), fields = fields, attrs = attrs }
end

-- An edit of the selected record only: the page names it, so an edit made on a page behind the selection is refused.
function studio.target(session, id)
    local record = session.selected
    if record and record.id == id and session.records[id] == record then
        return record
    end
end

-- Why the value was not applied, or nothing.
function studio.set_field(session, args)
    local record = studio.target(session, args.id)
    if not record then
        return "select it first"
    end
    local field
    for _, candidate in ipairs(studio.fields(session, record)) do
        if candidate.name == args.field then
            field = candidate
            break
        end
    end
    if not field then
        return "it has no " .. args.field
    end
    local value
    if field.type == "number" then
        value = args.number
        if type(value) ~= "number" then
            return "a number"
        end
        if field.int then
            value = math.tointeger(value)
            if not value then
                return "a whole number"
            end
        end
        if value < field.min or value > field.max then
            return string.format("from %g to %g", field.min, field.max)
        end
        if value == field.value then
            return nil
        end
    elseif field.type == "flag" then
        value = args.flag
        if type(value) ~= "boolean" then
            return "on or off"
        end
        if value == field.value then
            return nil
        end
    else
        value = args.text
        if type(value) ~= "string" then
            return "a text"
        end
        value = strip_controls(value)
        if field.type == "color" then
            value = value:upper()
        end
        if value == field.value then
            return nil
        end
        if field.type == "select" and not one_of(field.options, value) then
            return "one of " .. table.concat(field.options, ", ")
        end
        if field.max_len and #value > field.max_len then
            return "up to " .. field.max_len .. " bytes"
        end
        if field.type == "color" then
            local valid, color = parse_color(value)
            if not valid then
                return "a color is RRGGBB in hex, for example FF8000"
            end
            value = color
        end
    end
    return field.set(value)
end

-- What reads as a number is a number, as in the form: a mode compares `order` and `team` as numbers.
function studio.set_attr(session, args)
    local record = studio.target(session, args.id)
    if not record or kind_of(record) == "object" then
        return "select something that has attributes"
    end
    if not args.key:match("^[%a_][%w_]*$") then
        return "a name is letters, digits and _, not first a digit"
    end
    local text = strip_controls(args.value):match("^%s*(.-)%s*$")
    if text == "" then
        return "a value"
    end
    local attrs = {}
    local count = 0
    for key, value in pairs(record.attrs or {}) do
        attrs[key] = value
        count = count + 1
    end
    if attrs[args.key] == nil and count >= studio.ATTRS then
        return "at most " .. studio.ATTRS .. " attributes"
    end
    local number = tonumber(text)
    -- `1e999` reads as infinity, which no document holds.
    attrs[args.key] = number and math.abs(number) < math.huge and number or text
    push_undo(session, { kind = "attrs", id = record.id, before = record.attrs, after = attrs })
    record.attrs = attrs
end

function studio.remove_attr(session, args)
    local record = studio.target(session, args.id)
    if not record or not (record.attrs and record.attrs[args.key] ~= nil) then
        return "it has no " .. args.key
    end
    local attrs = {}
    for key, value in pairs(record.attrs) do
        if key ~= args.key then
            attrs[key] = value
        end
    end
    push_undo(session, { kind = "attrs", id = record.id, before = record.attrs, after = attrs })
    record.attrs = attrs
end

-- Showing an interior follows the body's area, not its place: at the camera the body would block the view.
function studio.set_interior(session, interior)
    local player = session.player
    local x, y, z = player:position()
    local ok, err = player:teleport({ x = x, y = y, z = z, interior = interior })
    if not ok then
        return "cannot go there: " .. tostring(err)
    end
    session.interior = interior
end

function studio.ask_end(session)
    if not session.dirty then
        end_session(session)
        return
    end
    show_dialog(session, {
        kind = "message",
        title = "Unsaved changes",
        text = "Save " .. session.map .. " before leaving? The autosave keeps the changes either way.",
        button1 = "Save and exit",
        button2 = "Cancel",
    }, function(_, button)
        if button == 1 and save(session) then
            end_session(session)
        end
    end)
end

function studio.action(session, name, args)
    if not session.started then
        return
    end
    if name == "undo" then
        undo(session)
    elseif name == "redo" then
        redo(session)
    elseif name == "save" then
        save(session)
    elseif name == "end" then
        studio.ask_end(session)
    elseif name == "set_snap" then
        session.grid, session.angle = args.grid, args.angle
        dlmp.update_edit(session.player, { grid = session.grid, angle = session.angle })
    elseif name == "select" then
        local record = session.records[args.id]
        if record then
            select_record(session, record)
        end
    elseif name == "attach_to" then
        local parent = session.records[args.id]
        if session.attaching and parent then
            -- The tool waits for a pick in the world: this one ends it.
            dlmp.update_edit(session.player, { pick_parent = false })
            finish_attach(session, parent)
        end
    elseif name == "tree_page" then
        studio.tree_page(session, args)
    elseif name == "tree_search" then
        studio.tree_search(session, args.text)
    elseif name == "add" then
        studio.add(session, args)
    elseif name == "catalog_hover" then
        studio.hover(session, args)
    elseif name == "catalog_leave" then
        clear_preview(session)
    elseif name == "set_field" then
        return args.field, studio.set_field(session, args)
    elseif name == "set_attr" then
        return "attr:" .. args.key, studio.set_attr(session, args)
    elseif name == "remove_attr" then
        return "attr:" .. args.key, studio.remove_attr(session, args)
    elseif name == "set_interior" then
        return "interior", studio.set_interior(session, args.interior)
    elseif name == "attach_cancel" then
        if session.attaching then
            session.attaching = nil
            dlmp.update_edit(session.player, { pick_parent = false })
        end
    elseif studio.target(session, args.id) then
        if name == "duplicate" then
            duplicate_selected(session)
        elseif name == "delete" then
            delete_selected(session)
        elseif name == "attach_begin" then
            start_attach(session)
        elseif name == "detach" then
            detach_selected(session)
        end
    end
end

-- The answer to an edit, after the snapshots it changed: the page shows the server's value, or why there is none.
function studio.answer(session, field, why)
    session.answers = (session.answers or 0) + 1
    local ok, err = session.view:send("result", { seq = session.answers, field = field, error = why or false })
    if not ok then
        print("editor: the Studio's answer did not go: " .. tostring(err))
    end
end

-- Before the session starts a closed page refuses it; after, the session goes on and F2 brings the page back.
function studio.closed(session, reason)
    session.view = nil
    clear_preview(session)
    local why = studio.CLOSED[reason] or reason
    local player = session.player
    if session.phase ~= "opening" then
        say(player, "the Studio closed: " .. why .. "; F2 opens it again")
        return
    end
    print("editor: no session for " .. player:name() .. ": the Studio closed, " .. why)
    say(player, reason == "unavailable" and "Map Editor needs the full client build" or ("cannot start: " .. why))
    close_session(session)
    player:set_virtual_world(session.previous_world)
end

function studio.open(session)
    local view, err = dlmp.open_view(session.player, {
        entry = "ui/index.html",
        input = "regions",
        actions = studio.ACTIONS,
    }, {
        on_ready = function(ready)
            if session.view == ready and sessions[session.id] == session then
                studio.start(session)
                push_studio(session)
            end
        end,
        on_action = function(from, name, args)
            if session.view == from and sessions[session.id] == session then
                local field, why = studio.action(session, name, args)
                push_studio(session)
                if field and session.view == from then
                    studio.answer(session, field, why)
                end
            end
        end,
        on_close = function(closed, reason)
            if session.view == closed and sessions[session.id] == session then
                studio.closed(session, reason)
            end
        end,
    })
    if not view then
        return nil, err
    end
    session.view = view
    session.sent_state = nil
    session.sent_inspector = nil
    local ok, why = view:send("pickups", studio.pickups())
    if not ok then
        print("editor: the Studio's pickups did not go: " .. tostring(why))
    end
    return true
end

-- Starting a session -----------------------------------------------------------------------------------------------

local function refuse_session(session, why)
    local player = session.player
    print("editor: no session for " .. player:name() .. ": " .. tostring(why))
    say(player, "cannot start: " .. tostring(why))
    close_session(session)
    player:set_virtual_world(session.previous_world)
end

local function start_tool(session, doc)
    local player = session.player
    if doc then
        local loaded, why = load_document(session, doc)
        if not loaded then
            refuse_session(session, why)
            return
        end
    end
    local ok, err = dlmp.begin_edit(player, { grid = session.grid, angle = session.angle })
    if not ok then
        refuse_session(session, err)
        return
    end
    session.phase = "started"
    session.started = true
    session.doc_rev = session.doc_rev + 1
    session.timer = dlmp.set_timer(AUTOSAVE_MS, 0, function()
        autosave(session)
    end)
    session.checkpoint_timer = dlmp.set_timer(CHECKPOINT_REFRESH_MS, 0, function()
        refresh_checkpoints(session, false)
    end)
    refresh_checkpoints(session, false)
    say(player, "hold the right mouse button to fly, click to select, F2 hides the Studio")
end

-- The page is up: the session starts, after the question of a newer autosave if there is one.
function studio.start(session)
    if session.phase ~= "opening" then
        return
    end
    local main, draft = session.main, session.draft
    session.main, session.draft = nil, nil
    if not (draft and not draft.discarded and (not main or (draft.saved_at or 0) >= (main.saved_at or 0))) then
        start_tool(session, main)
        return
    end
    session.phase = "asking"
    local shown, why = show_dialog(session, {
        kind = "message",
        title = "Unsaved work of " .. session.map,
        text = "An autosave of this map is newer than the saved map. Restore it?",
        button1 = "Restore",
        button2 = "Discard",
    }, function(_, button)
        if button == 1 then
            start_tool(session, draft)
            session.dirty = true
        else
            -- Marked rather than left: still newer than the map, it would ask again at every opening.
            retire_draft(session)
            start_tool(session, main)
        end
    end)
    if not shown then
        refuse_session(session, why)
    end
end

local function open_session(player, map)
    if sessions[player:id()] then
        return nil, "already in a session"
    end
    if locks[map] then
        return nil, "the map '" .. map .. "' is open by " .. locks[map]
    end
    if #map > MAX_MAP_NAME or not map:match("^[a-z0-9_-]+$") then
        return nil, "a map's name is a-z, 0-9, - and _, up to " .. MAX_MAP_NAME
    end
    local main, unreadable = dlmp.read_map(map)
    -- A map that is there and cannot be read stays as it is: opened empty, the first save would wipe it.
    if not main then
        for _, name in ipairs(dlmp.list_maps()) do
            if name == map then
                return nil, unreadable
            end
        end
    end
    local session = {
        id = player:id(),
        player = player,
        map = map,
        world = FIRST_WORLD + player:id(),
        previous_world = player:virtual_world(),
        previous_interior = player:interior(),
        interior = player:interior(),
        records = {},
        by_handle = {},
        undo = {},
        redo = {},
        extra = {},
        next_number = 0,
        grid = DEFAULT_GRID,
        angle = DEFAULT_ANGLE,
        dirty = false,
        draft_dirty = false,
        doc_rev = 0,
        -- "opening" while the page loads, "asking" about a newer autosave, then "started".
        phase = "opening",
        main = main,
        draft = dlmp.read_map(map, { autosave = true }),
    }
    local ok, err = player:set_virtual_world(session.world)
    if not ok then
        return nil, err
    end
    sessions[session.id] = session
    locks[map] = player:name()
    local opened, why = studio.open(session)
    if not opened then
        refuse_session(session, why)
        return nil, why
    end
    return true
end

dlmp.add_console_command("editor", function(id, map)
    local player = dlmp.get_player(tonumber(id) or -1)
    if not player or not map then
        print("usage: editor <player id> <map name>; the player must be connected")
        return
    end
    local ok, err = open_session(player, map)
    print(ok and ("editor: " .. player:name() .. " edits " .. map) or ("editor: refused: " .. tostring(err)))
end)

dlmp.add_console_command("editor_end", function(id)
    local session = sessions[tonumber(id) or -1]
    if not session then
        print("usage: editor_end <player id>; that player must be in a session")
        return
    end
    end_session(session)
    print("editor: ended")
end)

-- The session's events ---------------------------------------------------------------------------------------------

dlmp.add_event_handler("entity_select", dlmp.resource_root, function(player, entity, mode)
    local session = sessions[player:id()]
    if not session then
        return
    end
    local record = entity and session.by_handle[tostring(entity)]
    if mode == "parent" then
        if record then
            finish_attach(session, record)
        else
            -- The tool is out of the pick either way: nothing of the map was clicked.
            session.attaching = nil
        end
    else
        local before = session.selected
        session.selected = record
        if (record and record.checkpoint) or (before and before.checkpoint) then
            refresh_checkpoints(session, false)
        end
        -- A click on a spawn point's facing arrow selects the point: the tool's selection goes to the handle.
        if record and tostring(entity) ~= tostring(record.handle) then
            dlmp.update_edit(player, { selected = record.handle })
        end
    end
    push_studio(session)
end)

dlmp.add_event_handler("entity_edit", dlmp.resource_root, function(player, entity, x, y, z, rx, ry, rz)
    local session = sessions[player:id()]
    local record = session and session.by_handle[tostring(entity)]
    if not record or tostring(entity) ~= tostring(record.handle) then
        return
    end
    local before = pose_of(record)
    if record.checkpoint then
        -- Its handle's edit is a sphere: where it is and its radius.
        if not apply_pose(session, record, { pos = { x.x, x.y, x.z }, radius = x.radius }) then
            return
        end
    elseif record.colshape then
        -- A colshape's edit is its form, as create_colshape takes it.
        if not apply_pose(session, record, { form = x }) then
            return
        end
    elseif record.gang_zone then
        -- A zone's edit is its two corners: min_x, min_y, max_x, max_y.
        if not apply_pose(session, record, { min = { x, y }, max = { z, rx } }) then
            return
        end
    else
        apply_pose(session, record, { pos = { x, y, z }, rot = { rx, ry, rz }, parent = record.parent })
    end
    push_undo(session, { kind = "pose", id = record.id, before = before, after = pose_of(record) })
    push_studio(session)
end)

dlmp.add_event_handler("object_move_end", dlmp.resource_root, function(object)
    for _, session in pairs(sessions) do
        if session.preview and tostring(session.preview) == tostring(object) then
            spin_preview(session)
        end
    end
end)

-- Death ends the core's session. The map goes to its draft; the operator hands a new session when the player is back.
dlmp.add_event_handler("edit_end", dlmp.resource_root, function(player)
    local session = sessions[player:id()]
    if session then
        say(player, "the session ended with your death; your work is in the autosave")
        close_session(session)
        player:set_virtual_world(session.previous_world)
    end
end)

dlmp.add_event_handler("player_disconnect", dlmp.root, function(player)
    local session = sessions[player:id()]
    if session then
        close_session(session)
    end
end)

-- The keys: all of them the player can change.
local ACTIONS = {
    editor_menu = { "Editor: show or hide the Studio", "F2" },
    editor_delete = { "Editor: delete", "Delete" },
    editor_duplicate = { "Editor: duplicate", "Ctrl+D" },
    editor_undo = { "Editor: undo", "Ctrl+Z" },
    editor_redo = { "Editor: redo", "Ctrl+Y" },
    editor_save = { "Editor: save", "Ctrl+S" },
    editor_grid = { "Editor: grid 1 / 0.1 / 0.01 m", "Ctrl+G" },
}

dlmp.add_event_handler("resource_start", dlmp.resource_root, function()
    for name, action in pairs(ACTIONS) do
        local ok, err = dlmp.register_action(name, action[1], action[2])
        if not ok then
            print("editor: " .. name .. " has no default key: " .. tostring(err))
            ok, err = dlmp.register_action(name, action[1])
            if not ok then
                print("editor: " .. name .. " is not declared: " .. tostring(err))
            end
        end
    end
end)

dlmp.add_event_handler("player_action", dlmp.root, function(player, name, pressed)
    local session = sessions[player:id()]
    -- Before the start the document is still empty: saving it would wipe the map.
    if not session or not session.started or not pressed then
        return
    end
    if name == "editor_menu" then
        -- A Studio another view took, or one that failed, comes back shown.
        if session.view then
            session.studio_hidden = not session.studio_hidden
        else
            session.studio_hidden = false
            local ok, err = studio.open(session)
            if not ok then
                say(player, "cannot open the Studio: " .. tostring(err))
            end
        end
    elseif name == "editor_delete" then
        delete_selected(session)
    elseif name == "editor_duplicate" then
        duplicate_selected(session)
    elseif name == "editor_undo" then
        undo(session)
    elseif name == "editor_redo" then
        redo(session)
    elseif name == "editor_save" then
        save(session)
    elseif name == "editor_grid" then
        cycle_grid(session)
    end
    push_studio(session)
end)

-- The stop takes the objects and the core's session by itself; the player's place is this resource's to give back.
dlmp.add_event_handler("resource_stop", dlmp.resource_root, function()
    for _, session in pairs(sessions) do
        end_session(session)
    end
end)
