-- The map editor: builds map documents in-game with the public SDK. Not started by default: `resource start map_editor`,
-- then on the server console `editor <player id or name> <map name>` hands one player a session and
-- `editor_end <player id or name>` takes it back. A player with the right map_editor:edit opens a session with
-- `/edit <map name>`; it lasts while the player holds the right.
-- The session's workspace, the Studio, is drawn by the client from what this resource sends (`dlmp.studio_*`).
-- A mode loads what it makes with `dlmp.load_map` after the file is copied to its own `maps/` folder.

local MAX_UNDO = 256
local MAX_MODEL = 0xFFFF -- a model number of the wire
-- Resource models take the numbers from here on (docs/protocol/resources.md §ResourceModels); a map names them by name.
local AUTOSAVE_MS = 60000
local FIRST_WORLD = 1000000 -- out of the way of any mode's worlds: a session's drafts are seen by nobody
local PLAY_WORLD = 2000000 -- and a play of the map, out of the way of the sessions too
local PLAY_STATUS_SLOT = 8 -- the status line that says a play is on and how to end it
-- The status line cannot know the player's keys: it names the chat commands, which work whatever the keys are, and
-- the action prompt shows the key bound to Play while the play begins.
local PLAY_COMMANDS = ": /stop ends it, /restart starts over"
local PLAY_PROMPT_MS = 8000
local DEFAULT_GRID = 1.0
local GRID_STEPS = { 1.0, 0.1, 0.01 } -- the grid key goes down this list and wraps; the Snap form sets any other step
local DEFAULT_ANGLE = 15.0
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
    building_removal = true,
    effect = true,
    scenario = true,
}
local LIMITS = {
    object = 65536,
    point = 512,
    vehicle = 256,
    pickup = 256,
    label = 256,
    blip = 256,
    marker = 256,
    gang_zone = 256,
    colshape = 256,
    checkpoint = 512,
    building_removal = 256,
    effect = 1024,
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
local MAX_VEHICLE_COLOR = 127
local MAX_VEHICLE_HEALTH = 100000
local FULL_VEHICLE_HEALTH = 1000
local MAX_RESPAWN_DELAY = 86400
local PAINTJOBS = { "none", "1", "2", "3" }
local BEHAVIORS = { "collectible", "static" }
local MIN_PICKUP_SCALE = 0.1
local MAX_PICKUP_SCALE = 10
local PICKUP_EXTENT = 4095 -- the client holds a pickup's place in an int16 of 1/8 m
local SIRENS = { "the model's own", "yes", "no" }
local APPEARS = { "at load", "by a rule" }
local MAX_MAP_NAME = 64
local EDIT_RIGHT = "map_editor:edit"
local NAME_LEN = 48 -- bytes of a row's name, an entity's own among them
local WORLD_EXTENT = 6650
local WORLD_MIN_Z = -200
local WORLD_MAX_Z = 4000
local MAX_ATTACH_OFFSET = 1000
local MIN_OBJECT_SCALE = 0.1
local MAX_OBJECT_SCALE = 10
local MAX_MATERIAL_SLOT = 15
local MAX_OBJECT_MODEL = 20000
local MAX_WEAPON = 46
local DEFAULT_REMOVAL_RADIUS = 5
-- A building picked in the world: its origin comes exact, its neighbours of the model stay.
local PICKED_REMOVAL_RADIUS = 1
local MAX_REMOVAL_RADIUS = 1000
local MAX_REMOVAL_ALL_RADIUS = 250 -- without a model every building goes, roads and ground included
local EFFECT_PRESETS = { "smoke", "smoke_small", "flare", "dust", "fountain", "hydrant" }
local EFFECT_HANDLE = 1.0 -- meters, the radius of the sphere an effect is picked by
local SHOWN_EFFECTS = 128 -- what a player sees of them, the nearest

-- Sessions by player id; locks[map name] = the player's name.
local sessions = {}
local locks = {}

-- Sends the Studio what changed. See the Studio's part below.
local push_studio
-- Whether the session may still edit: one the player opened with /edit ends here once the player no longer holds the
-- right.
local holds_right
-- The map's scenario: its rules, variables and timers (scenario.lua).
local logic = require("scenario")

local function round(v)
    return math.floor(v * 10000 + 0.5) / 10000
end

-- A dialog outlives its session: the player can answer one after death or after the map went to someone else. Hiding
-- closes whatever the player has open, so the end of a session hides only the one it left standing.
local function show_dialog(session, spec, callback)
    local ok, err = dlmp.show_dialog(session.player, spec, function(...)
        session.dialog_shown = false
        -- A question asked before a play is not answered during it: "Save and exit" would end the session.
        if
            sessions[session.id] == session
            and not session.playing
            and not session.returning
            and holds_right(session)
        then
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

-- An entity's name as a document holds it. The core does not read the key, so a value of another type or size is no
-- name rather than an error.
local function entity_name(name)
    if type(name) == "string" and #name <= NAME_LEN then
        name = strip_controls(name)
        return name ~= "" and name or nil
    end
end

-- What the player should know: a note in its Studio while one is open, else a chat line. `refused` marks a refusal.
local function say(player, text, refused)
    local session = sessions[player:id()]
    if session and session.started then
        local note = fit(strip_controls(text), 160)
        if dlmp.studio_answer(player, "note", not refused, note) then
            return
        end
    end
    player:send_message("[editor] " .. text)
end

local function kind_of(record)
    return record.gang_zone and "gang_zone"
        or record.colshape and "colshape"
        or record.checkpoint and "checkpoint"
        or record.removal and "building_removal"
        or record.effect and "effect"
        or record.mark
        or record.point and "point"
        or record.vehicle and "vehicle"
        or record.pickup and "pickup"
        or "object"
end

-- The kind the Studio draws the record by: a colshape's names its form.
local function shown_kind(record)
    return record.colshape and ("colshape_" .. record.form.kind) or kind_of(record)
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
    building_removal = "w",
    effect = "e",
}

local function has_room(session, kind)
    local count = 0
    for _, record in pairs(session.records) do
        if kind_of(record) == kind then
            count = count + 1
        end
    end
    if count >= LIMITS[kind] then
        return false
    end
    return true
end

-- An id no entity of the map has, the sections the editor keeps as they are included.
local function next_id(session, prefix)
    local id
    repeat
        session.next_number = session.next_number + 1
        id = prefix .. session.next_number
    until not session.records[id] and not session.extra_ids[id] and not logic.has_id(session, id)
    return id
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
    return dlmp.create_objective_marker(spec)
end

local DESTROY_MARK = { label = dlmp.destroy_label, blip = dlmp.destroy_blip, marker = dlmp.destroy_objective_marker }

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

-- The number an object of `model` is created with: the game's model itself, or the running resource model it names.
local function model_number(model)
    if type(model) ~= "string" then
        return model
    end
    local resource, name = model:match("^([%w_-]+)/([%w_-]+)$")
    return resource and dlmp.get_model(name, resource) or nil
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

local function removal_tag(record)
    return record.model and ("removes " .. record.model) or "removes every building"
end

-- A removal's handle is the sphere its buildings go in, outlined to the player alone; in the session's world they are
-- gone at once.
local function place_removal(session, record)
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
    local removed, refused = dlmp.remove_buildings({
        model = record.model,
        x = record.pos[1],
        y = record.pos[2],
        z = record.pos[3],
        radius = record.radius,
        virtual_world = session.world,
        interior = record.interior,
    })
    if not removed then
        dlmp.destroy_colshape(shape)
        return nil, refused
    end
    record.handle = shape
    record.removed = removed
    session.by_handle[tostring(shape)] = record
    record.label = dlmp.create_label({
        text = removal_tag(record),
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

local function play_effect(session, record, pos)
    return dlmp.create_effect({
        effect = record.preset,
        x = pos[1],
        y = pos[2],
        z = pos[3],
        virtual_world = session.world,
        interior = record.interior,
    })
end

-- An effect plays in the session's world; its handle is a small sphere outlined to the player alone.
local function place_effect(session, record)
    local shape, err = dlmp.create_colshape({
        kind = "sphere",
        x = record.pos[1],
        y = record.pos[2],
        z = record.pos[3],
        radius = EFFECT_HANDLE,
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
    local played, refused = play_effect(session, record, record.pos)
    if not played then
        dlmp.destroy_colshape(shape)
        return nil, refused
    end
    record.handle = shape
    record.played = played
    session.by_handle[tostring(shape)] = record
    record.label = dlmp.create_label({
        text = record.preset,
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

local function place_record(session, record)
    if record.effect then
        return place_effect(session, record)
    end
    if record.removal then
        return place_removal(session, record)
    end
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
    local model = (record.point or record.mark) and POINT_MODEL or model_number(record.model)
    if not model then
        return nil, "model " .. tostring(record.model) .. " of a resource that is not running"
    end
    local spec = {
        model = model,
        x = record.pos[1],
        y = record.pos[2],
        z = record.pos[3],
        rx = record.rot[1],
        ry = record.rot[2],
        rz = record.rot[3],
        stream_distance = record.stream_distance,
        scale = not (record.point or record.mark) and record.scale or nil,
        collision = record.collision,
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
    for _, look in ipairs(record.materials or {}) do
        local ok, why =
            handle:set_material(look.slot, { color = look.color, model = look.model, model_slot = look.model_slot })
        if not ok then
            dlmp.destroy_object(handle)
            return nil, why
        end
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
        elseif record.colshape or record.checkpoint or record.removal or record.effect then
            dlmp.destroy_colshape(record.handle)
        else
            dlmp.destroy_object(record.handle)
        end
        record.handle = nil
    end
    drop_native(record)
    if record.removed then
        dlmp.restore_buildings(record.removed)
        record.removed = nil
    end
    if record.played then
        dlmp.destroy_effect(record.played)
        record.played = nil
    end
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
        if
            k ~= "handle"
            and k ~= "label"
            and k ~= "shown"
            and k ~= "native"
            and k ~= "facing"
            and k ~= "removed"
            and k ~= "played"
        then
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
    if record.checkpoint or record.removal or record.effect then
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

-- All or nothing: a member the server refuses takes back the ones placed before it.
local function restore_tree(session, snapshot)
    for _, saved in ipairs(snapshot) do
        local ok, err = add_record(session, copy_record(saved))
        if not ok then
            local root = session.records[snapshot[1].id]
            if root then
                remove_tree(session, root)
            end
            return nil, err
        end
    end
    return true
end

local function select_record(session, record)
    session.group = nil
    local before = session.selected
    session.selected = record
    if record then
        session.logic_selected = nil
    end
    if (record and record.checkpoint) or (before and before.checkpoint) then
        refresh_checkpoints(session, false)
    end
    local result, err = dlmp.update_edit(session.player, { selected = record and record.handle or false })
    if not result then
        say(session.player, "cannot select: " .. tostring(err), true)
    end
end

-- A zone's pose is its two corners, a colshape's its form; one the server refuses leaves it as it was.
local function apply_pose(session, record, pose)
    if record.effect then
        -- An effect has no size: its sphere stays as it is, the effect plays again at the new place. The old one goes
        -- first: at the resource's or the server's limit of effects there is no room for both.
        local function sphere_at(pos)
            return record.handle:set_form({
                kind = "sphere",
                x = pos[1],
                y = pos[2],
                z = pos[3],
                radius = EFFECT_HANDLE,
            })
        end
        local ok, why = sphere_at(pose.pos)
        if not ok then
            return nil, why
        end
        dlmp.destroy_effect(record.played)
        local played, err = play_effect(session, record, pose.pos)
        if not played then
            sphere_at(record.pos)
            record.played = play_effect(session, record, record.pos)
            return nil, err
        end
        record.played = played
        record.pos = { pose.pos[1], pose.pos[2], pose.pos[3] }
        if record.label then
            record.label:set_position(pose.pos[1], pose.pos[2], pose.pos[3] + 1.0)
        end
        return true
    end
    if record.removal then
        local high = record.model and MAX_REMOVAL_RADIUS or MAX_REMOVAL_ALL_RADIUS
        local moved = { removal = true, model = record.model, pos = pose.pos, radius = math.min(high, pose.radius) }
        moved.interior = record.interior
        local removed, err = dlmp.remove_buildings({
            model = moved.model,
            x = moved.pos[1],
            y = moved.pos[2],
            z = moved.pos[3],
            radius = moved.radius,
            virtual_world = session.world,
            interior = moved.interior,
        })
        if not removed then
            return nil, err
        end
        local ok, why = record.handle:set_form({
            kind = "sphere",
            x = moved.pos[1],
            y = moved.pos[2],
            z = moved.pos[3],
            radius = moved.radius,
        })
        if not ok then
            dlmp.restore_buildings(removed)
            return nil, why
        end
        dlmp.restore_buildings(record.removed)
        record.removed = removed
        record.pos = { moved.pos[1], moved.pos[2], moved.pos[3] }
        record.radius = moved.radius
        if record.label then
            record.label:set_position(moved.pos[1], moved.pos[2], moved.pos[3] + 1.0)
        end
        return true
    end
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
    if record.effect then
        return { pos = { record.pos[1], record.pos[2], record.pos[3] }, radius = EFFECT_HANDLE }
    end
    if record.checkpoint or record.removal then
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

-- What `Map:spawn` makes again: an object that neither hangs nor carries, a vehicle or a pickup.
local function spawnable(session, record)
    local kind = kind_of(record)
    if kind == "object" then
        return record.parent == nil and #children_of(session, record.id) == 0
    end
    return kind == "vehicle" or kind == "pickup"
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
    building_removal = { "model", "radius" },
    effect = { "preset" },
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
    -- A zone takes its look in place: it keeps its id, which the zone map's selection names.
    if record.gang_zone and record.handle then
        local ok, err = record.handle:set_color(params.color, params.alpha)
        if ok then
            for _, key in ipairs(keys) do
                record[key] = params[key]
            end
        end
        return ok, err
    end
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
    -- A step of a group goes into the group's step.
    if session.collecting then
        session.collecting[#session.collecting + 1] = step
        return
    end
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

local function look_of(record)
    return { scale = record.scale or 1, collision = record.collision ~= false, materials = record.materials or {} }
end

local function slot_look(materials, slot)
    for _, look in ipairs(materials) do
        if look.slot == slot then
            return look
        end
    end
end

-- The object's size, collision and slots as `look` says, on its copy in place: what hangs on it stays. One the server
-- refuses leaves the rest as it was set.
local function apply_look(record, look)
    local handle = record.handle
    if not handle then
        return nil, "it is not in the world"
    end
    if (record.scale or 1) ~= look.scale then
        local ok, err = handle:set_scale(look.scale)
        if not ok then
            return nil, err
        end
        record.scale = look.scale ~= 1 and look.scale or nil
    end
    if (record.collision ~= false) ~= look.collision then
        local ok, err = handle:set_collision(look.collision)
        if not ok then
            return nil, err
        end
        -- Kept only when off: on is the default.
        if look.collision then
            record.collision = nil
        else
            record.collision = false
        end
    end
    local before = record.materials or {}
    for slot = 0, MAX_MATERIAL_SLOT do
        local was, now = slot_look(before, slot), slot_look(look.materials, slot)
        if was ~= now then
            local ok, err = handle:set_material(
                slot,
                now and { color = now.color, model = now.model, model_slot = now.model_slot } or nil
            )
            if not ok then
                return nil, err
            end
        end
    end
    record.materials = #look.materials > 0 and look.materials or nil
    return true
end

-- A new model goes on a new copy of the entity and of what hangs on it: the server sets no object's model in place. The
-- entity and what hangs on it must be able to come back as they are, so a tree with a resource model whose resource
-- stopped is not touched.
local function swap_model(session, record, model)
    local function placeable(member)
        return member.model == nil or model_number(member.model) ~= nil
    end
    -- What it hangs on as well: the new copy is attached to the parent's object.
    local above = record.parent and session.records[record.parent]
    while above do
        if not placeable(above) then
            return nil, above.id .. ": its model " .. tostring(above.model) .. " is of a resource that is not running"
        end
        above = above.parent and session.records[above.parent]
    end
    for _, member in ipairs(subtree(session, record)) do
        if not placeable(member) then
            return nil, member.id .. ": its model " .. tostring(member.model) .. " is of a resource that is not running"
        end
    end
    local snapshot = {}
    for _, member in ipairs(subtree(session, record)) do
        snapshot[#snapshot + 1] = copy_record(member)
    end
    local selected = session.selected == record
    local before = snapshot[1].model
    remove_tree(session, record)
    snapshot[1].model = model
    local ok, err = restore_tree(session, snapshot)
    if not ok then
        snapshot[1].model = before
        restore_tree(session, snapshot)
    end
    if selected then
        select_record(session, session.records[snapshot[1].id])
    end
    return ok, err
end

-- Takes a step back or forth. Why the server refused it, or nil: a refused step changed nothing it could not undo.
local function run_step(session, step, direction)
    local side = direction == "undo" and "before" or "after"
    local record = step.id and session.records[step.id]
    ---@type boolean|nil
    local ok = true
    ---@type string|nil
    local err = nil
    if step.kind == "look" then
        if record then
            ok, err = apply_look(record, step[side])
        end
    elseif step.kind == "model" then
        if record then
            ok, err = swap_model(session, record, step[side])
        end
    elseif step.kind == "pose" then
        if record then
            -- An object, a vehicle, a pickup or a point moves without an answer.
            local moved, why = apply_pose(session, record, step[side])
            ok, err = moved or why == nil, why
        end
    elseif step.kind == "attrs" then
        if record then
            record.attrs = step[side]
        end
    elseif step.kind == "spawn" then
        if record then
            record.spawn = step[side]
        end
    elseif step.kind == "name" then
        if record then
            record.name = step[side]
        end
    elseif step.kind == "params" then
        if record then
            ok, err = set_params(session, record, step[side])
        end
    elseif step.kind == "logic" then
        logic.apply(session, step, direction)
    elseif step.kind == "group" then
        -- All of its steps or none: those already run go back when one fails.
        local steps = step.steps
        local first, last, by = 1, #steps, 1
        if direction == "undo" then
            first, last, by = #steps, 1, -1
        end
        local back = direction == "undo" and "redo" or "undo"
        for i = first, last, by do
            local why = run_step(session, steps[i], direction)
            if why then
                for j = i - by, first, -by do
                    run_step(session, steps[j], back)
                end
                ok, err = false, why
                break
            end
        end
    elseif (step.kind == "add") == (direction == "redo") then
        ok, err = restore_tree(session, step.snapshot)
        if ok then
            select_record(session, session.records[step.snapshot[1].id])
        end
    else
        local root = session.records[step.snapshot[1].id]
        if root then
            if session.selected == root then
                select_record(session, nil)
            end
            remove_tree(session, root)
        end
    end
    if not ok then
        return err or "the server refused it"
    end
    session.dirty = true
    session.draft_dirty = true
    session.doc_rev = session.doc_rev + 1
    if touches_checkpoint(session, step) then
        refresh_checkpoints(session, true)
    end
end

-- The steps a group edit collected go back, and the map's saved state and revision with them: a refused edit, or one
-- the script's time limit cut off, leaves the map as it was.
local function roll_back_collected(session)
    local open = session.collecting
    if not open then
        return
    end
    session.collecting = nil
    for i = #open, 1, -1 do
        run_step(session, open[i], "undo")
    end
    session.dirty, session.draft_dirty, session.doc_rev = open.dirty, open.draft_dirty, open.rev
end

-- A step the server refuses stays where it was, and the player is told why.
local function undo(session)
    local step = table.remove(session.undo)
    if not step then
        return
    end
    local why = run_step(session, step, "undo")
    if why then
        session.undo[#session.undo + 1] = step
        say(session.player, "cannot undo: " .. tostring(why), true)
        return
    end
    session.redo[#session.redo + 1] = step
end

local function redo(session)
    local step = table.remove(session.redo)
    if not step then
        return
    end
    local why = run_step(session, step, "redo")
    if why then
        session.redo[#session.redo + 1] = step
        say(session.player, "cannot redo: " .. tostring(why), true)
        return
    end
    session.undo[#session.undo + 1] = step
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
    -- A rule that names what goes stays in the map, off until its author picks another.
    local users = {}
    for _, member in ipairs(snapshot) do
        for _, id in ipairs(logic.used_by(session, member.id)) do
            users[#users + 1] = id
        end
    end
    select_record(session, nil)
    remove_tree(session, record)
    push_undo(session, { kind = "remove", snapshot = snapshot })
    if #users > 0 then
        say(
            session.player,
            "rules " .. table.concat(users, ", ") .. " named " .. record.id .. " and are off now; Undo brings it back",
            true
        )
    end
end

local function duplicate_selected(session)
    local source = session.selected
    if not source then
        return
    end
    if not has_room(session, kind_of(source)) then
        say(
            session.player,
            "the map is at its limit of " .. LIMITS[kind_of(source)] .. " " .. kind_of(source) .. "s",
            true
        )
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
        say(session.player, "cannot duplicate: " .. tostring(err), true)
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
    local removals, effects = {}, {}
    for _, record in pairs(session.records) do
        local pos = record.pos and { round(record.pos[1]), round(record.pos[2]), round(record.pos[3]) }
        if record.effect then
            effects[#effects + 1] = {
                id = record.id,
                preset = record.preset,
                pos = pos,
                interior = record.interior,
                attrs = record.attrs,
                name = record.name,
            }
        elseif record.removal then
            removals[#removals + 1] = {
                id = record.id,
                model = record.model,
                pos = pos,
                radius = round(record.radius),
                interior = record.interior,
                attrs = record.attrs,
                name = record.name,
            }
        elseif record.checkpoint then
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
                name = record.name,
            }
        elseif record.colshape then
            local f = record.form
            local entry =
                { id = record.id, kind = f.kind, interior = record.interior, attrs = record.attrs, name = record.name }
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
                name = record.name,
            }
        elseif record.mark then
            local entry =
                { id = record.id, pos = pos, interior = record.interior, attrs = record.attrs, name = record.name }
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
                spawn = record.spawn,
                attrs = record.attrs,
                name = record.name,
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
                spawn = record.spawn,
                attrs = record.attrs,
                name = record.name,
            }
        elseif record.point then
            points[#points + 1] = {
                id = record.id,
                kind = record.kind,
                pos = pos,
                heading = round(record.rot[3]),
                interior = record.interior,
                attrs = record.attrs,
                name = record.name,
            }
        else
            local entry = {
                id = record.id,
                model = record.model,
                pos = pos,
                rot = { round(record.rot[1]), round(record.rot[2]), round(record.rot[3]) },
                stream_distance = record.stream_distance,
                scale = record.scale and record.scale ~= 1 and round(record.scale) or nil,
                materials = record.materials and #record.materials > 0 and record.materials or nil,
                spawn = record.spawn,
                name = record.name,
            }
            if record.collision == false then
                entry.collision = false
            end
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
    if #removals > 0 then
        table.sort(removals, by_id)
        doc.building_removal = removals
    end
    if #effects > 0 then
        table.sort(effects, by_id)
        doc.effect = effects
    end
    doc.scenario = logic.section(session)
    return doc
end

-- The number an id ends in. A longer tail than 9 digits would come back as a float that +1 no longer moves, and the
-- generated ids never reach it: it counts as none.
local function number_of(id)
    local digits = id:match("(%d+)$")
    return digits and #digits <= 9 and tonumber(digits) or 0
end

-- The Scene list's order of two records: by the number their ids end in, then by id.
local function in_order(a, b)
    local na, nb = number_of(a.id), number_of(b.id)
    if na ~= nb then
        return na < nb
    end
    return a.id < b.id
end

-- Fills the session from a document, parents ahead of children. All or nothing: a later save would drop what is left out.
local function load_document(session, doc)
    session.extra = {}
    session.extra_ids = {}
    for key, value in pairs(doc) do
        if not KNOWN_SECTIONS[key] then
            session.extra[key] = value
            -- Ids are one namespace across a map: a new entity's id must miss those of the sections kept as they are.
            if type(value) == "table" then
                for _, entry in ipairs(value) do
                    if type(entry) == "table" and type(entry.id) == "string" then
                        session.extra_ids[entry.id] = true
                        session.next_number = math.max(session.next_number, number_of(entry.id))
                    end
                end
            end
        end
    end
    logic.load(session, doc.scenario)
    for _, rule in ipairs(session.scenario.rules) do
        session.next_number = math.max(session.next_number, number_of(rule.id))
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
            scale = entry.scale,
            materials = entry.materials,
            collision = entry.collision,
            spawn = entry.spawn,
            name = entity_name(entry.name),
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
            spawn = entry.spawn,
            attrs = entry.attrs,
            name = entity_name(entry.name),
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
            spawn = entry.spawn,
            attrs = entry.attrs,
            name = entity_name(entry.name),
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
                name = entity_name(entry.name),
            }
            for key, value in pairs(MARK_DEFAULTS[mark]) do
                record[key] = value
            end
            for _, key in ipairs(PARAMS[mark]) do
                if entry[key] ~= nil then
                    record[key] = entry[key]
                end
            end
            -- The file may hold what `create_objective_marker` drops; the record keeps what is shown.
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
            name = entity_name(entry.name),
        }
    end
    for _, entry in ipairs(doc.effect or {}) do
        pending[#pending + 1] = {
            id = entry.id,
            effect = true,
            preset = entry.preset,
            pos = entry.pos,
            interior = entry.interior or 0,
            attrs = entry.attrs,
            name = entity_name(entry.name),
        }
    end
    for _, entry in ipairs(doc.building_removal or {}) do
        pending[#pending + 1] = {
            id = entry.id,
            removal = true,
            model = entry.model,
            pos = entry.pos,
            radius = entry.radius,
            interior = entry.interior or 0,
            attrs = entry.attrs,
            name = entity_name(entry.name),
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
            name = entity_name(entry.name),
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
            name = entity_name(entry.name),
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
            name = entity_name(entry.name),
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
        say(session.player, "the old autosave stays and may be offered again: " .. tostring(err), true)
    end
end

local function save(session)
    -- The file holds it all already: a write per request would only hold the server's step.
    if not session.dirty and session.on_disk then
        say(session.player, session.map .. " has no unsaved changes")
        return true
    end
    local ok, err = dlmp.save_map(session.map, document_of(session))
    if not ok then
        say(session.player, "NOT saved: " .. tostring(err), true)
        return false
    end
    session.dirty = false
    session.draft_dirty = false
    session.on_disk = true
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
        say(session.player, "autosave failed: " .. tostring(err), true)
    end
end

-- What the selected rule puts on bones, worn by the author ------------------------------------------------------------

local function clear_preview(session)
    for _, object in ipairs(session.worn) do
        dlmp.destroy_object(object)
    end
    session.worn, session.worn_key = {}, nil
end

-- Playing ----------------------------------------------------------------------------------------------------------

-- What the author carries into a play and where the body stood: given back when the play stops, so a play moves the
-- body nowhere the session did not.
local function kit_of(player)
    local armed = player:armed()
    local x, y, z = player:position()
    local kit = {
        pos = { x, y, z },
        health = player:health(),
        armor = player:armor(),
        armed = armed and armed.weapon,
        weapons = {},
    }
    for weapon = 1, MAX_WEAPON do
        kit.weapons[#kit.weapons + 1] = player:weapon(weapon)
    end
    return kit
end

local function give_kit(player, kit)
    player:clear_weapons()
    for _, entry in ipairs(kit.weapons) do
        player:give_weapon(entry.weapon, entry.total)
        player:set_ammo(entry.weapon, entry.total, entry.clip)
    end
    player:set_armed_weapon(kit.armed or 0)
    if kit.health then
        player:set_health(kit.health)
    end
    if kit.armor then
        player:set_armor(kit.armor)
    end
end

-- Ending a session -------------------------------------------------------------------------------------------------

-- The play's prompt goes, if it is still the one on the screen: a mode may have shown its own since.
local function hide_play_prompt(session, play)
    if play.prompt then
        play.prompt:cancel()
        play.prompt = nil
        dlmp.hide_action_prompt(session.player, "editor_play")
    end
end

-- Everything goes: the map stays in its file and the draft. The player may be gone already.
local function close_session(session)
    autosave(session)
    if session.playing then
        if session.playing.map then
            session.playing.map:unload()
        end
        hide_play_prompt(session, session.playing)
        session.playing = nil
        dlmp.clear_status_line(session.player, PLAY_STATUS_SLOT)
    end
    clear_preview(session)
    if session.dialog_shown then
        dlmp.hide_dialog(session.player)
    end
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
        if record.removed then
            dlmp.restore_buildings(record.removed)
        end
        if record.played then
            dlmp.destroy_effect(record.played)
        end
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
        elseif record.handle and (record.colshape or record.checkpoint or record.removal or record.effect) then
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
    local kit = session.playing and session.playing.kit or session.returning
    close_session(session)
    dlmp.end_edit(player)
    if kit and player:is_alive() then
        give_kit(player, kit)
    end
    player:set_virtual_world(session.previous_world)
    if session.previous_interior ~= player:interior() then
        local x, y, z = player:position()
        player:teleport({ x = x, y = y, z = z, interior = session.previous_interior })
    end
end

holds_right = function(session)
    local player = session.player
    if not session.by_right or player:has_right(EDIT_RIGHT) then
        return true
    end
    end_session(session)
    player:send_message("[editor] the session ended: editing maps needs the right " .. EDIT_RIGHT)
    return false
end

-- Adding ----------------------------------------------------------------------------------------------------------

local function one_of(list, value)
    for _, item in ipairs(list) do
        if item == value then
            return true
        end
    end
    return false
end

local function on_grid(session, v)
    local step = session.grid > 0 and session.grid or 1.0
    return math.floor(v / step + 0.5) * step
end

-- The model a library key names. The core checks only the key's letters: a number past what a model field holds would
-- raise in the call that creates the entity instead of refusing, halfway through the action.
local function catalog_model(name)
    local model = math.tointeger(tonumber(name))
    return model and model >= 1 and model <= MAX_MODEL and model or nil
end

-- A model of the game a `game` key names: a resource model's number is valid for its run only, so a map never holds it.
local function game_model(name)
    local model = catalog_model(name)
    return model and not dlmp.get_model_name(model) and model or nil
end

-- A resource model as a map names it, "resource/model", while that resource runs; nil otherwise.
local function resource_model(name)
    local resource, model = tostring(name):match("^([%w_-]+)/([%w_-]+)$")
    return resource and dlmp.get_model(model, resource) and name or nil
end

-- What a library entry makes at the pose the player proposed: the core checked the pose, and the server checks the
-- model when it creates the entity. Nil for an entry this editor does not make. See docs/protocol/editor.md §The Studio.
local function record_for(session, key, pos, rot)
    local source, name = key:match("^(%a+):(.+)$")
    local model = catalog_model(name)
    if source == "game" and game_model(name) then
        return { model = model, pos = pos, rot = rot }
    elseif source == "model" and resource_model(name) then
        return { model = name, pos = pos, rot = rot }
    elseif source == "vehicle" and model then
        return {
            vehicle = true,
            model = model,
            pos = pos,
            rot = { 0, 0, round(rot[3]) },
            colors = { 0, 0 },
            components = {},
            locked = false,
            health = FULL_VEHICLE_HEALTH,
            frozen = false,
            respawn_delay = 0,
        }
    elseif source == "pickup" and model then
        return {
            pickup = true,
            model = model,
            pos = pos,
            rot = { 0, 0, 0 },
            behavior = "collectible",
            respawn_delay = 0,
            scale = 1,
            highlight = true,
        }
    elseif source == "effect" then
        return one_of(EFFECT_PRESETS, name) and { effect = true, preset = name, pos = pos } or nil
    elseif source == "building" and model then
        -- The building the player picked in the world, at its origin: the removal of that model there alone.
        return { removal = true, model = model, pos = pos, radius = PICKED_REMOVAL_RADIUS }
    elseif source ~= "logic" then
        return nil
    end
    local point = name:match("^point%.(.+)$")
    local shape = name:match("^colshape%.(.+)$")
    if point and one_of(POINT_KINDS, point) then
        return { point = true, kind = point, pos = pos, rot = { 0, 0, round(rot[3]) } }
    elseif one_of(MARKS, name) then
        local record = { mark = name, pos = pos, rot = { 0, 0, 0 } }
        for k, v in pairs(MARK_DEFAULTS[name]) do
            record[k] = v
        end
        return record
    elseif name == "gang_zone" then
        -- Its corners on every step of the zone map's grid: the map (the M key) shows where it is.
        local step = ZONE_SIZE / 2
        local x, y = math.floor(pos[1] / step + 0.5) * step, math.floor(pos[2] / step + 0.5) * step
        return {
            gang_zone = true,
            min = { x - step, y - step },
            max = { x + step, y + step },
            color = WHITE,
            alpha = DEFAULT_ZONE_ALPHA,
        }
    elseif name == "building_removal" then
        return { removal = true, pos = pos, radius = DEFAULT_REMOVAL_RADIUS }
    elseif name == "checkpoint" then
        return {
            checkpoint = true,
            pos = { on_grid(session, pos[1]), on_grid(session, pos[2]), on_grid(session, pos[3]) },
            kind = "normal",
            radius = DEFAULT_CHECKPOINT_RADIUS,
            color = DEFAULT_CHECKPOINT_COLOR,
        }
    elseif shape and one_of(SHAPE_KINDS, shape) then
        local x, y, z = on_grid(session, pos[1]), on_grid(session, pos[2]), on_grid(session, pos[3])
        local half = SHAPE_SIZE / 2
        local form
        if shape == "box" then
            form = {
                kind = "box",
                min_x = x - half,
                min_y = y - half,
                min_z = z - half,
                max_x = x + half,
                max_y = y + half,
                max_z = z + half,
            }
        elseif shape == "sphere" then
            form = { kind = "sphere", x = x, y = y, z = z, radius = half }
        else
            form = { kind = "cylinder", x = x, y = y, z = z - half, radius = half, height = SHAPE_SIZE }
        end
        return { colshape = true, form = form }
    end
    return nil
end

-- A new record goes into the map as one step of the undo and becomes the selection. Why it did not, or nil.
local function add_new(session, record)
    local kind = kind_of(record)
    if not has_room(session, kind) then
        return "the map is at its limit of " .. LIMITS[kind] .. " " .. kind .. "s"
    end
    record.id = next_id(session, ID_PREFIX[kind])
    record.interior = session.interior
    local ok, err = add_record(session, record)
    if not ok then
        return "cannot add: " .. tostring(err)
    end
    push_undo(session, { kind = "add", snapshot = { copy_record(record) } })
    select_record(session, record)
    return nil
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
        say(session.player, "select the object to attach first", true)
        return
    end
    if kind_of(session.selected) ~= "object" then
        say(session.player, "only an object can be attached", true)
        return
    end
    session.attaching = session.selected
    dlmp.update_edit(session.player, { pick = true })
    say(session.player, "click the new parent")
end

-- An object carries the one attached unless it is that one or hangs on it. One that waits for `Map:spawn` neither
-- hangs nor carries: the map format refuses both.
local function can_carry(session, parent, record)
    if kind_of(parent) ~= "object" or parent.spawn == false or record.spawn == false then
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
        say(session.player, "only an object can carry an object", true)
        return
    end
    if parent.spawn == false or record.spawn == false then
        say(session.player, "an object that waits for Map:spawn cannot hang on another or carry one", true)
        return
    end
    if not can_carry(session, parent, record) then
        say(session.player, "an object cannot hang on itself or on what hangs on it", true)
        return
    end
    local before = pose_of(record)
    local ok, err = record.handle:attach_in_place(parent.handle)
    if not ok then
        say(session.player, "cannot attach: " .. tostring(err), true)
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
        say(session.player, "the selection is not attached", true)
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

-- The client draws the session's workspace from what this part sends (`dlmp.studio_state`, `studio_rows`,
-- `studio_form`) and proposes the player's actions back (`studio_action`): each is checked here against the session.
-- One table holds this part: the main chunk is at Lua's limit of 200 locals.
local studio = {
    -- The scene list's groups, in its order.
    KINDS = {
        "object",
        "vehicle",
        "pickup",
        "point",
        "label",
        "blip",
        "marker",
        "gang_zone",
        "colshape",
        "checkpoint",
        "building_removal",
        "effect",
    },
    GROUPS = {
        object = "Objects",
        vehicle = "Vehicles",
        pickup = "Pickups",
        point = "Points",
        label = "Labels",
        blip = "Blips",
        marker = "Markers",
        gang_zone = "Gang zones",
        colshape = "Colshapes",
        checkpoint = "Checkpoints",
        building_removal = "Building removals",
        effect = "Effects",
    },
    NAMES = {
        object = "Object",
        vehicle = "Vehicle",
        pickup = "Pickup",
        point = "Point",
        label = "Label",
        blip = "Blip",
        marker = "Marker",
        gang_zone = "Gang zone",
        colshape = "Colshape",
        checkpoint = "Checkpoint",
        building_removal = "Building removal",
        effect = "Effect",
    },
    -- The library catalog a kind's model is of: the client names its rows by it.
    CATALOGS = { object = "game", vehicle = "vehicle", pickup = "pickup" },
    -- What the tool picks and drags in the world; the rest is edited in the inspector, a gang zone on the zone map.
    IN_WORLD = { object = true, vehicle = true, pickup = true, colshape = true, building_removal = true, effect = true },
    SOURCES = { "game", "vehicle", "pickup", "logic", "effect", "building", "model" },
    PAGE = 50, -- rows of a page of the scene list, also of a search
    NAME = NAME_LEN,
    LABEL = 32, -- bytes of a field's group and label
    -- The inspector's group of a kind's own parameters.
    TITLES = {
        vehicle = "Vehicle",
        pickup = "Pickup",
        label = "Label",
        blip = "Blip",
        marker = "Marker",
        gang_zone = "Gang zone",
        checkpoint = "Checkpoint",
        building_removal = "Removal",
        effect = "Effect",
        object = "Object",
    },
    ATTRS = 32, -- attributes of one entity
}

-- What a row shows besides its model: the author's name for it, else what the kind says. The client names an object, a
-- vehicle and a pickup by its catalog.
function studio.name_of(record)
    if record.name then
        return record.name
    end
    local kind = kind_of(record)
    if kind == "label" or kind == "marker" then
        return record.text or ""
    elseif kind == "blip" then
        return "icon " .. tostring(record.icon)
    elseif kind == "point" or kind == "checkpoint" then
        return record.kind or ""
    elseif kind == "colshape" then
        return record.form.kind
    elseif kind == "building_removal" then
        return record.model and ("model " .. record.model) or "every building"
    elseif kind == "effect" then
        return record.preset
    end
    return ""
end

-- An entity as a reference or a line names it: its id, then its name or its model.
function studio.label(record)
    local name = studio.name_of(record)
    if name == "" and record.model then
        name = "model " .. tostring(record.model)
    end
    return fit(strip_controls(record.id .. (name ~= "" and ("  " .. name) or "")), studio.NAME)
end

-- What to do next, by the state of the session.
function studio.hint(session, count)
    local record = session.selected
    local effects = 0
    for _, other in pairs(session.records) do
        effects = effects + (other.effect and 1 or 0)
    end
    if record and record.effect and effects > SHOWN_EFFECTS then
        return "A player sees the " .. SHOWN_EFFECTS .. " nearest effects; this map has " .. effects
    end
    if session.attaching then
        return "Click the object to attach to, in the world or in the scene list"
    elseif session.picking then
        local found = logic.find(session, session.picking.row)
        if found and logic.picks_logic(session, found, session.picking.key) then
            return "Click the row on the Logic tab of the scene list; its search finds it by name"
        end
        return "Click the entity the rule names, in the world or in the scene list"
    elseif count == 0 then
        return "Pick something in the library and place it in the world"
    elseif record and record.gang_zone then
        return "Open the zone map to move or resize this zone"
    elseif record and studio.IN_WORLD[kind_of(record)] then
        return "Drag a handle of the gizmo, or change the fields of the inspector"
    elseif record then
        return "Change its fields in the inspector"
    elseif #session.worn > 0 then
        return "What the rule puts on a bone is on your body"
    end
    return "Click an entity in the world or in the scene list to select it"
end

function studio.state(session)
    local counts, count = {}, 0
    for _, kind in ipairs(studio.KINDS) do
        counts[kind] = 0
    end
    for _, record in pairs(session.records) do
        local kind = kind_of(record)
        counts[kind] = counts[kind] + 1
        count = count + 1
    end
    local groups = {}
    for _, kind in ipairs(studio.KINDS) do
        -- Colshapes of every form share a group: each row names its own.
        local shown = kind ~= "colshape" and kind or nil
        groups[#groups + 1] = { key = kind, label = studio.GROUPS[kind], kind = shown, count = counts[kind] }
    end
    local logic_counts = logic.counts(session)
    for _, group in ipairs(logic.GROUPS) do
        groups[#groups + 1] =
            { key = group.key, label = group.label, kind = group.kind, count = logic_counts[group.key] }
    end
    local record = session.selected
    return {
        title = session.map,
        unsaved = session.dirty,
        picking = session.attaching ~= nil or session.picking ~= nil,
        rev = session.doc_rev,
        undo = math.min(#session.undo, 65535),
        redo = math.min(#session.redo, 65535),
        interior = session.interior,
        play_spawn = session.play_spawn,
        selected = record and record.id or session.logic_selected,
        hint = studio.hint(session, count),
        sources = studio.SOURCES,
        groups = groups,
    }
end

-- The objects the selected rule puts on bones, on the author's body: the session's world is the author's alone. They
-- follow the fields as they change.
function studio.sync_preview(session)
    local found = session.logic_selected and logic.find(session, session.logic_selected)
    local specs = {}
    for _, worn in ipairs(found and logic.worn(session, found) or {}) do
        local model = model_number(worn.record.model)
        if model then
            specs[#specs + 1] = {
                model = model,
                scale = worn.record.scale,
                bone = worn.bone,
                offset = worn.offset,
                rot = worn.rot,
            }
        end
    end
    local key = studio.key(specs)
    if key == session.worn_key then
        return
    end
    clear_preview(session)
    session.worn_key = key
    for _, spec in ipairs(specs) do
        local object, err = dlmp.create_object({
            model = spec.model,
            scale = spec.scale,
            attach_to = session.player,
            player = session.player,
            bone = spec.bone,
            x = spec.offset[1],
            y = spec.offset[2],
            z = spec.offset[3],
            rx = spec.rot[1],
            ry = spec.rot[2],
            rz = spec.rot[3],
        })
        if object then
            session.worn[#session.worn + 1] = object
        else
            say(session.player, "cannot show what the rule puts on a bone: " .. tostring(err), true)
        end
    end
end

-- Plain data as one text, its keys in order: a message goes only when it changed.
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

-- Each entry point ends with this: the state and the inspector go to the client when they changed.
push_studio = function(session)
    if sessions[session.id] ~= session or not session.started or session.playing or session.returning then
        return
    end
    studio.sync_preview(session)
    local state = studio.state(session)
    local state_key = studio.key(state)
    if state_key ~= session.sent_state then
        local ok, err = dlmp.studio_state(session.player, state)
        session.sent_state = ok and state_key or nil
        if not ok then
            print("editor: the Studio's state did not go: " .. tostring(err))
        end
    end
    local form = studio.form(session)
    local form_key = studio.key(form or false)
    if form_key ~= session.sent_form then
        local ok, err = dlmp.studio_form(session.player, form)
        session.sent_form = ok and form_key or nil
        if not ok then
            print("editor: the Studio's inspector did not go: " .. tostring(err))
        end
    end
end

-- A group in the list's order: by number, an object's children right after it.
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
    table.sort(roots, in_order)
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
            table.sort(list, in_order)
            for i = #list, 1, -1 do
                stack[#stack + 1] = { record = list[i], depth = row.depth + 1 }
            end
        end
    end
    return rows
end

-- The catalog and model number a row or a form shows for the record: a resource model's while its resource runs.
function studio.model_of(record)
    local catalog = studio.CATALOGS[kind_of(record)]
    if type(record.model) == "string" then
        local number = model_number(record.model)
        return number and "model" or nil, number
    end
    return catalog, catalog and record.model or nil
end

-- A row as the client shows it; while a parent is picked, one that cannot carry the attached is off, and while a
-- rule's entity is picked, one the rule cannot name.
function studio.row(session, row)
    local record = row.record
    local kind = kind_of(record)
    local catalog, model = studio.model_of(record)
    local off = session.attaching and not can_carry(session, record, session.attaching)
    if session.picking then
        local found = logic.find(session, session.picking.row)
        off = not (found and logic.fits_pick(session, found, session.picking.key, record))
    end
    return {
        id = record.id,
        group = kind,
        kind = shown_kind(record),
        catalog = catalog,
        model = model,
        name = fit((strip_controls((studio.name_of(record):gsub("\n", " ")))), studio.NAME),
        depth = math.min(row.depth, 64),
        off = off or nil,
    }
end

function studio.send_rows(session, page)
    local ok, err = dlmp.studio_rows(session.player, page)
    if not ok then
        print("editor: the Studio's rows did not go: " .. tostring(err))
    end
end

-- One page of a group, or the page of the group that holds `around`.
function studio.rows(session, args)
    local kind, page = args.group, args.page or 0
    local around = args.around and session.records[args.around]
    local found = not around and args.around and logic.find(session, args.around)
    if found or (not around and not one_of(studio.KINDS, kind)) then
        studio.logic_rows(session, found and found.kind or kind, page, found and args.around)
        return
    end
    if around then
        kind = kind_of(around)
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
    studio.send_rows(session, { group = kind, page = page, total = #rows, around = around and around.id, rows = out })
end

-- A page of the Logic tab's group: rules, variables, timers or the last play's log.
function studio.logic_rows(session, group, page, around)
    if not one_of({ "rule", "variable", "timer", "log" }, group) then
        return
    end
    local rows = logic.rows(session, group)
    if around then
        for i, row in ipairs(rows) do
            if row.id == around then
                page = (i - 1) // studio.PAGE
                break
            end
        end
    end
    page = math.max(0, math.min(page, math.ceil(#rows / studio.PAGE) - 1))
    local out = {}
    for i = page * studio.PAGE + 1, math.min(#rows, (page + 1) * studio.PAGE) do
        local row = rows[i]
        row.name = fit(strip_controls(row.name), studio.NAME)
        row.off = studio.logic_row_off(session, row.id)
        out[#out + 1] = row
    end
    studio.send_rows(session, { group = group, page = page, total = #rows, around = around, rows = out })
end

-- The first page of what matches: a part of the name, the whole id or model number, or a model the client found by the
-- name in its library.
function studio.search(session, text, models)
    local needle = text:lower():match("^%s*(.-)%s*$")
    if needle == "" then
        return
    end
    local wanted = {}
    for _, model in ipairs(models or {}) do
        wanted[model] = true
    end
    local number = math.tointeger(tonumber(needle))
    -- While a pick or an attach is on, the rows that fit come first: a page of rows that do not would hide them.
    local fits, offs, total = {}, {}, 0
    local function found(make)
        total = total + 1
        if #fits < studio.PAGE then
            local row = make()
            local list = row.off and offs or fits
            if #list < studio.PAGE then
                list[#list + 1] = row
            end
        end
    end
    for _, kind in ipairs(studio.KINDS) do
        local catalog = studio.CATALOGS[kind]
        for _, row in ipairs(studio.group(session, kind)) do
            local record = row.record
            -- A resource model's row shows its number while it runs, and the map holds its name.
            local shown = type(record.model) == "string" and model_number(record.model) or record.model
            local by_model = catalog
                and (
                    wanted[shown]
                    or shown == number
                    or (type(record.model) == "string" and record.model:find(needle, 1, true))
                )
            if by_model or record.id:lower() == needle or studio.name_of(record):lower():find(needle, 1, true) then
                found(function()
                    return studio.row(session, { record = record, depth = 0 })
                end)
            end
        end
    end
    for _, group in ipairs(logic.GROUPS) do
        for _, row in ipairs(logic.rows(session, group.key)) do
            -- A variable's or a timer's id holds its name.
            if (row.id .. "  " .. row.name):lower():find(needle, 1, true) then
                found(function()
                    row.name = fit(strip_controls(row.name), studio.NAME)
                    row.off = studio.logic_row_off(session, row.id)
                    return row
                end)
            end
        end
    end
    local out = fits
    for i = 1, math.min(#offs, studio.PAGE - #fits) do
        out[#out + 1] = offs[i]
    end
    studio.send_rows(session, { search = text, total = total, rows = out })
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
    -- The author's name for it, which the scene list, the references and the lines show: Yard rather than c2.
    add({
        group = "Entity",
        name = "name",
        label = "Name",
        type = "text",
        max_len = studio.NAME,
        value = record.name or "",
        set = function(value)
            local after = value ~= "" and value or nil
            push_undo(session, { kind = "name", id = record.id, before = record.name, after = after })
            record.name = after
        end,
    })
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
        if not (record.pickup or record.mark or record.checkpoint or record.removal or record.effect) then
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
    if kind == "object" then
        studio.look_fields(session, record, number, add)
    end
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
            color = value,
            none = empty == nil,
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
    elseif kind == "effect" then
        choice("preset", "Preset", EFFECT_PRESETS, record.preset, function(after, value)
            after.preset = value
        end)
    elseif kind == "building_removal" then
        local field = number(
            group,
            "model",
            "Model, 0 all",
            record.model or 0,
            0,
            MAX_OBJECT_MODEL,
            studio.params_set(session, record, function(after, value)
                after.model = value ~= 0 and value or nil
                if not after.model and after.radius > MAX_REMOVAL_ALL_RADIUS then
                    return "without a model the radius is up to " .. MAX_REMOVAL_ALL_RADIUS
                end
            end)
        )
        field.int = true
        number(
            group,
            "radius",
            "Radius, m",
            record.radius,
            0.1,
            record.model and MAX_REMOVAL_RADIUS or MAX_REMOVAL_ALL_RADIUS,
            param(function(after, value)
                after.radius = value
            end)
        )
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
    -- One that waits is in the map but not placed by `load_map`: a rule's Spawn action, or `Map:spawn`, makes it.
    if spawnable(session, record) or record.spawn == false then
        add({
            group = "Scenario",
            name = "spawn",
            label = "Appears",
            type = "select",
            options = APPEARS,
            value = record.spawn == false and APPEARS[2] or APPEARS[1],
            set = function(value)
                local after = nil
                if value == APPEARS[2] then
                    after = false
                end
                if after == record.spawn then
                    return
                end
                if after == false and not spawnable(session, record) then
                    return "an object that hangs on another or carries one cannot wait"
                end
                push_undo(session, { kind = "spawn", id = record.id, before = record.spawn, after = after })
                record.spawn = after
            end,
        })
    end
    return out
end

-- A change of the object's look: `change` sets it on a copy of the look. One undo step.
function studio.look_set(session, record, change)
    return function(value)
        local before = look_of(record)
        local after = { scale = before.scale, collision = before.collision, materials = {} }
        for i, look in ipairs(before.materials) do
            after.materials[i] = look
        end
        local why = change(after, value)
        if why then
            return why
        end
        local ok, err = apply_look(record, after)
        if not ok then
            apply_look(record, before)
            return tostring(err)
        end
        push_undo(session, { kind = "look", id = record.id, before = before, after = look_of(record) })
    end
end

-- The look of one slot replaced: nil takes the slot back to its model's own.
local function with_slot(materials, slot, look)
    local out = {}
    for _, other in ipairs(materials) do
        if other.slot ~= slot then
            out[#out + 1] = other
        end
    end
    if look then
        out[#out + 1] = look
        table.sort(out, function(a, b)
            return a.slot < b.slot
        end)
    end
    return out
end

-- An object's size, its collision and the look of the slot the form edits; the slot to edit is the session's, not the
-- map's. A resource model keeps its size.
function studio.look_fields(session, record, number, add)
    local slot = session.look_slot or 0
    local current = slot_look(record.materials or {}, slot) or {}
    local function slot_set(change)
        return studio.look_set(session, record, function(after, value)
            local look = { slot = slot, color = current.color, model = current.model, model_slot = current.model_slot }
            change(look, value)
            if look.model == nil then
                look.model_slot = nil
            end
            after.materials = with_slot(after.materials, slot, (look.color or look.model) and look or nil)
        end)
    end
    if type(record.model) ~= "string" then
        number(
            "Look",
            "scale",
            "Size",
            record.scale or 1,
            MIN_OBJECT_SCALE,
            MAX_OBJECT_SCALE,
            studio.look_set(session, record, function(after, value)
                after.scale = value
            end)
        )
    end
    local field = number("Look", "look_slot", "Material slot", slot, 0, MAX_MATERIAL_SLOT, function(value)
        session.look_slot = value
        -- The slot fields now mean another slot: an edit made on the form of the last one is stale.
        session.doc_rev = session.doc_rev + 1
    end)
    field.int = true
    add({
        group = "Look",
        name = "slot_color",
        label = "Slot color",
        type = "color",
        color = current.color,
        none = true,
        set = slot_set(function(look, value)
            look.color = value
        end),
    })
    field = number(
        "Look",
        "slot_model",
        "Material of model",
        current.model or 0,
        0,
        MAX_OBJECT_MODEL,
        slot_set(function(look, value)
            look.model = value ~= 0 and value or nil
        end)
    )
    field.int = true
    field = number(
        "Look",
        "slot_model_slot",
        "Its slot",
        current.model_slot or 0,
        0,
        MAX_MATERIAL_SLOT,
        slot_set(function(look, value)
            look.model_slot = look.model and value or nil
        end)
    )
    field.int = true
    add({
        group = studio.TITLES.object,
        name = "collision",
        label = "Collision",
        type = "flag",
        value = record.collision ~= false,
        set = studio.look_set(session, record, function(after, value)
            after.collision = value
        end),
    })
end

-- A field as `dlmp.studio_form` takes it: within its limits, whatever an older document holds.
function studio.wire_field(field)
    local out = { group = fit(field.group, studio.LABEL), key = field.name, label = fit(field.label, studio.LABEL) }
    if field.type == "number" then
        out.type = "number"
        out.min, out.max, out.whole, out.axis = field.min, field.max, field.int, field.axis
        out.value = math.min(field.max, math.max(field.min, field.value))
    elseif field.type == "flag" then
        out.type = "toggle"
        out.value = field.value
    elseif field.type == "select" then
        out.type = "choice"
        out.options = field.options
        out.value = field.value
        if not one_of(field.options, field.value) then
            out.value = field.options[1]
        end
    elseif field.type == "color" then
        out.type = "color"
        out.value = field.color
        out.none = field.none
    else
        out.type = "text"
        out.max_len = math.min(255, field.max_len)
        out.value = fit(strip_controls(field.value), out.max_len)
    end
    return out
end

-- The selected record as the inspector shows it: its fields, and the attributes of what is not an object; a rule,
-- a variable or a timer as the scenario's part shows it.
function studio.form(session)
    local found = session.logic_selected and logic.find(session, session.logic_selected)
    if found then
        return logic.form(session, found, session.doc_rev)
    end
    local group = studio.group_records(session)
    if group then
        return studio.group_form(session, group)
    end
    local record = session.selected
    if not record then
        return nil
    end
    local kind = kind_of(record)
    local fields = {}
    for i, field in ipairs(studio.fields(session, record)) do
        fields[i] = studio.wire_field(field)
    end
    -- What it hangs on, a click away, right under its name.
    local parent = record.parent and session.records[record.parent]
    if parent then
        table.insert(fields, 2, {
            type = "reference",
            group = "Entity",
            key = "parent",
            label = "Parent",
            value = parent.id,
            kind = shown_kind(parent),
            shown = studio.label(parent),
            go = true,
        })
    end
    for _, field in ipairs(logic.usage_fields(session, record.id)) do
        fields[#fields + 1] = field
    end
    local attrs = {}
    if kind ~= "object" then
        for key, value in pairs(record.attrs or {}) do
            local text = fit(strip_controls(tostring(value)), 64)
            -- What the Studio cannot edit stays in the document as it is.
            if type(key) == "string" and #key <= 32 and key:match("^[%a_][%w_]*$") and text ~= "" then
                attrs[#attrs + 1] = { key = key, value = text }
            end
        end
        table.sort(attrs, function(a, b)
            return a.key < b.key
        end)
        -- A document may hold more than a form shows: the rest stay in it as they are.
        for i = #attrs, studio.ATTRS + 1, -1 do
            attrs[i] = nil
        end
    end
    local catalog, model = studio.model_of(record)
    local name = studio.name_of(record)
    return {
        rev = session.doc_rev,
        id = record.id,
        title = fit(strip_controls((studio.NAMES[kind] .. (name ~= "" and (" " .. name) or "")):gsub("\n", " ")), 48),
        catalog = catalog,
        model = model,
        kind = shown_kind(record),
        parent = record.parent,
        attributes = kind ~= "object",
        duplicate = true,
        delete = true,
        attach = kind == "object" and record.spawn ~= false and not session.attaching,
        detach = record.parent ~= nil,
        replace = studio.CATALOGS[kind] ~= nil,
        fields = fields,
        attrs = attrs,
    }
end

-- The selected rule, variable or timer, when the client names it.
function studio.logic_target(session, id)
    if id and session.logic_selected == id then
        return logic.find(session, id)
    end
end

-- A reference's entity, picked in the world or in the scene list, or its variable or timer, picked on the Logic tab:
-- the answer's key and why it was refused.
function studio.finish_pick(session, record, id)
    local picking = session.picking
    session.picking = nil
    local found = picking and logic.find(session, picking.row)
    if not found then
        return
    end
    if not record and not logic.picks_logic(session, found, picking.key) then
        return picking.key, "nothing of the map was picked"
    end
    return picking.key, logic.pick(session, found, picking.key, record, id)
end

-- While a reference waits for its pick, a row it cannot name is off.
function studio.logic_row_off(session, id)
    local found = session.picking and logic.find(session, session.picking.row)
    return found and not logic.fits_row(session, found, session.picking.key, id) or nil
end

-- An edit of the selected record only: the client names it, so an edit made behind the selection is refused.
function studio.target(session, id)
    local record = session.selected
    if record and record.id == id and session.records[id] == record then
        return record
    end
end

-- Why the value was not applied, or nothing. The core checked its type and limits against the form; this checks it
-- against the record as it is now.
function studio.set_field(session, args)
    local found = studio.logic_target(session, args.id)
    if found then
        return logic.set_field(session, found, args.key, args.value)
    end
    if studio.group_records(session) and session.group.id == args.id then
        return studio.group_apply(session, function(record)
            return studio.set_record_field(session, record, args.key, args.value)
        end)
    end
    local record = studio.target(session, args.id)
    if not record then
        return "select it first"
    end
    return studio.set_record_field(session, record, args.key, args.value)
end

-- Why `value` was not set on the record's field `key`, or nothing.
function studio.set_record_field(session, record, key, value)
    local field
    for _, candidate in ipairs(studio.fields(session, record)) do
        if candidate.name == key then
            field = candidate
            break
        end
    end
    if not field then
        return "it has no " .. key
    end
    if field.type == "number" then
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
        if type(value) ~= "boolean" then
            return "on or off"
        end
        if value == field.value then
            return nil
        end
    elseif field.type == "color" then
        if value ~= nil and math.type(value) ~= "integer" then
            return "a color"
        end
        if value == nil and not field.none then
            return "a color"
        end
        if value == field.color then
            return nil
        end
    else
        if type(value) ~= "string" then
            return "a text"
        end
        value = strip_controls(value)
        if value == field.value then
            return nil
        end
        if field.type == "select" and not one_of(field.options, value) then
            return "one of " .. table.concat(field.options, ", ")
        end
        if field.max_len and #value > field.max_len then
            return "up to " .. field.max_len .. " bytes"
        end
    end
    return field.set(value)
end

-- What reads as a number is a number, as in the form: a mode compares `order` and `team` as numbers.
function studio.set_attr(session, args)
    if studio.group_records(session) and session.group.id == args.id then
        return studio.group_apply(session, function(record)
            return studio.set_record_attr(session, record, args.key, args.value)
        end)
    end
    local record = studio.target(session, args.id)
    if not record or kind_of(record) == "object" then
        return "select something that has attributes"
    end
    return studio.set_record_attr(session, record, args.key, args.value)
end

-- Why the attribute `key` of the record was not set to `value`, or nothing.
function studio.set_record_attr(session, record, key, value)
    if not key:match("^[%a_][%w_]*$") then
        return "a name is letters, digits and _, not first a digit"
    end
    local text = strip_controls(value or ""):match("^%s*(.-)%s*$")
    if text == "" then
        return "a value"
    end
    local attrs = {}
    local count = 0
    for k, v in pairs(record.attrs or {}) do
        attrs[k] = v
        count = count + 1
    end
    if attrs[key] == nil and count >= studio.ATTRS then
        return "at most " .. studio.ATTRS .. " attributes"
    end
    local number = tonumber(text)
    -- `1e999` reads as infinity, which no document holds.
    attrs[key] = number and math.abs(number) < math.huge and number or text
    push_undo(session, { kind = "attrs", id = record.id, before = record.attrs, after = attrs })
    record.attrs = attrs
end

function studio.remove_attr(session, args)
    if studio.group_records(session) and session.group.id == args.id then
        return studio.group_apply(session, function(record)
            return studio.remove_record_attr(session, record, args.key)
        end)
    end
    return studio.remove_record_attr(session, studio.target(session, args.id), args.key)
end

function studio.remove_record_attr(session, record, key)
    if not record or not (record.attrs and record.attrs[key] ~= nil) then
        return "it has no " .. key
    end
    local attrs = {}
    for k, v in pairs(record.attrs) do
        if k ~= key then
            attrs[k] = v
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

function studio.setting(session, key, value)
    if key == "interior" then
        return studio.set_interior(session, math.tointeger(value) or 0)
    elseif key == "play_spawn" then
        session.play_spawn = value == true
        return
    elseif key == "grid" then
        session.grid = value
    else
        session.angle = value
    end
    local ok, err = dlmp.update_edit(session.player, { grid = session.grid, angle = session.angle })
    if not ok then
        return tostring(err)
    end
end

-- A library entry at the pose the player proposed. Why it was not placed, or nothing and what was.
function studio.place(session, args)
    if session.attaching then
        return "pick the parent first, or cancel it"
    end
    -- A rule, a variable or a timer has no place: it goes to the Logic tab.
    local logic_kind = args.key:match("^logic:(%a+)$")
    if one_of({ "rule", "variable", "timer" }, logic_kind) then
        local why, id = logic.add(session, logic_kind)
        if why then
            return why
        end
        select_record(session, nil)
        session.logic_selected = id
        return nil, "Added " .. id
    end
    local record = record_for(session, args.key, { args.x, args.y, args.z }, { args.rx, args.ry, args.rz })
    if not record then
        return "this map has nothing of " .. args.key
    end
    local why = add_new(session, record)
    if why then
        return why
    end
    return nil, "Placed " .. record.id
end

-- A new zone on the rectangle the player drew on the zone map.
function studio.place_area(session, args)
    if session.attaching then
        return "pick the parent first, or cancel it"
    end
    if args.key ~= "logic:gang_zone" then
        return "this map has no area of " .. args.key
    end
    local why = add_new(session, {
        gang_zone = true,
        min = { args.min_x, args.min_y },
        max = { args.max_x, args.max_y },
        color = WHITE,
        alpha = DEFAULT_ZONE_ALPHA,
    })
    if why then
        return why
    end
    return nil, "Placed " .. session.selected.id
end

-- Several zones of this map the zone map selected together: the inspector edits what they share, each edit one step of
-- the undo for all of them. One zone is a plain selection.
function studio.select_group(session, args)
    local records = {}
    for _, entity in ipairs(args.entities) do
        local record = session.by_handle[tostring(entity)]
        if not (record and record.gang_zone and session.records[record.id] == record) then
            return "only zones of this map"
        end
        records[#records + 1] = record
    end
    if #records == 1 then
        select_record(session, records[1])
        return
    end
    select_record(session, nil)
    session.logic_selected = nil
    session.group = { id = studio.group_id(session), records = records }
end

-- Every group, and a group that lost a zone, gets an id of its own: an edit from the form before names the old one and
-- is refused.
function studio.group_id(session)
    local id
    repeat
        session.group_seq = session.group_seq + 1
        id = "group_" .. session.group_seq
    until not session.records[id]
    return id
end

-- The group's records still in the map; the group ends with fewer than two.
function studio.group_records(session)
    local group = session.group
    if not group then
        return nil
    end
    local alive = {}
    -- Only zones of the interior the session shows are on the zone map.
    for _, record in ipairs(group.records) do
        if session.records[record.id] == record and (record.interior or 0) == session.interior then
            alive[#alive + 1] = record
        end
    end
    if #alive < 2 then
        session.group = nil
        return nil
    end
    if #alive < #group.records then
        group.id = studio.group_id(session)
    end
    group.records = alive
    return alive
end

-- `apply(record)` on every record of the group as one step of the undo: on all of them or on none, and the first
-- refusal says why.
function studio.group_apply(session, apply)
    local records = studio.group_records(session)
    if not records then
        return "select the zones again"
    end
    session.collecting = { dirty = session.dirty, draft_dirty = session.draft_dirty, rev = session.doc_rev }
    -- An error goes on once the steps taken are back; the time limit's skips this, and the next event rolls them back.
    local ran, why = pcall(function()
        for _, record in ipairs(records) do
            local refused = apply(record)
            if refused then
                return record.id .. ": " .. refused
            end
        end
    end)
    if not ran or why then
        roll_back_collected(session)
        if not ran then
            error(why, 0)
        end
        return why
    end
    local steps = {}
    for i, step in ipairs(session.collecting) do
        steps[i] = step
    end
    session.collecting = nil
    if #steps > 0 then
        push_undo(session, { kind = "group", steps = steps })
    end
end

-- The inspector of a group: the parameters of its kind, as the first record has them, and the attributes all of them
-- hold alike.
function studio.group_form(session, records)
    local first = records[1]
    local kind = kind_of(first)
    local fields = {}
    for _, field in ipairs(studio.fields(session, first)) do
        if one_of(PARAMS[kind], field.name) then
            fields[#fields + 1] = studio.wire_field(field)
            for i = 2, #records do
                if records[i][field.name] ~= first[field.name] then
                    -- A value typed equal to the one shown would change nothing on the field: the note says why.
                    fields[#fields + 1] = {
                        type = "note",
                        group = field.group,
                        text = field.label
                            .. " differs among them; it shows "
                            .. first.id
                            .. "'s, Enter sets it on all",
                    }
                    break
                end
            end
        end
    end
    local attrs = {}
    for key, value in pairs(first.attrs or {}) do
        local shared = true
        for i = 2, #records do
            if (records[i].attrs or {})[key] ~= value then
                shared = false
                break
            end
        end
        local text = fit(strip_controls(tostring(value)), 64)
        if shared and type(key) == "string" and #key <= 32 and key:match("^[%a_][%w_]*$") and text ~= "" then
            attrs[#attrs + 1] = { key = key, value = text }
        end
    end
    table.sort(attrs, function(a, b)
        return a.key < b.key
    end)
    for i = #attrs, studio.ATTRS + 1, -1 do
        attrs[i] = nil
    end
    return {
        rev = session.doc_rev,
        id = session.group.id,
        title = #records .. " " .. studio.GROUPS[kind]:lower(),
        kind = shown_kind(first),
        attributes = true,
        fields = fields,
        attrs = attrs,
    }
end

-- Another model of the same catalog, where the entity stands, its parameters as they are.
function studio.replace(session, args)
    local record = studio.target(session, args.id)
    if not record then
        return "select it first"
    end
    local source, name = args.key:match("^(%a+):(.+)$")
    local kind = kind_of(record)
    -- An object takes a resource model as well as one of the game's.
    local model
    if source == "model" then
        model = kind == "object" and resource_model(name) or nil
    elseif source == "game" and source == studio.CATALOGS[kind] then
        model = game_model(name)
    elseif source == studio.CATALOGS[kind] then
        model = catalog_model(name)
    end
    if not model then
        return "a model of the same kind, a " .. studio.NAMES[kind]:lower()
    end
    if model == record.model then
        return nil
    end
    local before = record.model
    local ok, err = swap_model(session, record, model)
    if not ok then
        return "cannot use it: " .. tostring(err)
    end
    push_undo(session, { kind = "model", id = record.id, before = before, after = model })
    return nil, "Replaced the model of " .. record.id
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

-- What leaves a rule's pick under way: the field it waits for is named by its place, which any other change may move.
studio.PICK_KEEPS = { pick = true, pick_cancel = true, pick_begin = true, rows = true, search = true }

-- What an action answers: the key it answers to, why it was refused (or nil) and a note of what was done.
function studio.action(session, name, args)
    if session.picking and not studio.PICK_KEEPS[name] then
        session.picking = nil
        dlmp.update_edit(session.player, { pick = false })
    end
    if name == "undo" then
        undo(session)
    elseif name == "redo" then
        redo(session)
    elseif name == "save" then
        save(session)
    elseif name == "exit" then
        studio.ask_end(session)
    elseif name == "play" then
        studio.play(session)
    elseif name == "setting" then
        return args.key, studio.setting(session, args.key, args.value)
    elseif name == "select" then
        local record = session.records[args.id]
        if record then
            select_record(session, record)
        elseif logic.find(session, args.id) then
            select_record(session, nil)
            session.logic_selected = args.id
        end
    elseif name == "pick" then
        local record = session.records[args.id]
        -- The tool waits for a pick in the world: this one ends it.
        dlmp.update_edit(session.player, { pick = false })
        if session.picking then
            return studio.finish_pick(session, record, args.id)
        elseif session.attaching and record then
            finish_attach(session, record)
        end
    elseif name == "pick_cancel" then
        session.attaching = nil
        session.picking = nil
        dlmp.update_edit(session.player, { pick = false })
    elseif name == "pick_begin" then
        local found = studio.logic_target(session, args.id)
        if found and logic.has_reference(session, found, args.key) and not session.attaching then
            session.picking = { row = args.id, key = args.key }
            dlmp.update_edit(session.player, { pick = true })
        end
    elseif name == "block" then
        local found = studio.logic_target(session, args.id)
        if not found then
            return args.key, "select it first"
        end
        return args.key, logic.block(session, found, args.key, args.value)
    elseif (name == "duplicate" or name == "delete") and studio.logic_target(session, args.id) then
        local found = studio.logic_target(session, args.id)
        if name == "duplicate" then
            return "duplicate", logic.duplicate(session, found)
        end
        return "delete", logic.delete(session, found)
    elseif name == "rows" then
        studio.rows(session, args)
    elseif name == "search" then
        studio.search(session, args.text or "", args.models)
    elseif name == "place" then
        return "place", studio.place(session, args)
    elseif name == "place_area" then
        return "place_area", studio.place_area(session, args)
    elseif name == "select_group" then
        return "select_group", studio.select_group(session, args)
    elseif name == "set_field" then
        return args.key, studio.set_field(session, args)
    elseif name == "set_attr" then
        return "attr:" .. args.key, studio.set_attr(session, args)
    elseif name == "remove_attr" then
        return "attr:" .. args.key, studio.remove_attr(session, args)
    elseif studio.target(session, args.id) then
        if name == "duplicate" then
            duplicate_selected(session)
        elseif name == "delete" then
            delete_selected(session)
        elseif name == "attach_begin" then
            start_attach(session)
        elseif name == "detach" then
            detach_selected(session)
        elseif name == "replace" then
            return "replace", studio.replace(session, args)
        end
    end
end

-- Where an entity is in the world, for a rule's lines; none outside the world, and a zone has no height and draws none.
local function where(record)
    local pos
    if record.colshape then
        local f = record.form
        if f.kind == "box" then
            pos = { (f.min_x + f.max_x) / 2, (f.min_y + f.max_y) / 2, (f.min_z + f.max_z) / 2 }
        else
            pos = { f.x, f.y, f.z + (f.height or 0) / 2 }
        end
    elseif record.parent then
        -- An attached object's pose is its offset from the parent, and the SDK gives no place in the world: no line.
        return nil
    elseif record.pos then
        pos = { record.pos[1], record.pos[2], record.pos[3] }
    end
    if
        not pos
        or math.abs(pos[1]) > WORLD_EXTENT
        or math.abs(pos[2]) > WORLD_EXTENT
        or pos[3] < WORLD_MIN_Z
        or pos[3] > WORLD_MAX_Z
    then
        return nil
    end
    return pos
end

logic.setup({
    record = function(session, id)
        return session.records[id]
    end,
    kind_of = kind_of,
    shown_kind = shown_kind,
    label = studio.label,
    where = where,
    spawnable = spawnable,
    push_undo = push_undo,
    next_id = next_id,
})

-- Starting a session -----------------------------------------------------------------------------------------------

local function refuse_session(session, why)
    local player = session.player
    print("editor: no session for " .. player:name() .. ": " .. tostring(why))
    say(player, "cannot start: " .. tostring(why), true)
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
        if not session.playing and not session.returning then
            refresh_checkpoints(session, false)
        end
    end)
    refresh_checkpoints(session, false)
    push_studio(session)
    say(player, "hold the right mouse button to fly, click to select, F2 hides the Studio")
end

-- Back in the session from a play, once the player is alive: a dead one comes back at its spawn.
local function resume(session)
    local player = session.player
    if not player:is_alive() then
        return
    end
    local kit = session.returning
    session.returning = nil
    player:set_virtual_world(session.world)
    give_kit(player, kit)
    player:teleport({ x = kit.pos[1], y = kit.pos[2], z = kit.pos[3], interior = session.interior })
    -- The camera comes back where the author left it: the edit goes on from the same view.
    local ok, err = dlmp.begin_edit(player, { grid = session.grid, angle = session.angle, camera = kit.camera })
    if not ok then
        say(player, "the session ended: " .. tostring(err) .. "; your work is in the autosave", true)
        close_session(session)
        player:set_virtual_world(session.previous_world)
        return
    end
    if session.selected and session.selected.handle then
        dlmp.update_edit(player, { selected = session.selected.handle })
    end
    -- The client's Studio closed with the play: it gets all of it again.
    session.sent_state, session.sent_form = nil, nil
    refresh_checkpoints(session, true)
    push_studio(session)
end

-- The play's copy of the map goes, and its scenario with it.
local function stop_play(session)
    local play = session.playing
    session.playing = nil
    -- A play whose new start failed has no map left.
    if play.map then
        play.map:unload()
    end
    dlmp.clear_status_line(session.player, PLAY_STATUS_SLOT)
    hide_play_prompt(session, play)
    session.returning = play.kit
    resume(session)
end

-- Where a play starts: at the map's first spawn point in the Scene list when the Studio says so, else on the ground below
-- the camera, facing where it looks. Nil when there is neither.
local function play_start(session)
    if session.play_spawn then
        local first
        for _, record in pairs(session.records) do
            if record.point and record.kind == "spawn" and (not first or in_order(record, first)) then
                first = record
            end
        end
        if first then
            local p = first.pos
            return { x = p[1], y = p[2], z = p[3], heading = first.rot[3], interior = first.interior }
        end
        say(session.player, "the map has no spawn point: the play starts below the camera", true)
    end
    local x, y, z, front_x, front_y = session.player:edit_camera()
    if not x then
        return nil
    end
    local heading = math.deg(math.atan(-front_x, front_y))
    return { x = x, y = y, z = z, ground = true, heading = heading, interior = session.interior }
end

-- A copy of the map in the play's world, the author at `start` and in its scenario, the log started over.
local function run_play(session, start)
    local player = session.player
    local map, err = dlmp.load_map(session.map, { virtual_world = PLAY_WORLD + session.id, autosave = session.dirty })
    if not map then
        return err
    end
    session.playing.map = map
    local log = {}
    session.play_log = log
    if start then
        local moved, why = player:teleport(start)
        if not moved then
            say(player, "the play starts where you stand: " .. tostring(why), true)
        end
    end
    dlmp.set_status_line(player, PLAY_STATUS_SLOT, {
        label = "Playing",
        -- The commands stay whole: a long map name gives way to them.
        text = fit(session.map, 63 - #PLAY_COMMANDS) .. PLAY_COMMANDS,
    })
    local play = session.playing
    hide_play_prompt(session, play)
    dlmp.show_action_prompt(player, "editor_play", "Stop the play")
    -- Every way out of the play cancels it first.
    play.prompt = dlmp.set_timer(PLAY_PROMPT_MS, 1, function()
        play.prompt = nil
        dlmp.hide_action_prompt(player, "editor_play")
    end)
    if #session.scenario.rules == 0 then
        return nil
    end
    local current = function()
        return session.playing and session.playing.map == map
    end
    local scenario, why = map:start_scenario({
        on_end = function(outcome)
            if current() then
                say(player, "the scenario ended: " .. outcome .. "; its log is under Last run", outcome == "fail")
                stop_play(session)
            end
        end,
        on_signal = function(name)
            say(player, "signal " .. name)
        end,
        on_error = function(text)
            say(player, fit(strip_controls(text), 160), true)
        end,
        -- The run's own log: the firing that ends the play comes after its end, and a new run has a log of its own.
        -- That last entry reaches a Studio the end has already opened.
        on_trace = function(entry)
            logic.trace(log, entry)
            push_studio(session)
        end,
    })
    if not scenario then
        say(player, "the scenario did not start: " .. tostring(why), true)
    elseif current() then
        scenario:join(player)
    end
end

-- The map as it is now, in a world of its own with the author as the scenario's only player. The session's entities
-- stay as they are: the play has a copy.
function studio.play(session)
    local player = session.player
    if not session.dirty and not session.on_disk then
        say(player, "nothing to play: the map is empty", true)
        return
    end
    -- The file holds the map unless it changed since: then the draft does, written for the play when it is behind.
    if session.draft_dirty then
        local ok, err = dlmp.save_map(session.map, document_of(session), { autosave = true })
        if not ok then
            say(player, "cannot play: " .. tostring(err), true)
            return
        end
        session.draft_dirty = false
    end
    local start = play_start(session)
    local x, y, z, front_x, front_y, front_z = player:edit_camera()
    local kit = kit_of(player)
    kit.camera = x and { x = x, y = y, z = z, front_x = front_x, front_y = front_y, front_z = front_z }
    -- The zone map that showed a group closes with the session.
    session.attaching, session.picking, session.group = nil, nil, nil
    session.playing = { kit = kit, start = start }
    dlmp.end_edit(player)
    clear_preview(session)
    for _, record in pairs(session.records) do
        drop_native(record)
    end
    player:set_virtual_world(PLAY_WORLD + session.id)
    local why = run_play(session, start)
    if why then
        say(player, "cannot play: " .. tostring(why), true)
        session.playing = nil
        session.returning = kit
        resume(session)
        return
    end
    say(player, "playing " .. session.map)
end

-- The play starts over from its start, the author's health, armor and weapons as they were when it began.
local function restart_play(session)
    local play = session.playing
    play.map:unload()
    give_kit(session.player, play.kit)
    local why = run_play(session, play.start)
    if why then
        say(session.player, "cannot start over: " .. tostring(why), true)
        play.map = nil
        stop_play(session)
    end
end

-- The session starts, after the question of a newer autosave if there is one.
function studio.start(session)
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

-- `by_right`: the player opened the session with /edit, and it lasts while the player holds the right.
local function open_session(player, map, by_right)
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
        by_right = by_right,
        world = FIRST_WORLD + player:id(),
        previous_world = player:virtual_world(),
        previous_interior = player:interior(),
        interior = player:interior(),
        records = {},
        extra_ids = {},
        by_handle = {},
        undo = {},
        redo = {},
        extra = {},
        scenario = { vars = {}, timers = {}, rules = {} },
        worn = {},
        play_log = {}, -- the last play's firings and reports, `Map:start_scenario`'s `on_trace`
        next_number = 0,
        group_seq = 0,
        grid = DEFAULT_GRID,
        angle = DEFAULT_ANGLE,
        dirty = false,
        draft_dirty = false,
        on_disk = main ~= nil,
        doc_rev = 0,
        -- "asking" about a newer autosave, then "started".
        phase = "asking",
        main = main,
        draft = dlmp.read_map(map, { autosave = true }),
    }
    local ok, err = player:set_virtual_world(session.world)
    if not ok then
        return nil, err
    end
    sessions[session.id] = session
    locks[map] = player:name()
    studio.start(session)
    return true
end

-- `sessions` opens another player's session; a staff member's own is `/edit`, with its right, and ends with it.
dlmp.add_console_command("editor", function(who, map)
    if not who or not map then
        print("usage: editor <player id or name> <map name>")
        return false
    end
    local player, err = dlmp.find_player(who)
    if not player then
        print("editor: " .. tostring(err))
        return false
    end
    local own = dlmp.issuer():player()
    if own and own:id() == player:id() then
        print("editor: refused: your own session is /edit, which needs the right " .. EDIT_RIGHT)
        return false
    end
    local ok, err = open_session(player, map, false)
    print(ok and ("editor: " .. player:name() .. " edits " .. map) or ("editor: refused: " .. tostring(err)))
    return ok == true
end, { right = "sessions" })

dlmp.add_command_handler("edit", function(player, map)
    if not player:has_right(EDIT_RIGHT) then
        player:send_message("[editor] /edit needs the right " .. EDIT_RIGHT)
        return true
    end
    if not map then
        player:send_message("[editor] usage: /edit <map name>")
        return true
    end
    local ok, err = open_session(player, map, true)
    if not ok then
        player:send_message("[editor] refused: " .. tostring(err))
    end
    return true
end)

dlmp.add_console_command("editor_end", function(who)
    if not who then
        print("usage: editor_end <player id or name>")
        return false
    end
    local player, err = dlmp.find_player(who)
    if not player then
        print("editor_end: " .. tostring(err))
        return false
    end
    local session = sessions[player:id()]
    if not session then
        print("editor_end: " .. tostring(player:name()) .. " is not in a session")
        return false
    end
    end_session(session)
    print("editor: ended")
end, { right = "sessions" })

-- The session's events ---------------------------------------------------------------------------------------------

-- The player's session for an event that may edit the map. A group edit cut off by the script's time limit leaves its
-- collection open: the next event rolls it back first, so the map is as it was and its own step goes to the undo.
local function session_for(player)
    local session = sessions[player:id()]
    if not session then
        return nil
    end
    roll_back_collected(session)
    return holds_right(session) and session or nil
end

dlmp.add_event_handler("entity_select", dlmp.resource_root, function(player, entity, mode)
    local session = session_for(player)
    if not session then
        return
    end
    local record = entity and session.by_handle[tostring(entity)]
    if mode == "pick" and session.picking then
        local key, why = studio.finish_pick(session, record)
        push_studio(session)
        if key then
            dlmp.studio_answer(player, key, why == nil, why and fit(strip_controls(why), 160) or nil)
        end
        return
    elseif mode == "pick" then
        if record then
            finish_attach(session, record)
        else
            -- The tool is out of the pick either way: nothing of the map was clicked.
            session.attaching = nil
        end
    else
        local before = session.selected
        session.group = nil
        session.selected = record
        if record then
            session.logic_selected = nil
        end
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
    local session = session_for(player)
    if not session then
        return
    end
    local record = session.by_handle[tostring(entity)]
    if not record or tostring(entity) ~= tostring(record.handle) then
        return
    end
    local before = pose_of(record)
    local moved, err
    if record.checkpoint or record.removal or record.effect then
        -- Its handle's edit is a sphere: where it is and its radius.
        moved, err = apply_pose(session, record, { pos = { x.x, x.y, x.z }, radius = x.radius })
    elseif record.colshape then
        -- A colshape's edit is its form, as create_colshape takes it.
        moved, err = apply_pose(session, record, { form = x })
    elseif record.gang_zone then
        -- A zone's edit is its two corners: min_x, min_y, max_x, max_y.
        moved, err = apply_pose(session, record, { min = { x, y }, max = { z, rx } })
    else
        moved, err = apply_pose(session, record, { pos = { x, y, z }, rot = { rx, ry, rz }, parent = record.parent })
    end
    -- An object, a vehicle, a pickup or a point moves without an answer; a sphere, a colshape or a zone the server
    -- refused gives why.
    if not moved and err ~= nil then
        say(session.player, "cannot move " .. record.id .. ": " .. tostring(err), true)
        return
    end
    push_undo(session, { kind = "pose", id = record.id, before = before, after = pose_of(record) })
    push_studio(session)
end)

-- The server reads the models of a running resource again and the scene keeps standing: what changed answers later.
local function reload_models(session, resource)
    local function answer(ok, text)
        if sessions[session.id] == session then
            dlmp.studio_answer(session.player, "reload_models", ok, fit(strip_controls(text), 160))
        end
    end
    local ok, err = dlmp.reload_models(resource, function(changed, why)
        if not changed then
            answer(false, why)
        elseif #changed == 0 then
            answer(true, "no model of " .. resource .. " changed")
        else
            answer(true, "reloaded " .. table.concat(changed, ", "))
        end
    end)
    if not ok then
        answer(false, err)
    end
end

-- The answer goes after what the action changed: the client shows the server's value, or why there is none.
dlmp.add_event_handler("studio_action", dlmp.resource_root, function(player, name, args)
    local session = session_for(player)
    if not session or not session.started or session.playing or session.returning then
        return
    end
    if name == "reload_models" then
        reload_models(session, args.key)
        return
    end
    local key, why, note = studio.action(session, name, args)
    push_studio(session)
    if key and sessions[session.id] == session then
        local text = why or note
        dlmp.studio_answer(player, key, why == nil, text and fit(strip_controls(text), 160) or nil)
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

dlmp.add_event_handler("player_spawn", dlmp.root, function(player)
    local session = sessions[player:id()]
    if session and session.returning then
        resume(session)
    end
end)

dlmp.add_event_handler("player_disconnect", dlmp.root, function(player)
    local session = sessions[player:id()]
    if session then
        close_session(session)
    end
end)

-- Whichever role gave the right, its loss ends a session opened with /edit.
dlmp.add_event_handler("player_role_change", dlmp.root, function(player)
    local session = sessions[player:id()]
    if session then
        holds_right(session)
    end
end)

-- The keys: all of them the player can change. A list, so the keys screen and the key guide show them in this order.
local ACTIONS = {
    { "editor_undo", "Editor: undo", "Ctrl+Z" },
    { "editor_redo", "Editor: redo", "Ctrl+Y" },
    { "editor_duplicate", "Editor: duplicate", "Ctrl+D" },
    { "editor_delete", "Editor: delete", "Delete" },
    { "editor_save", "Editor: save", "Ctrl+S" },
    { "editor_grid", "Editor: grid 1 / 0.1 / 0.01 m", "Ctrl+G" },
    { "editor_play", "Editor: play the map / stop", "Ctrl+P" },
    { "editor_restart", "Editor: start the play over", "Ctrl+R" },
}

dlmp.add_event_handler("resource_start", dlmp.resource_root, function()
    for _, action in ipairs(ACTIONS) do
        local name = action[1]
        local ok, err = dlmp.register_action(name, action[2], action[3])
        if not ok then
            print("editor: " .. name .. " has no default key: " .. tostring(err))
            ok, err = dlmp.register_action(name, action[2])
            if not ok then
                print("editor: " .. name .. " is not declared: " .. tostring(err))
            end
        end
    end
end)

dlmp.add_event_handler("player_action", dlmp.root, function(player, name, pressed)
    local session = session_for(player)
    -- Before the start the document is still empty: saving it would wipe the map.
    if not session or not session.started or not pressed then
        return
    end
    if name == "editor_play" then
        if session.playing then
            stop_play(session)
        elseif not session.returning then
            studio.play(session)
        end
        push_studio(session)
        return
    elseif name == "editor_restart" then
        if session.playing then
            restart_play(session)
        end
        return
    elseif session.playing or session.returning then
        return
    end
    -- A key changes the map as an action of the Studio does: a rule's pick under way ends.
    if session.picking then
        session.picking = nil
        dlmp.update_edit(player, { pick = false })
    end
    if name == "editor_delete" then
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

-- A play ends and starts over by chat too: a player who unbound the keys still has a way back to the editor.
dlmp.add_command_handler("stop", function(player)
    local session = sessions[player:id()]
    if not (session and session.playing) then
        return
    end
    stop_play(session)
    push_studio(session)
    return true
end)

dlmp.add_command_handler("restart", function(player)
    local session = sessions[player:id()]
    if not (session and session.playing) then
        return
    end
    restart_play(session)
    return true
end)

-- The stop takes the objects and the core's session by itself; the player's place is this resource's to give back.
dlmp.add_event_handler("resource_stop", dlmp.resource_root, function()
    for _, session in pairs(sessions) do
        end_session(session)
    end
end)
