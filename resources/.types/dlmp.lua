---@meta
-- LuaLS definitions for the DarqlineMP server scripting API (the `dlmp` global).
-- Editor-only: the runtime never loads this file. It mirrors the bindings
-- installed in each resource VM (server/src/resource/bindings/). Keep it in sync
-- with the binding surface; the server's tests compare the two.
-- The documentation site's API reference is generated from this file: each
-- handle class becomes a page, as does each `-- --- <Title> ---` section of the
-- dlmp namespace, together with the option tables it declares.

---------------------------------------------------------------------------
-- Opaque handles
---------------------------------------------------------------------------

---A node in the element/event-ownership tree (root, resource, resource_root,
---or the player/vehicle/pickup that sourced an event). Separate handles to the same
---element compare equal, so `source == dlmp.resource_root` works. `tostring` of a handle returns its kind and id
---(`"vehicle:5"`), a key that distinguishes an object from a vehicle with the same id.
---@class Element

---A connection awaiting the auth resource's decision. Only the resource named by `[auth] resource` in server.toml
---receives one, in `player_auth`. It is not a player yet, and no other resource knows about it. Once it is accepted,
---rejected, timed out or disconnected, every method but `id` returns `nil, err`.
---@class Pending
local Pending = {}

---The player id the connection receives once accepted; its `player_connect` handle has the same id.
---@return integer id
function Pending:id() end

---@return string|nil name, string|nil err
function Pending:name() end

---@return string|nil ip, string|nil err
function Pending:ip() end

---The opaque id of the credential the client's launcher proved to this server: the same for the same computer on this
---server, different on every other server. `nil` when the connection presented none (a client without a launcher). It
---identifies a device, not an account; no other part of the API exposes it.
---@return string|nil credential, string|nil err
function Pending:credential() end

---Admits the connection as a player of `account`; `player_connect` then fires for every resource. The account key
---(1..64 printable ASCII characters without spaces) names one player for good: never give it to anybody else, even
---after the account is deleted, so make it a random token stored with the account rather than a row number. The roles
---of the account act in the player's session; without a key the player is a guest and holds no role.
---@param account? string
---@return boolean|nil ok, string|nil err
function Pending:accept(account) end

---Confirms the session, for example after a second factor: the roles with `confirm` of the account the connection is
---accepted with act from the accept on. Confirming again changes nothing.
---@return boolean|nil ok, string|nil err
function Pending:confirm_roles() end

---Rejects the connection with `reason` (up to 64 bytes, shown to the player). No resource is notified of a player.
---@param reason? string
---@return boolean|nil ok, string|nil err
function Pending:reject(reason) end

---Opens a view of this resource (the login screen) on the waiting client. Takes the same spec and callbacks as
---`dlmp.open_view`; `view:player()` is nil until the connection is accepted. Until then, its page may also `fetch` the
---auth sites of `[[auth.providers]]` in server.toml, and nothing else outside its origin.
---@param spec table `{entry, input?, actions?}`
---@param callbacks? table `{on_ready?, on_action?, on_close?}`
---@return View|nil view, string|nil err
function Pending:open_view(spec, callbacks) end

---Returns a one-time ticket for the auth site `provider` of `[[auth.providers]]`, with the site's origin:
---`{ticket, origin}`. Send both to the login page. The page posts the ticket with the name and password to the site,
---which replies with a signed token (a JWT), and passes the token to `darqlinemp.submitAuth`. The core verifies the
---token and calls `on_identity(provider, subject)`: the site vouches that `subject` signed in, so map
---`(provider, subject)` to your account and accept. Any token consumes the ticket: a rejected token calls
---`on_identity(nil, reason)` (`invalid`, `audience`, `ticket`, `expired`), and a new ticket is required. A new ticket
---replaces the previous one and its callback. The resource never sees the token or the password.
---@param provider string
---@param on_identity fun(provider: string|nil, subject_or_reason: string)
---@return {ticket: string, origin: string}|nil grant, string|nil err
function Pending:web_auth(provider, on_identity) end

---A request a page of the auth resource sent with `darqlinemp.secure(action, fields)`. It travels over the secure
---control channel, encrypted and bound to the game connection, so it may carry a password or a one-time code. Only the
---resource named by `[auth] resource` receives one, in `auth_request`. Answer it once with `reply`, immediately or
---later; a request not answered within 30 seconds fails on the page as `timeout`.
---@class AuthRequest
local AuthRequest = {}

---What the page asked for: the name it passed, `[a-z0-9_]`, 1..32 bytes.
---@return string action
function AuthRequest:action() end

---The text fields the page passed, in order: up to 4, each up to 256 bytes. They may hold a password: never print or
---store one as it is.
---@return string[] fields
function AuthRequest:fields() end

---The connection that asked, while it waits for the login decision; `nil` once it is a player or gone.
---@return Pending|nil pending
function AuthRequest:pending() end

---The player that asked; `nil` while the connection waits for the login decision, and once it has left.
---@return Player|nil player
function AuthRequest:player() end

---Answers the request: `ok` and up to 8 strings of up to 512 bytes each reach the page as `{ok, fields}`. Returns
---`nil, err` when the request is no longer waiting (answered, cancelled by the page, timed out, or its connection is
---gone) or the fields do not fit.
---@param ok boolean
---@param fields? string[]
---@return boolean|nil ok, string|nil err
function AuthRequest:reply(ok, fields) end

---A connected player. Reads and actions go through the facade at call time, so
---a handle held across ticks never returns stale data (a disconnected player returns `nil, err`).
---A player id is reused after the player leaves, but a handle is not: it stays bound to its connection, `id()` still
---returns the old id, and actions affect no one, even if another player now holds that id.
---@class Player
local Player = {}

---@return integer id
function Player:id() end

---@return string|nil name, string|nil err
function Player:name() end

---@return boolean|nil alive, string|nil err
function Player:is_alive() end

---@return boolean|nil spawned, string|nil err
function Player:is_spawned() end

---True while the player's game is paused (its menu is open). Its body stays in place
---and its input is neutral.
---@return boolean|nil paused, string|nil err
function Player:is_paused() end

---Milliseconds since the player's input last changed, as the server judges it from the player's frames. A change is:
---
---- a key going down or up; a frozen player's keys do not count;
---- on foot, a turn of the player's own camera by more than 5°;
---- a move by more than 2 m horizontally of the body on foot, or of the vehicle at its wheel, unless the body rides on
---  something that carries it or the player is frozen.
---
---Turns and moves are measured from where the last change left the camera and the body, so a slow turn counts once it
---passes 5°. A passenger counts only by its keys. A paused game and a dead player show no input. When the server moves,
---seats, respawns or throws the player, or changes what its camera shows, the camera and the position do not count
---until 2 seconds after the player's client confirms the command, after the player arrives from a move or after its
---frames start the new life; after a freeze or its end, the keys do not count for as long. In an edit session, each
---move or turn of the free camera counts. The server takes no frames before the first spawn, so until then the count
---runs from the connection.
---@return integer|nil ms, string|nil err
function Player:idle_ms() end

---The player's health as tracked by the server. Commands can raise or lower it; the player's own frames and accepted
---damage can only lower it. Other players see the same value.
---@return number|nil health, string|nil err
function Player:health() end

---The player's armor as tracked by the server; works like `Player:health`.
---@return number|nil armor, string|nil err
function Player:armor() end

---@return integer|nil money, string|nil err
function Player:money() end

---Heading in degrees (the `teleport` convention), as of the player's latest sync.
---@return number|nil heading, string|nil err
function Player:heading() end

---Velocity in m/s (world axes), as of the player's latest sync while alive.
---@return number|nil x, number|string|nil y, number|nil z
function Player:velocity() end

---Whether the player is crouching, as of its latest sync while alive.
---@return boolean|nil ducked, string|nil err
function Player:is_ducked() end

---Whether the player is standing on something, as of its latest sync while alive.
---@return boolean|nil on_ground, string|nil err
function Player:is_on_ground() end

---The direction the player's camera faces, as a unit vector; zero before its first sync.
---@return number|nil x, number|string|nil y, number|nil z
function Player:camera_front() end

---The names of the keys the player holds: "forward", "backward", "left", "right", "sprint", "jump", "walk", "fire",
---"aim" (also reported while the game aims without the key), "crouch", "enter_exit", "look_behind", "look_left",
---"look_right", "handbrake", "horn", "vehicle_fire" and "nitro". A key is the game control of that name as the player
---bound it, reported whatever the player is doing: "horn" and "nitro" are reported on foot too, and "look_behind"
---follows the on-foot control on foot and the vehicle control in a vehicle. A dead, frozen or paused player holds none.
---The client reports the keys, so treat them as input, not as proof of what the game did. Consistent with
---`player_key_change`.
---@return string[]|nil keys, string|nil err
function Player:keys() end

---The smoothed round-trip time of the player's connection, in ms. The server measures it once a second with a keepalive
---and with every reliable event the player acknowledges, so it stays current for idle players too. An event that was
---lost and resent counts with the time until it arrived. The client can understate or overstate it, so treat it as
---advisory. `nil` without `err` before the first sample.
---@return integer|nil ping, string|nil err
function Player:ping() end

---The IP address of the player's connection, in the same text form as the `ip` of `player_connecting` and
---`Pending:ip`. A rejoin of the same device is a new connection with a new handle, which returns the new address.
---@return string|nil ip, string|nil err
function Player:ip() end

---Whether the roles that act in the player's session grant `right`: one of the server's rights or
---`"<resource>:<right>"`. Ask at every action and keep no copy of the answer: roles change while the player plays. A
---malformed name, an unknown right of the server and a right that a running resource does not declare raise an error;
---for a resource that is not running only the form is checked.
---@param right string
---@return boolean|nil holds, string|nil err
function Player:has_right(right) end

---Whether the rank that acts in the player's session is higher than the rank of `target`'s account (a player or an
---account key). The account's rank protects it whether or not its role acts in a session. Which actions need a higher
---rank than the target's is the resource's decision.
---@param target Player|string
---@return boolean|nil outranks, string|nil err
function Player:outranks(target) end

---The rank that acts in the player's session: 0 without a role with a rank, and until the auth resource confirms the
---session if that role has `confirm`.
---@return integer|nil rank, string|nil err
function Player:rank() end

---The roles the player's account holds, the one with a rank first; empty for a guest.
---@return string[]|nil roles, string|nil err
function Player:roles() end

---The key the auth resource accepted the player with; `nil` without `err` for a guest.
---@return string|nil account, string|nil err
function Player:account() end

---Confirms the player's session, for example after a second factor: each role with `confirm` of the account starts to
---act, and `player_role_change` with `"confirmed"` fires for it. Only the auth resource may call it (an error
---otherwise); confirming a confirmed session changes nothing.
---@return boolean|nil ok, string|nil err
function Player:confirm_roles() end

---What the player is doing in the world: "pre_spawn" (until its first spawn is confirmed), "on_foot", "driver",
---"passenger", "dead" (until the next spawn is confirmed), "spectating" (its camera follows a player wherever its body
---is, even while dead; use `player_death` and `Player:is_alive` for the state of the body).
---@return string|nil state, string|nil err
function Player:state() end

---The living player this player aims at, among those shown to it, as of its latest sync. This is a client claim that
---the server checks only for being near the camera ray, not for line of sight: do not base rewards or punishments on
---it. `nil` without `err` when there is none.
---@return Player|nil target, string|nil err
function Player:target() end

---Skin model and variant.
---@return integer|nil model, integer|string|nil variant
function Player:skin() end

---Wanted level set by `set_wanted`; kept across respawns, 0 for a new connection.
---@return integer|nil level, string|nil err
function Player:wanted() end

---@return integer|nil virtual_world, string|nil err
function Player:virtual_world() end

---Interior from the last `teleport`, spawn or respawn (0 = outside).
---@return integer|nil interior, string|nil err
function Player:interior() end

---@return integer|nil style, string|nil err
function Player:walking_style() end

---4 normal, 5 boxing, 6 kung fu, 7 knee-head, 15 grab-kick (the default), 16 elbow.
---@return integer|nil style, string|nil err
function Player:fighting_style() end

---What the player character wears, as a table of body slot to item name; empty slots are left out. The outfit is kept
---while the player wears another skin.
---@return table<string, string>|nil clothes, string|nil err
function Player:clothes() end

---The player's team (`set_team`), or nil with no error when it has none.
---@return Team|nil team, string|nil err
function Player:team() end

---False while the gamemode hides the player (`set_visible`). An edit session also hides it without changing this value.
---@return boolean|nil visible, string|nil err
function Player:is_visible() end

---True while the player's head is hidden (`set_headless`).
---@return boolean|nil headless, string|nil err
function Player:is_headless() end

---True while the player's controls are disabled (`set_frozen`).
---@return boolean|nil frozen, string|nil err
function Player:is_frozen() end

---True while the player is protected from the class of damage (`set_damage_proof`); for `"all"`, from both classes.
---@param class DamageProofClass An unknown name raises a Lua error.
---@return boolean|nil proof, string|nil err
function Player:is_damage_proof(class) end

---Whom the player passes through (`set_ghost`): `true` for everyone, `false` for nobody, a number for the group.
---@return boolean|integer|nil ghost, string|nil err
function Player:ghost() end

---True while the player may use the control (`set_control_enabled`); for `"all"`, while no control is disabled.
---@param control PlayerControl An unknown name raises a Lua error.
---@return boolean|nil enabled, string|nil err
function Player:is_control_enabled(control) end

---True while the player's voice is muted by `set_voice_muted`.
---@return boolean|nil muted, string|nil err
function Player:is_voice_muted() end

---How far the player's voice carries to the players nearby, in meters: the value of `dlmp.set_voice_distance`, or
---the server's `[voice] distance`.
---@return number|nil distance, string|nil err
function Player:get_voice_distance() end

---True while the player is speaking in voice chat: the server is receiving and relaying the player's voice. Always
---false for a player who may not transmit and on a server that runs without voice chat. The `player_voice` event
---reports each change.
---@return boolean|nil speaking, string|nil err
function Player:is_speaking() end

---Whether other players see this player's nametag; with `viewer`, whether that player sees it (a per-viewer setting
---takes precedence). Range and walls still apply on each client.
---@param viewer Player|nil
---@return boolean|nil visible, string|nil err
function Player:is_nametag_visible(viewer) end

---The text the player's nametag shows instead of its name; nil when it shows the name.
---@return string|nil text, string|nil err
function Player:nametag_text() end

---How far from the camera the player's nametag shows, in meters.
---@return number|nil distance, string|nil err
function Player:nametag_distance() end

---The player's color on its nametag and in the player list: the `set_color` value, otherwise its team's; nil means the
---theme's color.
---@return integer|nil color 0xRRGGBB, string|nil err
function Player:color() end

---The mod shop the player's vehicle is in: `"transfender"`, `"loco_low_co"` or `"wheel_arch_angels"`; nil outside one.
---@return string|nil shop, string|nil err
function Player:mod_shop() end

---What the player's camera shows: `"own"`, `"fixed"` or `"spectate"`.
---@return string|nil mode, string|nil err
function Player:camera_mode() end

---The player or vehicle its camera follows; nil unless it is spectating.
---@return Player|Vehicle|nil target, string|nil err
function Player:spectate_target() end

---True while the player is burning, as reported by its own client (set alight by `set_on_fire` or by any fire).
---Client-reported: do not base rewards or kills on it.
---@return boolean|nil on_fire, string|nil err
function Player:is_on_fire() end

---The player's special action (`set_special_action`). It ends on death, on respawn, or when the player's game ends it
---(dropping the jetpack with the enter key) or a seat; the cuffs end in neither, and stay on a passenger.
---@return SpecialAction|nil action, string|nil err
function Player:special_action() end

---The gravity that pulls the player's body, in game units: its own (`set_gravity`), otherwise the gravity of its world
---(`dlmp.set_world_gravity`); 0.008 is the game's default.
---@return number|nil gravity, string|nil err
function Player:gravity() end

---How drunk the player is (`set_drunk_level`), from 0 (sober) to 255.
---@return integer|nil level, string|nil err
function Player:drunk_level() end

---@alias PlayerStat "stamina"|"lung_capacity"

---A stat of the player's body (`set_stat`), 0..1000. An unknown name raises a Lua error.
---@param stat PlayerStat
---@return integer|nil value, string|nil err
function Player:stat(stat) end

---The rectangle the player is confined to (`set_world_bounds`) as `min_x, min_y, max_x, max_y`; nil when unbounded.
---@return number|nil min_x, number|nil min_y, number|nil max_x, number|nil max_y
function Player:world_bounds() end

---The vehicle this player occupies and its seat (0 = driver); nil when on foot.
---@return Vehicle|nil vehicle, integer|string|nil seat
function Player:vehicle() end

---What the player stands on, as its latest sync named it and the server accepted it: a vehicle roof, a train or a
---moving object, with the body's position in the carrier's axes (`x` to its right, `y` forward, `z` up, meters) and,
---on a train, the carriage (0 the locomotive, 1 the first carriage behind it). `nil` without `err` while the player
---stands on nothing of the server's, is in the air, sits in a vehicle, is frozen or is on its way to a teleport.
---@return Vehicle|Object|nil carrier, number|string|nil x, number|nil y, number|nil z, integer|nil carriage
function Player:carrier() end

---The RC vehicle this player drives remotely (`dlmp.set_remote_vehicle`); nil when there is none.
---@return Vehicle|nil rc, string|nil err
function Player:remote_vehicle() end

---The currently held weapon as `{weapon, slot, clip, total}`, or nil when unarmed.
---@return table|nil weapon, string|nil err
function Player:armed() end

---The stored inventory entry for a weapon type as `{weapon, slot, clip, total}`,
---or nil when the player does not have that type.
---@param weapon integer
---@return table|nil weapon, string|nil err
function Player:weapon(weapon) end

---Stored weapon skills as a table keyed by the 0..10 skill index that
---`set_weapon_skill` takes, each value 0..1000. Returns nil, err for a disconnected player.
---@return table<integer, integer>|nil skills, string|nil err
function Player:skills() end

---The stored current animation as a table, or nil when none is playing.
---@return table|nil animation, string|nil err
function Player:animation() end

---The player's world position.
---@return number x, number y, number z
function Player:position() end

---The distance in meters from the player to a point, or to a player or vehicle in the same virtual world and interior.
---A point belongs to no world, so the distance to it is measured from any. Returns `nil, err` when this or the other
---player has left or has not spawned yet, when the vehicle is gone, and when the player and the entity are in
---different virtual worlds or interiors. Raises unless given three numbers or a player or vehicle.
---@overload fun(self: Player, x: number, y: number, z: number): number|nil, string|nil
---@param entity Player|Vehicle
---@return number|nil distance, string|nil err
function Player:distance_to(entity) end

---The last reported position and facing of the player's edit-session camera. Client-reported, never authoritative.
---@return number|nil x, number|nil y, number|nil z, number|nil front_x, number|nil front_y, number|nil front_z
function Player:edit_camera() end

---Sends a server message to the player's chat: a string in the theme's text color, or colored runs. Control and format
---characters (a newline, a NUL, a bidi override) are removed, as from a chat line: send one message per line.
---@param message string|DlmpMessageRun[]
---@return boolean|nil ok, string|nil err
function Player:send_message(message) end

---Sends a chat line under the player's name to `recipients`: a list of players (players who left are skipped; the
---sender receives it only if listed) or `dlmp.root` for everyone. The text follows the same rules as player chat: no
---control or format characters, trimmed, cut to 1024 bytes; if nothing is left, fails with `nil, err`. Colored runs are
---not supported.
---@param recipients Player[]|Element
---@param text string
---@return boolean|nil ok, string|nil err
function Player:send_chat(recipients, text) end

---@param weapon integer
---@param ammo integer
---@param set_current? boolean
---@return boolean|nil ok, string|nil err
function Player:give_weapon(weapon, ammo, set_current) end

---Sets health, up or down (0..200); 0 kills. Fails with `nil, err` before the player's first frame of a life, while
---dead, and once the server has counted it dead (health 0, its vehicle blew up with it inside, a stealth kill on it).
---@param value number
---@return boolean|nil ok, string|nil err
function Player:set_health(value) end

---@param value number
---@return boolean|nil ok, string|nil err
function Player:set_armor(value) end

---Adds to health up to `max`, never lowering it; fails in the same cases as `Player:set_health`.
---@param amount number
---@param max number
---@return boolean|nil ok, string|nil err
function Player:add_health(amount, max) end

---@param amount number
---@param max number
---@return boolean|nil ok, string|nil err
function Player:add_armor(amount, max) end

---@param args SpawnArgs
---@return boolean|nil ok, string|nil err
function Player:spawn(args) end

---Sets where and when the player respawns after this death. The respawn places it in `args.interior` (0 = outside,
---the default); its virtual world is unchanged.
---@param args RespawnArgs
---@return boolean|nil ok, string|nil err
function Player:set_respawn(args) end

---Dresses the player in skin `model`: a skin of the game, or a ped model of a running resource from `dlmp.get_model`.
---`variant` (1..65535) picks the look of the game skins that vary; a resource ped model has no variations.
---@param model integer
---@param variant integer
---@return boolean|nil ok, string|nil err
function Player:set_skin(model, variant) end

---@param level integer
---@return boolean|nil ok, string|nil err
function Player:set_wanted(level) end

---Disconnects the player and shows it `reason` (optional, at most 64 bytes); `player_disconnect` follows with
---reason "kicked".
---@param reason? string
---@return boolean|nil ok, string|nil err
function Player:kick(reason) end

---Bans the player's IP address; see `dlmp.ban_ip`.
---@param reason? string
---@param seconds? integer
---@return boolean|nil ok, string|nil err
function Player:ban(reason, seconds) end

---@param weapon integer
---@return boolean|nil ok, string|nil err
function Player:take_weapon(weapon) end

---@param weapon integer
---@param ammo integer
---@param clip? integer
---@return boolean|nil ok, string|nil err
function Player:set_ammo(weapon, ammo, clip) end

---@return boolean|nil ok, string|nil err
function Player:clear_weapons() end

---@param weapon integer
---@return boolean|nil ok, string|nil err
function Player:set_armed_weapon(weapon) end

---Makes a living player on foot reload the firearm in hand (22..34, 38), with the game's reload animation and time.
---`player_weapon_reload` reports it as any other reload. Fails if the player holds no such weapon, the clip is full or
---there is no ammo outside the clip.
---@return boolean|nil ok, string|nil err
function Player:reload_weapon() end

---Sets one weapon-skill slot. `skill` is the 0..10 class index, `value` the
---0..1000 level. Stored state (persists across respawns); read it back with `skills`.
---@param skill integer
---@param value integer
---@return boolean|nil ok, string|nil err
function Player:set_weapon_skill(skill, value) end

---Moves the player; `args.interior` also becomes its interior. A player in a vehicle leaves it, and the vehicle stays
---where it is; to move both, use `dlmp.set_vehicle_position`. Fails from the player's death until its respawn is
---confirmed (`player_spawn`); choose where a dead player respawns with `set_respawn`.
---@param args TeleportArgs
---@return boolean|nil ok, string|nil err
function Player:teleport(args) end

---The waypoint on the player's map, as last changed by the player, by the game removing it on arrival, or by
---`set_waypoint`.
---@return number|nil x, number|nil y nil when there is none
function Player:waypoint() end

---Puts a waypoint on the player's map, replacing the player's own. Does not raise `player_waypoint` (one the client
---sent earlier may still arrive).
---@param x number -3000..3000
---@param y number -3000..3000
---@return boolean|nil ok, string|nil err
function Player:set_waypoint(x, y) end

---Removes the waypoint from the player's map. Does not raise `player_waypoint`.
---@return boolean|nil ok, string|nil err
function Player:clear_waypoint() end

---Moves the player to virtual world `vw` without changing its position. Players see only the players, vehicles and
---pickups in their own virtual world and interior. A seated player leaves its vehicle first; the vehicle stays in its
---world.
---@param vw integer
---@return boolean|nil ok, string|nil err
function Player:set_virtual_world(vw) end

---Stops this player's clock at its own time of day until `Player:reset_time`. Changes of the world clock skip the
---player in the meantime. A player who reconnects starts on the world clock.
---@param hour integer 0..23
---@param minute integer 0..59
---@return boolean|nil ok, string|nil err
function Player:set_time(hour, minute) end

---Returns this player to the world clock. Does nothing for a player already on it.
---@return boolean|nil ok, string|nil err
function Player:reset_time() end

---The time of day this player sees: its own from `Player:set_time`, otherwise the world clock's.
---@return integer|nil hour, integer|string|nil minute
function Player:time() end

---Gives this player its own weather until `Player:reset_weather`. Changes of the world weather skip the player in the
---meantime. A player who reconnects starts with the world weather.
---@param weather integer 0..22
---@return boolean|nil ok, string|nil err
function Player:set_weather(weather) end

---Returns this player to the world weather. Does nothing for a player who already has it.
---@return boolean|nil ok, string|nil err
function Player:reset_weather() end

---The weather this player sees: its own from `Player:set_weather`, otherwise the world weather.
---@return integer|nil weather, string|nil err
function Player:weather() end

---@param amount integer
---@return boolean|nil ok, string|nil err
function Player:set_money(amount) end

---@param delta integer
---@return boolean|nil ok, string|nil err
function Player:give_money(delta) end

---@param args AnimationArgs
---@return boolean|nil ok, string|nil err
function Player:apply_animation(args) end

---@return boolean|nil ok, string|nil err
function Player:clear_animations() end

---@param progress number
---@return boolean|nil ok, string|nil err
function Player:set_animation_progress(progress) end

---@param speed number
---@return boolean|nil ok, string|nil err
function Player:set_animation_speed(speed) end

---@param style integer
---@return boolean|nil ok, string|nil err
function Player:set_walking_style(style) end

---Sets the unarmed and brass-knuckle combo set; kept across respawns and skin changes.
---@param style integer 4 normal, 5 boxing, 6 kung fu, 7 knee-head, 15 grab-kick, 16 elbow
---@return boolean|nil ok, string|nil err
function Player:set_fighting_style(style) end

---Puts a clothing item on the player character in its body slot, replacing what the slot held. The player shows it while
---its skin is 0, and keeps it across respawns and skin changes. An item of the game is named as the clothing catalog
---names it, such as `"tshirtwhite"`; an item a running resource declares is `"<resource>.<item>"`.
---@param item string
---@return boolean|nil ok, string|nil err
function Player:wear_clothes(item) end

---Gives a body slot its default: `vest`, `player_face`, `jeansdenim` and `sneakerbincblk` for `torso`, `hair`, `legs`
---and `shoes`, nothing for the others.
---@param slot string `torso`, `hair`, `legs`, `shoes`, `tattoo_left_upper_arm`, `tattoo_left_lower_arm`, `tattoo_right_upper_arm`, `tattoo_right_lower_arm`, `tattoo_back`, `tattoo_left_chest`, `tattoo_right_chest`, `tattoo_stomach`, `tattoo_lower_back`, `necklace`, `watch`, `glasses` or `hat`
---@return boolean|nil ok, string|nil err
function Player:remove_clothes(slot) end

---Gives this player alone an image or a screen in place of a texture of its skin, seen by every player, until it is
---taken off with nil, the skin changes, the player leaves or the image's resource stops. `texture` is the game's texture
---name without `T_` and `_BC`, as `[textures]` in resource.toml names it (`"bfori_clothes"` also covers its variants), or
---a pattern of names where `*` stands for any run of characters and `?` for one (`"*_clothes"`); of the names and
---patterns that cover a surface, the exact name wins, then the base of a variant, then the pattern that sorts first. On
---a skin of a resource it is the name of a material of the model's glb (1..63 bytes). `image` is one of `[images]` or
---`[screens]` of the calling resource, or `"<resource>.<name>"` of a running resource. The texture of the player wins
---over a texture of its skin's model. A player holds up to 16 textures. Fails for a texture name that is not one, a
---material the resource skin lacks, an unknown image or screen, `"paintjob"` and a 17th texture. Nil takes a texture off by the name it was given, even
---when a reload of the skin's model took that material away.
---@param texture string
---@param image string|nil
---@return boolean|nil ok, string|nil err
function Player:set_texture(texture, image) end

---The textures `Player:set_texture` gave the player for its skin now, as a table of texture to `"<resource>.<image>"`.
---@return table<string, string>|nil textures, string|nil err
function Player:textures() end

---Draws effect `effect` (one of `[effects]` of the calling resource, or `"<resource>.<effect>"` of a running resource)
---over the surfaces of this player that draw `texture`, which names a texture or a material as `Player:set_texture`
---does, in place of an effect of its skin's model there; nil takes it off. Every player the player is shown to draws it
---over the player's images. A player holds up to 16 effects; a skin change takes them off. Fails for a texture name that
---is not one, a material the resource skin lacks, `"paintjob"`, an unknown effect, a scrolling effect and a 17th effect.
---@param texture string
---@param effect string|nil
---@return boolean|nil ok, string|nil err
function Player:set_effect(texture, effect) end

---The effects `Player:set_effect` gave the player for its skin now, as a table of texture to `"<resource>.<effect>"`.
---@return table<string, string>|nil effects, string|nil err
function Player:effects() end

---Shows this player the replacement of game model `model` that a running resource declares (`replaces` in
---resource.toml), or hides it from this player alone, who then sees the game's model. Without a call the player sees it
---as its `players` field says: every player for `"all"`, nobody for `"chosen"`. The choice lasts until the player leaves
---or the replacing resource stops, and any resource may make it. A player who does not see a replacement does not
---load it, though its files download with the resource. Fails when no running resource replaces `model`.
---@param model integer A game model number, as `replaces` names it.
---@param shown boolean
---@return boolean|nil ok, string|nil err
function Player:show_replacement(model, shown) end

---Whether this player sees the replacement of game model `model`. Fails when no running resource replaces it.
---@param model integer
---@return boolean|nil shown, string|nil err
function Player:is_replacement_shown(model) end

---Shows this player the texture `texture` of game model `model` that a running resource declares under `[textures]`,
---with its effect under `[effects]`, or hides them from this player alone, who then sees the game's texture. It works
---as `Player:show_replacement` does for replacements. Fails when no running resource retextures `texture` of `model` or
---puts an effect on it.
---@param model integer|nil A game model number, as `[textures]` names it; nil for a texture or an effect of no model.
---@param texture string The texture's name or pattern, as `[textures]` names it.
---@param shown boolean
---@return boolean|nil ok, string|nil err
function Player:show_retexture(model, texture, shown) end

---Whether this player sees the texture `texture` of game model `model`, nil for one of no model. Fails when no running
---resource retextures it or puts an effect on it.
---@param model integer|nil
---@param texture string
---@return boolean|nil shown, string|nil err
function Player:is_retexture_shown(model, texture) end

---Makes this player alone play clip `with`, `"<resource>.<block>/<clip>"` of `[animations]` of a running resource,
---wherever the game plays its clip `name` of block `lib` for the player: idle, walk, run, fight and weapon clips the game
---picks by itself. Every player sees it. A clip played with `apply_animation` is not replaced. The replacement lasts until
---it is restored, the player leaves or the resource of `with` stops; a skin change keeps it. A player holds up to 24
---replacements; a later call for the same clip of the game replaces the earlier one. Fails for a clip of the game named
---outside the form of block and clip names, an unknown `with` and a 25th replacement.
---@param lib string The game's block, such as `"ped"`.
---@param name string The game's clip, such as `"walk_civi"`.
---@param with string
---@return boolean|nil ok, string|nil err
function Player:replace_animation(lib, name, with) end

---Gives the player the game's clip `name` of block `lib` back, or every clip it replaced when called with no arguments.
---@param lib? string
---@param name? string
---@return boolean|nil ok, string|nil err
function Player:restore_animation(lib, name) end

---The clips of the game `Player:replace_animation` replaced for the player, as a table of `"<lib>/<name>"` to
---`"<resource>.<block>/<clip>"`.
---@return table<string, string>|nil replaced, string|nil err
function Player:replaced_animations() end

---Hides the player from other players or shows it again. Others receive no data about a hidden player: it leaves their
---stream and their spectating of it ends, though a resource's own blip or label on it remains. The player still sees
---itself, unless an edit session's free camera is active. Survives death; ends on disconnect. A seated player cannot be
---hidden, and a hidden player cannot take a seat.
---@param visible boolean
---@return boolean|nil ok, string|nil err
function Player:set_visible(visible) end

---Hides or restores the head; kept across skin changes, cleared on respawn.
---@param headless boolean
---@return boolean|nil ok, string|nil err
function Player:set_headless(headless) end

---A class of damage a player can be protected from. `"players"`: damage another player deals, with any weapon or
---vehicle: bullets, blows, ramming, running over, rotor blades, stealth kills, and the projectiles, explosions and fire
---credited to that player, including the explosion of a vehicle it destroyed and `dlmp.create_explosion`,
---`dlmp.create_fire` and `dlmp.create_projectile` with that player as the creator. Such an effect has its creator only
---for players who are shown the creator; for anyone else its damage is `"environment"`. `"environment"`: everything
---else: falls, drowning, fire and explosions with no player behind them, the player's own weapons, static actors and
---world weapons. `"all"`: both.
---@alias DamageProofClass "players"|"environment"|"all"

---Protects the player from a class of damage, or makes it vulnerable to it again; the other class stays as it is. The
---player's own game refuses such damage before it applies: no health or armor loss, no hit reaction, no choking, and no
---`player_damage`; a stealth kill on it is refused, and it survives the explosion of a vehicle it sits in when that
---explosion is of the class. A player protected from `"all"` does not catch fire (`set_on_fire` included); otherwise a
---fire whose damage it refuses goes out at once. Players who hit it still see the blood of their bullets.
---Damage the player's game applied before it received the protection (one network delay) is not credited either: its
---health drops with no `player_damage`. Protection does not limit `set_health` and `set_armor`: `set_health(0)` still
---kills. It does not protect the player's vehicle, and does not stop the player from hurting others.
---Kept through death and respawn; ends on disconnect. If set before the first spawn, it applies from that spawn on.
---Everyone the player is shown to can learn which classes it is protected from.
---@param class DamageProofClass An unknown name raises a Lua error.
---@param proof boolean
---@return boolean|nil ok, string|nil err
function Player:set_damage_proof(class, proof) end

---Lets the player pass through other players instead of colliding with them. `true`: through every player. A number: only
---through the players of the same group. `false`: collides again. Two players pass through each other when either has
---`true` or both have the same group. Groups are numbers from 1 to 4294967294 that you choose, shared by all resources.
---The vehicle the player drives takes the player's mode, with its trailer or the vehicle on its winch, and so does an RC
---the player drives; a passenger's own mode does not matter. Everything else stays solid: the world, objects, actors, and
---vehicles that nobody drives. A ram, a run-over and rotor blades do no damage between them; bullets, blows and explosions
---still do (`set_damage_proof` stops those).
---When the mode ends while two of them overlap, they become solid to each other once they are apart.
---Kept through death and respawn; ends on disconnect. If set before the first spawn, it applies from that spawn on.
---Everyone the player is shown to can learn its mode.
---@param ghost boolean|integer A value of another type, or a number that is not a whole one, raises a Lua error.
---@return boolean|nil ok, string|nil err
function Player:set_ghost(ghost) end

---Disables or restores the player's controls. A frozen player does nothing on its own, on foot or driving; the vehicle
---it drives is held still (except a train), and the gamemode can still teleport the player and seat it. Kept through
---death; respawn clears it, so freeze a new life from `player_spawn`. If set before the first spawn, it applies from
---that spawn on.
---@param frozen boolean
---@return boolean|nil ok, string|nil err
function Player:set_frozen(frozen) end

---A player control a gamemode can disable. `"fire"`: attacking with the player's own weapons: shooting, including a
---drive-by, throwing, punching, melee weapons, stealth kills and detonating satchels. `"aim"`: aiming a weapon, and a
---passenger leaning out of a vehicle for a drive-by. `"weapon_switch"`: changing the weapon in hand with the next and
---previous weapon keys, the quick slot keys and the weapon wheel. `"enter_exit"`: getting into any seat of a vehicle,
---taking an RC vehicle, and getting out of a vehicle or dropping the jetpack with the player's own key. `"sprint"`,
---`"jump"`, `"crouch"`: those actions. `"vehicle_fire"`: firing the weapons of the vehicle the player drives: guns,
---cannons, rockets and water cannons. `"all"`: every control above. Opening a parachute is none of them.
---@alias PlayerControl "fire"|"aim"|"weapon_switch"|"enter_exit"|"sprint"|"jump"|"crouch"|"vehicle_fire"|"all"

---Disables a control of the player, or all of them, or enables it again; the other controls stay as they are. The
---player's own game ignores a disabled control on the keyboard, the mouse and a gamepad, and the server refuses what
---only that control does: a shot, a blow, a throw, a stealth kill or a satchel detonation without `"fire"`; a stealth
---kill, a passenger's shot, a sniper rifle shot or a rocket launch without `"aim"`, which the game of a burning player
---then does not fire either; a shot of a vehicle's weapons, an aircraft's rocket, a water cannon spray or an RC
---detonation (except an RC Bandit's, which a crash also sets off) without `"vehicle_fire"`; and a request to get into a
---vehicle or to take an RC vehicle without
---`"enter_exit"`, a request still waiting for its event's handlers included. Other players see no sprint without
---`"sprint"`, no new crouch without `"crouch"`, no firing without `"fire"`, and `player:target()` returns nil without
---`"aim"`; `player:is_ducked()` follows the crouch they see. Disabling a control releases its keys at once
---(`player_key_change` reports them going up) and drops a tap of them that has not arrived yet; after that
---`player_key_change` and `player:keys()` do not report them. The server does not check the weapon in hand: take a
---weapon away when the player must not use it. Getting out of a vehicle is always accepted, since a fall off a bike or a
---burning vehicle throws the player out anyway. Walking stays; `set_frozen` takes every control away. Kept through death
---and respawn; ends on disconnect. If set before the first spawn, it applies from that spawn on.
---@param control PlayerControl An unknown name raises a Lua error.
---@param enabled boolean
---@return boolean|nil ok, string|nil err
function Player:set_control_enabled(control, enabled) end

---Mutes or unmutes the player's voice chat for everyone. A muted player still hears the others, and its client shows
---that it cannot transmit. The mute lasts for the connection, through death and respawn. It has no effect on a server
---that runs without voice chat.
---@param muted boolean
---@return boolean|nil ok, string|nil err
function Player:set_voice_muted(muted) end

---Shows or hides the player's nametag for every viewer without a per-viewer setting. Valid in any life state; kept
---across respawns and cleared on disconnect, like all nametag state.
---@param visible boolean
---@return boolean|nil ok, string|nil err
function Player:set_nametag_visible(visible) end

---Shows or hides the player's nametag for one viewer, overriding `set_nametag_visible`; nil removes the override.
---Cleared when either player disconnects.
---@param viewer Player
---@param visible boolean|nil
---@return boolean|nil ok, string|nil err
function Player:set_nametag_visible_for(viewer, visible) end

---Shows `text` on the player's nametag instead of its name; nil restores the name. One line; control and format
---characters are removed; must be under 64 bytes and not empty after removal.
---@param text string|nil
---@return boolean|nil ok, string|nil err
function Player:set_nametag_text(text) end

---Sets how far from the viewer's camera the player's nametag shows, in meters: above 0, at most 300; defaults to 70.
---@param distance number
---@return boolean|nil ok, string|nil err
function Player:set_nametag_distance(distance) end

---Sets the player's color on its nametag, in the player list, and in new chat lines and kill feed rows, the same for
---every viewer; it overrides the team's color. nil reverts to the team's color, or to the theme's without a team. Valid
---in any life state; kept across respawns, cleared on disconnect. Blips are not affected: pass `player:color()` to
---`dlmp.create_blip` or `Blip:set_color` to match.
---@param color integer|nil 0xRRGGBB
---@return boolean|nil ok, string|nil err
function Player:set_color(color) end

---Renames the player: 3 to 32 characters within 64 bytes of UTF-8, no control or format characters, words separated by
---a single plain space. The name must not be taken by another player, ignoring case and treating `_` as a space. Valid
---in any life state; lasts until the player disconnects (the next connection joins under its own name). Lines already
---in chat and the kill feed keep the old name.
---@param name string
---@return boolean|nil ok, string|nil err
function Player:set_name(name) end

---Shows a chat bubble with `text` above the player to other players for `time_ms`, wrapped onto several lines; a new
---bubble replaces the previous one. Control and format characters are removed; must be under 256 bytes and not empty
---after removal. Also shown while the nametag is hidden, with the nametag's range and wall rules applied to its own
---`distance`. The player does not see its own bubble.
---@param text string
---@param time_ms integer 1..3600000
---@param color integer|nil 0xRRGGBB; nil uses the theme's text color
---@param distance number|nil meters from the viewer's camera: above 0, at most 300; defaults to 70
---@return boolean|nil ok, string|nil err
function Player:set_chat_bubble(text, time_ms, color, distance) end

---Removes the player's chat bubble before it expires.
---@return boolean|nil ok, string|nil err
function Player:clear_chat_bubble() end

---Fixes the player's camera at a position, looking at a point, moving there from the current view over `transition_ms`
---(0 or nil: instantly; at most 60000). While any camera other than its own is active, the player has no control
---(`is_frozen` is unchanged), and vehicles, pickups and labels stream around the camera along its path instead of
---around the body. Kept through death; respawn ends it, so set it for a new life from `player_spawn`. If set before the
---first spawn, it applies from that spawn on. Both points must be within 100000 on each axis and at least 0.01 apart.
---@param x number
---@param y number
---@param z number
---@param look_x number
---@param look_y number
---@param look_z number
---@param transition_ms integer|nil
---@return boolean|nil ok, string|nil err
function Player:set_camera(x, y, z, look_x, look_y, look_z, transition_ms) end

---Makes this player's camera follow another player, on foot and in vehicles, or a vehicle, with or without anyone in
---it; the mouse orbits the target. The target must be in this player's world, and a player target must be spawned; it
---is shown to this player at any distance. A player target may die and respawn, and a vehicle may blow up and respawn.
---When the target leaves that world or the server, or the vehicle is destroyed, the camera returns to the player and
---`spectate_lost` fires. `prev` and `next` name actions from `dlmp.register_action`; the spectator panel shows their
---keys. Switching the target on a key press is up to the gamemode, with another `spectate`.
---@param target Player|Vehicle
---@param opts { prev: string|nil, next: string|nil }|nil
---@return boolean|nil ok, string|nil err
function Player:spectate(target, opts) end

---Returns the camera to the player and restores its controls, unless `set_frozen` is in effect.
---@return boolean|nil ok, string|nil err
function Player:reset_camera() end

---Moves the player to a team, or removes it from its team with nil. Valid in any life state; kept across respawns,
---cleared on disconnect.
---@param team Team|nil
---@return boolean|nil ok, string|nil err
function Player:set_team(team) end

---Sets a living player on foot on fire, or extinguishes it. The fire burns out on its own and water extinguishes it;
---its damage has no attacker.
---@param on_fire boolean
---@return boolean|nil ok, string|nil err
function Player:set_on_fire(on_fire) end

---"jetpack": flies; "hands_up": stands still with raised hands; "phone": walks with a phone to the ear; "dance1" to
---"dance4": dances in place in one of four styles, with the direction keys playing moves; "carry": walks with the arms
---held as if carrying something, without sprinting or jumping; "beer", "smoke", "wine", "sprunk": holds a beer bottle, a
---cigarette, a wine bottle or a Sprunk can, and the attack key takes a sip or a puff instead of a blow (each sip of beer
---raises the drunk level by 10, of wine by 15, at most once a second); "cuffed": hands cuffed behind the back, no
---weapons, blows or climbing, and a vehicle only as a passenger; "urinate": urinates in place.
---@alias SpecialAction "none"|"jetpack"|"hands_up"|"phone"|"dance1"|"dance2"|"dance3"|"dance4"|"carry"|"beer"|"smoke"|"wine"|"sprunk"|"cuffed"|"urinate"

---Sets a living player's special action, or ends it with "none". An action can start only on foot ("cuffed" also in a
---passenger seat) and replaces a playing animation; the player can drop a jetpack, and death and respawn end any action.
---An unknown name raises a Lua error; "cuffed" fails while the player drives an RC vehicle (take it back with
---`dlmp.remove_remote_vehicle` first). The server refuses the shots, throws, blows, stealth kills, satchel detonation,
---driver's seat and RC vehicles of a cuffed player. While a player holds an item, is cuffed or urinates, the server
---drops the attack and aim keys and the weapon from its frames, so other players see neither. Every other action is
---presentation only: the server does not prevent a player with raised hands, a phone, a dance or the carry pose from
---moving, sprinting, shooting or ending it.
---@param action SpecialAction
---@return boolean|nil ok, string|nil err
function Player:set_special_action(action) end

---Launches a living player on foot with a velocity in m/s (at most 100 in magnitude): its client applies it to the body
---once, and the game moves the body from there. An upward component lifts it off the ground.
---@param x number
---@param y number
---@param z number
---@return boolean|nil ok, string|nil err
function Player:set_velocity(x, y, z) end

---Sets the gravity of the player's body in game units, -0.1..0.1 (0.008 is the game's default); lower values make it
---jump higher and fall slower, 0 makes it float, and below 0 pulls it up. With nil the body falls with the gravity of
---whichever world it is in (`dlmp.set_world_gravity`), which is the default. Affects only its body: its vehicle and other
---players keep their world's gravity. Everyone sees it fall the same way. Kept through death and respawn.
---@param gravity number|nil
---@return boolean|nil ok, string|nil err
function Player:set_gravity(gravity) end

---Sets how drunk the player is, from 0 (sober) to 255; only its own client shows the effect. Kept until changed; a
---respawn resets it to sober.
---@param level integer
---@return boolean|nil ok, string|nil err
function Player:set_drunk_level(level) end

---Sets a stat of the player's body, 0..1000; both start at full. "stamina": how long it can sprint and swim fast;
---"lung_capacity": how long it can hold its breath under water. Kept through death and respawn.
---@param stat PlayerStat
---@param value integer
---@return boolean|nil ok, string|nil err
function Player:set_stat(stat, value) end

---Confines the player, and the vehicle it drives, to a rectangle of the world: its client puts it back at the edge,
---and the server clamps any position it reports to the edge. Kept through death and respawn.
---@param min_x number
---@param min_y number
---@param max_x number
---@param max_y number
---@return boolean|nil ok, string|nil err
function Player:set_world_bounds(min_x, min_y, max_x, max_y) end

---Removes the world bounds, so the player can go anywhere again.
---@return boolean|nil ok, string|nil err
function Player:clear_world_bounds() end

---Plays a game sound on the player's client; nobody else hears it. With a position, a world sound comes from that
---point; without one it plays at full volume wherever the player is. Interface sounds and music tracks ignore the
---position. A music track plays until its stop sound or until the player disconnects. The sound catalog lists the ids.
---In place of the position, a player, vehicle, object or actor makes a world sound move with that entity and stop
---when it is removed; the client plays nothing while the entity is out of its stream. Interface sounds and music
---tracks cannot follow an entity.
---@param sound integer
---@param x? number|Player|Vehicle|Object|Actor
---@param y? number
---@param z? number
---@return boolean|nil ok, string|nil err
function Player:play_sound(sound, x, y, z) end

---Plays an audio stream on the player's client, replacing the stream it was playing. With a position, the stream comes
---from that point and fades to silence at `distance`; without one it sounds the same everywhere. `source` is a URL,
---`http://` or `https://` with a DNS name or a public IPv4 address, at most 255 characters, or the path of an audio file
---(`mp3`, `aac`, `m4a`, `wav`, `flac`, `wma`) among this resource's client files. The client plays MP3, AAC, WAV, FLAC
---and WMA. It asks its player before it first connects to the host of a URL; a file comes from this server, so it plays
---without a question once the resource's client files have arrived. The player can turn streams off, so a successful
---call does not mean that the stream is heard.
---@param source string
---@param opts? AudioStreamOpts
---@return boolean|nil ok, string|nil err
function Player:play_audio_stream(source, opts) end

---Stops the audio stream on the player's client.
---@return boolean|nil ok, string|nil err
function Player:stop_audio_stream() end

---A world pickup owned by the resource that created it. It is removed when that resource stops, and with the player
---it is shown to. Only a player who is shown the pickup can touch it.
---@class Pickup
local Pickup = {}

---@return integer id
function Pickup:id() end

---@return number|nil x_or_nil, number|string|nil y_or_err, number|nil z
function Pickup:position() end

---Returns whether the pickup is shown to the player, as `show`, `hide` and `player` of `dlmp.create_pickup` decide. The
---player sees it only while in its virtual world and interior, and a collected pickup not before it respawns.
---@param player Player
---@return boolean|nil shown, string|nil err
function Pickup:is_shown_to(player) end

---Moves the pickup; its touch policy and respawn are unchanged. x and y must be within 4095 of the origin, and z
---within -200..4000.
---@param x number
---@param y number
---@param z number
---@return boolean|nil ok, string|nil err
function Pickup:set_position(x, y, z) end

---Shows the pickup to one player, or to everyone, which clears the per-player settings. A per-player setting is cleared
---when that player leaves. A pickup created with `player` accepts only that player here.
---@param player? Player
---@return boolean|nil ok, string|nil err
function Pickup:show(player) end

---Hides the pickup from one player, or from everyone, which clears the per-player settings. A hidden pickup is removed
---from the player's view and cannot be touched by that player. When it is shown again, a static pickup fires on the
---next touch even if the player never left it.
---@param player? Player
---@return boolean|nil ok, string|nil err
function Pickup:hide(player) end

---A 3D text label owned by the resource that created it. It is removed when that resource stops, and with the player
---or vehicle it is attached to or the player it is shown to. Actions on a removed label return `nil, err`.
---@class Label
local Label = {}

---@return integer id
function Label:id() end

---@return string|nil text, string|nil err
function Label:text() end

---Returns the color, 0xRRGGBB.
---@return integer|nil color, string|nil err
function Label:color() end

---Returns the label's position; for an attached label, its offset from the entity.
---@return number|nil x_or_nil, number|string|nil y_or_err, number|nil z
function Label:position() end

---Returns the player or vehicle the label is attached to, or nil for a label at a point.
---@return Player|Vehicle|nil entity, string|nil err
function Label:attached_to() end

---@param text string Up to 255 bytes; `\n` breaks lines.
---@return boolean|nil ok, string|nil err
function Label:set_text(text) end

---@param color integer 0xRRGGBB
---@return boolean|nil ok, string|nil err
function Label:set_color(color) end

---Moves the label; for an attached label, sets its offset from the entity.
---@param x number
---@param y number
---@param z number
---@return boolean|nil ok, string|nil err
function Label:set_position(x, y, z) end

---A map blip owned by the resource that created it. It is removed when that resource stops, and with the player or
---vehicle it is attached to or the player it is shown to. Actions on a removed blip return `nil, err`.
---@class Blip
local Blip = {}

---@return integer id
function Blip:id() end

---Returns the color, 0xRRGGBB.
---@return integer|nil color, string|nil err
function Blip:color() end

---Returns the blip's coordinate. Fails with `nil, err` for an attached blip, which follows its entity.
---@return number|nil x_or_nil, number|string|nil y_or_err, number|nil z
function Blip:position() end

---@return number|nil size, string|nil err
function Blip:size() end

---@return boolean|nil pulse, string|nil err
function Blip:is_pulsing() end

---@return boolean|nil short_range, string|nil err
function Blip:is_short_range() end

---Returns the draw distance in meters, or nil for a blip shown at any distance.
---@return number|nil draw_distance, string|nil err
function Blip:draw_distance() end

---Returns the player or vehicle the blip is attached to, or nil for a blip at a coordinate.
---@return Player|Vehicle|nil entity, string|nil err
function Blip:attached_to() end

---@param color integer 0xRRGGBB
---@return boolean|nil ok, string|nil err
function Blip:set_color(color) end

---Moves the blip to a coordinate. Fails with `nil, err` for an attached blip, which follows its entity.
---@param x number
---@param y number
---@param z number
---@return boolean|nil ok, string|nil err
function Blip:set_position(x, y, z) end

---@param size number 0.25..4, a multiplier of the dot's or icon's default size.
---@return boolean|nil ok, string|nil err
function Blip:set_size(size) end

---@param pulse boolean Pulses on the pause map; the radar never pulses.
---@return boolean|nil ok, string|nil err
function Blip:set_pulse(pulse) end

---@param short_range boolean Shown on the radar only while within radar range; the pause map always shows it.
---@return boolean|nil ok, string|nil err
function Blip:set_short_range(short_range) end

---@param draw_distance number|nil Meters, 1..20000: hidden from players farther away; nil shows it at any distance.
---@return boolean|nil ok, string|nil err
function Blip:set_draw_distance(draw_distance) end

---A gang zone: a colored world rectangle on the radar and the map, owned by the resource that created it (removed when
---that resource stops). Actions on a removed zone return `nil, err`.
---@class GangZone
local GangZone = {}

---@return integer id
function GangZone:id() end

---Returns the zone's rectangle of the world.
---@return number|nil min_x_or_nil, number|string|nil min_y_or_err, number|nil max_x, number|nil max_y
function GangZone:area() end

---Returns the color, 0xRRGGBB, and the alpha, 0..255.
---@return integer|nil color_or_nil, integer|string|nil alpha_or_err
function GangZone:color() end

---Returns the color the zone pulses to, or nil while it does not flash.
---@return integer|nil color, string|nil err
function GangZone:flash_color() end

---Returns whether `show` and `hide` show the zone to the player. The player sees it only while in its virtual world and
---interior.
---@param player Player
---@return boolean|nil shown, string|nil err
function GangZone:is_shown_to(player) end

---Moves the zone to this rectangle of the world.
---@param min_x number Below `max_x`.
---@param min_y number Below `max_y`.
---@param max_x number
---@param max_y number
---@return boolean|nil ok, string|nil err
function GangZone:set_area(min_x, min_y, max_x, max_y) end

---@param color integer 0xRRGGBB
---@param alpha? integer 0..255; if omitted, the current alpha is kept.
---@return boolean|nil ok, string|nil err
function GangZone:set_color(color, alpha) end

---Makes the zone pulse between its color and this one until `stop_flash`. Persists across `set_color`.
---@param color integer 0xRRGGBB
---@return boolean|nil ok, string|nil err
function GangZone:flash(color) end

---@return boolean|nil ok, string|nil err
function GangZone:stop_flash() end

---Shows the zone to one player, or to everyone, which clears the per-player settings. A per-player setting is cleared
---when that player leaves.
---@param player? Player
---@return boolean|nil ok, string|nil err
function GangZone:show(player) end

---Hides the zone from one player, or from everyone, which clears the per-player settings.
---@param player? Player
---@return boolean|nil ok, string|nil err
function GangZone:hide(player) end

---A removal of the game's own buildings, owned by the resource that created it (the buildings come back when that
---resource stops). `dlmp.restore_buildings` destroys it.
---@class BuildingRemoval
local BuildingRemoval = {}

---@return integer id
function BuildingRemoval:id() end

---A sea level of a world scope, owned by the resource that set it (the sea goes back when that resource stops).
---`dlmp.reset_sea_level` destroys it.
---@class SeaLevel
local SeaLevel = {}

---@return integer id
function SeaLevel:id() end

---A gravity of a world scope, owned by the resource that set it (the gravity goes back when that resource stops).
---`dlmp.reset_world_gravity` destroys it.
---@class WorldGravity
local WorldGravity = {}

---@return integer id
function WorldGravity:id() end

---The special properties of a virtual world and interior, owned by the resource that set them (reset when that resource
---stops). `dlmp.reset_world_properties` destroys them.
---@class WorldProperties
local WorldProperties = {}

---@return integer id
function WorldProperties:id() end

---How high jetpacks and aircraft fly in a virtual world and interior, owned by the resource that set it (reset when that
---resource stops). `dlmp.reset_world_ceilings` destroys it.
---@class WorldCeilings
local WorldCeilings = {}

---@return integer id
function WorldCeilings:id() end

---How fast the game runs in a virtual world and interior, owned by the resource that set it (reset when that resource
---stops). `dlmp.reset_world_game_speed` destroys it.
---@class WorldGameSpeed
local WorldGameSpeed = {}

---@return integer id
function WorldGameSpeed:id() end

---How the traffic lights work in a virtual world and interior, owned by the resource that set it (reset when that
---resource stops). `dlmp.reset_traffic_lights` destroys it.
---@class TrafficLights
local TrafficLights = {}

---@return integer id
function TrafficLights:id() end

---A checkpoint for one player, owned by the resource that created it (removed when that resource stops or the player
---leaves). Raises `checkpoint_enter` and `checkpoint_leave`. Reads on a removed checkpoint return `nil, err`.
---@class Checkpoint
local Checkpoint = {}

---@return integer id
function Checkpoint:id() end

---Whether its player is currently inside.
---@return boolean|nil inside, string|nil err
function Checkpoint:is_inside() end

---@return Player|nil player, string|nil err
function Checkpoint:player() end

---A marker drawn in the world: a cylinder, an arrow, a ring or a corona, owned by the resource that created it (removed
---when that resource stops or, for a marker of one player, when that player leaves). Raises `world_marker_enter` and
---`world_marker_leave`. Reads and writes on a removed marker return `nil, err`.
---@class WorldMarker
local WorldMarker = {}

---@return integer id
function WorldMarker:id() end

---@return WorldMarkerKind|nil kind, string|nil err
function WorldMarker:kind() end

---The players inside, as its events have told.
---@return Player[]|nil players, string|nil err
function WorldMarker:players() end

---@return number|nil x_or_nil, number|string|nil y_or_err, number|nil z
function WorldMarker:position() end

---@return number|nil size, string|nil err
function WorldMarker:size() end

---Returns the color, 0xRRGGBB, and the alpha, 0..255.
---@return integer|nil color_or_nil, integer|string|nil alpha_or_err
function WorldMarker:color() end

---Returns the point a ring faces.
---@return number|nil x_or_nil, number|string|nil y_or_err, number|nil z
function WorldMarker:target() end

---Players already inside or now inside get their events at once.
---@param x number
---@param y number
---@param z number
---@return boolean|nil ok, string|nil err
function WorldMarker:set_position(x, y, z) end

---@param size number Above 0, at most 100.
---@return boolean|nil ok, string|nil err
function WorldMarker:set_size(size) end

---@param color integer 0xRRGGBB
---@param alpha? integer 0..255; keeps the current one when omitted.
---@return boolean|nil ok, string|nil err
function WorldMarker:set_color(color, alpha) end

---The point a ring faces.
---@param x number
---@param y number
---@param z number
---@return boolean|nil ok, string|nil err
function WorldMarker:set_target(x, y, z) end

---A page from this resource's client files, shown on one player's client: it displays what the resource sends and
---offers the actions the resource declared. The resource decides everything; the page has no access to the game or the
---network. The page's script gets `darqlinemp`: `on(topic, function(data, revision))` receives each snapshot;
---`action(name, fields)` sends a flat object of booleans, numbers and strings (JSON up to 4 KiB; a burst of 20, then 10
---per second); `setInputRegions(rects)` sets the `{x, y, width, height}` pixel rectangles that capture the mouse in
---`regions` mode (up to 32; a burst of 60 calls, then 60 per second); `revision` holds the last snapshot's revision.
---Calls beyond these limits are dropped. `onTheme(function(theme))` receives the built-in UI's look from the client,
---immediately if the page already has it and on each change: `font`, `font_size`, `opacity`, `glow` and the `color_*`
---fields of `dlmp.ui_theme`. `onVoice(function(state))` receives the local player's voice chat transmit state the same
---way: `"idle"`, `"transmitting"`, or `"muted"` while the key is held but the game mode muted the player. The client's
---own transmit indicator stays on the screen whatever the page shows.
---Web storage lasts as long as the view. A login view (`Pending:open_view`) also has
---`submitAuth(token)`, which sends the token an auth site gave it to the game server (up to 1024 bytes; a burst of 3,
---then one every two seconds). A view of the auth resource also uses `secure(action, fields)`: it sends an action name
---and up to 4 strings over the server's secure control channel to that resource's `auth_request` handler and returns
---a promise of `{ok, fields}` (see `AuthRequest`; a burst of 5, then one every two seconds). In a view of any other
---resource the promise is rejected with `forbidden`.
---@class View
local View = {}

---@return integer id
function View:id() end

---The view's player; nil for a login view while its connection is still pending (`Pending:open_view`).
---@return Player|nil player
function View:player() end

---Whether the view is still on the player's screen.
---@return boolean open
function View:is_open() end

---Sends the page a snapshot of `topic`: `data` as JSON (sorted keys; an empty table becomes `[]`), up to 16 KiB. The
---page receives the latest complete snapshot of each topic, including snapshots sent before it loaded. `revision`, if
---given, becomes the view's revision; it must not be lower than the current one. From then on an action is accepted
---only at that revision, so an action from a page that has not yet seen the change is rejected. A snapshot is sent
---whole or not at all: it fails when the queue is full.
---@param topic string [a-z0-9_], 1..31 bytes
---@param data any Plain data: nil, booleans, finite numbers, UTF-8 strings, lists from 1 without holes and string-keyed tables, 32 levels deep at most.
---@param revision? integer
---@return boolean|nil ok, string|nil err
function View:send(topic, data, revision) end

---Closes the view; its callbacks are never called after that.
---@return boolean|nil ok, string|nil err
function View:close() end

---A team owned by the resource that created it (removed when that resource stops; its members are left without a team).
---The name is metadata for the gamemode. The color is used for its members' nametags and player list entries, unless
---`Player:set_color` set one. Reads and writes on a removed team return `nil, err`.
---@class Team
local Team = {}

---@return integer id
function Team:id() end

---@return string|nil name, string|nil err
function Team:name() end

---@return integer|nil color 0xRRGGBB, string|nil err
function Team:color() end

---@return boolean|nil friendly_fire, string|nil err
function Team:friendly_fire() end

---@param name string 1..64 bytes, no control characters
---@return boolean|nil ok, string|nil err
function Team:set_name(name) end

---@param color integer 0xRRGGBB
---@return boolean|nil ok, string|nil err
function Team:set_color(color) end

---With friendly fire off, members deal no damage of any kind to each other and cannot stealth kill each other;
---`player_damage` does not fire and a teammate is never the killer. Self-inflicted and environmental damage still
---count.
---Vehicles are not protected: a vehicle blown up by a teammate still kills its occupants, with no killer.
---@param friendly_fire boolean
---@return boolean|nil ok, string|nil err
function Team:set_friendly_fire(friendly_fire) end

---Returns the members in id order.
---@return Player[]|nil players, string|nil err
function Team:players() end

---A voice chat channel owned by the creating resource and removed when that resource stops. Its members hear each other
---at any distance, in any world and interior; each player talks into one of its channels with a key of its own. A
---player is in at most 8 channels and a channel has at most 128 members. Reads and actions on a removed channel return
---`nil, err`.
---@class VoiceChannel
local VoiceChannel = {}

---@return integer id
function VoiceChannel:id() end

---@return string|nil name, string|nil err
function VoiceChannel:name() end

---True when players near a member who talks into the channel hear that member too, as a voice nearby.
---@return boolean|nil nearby, string|nil err
function VoiceChannel:nearby() end

---True when dead, not yet spawned and spectating members may speak in the channel; otherwise only living members in
---the world speak. Every member hears the channel in any state.
---@return boolean|nil anyone_speaks, string|nil err
function VoiceChannel:anyone_speaks() end

---How members hear the channel's voices, as set at creation.
---@return VoiceChannelSound|nil sound, string|nil err
function VoiceChannel:sound() end

---Adds the player and raises `voice_channel_join`; a member already is left as it is. The player hears the channel
---within a tenth of a second. Fails when the channel has 128 members or the player is in 8 channels. Membership ends
---when the player disconnects.
---@param player Player
---@return boolean|nil ok, string|nil err
function VoiceChannel:add_player(player) end

---Takes the player out and raises `voice_channel_leave`; a player who is no member is left as it is. The player stops
---hearing and speaking in the channel within a tenth of a second.
---@param player Player
---@return boolean|nil ok, string|nil err
function VoiceChannel:remove_player(player) end

---Returns the members in the order they joined.
---@return Player[]|nil players, string|nil err
function VoiceChannel:players() end

---An invisible zone owned by the creating resource and removed when that resource stops. Raises `colshape_enter` and
---`colshape_leave`. Reads on a removed colshape return `nil, err`.
---@class Colshape
local Colshape = {}

---@return integer id
function Colshape:id() end

---Returns the players currently inside: alive, spawned and in the colshape's world.
---@return Player[]|nil players, string|nil err
function Colshape:players() end

---Returns the vehicles currently inside: not wrecked and in the colshape's world.
---@return Vehicle[]|nil vehicles, string|nil err
function Colshape:vehicles() end

---Returns the form in the format `create_colshape` accepts, without the world.
---@return ColshapeForm|nil form, string|nil err
function Colshape:form() end

---Replaces the form with one of any kind; this is also how a polygon gets new points. Occupancy is re-evaluated
---immediately and raises the colshape's events; setting the same form again does nothing. Players shown the outline
---see the new form.
---@param form ColshapeForm
---@return boolean|nil ok, string|nil err
function Colshape:set_form(form) end

---Shows the colshape's outline to the player; the client draws it during an edit session. By default, no player sees
---it. The setting is per player and ends when the player leaves. The outline does not reveal who is inside.
---@param player Player
---@return boolean|nil ok, string|nil err
function Colshape:show(player) end

---@param player Player
---@return boolean|nil ok, string|nil err
function Colshape:hide(player) end

---A model placed in the world by the server. It is removed when its creating resource stops or its parent is removed.
---It stays still and no client can break it until the server moves it. Reads and actions return `nil, err` once it is
---gone.
---@class Object
local Object = {}

---@return integer id
function Object:id() end

---@return integer|nil model, string|nil err
function Object:model() end

---Gives the object another model on every client: an object model of the game or of a running resource, as
---`dlmp.create_object` takes it. The object keeps its id, position, rotation, movement, parent, the objects attached to
---it and its scale. A broken object comes back whole, and every material slot shows the new model's own look, since slot
---numbers belong to a model. Fails for a model that cannot take the object's scale; set the scale to 1 first. Fails for
---the satchel's model (363) on an object attached to another object. Setting the current model succeeds and sends
---nothing.
---@param model integer
---@return boolean|nil ok, string|nil err
function Object:set_model(model) end

---Returns the current position, including during a movement; while attached, returns the offset from the parent.
---@return number|nil x_or_nil, number|string|nil y_or_err, number|nil z
function Object:position() end

---Returns the current rotation in degrees; while attached, it is relative to the parent.
---@return number|nil rx_or_nil, number|string|nil ry_or_err, number|nil rz
function Object:rotation() end

---@return boolean|nil moving, string|nil err
function Object:is_moving() end

---Where an object's movement ends and how fast it goes.
---@class ObjectMovement
---@field x number
---@field y number
---@field z number
---@field rx number The rotation it ends at, in degrees: its own when `Object:move` was given none.
---@field ry number
---@field rz number
---@field speed number Meters per second.

---Returns the movement `Object:move` started, or nil while the object stands.
---@return ObjectMovement|nil movement, string|nil err
function Object:movement() end

---What an object is attached to, and where.
---@class ObjectAttachment
---@field parent Player|Vehicle|Object
---@field bone? PedBone The bone of `Object:attach_bone`.
---@field x number Offset from the parent, or from the bone.
---@field y number
---@field z number
---@field rx number Rotation relative to the parent, or to the bone, in degrees.
---@field ry number
---@field rz number

---Returns what the object is attached to, or nil for a free object.
---@return ObjectAttachment|nil attachment, string|nil err
function Object:attachment() end

---@return boolean|nil broken, string|nil err
function Object:is_broken() end

---Breaks the object on every client at once, with the game's own debris, or restores it. Nothing else breaks an object:
---shots, explosions and vehicles leave it intact, and the gamemode decides, for example from `hit_object` of
---`player_weapon_fire`. Breaking never causes an explosion; for a barrel's blast, call `dlmp.create_explosion`. A
---broken object stays in the world without collision: shots pass through it, it can still move and carry objects, and
---players who arrive later see it broken. An object of a resource model draws its broken look instead of the game's
---debris and throws its pieces in front of the players who see it break. Fails for a model the game never breaks, a
---resource model without a broken look or pieces, and an object on a bone. Setting the current state succeeds and
---sends nothing.
---@param on boolean
---@return boolean|nil ok, string|nil err
function Object:set_broken(on) end

---Returns whether the object's collision is on, as `Object:set_collision` or `collision` of `dlmp.create_object` set it.
---@return boolean|nil on, string|nil err
function Object:has_collision() end

---Turns the object's collision on or off on every client. Without collision, players, vehicles and shots pass through
---the object, a player cannot stand on it, and an object moved into a player with `Object:set_position` or
---`Object:move` passes through them instead of pushing them away; the server counts no `hit_object` on it. A broken
---object, an object on a bone and an object of a weapon model have no collision whatever this says. Players who arrive
---later see the current state. Setting the current state succeeds and sends nothing.
---@param on boolean
---@return boolean|nil ok, string|nil err
function Object:set_collision(on) end

---@return number|nil scale, string|nil err
function Object:scale() end

---Shows the object at `scale` times its model's size on every client, from 0.1 to 10, around the model's origin. Its
---collision takes the same size: players stand on it and shots stop at it there, and `hit_object` counts hits within
---the new size. The game's lights and particles of the model are not shown while it is scaled. Objects attached to it
---keep their offsets, which do not scale. Fails for a model that keeps its own size (one with a damaged look of its
---own, one shown only at a time of day, or a resource model), when the object would be larger than the largest model of
---the game at its own size, and when 256 models at other sizes are in the world already: each model and size counts
---once, however many objects share them. Setting the current scale succeeds and sends nothing.
---@param scale number
---@return boolean|nil ok, string|nil err
function Object:set_scale(scale) end

---How a material slot of an object looks instead of its model's.
---@class ObjectMaterialLook
---@field color? integer 0xRRGGBB over the slot's material, as the game tints its own
---@field model? integer an object model whose material the slot wears
---@field model_slot? integer the slot of `model` it takes, 0..15; default 0, and only with `model`

---The look of material slot `slot` (0..15) of the object, or nil while it wears its model's own. Fails once the object
---is gone.
---@param slot integer
---@return ObjectMaterialLook|nil look, string|nil err
function Object:material(slot) end

---Gives material slot `slot` (0..15) of the object `look` on every client, or its model's own look with nil. A slot is
---one part of the model drawn with one material, numbered as the game's mesh numbers them; a crate has one, a vending
---machine five. With `model`, the slot wears that model's material of `model_slot` whole (texture, relief, shine) on its
---own shape; with `color`, its material is tinted, multiplying the texture as the game's colored materials do. Both
---tint the borrowed material. A glowing material (a sign, a screen) takes no color. A slot the object's model lacks, or
---a `model_slot` the source model lacks, keeps the model's own look. Other objects of the same model keep theirs. Fails
---for a slot above 15, a look with neither part, a color above 0xFFFFFF, a source that is not an object model, and when
---objects wear the materials of 64 models already: each source model counts once, however many objects share it. Setting
---the current look succeeds and sends nothing. A `model_slot` without `model` is a Lua error.
---@param slot integer
---@param look ObjectMaterialLook|nil
---@return boolean|nil ok, string|nil err
function Object:set_material(slot, look) end

---Gives this object alone an image or a screen in place of a texture of its model, seen by every player, until it is
---taken off with nil, the model changes, the object is destroyed or the image's resource stops. `texture` is the game's
---texture name without `T_` and `_BC`, as `[textures]` in resource.toml names it, or a pattern of names as
---`Player:set_texture` takes; on a model of a resource it is the name of a material of the model's glb (1..63 bytes). `image` is one of `[images]` or `[screens]` of the calling
---resource, or `"<resource>.<name>"` of a running resource. A screen shows its page; a player's client draws up to four
---pages at once, those nearest to the player, and the others keep their last frame. The texture of the object wins over
---a texture of its model. An object holds up to 16 textures. Fails for a texture name that is not one, a material the
---resource model lacks, an unknown image or screen, `"paintjob"` and a 17th texture. Nil takes a texture off by the name
---it was given.
---@param texture string
---@param image string|nil
---@return boolean|nil ok, string|nil err
function Object:set_texture(texture, image) end

---The textures `Object:set_texture` gave the object for its model now, as a table of texture to `"<resource>.<name>"`.
---@return table<string, string>|nil textures, string|nil err
function Object:textures() end

---Draws effect `effect` (one of `[effects]` of the calling resource, or `"<resource>.<effect>"` of a running resource)
---over the surfaces of this object that draw `texture`, which names a texture or a material as `Object:set_texture`
---does, in place of an effect of its model there; nil takes it off. A scrolling effect goes on an object only. An object
---holds up to 16 effects; a model change takes them off. Fails for a texture name that is not one, a material the
---resource model lacks, `"paintjob"`, an unknown effect and a 17th effect.
---@param texture string
---@param effect string|nil
---@return boolean|nil ok, string|nil err
function Object:set_effect(texture, effect) end

---The effects `Object:set_effect` gave the object for its model now, as a table of texture to `"<resource>.<effect>"`.
---@return table<string, string>|nil effects, string|nil err
function Object:effects() end

---Moves the object instantly and ends any movement without raising `object_move_end`. While attached, sets the offset
---from the parent.
---@param x number
---@param y number
---@param z number
---@return boolean|nil ok, string|nil err
function Object:set_position(x, y, z) end

---Rotates the object instantly and ends any movement without raising `object_move_end`.
---@param rx number Degrees, -3600..3600.
---@param ry number
---@param rz number
---@return boolean|nil ok, string|nil err
function Object:set_rotation(rx, ry, rz) end

---Moves the object at constant speed from its current position, replacing any running movement, and raises
---`object_move_end` when done. A player standing on it moves with it. Fails while attached or above 100 m/s.
---@param x number
---@param y number
---@param z number
---@param duration_ms integer 1..3600000
---@param rx? number Target rotation in degrees; if omitted, the rotation does not change.
---@param ry? number
---@param rz? number
---@return boolean|nil ok, string|nil err
function Object:move(x, y, z, duration_ms, rx, ry, rz) end

---Stops the object where it is, without raising `object_move_end`.
---@return boolean|nil ok, string|nil err
function Object:stop() end

---Attaches the object to a player (at the body's root; `attach_bone` attaches to a bone), a vehicle or an object, and
---the object takes the parent's scope. It stays attached through death and respawn; removing the parent removes the
---object. Ends any movement. Fails for a chain deeper than 8 levels, an attachment to itself, a parent on a bone, or an
---object of the satchel's model (363) on another object: clients drop the satchel from an object without collision, as
---the game drops a stuck satchel charge.
---@param parent Player|Vehicle|Object
---@param x? number Offset; defaults to 0, up to 1000 on each axis.
---@param y? number
---@param z? number
---@param rx? number Rotation relative to the parent in degrees; defaults to 0.
---@param ry? number
---@param rz? number
---@return boolean|nil ok, string|nil err
function Object:attach(parent, x, y, z, rx, ry, rz) end

---Attaches the object to a bone of the player's body: it follows that bone through every animation and stays attached
---through death, respawn and skin changes. The offset and rotation are in the bone's frame. Only clients know where the
---bone is, so the server streams the object and detaches it at the player's root. An object on a bone cannot carry
---objects. Ends any movement. Fails for an unknown bone.
---@param player Player
---@param bone PedBone
---@param x? number Offset in meters; defaults to 0, up to 1000 on each axis.
---@param y? number
---@param z? number
---@param rx? number Rotation relative to the bone in degrees; defaults to 0.
---@param ry? number
---@param rz? number
---@return boolean|nil ok, string|nil err
function Object:attach_bone(player, bone, x, y, z, rx, ry, rz) end

---@alias PedBone
---| "spine"
---| "head"
---| "neck"
---| "left_clavicle"
---| "right_clavicle"
---| "left_upper_arm"
---| "right_upper_arm"
---| "left_forearm"
---| "right_forearm"
---| "left_hand"
---| "right_hand"
---| "left_thigh"
---| "right_thigh"
---| "left_calf"
---| "right_calf"
---| "left_foot"
---| "right_foot"

---Detaches the object in place, keeping its world position and rotation; it stays in the parent's scope.
---@return boolean|nil ok, string|nil err
function Object:detach() end

---Attaches the object in place: the offset and rotation are chosen to keep its current pose in the world.
---@param parent Player|Vehicle|Object
---@return boolean|nil ok, string|nil err
function Object:attach_in_place(parent) end

---A server vehicle owned by the creating resource and removed when that resource stops. Reads return the server's state
---of the vehicle; on a removed vehicle they return `nil, err`.
---@class Vehicle
local Vehicle = {}

---@return integer id
function Vehicle:id() end

---Gives this vehicle alone an image or a screen in place of a texture of its model, seen by every player, until it is
---taken off with nil, the vehicle is destroyed or the image's resource stops. `"paintjob"` is a livery: the image covers
---the body as a paintjob does, under the vehicle's colors, and stands in for its paintjob while set. Any other `texture`
---is the game's texture name without `T_` and `_BC` (`"sabre92interior128"`) or a pattern of names as
---`Player:set_texture` takes (`"*glass*"`), or on a model of a resource the name of a
---material of its glb (1..63 bytes; the texture stays on that material through a reload of the model, and nil takes it
---off by that name even when the reload took the material away). `image` is one of `[images]` or `[screens]` of the
---calling resource, or `"<resource>.<name>"` of a running resource. The texture of the vehicle wins over a texture of its
---model. A vehicle holds up to 16 textures. Fails for a texture name that is not one, a material the resource model
---lacks, an unknown image or screen and a 17th texture.
---@param texture string
---@param image string|nil
---@return boolean|nil ok, string|nil err
function Vehicle:set_texture(texture, image) end

---The textures `Vehicle:set_texture` gave the vehicle, as a table of texture to `"<resource>.<image>"`.
---@return table<string, string>|nil textures, string|nil err
function Vehicle:textures() end

---Draws effect `effect` over the surfaces of this vehicle that draw `texture`, as `Player:set_effect` does for a player,
---in place of an effect of its model there; nil takes it off. A vehicle holds up to 16 effects. Fails for a texture name
---that is not one, a material the resource model lacks, `"paintjob"`, an unknown effect, a scrolling effect and a 17th
---effect.
---@param texture string
---@param effect string|nil
---@return boolean|nil ok, string|nil err
function Vehicle:set_effect(texture, effect) end

---The effects `Vehicle:set_effect` gave the vehicle, as a table of texture to `"<resource>.<effect>"`.
---@return table<string, string>|nil effects, string|nil err
function Vehicle:effects() end

---@return integer|nil model, string|nil err
function Vehicle:model() end

---Current position, as reported by the driver or, for a driverless vehicle that is pushed or rolling, as nearby players
---see it. Once the vehicle has moved, this is its origin; until then it is the point given to `dlmp.create_vehicle`, and
---after a respawn its respawn point (`Vehicle:respawn_point`).
---@return number|nil x, number|string|nil y, number|nil z
function Vehicle:position() end

---The distance in meters from the vehicle to a point, or to a player or vehicle in the same virtual world and
---interior, as `Player:distance_to` measures it. Returns `nil, err` when the vehicle is gone, and as
---`Player:distance_to` does for the other entity. Raises unless given three numbers or a player or vehicle.
---@overload fun(self: Vehicle, x: number, y: number, z: number): number|nil, string|nil
---@param entity Player|Vehicle
---@return number|nil distance, string|nil err
function Vehicle:distance_to(entity) end

---Heading in degrees, updated like the position.
---@return number|nil heading, string|nil err
function Vehicle:heading() end

---Rotation in degrees, in the form `dlmp.set_vehicle_rotation` accepts: pitch (nose up, -90 .. 90), roll (right side
---down) and heading. Updated like the position: until the vehicle has moved, it is level at its heading, or the rotation
---last set by `dlmp.set_vehicle_rotation`, whatever the slope the vehicle stands on.
---@return number|nil pitch, number|string|nil roll, number|nil heading
function Vehicle:rotation() end

---Velocity in m/s on the world axes, as last reported by the player driving (or syncing) it, or as last set.
---@return number|nil x, number|string|nil y, number|nil z
function Vehicle:velocity() end

---Turn velocity in rad/s about the world axes, sourced like `velocity`.
---@return number|nil x, number|string|nil y, number|nil z
function Vehicle:turn_velocity() end

---The vehicle's own gravity (`dlmp.set_vehicle_gravity`): the vector it falls by. Nil without an error while the vehicle
---follows the gravity of its world.
---@return number|nil x, number|string|nil y, number|nil z
function Vehicle:gravity() end

---Whether the vehicle is held still (`dlmp.set_vehicle_frozen` or a frozen driver).
---@return boolean|nil frozen, string|nil err
function Vehicle:is_frozen() end

---The last player who drove it, even if they have since exited; nil once that player has left the server.
---@return Player|nil player, string|nil err
function Vehicle:last_driver() end

---The number of players in the vehicle.
---@return integer|nil count, string|nil err
function Vehicle:occupant_count() end

---@return integer|nil color1, integer|string|nil color2
function Vehicle:colors() end

---The extras it shows, numbered from 1 (`dlmp.set_vehicle_variant`); an empty list when it shows none.
---@return integer[]|nil extras, string|nil err
function Vehicle:variant() end

---The player in `seat` (0 = driver); nil for an empty seat.
---@param seat integer
---@return Player|nil player, string|nil err
function Vehicle:occupant(seat) end

---Health as reported by the player driving it (or syncing it without a driver); 0 once it has exploded.
---@return number|nil health, string|nil err
function Vehicle:health() end

---True once the vehicle has exploded, until it respawns (`dlmp.respawn_vehicle` or its respawn delay).
---@return boolean|nil wrecked, string|nil err
function Vehicle:is_wrecked() end

---Seconds the vehicle may stand idle before the server respawns it; 0 means never (`dlmp.set_vehicle_respawn_delay`).
---@return integer|nil seconds, string|nil err
function Vehicle:respawn_delay() end

---Seconds until the server respawns the vehicle if nobody uses it before then, or nil while it is not counting: it is in
---use, nobody has used it since its spawn and it is no wreck, or it has no respawn delay.
---@return number|nil seconds, string|nil err
function Vehicle:respawn_in() end

---Where a respawn puts the vehicle: its creation point until `dlmp.set_vehicle_respawn_point` sets another.
---@return number|nil x, number|string|nil y_or_err, number|nil z, number|nil heading
function Vehicle:respawn_point() end

---Whether the engine is on (server state; the core never starts it on its own).
---@return boolean|nil on, string|nil err
function Vehicle:engine() end

---Whether the lights are on; they only shine while the engine is running.
---@return boolean|nil on, string|nil err
function Vehicle:lights() end

---Whether the doors are locked, so players cannot enter on their own.
---@return boolean|nil locked, string|nil err
function Vehicle:is_locked() end

---Whether the last command opened this door.
---@param door VehicleDoorName
---@return boolean|nil open, string|nil err
function Vehicle:door(door) end

---Whether its alarm is sounding (`dlmp.set_vehicle_alarm`).
---@return boolean|nil on, string|nil err
function Vehicle:alarm() end

---Whether it has a siren that the driver toggles with the horn (built into its model, or added with
---`dlmp.set_vehicle_has_siren`).
---@return boolean|nil has, string|nil err
function Vehicle:has_siren() end

---Whether it is damage-proof (`dlmp.set_vehicle_damage_proof`).
---@return boolean|nil proof, string|nil err
function Vehicle:is_damage_proof() end

---Whether its siren is on (toggled by the driver or by `dlmp.set_vehicle_siren`).
---@return boolean|nil on, string|nil err
function Vehicle:siren() end

---Whether its landing gear is down or on its way down, as its pilot last moved it or
---`dlmp.set_vehicle_landing_gear_down` set it. Fails for a vehicle whose landing gear does not retract (only the
---Rustler, Shamal, Hydra, Nevada, AT-400 and Andromada have one that does).
---@return boolean|nil down, string|nil err
function Vehicle:is_landing_gear_down() end

---Its turret's aim relative to the vehicle, in degrees: `yaw` from straight ahead (-180 .. 180, counterclockwise seen
---from above) and `pitch` (up is positive), as its driver last aimed it or `dlmp.set_vehicle_turret` set it. Fails for a model without a turret (only the Rhino, Firetruck and SWAT van have one).
---@return number|nil yaw, number|string|nil pitch
function Vehicle:turret() end

---How far its moving part is moved, from 0 (at rest) to 1 (fully moved): the Hydra's thrust nozzles (0 pointing back,
---1 pointing down), the boom of the tow truck and the farm tractor (1 fully lowered), the Dumper's bed, the Packer's
---ramp, the Dozer's blade, the Forklift's forks and the Andromada's cargo door. Updated from its driver (the boom also
---from the player syncing it, as the game moves it on a hitch) and by `dlmp.set_vehicle_moving_part`. Fails for a model without a moving part.
---@return number|nil position, string|nil err
function Vehicle:moving_part() end

---The installed components, one per kind (see `dlmp.vehicle_component_slot`).
---@return integer[]|nil components, string|nil err
function Vehicle:components() end

---Its paintjob (`dlmp.set_vehicle_paintjob`), or `nil` for plain colors.
---@return integer|nil paintjob, string|nil err
function Vehicle:paintjob() end

---Its number plate (`dlmp.set_vehicle_plate`), or `nil` when each client shows a random plate generated by the game.
---@return string|nil plate, string|nil err
function Vehicle:plate() end

---Its dirt level, 0 (clean) .. 15: the one it was created with or the last `dlmp.set_vehicle_dirt`.
---@return integer|nil level, string|nil err
function Vehicle:dirt() end

---Whether its taxi light is on (`dlmp.set_vehicle_taxi_light`).
---@return boolean|nil on, string|nil err
function Vehicle:taxi_light() end

---Its handling: every property `dlmp.set_vehicle_handling` sets, keyed by name (HANDLING.CFG units): the value set on the
---vehicle, else its model's profile (`dlmp.set_model_handling`), else the game's. `abs`, `steer_rear_wheels` and
---`handbrake_rear_wheel_steer` are booleans, `number_of_gears` an integer, `drive_type` `"fwd"`, `"rwd"` or `"awd"`.
---@return table<string, number|boolean|string>|nil handling, string|nil err
function Vehicle:handling() end

---The nitro charges left (0 without nitro): a nitro component comes with 2, 5 or 10, the driver uses one at a time, and
---the component is removed when the last one burns out (`dlmp.set_vehicle_nitro_charges`).
---@return integer|nil charges, string|nil err
function Vehicle:nitro_charges() end

---How its nitro burns (`dlmp.set_vehicle_nitro_mode`).
---@return NitroMode|nil mode, string|nil err
function Vehicle:nitro_mode() end

---Whether its nitro burns, as the last frame the server accepted from its driver shows. False without nitro and at once
---when the nitro component is removed. A charge counts as burnt out 25 s after it was lit (the longest a charge burns),
---even if no frame came since; held nitro burns only while the vehicle has a driver whose game is not paused, and a new
---driver's nitro burns from that driver's first frame.
---@return boolean|nil burning, string|nil err
function Vehicle:nitro_burning() end

---Whether it is locked for this player: the per-player lock (`dlmp.set_vehicle_locked_for`) if set, otherwise the
---vehicle's lock.
---@param player Player
---@return boolean|nil locked, string|nil err
function Vehicle:is_locked_for(player) end

---Whether this player sees the objective marker above it (`dlmp.set_vehicle_objective`).
---@param player Player
---@return boolean|nil on, string|nil err
function Vehicle:objective(player) end

---The player remotely driving this RC vehicle; nil if none.
---@return Player|nil player, string|nil err
function Vehicle:remote_controller() end

---Whether the fire key and crashes detonate this RC vehicle (`dlmp.set_vehicle_rc_detonation`).
---@return boolean|nil on, string|nil err
function Vehicle:rc_detonation() end

---The vehicle it tows; nil if none.
---@return Vehicle|nil trailer, string|nil err
function Vehicle:trailer() end

---The vehicle towing it; nil if it is not hitched.
---@return Vehicle|nil tractor, string|nil err
function Vehicle:tractor() end

---A helicopter's winch (`dlmp.set_vehicle_winch`); nil if none.
---@return VehicleWinch|nil winch, string|nil err
function Vehicle:winch() end

---The vehicle its winch carries; nil if none.
---@return Vehicle|nil cargo, string|nil err
function Vehicle:cargo() end

---The helicopter whose winch carries it; nil if none.
---@return Vehicle|nil heli, string|nil err
function Vehicle:lifter() end

---A train's speed in km/h in the direction it faces (negative = reversing), as last reported by its driver (or the
---player syncing it without a driver) or as set by the gamemode.
---@return number|nil kmh, string|nil err
function Vehicle:train_speed() end

---Whether a train faces clockwise along its track.
---@return boolean|nil clockwise, string|nil err
function Vehicle:train_clockwise() end

---Whether a train has derailed.
---@return boolean|nil derailed, string|nil err
function Vehicle:is_derailed() end

---Whether the game may derail a train when its driver takes a curve too fast (see `dlmp.set_train_derailable`).
---@return boolean|nil derailable, string|nil err
function Vehicle:is_derailable() end

---A train's distance along its track in meters from the track start, as last reported by its driver (or the player
---syncing it without a driver) or as set by `dlmp.set_train_position`; nil while the train is off its rails and until a
---player has reported where a new or respawned train stands.
---@return number|nil meters, string|nil err
function Vehicle:train_position() end

---The track a train is on (0..3; Unity Station in Los Santos lies on track 3, the main line), known as
---`Vehicle:train_position` is; nil when that is.
---@return integer|nil track, string|nil err
function Vehicle:train_track() end

---Visible damage as reported by the player driving it (or syncing it without a driver). Bikes, boats and aircraft are
---always intact.
---@return VehicleDamageStatus|nil status, string|nil err
function Vehicle:damage_status() end

---Which wheels are on the ground, as last reported by the player driving it (or syncing it without a driver): four
---entries for a car and any other four-wheeled vehicle (front-left, rear-left, front-right, rear-right; a helicopter's
---skids and a plane's landing gear count as wheels), two for a bike (front, rear). Nil without an error when there is
---no report from the last half second or the vehicle has no wheels (a boat, a train). With a driver at the wheel who is
---not paused, the reports are that driver's; otherwise they come from the player syncing the vehicle. A report counts
---only while its sender still controls the vehicle in the same way: a new driver or syncer, a paused driver,
---`dlmp.respawn_vehicle` and every gamemode transform (position, rotation, velocity, freeze) discard it, a report taken
---before the vehicle's physics ran in its new life or pose does not count, and a frozen vehicle reports none. A driver reports about 30 times a second;
---a vehicle without a driver reports only while it moves.
---@return boolean[]|nil wheels, string|nil err
function Vehicle:wheels_on_ground() end

---A loaded map: the elements it placed, looked up by their document ids, and its points as data.
---@class Map
local Map = {}

---The map's points of one kind, or all of them, as `{ id, kind, x, y, z, heading, interior, attrs }`.
---@param kind? string
---@return table[] points
function Map:points(kind) end

---The object with document id `id`; nil if unknown or already unloaded.
---@param id string
---@return Object|nil object
function Map:object(id) end

---The vehicle with document id `id`; nil if unknown or already unloaded.
---@param id string
---@return Vehicle|nil vehicle
function Map:vehicle(id) end

---The map's vehicles as `{ id, vehicle, attrs }`. Each vehicle has the map's `respawn_delay` (`Vehicle:respawn_delay`);
---acting on `attrs` is up to the gamemode.
---@return table[] vehicles
function Map:vehicles() end

---The pickup with document id `id`; nil if unknown or already unloaded.
---@param id string
---@return Pickup|nil pickup
function Map:pickup(id) end

---The map's pickups as `{ id, pickup, attrs }`; the gamemode implements each pickup's effect through `pickup_interact`.
---@return table[] pickups
function Map:pickups() end

---The label with document id `id`; nil if unknown or already unloaded.
---@param id string
---@return Label|nil label
function Map:label(id) end

---The map's labels as `{ id, label, attrs }`.
---@return table[] labels
function Map:labels() end

---The blip with document id `id`; nil if unknown or already unloaded.
---@param id string
---@return Blip|nil blip
function Map:blip(id) end

---The map's blips as `{ id, blip, attrs }`.
---@return table[] blips
function Map:blips() end

---The marker with document id `id`; nil if unknown or already unloaded.
---@param id string
---@return ObjectiveMarker|nil marker
function Map:marker(id) end

---The map's markers as `{ id, marker, attrs }`.
---@return table[] markers
function Map:markers() end

---The gang zone with document id `id`; nil if unknown or already unloaded.
---@param id string
---@return GangZone|nil zone
function Map:gang_zone(id) end

---The map's gang zones as `{ id, gang_zone, attrs }`.
---@return table[] gang_zones
function Map:gang_zones() end

---The colshape with document id `id`; nil if unknown or already unloaded.
---@param id string
---@return Colshape|nil colshape
function Map:colshape(id) end

---The map's colshapes as `{ id, colshape, attrs }`.
---@return table[] colshapes
function Map:colshapes() end

---The effect with document id `id`, playing until `unload`; nil if unknown or already unloaded.
---@param id string
---@return Effect|nil effect
function Map:effect(id) end

---The map's effects as `{ id, effect, attrs }`.
---@return table[] effects
function Map:effects() end

---The building removal with document id `id`; nil if unknown or already unloaded.
---@param id string
---@return BuildingRemoval|nil removal
function Map:building_removal(id) end

---The map's building removals as `{ id, building_removal, attrs }`.
---@return table[] building_removals
function Map:building_removals() end

---The map's checkpoint templates as `{ id, kind, x, y, z, radius, color, next, interior, attrs }`: `next` is the id of
---the template a race checkpoint points to, or nil. The map places none of them; `give_checkpoint` gives one to a
---player.
---@return table[] checkpoints
function Map:checkpoints() end

---The checkpoint template with document id `id`, in the same shape as `checkpoints` returns; nil if unknown.
---@param id string
---@return table|nil checkpoint
function Map:checkpoint(id) end

---Creates a checkpoint for the player from template `id`, in the map's world, pointing at its `next`. The checkpoint
---belongs to this resource; `unload` also removes it.
---@param id string
---@param player Player
---@return Checkpoint|nil checkpoint, string|nil err
function Map:give_checkpoint(id, player) end

---Creates the map's object, vehicle or pickup `id` anew in its document state, in the map's world: one marked
---`spawn = false` that `load_map` left out, or one already placed, which is removed first, so its old handles stop
---working. An object that the document attaches or hangs others on cannot be spawned alone, and one that objects were
---attached to since the load is refused until they are detached. Fails when the server has no room or an object's
---resource model is not running.
---@param id string
---@return Object|Vehicle|Pickup|nil entity, string|nil err
function Map:spawn(id) end

---Removes the live entity of the map's object, vehicle or pickup `id`; nothing to remove is not an error. `spawn`
---makes it again. Refused for an object that others hang on, as `spawn` is.
---@param id string
---@return boolean|nil ok, string|nil err
function Map:despawn(id) end

---A firing of a rule as `on_trace` hears it, or a report of the scenario that belongs to no firing (`report`).
---@class ScenarioTrace
---@field seq number The order the firings began in; a report sits after the firing under way.
---@field rule string|nil The rule's id; with `report`, the rule it is about, if any.
---@field name string|nil The rule's name, empty for none.
---@field event string|nil Its trigger's event.
---@field player Player|nil Whom it fired for; nil for nobody.
---@field failed_if integer|nil The condition of `if` that did not hold, or failed with `error`.
---@field failed_any boolean|nil None of the conditions of `any` held, or one failed with `error`.
---@field branch "do"|"else"|nil Which actions ran: `do` when the conditions held, `else` when they did not; nil when
---neither had any to run or a condition failed with `error`.
---@field done integer|nil The actions of `branch` that ran.
---@field failed_do integer|nil The action of `branch` that failed with `error`.
---@field error string|nil
---@field outcome "success"|"fail"|nil The outcome an action reached.
---@field ended boolean|nil The player's part or the scenario ended before the rest of the actions.
---@field report string|nil A report of no firing: a dropped signal or a rule that is off.

---Starts the map's scenario in this resource: its `start` rules fire at once, and the rules of the players the game
---mode adds with `Scenario:join` fire as they act. One instance runs at a time, and `unload` stops it. Fails when the map
---has no scenario or it is already running. A rule that names something the map lacks stays off, and an action that
---fails ends that firing of its rule; both go to the server log and to `on_error`. Raises a Lua error when a callback
---is not a function. `on_end` hears an outcome: for one player, who has left the scenario, or for everyone (`player`
---nil), when the scenario has stopped. `on_signal` hears the scenario's `signal` actions. `on_trace`, for an editor or a
---test, hears each firing once it is over, and each report that belongs to no firing (`ScenarioTrace`).
---@param opts? { on_end: (fun(outcome: "success"|"fail", player: Player|nil))|nil, on_signal: (fun(name: string, player: Player|nil))|nil, on_error: (fun(text: string))|nil, on_trace: (fun(entry: ScenarioTrace))|nil }
---@return Scenario|nil scenario, string|nil err
function Map:start_scenario(opts) end

---Removes everything the map placed or spawned and stops its scenario. Stopping the resource does the same.
function Map:unload() end

---A running scenario of a loaded map (`Map:start_scenario`).
---@class Scenario
local Scenario = {}

---Adds the player: per-player variables start from their initial values, and the `join` rules fire. A player who
---leaves the server leaves the scenario.
---@param player Player
---@return boolean|nil ok, string|nil err
function Scenario:join(player) end

---Removes the player: the `leave` rules fire, then the player's variables, timers, countdowns, worn objects and
---checkpoints go. A player who does not take part is no error.
---@param player Player
---@return boolean ok
function Scenario:leave(player) end

---Fires the scenario's `signal` rules named `name`, for the player or for nobody. Fails when the signal is dropped: it is
---sent again while its own rules run, or the event that led here sent 64 signals already.
---@param name string
---@param player? Player
---@return boolean|nil ok, string|nil err
function Scenario:signal(name, player) end

---The players taking part.
---@return Player[]
function Scenario:players() end

---@return boolean running
function Scenario:is_running() end

---Ends the scenario without firing `leave` rules: participants, timers, countdowns, worn objects and checkpoints go, the
---map's entities stay as they are.
function Scenario:stop() end

---A timer handle returned by `dlmp.set_timer`.
---@class Timer
local Timer = {}

---Cancels the timer; it will not fire again.
function Timer:cancel() end

---`false` after the last run, `cancel()` and the stop of the resource; a paused timer is active.
---@return boolean active
function Timer:is_active() end

---Milliseconds until the timer fires next, counted from the current server step; while it is paused, the time it has
---left; 0 once it is cancelled or done.
---@return integer ms
function Timer:remaining_ms() end

---Starts the countdown to the next run again from the full delay, counted from the current server step; the runs left
---stay. A paused timer stays paused with the full delay left. Returns `nil, err` once the timer has ended.
---@return true|nil ok
---@return string|nil err
function Timer:reset() end

---Pauses the timer: it does not run, and the time it had left waits for `resume()`. A timer that is due in the current
---server step and is paused before it runs does not run in that step unless it is resumed in the same step. Pausing a
---paused timer changes nothing. Returns `nil, err` once the timer has ended.
---@return true|nil ok
---@return string|nil err
function Timer:pause() end

---Resumes a paused timer: it runs once the time it had left has passed, counted from the current server step. Resuming
---a running timer changes nothing. Returns `nil, err` once the timer has ended.
---@return true|nil ok
---@return string|nil err
function Timer:resume() end

---`true` from `pause()` until `resume()`; `false` once the timer has ended.
---@return boolean paused
function Timer:is_paused() end

---A preset visual effect: smoke, a flare, dust or water, at a point or on a player or vehicle. Each client plays it
---only for show: it causes no damage or fire, has no collision and stops nothing. It is removed when its duration ends,
---when the player or vehicle it is on goes away, and when its creating resource stops. Reads return `nil, err` once it
---is gone.
---@class Effect
local Effect = {}

---@return integer id
function Effect:id() end

---@return EffectName|nil name, string|nil err
function Effect:name() end

---Where it plays, or its offset from the player or vehicle it is on.
---@return number|nil x_or_nil, number|string|nil y_or_err, number|nil z
function Effect:position() end

---How long it still plays, in milliseconds; nil for an effect that plays until it is destroyed.
---@return integer|nil ms, string|nil err
function Effect:remaining_ms() end

---An audio stream placed in the world, at a point or on a player, vehicle, object or actor. It is removed when the
---entity it is on goes away, when the only player who hears it leaves, and when its creating resource stops. Reads
---return `nil, err` once it is gone.
---@class Sound
local Sound = {}

---@return integer id
function Sound:id() end

---The URL it plays; nil for a sound that plays a file.
---@return string|nil url, string|nil err
function Sound:url() end

---The path of the client file it plays; nil for a sound that plays a URL.
---@return string|nil file, string|nil err
function Sound:file() end

---@return number|nil volume, string|nil err
function Sound:volume() end

---How far from its position it is heard, in meters.
---@return number|nil distance, string|nil err
function Sound:distance() end

---Where it plays, or its offset from the entity it is on.
---@return number|nil x_or_nil, number|string|nil y_or_err, number|nil z
function Sound:position() end

---The entity it is on; nil for a sound at a point.
---@return Player|Vehicle|Object|Actor|nil entity, string|nil err
function Sound:attached_to() end

---A character placed in the world by the server. It stands where the server puts it or sits in a vehicle, plays the
---animation the server sets, and holds, aims and fires a weapon. It takes no damage until `Actor:set_vulnerable` makes it
---vulnerable; the server keeps its health and armor. It is removed when its creating resource stops. Reads and actions
---return `nil, err` once it is gone.
---@class Actor
local Actor = {}

---@return integer id
function Actor:id() end

---Skin model and variant.
---@return integer|nil model, integer|string|nil variant
function Actor:model() end

---@return number|nil x_or_nil, number|string|nil y_or_err, number|nil z
function Actor:position() end

---@return number|nil degrees, string|nil err
function Actor:heading() end

---The current animation as a table with `lib`, `name`, `time_ms`, `looped` and `freeze`, or nil when none is playing.
---@return table|nil animation, string|nil err
function Actor:animation() end

---@param model integer A player skin, as `Player:set_skin` takes.
---@param variant? integer Skin variant (default 1).
---@return boolean|nil ok, string|nil err
function Actor:set_model(model, variant) end

---@param x number
---@param y number
---@param z number
---@return boolean|nil ok, string|nil err
function Actor:set_position(x, y, z) end

---@param degrees number From -360 to 360.
---@return boolean|nil ok, string|nil err
function Actor:set_heading(degrees) end

---Plays a named animation. A player who comes into range later sees it at the point it has reached. `interruptable`
---and `retain_state` have no effect on an actor.
---@param args AnimationArgs
---@return boolean|nil ok, string|nil err
function Actor:apply_animation(args) end

---@return boolean|nil ok, string|nil err
function Actor:clear_animations() end

---The weapon type in the actor's hands, 0 for none.
---@return integer|nil weapon, string|nil err
function Actor:weapon() end

---Puts a weapon in the actor's hands, 0 for none. Melee weapons (1-15) and hand guns up to the rifle (22-33) are
---allowed. It fires only while `Actor:set_firing` says so.
---@param weapon integer
---@return boolean|nil ok, string|nil err
function Actor:set_weapon(weapon) end

---Health, 0 once dead. A new actor has 100.
---@return number|nil health, string|nil err
function Actor:health() end

---Armor, which a hit takes first. A new actor has none.
---@return number|nil armor, string|nil err
function Actor:armor() end

---Sets the health of a living actor, 0 to 200; 0 kills it, and `actor_death` names the player of its last damage, if
---any. Fails on a dead actor: `Actor:respawn` stands it up.
---@param health number
---@return boolean|nil ok, string|nil err
function Actor:set_health(health) end

---Sets the armor of a living actor, 0 to 200. Fails on a dead actor.
---@param armor number
---@return boolean|nil ok, string|nil err
function Actor:set_armor(armor) end

---Whether the actor lies dead. A dead actor stays where it fell, for players who come into range later too, until
---`Actor:respawn` or removal.
---@return boolean|nil dead, string|nil err
function Actor:is_dead() end

---Stands the actor up where it is with 100 health and no armor, its weapon, aim, firing and animation kept; on a living
---actor it only restores its health and armor.
---@return boolean|nil ok, string|nil err
function Actor:respawn() end

---Whether players' weapons, blows, explosions and fire hurt the actor.
---@return boolean|nil vulnerable, string|nil err
function Actor:is_vulnerable() end

---Makes the actor take damage, or none (the default). The client of the player who dealt a hit reports it, and the
---server takes it only from a shot, a blow, an explosion or a fire of that player near the actor, capped by what that
---cause can deal; `actor_damage` and `actor_death` follow. A vehicle running into it does not hurt it.
---@param vulnerable boolean
---@return boolean|nil ok, string|nil err
function Actor:set_vulnerable(vulnerable) end

---Whether the actor fires at its aim target.
---@return boolean|nil firing, string|nil err
function Actor:is_firing() end

---Makes the actor fire its hand gun (22-33) at its aim target at the weapon's own pace, or stop. It fires while it
---stands, lives and aims, with unlimited rounds. Every client fires its own copy of each shot, with a small spread, and
---a player it hits confirms the damage: `player_damage` and `player_death` name the actor.
---@param firing boolean
---@return boolean|nil ok, string|nil err
function Actor:set_firing(firing) end

---What the actor wears while its model is 0, as `Player:clothes` gives it.
---@return table<string, string>|nil clothes, string|nil err
function Actor:clothes() end

---Puts a clothing item on the actor, as `Player:wear_clothes` does.
---@param item string
---@return boolean|nil ok, string|nil err
function Actor:wear_clothes(item) end

---Gives a body slot of the actor its default, as `Player:remove_clothes` does.
---@param slot string
---@return boolean|nil ok, string|nil err
function Actor:remove_clothes(slot) end

---Gives this actor alone an image in place of a texture of its model, as `Player:set_texture` does for a player; a model
---change takes the actor's textures off.
---@param texture string
---@param image string|nil
---@return boolean|nil ok, string|nil err
function Actor:set_texture(texture, image) end

---The textures `Actor:set_texture` gave the actor for its model now, as `Player:textures` gives them.
---@return table<string, string>|nil textures, string|nil err
function Actor:textures() end

---Draws effect `effect` over the surfaces of this actor that draw `texture`, as `Player:set_effect` does for a player; a
---model change takes the actor's effects off.
---@param texture string
---@param effect string|nil
---@return boolean|nil ok, string|nil err
function Actor:set_effect(texture, effect) end

---The effects `Actor:set_effect` gave the actor for its model now, as `Player:effects` gives them.
---@return table<string, string>|nil effects, string|nil err
function Actor:effects() end

---Makes this actor alone play clip `with` in place of the game's clip `name` of block `lib`, as
---`Player:replace_animation` does for a player; it lasts until it is restored, the actor is removed or the resource of
---`with` stops.
---@param lib string
---@param name string
---@param with string
---@return boolean|nil ok, string|nil err
function Actor:replace_animation(lib, name, with) end

---Gives the actor the game's clip back, or every clip it replaced, as `Player:restore_animation` does.
---@param lib? string
---@param name? string
---@return boolean|nil ok, string|nil err
function Actor:restore_animation(lib, name) end

---The clips of the game the actor plays a resource's clip in place of, as `Player:replaced_animations` gives them.
---@return table<string, string>|nil replaced, string|nil err
function Actor:replaced_animations() end

---Aims the actor's weapon at a player, whom it follows as they move, or at a point. Aiming at a player ends when that
---player leaves. An actor in a vehicle does not aim until it is out again.
---@overload fun(self: Actor, x: number, y: number, z: number): boolean|nil, string|nil
---@param player Player
---@return boolean|nil ok, string|nil err
function Actor:aim_at(player) end

---Lowers the actor's weapon.
---@return boolean|nil ok, string|nil err
function Actor:stop_aiming() end

---What the actor aims at: a player, or `x, y, z` for a point; nil when it does not aim.
---@return Player|number|nil player_or_x, number|string|nil y_or_err, number|nil z
function Actor:aim_target() end

---Sits the actor in a seat of a vehicle, leaving a seat it held before. The seat must be one of the vehicle's own
---(not a train carriage) and free. While the actor holds it, no player gets in there and the seat cannot be taken
---from it. The actor is seen where the vehicle is, keeps its seat when the vehicle respawns and stands at its own
---position again when the vehicle is destroyed.
---@param vehicle Vehicle
---@param seat? integer 0 is the driver (default).
---@return boolean|nil ok, string|nil err
function Actor:put_in_vehicle(vehicle, seat) end

---Stands the actor at its own position again.
---@return boolean|nil ok, string|nil err
function Actor:remove_from_vehicle() end

---The vehicle and seat the actor sits in; nil when it stands.
---@return Vehicle|nil vehicle, integer|string|nil seat_or_err
function Actor:vehicle() end

---A hitscan weapon that stands in the world on its own, with nobody holding it: a turret or a trap. It aims at a player,
---a vehicle or a point, or along its own rotation, and fires at its pace while `Weapon:set_firing` holds, and once for
---each `Weapon:fire`, with unlimited rounds. Every player it is shown to fires its own copy at the std skill tier, and
---the player a shot hits takes the damage: `player_damage` and `player_death` then have no attacker and give the
---weapon as their last argument, to the resource that created it only. It is removed when its creating resource
---stops. Reads and actions return `nil, err` once it is gone.
---@class Weapon
local Weapon = {}

---@return integer id
function Weapon:id() end

---The weapon type: 22..34 or 38.
---@return integer|nil weapon, string|nil err
function Weapon:weapon() end

---@return number|nil x_or_nil, number|string|nil y_or_err, number|nil z
function Weapon:position() end

---Its rotation in degrees, as an object's: with no aim it fires along its forward axis, which `rz` turns as a heading (0
---faces north) and `rx` tilts up.
---@return number|nil rx_or_nil, number|string|nil ry_or_err, number|nil rz
function Weapon:rotation() end

---@param x number
---@param y number
---@param z number
---@return boolean|nil ok, string|nil err
function Weapon:set_position(x, y, z) end

---@param rx number
---@param ry number
---@param rz number
---@return boolean|nil ok, string|nil err
function Weapon:set_rotation(rx, ry, rz) end

---Aims the weapon at a player or a vehicle, which it follows as they move, or at a point. Aiming at a player ends when
---that player leaves, at a vehicle when it is destroyed.
---@overload fun(self: Weapon, x: number, y: number, z: number): boolean|nil, string|nil
---@param target Player|Vehicle
---@return boolean|nil ok, string|nil err
function Weapon:aim_at(target) end

---Makes the weapon fire along its rotation again.
---@return boolean|nil ok, string|nil err
function Weapon:stop_aiming() end

---What the weapon aims at: a player or vehicle, or `x, y, z` for a point; nil when it fires along its rotation.
---@return Player|Vehicle|number|nil target_or_x, number|string|nil y_or_err, number|nil z
function Weapon:aim_target() end

---Makes the weapon fire at its pace, or stop.
---@param firing boolean
---@return boolean|nil ok, string|nil err
function Weapon:set_firing(firing) end

---@return boolean|nil firing, string|nil err
function Weapon:is_firing() end

---Fires one shot, whether or not it fires at its pace.
---@return boolean|nil ok, string|nil err
function Weapon:fire() end

---The time between two shots while it fires, in milliseconds.
---@return integer|nil ms, string|nil err
function Weapon:fire_interval() end

---Sets the time between two shots while it fires: 15..60000 ms, or `nil` for the game's own pace of the weapon.
---@param ms integer|nil
---@return boolean|nil ok, string|nil err
function Weapon:set_fire_interval(ms) end

---An on-screen marker made by `dlmp.create_objective_marker`.
---@class ObjectiveMarker
local ObjectiveMarker = {}

---@return integer
function ObjectiveMarker:id() end

---Returns the text as the server shows it: control characters are removed.
---@return string|nil text, string|nil err
function ObjectiveMarker:text() end

---Returns the color, 0xRRGGBB, or nil for the theme's accent color.
---@return integer|nil color, string|nil err
function ObjectiveMarker:color() end

---Returns the marker's coordinate. Fails with `nil, err` for an attached marker, which follows its entity.
---@return number|nil x_or_nil, number|string|nil y_or_err, number|nil z
function ObjectiveMarker:position() end

---Returns the player or vehicle the marker is attached to, or nil for a marker at a coordinate.
---@return Player|Vehicle|nil entity, string|nil err
function ObjectiveMarker:attached_to() end

---@param text string
---@return boolean|nil ok, string|nil err
function ObjectiveMarker:set_text(text) end

---@param color integer|nil 0xRRGGBB; `nil` uses the theme's accent color.
---@return boolean|nil ok, string|nil err
function ObjectiveMarker:set_color(color) end

---Fails for an attached marker, which follows its entity.
---@param x number
---@param y number
---@param z number
---@return boolean|nil ok, string|nil err
function ObjectiveMarker:set_position(x, y, z) end

---------------------------------------------------------------------------
-- The dlmp namespace
---------------------------------------------------------------------------

-- --- Resources ---

---@class Dlmp
---@field root Element The whole-server root of the element tree.
---@field resource Element This resource as an element.
---@field resource_root Element Root of this resource's owned elements.
---@field event_name string|nil Name of the event currently being dispatched.
---@field source Element|nil Source element of the current event.
---@field this_resource Element The resource whose callback is running.
---@field db DlmpDb|nil This resource's storage; present only when `resource.toml` has `[storage]`.
---@field http DlmpHttp HTTPS requests to other services.
---@field json DlmpJson JSON text to Lua values and back.
dlmp = {}

---Loads a resource-local Lua module by name and returns its value.
---Names map to `.lua` files under the resource directory: `"foo"` -> `foo.lua`,
---`"foo/bar"` -> `foo/bar.lua`. The value is cached per VM, so repeated requires
---return the same value and run the file once. Names are case-sensitive and may
---use only letters, digits, `_` and `-`, with `/` separating directories (no
---`..`, absolute or drive paths). Module bodies run with the SDK facade
---unreachable, exactly like the main script. This is not Lua's `package` system:
---no `package.path`, C modules or cross-resource requires.
---@param name string
---@return any module
function require(name) end

---Imports another resource's exports as a reload-safe proxy. Allowed for a resource listed in this resource's
---`[server] dependencies`, and for a running resource that lists this one in its own `[server] dependencies`; any other
---name raises a Lua error. The proxy resolves each `<function>` lazily by name at call time, so it keeps working across
---a reload of the imported resource; a proxy to a resource that depends on this one also checks on each call that it
---runs and still declares the dependency. A call into an unknown or not-running target, or a callee error, raises a Lua
---error (catch with `pcall`). Arguments and results must be plain data (no functions/userdata): handles do not cross VM
---boundaries, so pass ids.
---@param resource string
---@return table<string, fun(...):...> exports
function dlmp.import(resource) end

---The value of setting `name`, one of the settings this resource declares under `[settings]` in `resource.toml`; any
---other name raises an error. The value is the operator's from `[resources.settings.<resource>]` in `server.toml`, or
---the declared default, and stays the same while the resource runs: a change applies at the next start or
---`resource reload`. A `number` setting reads as a float, an `integer` one as an integer. Load-time code may call it.
---@param name string
---@return boolean|integer|number|string value
function dlmp.setting(name) end

---Reads a whole file of this resource's folder and returns its bytes as a string, such as JSON for `dlmp.json.decode`.
---The path is relative to the folder: segments of letters, digits, `_`, `-` and `.` separated by `/`, none of them `.`
---or `..`. Fails with `nil, err` for any other path, a missing file, a directory, a file over 4 MiB and a file whose
---links lead out of the folder; the error names the path, never what the file holds. The read is synchronous and
---counts against the callback's time limit. Load-time code may call it. A resource cannot write files: keep data it
---writes in `dlmp.db`.
---@param path string
---@return string|nil text, string|nil err
function dlmp.read_file(path) end

---The model number that model `model` of this resource, or of the running resource `resource`, holds: the models a
---resource declares under `[models]` in `resource.toml`, objects for `dlmp.create_object`, vehicles for
---`dlmp.create_vehicle` and skins for `Player:set_skin` and actors. The number is valid while that resource runs and can differ on its next start, so store the
---name, not the number.
---@param model string
---@param resource? string
---@return integer|nil
function dlmp.get_model(model, resource) end

---The model and resource names of the running resource model that holds model number `number`, the reverse of
---`dlmp.get_model`; nil for a number no running resource model holds, such as a model of the game.
---@param number integer
---@return string|nil model
---@return string|nil resource
function dlmp.get_model_name(number) end

---The names of the textures model `model` draws, as `[textures]` in resource.toml and `set_texture` of vehicles, players,
---actors and objects take them. For a game model a resource may retexture (an object or weapon model `dlmp.create_object`
---takes, a vehicle model or a skin other than 0) they are the game's texture names without `T_` and `_BC`, sorted, a
---base name standing for its `_var<N>` variants; a model whose mesh holds no named texture gives an empty list. For
---the number of a model of a running resource they are the names of its glb's materials in their order, unnamed ones
---left out. Nil for any other number. `"paintjob"`, the livery of a vehicle, is not listed.
---@param model integer
---@return string[]|nil textures
function dlmp.model_textures(model) end

---The width and height in pixels of texture `texture` of game model `model`, as the textures catalog lists them. The
---`rect` of an effect's `overlay` is in shares of the texture's width and height, so on `cj_sprunk_dirty` of model 955
---(512 x 1024) a square image takes a width share twice its height share. `texture` is a name
---`dlmp.model_textures(model)` returns, not a pattern or a variant's `_var<N>` name. Two textures of the game may share
---a name at different sizes; this is the size of the one the model draws. Nil for a texture the model does not draw
---and for a model of a resource, whose images are the resource's own files.
---@param model integer
---@param texture string
---@return integer|nil width
---@return integer|nil height
function dlmp.model_texture_size(model, texture) end

---Reads the models of the running resource `resource` from its folder again and puts the ones whose files changed in
---place, without a restart: model numbers stay, and the objects, vehicles, players and actors of those models change
---their look where they stand. The server reads and compiles the files off its loop, so the call returns at once and
---`callback` gets the result later: `callback(changed)` with the names of the models that changed (an empty list when
---none did), or `callback(nil, err)` when the reload failed and the running models stayed. It fails when a model's file
---breaks a limit, a model is added or removed, or a model's base, `replaces`, `players`, whether it can break, or a
---vehicle model's paintjobs or frames change; those take a restart of the resource. Any resource may call it.
---@param resource string
---@param callback? fun(changed: string[]|nil, err: string|nil)
---@return boolean|nil ok, string|nil err Fails while the models of `resource` are being read already.
function dlmp.reload_models(resource, callback) end

---Sets how far from the camera every player draws the objects of model `model`, and the game's own buildings of that
---number, in meters (1..750). `model` is an object model of the game, as `dlmp.create_object` takes it, or the number
---of an object model of a running resource from `dlmp.get_model`; vehicle, ped and weapon models are refused. A model
---has at most one draw distance: another resource's call fails, and the error names the resource that set it. The
---distance ends when this resource stops, and for a resource model when the resource that declares the model stops.
---The game's buildings draw no further than the detailed map around the camera whatever the distance. Changes only
---the look: collision and streaming stay as they are. At most 1024 models have a draw distance at a time.
---@param model integer
---@param meters number
---@return boolean|nil ok, string|nil err
function dlmp.set_model_draw_distance(model, meters) end

---Gives model `model` the game's own draw distance back. Nothing to do when no resource set one; fails when another
---resource set it.
---@param model integer
---@return boolean|nil ok, string|nil err
function dlmp.reset_model_draw_distance(model) end

---Sets the hours of the day every player draws the objects of model `model` between: from hour `on` (0..23) up to hour
---`off` (0..24, not `on`), through midnight when `off` is smaller; `0, 24` draws them all day. `model` is a timed object
---model of the game (lit windows, neon signs, night lamps) or the number of a running resource's object model that
---declares `hours`, from `dlmp.get_model`; any other model is refused. The game's map buildings of the number do not
---follow the hours. The call replaces this resource's own hours for the model, and the hours set last by any resource
---apply; `dlmp.reset_model_hours` or this resource's stop brings back the hours set before, or the model's own. An object
---keeps its collision all day. At most 1024 values exist at a time over every model and resource.
---@param model integer
---@param on integer
---@param off integer
---@return boolean|nil ok, string|nil err
function dlmp.set_model_hours(model, on, off) end

---Takes back the hours this resource set for model `model`: the hours set before apply again, or the model's own.
---Nothing to do when this resource set none.
---@param model integer
---@return boolean|nil ok, string|nil err
function dlmp.reset_model_hours(model) end

---Physical properties of a game object model, each optional: a property left out keeps the game's value.
---@class ModelPhysics
---@field mass number? Mass in kilograms, 1 .. 90000.
---@field turn_mass number? How hard the object is to turn, 0.001 .. 1000000.
---@field air_resistance number? The share of its speed the object keeps against the air at each step, 0 .. 1.
---@field elasticity number? How much the object bounces, 0 .. 1.
---@field submerged number? The percentage of the object under water when it floats, 1 .. 1000; above 100 it sinks.
---@field uproot_limit number? How hard a hit must be to tear a post-like object (a street lamp, a traffic light) off its base, 0 .. 100000.
---@field damage_multiplier number? How much damage a collision does to the object, 0 .. 100; 0 for none.
---@field fixed boolean? `true` keeps the object where it stands whatever hits it; such a model takes no `mass`.

---Gives game object model `model` the physical `properties` for every player: how the objects of the game's map that the
---game moves (lamp posts, fences, crates, barrels) move, fall and take damage. The objects already in the world and the
---ones created later take them; each player's game moves the map's objects on its own, as before. `model` is an object
---model of the game with physical properties; any other model, including a resource's model, is refused. The objects a
---server places stay fixed and protected whatever the model's properties. A model the game keeps in place has a mass and
---turn mass of 99999 and moves once it gets a `mass` (and turns once it gets a `turn_mass`). The call replaces this
---resource's own properties for the model, and the properties set last by any resource apply, whole: values of several
---resources do not merge. `dlmp.reset_model_physics` or this resource's stop brings back the properties set before, or
---the game's. An unknown property, a value of the wrong type or out of range, or `fixed` with a `mass` fails the call
---and changes nothing. At most 1024 values exist at a time over every model and resource.
---@param model integer
---@param properties ModelPhysics
---@return boolean|nil ok, string|nil err
function dlmp.set_model_physics(model, properties) end

---Takes back the physical properties this resource set for model `model`: the properties set before apply again, or the
---game's. Nothing to do when this resource set none.
---@param model integer
---@return boolean|nil ok, string|nil err
function dlmp.reset_model_physics(model) end

---Properties of a game surface, each optional: a property left out keeps the game's value.
---@class SurfaceProperties
---@field adhesion "rubber"|"hard"|"road"|"loose"|"sand"|"wet"? How the surface slides against other surfaces, tyres included.
---@field wet_grip number? How much the grip of tyres changes in full rain, -1 .. 1 in steps of 0.01: -0.25 takes a quarter of it away.
---@field skidmarks "normal"|"mud"|"sand"? The marks tyres leave on it.
---@field bullet_effect "none"|"sparks"|"sand"|"wood"|"dust"? What a bullet throws up where it hits; with `none` it leaves no hole or debris either.
---@field shoot_through boolean? Bullets pass through it.
---@field see_through boolean? The camera passes through it.
---@field steep_slope boolean? Characters cannot jump up it.
---@field climbable boolean? Characters can climb onto it.

---Gives game surface `surface` (a name of the catalog of surfaces, such as `"tarmac"` or `"wood_solid"`) the
---`properties` for every player: every collision of the surface takes them, the map's, the server's objects' and the
---resource models'. The players who join later get them before they enter the world. The call replaces this resource's
---own properties for the surface, and the properties set last by any resource apply, whole: values of several resources
---do not merge. `dlmp.reset_surface` or this resource's stop brings back the properties set before, or the game's. An
---unknown surface or property, a value of the wrong type or out of range fails the call and changes nothing. At most
---1024 values exist at a time over every surface and resource.
---@param surface string
---@param properties SurfaceProperties
---@return boolean|nil ok, string|nil err
function dlmp.set_surface(surface, properties) end

---Takes back the properties this resource set for surface `surface`: the properties set before apply again, or the
---game's. Nothing to do when this resource set none.
---@param surface string
---@return boolean|nil ok, string|nil err
function dlmp.reset_surface(surface) end

-- --- Storage ---

---@alias DlmpDbValue nil|boolean|integer|number|string
---@alias DlmpDbParams DlmpDbValue[] Positions 1..n, where n is the `n` field (`table.pack`) or the highest index; a nil in between is NULL.
---@alias DlmpDbRow table<string, DlmpDbValue> One row by column name; a NULL column is absent. Use `AS` to rename duplicate columns.

---The resource's own storage namespace. The server keeps one per resource and applies the resource's migrations for
---its backend (`[storage.migrations] sqlite = [...]`, `postgres`, `mysql`, `mariadb`, in order, each once; a migration
---must not be edited after it has run) before its scripts run. No resource can access another's. SQL is the dialect of
---the server's backend, named by `backend` (SQLite: `?` placeholders; PostgreSQL 16+: `$1`, `$2`..., and a result
---column other than a boolean, integer, floating-point, text or `bytea` type must be cast, as `created_at::text`; MySQL
---8.4+ and MariaDB 10.11+: `?`, no boolean type, and a result column other than an integer, floating-point, text, enum
---or binary type must be cast, as `CAST(created_at AS CHAR)`); a statement may read and change rows, but the schema
---changes only in a migration.
---
---Every call queues its request and returns immediately: `true`, or `nil, err` when 256 requests are already waiting.
---The result reaches the callback in a later server step, in request order; a stopped resource receives no callbacks,
---but its queued writes still run. Inside a `dlmp.async` task, the `_await` variants queue the same requests and
---return the result instead. A malformed argument (a table or non-UTF-8 string parameter, SQL over 64 KiB, more than
---256 parameters) raises an error. Limits: 10 000 rows and 16 MiB per result, 1 MiB per value, 5 s per statement or
---transaction.
---@class DlmpDb
---@field backend "sqlite"|"postgres"|"mysql"|"mariadb" The server's storage backend, whose SQL dialect the statements use.
local DlmpDb = {}

---Runs one statement and passes its rows to `callback(rows)`, or calls `callback(nil, err)`.
---@param sql string
---@param params? DlmpDbParams
---@param callback fun(rows: DlmpDbRow[]|nil, err: string|nil)
---@return true|nil ok
---@return string|nil err
function DlmpDb.query(sql, params, callback) end

---Runs one statement that returns no rows and calls `callback(changed_rows)` or `callback(nil, err)`. Without a
---callback, a failure is written to the server log. A row the statement matched counts even when its values stay the
---same; on MySQL and MariaDB, `INSERT ... ON DUPLICATE KEY UPDATE` counts 2 for each row it updates, and `REPLACE` 2
---for each row it replaces.
---@param sql string
---@param params? DlmpDbParams
---@param callback? fun(changes: integer|nil, err: string|nil)
---@return true|nil ok
---@return string|nil err
function DlmpDb.exec(sql, params, callback) end

---Runs 1..256 statements as one transaction (all or none), then calls `callback(true)` or `callback(nil, err)`, where
---`err` gives the number of the failed statement. No Lua runs between statements, so put conditions in the SQL
---(`WHERE money >= ?`).
---@param statements { [1]: string, [2]: DlmpDbParams|nil }[]
---@param callback? fun(ok: true|nil, err: string|nil)
---@return true|nil ok
---@return string|nil err
function DlmpDb.transaction(statements, callback) end

---`query` for a `dlmp.async` task: suspends the task until the statement has run and returns its rows, or `nil, err`.
---A full queue returns `nil, err` at once. Raises outside a task and where the task cannot suspend: inside a function
---the server or a library calls back, such as an export or a `table.sort` comparator.
---@param sql string
---@param params? DlmpDbParams
---@return DlmpDbRow[]|nil rows
---@return string|nil err
function DlmpDb.query_await(sql, params) end

---`exec` for a `dlmp.async` task: suspends the task and returns the number of changed rows, or `nil, err`. Where it
---can be called is as for `query_await`.
---@param sql string
---@param params? DlmpDbParams
---@return integer|nil changes
---@return string|nil err
function DlmpDb.exec_await(sql, params) end

---`transaction` for a `dlmp.async` task: suspends the task and returns `true` once the batch committed, or `nil, err`
---when nothing of it was applied. Where it can be called is as for `query_await`.
---@param statements { [1]: string, [2]: DlmpDbParams|nil }[]
---@return true|nil ok
---@return string|nil err
function DlmpDb.transaction_await(statements) end

-- --- Tasks ---

---Starts a task: runs `fn(...)` at once, until it first waits in an `_await` call (`dlmp.db.query_await`,
---`dlmp.http.request_await`) or in `dlmp.sleep`, or ends.
---The server resumes the task with each answer in a later step, as a callback of its own: a fresh 1 s time limit, no
---`dlmp.event_name` or `dlmp.source`. The world may change while the task waits, so check again what it relies on;
---a handle of an element that is gone answers `nil, err`.
---
---An error that escapes the task ends it and is logged with a traceback; it never reaches the caller. A task started
---while the auth resource handles `player_auth`, or by such a task, signs that connection in: its error turns the
---connection away, and the task is dropped when the connection ends first. Once the resource accepts or rejects the
---connection, the task goes on without signing it in.
---Nothing waits for a task: a refusable event, an export, `resource_start` and `resource_stop` finish without it. A
---stop or reload drops the resource's tasks; they never resume. The storage requests they queued still run; their HTTP
---requests are aborted.
---@param fn fun(...)
---@param ... any Passed to `fn`.
---@return true|nil ok
---@return string|nil err When 256 tasks of the resource are already waiting, a task that runs now counted.
function dlmp.async(fn, ...) end

---Suspends the task for `ms` milliseconds and returns nothing; a wait below 50 ms is raised to 50 ms, like a timer's
---delay. The time counts from the current server step, and the server resumes the task, as a callback of its own,
---when that time comes, together with the timers due then. A stop or reload of the resource drops the task, so the code
---after the wait never runs. Outside a `dlmp.async` task, or where Lua cannot suspend (a function the server calls
---back, an export, the comparator of `table.sort`), it raises.
---@param ms integer
function dlmp.sleep(ms) end

-- --- HTTP ---

---@class DlmpHttpRequest
---@field url string `https://host[:port]/path?query`, at most 2048 bytes. The path and query are ASCII, percent-encoded where needed (`dlmp.url_encode` encodes one value); the fragment is not sent.
---@field method? "GET"|"HEAD"|"POST"|"PUT"|"PATCH"|"DELETE" Defaults to `"GET"`.
---@field headers? table<string, string> Up to 32 headers by name, each of printable ASCII and at most 4 KiB. `User-Agent` defaults to `DarqlineMP-server/<version>`.
---@field body? string Up to 1 MiB of bytes; GET and HEAD take none.
---@field timeout? number Seconds the whole request may take, over 0 and at most 60. Defaults to 10.

---@class DlmpHttpResponse
---@field status integer The HTTP status. Every status is a response: a `404` or a `302` is not an error.
---@field headers table<string, string> By lowercase name, as the bytes the server sent; a repeated header is joined with `", "`.
---@field body string The body as bytes, up to 4 MiB; empty for HEAD, `204` and `304`.

---HTTPS requests to other services: webhooks, web APIs, a backend of your own. A request goes only to an `https://` URL
---and only to a public internet address: the server resolves the host and connects only to its public addresses, so a
---host that is loopback (`localhost`), private, link-local (cloud metadata) or otherwise not public fails with
---`<host> has no public address`. The server checks the certificate against the usual web roots, speaks HTTP/1.1 and
---does not follow redirects: a `3xx` response comes back with its `location` header.
---
---Every call starts its request and returns immediately: `true`, or `nil, err` when 16 requests of the resource are
---already waiting. The response reaches the callback in a later server step, with no `dlmp.event_name` or
---`dlmp.source`; a network or TLS failure, a timeout or a response over the limits gives `nil, err`. Inside a
---`dlmp.async` task, `request_await` starts the same request and returns the response instead. A malformed request (an
---unknown field, a URL that is not `https://`, a value over its limit) raises an error. The server sets
---`Host`, `Content-Length` and `Connection` and refuses them in `headers`, with `Transfer-Encoding`, `TE`, `Trailer`,
---`Upgrade`, `Keep-Alive`, `Expect` and `Proxy-Connection`. A stop or reload aborts the resource's requests: their
---callbacks never run.
---@class DlmpHttp
local DlmpHttp = {}

---Starts `request` and calls `callback(response)`, or `callback(nil, err)` when there is no response. Without a
---callback, a failure is written to the server log with the host, never the path or query.
---@param request DlmpHttpRequest
---@param callback? fun(response: DlmpHttpResponse|nil, err: string|nil)
---@return true|nil ok
---@return string|nil err
function DlmpHttp.request(request, callback) end

---`request` for a `dlmp.async` task: suspends the task until the response and returns it, or `nil, err`. A full queue
---returns `nil, err` at once. Where it can be called is as for `dlmp.db.query_await`.
---@param request DlmpHttpRequest
---@return DlmpHttpResponse|nil response
---@return string|nil err
function DlmpHttp.request_await(request) end

---Encodes `bytes` as Base64 (RFC 4648): the standard alphabet with `=` padding, or with `url` the URL-safe alphabet
---(`-` and `_` for `+` and `/`) without padding, as in JWT and many web APIs. For `Authorization: Basic`, encode
---`"user:password"`.
---@param bytes string Any bytes, up to 4 MiB.
---@param url? boolean
---@return string|nil text, string|nil err When `bytes` is over 4 MiB.
function dlmp.base64_encode(bytes, url) end

---Decodes Base64 `text` in the form `dlmp.base64_encode` writes, strictly: the standard alphabet needs its `=` padding
---to a multiple of 4 characters, the URL-safe one (`url`) takes no `=`, and a character of the other alphabet,
---whitespace or a line break is an error. Strip line breaks first (`text:gsub("%s", "")`) when an API wraps its
---Base64.
---@param text string Up to 4 MiB.
---@param url? boolean
---@return string|nil bytes, string|nil err The first invalid character and its byte position, or what is wrong.
function dlmp.base64_decode(text, url) end

---Percent-encodes `text` as one query value or path segment (RFC 3986): letters, digits, `-`, `.`, `_` and `~` stay,
---and every other byte becomes `%XX`, so `&`, `=`, `/`, `+` and space are encoded and UTF-8 text is encoded byte by
---byte. Encode each name and value of a query on its own, then join them with `=` and `&`.
---@param text string Up to 4 MiB.
---@return string|nil encoded, string|nil err When `text` is over 4 MiB.
function dlmp.url_encode(text) end

---Returns the SHA-256 hash of `bytes`: 64 characters of lowercase hex, or with `raw` the 32 bytes themselves. For a
---checksum or a signature an API asks for; to store passwords, use `dlmp.hash_password`.
---@param bytes string Up to 4 MiB.
---@param raw? boolean
---@return string|nil hash, string|nil err When `bytes` is over 4 MiB.
function dlmp.sha256(bytes, raw) end

---Returns the HMAC-SHA256 of `bytes` under `key` (RFC 2104): lowercase hex, or with `raw` the 32 bytes, which a signing
---scheme that derives keys step by step passes as the next `key`.
---@param key string Up to 4 MiB; any length works.
---@param bytes string Up to 4 MiB.
---@param raw? boolean
---@return string|nil mac, string|nil err When `key` or `bytes` is over 4 MiB.
function dlmp.hmac_sha256(key, bytes, raw) end

-- --- JSON ---

---JSON text to Lua values and back: bodies of `dlmp.http`, tables in a `dlmp.db` column. Both functions are plain
---computation: they work at load time, and a value that does not convert returns `nil, err` with the reason.
---
---Lua to JSON (`encode`):
---
---- `nil` is `null`; `true` and `false` are themselves; a string must be valid UTF-8.
---- An integer is written as is. A float must be finite (NaN and infinities fail); one with no fractional part and
---  below 10^15 in magnitude is written as an integer, the rest in the shortest form that reads back to the same float.
---- A table with keys `1..n` and no others is an array. A table whose keys are all strings is an object, with its keys
---  sorted by bytes, so equal tables give equal text. An empty table is `[]`.
---- A table that mixes integer and string keys, a list with holes or not starting at 1, a key of any other type, a
---  table that contains itself, and a function, userdata (handles included) or thread fail. A table reached twice
---  without a cycle is written twice.
---- `<`, `>`, `&`, U+2028 and U+2029 are written as `\u` escapes, so the text is safe inside an HTML `<script>`
---  element. In an HTML attribute it still needs HTML escaping, as its quotes are not escaped.
---
---JSON to Lua (`decode`):
---
---- `null` is `nil`: an object drops the key, and an array keeps a hole at that index, so the items after it keep
---  their positions (`#t` is unreliable for such an array).
---- A number without a fraction or exponent that fits in a 64-bit integer is an integer, except `-0`, which is the
---  float negative zero; any other number is a float. A number beyond the float range fails.
---- An array is a table with keys from 1; an object is a table with string keys (`"1"` stays a string); a repeated key
---  keeps its last value. `[]` and `{}` both give an empty table, which encodes back as `[]`.
---- Any top-level value works: `decode("5")` returns `5`. Surrounding whitespace is allowed, anything else after the
---  value fails, as does invalid UTF-8.
---
---So a round trip keeps every value except: an integral float comes back an integer (`==` still holds), and an empty
---object comes back as an empty array.
---
---Limits, both ways: at most 4 MiB (4 194 304 bytes) of JSON, enough for any `dlmp.http` response body, and 32
---nested tables, arrays or objects. A body for `dlmp.http` or a `dlmp.db` value has its own limit of 1 MiB.
---@class DlmpJson
local DlmpJson = {}

---Encodes `value` as JSON text.
---@param value nil|boolean|number|string|table
---@return string|nil text
---@return string|nil err What in `value` does not encode, or that the text would be over 4 MiB.
function DlmpJson.encode(value) end

---Decodes JSON `text`. As `null` decodes to `nil`, check `err`, not the value, to tell a failure.
---@param text string Raises an error when not a string.
---@return any value
---@return string|nil err The parser's reason with its line and column, or the limit `text` exceeds.
function DlmpJson.decode(text) end

-- --- Events, commands and timers ---

---@class EventHandlerOpts
---@field propagate? boolean Fire for descendant sources too (default true).
---@field priority? "high"|"normal"|"low" Dispatch order (default "normal").

---@class CommandHandlerOpts
---@field case_sensitive? boolean Match the command name case-sensitively (default false).
---@field priority? "high"|"normal"|"low" Dispatch order (default "normal").

---Registers an event handler. `event` is a built-in event name, or `"<resource>:<event>"` for an event a resource
---raises with `dlmp.trigger_event`: one of this resource's own `[server] events`, or of a resource in its
---`[server] dependencies` (while that resource runs, the event must be one it declares). Any other name returns
---`nil, err`. Most handlers' return value is ignored (use explicit SDK calls for side effects).
---Events reach handlers one at a time, in the order the server raised them, regardless of kind; the effects of a
---handler (a kick, a respawn, a seat change) are dispatched after the current event, in the same server step.
---Built-in events and their arguments:
--- `resource_start`, `resource_stop`, `player_connecting(name, ip)`, `player_auth(pending)`,
--- `player_auth_disconnect(pending, reason)`, `auth_request(request)`, `player_connect(player)`,
--- `player_disconnect(player, reason)`, `player_spawn(player)` (the first living frame of a life; a life that dies before
--- one arrives raises none),
--- `player_pause(player, paused)`, `player_voice(player, speaking)` (the player started or stopped speaking in voice
--- chat; it stops about 0.3 s after the last voice frame, and a player who disconnects while speaking raises no stop),
--- `voice_channel_join(channel, player)`, `voice_channel_leave(channel, player)` (a resource added the player to a voice
--- channel or took it out; removing the channel and the player's disconnect raise none),
--- `player_waypoint(player, x, y)` (nil, nil: taken off),
--- `player_weapon_switch(player, previous, current)`,
--- `player_weapon_reload(player, weapon)`, `player_suspicion(player, class, value, limit, witnesses)`,
--- `player_key_change(player, key, pressed)`,
--- `player_state_change(player, state, previous)`, `player_interior_change(player, interior, previous)`,
--- `player_role_change(player, role, held, reason)`, `audit(entry)` (at the root; see `AuditEntry`),
--- `player_stealth_kill(player, victim)`, `player_death(player, killer, weapon, body_part, shooter)`,
--- `player_weapon_fire(player, weapon, x, y, z, hit_player, hit_vehicle, hit_object)`,
--- `player_projectile_create(player, weapon)`,
--- `player_damage(victim, attacker, weapon, body_part, amount, shooter)`,
--- `actor_damage(actor, attacker, weapon, body_part, amount)`, `actor_death(actor, killer, weapon, body_part)`,
--- `pickup_interact(player, pickup, info)`, `checkpoint_enter(player, checkpoint)`, `checkpoint_leave(player, checkpoint)`,
--- `world_marker_enter(player, marker)`, `world_marker_leave(player, marker)`,
--- `colshape_enter(colshape, player, vehicle)`, `colshape_leave(colshape, player, vehicle)` (one of the two is set),
--- `player_chat(player, text)`, `player_action(player, name, pressed)`,
--- `player_enter_vehicle(player, vehicle, seat, jacked)`, `player_exit_vehicle(player, vehicle, seat, jacker)`,
--- `vehicle_death(vehicle, cause, killer)`, `vehicle_damage(vehicle, player)`,
--- `vehicle_control(vehicle, player, control, on)`, `vehicle_start_enter(vehicle, player, seat, jacked)`,
--- `spectate_lost(player, target)`, `player_stream_in(player, for_player)`, `player_stream_out(player, for_player)`,
--- `vehicle_jack(vehicle, jacker, victim)`, `vehicle_syncer(vehicle, syncer, previous)`, `vehicle_respawn(vehicle)`,
--- `trailer_attach(trailer, tractor, player)`, `trailer_detach(trailer, tractor, player)`,
--- `winch_attach(vehicle, heli, player)`, `winch_detach(vehicle, heli, player)`,
--- `mod_shop_enter(vehicle, player, shop)`, `mod_shop_leave(vehicle, player, shop)`,
--- `vehicle_mod(vehicle, player, component, price)`, `vehicle_paintjob(vehicle, player, paintjob, price)`,
--- `vehicle_respray(vehicle, player, color1, color2, price, shop)`,
--- `player_use_entrance(player, entrance, leaving)`,
--- `player_remote_enter(player, rc)`, `player_remote_exit(player, rc, reason)`,
--- `player_detonate_satchels(player)`.
---`player_weapon_fire` fires for each accepted shot; `x, y, z` is where its ray ended, and at most one of the hits is
---set. A hit is what the shooter's game saw, as far as the server can verify it (near the end of the ray, visible to
---the shooter): it neither deals nor proves damage (`player_damage` does), so do not reward or punish based on it.
---`hit_object` is set only for the resource that created the object; an object on a bone or a broken object is never
---hit (it has no collision), except by a shot fired before the shooter saw the object break. An object counts as hit
---within its model's size of the ray's end, and an object on a vehicle within 40 m of the vehicle: use it to score
---small, free-standing targets.
---`player_key_change` fires for each key that goes down or up (names as in `Player:keys`), up to 20 keys per second per
---player: a quick tap may arrive late but is never lost while its key counts. A death, a freeze or a pause releases all
---keys, and disabling a control releases its keys (`Player:set_control_enabled`). Observe-only.
---`player_weapon_reload` fires when the held weapon starts reloading. Observe-only.
---
---`player_suspicion` fires when a player's client reports something implausible, at most once per class every 5 s:
---`class` is `"teleport"`, `"speed"` or `"fly"` (the player's own frames), `"vehicle_teleport"`, `"vehicle_speed"` or
---`"vehicle_ceiling"` (a vehicle it controls; the last is a flight above `dlmp.set_world_ceilings`), `"god_mode"` (hits it ignores, or health it gave itself) or `"vehicle_god_mode"`; `value`
---compared to `limit` shows the margin, in the class's own unit. The server already enforces the limits on the frame;
---any sanction is up to the gamemode (`player:kick`). False positives are possible, so weigh repeated reports: a single
---shooter can shoot through a wall and make its target look like `"god_mode"`. `witnesses` is the number of players
---whose shots the report is based on, 0 if none. Observe-only.
---`player_state_change` (states as in `Player:state`) and `player_interior_change` fire up to 50 ms after the change:
---a change reverted within that time raises nothing. A disconnect raises only `player_disconnect`. Observe-only.
---`player_role_change` fires for every connected player of the account whose role changed, in order with the player's
---actions: `reason` is `"granted"`, `"revoked"`, `"expired"` or `"confirmed"` (the auth resource confirmed the session
---and the role with `confirm` acts now); `held` is false only after `"revoked"` and `"expired"`. A resource that granted
---something lasting on a right, such as an editing session, ends it here or checks the right at every action.
---Observe-only.
---`audit` fires in every resource, at the root, for every role change, including the end of a time-limited role, and
---for every `dlmp.audit` entry, after that change's `player_role_change`. Observe-only.
---`player_stealth_kill` fires when a player's stealth kill passes the server's checks, before any client plays it;
---return `false` to refuse it, and neither ped plays anything (the attacker's next attempt waits the usual interval).
---The vehicle events fire for a player's own enter/exit (and for the seat freed by its
---death); `put_player_in_vehicle`/`remove_player_from_vehicle` do not raise them.
---A jack raises the driver's `player_exit_vehicle` (`jacker` set), then the
---jacker's `player_enter_vehicle` (`jacked` = that driver); both are `nil` otherwise.
---`vehicle_start_enter` fires when a player requests a seat it is allowed to take, before it gets in (`jacked` is the
---driver it would take the vehicle from, `nil` otherwise); return `false` to refuse it, and the player does not get in.
---A locked, full, too distant or wrecked vehicle is refused before this event; a handler that respawns the vehicle or
---disables jacking also refuses it.
---`vehicle_jack` fires when a player starts taking a vehicle from its driver (only while `dlmp.vehicle_jacking()`),
---after `vehicle_start_enter` allowed it; return `false` to refuse it, and the jacker takes a free passenger seat
---instead, as when jacking is disabled.
---`spectate_lost` fires when a spectate ends on its own: the target (a player or a vehicle) is no longer in the
---spectator's world, or it left the server or was destroyed (`target` nil). By then the camera is back with the player;
---a handler may spectate someone else. Observe-only.
---`player_stream_in` / `player_stream_out` fire when the server starts or stops showing `player` to `for_player`: they
---share a world, are within stream distance and `player` is among the 50 nearest to `for_player` (a seated player
---follows its vehicle; a spectated player is always shown). This is the server's decision; the client may create the player a moment later. A disconnect raises only
---`player_disconnect`. In one callback, world changes and entities created or destroyed are streamed together, before
---the next other action or after the callback returns: an entity created and destroyed in between reaches no client.
---A world change still hides the player from its observers at once.
---Observe-only.
---`vehicle_syncer` fires when the player syncing a driverless vehicle changes (`syncer` `nil` = nobody syncs it, e.g.
---it got a driver; `previous` `nil` = nobody did, or that player left), at most once per vehicle per server step: a
---syncer that changes and changes back within one step raises nothing. Observe-only.
---`vehicle_respawn` fires after a vehicle comes back: by `dlmp.respawn_vehicle`, whichever resource called it, or by
---its respawn delay.
---Observe-only.
---`trailer_attach` fires when a player's tractor hitches a trailer (`player` drives the tractor, or syncs it without a
---driver); return `false` to refuse it, and the trailer is unhitched again. `trailer_detach` fires when a player's
---tractor loses its trailer. Neither is raised by `dlmp.attach_trailer`/`detach_trailer`, nor when the core unhitches a
---trailer that gets a driver, explodes, respawns or is destroyed (or whose tractor does).
---`winch_attach` fires when the magnet of a player's helicopter picks up a vehicle (`player` pilots the helicopter, or
---syncs it without a pilot); return `false` to refuse it, and the vehicle drops again. `winch_detach` fires when the
---pilot releases it. Neither fires when the core releases a vehicle that gets a driver, explodes, respawns or is
---destroyed (or whose helicopter does), nor for `dlmp.set_vehicle_winch`.
---`mod_shop_enter` fires when a driver stops at the entrance of an open mod shop that serves its vehicle
---(`dlmp.set_mod_shops_open`); return `false` to refuse it, and the vehicle stays outside. The driver is asked again once
---it has driven off and come back. `shop` is `"transfender"`, `"loco_low_co"` or `"wheel_arch_angels"`. While the
---vehicle is inside, it and everyone aboard are in the shop's interior; a driver whose world bounds leave
---that interior out is not served. `mod_shop_leave` fires when it is out again;
---`player` is the driver it came in with, nil once that player left the server.
---`vehicle_mod` fires when the driver buys a component in a mod shop, `vehicle_paintjob` when it buys a paintjob and
---`vehicle_respray` when it buys a color there or stops in an open Pay'n'Spray (`dlmp.set_resprays_open`; `shop` is then
---`"pay_n_spray"`), each before the vehicle changes. Return `false` to refuse it, and the vehicle stays as it was.
---`price` is what the menu shows. The server takes no money, so a handler charges it, with priority `"low"` so that no
---handler after it refuses a paid purchase; a mode that wants a Pay'n'Spray to clear the wanted level does so there. A
---bought color, a paintjob and a Pay'n'Spray also repair the vehicle, and every purchase washes it. None of these fire for
---`dlmp.add_vehicle_component`, `dlmp.set_vehicle_paintjob` and `dlmp.set_vehicle_colors`.
---`player_use_entrance` fires when a player on foot walks into the marker of an open interior entrance
---(`dlmp.set_entrances_open`) that leads somewhere within its world bounds, before it is moved; `leaving` is true on the
---way out. `entrance` is an `Entrance`. Return
---`false` to refuse it: the player stays, and is asked about again once it has stepped out of the marker. A player put
---into a marker, by a spawn or `Player:teleport`, has to step out of it first too.
---`player_remote_enter` fires when an uncuffed player on foot who drives no RC vehicle takes control of one within a
---few meters with its key (F; not a locked one, nor one someone else drives); return `false` to refuse it.
---`dlmp.set_remote_vehicle` does not raise it.
---`player_remote_exit` fires when a player stops driving its RC vehicle on its own (`reason` "exit": its exit key) or
---the RC vehicle gets farther from the player's body than `dlmp.rc_range()` (`reason` "range"); the RC vehicle is
---already released. `dlmp.remove_remote_vehicle`, a death, a world change, taking a seat, and the RC vehicle exploding
---or respawning end control without raising it.
---`player_connecting` fires on `dlmp.root` when a new connection passes the server's own checks, before it gets a
---player id: no player exists yet, and the name is only the client's claim. Return `false` to refuse it, optionally
---with a reason as a second value (`return false, "Members only"`): printable UTF-8, up to 20 bytes, shown to the
---player. A reason that does not fit is logged and dropped; the refusal still applies.
---`player_auth` reaches only the auth resource (`[auth] resource`), once per new connection after `player_connecting`:
---decide with `pending:accept()` or `pending:reject(reason)`, immediately or later. A handler that returns without
---deciding defers the decision; one that raises an error rejects. A connection still undecided after
---`[auth] timeout_seconds` is rejected.
---`player_auth_disconnect` reaches only the auth resource when a waiting connection ends without its decision, so the
---resource can drop what it keeps for it. `reason` is `"quit"` (the client left), `"timeout"` (the client went silent),
---`"auth_timeout"` (`[auth] timeout_seconds` passed), `"kicked"` (a ban of its address), `"error"` (the
---`player_auth` handler raised an error, so the server refused the connection) or `"replaced"` (a new connection that
---proved the same device credential took its name). `pending:id()` still returns the id; the connection is gone, so
---the id may already belong to a new connection's `player_auth`, which comes later. An accept, a reject by the resource and the resource's own stop do not raise it.
---`auth_request` reaches only the auth resource: a page of that resource asked for something over the secure control
---channel (see `AuthRequest`). Before the login decision `request:pending()` names the connection, after it
---`request:player()`. A handler that raises an error fails the request on the page as `unavailable`.
---`player_detonate_satchels` fires when a player presses its detonator while it has a satchel placed; return `false` to
---refuse it, and its satchels stay in place on every client (presses arrive at most once per second).
---`dlmp.detonate_satchels` does not raise it.
---`vehicle_death` fires once when a vehicle explodes (`cause` "explosion") or sinks and drowns (`cause` "water"; it
---keeps its appearance and last health); its source is the vehicle, which is parented to the creating resource's
---`resource_root`. `killer` is the `Player` credited with the explosion (`nil` for none, a drowning, or a departed
---player); everyone who died inside gets the same killer and weapon 51 in `player_death`. The vehicle stays a wreck
---until `dlmp.respawn_vehicle`, or until the server respawns it once it has stood unused for its respawn delay
---(`dlmp.set_vehicle_respawn_delay`). `vehicle_damage` fires when the player driving (or syncing) a
---vehicle reports new visible damage; a status set through `dlmp.set_vehicle_damage_status` / `dlmp.repair_vehicle`
---does not raise it.
---`player_weapon_switch` fires when the weapon a player holds changes (its own switch, a pickup or a weapon call;
---0 = fists), once its sync confirms the change; the unarmed start after a respawn does not raise it.
---`vehicle_control` fires when a driver asks to switch a param (`control` "engine" or "lights"; locking is up to the
---gamemode, with `dlmp.set_vehicle_locked`; `on` is the requested state); return
---`false` to refuse it, otherwise it is applied like `dlmp.set_vehicle_*`.
---For `player_death`/`player_damage`, `killer`/`attacker` is a `Player`
---or `nil` (environmental damage / unattributed death / departed attacker);
---`weapon`/`body_part` are integers and `amount` is the total hp+armor loss. A static actor's or a world weapon's shot
---gives `nil` as the `attacker` or `killer` and the `Actor` or the `Weapon` as the last argument, only to the resource
---that created it (`nil` for the others).
---`actor_damage` and `actor_death` reach only the resource that created the actor, on its `resource_root`: `amount` is
---the health and armor a player's hit took, `killer` the player of the actor's last damage (`nil` for a death by
---`Actor:set_health(0)` with no damage, or when that player left). Both are observe-only.
---For an explosion or fire, `weapon` is what started it: 16 grenade, 19 rocket, 20 heat-seeking rocket, 21 freefall
---bomb, 39 satchel, 18 molotov, 37 flamethrower or `dlmp.create_fire`, 51 a vehicle explosion or
---`dlmp.create_explosion`.
---Environmental damage (no attacker) carries its cause: 53 drowning, 54 fall,
---37 fire, 51 explosion, 49/50 a vehicle nobody drives; a death whose last
---damage was environmental has no killer and has that cause, unless the player was
---in a vehicle that exploded within the last few seconds: then the vehicle's killer
---is the killer. Both are observe-only. `player_death` fires once per life: on the player's own report of its death,
---or from the server when it counted the player dead (health 0, the vehicle it was in exploded, a stealth kill on it)
---and no report arrived within about a second; if the player leaves in that time, `player_death` fires before its
---`player_disconnect`.
---`player_chat` can be refused too: return `false` to cancel the default chat broadcast (reply with
---`player:send_message(...)`, or send the line to a team or world with `player:send_chat(...)`); `nil` or `true` allows
---the broadcast.
---Every event that can be refused (`vehicle_start_enter`, `vehicle_jack`, `vehicle_control`, `trailer_attach`,
---`winch_attach`, `mod_shop_enter`, `vehicle_mod`, `vehicle_paintjob`, `vehicle_respray`, `player_use_entrance`,
---`player_remote_enter`, `player_detonate_satchels`, `player_stealth_kill`, `player_chat`,
---`player_connecting`) fails closed: a handler that raises an error or exceeds the time limit refuses it, as `false`
---would. All handlers still run; the return value of any other event is ignored.
---An event whose source vehicle an earlier handler already destroyed is not raised (a refusable event is refused).
---Player events reach `dlmp.root` handlers, not `dlmp.resource_root` ones: players belong to no resource.
---@param event string
---@param element Element
---@param fn fun(...):boolean?, string?
---@param opts? EventHandlerOpts
---@return boolean|nil ok, string|nil err
function dlmp.add_event_handler(event, element, fn, opts) end

---@param event string
---@param element Element
---@param fn fun(...)
---@return boolean|nil ok, string|nil err
function dlmp.remove_event_handler(event, element, fn) end

---Raises `event`, one of the names this resource lists in `[server] events`; any other name raises an error. Handlers
---registered for `"<this resource>:<event>"` run before the call returns, by priority and then in the order they were
---registered across all resources; the source is this resource's `dlmp.resource_root`, so `dlmp.root` handlers hear
---it. The arguments are copied to each handler as plain data, as for exports: no functions or handles, so pass a
---player's `id()`. A handler's return value is ignored, and its error or timeout is logged without reaching the
---caller. Handlers count against this callback's time limit, and nested export calls and raised events together stop
---at a depth of 16 with an error. While the handlers of this resource's `resource_stop` run (its own, and other
---resources' handlers on `dlmp.root`, which may call its exports), the call only queues the event: its handlers run once
---the last of them returns, each on its own time limit (at most 4096 events per stop).
---@param event string
---@param ... any
function dlmp.trigger_event(event, ...) end

---Registers a command handler. The callback receives the sender followed by
---whitespace-split command arguments. Return true to mark the command as consumed;
---returning nothing leaves it unconsumed. The server holds `rcon`, which runs a console
---line in the player's name, so registering that name in any case returns `nil, err`.
---@param name string
---@param fn fun(player: Player, ...):boolean?
---@param opts? CommandHandlerOpts
---@return boolean|nil ok, string|nil err
function dlmp.add_command_handler(name, fn, opts) end

---Hashes `password` (1..256 bytes) with Argon2id and a random salt on the server's password worker, then calls
---`callback(hash)`: a string to store, or `nil` when the hash could not be made. The hash names its own parameters.
---Returns `nil, err` when the password does not fit or too many requests are waiting: 64 per resource, and 2 started by
---the `auth_request` handlers of one player address (connections from this machine have no such share).
---@param password string
---@param callback fun(hash: string|nil)
---@return boolean|nil ok, string|nil err
function dlmp.hash_password(password, callback) end

---Checks `password` against a hash made by `dlmp.hash_password`, on the server's password worker, then calls
---`callback(matches)`. A string that is not such a hash never matches, and neither does an Argon2 hash made elsewhere
---that asks for more than 256 MiB of memory, 16 passes or 16 lanes. Returns `nil, err` as `dlmp.hash_password` does.
---@param password string
---@param hash string
---@param callback fun(matches: boolean)
---@return boolean|nil ok, string|nil err
function dlmp.verify_password(password, hash, callback) end

---A password hash that another server stored, for `dlmp.verify_legacy_password`.
---@class LegacyPasswordHash
---@field scheme "bcrypt"|"whirlpool"|"sha256"|"md5"
---@field hash string For `bcrypt`, the 60-character `$2a$`, `$2b$`, `$2x$` or `$2y$` string, which holds its own cost and salt; for the others, the digest as hex in either case: 128, 64 or 32 characters.
---@field salt? string Up to 256 bytes hashed together with the password. Not for `bcrypt`.
---@field salt_first? boolean The salt goes before the password; by default it goes after it.

---Checks `password` against a hash another server stored, on the server's password worker, then calls
---`callback(matches)`: an account database moves over without a password reset. The server checks such hashes and
---never makes them, so once a password matches, store `dlmp.hash_password` of it in place of the old hash. The
---password is hashed as the bytes given; an old server hashed the bytes of its own code page, so convert a password
---that is not plain ASCII for this check and give `dlmp.hash_password` the original. A hash that is not of its
---scheme's form never matches, and neither does a bcrypt hash of a cost above 14. bcrypt counts only the first 72 bytes
---of a password and checks every version as crypt_blowfish does, the old flawed `$2x$` included. An unknown scheme, a
---`salt` for `bcrypt` or `salt_first` without a `salt` raises an error. Returns `nil, err` when the password or the salt does not
---fit, or when too many requests are waiting, as `dlmp.hash_password` does.
---@param password string 1..256 bytes.
---@param legacy LegacyPasswordHash
---@param callback fun(matches: boolean)
---@return boolean|nil ok, string|nil err
function dlmp.verify_legacy_password(password, legacy, callback) end

---Returns a new secret for an authenticator app: 160 random bits in Base32, for six-digit codes that change every 30
---seconds (TOTP, RFC 6238, SHA-1). Show it to the player once and store it sealed (`dlmp.seal`).
---@return string|nil secret, string|nil err
function dlmp.totp_secret() end

---Checks the six-digit `code` of `secret` against the server clock: the current 30-second step or the one before or
---after it. Returns the step the code belongs to, or `nil`. Store the returned step and pass it as `after_step` next
---time: a code of that step or an earlier one is then refused, so each code works once.
---@param secret string
---@param code string
---@param after_step? integer
---@return integer|nil step
function dlmp.totp_verify(secret, code, after_step) end

---Encrypts `text` (up to 4096 bytes) with the server's secrets key (`server_secrets.key`) for this resource and
---returns a string to store. Only `dlmp.unseal` of the same resource on a server with the same key file reads it
---back, so a copy of the storage alone reveals nothing.
---@param text string
---@return string|nil sealed, string|nil err
function dlmp.seal(text) end

---Returns the text `dlmp.seal` encrypted, or `nil` for anything else: another resource's string, another server's, or
---one that was changed.
---@param sealed string
---@return string|nil text
function dlmp.unseal(sealed) end

---Returns `bytes` (1..64, 16 by default) random bytes from the operating system as lowercase hex: for recovery codes,
---invitations and other values nobody may guess.
---@param bytes? integer
---@return string|nil token, string|nil err
function dlmp.random_token(bytes) end

---Registers a server console command: `fn` receives the whitespace-split arguments, and `print` writes the reply. `fn`
---returns `false` when it refuses or fails, so the remote console and the audit record the command as failed; any other
---return is a success.
---`opts.right`, one of the resource's `[server] rights`, lets an operator or a player (with `/rcon`) whose roles grant
---it run the command; without one only the local console and holders of `"*"` run it. A command whose arguments choose
---actions of different weight checks the finer rights in `fn` with `dlmp.issuer():has_right(...)`, and a command that
---must not run from the game refuses an issuer of kind `"player"`. Only one resource can hold a name, and the server's
---own console commands (`help`, `players`, `password`, `role` and the rest) cannot be registered. Removed when the
---resource stops.
---@param name string
---@param fn fun(...): boolean?
---@param opts? {right?: string}
---@return boolean|nil ok, string|nil err
function dlmp.add_console_command(name, fn, opts) end

---The person behind a request: the local console, an operator or a player. It works only in the resource that received
---the request, in the handler and in the tasks the handler starts, for at most 60 seconds after the request; kept
---anywhere else, such as in a table a timer reads later, every method raises an error. A player's issuer also raises
---once the player leaves, even when a new player gets the id. The rights, grants and rank it acts with are read at
---every call.
---@class Issuer
local Issuer = {}

---`"console"`, `"operator"` or `"player"`.
---@return string kind
function Issuer:kind() end

---`"console"`, the operator's name or the player's name.
---@return string name
function Issuer:name() end

---The player behind the request; `nil` for the console and operators.
---@return Player|nil player
function Issuer:player() end

---The account key behind the request; `nil` for a guest, and for the console and operators, which are not accounts.
---@return string|nil account
function Issuer:account() end

---Whether the issuer holds `right` (checked as `Player:has_right`). The local console holds every right.
---@param right string
---@return boolean holds
function Issuer:has_right(right) end

---Whether the issuer outranks the account of `target` (a player or an account key). The local console outranks
---everybody.
---@param target Player|string
---@return boolean|nil outranks, string|nil err
function Issuer:outranks(target) end

---The roles the issuer may hand out and take away now: those its roles grant, and of them a role with a rank only when
---the issuer's rank is higher. Empty on a server without an auth resource.
---@return string[] roles
function Issuer:grantable_roles() end

---@class RoleChangeOpts
---@field seconds? integer how long the role lasts, more than 0; leave it out to give the role for good (`add_role` only)
---@field reason? string printable text of up to 256 bytes

---Gives `role` to the account of `target` (a player or an account key) in the issuer's name, as the console's
---`role add` does: the role must be among the issuer's grants, the issuer must outrank the account, and a role with a
---rank needs a higher rank and replaces the account's role with a rank, which the issuer must be allowed to take away
---too. Nobody changes their own roles. Giving a role the account holds replaces its end. Returns `nil, err` for a
---refused change, and when the role list cannot be written; `player_role_change` and `audit` follow a change.
---@param target Player|string
---@param role string
---@param opts? RoleChangeOpts
---@return boolean|nil ok, string|nil err
function Issuer:add_role(target, role, opts) end

---Takes `role` away from the account of `target` in the issuer's name, by the checks of `add_role`.
---@param target Player|string
---@param role string
---@param opts? RoleChangeOpts
---@return boolean|nil ok, string|nil err
function Issuer:remove_role(target, role, opts) end

---The issuer of the request this resource handles now, in the handler and in the tasks the handler started, for 60
---seconds after the request; `nil` anywhere else and once its player left. Requests are a console line in a console
---command's handler (the local console or the operator) and a player's command, answer to a dialog, pick or close of a
---menu, action of a view or a HUD page and key action (`player_action`), in the handlers that receive them (the
---player). The release that the server raises when it takes a held action back is not a request.
---@return Issuer|nil issuer
function dlmp.issuer() end

---@class AuditOpts
---@field issuer? Issuer who acted; it must still work. Leave it out to name this resource as the issuer.
---@field target? Player|string whom the action was about: a connected player or an account key
---@field reason? string printable text of up to 256 bytes
---@field data? any plain data that encodes as JSON (`dlmp.json`) in up to 4096 bytes

---Adds an entry for an action of this resource to the trail of staff actions: the server logs it as `[AUDIT]` and
---raises `audit` with it in every resource. `action` is named `[a-z0-9_]`, 1..32 bytes (otherwise an error is raised),
---and the entry names it `"<resource>:<action>"`. An issuer that no longer works raises an error; a target that is not
---connected, an invalid reason and data that does not encode return `nil, err`.
---@param action string
---@param opts? AuditOpts
---@return boolean|nil ok, string|nil err
function dlmp.audit(action, opts) end

---@class AuditParty
---@field kind? string the issuer's: `"console"`, `"operator"`, `"player"`, `"server"` (the end of a time-limited role)
---or `"resource"` (an entry without an issuer)
---@field name string|nil the console's, the operator's, the player's, `server` or the resource's name; for a target, the
---player's name when the action named a connected player
---@field account string|nil the account key
---@field id integer|nil the player's id

---One entry of the trail of staff actions.
---@class AuditEntry
---@field time integer unix seconds
---@field action string `role_add`, `role_remove`, `role_expire` or `"<resource>:<action>"`
---@field issuer AuditParty
---@field target AuditParty|nil
---@field reason string empty when none was given
---@field role string|nil the role of a role change
---@field ends_at integer|nil unix seconds the role ends at, nil for good; for `role_remove`, the end it had
---@field before string[]|nil the account's roles before a role change, the one with a rank first
---@field after string[]|nil and after it
---@field data any the data of a resource's entry

---@class DlmpRole
---@field name string
---@field rank integer|nil the staff level, 1..100; nil for a role that only adds rights
---@field rights string[] its rights and those its `includes` add, `"*"` for every right
---@field grants string[] the roles it may hand out and take away, with those its `includes` add, `"*"` for every role
---@field confirm boolean it acts only in a session the auth resource confirmed

---The roles `[roles]` in server.toml defines, with what `includes` adds.
---@return DlmpRole[]
function dlmp.roles() end

---@class DlmpRoleAssignment
---@field account string
---@field role string
---@field ends_at integer|nil unix seconds the role ends at, nil for good
---@field given_by string `console`, `operator:<name>` or `account:<key>`
---@field given_at integer unix seconds it was given at
---@field reason string

---Who holds which role, offline accounts included; of `account` only when given. An invalid account key raises an
---error.
---@param account? string
---@return DlmpRoleAssignment[]
function dlmp.role_assignments(account) end

---@param name string
---@param fn fun(player: Player, ...):boolean?
---@return boolean|nil ok, string|nil err
function dlmp.remove_command_handler(name, fn) end

---Schedules a timer. A delay below 50ms is raised to 50ms; `repeats == 0` repeats forever.
---Extra arguments are passed to the callback on each call.
---@param delay_ms integer
---@param repeats integer
---@param fn fun(...)
---@param ... any
---@return Timer
function dlmp.set_timer(delay_ms, repeats, fn, ...) end

-- --- Server ---

---Sets the mode the server list and the launcher show for this server, such as `"Freeroam / TDM"`: printable UTF-8 of
---at most 32 bytes without leading or trailing spaces; otherwise returns `nil, err`. The last caller owns it until it
---sets `""` or stops. May be called while the script loads.
---@param text string
---@return boolean|nil ok, string|nil err
function dlmp.set_mode_text(text) end

---The mode text the server reports; `""` when no resource has set one.
---@return string text
function dlmp.mode_text() end

---Sets the map the launcher's server list shows for this server, such as `"Las Venturas"` or the arena of the round:
---printable UTF-8 of at most 32 bytes without leading or trailing spaces; otherwise returns `nil, err`. The last caller
---owns it until it sets `""` or stops. May be called while the script loads. The server's language, website and Discord
---link are the operator's, in `server.toml`.
---@param text string
---@return boolean|nil ok, string|nil err
function dlmp.set_map_text(text) end

---The map text the server reports; `""` when no resource has set one.
---@return string text
function dlmp.map_text() end

---The server's name, `name` in `server.toml`, as the server list shows it. May be called while the script loads.
---@return string name
function dlmp.server_name() end

---The number of player slots, `max_players` in `server.toml`; a connection past it is turned away. May be called while
---the script loads.
---@return integer slots
function dlmp.max_players() end

---Sets the password a new connection must prove it knows, like `password` in `server.toml`: up to 64 bytes of text
---without control characters; otherwise returns `nil, err`. `nil` or `""` lets everyone in. Connected players stay.
---The launcher shows a lock from the next query; the password itself cannot be read back. Each new password costs the
---server one slow key derivation (tens of milliseconds) on the next join, so do not change it every tick.
---@param password string|nil
---@return boolean|nil ok, string|nil err
function dlmp.set_server_password(password) end

---Runs the world clock, one time of day for every player without its own (`Player:set_time`), from `hour:minute` at
---`minute_ms` real milliseconds per game minute (10..3600000, default 1000, the game's own pace). Players who join later
---get the running time. Returns `nil, err` for a time or rate out of range. Server-wide: the clock keeps its mode after
---the resource stops.
---@param hour integer 0..23
---@param minute integer 0..59
---@param minute_ms? integer
---@return boolean|nil ok, string|nil err
function dlmp.run_clock(hour, minute, minute_ms) end

---Stops the world clock at `hour:minute` for every player without its own time. The world clock starts frozen at 12:00.
---Returns `nil, err` for a time out of range.
---@param hour integer 0..23
---@param minute integer 0..59
---@return boolean|nil ok, string|nil err
function dlmp.freeze_clock(hour, minute) end

---Makes the world clock follow the server's calendar at a fixed UTC offset in minutes (-720..840, so 180 is UTC+3 and
---330 is UTC+5:30), one game minute per real minute. Daylight saving is not applied. Returns `nil, err` for an offset
---out of range.
---@param utc_offset_min integer
---@return boolean|nil ok, string|nil err
function dlmp.realtime_clock(utc_offset_min) end

---The world clock's time of day now, whether it runs or stands still.
---@return integer hour, integer minute
function dlmp.clock_time() end

---Sets the world weather: the weather of every player without its own (`Player:set_weather`), players who join later
---included. The world weather is 1 (clear) until a resource sets it. Returns `nil, err` for a weather out of range.
---Server-wide: the weather stays after the resource stops.
---@param weather integer 0..22
---@return boolean|nil ok, string|nil err
function dlmp.set_world_weather(weather) end

---The world weather, which every player without its own sees.
---@return integer weather
function dlmp.world_weather() end

---The server's calendar in whole unix seconds (UTC), for dating things on the calendar: a season's end, a cooldown that
---outlives a restart. Every call within one server step returns the same value, so the calendar does not measure how
---long code runs; it follows the computer's clock, which may be set back. Use `dlmp.set_timer` for delays. In a
---headless test the calendar moves with the test's clock.
---@return integer unix
function dlmp.unix_time() end

---@class DlmpDate
---@field year integer
---@field month integer 1..12
---@field day integer 1..31
---@field hour integer 0..23
---@field minute integer 0..59
---@field second integer 0..59
---@field weekday integer 1..7, Monday is 1
---@field yearday integer 1..366

---The calendar date and time of day of `unix` seconds at a fixed UTC offset in minutes (-720..840, so 180 is UTC+3 and
---330 is UTC+5:30). `unix` defaults to `dlmp.unix_time()` and the offset to 0. Daylight saving is not applied. The
---date at the offset must lie in years 1 through 9999. Returns `nil, err` for an offset or a date out of range.
---@param unix? integer
---@param utc_offset_min? integer
---@return DlmpDate|nil date, string|nil err
function dlmp.date(unix, utc_offset_min) end

---The unix seconds of a calendar date at a fixed UTC offset in minutes (-720..840, 0 by default). `year`, `month` and
---`day` are required; `hour`, `minute` and `second` default to 0; other fields, such as the `weekday` of a `dlmp.date`
---table, are ignored. A field out of its range carries into the next one: day 32 of January is February 1, day 0 of
---March is the last day of February, and month 13 is January of the next year. The date after the carry must lie in
---years 1 through 9999. Returns `nil, err` for a missing field, a field that is not an integer, an offset out of range
---or a date out of range.
---@param fields { year: integer, month: integer, day: integer, hour?: integer, minute?: integer, second?: integer }
---@param utc_offset_min? integer
---@return integer|nil unix, string|nil err
function dlmp.time(fields, utc_offset_min) end

---The time of the current server step in whole milliseconds since the server started, for measuring how long something
---in the game took: a lap, a cooldown within one run of the server. It never goes back, even when the computer's clock
---is set back, and every call within one server step returns the same value, so it does not measure how long code
---runs. Use `dlmp.set_timer` for delays and `dlmp.unix_time` for what outlives a restart. In a headless test it moves
---with the test's clock.
---@return integer ms
function dlmp.uptime_ms() end

---Sets which players the built-in player list shows on every client: `"all"` (everyone on the server, the default),
---`"world"` (the viewer's virtual world, in any interior) or `"stream"` (the players shown to the viewer). The server
---filters, so a client never receives the rest. An unknown scope raises a Lua error. Server-wide: the setting persists
---after the resource stops.
---@param scope "all"|"world"|"stream"
---@return boolean|nil ok, string|nil err
function dlmp.set_player_list_scope(scope) end

---@return "all"|"world"|"stream"
function dlmp.player_list_scope() end

---Same as `Player:kick`.
---@param player Player
---@param reason? string
---@return boolean|nil ok, string|nil err
function dlmp.kick_player(player, reason) end

---@class DlmpBan
---@field ip string
---@field reason string
---@field seconds_left integer|nil whole seconds left, nil for a permanent ban

---Bans an IPv4 or IPv6 address for `seconds` (1..4294967295; nil bans permanently), replacing any existing ban on it,
---and kicks every player connected from it (`player_disconnect` reason "kicked"). The server stores bans in `bans.toml`
---next to `resources`, so they survive a restart. A new connection from the address is refused before it gets a player
---and before `player_connecting`, and the player sees `reason` and the time left. `reason` is printable UTF-8, up to 20
---bytes, and may be empty. Each ban covers one address; ranges are not supported. A malformed address raises an error;
---returns `nil, err` for a reason or duration out of range, or when the server cannot write the ban file (nothing
---changes then).
---@param ip string
---@param reason? string
---@param seconds? integer
---@return boolean|nil ok, string|nil err
function dlmp.ban_ip(ip, reason, seconds) end

---Same as `Player:ban`.
---@param player Player
---@param reason? string
---@param seconds? integer
---@return boolean|nil ok, string|nil err
function dlmp.ban_player(player, reason, seconds) end

---Lifts the ban on an address; returns `nil, err` when it has none (an expired ban counts as none).
---@param ip string
---@return boolean|nil ok, string|nil err
function dlmp.unban_ip(ip) end

---Every active ban, by address.
---@return DlmpBan[]
function dlmp.bans() end

-- --- Players ---

---@return Player[]
function dlmp.players() end

---@param id integer
---@return Player|nil
function dlmp.get_player(id) end

---The connected player a command argument names. An integer, or text made only of digits, is an id, so a player whose
---name is all digits is found by id. Any other text is a name, compared without case and with `_` matching a space: a
---player whose whole name it is comes first, then the one player whose name contains it. Spaces around the text are
---ignored. Returns `nil, err` when the text is `nil` or empty, when no player matches and when several names contain
---the text; the error then names the first five of them with their ids. Raises on any other argument type.
---@param text? string|integer
---@return Player|nil player, string|nil err
function dlmp.find_player(text) end

---One colored run of a `send_message` line (at most 16 per line).
---@class DlmpMessageRun
---@field text string
---@field color integer|nil 0xRRGGBB; `nil` = the theme's text color

---Sends a server message to `target`: one player, the same as `Player:send_message`; a list of players, where players
---who left are skipped and a player listed twice receives one line; or `dlmp.root` for everyone. With a list or
---`dlmp.root`, a player whose message queue is full is skipped as well, and the call fails with `nil, err` only when the
---message itself is invalid.
---@param target Player|Player[]|Element
---@param message string|DlmpMessageRun[]
---@return boolean|nil ok, string|nil err
function dlmp.send_message(target, message) end

---Same as `Player:send_chat`.
---@param sender Player
---@param recipients Player[]|Element
---@param text string
---@return boolean|nil ok, string|nil err
function dlmp.send_chat(sender, recipients, text) end

---@class SpawnPoint The point must lie within the world (|x|, |y| <= 6650, -200 <= z <= 4000).
---@field x number
---@field y number
---@field z number
---@field heading? number Degrees (default 0).
---@field interior? integer 0..255, 0 = outside (default); the player spawns in this interior.

---@class SpawnArgs
---@field skin integer
---@field variant? integer Skin variant (default 1).
---@field x? number Spawn X override; x, y and z must be set together.
---@field y? number
---@field z? number
---@field heading? number Degrees.
---@field interior? integer 0..255 (default 0 = outside); requires x/y/z.

---@class RespawnArgs
---@field delay_ms integer Required respawn delay in milliseconds.
---@field x number
---@field y number
---@field z number
---@field heading? number Degrees (default 0).
---@field interior? integer 0..255 (default 0 = outside).

---@param point SpawnPoint
---@return boolean|nil ok, string|nil err
function dlmp.set_spawn_point(point) end

---Same as `Player:spawn`.
---@param player Player
---@param args SpawnArgs
---@return boolean|nil ok, string|nil err
function dlmp.spawn_player(player, args) end

---Same as `Player:set_respawn`.
---@param player Player
---@param args RespawnArgs
---@return boolean|nil ok, string|nil err
function dlmp.set_respawn(player, args) end

---Same as `Player:set_health`.
---@param player Player
---@param value number
---@return boolean|nil ok, string|nil err
function dlmp.set_health(player, value) end

---Same as `Player:set_armor`.
---@param player Player
---@param value number
---@return boolean|nil ok, string|nil err
function dlmp.set_armor(player, value) end

---Same as `Player:add_health`.
---@param player Player
---@param amount number
---@param max number
---@return boolean|nil ok, string|nil err
function dlmp.add_health(player, amount, max) end

---Same as `Player:add_armor`.
---@param player Player
---@param amount number
---@param max number
---@return boolean|nil ok, string|nil err
function dlmp.add_armor(player, amount, max) end

---Same as `Player:set_skin`.
---@param player Player
---@param model integer
---@param variant integer
---@return boolean|nil ok, string|nil err
function dlmp.set_skin(player, model, variant) end

---Same as `Player:set_wanted`.
---@param player Player
---@param level integer
---@return boolean|nil ok, string|nil err
function dlmp.set_wanted(player, level) end

---@class TeleportArgs The point must lie within the world (|x|, |y| <= 6650, -200 <= z <= 4000).
---@field x number
---@field y number
---@field z? number Required unless `ground` is set. With `ground`, the height the server assumes for the player until
---it lands, and the point from which the server streams the objects the player lands on (default 0).
---@field ground? boolean Places the player on the ground at x, y; the player's client determines the height (default
---false).
---@field heading? number Degrees (default 0).
---@field interior? integer 0..255 (default 0 = outside).

---Same as `Player:teleport`.
---@param player Player
---@param args TeleportArgs
---@return boolean|nil ok, string|nil err
function dlmp.teleport(player, args) end

---Same as `Player:set_virtual_world`.
---@param player Player
---@param vw integer
---@return boolean|nil ok, string|nil err
function dlmp.set_virtual_world(player, vw) end

---Same as `Player:set_money`.
---@param player Player
---@param amount integer
---@return boolean|nil ok, string|nil err
function dlmp.set_money(player, amount) end

---Same as `Player:give_money`.
---@param player Player
---@param delta integer
---@return boolean|nil ok, string|nil err
function dlmp.give_money(player, delta) end

---Same as `Player:set_name`.
---@param player Player
---@param name string
---@return boolean|nil ok, string|nil err
function dlmp.set_player_name(player, name) end

---Same as `Player:set_color`.
---@param player Player
---@param color integer|nil 0xRRGGBB
---@return boolean|nil ok, string|nil err
function dlmp.set_player_color(player, color) end

---Same as `Player:set_nametag_visible`.
---@param player Player
---@param visible boolean
---@return boolean|nil ok, string|nil err
function dlmp.set_nametag_visible(player, visible) end

---Same as `Player:set_nametag_visible_for`.
---@param player Player
---@param viewer Player
---@param visible boolean|nil
---@return boolean|nil ok, string|nil err
function dlmp.set_nametag_visible_for(player, viewer, visible) end

---Same as `Player:set_nametag_text`.
---@param player Player
---@param text string|nil
---@return boolean|nil ok, string|nil err
function dlmp.set_nametag_text(player, text) end

---Same as `Player:set_nametag_distance`.
---@param player Player
---@param distance number
---@return boolean|nil ok, string|nil err
function dlmp.set_nametag_distance(player, distance) end

---Same as `Player:set_chat_bubble`.
---@param player Player
---@param text string
---@param time_ms integer
---@param color integer|nil
---@param distance number|nil
---@return boolean|nil ok, string|nil err
function dlmp.set_chat_bubble(player, text, time_ms, color, distance) end

---Same as `Player:clear_chat_bubble`.
---@param player Player
---@return boolean|nil ok, string|nil err
function dlmp.clear_chat_bubble(player) end

---@class TeamSpec
---@field name string 1..64 bytes, no control characters
---@field color? integer 0xRRGGBB, white by default
---@field friendly_fire? boolean true by default

---Creates a team owned by this resource, with no members.
---@param spec TeamSpec
---@return Team|nil team, string|nil err
function dlmp.create_team(spec) end

---Its members are left without a team.
---@param team Team
---@return boolean|nil ok, string|nil err
function dlmp.destroy_team(team) end

---Returns the teams this resource created that still exist, as `dlmp.objects` lists objects.
---@return Team[]
function dlmp.teams() end

---@class VoiceChannelSpec
---@field name string 1..32 bytes, no control characters; players see it when they choose a channel to talk into
---@field nearby? boolean players near a member who talks into the channel hear that member too; false by default
---@field anyone_speaks? boolean dead, not yet spawned and spectating members may speak too; false by default
---@field sound? VoiceChannelSound how members hear the channel's voices; "normal" by default

---How a member's client plays a channel's voices. `"radio"` narrows the band, adds light distortion and hiss, and
---clicks when a speaker starts and stops talking; `"phone"` narrows the band without noise or clicks. Players hear
---the speaker's voice nearby without the effect, and each player can turn the effects off in its settings.
---@alias VoiceChannelSound "normal"|"radio"|"phone"

---Creates a voice chat channel owned by this resource, with no members. Works on a server without voice chat too; the
---channel then carries nothing.
---@param spec VoiceChannelSpec
---@return VoiceChannel|nil channel, string|nil err
function dlmp.create_voice_channel(spec) end

---Its members stop hearing it within a tenth of a second. Raises no `voice_channel_leave`.
---@param channel VoiceChannel
---@return boolean|nil ok, string|nil err
function dlmp.destroy_voice_channel(channel) end

---Returns the voice channels this resource created that still exist, as `dlmp.objects` lists objects.
---@return VoiceChannel[]
function dlmp.voice_channels() end

---Sets how far the player's voice carries to the players nearby, in meters, 1..300: a whisper, a shout, a megaphone
---or a stage. `nil` puts the server's `[voice] distance` back. Listeners hear the voice fade to silence at this
---distance; channels are not affected. The value applies within a tenth of a second and lasts for the connection,
---through death and respawn. When the resource that set it last stops, the server's distance applies again. It has no
---effect on a server that runs without voice chat.
---@param player Player
---@param distance number|nil
---@return boolean|nil ok, string|nil err
function dlmp.set_voice_distance(player, distance) end

-- --- Body and animations ---

---@param skin integer
---@return integer style
function dlmp.default_walking_style_for_skin(skin) end

---@class AnimationArgs
---@field lib string A block of the game's animations, such as `"ped"`, or `"<resource>.<block>"` for a block of `[animations]` of a running resource.
---@field name string The clip in that block.
---@field delta? number
---@field time_ms? integer
---@field looped? boolean
---@field lock_x? boolean
---@field lock_y? boolean
---@field freeze? boolean Holds the last frame until cleared; `looped` and `time_ms` then have no effect.
---@field interruptable? boolean
---@field retain_state? boolean

---Same as `Player:apply_animation`.
---@param player Player
---@param args AnimationArgs
---@return boolean|nil ok, string|nil err
function dlmp.apply_animation(player, args) end

---Same as `Player:clear_animations`.
---@param player Player
---@return boolean|nil ok, string|nil err
function dlmp.clear_animations(player) end

---Same as `Player:set_animation_progress`.
---@param player Player
---@param progress number
---@return boolean|nil ok, string|nil err
function dlmp.set_animation_progress(player, progress) end

---Same as `Player:set_animation_speed`.
---@param player Player
---@param speed number
---@return boolean|nil ok, string|nil err
function dlmp.set_animation_speed(player, speed) end

---Same as `Player:set_walking_style`.
---@param player Player
---@param style integer
---@return boolean|nil ok, string|nil err
function dlmp.set_walking_style(player, style) end

---Same as `Player:set_fighting_style`.
---@param player Player
---@param style integer 4 normal, 5 boxing, 6 kung fu, 7 knee-head, 15 grab-kick, 16 elbow
---@return boolean|nil ok, string|nil err
function dlmp.set_fighting_style(player, style) end

---Same as `Player:set_headless`.
---@param player Player
---@param headless boolean
---@return boolean|nil ok, string|nil err
function dlmp.set_headless(player, headless) end

---Same as `Player:set_damage_proof`.
---@param player Player
---@param class DamageProofClass
---@param proof boolean
---@return boolean|nil ok, string|nil err
function dlmp.set_damage_proof(player, class, proof) end

---Same as `Player:set_ghost`.
---@param player Player
---@param ghost boolean|integer
---@return boolean|nil ok, string|nil err
function dlmp.set_ghost(player, ghost) end

---Same as `Player:set_control_enabled`.
---@param player Player
---@param control PlayerControl
---@param enabled boolean
---@return boolean|nil ok, string|nil err
function dlmp.set_control_enabled(player, control, enabled) end

---Same as `Player:set_frozen`.
---@param player Player
---@param frozen boolean
---@return boolean|nil ok, string|nil err
function dlmp.set_frozen(player, frozen) end

---Same as `Player:set_voice_muted`.
---@param player Player
---@param muted boolean
---@return boolean|nil ok, string|nil err
function dlmp.set_voice_muted(player, muted) end

---Same as `Player:set_on_fire`.
---@param player Player
---@param on_fire boolean
---@return boolean|nil ok, string|nil err
function dlmp.set_on_fire(player, on_fire) end

---Same as `Player:set_special_action`.
---@param player Player
---@param action SpecialAction
---@return boolean|nil ok, string|nil err
function dlmp.set_special_action(player, action) end

---Same as `Player:set_velocity`.
---@param player Player
---@param x number
---@param y number
---@param z number
---@return boolean|nil ok, string|nil err
function dlmp.set_velocity(player, x, y, z) end

---Same as `Player:set_gravity`.
---@param player Player
---@param gravity number|nil
---@return boolean|nil ok, string|nil err
function dlmp.set_gravity(player, gravity) end

---Same as `Player:set_drunk_level`.
---@param player Player
---@param level integer
---@return boolean|nil ok, string|nil err
function dlmp.set_drunk_level(player, level) end

---Same as `Player:set_stat`.
---@param player Player
---@param stat PlayerStat
---@param value integer
---@return boolean|nil ok, string|nil err
function dlmp.set_stat(player, stat, value) end

---Same as `Player:set_world_bounds`.
---@param player Player
---@param min_x number
---@param min_y number
---@param max_x number
---@param max_y number
---@return boolean|nil ok, string|nil err
function dlmp.set_world_bounds(player, min_x, min_y, max_x, max_y) end

---Same as `Player:clear_world_bounds`.
---@param player Player
---@return boolean|nil ok, string|nil err
function dlmp.clear_world_bounds(player) end

-- --- Sounds ---

---Same as `Player:play_sound`.
---@param player Player
---@param sound integer
---@param x? number|Player|Vehicle|Object|Actor
---@param y? number
---@param z? number
---@return boolean|nil ok, string|nil err
function dlmp.play_sound(player, sound, x, y, z) end

---@class AudioStreamOpts The position must lie within the world: |x|, |y| <= 6650, -200 <= z <= 4000.
---@field volume? number 0..1, default 1
---@field x? number
---@field y? number
---@field z? number
---@field distance? number How far from its position the stream is heard, in meters: above 0, at most 500, default 50.

---Same as `Player:play_audio_stream`.
---@param player Player
---@param source string
---@param opts? AudioStreamOpts
---@return boolean|nil ok, string|nil err
function dlmp.play_audio_stream(player, source, opts) end

---Same as `Player:stop_audio_stream`.
---@param player Player
---@return boolean|nil ok, string|nil err
function dlmp.stop_audio_stream(player) end

-- --- Camera ---

---Same as `Player:set_camera`.
---@param player Player
---@param x number
---@param y number
---@param z number
---@param look_x number
---@param look_y number
---@param look_z number
---@param transition_ms integer|nil
---@return boolean|nil ok, string|nil err
function dlmp.set_camera(player, x, y, z, look_x, look_y, look_z, transition_ms) end

---Same as `Player:spectate`.
---@param player Player
---@param target Player|Vehicle
---@param opts { prev: string|nil, next: string|nil }|nil
---@return boolean|nil ok, string|nil err
function dlmp.spectate(player, target, opts) end

---Same as `Player:reset_camera`.
---@param player Player
---@return boolean|nil ok, string|nil err
function dlmp.reset_camera(player) end

-- --- Weapons and damage ---

---A weapon type as `dlmp.weapon_info` describes it.
---@class DlmpWeaponInfo
---@field name string The name players know it by, as the weapon catalog lists it.
---@field slot integer|nil The inventory slot (0..12) `Player:give_weapon` puts it in, as `Player:weapon` reports it; `nil` for a type no player is given.

---Returns the name and slot of a weapon type: a weapon (1..46 but 19..21), the fist (0), a projectile (19 rocket,
---20 heat-seeking rocket, 21 freefall bomb) or a cause of damage that `player_damage` and `player_death` report (49 a
---vehicle ramming, 50 a vehicle running over or rotor blades, 51 an explosion, 53 drowning, 54 a fall). Returns `nil`
---for any other number.
---@param weapon integer
---@return DlmpWeaponInfo|nil
function dlmp.weapon_info(weapon) end

---The weapon `Player:give_weapon` accepts that a command argument names, as in `/weapon m4` or `/weapon 31`: digits are
---its type, other text a name matched as `dlmp.find_vehicle_model` matches the names of models. The fist, projectiles
---and causes of damage are never found. Returns `nil, err` and raises as `dlmp.find_vehicle_model` does.
---@param text? string|integer
---@return integer|nil weapon, string|nil err
function dlmp.find_weapon(text) end

---Same as `Player:give_weapon`.
---@param player Player
---@param weapon integer
---@param ammo integer
---@param set_current? boolean
---@return boolean|nil ok, string|nil err
function dlmp.give_weapon(player, weapon, ammo, set_current) end

---Same as `Player:take_weapon`.
---@param player Player
---@param weapon integer
---@return boolean|nil ok, string|nil err
function dlmp.take_weapon(player, weapon) end

---Same as `Player:set_ammo`.
---@param player Player
---@param weapon integer
---@param ammo integer
---@param clip? integer
---@return boolean|nil ok, string|nil err
function dlmp.set_ammo(player, weapon, ammo, clip) end

---Same as `Player:clear_weapons`.
---@param player Player
---@return boolean|nil ok, string|nil err
function dlmp.clear_weapons(player) end

---Same as `Player:set_armed_weapon`.
---@param player Player
---@param weapon integer
---@return boolean|nil ok, string|nil err
function dlmp.set_armed_weapon(player, weapon) end

---Same as `Player:reload_weapon`.
---@param player Player
---@return boolean|nil ok, string|nil err
function dlmp.reload_weapon(player) end

---Same as `Player:set_weapon_skill`.
---@param player Player
---@param skill integer
---@param value integer
---@return boolean|nil ok, string|nil err
function dlmp.set_weapon_skill(player, skill, value) end

---Sets a weapon's drive-by fire interval: the time in milliseconds between two shots fired from a vehicle (30..5000),
---for the driver and passengers on every client. `nil` restores the default, the weapon's on-foot fire rate at the
---shooter's skill level. Drive-by weapons are 22..33; a driver can fire only 28, 29 and 32. The setting is server-wide
---and persists after the resource stops.
---@param weapon integer
---@param ms integer|nil
---@return boolean|nil ok, string|nil err
function dlmp.set_driveby_interval(weapon, ms) end

---Returns the drive-by fire interval the gamemode set for a weapon, in milliseconds, or `nil` if the weapon uses its
---on-foot rate or has no drive-by.
---@param weapon integer
---@return integer|nil
function dlmp.driveby_interval(weapon) end

---Sets one property of a hitscan weapon (22..34, 38) at a skill tier on every client; `nil` restores the game's
---default. `skill` is "poor", "std" (default) or "pro"; only 22..32 have the poor and pro tiers. A player fires a
---weapon at the tier reached by the player's skill with that weapon. Properties and ranges: `damage` 0 .. 1000
---(integer, per hit), `range` 1 .. 350 (m), `accuracy` 0.01 .. 100, `clip` 1 .. 1000 (integer), `fire_loop_start` /
---`fire_loop_end` 0 .. 5 and `fire_time` 0 .. 2 (seconds: the fire animation's loop and the moment the shot is fired;
---the loop sets the fire rate), the same three for crouched fire (`crouch_fire_loop_start`, `crouch_fire_loop_end`,
---`crouch_fire_time`), `move_speed` 0 .. 2 (walking speed while aiming; 1 is the game's default for most weapons,
---about 2 m/s), and `anim_breakout_time` 0 .. 5 (seconds into the fire animation after which a player who moves off
---without aiming or firing lowers the weapon and runs; until then, the player walks with it raised). Flags take a
---boolean: `move_and_aim` (keeps the weapon raised while walking and aiming), `move_and_fire` (allows firing while
---walking), `heavy` (disables sprinting and jumping; can be set only at "std", the tier the game reads, and applies to
---every tier). A loop must start before it ends, checked against the values
---currently in force, so set a later end before a later start. The server validates shots against the new range and
---fire rate. The setting is server-wide and persists after the resource stops.
---@param weapon integer
---@param skill "poor"|"std"|"pro"|nil
---@param property string
---@param value number|boolean|nil
---@return boolean|nil ok, string|nil err
function dlmp.set_weapon_property(weapon, skill, property, value) end

---Returns one property of a hitscan weapon at a skill tier (see `dlmp.set_weapon_property`): the value the gamemode
---set, or the game's default if none was set.
---@param weapon integer
---@param skill "poor"|"std"|"pro"|nil
---@param property string
---@return number|boolean|nil value, string|nil err
function dlmp.weapon_property(weapon, skill, property) end

---Scales the damage every player takes from one damage class (1 = the game's default, 0 = no damage, up to 10); nil
---restores the default. A class is the damage type a hit is dealt with, not the weapon that caused it: fists and melee
---weapons 0..15, the parachute 46, fire 37 (molotov, flamethrower, burning), spraycan 41, extinguisher 42, explosion 51
---(grenade, satchel, rocket, vehicle blast, tank cannon, `dlmp.create_explosion`) and the Predator's guns 52. Firearm
---bullets use `damage` in `dlmp.set_weapon_property` instead, and a firearm's butt keeps the game's default. The
---victim's game scales each hit before it lands, from any source, including the player's own grenades and fire in the
---world; at 0 the hit does not land at all (no flinch, no knockdown). Deaths the server applies on its own, such as the
---occupants of a blown-up vehicle or a stealth kill, are not affected. The setting is server-wide and persists after
---the resource stops.
---@param weapon integer
---@param multiplier number|nil
---@return boolean|nil ok, string|nil err
function dlmp.set_damage_multiplier(weapon, multiplier) end

---Returns the damage multiplier of a damage class (see `dlmp.set_damage_multiplier`), or nil for a weapon without one.
---@param weapon integer
---@return number|nil
function dlmp.damage_multiplier(weapon) end

---A way the game lets a player shoot more than the weapon does.
---`fast_fire` (the C-bug): crouching or standing up right after a shot cuts its animation, and the next shot comes
---sooner, for the Desert Eagle about 0.6 s after the last one instead of 0.8 s.
---`quick_reload`: switching to another weapon and back fills the clip without a reload.
---@alias WeaponGlitch "fast_fire"|"quick_reload"

---Allows or forbids a weapon glitch for every player; both are forbidden by default. While `fast_fire` is forbidden,
---cutting the animation does not bring the next shot sooner, and the server drops shots faster than the weapon fires.
---While `quick_reload` is forbidden, a weapon keeps the clip it was put away with. The setting is server-wide and
---persists after the resource stops.
---@param glitch WeaponGlitch
---@param allowed boolean
---@return boolean|nil ok, string|nil err
function dlmp.set_glitch_allowed(glitch, allowed) end

---Returns whether a weapon glitch is allowed (see `dlmp.set_glitch_allowed`).
---@param glitch WeaponGlitch
---@return boolean|nil allowed, string|nil err
function dlmp.is_glitch_allowed(glitch) end

---Allows or disallows a weapon (1..46, except 19..21) for every player; all weapons are allowed by default. Disallowing
---a weapon removes it from every player who holds it. A disallowed weapon cannot be given, and the server drops every
---shot, throw and hit that uses it. The setting is server-wide and persists after the resource stops.
---@param weapon integer
---@param allowed boolean
---@return boolean|nil ok, string|nil err
function dlmp.set_weapon_allowed(weapon, allowed) end

---Returns whether a weapon is allowed (see `dlmp.set_weapon_allowed`).
---@param weapon integer
---@return boolean
function dlmp.is_weapon_allowed(weapon) end

---An explosion of one of the game's types: 0 grenade, 1 molotov, 2 rocket, 3 weak rocket, 4 car, 5 quick car, 6 boat,
---7 aircraft, 8 mine, 9 object, 10 tank shell, 11 small, 12 tiny.
---@class ExplosionSpec The point must lie within the world: |x|, |y| <= 6650, -200 <= z <= 4000.
---@field x number
---@field y number
---@field z number
---@field type integer 0..12.
---@field creator? Player Player credited with the damage it deals; must be a spawned player in the explosion's world.
---@field virtual_world? integer Defaults to the creator's world, or 0 without a creator.
---@field interior? integer Defaults to the creator's interior, or 0 without a creator.

---Creates an explosion for every spawned player in its world. Each client's game creates it natively, so it damages
---players and vehicles there like a native explosion; damage, fire and destroyed vehicles are credited to `creator` if
---set.
---@param spec ExplosionSpec
---@return boolean|nil ok, string|nil err
function dlmp.create_explosion(spec) end

---Detonates the satchel charges `player` has thrown, on every client, as the detonator would. Fails if the player has
---none placed; its satchels are removed without a blast when it dies or leaves its virtual world or interior. The
---player keeps the detonator.
---@param player Player
---@return boolean|nil ok, string|nil err
function dlmp.detonate_satchels(player) end

---A projectile of one of the game's types: 16 grenade, 17 teargas, 18 molotov, 19 rocket, 20 heat-seeking rocket, 21
---freefall bomb, 58 flare.
---@class ProjectileSpec The point must lie within the world: |x|, |y| <= 6650, -200 <= z <= 4000.
---@field type integer
---@field x number
---@field y number
---@field z number
---@field dx? number The direction it starts in, any length, with `dy` and `dz`: all three or none. A rocket needs one; anything else defaults to straight down.
---@field dy? number
---@field dz? number
---@field speed? number m/s, 0..250. Defaults to the game's launch speed of a rocket (20) and of a heat-seeking rocket (10), else 0.
---@field target? Vehicle The vehicle a heat-seeking rocket homes on; must be in the projectile's world. Only for type 20.
---@field creator? Player Player credited with the damage it deals; must be a spawned player in the projectile's world.
---@field virtual_world? integer Defaults to the creator's world, or 0 without a creator.
---@field interior? integer Defaults to the creator's interior, or 0 without a creator.

---Launches a projectile for every spawned player in its world. Each client's game creates it natively, so it flies,
---homes, bounces and blows up there as the game's own does; damage, fire and destroyed vehicles are credited to
---`creator` if set, else they have no attacker. A heat-seeking rocket blows up at full strength.
---@param spec ProjectileSpec
---@return boolean|nil ok, string|nil err
function dlmp.create_projectile(spec) end

---@class FireSpec The point must lie within the world: |x|, |y| <= 6650, -200 <= z <= 4000.
---@field x number
---@field y number
---@field z number
---@field size? number 1..3, default 1.8. Larger values give bigger flames that burn longer (about 5 s, plus 7 s for
---each step above 1).
---@field creator? Player Player credited with the damage it deals; must be a spawned player in the fire's world.
---@field virtual_world? integer Defaults to the creator's world, or 0 without a creator.
---@field interior? integer Defaults to the creator's interior, or 0 without a creator.

---@class ExtinguishSpec The point must lie within the world: |x|, |y| <= 6650, -200 <= z <= 4000.
---@field x number
---@field y number
---@field z number
---@field radius? number Meters, above 0 and at most 100; default 1.
---@field virtual_world? integer Defaults to 0.
---@field interior? integer Defaults to 0.

---Starts a fire for every spawned player in its world. Each client's game starts and burns it natively (it does not
---spread), so it burns players there like a native fire; damage is credited to `creator` if set. Its duration may
---differ slightly between players.
---@param spec FireSpec
---@return boolean|nil ok, string|nil err
function dlmp.create_fire(spec) end

---Puts out the fires within `radius` of the point for every spawned player in that world; a burning player keeps
---burning (`dlmp.set_on_fire`).
---@param spec ExtinguishSpec
---@return boolean|nil ok, string|nil err
function dlmp.extinguish_fire(spec) end

-- --- World ---

---The distance in meters between two points.
---@param x1 number
---@param y1 number
---@param z1 number
---@param x2 number
---@param y2 number
---@param z2 number
---@return number
function dlmp.distance(x1, y1, z1, x2, y2, z2) end

---The distance in meters between two points on the ground plane, heights aside.
---@param x1 number
---@param y1 number
---@param x2 number
---@param y2 number
---@return number
function dlmp.distance_2d(x1, y1, x2, y2) end

---A virtual world and an interior, both required.
---@class WorldScope
---@field virtual_world integer
---@field interior integer

---The spawned players within `radius` meters of the point, the radius included, in the virtual world and interior that
---`scope` names: a table with both fields, or a player or vehicle whose world and interior they are now. Nearest first,
---then by id. A player counts from the position of its latest frame, whether alive or dead. Returns `nil, err` when
---the scope's player has left or has not spawned yet, or its vehicle is gone. Raises without a scope: a query never
---mixes the players of different worlds by default.
---@param x number
---@param y number
---@param z number
---@param radius number
---@param scope WorldScope|Player|Vehicle
---@return Player[]|nil players, string|nil err
function dlmp.players_near(x, y, z, radius, scope) end

---The vehicles within `radius` meters of the point in the virtual world and interior that `scope` names, from every
---resource, as `dlmp.players_near` finds players. A vehicle counts from `Vehicle:position`.
---@param x number
---@param y number
---@param z number
---@param radius number
---@param scope WorldScope|Player|Vehicle
---@return Vehicle[]|nil vehicles, string|nil err
function dlmp.vehicles_near(x, y, z, radius, scope) end

---Same as `Player:set_time`.
---@param player Player
---@param hour integer
---@param minute integer
---@return boolean|nil ok, string|nil err
function dlmp.set_time(player, hour, minute) end

---Same as `Player:set_weather`.
---@param player Player
---@param weather integer
---@return boolean|nil ok, string|nil err
function dlmp.set_weather(player, weather) end

---Same as `Player:reset_time`.
---@param player Player
---@return boolean|nil ok, string|nil err
function dlmp.reset_time(player) end

---Same as `Player:reset_weather`.
---@param player Player
---@return boolean|nil ok, string|nil err
function dlmp.reset_weather(player) end

---Opens or closes the door of a native garage (id 0..49) for every client; all doors are closed by default. Only the
---door moves: the mod shops and Pay'n'Sprays work only while `dlmp.set_mod_shops_open` and `dlmp.set_resprays_open` open
---them, which also keeps their doors open, and no garage arms or stores a vehicle. The setting is server-wide and persists
---after the resource stops.
---@param id integer
---@param open boolean
---@return boolean|nil ok, string|nil err
function dlmp.set_garage_open(id, open) end

---Returns whether the door of a native garage is open, or `nil` for an id out of range.
---@param id integer
---@return boolean|nil
function dlmp.is_garage_open(id) end

---Opens or shuts the game's five mod shops; they are shut by default. A driver who stops at the entrance of an open one
---goes in with everyone aboard: the shop's menu offers the components its vehicle takes, colors and paintjobs, and shows
---each on the vehicle before it is bought. Lowriders are served by Loco Low Co. in Los Santos, street racers by Wheel
---Arch Angels in San Fierro and other cars by TransFender. Events let the game mode refuse the visit and each purchase
---and charge for it (`mod_shop_enter`, `vehicle_mod`, `vehicle_paintjob`, `vehicle_respray`). Shutting the shops brings out
---whoever is in one. A vehicle that carries an actor is not served. The setting is server-wide and persists after the
---resource stops.
---@param open boolean
---@param price_factor? number Multiplies the game's prices, 0 .. 1000; 1 by default. With 0 the menu shows no prices. A menu already open keeps its prices.
---@return boolean|nil ok, string|nil err
function dlmp.set_mod_shops_open(open, price_factor) end

---@return boolean
function dlmp.mod_shops_open() end

---Opens or shuts the game's ten Pay'n'Sprays; they are shut by default. A driver who stops inside an open one has its
---vehicle repaired and painted in colors its model comes in, behind the shut door, unless a `vehicle_respray` handler
---refuses. Police and army vehicles, buses, the Fire Truck, the Ambulance and bicycles are not served. The setting is
---server-wide and persists after the resource stops.
---@param open boolean
---@param price_factor? number Multiplies the game's price of $100, 0 .. 1000; 1 by default.
---@return boolean|nil ok, string|nil err
function dlmp.set_resprays_open(open, price_factor) end

---@return boolean
function dlmp.resprays_open() end

---@class EntranceLanding
---@field x number
---@field y number
---@field z number
---@field heading number Degrees.
---@field interior integer

---@class Entrance One of the game's interior entrances; a snapshot.
---@field id integer From 1; the same on every server.
---@field name string The name the game shows for the place, such as `"Ammu-Nation"`; empty for a few places without one. Many entrances share a name, and many lead to the same interior.
---@field x number The marker outside, like `y` and `z`.
---@field y number
---@field z number
---@field interior integer The interior that marker is in: 0 on the street, another one for a door inside a building.
---@field inside EntranceLanding Where a player stands after going in.
---@field outside EntranceLanding Where a player stands after coming out.
---@field open boolean

---Opens or shuts the game's interior entrances: the markers at the doors of shops, clubs, casinos and safe houses. They
---are shut by default. An open one shows its marker to players nearby, and a player who walks into it on foot is moved
---inside, or out again, unless a `player_use_entrance` handler refuses. Players come out where they went in, even if the
---entrance was shut in the meantime; a player the game mode put inside comes out of the first open entrance that leads
---there. Virtual worlds stay as they are, so players who came through different doors of a chain of shops meet in the same
---interior. The burglary houses are not among the entrances, and opening hours are ignored. The setting is server-wide,
---covers every virtual world and persists after the resource stops.
---```lua
---local shops = {}
---for _, entrance in ipairs(dlmp.entrances()) do
---    if entrance.name == "Ammu-Nation" then
---        shops[#shops + 1] = entrance.id
---    end
---end
---dlmp.set_entrances_open(true, shops)
---```
---@param open boolean
---@param ids? integer[] The entrances to open or shut, all of them by default. An unknown id fails the call and changes nothing.
---@return boolean|nil ok, string|nil err
function dlmp.set_entrances_open(open, ids) end

---Returns every interior entrance of the game, in the order of the ids.
---@return Entrance[]
function dlmp.entrances() end

-- --- World elements ---

---@class PickupSpec
---@field model integer An object model or a weapon model (321..373).
---@field x number Within 4095 of the origin, like `y`; `z` is -200..4000.
---@field y number
---@field z number
---@field scale? number 0.1..10, default 1.
---@field highlight? boolean
---@field behavior? "collectible"|"static"
---@field respawn_ms? integer
---@field player? Player The only player who sees and can touch it; the pickup is removed when that player leaves.
---@field virtual_world? integer
---@field interior? integer

---Creates a world pickup owned by this resource (removed when the resource stops). Each player sees the nearest 620
---within 100 units; the server holds up to 4096 pickups.
---@param spec PickupSpec
---@return Pickup|nil pickup, string|nil err
function dlmp.create_pickup(spec) end

---@param pickup Pickup
---@return boolean|nil ok, string|nil err
function dlmp.collect_pickup(pickup) end

---@param pickup Pickup
---@return boolean|nil ok, string|nil err
function dlmp.destroy_pickup(pickup) end

---Returns the pickups this resource created that still exist, as `dlmp.objects` lists objects.
---@return Pickup[]
function dlmp.pickups() end

---@class LabelSpec
---@field text string Up to 255 bytes; `\n` breaks lines.
---@field x? number Required unless attached; the offset from the entity when attached (default 0).
---@field y? number
---@field z? number
---@field color? integer 0xRRGGBB, default white.
---@field draw_distance? number 0..300, default 20. An attached label is shown only while its entity is streamed to the
---viewer.
---@field attach_player? Player Attaches the label to the player; it is shown to other players in that player's world.
---Cannot be combined with `attach_vehicle`.
---@field attach_vehicle? Vehicle Attaches the label to the vehicle (streamed within 200); it is shown in the vehicle's
---world.
---@field player? Player Shows it only to this player; defaults to everyone.
---@field virtual_world? integer
---@field interior? integer

---Creates a 3D text label owned by this resource.
---@param spec LabelSpec
---@return Label|nil label, string|nil err
function dlmp.create_label(spec) end

---@param label Label
---@return boolean|nil ok, string|nil err
function dlmp.destroy_label(label) end

---Returns the labels this resource created that still exist, as `dlmp.objects` lists objects.
---@return Label[]
function dlmp.labels() end

---@class BlipSpec
---@field x? number Required unless attached.
---@field y? number
---@field z? number
---@field color? integer 0xRRGGBB, default white.
---@field icon? integer Radar icon 1..63 for a blip at a coordinate; defaults to 0, a colored dot.
---@field size? number 0.25..4, a multiplier of the usual dot or icon size; defaults to 1.
---@field pulse? boolean Pulses on the pause map; defaults to false. Blips never pulse on the radar.
---@field short_range? boolean Shown on the radar only while within its range, always shown on the pause map; defaults
---to false.
---@field draw_distance? number Meters, 1..20000; hidden from players farther away. Defaults to any distance.
---@field attach_player? Player Attaches the blip to the player at any distance; it is shown to other players in that
---player's world once both have spawned. Cannot be combined with `attach_vehicle`.
---@field attach_vehicle? Vehicle Attaches the blip to the vehicle; it is shown in the vehicle's world.
---@field player? Player Shows it only to this player; defaults to everyone.
---@field virtual_world? integer
---@field interior? integer

---Creates a map blip owned by this resource.
---@param spec BlipSpec
---@return Blip|nil blip, string|nil err
function dlmp.create_blip(spec) end

---@param blip Blip
---@return boolean|nil ok, string|nil err
function dlmp.destroy_blip(blip) end

---Returns the blips this resource created that still exist, as `dlmp.objects` lists objects.
---@return Blip[]
function dlmp.blips() end

---@class GangZoneSpec
---@field min_x number World rectangle; min must be below max on both axes.
---@field min_y number
---@field max_x number
---@field max_y number
---@field color? integer 0xRRGGBB, default white.
---@field alpha? integer 0..255, default 128.
---@field visible? boolean Whether it is visible to everyone on creation; defaults to true.
---@field virtual_world? integer
---@field interior? integer

---Creates a gang zone owned by this resource. Later zones are drawn over earlier ones.
---@param spec GangZoneSpec
---@return GangZone|nil zone, string|nil err
function dlmp.create_gang_zone(spec) end

---@param zone GangZone
---@return boolean|nil ok, string|nil err
function dlmp.destroy_gang_zone(zone) end

---Returns the gang zones this resource created that still exist, as `dlmp.objects` lists objects.
---@return GangZone[]
function dlmp.gang_zones() end

---@class BuildingRemovalSpec
---@field model? integer A model of the game's map, as `create_object` accepts; without one every building in the
---sphere is removed, the ground and roads included.
---@field x number Center of the sphere; a building matches when its origin is inside.
---@field y number
---@field z number
---@field radius number Above 0, up to 1000 m; up to 250 m without a model.
---@field virtual_world? integer
---@field interior? integer

---Removes the game's own buildings, their look and collision, for the players in the spec's world; players elsewhere
---see them. Buildings stay removed while any removal covers them. A low-detail model is a model of its own. From
---about 0.5 km away the game draws the area from prebuilt meshes, which still show the building. At most 1024 exist.
---@param spec BuildingRemovalSpec
---@return BuildingRemoval|nil removal, string|nil err
function dlmp.remove_buildings(spec) end

---Destroys a removal: the buildings no other removal covers come back.
---@param removal BuildingRemoval
---@return boolean|nil ok, string|nil err
function dlmp.restore_buildings(removal) end

---Returns the building removals this resource created that still exist, as `dlmp.objects` lists objects.
---@return BuildingRemoval[]
function dlmp.building_removals() end

---The game's English names for the place at a position: the district, as the game's HUD shows it there, and the city
---or county that holds it, such as `"Ganton", "Los Santos"`. Where no district covers a position, both are the city's
---name. Returns nil outside every zone: beyond the map, out at sea past its edge, and above or below the zones, where
---most of the game's interiors stand. The position alone decides: interiors and virtual worlds are not taken into
---account, and a resource translates the names for its players itself.
---@param x number
---@param y number
---@param z number
---@return string|nil district
---@return string|nil city
function dlmp.zone_name(x, y, z) end

---@class SeaLevelSpec
---@field level number The sea's height, -100 to 900 m; the game's sea is at about 0.
---@field virtual_world? integer
---@field interior? integer

---Moves the game's sea within the map to `level` for the players in the spec's world, look and gameplay alike: they swim,
---drown and float boats at the new height, and a lower sea leaves its bed dry. The sea beyond the map's edge, lakes,
---rivers and pools and the water of interiors keep their heights. The latest level set for a world is its sea; resetting
---it gives the world the level set before it, or the game's own. At most 256 exist.
---@param spec SeaLevelSpec
---@return SeaLevel|nil sea_level, string|nil err
function dlmp.set_sea_level(spec) end

---Destroys a sea level: its world gets the level set before it, or the game's own sea.
---@param sea_level SeaLevel
---@return boolean|nil ok, string|nil err
function dlmp.reset_sea_level(sea_level) end

---@class WorldGravitySpec
---@field gravity number In game units, -0.1 to 0.1; 0.008 is the game's own. Lower values make things fall slower and
---jumps go farther, 0 makes them float, and below 0 pulls them up.
---@field virtual_world? integer
---@field interior? integer

---Sets the gravity of the spec's world: every loose object and actor there falls with it, and so does every vehicle
---(`dlmp.set_vehicle_gravity`) and player body (`Player:set_gravity`) without a gravity of its own. Everyone in the world sees the same motion, whoever
---drives or syncs a vehicle. Vehicles go no faster than 250 m/s and stop climbing just below 4000 m. The latest gravity
---set for a world is its gravity; a resource holds one per world, so its new call for the same world gives that one a
---new value and returns the same handle. Resetting a gravity gives the world the gravity set before it, or the
---game's own. At most 256 exist.
---@param spec WorldGravitySpec
---@return WorldGravity|nil world_gravity, string|nil err
function dlmp.set_world_gravity(spec) end

---Destroys a world gravity: its world gets the gravity set before it, or the game's own.
---@param world_gravity WorldGravity
---@return boolean|nil ok, string|nil err
function dlmp.reset_world_gravity(world_gravity) end

---@class WorldPropertiesSpec
---@field cars_on_water? boolean Cars drive on water. Defaults to false, like the other properties.
---@field flying_cars? boolean A car with a driver flies like a plane once it is fast enough: the throttle gives thrust,
---and the driver steers it with the controls of a plane. It goes no faster than 75 m/s, on the ground too.
---@field high_bunny_hop? boolean A bicycle's hop is five times as hard: up to about 70 m high for the best rider.
---@field high_jump? boolean Players on foot jump about 4.7 m high, five times the usual height. A fall from that height
---still hurts.
---@field virtual_world? integer
---@field interior? integer

---Sets the special properties of the spec's world: those it names are on, every other one is off. They act on every
---player and vehicle there, and everyone in the world sees the same motion. The latest set of properties given to a world
---applies whole; a resource holds one per world, so its new call for the same world replaces its own set and returns the
---same handle. Resetting them gives the world the properties set before them, or none. At most 256 sets exist.
---@param spec WorldPropertiesSpec
---@return WorldProperties|nil world_properties, string|nil err
function dlmp.set_world_properties(spec) end

---Destroys a set of world properties: its world gets the ones set before it, or none.
---@param world_properties WorldProperties
---@return boolean|nil ok, string|nil err
function dlmp.reset_world_properties(world_properties) end

---@class WorldCeilingsSpec
---@field jetpack? number How far above the ground a jetpack climbs, 0..3000 m. The ground includes roofs and trees.
---Defaults to the game's own 100 m.
---@field aircraft? number The height in the world that planes, helicopters, remote-controlled aircraft and flying cars
---climb to, 0..3000 m. Defaults to the game's own 800 m (remote-controlled aircraft have lower ones).
---@field virtual_world? integer
---@field interior? integer

---Sets how high jetpacks and aircraft fly in the spec's world. Both ceilings are soft, as the game's own are: a jetpack
---swings up to about 25 m past its ceiling, and an aircraft in a fast climb goes up to 100 m past it (a flying car
---180 m) before it sinks back. An aircraft above a ceiling that was just lowered falls to it. The server holds aircraft
---to the ceiling and raises `player_suspicion` with `"vehicle_ceiling"`; it does not check jetpacks. The latest set of
---ceilings given to a world applies whole; a resource holds one per world, so its new call for the same world replaces
---its own set and returns the same handle. Resetting them gives the world the ceilings set before them, or the game's
---own. At most 256 sets exist.
---@param spec WorldCeilingsSpec
---@return WorldCeilings|nil world_ceilings, string|nil err
function dlmp.set_world_ceilings(spec) end

---Destroys a set of world ceilings: its world gets the ones set before it, or the game's own.
---@param world_ceilings WorldCeilings
---@return boolean|nil ok, string|nil err
function dlmp.reset_world_ceilings(world_ceilings) end

---@class WorldGameSpeedSpec
---@field speed number 0.1 to 3; 1 is the game's own speed, 0.5 plays everything at half of it.
---@field virtual_world? integer
---@field interior? integer

---Sets how fast the game runs in the spec's world: everyone there moves, drives, falls, shoots and reloads that much
---faster or slower, and everyone sees the same motion. Speeds the API reads and sets stay in the game's own time: at
---speed 2, a car at 40 m/s covers 80 m in a second. What the server times keeps real time: the world clock, timers,
---moving objects, world weapons, camera transitions and respawns. The latest speed set for a world is its speed; a
---resource holds one per world, so its new call for the same world gives that one a new value and returns the same
---handle. Resetting a speed gives the world the speed set before it, or the game's own. At most 256 exist.
---@param spec WorldGameSpeedSpec
---@return WorldGameSpeed|nil world_game_speed, string|nil err
function dlmp.set_world_game_speed(spec) end

---Destroys a world game speed: its world gets the speed set before it, or the game's own.
---@param world_game_speed WorldGameSpeed
---@return boolean|nil ok, string|nil err
function dlmp.reset_world_game_speed(world_game_speed) end

---@alias TrafficLight "green"|"yellow"|"red"|"off"|"blinking_yellow"

---Either `cycle` or both ways.
---@class TrafficLightsSpec
---@field cycle? boolean false stops the lights as the server's cycle shows them now; true runs the cycle.
---@field north_south? TrafficLight What traffic that drives north or south sees.
---@field east_west? TrafficLight What traffic that drives east or west sees.
---@field virtual_world? integer
---@field interior? integer

---Sets the traffic lights of the spec's world. Without a setting they run one cycle, the same for every player on the
---server: north and south go first, then east and west, then pedestrians, 33 seconds in all. When you set both ways
---yourself, pedestrians walk while both are red, and their lights are off if a way is off or blinks. The latest setting
---made for a world applies; a resource holds one per world, so its new call for the same world changes that one and
---returns the same handle. At most 256 exist. An unknown light, or a spec with neither or both forms, is an error.
---@param spec TrafficLightsSpec
---@return TrafficLights|nil traffic_lights, string|nil err
function dlmp.set_traffic_lights(spec) end

---Destroys a setting of traffic lights: its world gets the one made before it, or the server's cycle where it is by
---then.
---@param traffic_lights TrafficLights
---@return boolean|nil ok, string|nil err
function dlmp.reset_traffic_lights(traffic_lights) end

---@class TrafficLightsView
---@field north_south TrafficLight
---@field east_west TrafficLight
---@field pedestrians "walk"|"stop"|"off"
---@field cycle boolean Whether the lights change by themselves.

---Returns what the traffic lights of a world show now. A player sees a change a moment later, by its network delay.
---@param world? { virtual_world?: integer, interior?: integer } Virtual world 0 and interior 0 by default.
---@return TrafficLightsView
function dlmp.traffic_lights(world) end

---@class CheckpointSpec
---@field player Player The player the checkpoint is for; a player can have up to 16 at once.
---@field x number
---@field y number
---@field z number
---@field kind? "normal"|"race"|"race_finish"|"air"|"air_finish" Defaults to "normal". The air kinds are tested as a
---sphere, the others as a cylinder.
---@field next_x? number The point a race checkpoint points to; defaults to its own position.
---@field next_y? number
---@field next_z? number
---@field radius? number 0..100, default 3.
---@field color? integer 0xRRGGBB, default red.
---@field virtual_world? integer
---@field interior? integer

---Creates a checkpoint owned by this resource. A player who is already inside gets `checkpoint_enter`. Death, a change
---of world and walking out raise `checkpoint_leave`; destroying the checkpoint and the player leaving the server raise
---nothing.
---@param spec CheckpointSpec
---@return Checkpoint|nil checkpoint, string|nil err
function dlmp.create_checkpoint(spec) end

---@param checkpoint Checkpoint
---@return boolean|nil ok, string|nil err
function dlmp.destroy_checkpoint(checkpoint) end

---Returns the checkpoints this resource created that still exist, as `dlmp.objects` lists objects.
---@return Checkpoint[]
function dlmp.checkpoints() end

---@alias WorldMarkerKind "cylinder"|"arrow"|"ring"|"corona"

---A cylinder stands on the ground or the water below its position; an arrow is a cone pointing down that sits on a
---surface within 1.5 m below its position; a ring faces its target; a corona is a glow. A player is inside a cylinder
---within `size` of its axis and up to `size` above its position, inside the rest within `size` of the position. Each
---player sees the 12 nearest cylinders, arrows and rings and the 32 nearest coronas of its world; the game draws the
---first three kinds in 32 slots shared with the player's checkpoints, so a marker past them is not drawn.
---@class WorldMarkerSpec
---@field x number
---@field y number
---@field z number
---@field kind? WorldMarkerKind Defaults to "cylinder".
---@field size? number Above 0, at most 100; default 1.
---@field color? integer 0xRRGGBB, default 0xFFC000.
---@field alpha? integer 0..255; default 85 for a cylinder, 255 for the rest.
---@field target_x? number The point a ring faces; defaults to its own position, which faces the ring east.
---@field target_y? number
---@field target_z? number
---@field player? Player Shows the marker to this player only; only this player raises its events.
---@field virtual_world? integer
---@field interior? integer

---Creates a world marker owned by this resource. A player who is already inside gets `world_marker_enter`. Death, a
---change of world and walking out raise `world_marker_leave`; destroying the marker and the player leaving the server
---raise nothing.
---@param spec WorldMarkerSpec
---@return WorldMarker|nil marker, string|nil err
function dlmp.create_world_marker(spec) end

---@param marker WorldMarker
---@return boolean|nil ok, string|nil err
function dlmp.destroy_world_marker(marker) end

---Returns the world markers this resource created that still exist, as `dlmp.objects` lists objects.
---@return WorldMarker[]
function dlmp.world_markers() end

---Every size must be above 0 and at most 12000; the position, both corners of a box, or every point of a polygon at
---both its heights, must lie within the world. Points on the surface count as inside.
---@class ColshapeForm
---@field kind "sphere"|"cylinder"|"box"|"polygon"
---@field x? number Center of a sphere or of a cylinder's base; required for both.
---@field y? number
---@field z? number
---@field radius? number Required for a sphere and a cylinder.
---@field height? number Height of a cylinder above its base; required for a cylinder.
---@field min_x? number Lower corner of a box; required for a box.
---@field min_y? number
---@field min_z? number Also the floor of a polygon; required for a box and a polygon.
---@field max_x? number Upper corner of a box, above the lower corner on every axis; required for a box.
---@field max_y? number
---@field max_z? number Also the roof of a polygon, above its floor; required for a box and a polygon.
---@field points? ColshapePoint[] Corners of a polygon in order, in either direction, as a list without holes (a hole raises an error): 3 to 256, with edges that neither cross nor touch except where neighbors meet, so no point repeats. Required for a polygon, which is a prism from `min_z` to `max_z` over them.

---A corner of a polygon colshape on the ground plane.
---@class ColshapePoint
---@field x number
---@field y number

---@class ColshapeSpec: ColshapeForm
---@field virtual_world? integer
---@field interior? integer

---Creates a colshape owned by this resource. A colshape is an invisible trigger: the server tests every player and
---vehicle against it using the server-side position, without client involvement. `colshape_enter` is raised for
---anything already inside. A death, a wreck, a change of world and moving out raise `colshape_leave`; destroying the
---colshape, a player leaving the server and a vehicle being destroyed raise nothing, so a count kept from these events
---must also handle `player_disconnect`. Reads are accurate as of the last check. Events for a burst of crossings by one
---client (its player and the vehicles it controls) may arrive late, and a crossing reversed before its event is raised
---raises nothing.
---@param spec ColshapeSpec
---@return Colshape|nil colshape, string|nil err
function dlmp.create_colshape(spec) end

---@param colshape Colshape
---@return boolean|nil ok, string|nil err
function dlmp.destroy_colshape(colshape) end

---Returns the colshapes this resource created that still exist, as `dlmp.objects` lists objects.
---@return Colshape[]
function dlmp.colshapes() end

---@class ObjectSpec
---@field model integer A game object model, a weapon model (321..373), or a resource model from `dlmp.get_model`.
---LOD, vehicle and ped models are rejected. A weapon model keeps its size and has no collision: players, vehicles and
---shots pass through its object. A resource model keeps its size and goes, with its objects, when its resource stops.
---@field x? number Required unless attached; when attached, the offset (default 0).
---@field y? number
---@field z? number
---@field rx? number Degrees, default 0; relative to the parent when attached.
---@field ry? number
---@field rz? number
---@field scale? number Times the model's size, as `Object:set_scale`; default 1.
---@field collision? boolean False creates it without collision, as `Object:set_collision`; default true.
---@field stream_distance? number Maximum distance from a player's view at which it is shown; default 300, up to 1500.
---Each player sees the nearest 12000.
---@field attach_to? Player|Vehicle|Object The object inherits the parent's scope. An object of the satchel's model
---(363) cannot hang on another object, as `Object:attach` says.
---@field bone? PedBone Attaches to this bone of an `attach_to` player, as `Object:attach_bone`; rejected for any other
---parent.
---@field player? Player Shows it only to this player.
---@field virtual_world? integer
---@field interior? integer

---Creates an object. A player teleported or spawned onto objects finds the nearest of them in place at the destination.
---Each player sees the nearest 12000; the server holds up to 65536 objects.
---@param spec ObjectSpec
---@return Object|nil object, string|nil err
function dlmp.create_object(spec) end

---Removes the object and everything attached to it, without raising events.
---@param object Object
---@return boolean|nil ok, string|nil err
function dlmp.destroy_object(object) end

---Returns the objects this resource created that still exist, those of its loaded maps included, oldest first. Objects
---of other resources are not listed. An object removed with what it was attached to is gone from the list, and a stop leaves
---nothing in it.
---@return Object[]
function dlmp.objects() end

---@class ActorSpec
---@field model integer A player skin or a resource ped model, as `Player:set_skin` takes.
---@field variant? integer Skin variant (default 1).
---@field x number
---@field y number
---@field z number
---@field heading? number Degrees, default 0.
---@field on_ground? boolean Each client stands it on the surface under `x, y, z` (searched from 2 units above `z` down to 4 below) instead of exactly at `z`, for a point whose ground height is not known; `Actor:position` still returns the given `z`. Default false.
---@field virtual_world? integer
---@field interior? integer

---Creates an actor. Players in its virtual world and interior see it within 150 units; each player sees the nearest 100.
---The server holds up to 1000 actors.
---@param spec ActorSpec
---@return Actor|nil actor, string|nil err
function dlmp.create_actor(spec) end

---@param actor Actor
---@return boolean|nil ok, string|nil err
function dlmp.destroy_actor(actor) end

---Returns the actors this resource created that still exist, as `dlmp.objects` lists objects.
---@return Actor[]
function dlmp.actors() end

---@class WeaponSpec
---@field weapon integer A hitscan weapon: 22..34 or 38.
---@field x number
---@field y number
---@field z number
---@field rx? number Degrees, default 0.
---@field ry? number Degrees, default 0.
---@field rz? number Degrees, default 0.
---@field virtual_world? integer
---@field interior? integer

---Stands a weapon in the world. It aims along its rotation and does not fire until told. Players in its virtual world and
---interior get it within 350 units; each player gets the nearest 64. The server holds up to 1000 weapons.
---@param spec WeaponSpec
---@return Weapon|nil weapon, string|nil err
function dlmp.create_weapon(spec) end

---@param weapon Weapon
---@return boolean|nil ok, string|nil err
function dlmp.destroy_weapon(weapon) end

---Returns the weapons this resource stood in the world with `dlmp.create_weapon` that still exist, as `dlmp.objects`
---lists objects.
---@return Weapon[]
function dlmp.weapons() end

---@alias EffectName "smoke"|"smoke_small"|"flare"|"dust"|"fountain"|"hydrant"

---@class EffectSpec
---@field effect EffectName `smoke` is a large cloud, `smoke_small` a small puff, `flare` a red signal flare with dark
---smoke, `dust` blowing sand, `fountain` and `hydrant` jets of water.
---@field x? number Required without `attach_to`; with it, the offset from that entity's origin, default 0 and at most 50 on
---each axis, which turns with the entity.
---@field y? number
---@field z? number
---@field attach_to? Player|Vehicle The effect follows it and is in its virtual world and interior.
---@field duration_ms? integer How long it plays, from 1 to 3600000; without it, until it is destroyed.
---@field virtual_world? integer
---@field interior? integer

---Creates an effect. Players in its virtual world and interior see it within 200 units (of its player or vehicle when
---attached); each player sees the nearest 128. A player who comes into range later sees it for the rest of its
---duration, and an ended effect is never shown again. The server holds up to 4096 effects, a resource up to 1024 and a
---player or vehicle up to 4.
---@param spec EffectSpec
---@return Effect|nil effect, string|nil err
function dlmp.create_effect(spec) end

---@param effect Effect
---@return boolean|nil ok, string|nil err
function dlmp.destroy_effect(effect) end

---Returns the effects this resource created that still play, as `dlmp.objects` lists objects.
---@return Effect[]
function dlmp.effects() end

---@class SoundSpec
---@field url? string `http://` or `https://` with a DNS name or a public IPv4 address, at most 255 characters; the client
---plays MP3, AAC, WAV, FLAC and WMA. A sound takes either `url` or `file`.
---@field file? string The path of an audio file (`mp3`, `aac`, `m4a`, `wav`, `flac`, `wma`) among this resource's client
---files.
---@field x? number Required without `attach_to`, within the world: |x|, |y| <= 6650, -200 <= z <= 4000. With it, the
---offset from that entity's origin, default 0 and at most 50 on each axis, which turns with the entity.
---@field y? number
---@field z? number
---@field attach_to? Player|Vehicle|Object|Actor The sound follows it and is in its virtual world and interior.
---@field volume? number 0..1, default 1
---@field distance? number How far it is heard, in meters: above 0, at most 500, default 50.
---@field player? Player The only player who hears it.
---@field virtual_world? integer
---@field interior? integer

---Places an audio stream in the world. Players in its virtual world and interior hear it within its `distance` (of the
---entity when attached, and only while that entity is streamed to them); each player hears the nearest 4. A player who
---comes into earshot starts the stream from where its host is now, and a file from its start. The client asks its player
---before it first connects to the host of a URL; a file plays without a question once the resource's client files have
---arrived. The player can turn streams off, so a created sound is not always heard. The server holds up to 1024 sounds,
---and an entity up to 4.
---@param spec SoundSpec
---@return Sound|nil sound, string|nil err
function dlmp.create_sound(spec) end

---@param sound Sound
---@return boolean|nil ok, string|nil err
function dlmp.destroy_sound(sound) end

---Returns the sounds this resource created that still exist, as `dlmp.objects` lists objects.
---@return Sound[]
function dlmp.sounds() end

---@alias UiIcon "pin"|"target"|"flag"|"star"|"skull"|"person"|"car"|"house"|"money"|"heart"|"shield"|"food"|"water"|"energy"|"fuel"|"warning"|"lock"|"unlock"

---An on-screen marker: an icon, a text and the distance, drawn over the world at any distance; when it is off screen,
---an arrow at the screen edge points toward it. It is placed at a coordinate or on `attach_player` or
---`attach_vehicle`; an attached marker follows the entity, takes its scope and is removed when the entity leaves or is
---removed. `player` shows it to that player only. A player does not see a marker attached to itself.
---@class ObjectiveMarkerSpec
---@field x number|nil Required unless attached.
---@field y number|nil
---@field z number|nil
---@field attach_player Player|nil
---@field attach_vehicle Vehicle|nil
---@field icon UiIcon|nil Defaults to "pin"; any other name raises a Lua error.
---@field text string|nil Up to 63 bytes.
---@field color integer|nil 0xRRGGBB; defaults to the theme's accent color.
---@field player Player|nil
---@field virtual_world integer|nil
---@field interior integer|nil

---@param spec ObjectiveMarkerSpec
---@return ObjectiveMarker|nil marker, string|nil err
function dlmp.create_objective_marker(spec) end

---@param marker ObjectiveMarker
---@return boolean|nil ok, string|nil err
function dlmp.destroy_objective_marker(marker) end

---Returns the objective markers this resource created that still exist, as `dlmp.objects` lists objects.
---@return ObjectiveMarker[]
function dlmp.objective_markers() end

-- --- Maps and editing ---

---Returns the names of this resource's maps (`maps/<name>.toml` in its directory).
---@return string[] names
function dlmp.list_maps() end

---Returns a map document as a table, including any sections beyond those `save_map` lists. `autosave` reads the draft
---instead. A document that fails the checks `load_map` applies is an error here too.
---@param name string a-z, 0-9, - and _, up to 64.
---@param opts { autosave: boolean|nil }|nil
---@return table|nil document, string|nil err
function dlmp.read_map(name, opts) end

---Validates the document and replaces the whole file; on any failure the previous map is kept. Sets `saved_at` and
---`version`: 2 when the document has a `scenario` section or a `spawn` field, 1 otherwise.
---@param name string
---@param document table The lists `object`, `vehicle`, `pickup`, `point`, `label`, `blip`, `marker`, `gang_zone`,
---`building_removal`, `colshape`, `checkpoint` and `effect`, and the `scenario` section (see Maps and scenarios);
---other sections are kept as is. An object, a vehicle or a pickup with `spawn = false` waits for `Map:spawn`; an object
---that is attached or carries others cannot wait. An object's
---`model` is a game model number or `"resource/model"`, a model a resource ships, which `load_map` finds among the
---running resources and which keeps its size. An object takes `scale` (0.1..10, as `Object:set_scale`),
---`collision = false` (as `Object:set_collision`; on by default) and `materials`, a list of
---`{ slot, color?, model?, model_slot? }` that `Object:set_material` takes, each slot once; past the world's 64 source
---models the document is refused. An object of the satchel's model (363) cannot hang on another object. An
---`effect` entry plays its `preset` (an `EffectName`) at `pos` with `interior` until the map is unloaded, as
---`dlmp.create_effect` makes it for this resource; past the resource's 1024 effects the load is refused.
---@param opts { autosave: boolean|nil }|nil
---@return boolean|nil ok, string|nil err
function dlmp.save_map(name, document, opts) end

---Creates a map's contents in a virtual world: objects, vehicles, pickups, labels, blips and markers at their
---coordinates, gang zones and building removals for everyone in that world, and colshapes, whose outlines are shown
---to nobody.
---Checkpoints remain templates (`Map:give_checkpoint`), and entities marked `spawn = false` wait for `Map:spawn`.
---Creation is all or nothing: nothing is created if the server has no room for everything or an object names a model
---of a resource that is not running. The created elements belong to this resource. `autosave` loads the draft that
---`save_map` wrote with `autosave`, so an editor can play what it is editing.
---@param name string
---@param opts { virtual_world: integer|nil, autosave: boolean|nil }|nil
---@return Map|nil map, string|nil err
function dlmp.load_map(name, opts) end

---Starts an edit session for the player: its camera flies freely, its controls are taken over, and it proposes
---selections and poses for this resource's objects, vehicles, pickups, gang zones and colshapes. These reach this
---resource as `entity_select(player, entity|nil, mode)` and `entity_edit(player, entity, x, y, z, rx, ry, rz)`; for a
---vehicle `rx, ry, rz` are pitch, roll and heading, and for a pickup they are 0. For a gang zone the event is
---`entity_edit(player, zone, min_x, min_y, max_x, max_y)`, raised only for a zone shown to the player. For a colshape
---it is `entity_edit(player, colshape, form)`, with a `ColshapeForm` of the colshape's kind, raised only for a colshape
---whose outline is shown to the player (`Colshape:show`); a polygon's form may have points added or removed. Apply a proposal with `set_position` / `set_rotation`,
---`Pickup:set_position`, `GangZone:set_area`, `Colshape:set_form`, or `dlmp.set_vehicle_position` /
---`dlmp.set_vehicle_rotation`; a proposal left unapplied is discarded. Vehicles: only one nobody is using, and not a
---train or a wreck; freeze it, or its physics moves it away from the pose the player sees. Pickups: only one shown to
---the player; a collected pickup waiting to respawn is not. The session ends with `end_edit`, when this resource stops,
---or when the player leaves or dies (`edit_end`). The player must be alive and on foot. The camera is the player's
---stream center: in a shared world it lets the player see whatever is around any point, so give each session its own
---world. A menu or dialog the resource showed stays open after the session ends; guard its callbacks.
---The client's Studio, the session's workspace, is driven with `dlmp.studio_state`, `studio_rows` and `studio_form`;
---the player's actions in it come as `studio_action(player, name, args)` (docs/protocol/editor.md §StudioAction).
---@param player Player
---@param opts { grid: number|nil, angle: number|nil, camera: EditCameraPose|nil }|nil Snap steps: meters 0..1000 and degrees
---0..360, 0 = none. `camera`: where the session's camera starts, as `Player:edit_camera` reports it; without it, where the
---player looks.
---@return boolean|nil ok, string|nil err
function dlmp.begin_edit(player, opts) end

---@param player Player
---@return boolean|nil ok, string|nil err
function dlmp.end_edit(player) end

---Updates the edit session: the snap steps, whether the next click on an entity is a pick (`entity_select` with mode
---`"pick"`: an entity named for this resource, such as a parent to attach to or what a reference names; the selection
---stays), and the selected entity.
---@param player Player
---@param opts { grid: number|nil, angle: number|nil, pick: boolean|nil, selected: Object|Vehicle|Pickup|GangZone|Colshape|false|nil }
---@return boolean|nil ok, string|nil err
function dlmp.update_edit(player, opts) end

---What a scene group, a row, a form, a reference or a link is: the client draws each kind with its own icon and
---color, and shows `rule`, `variable` and `timer` on the scene list's Logic tab. A colshape's kind names its form.
---@alias StudioKind "object"|"vehicle"|"pickup"|"point"|"label"|"blip"|"marker"|"gang_zone"|"colshape_box"|"colshape_sphere"|"colshape_cylinder"|"checkpoint"|"building_removal"|"effect"|"rule"|"variable"|"timer"

---@class StudioGroup
---@field key string 1..16 of a-z, 0-9 and _.
---@field label string Up to 32 bytes.
---@field kind StudioKind|nil What its rows are; nil when they differ, and each row names its own.
---@field count integer|nil Rows in the group.

---@class EditCameraPose A camera's place and the direction it looks along, at least 0.5 long.
---@field x number
---@field y number
---@field z number
---@field front_x number
---@field front_y number
---@field front_z number

---@class StudioStateSpec
---@field title string|nil The document's name, up to 64 bytes.
---@field unsaved boolean|nil
---@field picking boolean|nil A pick is under way: the next click on a row or an entity is a pick.
---@field play_spawn boolean|nil Play starts at the map's first spawn point; the player sets it (`setting` `play_spawn`).
---@field rev integer|nil The document's revision; a field edit carries the revision of its form.
---@field undo integer|nil Steps that can be undone.
---@field redo integer|nil
---@field interior integer|nil The interior the session shows.
---@field selected string|nil The selected row's id.
---@field hint string|nil What to do next, up to 160 bytes.
---@field sources ("game"|"vehicle"|"pickup"|"logic"|"effect"|"building"|"model")[]|nil The library sources taken;
---`building`: a picked building of the game's map; `model`: the models of the running resources, keyed
---`model:<resource>/<model>`.
---@field groups StudioGroup[]|nil The scene list's groups, up to 16, in order.

---Opens or updates the Studio of the player's edit session: the workspace the client draws (the library, the scene
---list, the inspector, the toolbar and the hints). `nil` closes it; the end of the session closes it too. The player's
---actions in it come as `studio_action(player, name, args)`. Only the resource that opened the session can drive it.
---An id is 1 to 64 bytes of `A-Z a-z 0-9 _ . -`. Fails on a field past its limit.
---@param player Player
---@param state StudioStateSpec|nil
---@return boolean|nil ok, string|nil err
function dlmp.studio_state(player, state) end

---@class StudioRowSpec
---@field id string
---@field group string The key of its group in the last state.
---@field kind StudioKind|nil What it is; nil: its group's kind.
---@field catalog "game"|"vehicle"|"pickup"|"model"|nil The library its model is of: the client names the row by it;
---`model`: a resource model by the number `dlmp.get_model` gives.
---@field model integer|nil
---@field name string|nil Up to 48 bytes; empty or nil: the client names it by its model.
---@field depth integer|nil 0..64: the levels it hangs under another row.
---@field off boolean|nil It cannot be picked now.
---@field broken boolean|nil It names what the document lacks.

---@class StudioRowsSpec
---@field group string|nil Its group's key; nil for a search.
---@field search string|nil The search text this answers, up to 32 bytes.
---@field page integer|nil Of the group, from 0.
---@field total integer|nil Rows of the group, or found.
---@field around string|nil The id the client scrolls to.
---@field rows StudioRowSpec[]|nil Up to 50.

---Sends the player's Studio a page of its scene list: the answer to a `rows` or `search` action.
---@param player Player
---@param page StudioRowsSpec
---@return boolean|nil ok, string|nil err
function dlmp.studio_rows(player, page) end

---An item of the inspector, in order. A field (`number`, `toggle`, `text`, `color`, `choice`) holds a value;
---`reference` names another row, which the player picks (`pick_begin`, then `pick` or `entity_select` with mode
---`"pick"`); `add` offers what can be added (`set_field` with one of its options); `block` holds the fields after it
---in its group, up to the next block, add, note or group; `note` is a line of text; `link` is a place in the world the
---form names, and the client draws lines from each link with `from` to the others.
---@class StudioFieldSpec
---@field type "number"|"toggle"|"text"|"color"|"choice"|"reference"|"add"|"block"|"note"|"link"
---@field key string|nil 1..16 of a-z, 0-9 and _: what `set_field`, `pick_begin` and `block` name; fields and blocks
---share them. None for a note or a link.
---@field group string|nil The inspector's group, up to 32 bytes.
---@field label string|nil Up to 32 bytes.
---@field value number|boolean|string|integer|nil A number within min..max, a toggle, a text within max_len, a color 0xRRGGBB (nil for none where `none` allows), a choice among `options`, a reference's row id (nil for none).
---@field min number|nil Number: required.
---@field max number|nil Number: required.
---@field whole boolean|nil Number: whole values only.
---@field axis "x"|"y"|"z"|nil Number: shown as that axis of a triple.
---@field max_len integer|nil Text: 1..255, required.
---@field none boolean|nil Color: none is allowed.
---@field options string[]|nil Choice and add: 1..32 of 1..32 bytes.
---@field kind StudioKind|nil Reference: the kind of the row it names, nil when the document lacks it. Link: what is there.
---@field shown string|nil Reference: the name of the row it names, up to 48 bytes.
---@field empty string|nil Reference: what naming none means, up to 48 bytes; given, the player may clear it (`set_field`
---with no value).
---@field logic boolean|nil Reference: its pick takes a row of the Logic tab, a variable or a timer.
---@field go boolean|nil Reference: it only leads to the row it names, which a click selects; no pick begins.
---@field title string|nil Block: up to 32 bytes.
---@field remove boolean|nil Block: the actions offered (`block` with `args.value` `"remove"`, `"up"` or `"down"`).
---@field up boolean|nil
---@field down boolean|nil
---@field text string|nil Note: 1..160 bytes.
---@field warning boolean|nil Note: drawn as a warning.
---@field pos number[]|nil Link: `{ x, y, z }` in the world.
---@field name string|nil Link: up to 48 bytes.
---@field from boolean|nil Link: the lines start here.
---@field on_demand boolean|nil Link: it waits for `Map:spawn`.

---@class StudioFormSpec
---@field id string The row it edits.
---@field rev integer|nil The document's revision the form shows.
---@field title string|nil Up to 48 bytes.
---@field catalog "game"|"vehicle"|"pickup"|"model"|nil
---@field model integer|nil
---@field kind StudioKind|nil What it edits.
---@field parent string|nil The id of the row it hangs on.
---@field attributes boolean|nil It has attributes the player may edit.
---@field duplicate boolean|nil The actions offered.
---@field delete boolean|nil
---@field attach boolean|nil
---@field detach boolean|nil
---@field replace boolean|nil Replace its model with another library entry.
---@field fields StudioFieldSpec[]|nil In order; with the attributes, up to 512.
---@field attrs { key: string, value: string }[]|nil Keys of A-Z a-z 0-9 _ up to 32 bytes, values of 1..64 bytes.

---Sends the inspector of the player's Studio; `nil` clears it. The core checks every `set_field`, `set_attr`,
---`remove_attr`, `duplicate`, `delete`, `attach_begin`, `detach`, `replace`, `pick_begin` and `block` against the last
---form sent: its id, revision, keys, types and limits. An edit or a block action made on an older revision is answered
---by the core and never reaches this resource. When a form fails to go, the core drops the last one too and takes no action on a form until one goes.
---@param player Player
---@param form StudioFormSpec|nil
---@return boolean|nil ok, string|nil err
function dlmp.studio_form(player, form) end

---Answers an action of the player's Studio after the messages it changed: `key` is what it answers (a field's key,
---`attr:<key>`, an action's name), `text` why it was refused or what was done, up to 160 bytes.
---@param player Player
---@param key string Up to 40 bytes.
---@param ok boolean
---@param text string|nil
---@return boolean|nil ok, string|nil err
function dlmp.studio_answer(player, key, ok, text) end

-- --- Dialogs, menus and views ---

---@class TableColumn
---@field title? string Up to 31 bytes, single line.
---@field align? "left"|"center"|"right" Defaults to "left".

---@class TableCell
---@field text? string Up to 63 bytes, single line.
---@field color? integer 0xRRGGBB; defaults to the theme's text color.

---@class TableSpec
---@field title? string Up to 63 bytes, single line.
---@field columns (string|TableColumn)[] 1..8 columns.
---@field rows? (string|number|TableCell)[][] Up to 256 rows, one cell per column. Paginate longer tables yourself.

---@class TableDialogSpec: TableSpec
---@field kind "table"
---@field button1? string Up to 31 bytes, single line; defaults to "OK".
---@field button2? string Up to 31 bytes, single line; no second button by default. Esc does not press it: Esc opens the client's pause menu.

---@class DialogSpec
---@field kind? "message"|"list"|"input" Defaults to "message". For `table`, use a `TableDialogSpec`.
---@field title? string Up to 63 bytes, single line.
---@field text? string Text of a message or input dialog, up to 1023 bytes.
---@field items? string[] Rows of a list dialog: 1..64 single-line rows, 1023 bytes in total.
---@field button1? string Up to 31 bytes, single line; defaults to "OK".
---@field button2? string Up to 31 bytes, single line; no second button by default. Esc does not press it: Esc opens the client's pause menu.

---@class FormField
---@field name string Key of the value in the callback's `values`; unique within the form, single line, up to 63 bytes. Never sent to the client.
---@field label string Single line, up to 63 bytes.
---@field type "text"|"number"|"slider"|"checkbox"|"select"
---@field value? string|number|boolean Initial value. Defaults: "" for text, 0 for number (or `min` when 0 is out of range), false for checkbox, 1 for select.
---@field max_length? integer Text only: 1..255 bytes; defaults to 64.
---@field min? number Number and slider; required for a slider. Must be within -1e12..1e12 and less than `max`.
---@field max? number Number and slider; required for a slider.
---@field step? number Number and slider; required for a slider. Values are `min + k * step`; the step must be at least 1e-6 and at least 1e-9 times the largest bound. With a fractional step, values are rounded to 9 decimal places. An integer `step` with an integer `min` yields Lua integers.
---@field options? string[] Select only: 1..32 options, each a single line of 1..63 bytes. `value` and the answer are 1-based indices.

---@class FormSpec
---@field kind "form"
---@field title? string Up to 63 bytes, single line.
---@field fields FormField[] 1..16 fields. The encoded fields must fit in 1024 bytes, and so must their longest possible answers; a text field counts as 2 + `max_length` bytes.
---@field button1? string Up to 31 bytes, single line; defaults to "OK". Disabled while a number field holds an invalid value.
---@field button2? string Up to 31 bytes, single line; no second button by default. Esc does not press it: Esc opens the client's pause menu. Returns no values.

---@class MenuItemSpec
---@field name string Passed to the callbacks; unique within the whole menu, single line, up to 63 bytes. Never sent to the client.
---@field label string Single line, up to 63 bytes.
---@field value? string Shown on the right side of the row; up to 31 bytes, single line.
---@field description? string Shown below the list while the item is selected; up to 127 bytes, single line, wrapped on display.
---@field disabled? boolean The item can be highlighted and read but not selected or opened.
---@field items? MenuItemSpec[] Makes the item a submenu: selecting it opens this level and calls no callback.
---@field title? string Submenu title; defaults to `label`.

---@class MenuSpec
---@field title? string Up to 63 bytes, single line.
---@field items MenuItemSpec[] 1..256 items per level, at most 4 levels deep, at most 1024 items in the whole menu.

---Opens a modal dialog on a player's screen; works before the player spawns. Replaces the open dialog, whose callback
---is then never called; the callback is also never called when the dialog is hidden or the player leaves. Stopping the
---resource closes its dialogs.
---@param player Player
---@param spec DialogSpec|TableDialogSpec|FormSpec
---@param callback fun(player: Player, button: integer, item: integer|nil, text: string|nil, values: table<string, string|number|boolean>|nil) `button` is 1 or 2. `item` is the 1-based row of a list or of the table's current version, also set for the second button; nil for a table with no rows. `text` is the input's text, sanitized like chat. `values` holds a form's values by field name, only for the first button, already validated against each field: text is sanitized like chat, a select's choice is 1-based.
---@return boolean|nil ok, string|nil err
function dlmp.show_dialog(player, spec, callback) end

---Closes the player's open dialog, whichever resource showed it.
---@param player Player
---@return boolean|nil ok, string|nil err
function dlmp.hide_dialog(player) end

---Replaces the content of the table dialog this resource has open on a player's screen. The selection and scroll
---position are kept; a selected row past the new end moves to the last row. An answer to a replaced version is dropped
---and the table stays open, so a table that changes many times a second is hard to answer. Content equal to the current
---content is a no-op. On failure (`nil, err`) the old version stays current: keep the rows the callback indexes until
---the update succeeds.
---@param player Player
---@param spec TableDialogSpec
---@return boolean|nil ok, string|nil err
function dlmp.update_dialog(player, spec) end

---Shows a passive table, such as a scoreboard shown while a key is held. It has no buttons, returns no answer, does not
---capture input and is independent of the modal dialog. Replaces the player's passive table. The table is removed when
---the player dies or disconnects, or when this resource stops.
---@param player Player
---@param spec TableSpec
---@return boolean|nil ok, string|nil err
function dlmp.show_table(player, spec) end

---Replaces the content of the passive table this resource shows on a player's screen.
---@param player Player
---@param spec TableSpec
---@return boolean|nil ok, string|nil err
function dlmp.update_table(player, spec) end

---Hides the player's passive table, whichever resource showed it.
---@param player Player
---@return boolean|nil ok, string|nil err
function dlmp.hide_table(player) end

---Shows a menu at the side of a player's screen; works before the player spawns. The menu does not block game input:
---the player keeps moving and navigates it with their menu key bindings. Replaces the open menu, whose callbacks are
---then never called; on error the open menu stays, and `hide_menu` closes it. A dialog can appear on top of it.
---Stopping the resource closes its menus; the player's death does not.
---@param player Player
---@param spec MenuSpec
---@param callbacks? MenuCallbacks
---@return boolean|nil ok, string|nil err
function dlmp.show_menu(player, spec, callbacks) end

---Closes the player's open menu, whichever resource showed it.
---@param player Player
---@return boolean|nil ok, string|nil err
function dlmp.hide_menu(player) end

---A card the player must answer before it times out; `text` is required, `title` is optional.
---@class OfferSpec
---@field text string Up to 255 bytes, single line; wrapped on the card.
---@field title string|nil
---@field accept string|nil Label of the accept option; defaults to "Accept".
---@field decline string|nil Label of the decline option; defaults to "Decline".
---@field duration_ms integer 1000..300000

---Shows an offer on a player's screen. It does not block game input; the player answers with their own keys. A player
---has at most one offer: while one is open, the next call fails with `nil, err`, and the gamemode decides whether to
---retry later. `on_answer(player, "accept"|"decline"|"timeout")` is called once. `hide_offer`, stopping this resource
---or the player leaving ends the offer without a call; the player's death does not end it. A player handle kept in the
---callback refers to no one after that player leaves. The answer may arrive while the player is dead or elsewhere:
---check the player's state first.
---@param player Player
---@param spec OfferSpec
---@param on_answer? fun(player: Player, answer: "accept"|"decline"|"timeout")
---@return boolean|nil ok, string|nil err
function dlmp.show_offer(player, spec, on_answer) end

---Hides the player's open offer, whichever resource showed it.
---@param player Player
---@return boolean|nil ok, string|nil err
function dlmp.hide_offer(player) end

---A move to another server. `port` is required.
---@class RedirectSpec
---@field host string|nil A DNS name or an IPv4 address, up to 253 bytes; empty or nil is the address the player joined this server by.
---@field port integer 1..65535
---@field password string|nil The other server's password, up to 64 bytes without control characters; nil or empty for none.

---Offers the player a move to another server. The player's client asks the player on its own card, which shows the
---address; the player accepts or declines with the offer keys, and a question that runs out of time counts as declined.
---On an accepted move the launcher joins the other server with the same identity checks as a join from its server list:
---a server the player has never joined is confirmed in the launcher's window first, and the password is used for this
---join only. A player has at most one open move: a new call replaces it, and the replaced one calls back no more.
---`on_answer(player, "accept"|"decline")` is called once; the player leaving or this resource stopping ends the move
---without a call. "accept" is the player's answer, not the departure: the player leaves this server with a normal
---disconnect once the launcher starts the join, and the launcher or the player may still stop it.
---@param player Player
---@param spec RedirectSpec
---@param on_answer? fun(player: Player, answer: "accept"|"decline")
---@return boolean|nil ok, string|nil err
function dlmp.redirect_player(player, spec, on_answer) end

---An action field: a type name or a rule.
---@alias ViewFieldRule "boolean"|"number"|"integer"|"string"|ViewFieldSpec

---@class ViewFieldSpec
---@field type "boolean"|"number"|"integer"|"string"
---@field optional? boolean The page may omit the field; fields are required by default.
---@field min? number For a number or an integer; defaults to -(2^53 - 1).
---@field max? number For a number or an integer; defaults to 2^53 - 1.
---@field max_len? integer Maximum string length in bytes, 0..255; defaults to 255. Control characters are always rejected.

---@class ViewSpec
---@field entry string The page: an .html path listed in this resource's `[client].files`.
---@field input? "full"|"regions"|"none" `full` (default) captures the mouse and keyboard while the view is shown, except Esc, which opens the client's pause menu. `regions` shows a cursor and the mouse no longer turns the camera or fires: over the rectangles the page declares, mouse input goes to the page; elsewhere it is ignored (in an edit session, it goes to the edit tool). The keyboard stays with the game unless a text field on the page has focus; Esc takes the focus back. `none` only displays the page.
---@field actions? table<string, table<string, ViewFieldRule>> Actions the page may send: maps an action name ([a-z0-9_], 1..31 bytes) to its fields by name. Up to 64 actions with up to 16 fields each.

---@class ViewCallbacks
---@field on_ready? fun(view: View) Called when the page has loaded; actions are accepted from then on.
---@field on_action? fun(view: View, name: string, args: table<string, boolean|number|string>, revision: integer) Called for a declared action after validation against its fields: no undeclared fields, every required field present, numbers finite and in range (an integral value arrives as a Lua integer), strings within their maximum length. Only actions sent at the view's current revision arrive; `revision` is that one.
---@field on_close? fun(view: View, reason: "replaced"|"download"|"integrity"|"unavailable"|"page") Called when the view closes other than through `view:close()`: another view was opened for the player, a file could not be downloaded or failed verification, the client build has no browser, or the page failed.

---@class MenuCallbacks
---@field on_hover? fun(player: Player, name: string) Called when the player settles on an item, including the first item of each level they open. While the player scrolls through the list, not every item triggers it.
---@field on_select? fun(player: Player, name: string) Called when the player selects an item that was enabled when the menu was shown. The menu stays open, so this can fire again: close it with `hide_menu`, and check any cost or requirement of the selection here.
---@field on_close? fun(player: Player) Called when the player backs out of the root level; not called when the menu is replaced, hidden or closed because the player left.

---Opens a view from this resource's client files on a player's client; works before the player spawns. Replaces the
---player's open view. Stopping or reloading the resource closes its views, and so does the player leaving; their
---callbacks are then never called. Invalid arguments raise an error.
---@param player Player
---@param spec ViewSpec
---@param callbacks? ViewCallbacks
---@return View|nil view, string|nil err
function dlmp.open_view(player, spec, callbacks) end

---@class HudFocusSpec
---@field input? "full"|"regions"|"none" As `ViewSpec.input`; defaults to `full`.
---@field actions? table<string, table<string, ViewFieldRule>> As `ViewSpec.actions`.
---@field layer? "hud"|"view" Where the page is drawn while it has the input: `hud`, the default, keeps it in its place
---among the HUD pages, under the client's HUD widgets and chat; `view` draws it where a view is, over them.

---Gives this resource's HUD page (`[client].hud` in resource.toml) the player's input, as a view: the page already on
---the player's screen becomes the player's view, with no page load, and gets `darqlinemp.onFocus(true)`. It replaces the
---player's open view, and a view opened later replaces it. The view handle works as any view's: `view:send` snapshots
---reach the page with the view's revision, which starts at 0 with each focus, and actions arrive at `on_action` by their
---declared fields. `on_ready` is called once the page has loaded, at once when it has already. Closing the view, or
---replacing it, leaves the page on the screen without input, back in its place among the HUD pages. Fails for a
---resource without a HUD page; invalid arguments raise an error.
---@param player Player
---@param spec? HudFocusSpec
---@param callbacks? ViewCallbacks
---@return View|nil view, string|nil err
function dlmp.focus_hud(player, spec, callbacks) end

---Sends `data` as the latest snapshot of `topic` for screen `screen` of this resource (`[screens]` in resource.toml). Every
---player's client hands it to the screen's page, as `view:send` hands a snapshot to a view; a player who joins later gets
---the latest snapshot of each topic, and a snapshot that has not reached a player yet is replaced by a newer one of its
---topic. Snapshots last until the resource stops. `data` is encoded as JSON like a view's snapshot, up to 16 KiB; a
---topic is 1..31 bytes of `[a-z0-9_]`. Fails for a screen the resource does not declare, a camera screen, a bad topic
---and a ninth topic of a screen. A snapshot that does not fit or cannot be encoded raises an error.
---@param screen string
---@param topic string
---@param data any
---@return boolean|nil ok, string|nil err
function dlmp.send_screen(screen, topic, data) end

---Sends `data` as the latest snapshot of `topic` for this resource's HUD page (`[client].hud` in resource.toml), to every
---player, or to `player` alone when given. Every client hands it to the page through `darqlinemp.on`, with revision 0. A
---player who joins later gets the latest snapshot for all players of each topic; a player's own snapshots last until the
---player leaves, and for one player the newer of the two snapshots of a topic wins. A snapshot that has not reached a
---player yet is replaced by a newer one of its topic. Snapshots last until the resource stops. They leave the revision
---a focused page's actions carry (`dlmp.focus_hud`), so keep them on other topics than the focus's snapshots. `data` is
---encoded as JSON like a view's snapshot, up to 16 KiB; a topic is 1..31 bytes of `[a-z0-9_]`. Fails for a resource
---without a HUD page,
---a bad topic, a ninth topic for all players and a ninth of one player's own. A snapshot that does not fit or cannot be
---encoded raises an error.
---@overload fun(topic: string, data: any): boolean|nil, string|nil
---@param player Player
---@param topic string
---@param data any
---@return boolean|nil ok, string|nil err
function dlmp.send_hud(player, topic, data) end

---@class EffectGlow
---@field color? number[] Red, green and blue of 0..1 the surface emits times its own color.
---@field strength? number 0..100.

---@class EffectProperties
---@field tint? number[] `{r, g, b, a}`: red, green and blue of 0..10, alpha of 0..1.
---@field glow? EffectGlow Its color or its strength alone changes that one.
---@field opacity? number 0..1.
---@field scroll? number[] `{u, v}`: texture widths and heights a second, -100..100.
---@field uv_scale? number 0.01..100.
---@field uv_offset? number[] `{u, v}`: shares of the texture's width and height, -100..100.

---Changes the properties `properties` names of effect `effect` (one of `[effects]` of this resource, or
---`"<resource>.<effect>"` of a running resource) for every player: each value it names moves from where it is to the
---new one over `duration_ms` (0 by default, at most 600000), except `scroll`, which changes at once; a value it does not
---name keeps a change under way. The values last until the next change or the stop of the resource; a player who joins
---later draws what the others draw. Fails for an unknown effect, a property the effect does not declare, a value out of
---its range and a longer duration; an unknown key, `overlay` (the declaration fixes an effect's overlay) or a list of
---another length raises an error.
---@param effect string
---@param properties EffectProperties
---@param duration_ms? integer
---@return boolean|nil ok, string|nil err
function dlmp.set_effect(effect, properties, duration_ms) end

---@class ScreenCameraSpec
---@field x number
---@field y number
---@field z number
---@field look_x number The point the camera looks at, at least 0.01 m from its position.
---@field look_y number
---@field look_z number
---@field fov? number Horizontal field of view in degrees, 1..170; defaults to 70.
---@field virtual_world? integer Defaults to 0.
---@field interior? integer 0..255; defaults to 0.

---Places the camera of camera screen `screen` of this resource (`camera = true` in `[screens]`), until it is placed again
---or the resource stops. Only players in its virtual world and interior get it: their clients render it on the surfaces
---that show the screen, the two nearest cameras at once; elsewhere those surfaces show their own look. Placing it where
---it stands sends nothing. Fails for a screen the resource does not declare, a page screen, a coordinate past 100 000 m,
---a look point within 0.01 m, a `fov` outside 1..170 and an interior outside 0..255; a missing coordinate raises an
---error.
---@param screen string
---@param camera ScreenCameraSpec
---@return boolean|nil ok, string|nil err
function dlmp.set_screen_camera(screen, camera) end

-- --- HUD and theme ---
-- The target is a player or `dlmp.root`, and the last write wins. A write to the root overwrites the widget for
-- everyone and also applies to players who join later; a write to a player lasts until the next write to the root, and
-- removing it does not restore the root's widget. Any resource may overwrite an entry and then owns it; stopping a
-- resource removes only the entries it still owns.

---@class ProgressSpec
---@field value number Current fill of the bar, 0..1.
---@field to? number Fill the bar moves to on its own, 0..1; requires `duration_ms`.
---@field duration_ms? integer Time to reach `to`.
---@field label? string
---@field color? integer Bar color, 0xRRGGBB; defaults to the theme's line color.

---@class NotificationSpec
---@field text string
---@field color? integer 0xRRGGBB; defaults to the theme's text color.
---@field duration_ms? integer Defaults to 5000.

---@class AnnouncementSpec
---@field title string Non-empty, up to 63 bytes, single line.
---@field subtitle? string Up to 127 bytes, single line.
---@field color? integer Title color, 0xRRGGBB; defaults to the theme's text color.
---@field duration_ms integer 1..300000; the client hides the announcement on its own after this time.

---@class CountdownSpec
---@field duration_ms integer 1..86400000.
---@field label? string Shown above the time; up to 63 bytes, single line.

---@class StatusLineSpec
---@field label? string What the value is; up to 31 bytes, single line.
---@field text string The value; non-empty, up to 63 bytes, single line.
---@field color? integer Value color, 0xRRGGBB; defaults to the theme's text color.

---@class KillFeedEntry
---@field killer? Player Omit for a death with no killer. The nick is captured at call time and stays in the row after the player leaves.
---@field victim Player
---@field cause integer 0..255: a weapon id or another cause from `player_death`; a cause with no client icon is shown as a skull.

---Shows a centered title and subtitle, replacing the previous announcement. The client hides it after `duration_ms`.
---@param target Player|Element
---@param spec AnnouncementSpec
---@return boolean|nil ok, string|nil err
function dlmp.show_announcement(target, spec) end

---@param target Player|Element
---@return boolean|nil ok, string|nil err
function dlmp.hide_announcement(target) end

---Starts a countdown, replacing the previous one. The client counts down on its own and hides it at zero. Reaching zero
---raises no event and ends nothing: keep your own timer for what follows.
---@param target Player|Element
---@param spec CountdownSpec
---@return boolean|nil ok, string|nil err
function dlmp.show_countdown(target, spec) end

---@param target Player|Element
---@return boolean|nil ok, string|nil err
function dlmp.hide_countdown(target) end

---Sets a status line. Writing the same line again sends nothing, so a script may rewrite it every tick.
---@param target Player|Element
---@param slot integer 1..8, top to bottom.
---@param line StatusLineSpec
---@return boolean|nil ok, string|nil err
function dlmp.set_status_line(target, slot, line) end

---@param target Player|Element
---@param slot integer 1..8
---@return boolean|nil ok, string|nil err
function dlmp.clear_status_line(target, slot) end

---Adds a kill feed row. The feed keeps the last five rows, and the client shows each for 15 seconds. The core does not
---post deaths on its own: call this from `player_death`. The row keeps the nicks and player colors as of the call.
---@param target Player|Element
---@param entry KillFeedEntry
---@return boolean|nil ok, string|nil err
function dlmp.add_kill_feed(target, entry) end

---@param target Player|Element
---@return boolean|nil ok, string|nil err
function dlmp.clear_kill_feed(target) end

---Shows a progress bar, replacing the previous one. With `to` and `duration_ms`, the client moves the bar to `to` on
---its own, in either direction, with no further packets: call again only when the course changes (for example, a
---capture stops or reverses). Reaching `to` raises no event and does not hide the bar: the gamemode tracks the time and
---hides it. For a bar that is not moving, repeating the same values sends nothing. A value outside 0..1, a duration
---outside 1..=3600000 ms, a label over 64 bytes or an invalid color fails with `nil, err`; `to` without `duration_ms`,
---or the reverse, raises an error.
---@param target Player|Element
---@param spec ProgressSpec
---@return boolean|nil ok, string|nil err
function dlmp.show_progress(target, spec) end

---@param target Player|Element
---@return boolean|nil ok, string|nil err
function dlmp.hide_progress(target) end

---Adds a short notification at the side of the screen. Up to four are shown at once; a new one pushes out the oldest.
---The client hides each after `duration_ms` (5000 by default). An empty text, a text over 96 bytes, a duration outside
---1..=30000 ms or an invalid color fails with `nil, err`. Under load, a new notification may be dropped.
---@param target Player|Element
---@param spec NotificationSpec
---@return boolean|nil ok, string|nil err
function dlmp.add_notification(target, spec) end

---@param target Player|Element
---@return boolean|nil ok, string|nil err
function dlmp.clear_notifications(target) end

---@class GaugeSpec
---@field value number 0..1; a value out of range fails with `nil, err`.
---@field icon UiIcon|nil Any other name raises a Lua error.
---@field label string|nil Up to 31 bytes.
---@field color integer|nil 0xRRGGBB; defaults to the theme's line color.

---Sets one gauge in the block beside the radar, for example hunger, stamina, fuel or capture progress. Slots 1..6 set
---the order, top first. The client decides where the block is placed. Writing an unchanged gauge sends nothing, so a
---script may repeat the call.
---@param target Player|Element A player or `dlmp.root`; the root also applies to players who join later.
---@param slot integer
---@param spec GaugeSpec
---@return boolean|nil ok, string|nil err
function dlmp.set_gauge(target, slot, spec) end

---@param target Player|Element
---@param slot integer
---@return boolean|nil ok, string|nil err
function dlmp.clear_gauge(target, slot) end

---Sets the gamemode's speedometer fields, replacing the previous ones: `fuel` 0..1 and `locked`, each drawn only when
---set. The client computes the speed itself and never sends it to the server; the widget is shown only when the theme
---enables `show_speedometer`.
---@param target Player|Element
---@param spec {fuel: number|nil, locked: boolean|nil}
---@return boolean|nil ok, string|nil err
function dlmp.set_speedometer(target, spec) end

---@param target Player|Element
---@return boolean|nil ok, string|nil err
function dlmp.clear_speedometer(target) end

---A component of the game's own HUD.
---@alias DlmpHudPlace "top_left"|"top_center"|"top_right"|"bottom_left"|"bottom_center"|"bottom_right"
---@alias DlmpGameHudComponent "radar"|"health"|"armor"|"breath"|"money"|"weapon"|"wanted"|"zone_name"|"vehicle_name"|"clock"|"radio"

---Hides or shows one component of the game's own HUD for a player, or for everyone with `dlmp.root`. A write to
---`dlmp.root` replaces what was set for each player. A component is on the screen only while the theme's `game_hud`
---shows it too. A hidden component returns when the resource that hid it last stops. Hiding is presentation only: a
---modified client can still show the component.
---@param target Player|Element
---@param component DlmpGameHudComponent An unknown name raises a Lua error.
---@param visible boolean
---@return boolean|nil ok, string|nil err
function dlmp.set_game_hud_visible(target, component, visible) end

---Returns whether a component of the game's own HUD is not hidden for the target by `dlmp.set_game_hud_visible`. The
---theme is not taken into account. Raises a Lua error if the player has left.
---@param target Player|Element
---@param component DlmpGameHudComponent
---@return boolean
function dlmp.game_hud_visible(target, component) end

---The appearance of the built-in UI. Positions and width are fractions of the screen; `font_size` is in pixels at 1080p
---and scales with the screen height; `opacity` applies to panel backgrounds; colors are 0xRRGGBB.
---@class DlmpUiTheme
---@field show_chat boolean|nil
---@field show_nametags boolean|nil
---@field show_corner_label boolean|nil The label in the bottom right corner: the server's name and the player's nick.
---@field show_player_list boolean|nil
---@field show_player_list_ping boolean|nil Whether the player list shows each player's ping, the round trip `Player:ping` returns, updated once a second. Defaults to true.
---@field show_announcement boolean|nil
---@field show_countdown boolean|nil
---@field show_status boolean|nil
---@field show_kill_feed boolean|nil
---@field show_gauges boolean|nil
---@field show_speedometer boolean|nil Off by default.
---@field game_hud {[DlmpGameHudComponent]: boolean|"game"|"core"}|nil The components of the game's own HUD; only the named ones change. `"game"` shows a component as the game draws it, `"core"` shows the built-in widget in the theme's look instead, `false` hides it and `true` shows it the way it was drawn last. `dlmp.ui_theme()` returns `"game"`, `"core"` or `false`. `vehicle_name` is hidden by default, the rest are `"core"`. `weapon` is the weapon icon with its ammo, `radio` the name of the radio station the player tunes to in a vehicle. The built-in `radar` shows the game's minimap and its blips in the shape and the frame of `radar_shape` and `radar_frame`.
---@field speed_unit "kmh"|"mph"|nil Defaults to "kmh".
---@field label string|nil Name in the corner label, drawn in `color_text`; up to 31 bytes, longer raises a Lua error. If both this and `label_accent` are empty, the DarqlineMP wordmark is shown.
---@field label_accent string|nil Rest of the name, drawn in `color_accent`; up to 31 bytes.
---@field label_note string|nil Text after the name, up to 31 bytes; if empty, the player's nick is shown.
---@field style_kill_feed "rail"|"chip"|"board"|nil Defaults to "rail".
---@field style_status "rail"|"chip"|"board"|nil Defaults to "rail".
---@field style_countdown "rail"|"chip"|"board"|nil Defaults to "chip".
---@field game_hud_place {[DlmpGameHudComponent]: DlmpHudPlace}|nil Where each component of the game's own HUD stands; only the named ones change. A component in the place the game gives it keeps the game's arrangement; components moved to a place stack there in a column: clock, money, health, armor, breath, weapon, wanted, zone name, vehicle name, radio, radar from top to bottom. The built-in widgets that share the place move out of the column's way. By default `radar` and `radio` are at `"bottom_left"`, `zone_name` and `vehicle_name` at `"bottom_right"` and the rest at `"top_right"`. The game draws `zone_name`, `vehicle_name` and `radio` in its own place only: a place takes effect for them when they are `"core"` in `game_hud`. An unknown place raises a Lua error.
---@field game_hud_scale {[DlmpGameHudComponent]: number}|nil The size of each component, 0.75..1.5 of the game's own, in steps of 0.01; only the named ones change. The player's own HUD size, 0.85..1.25, multiplies it. A client draws the components of a place smaller when its column would take more than half the screen's height. Defaults to 1.
---@field radar_shape "circle"|"square"|"rect_bevel"|"rect_round"|nil The shape of the radar when `game_hud.radar` is `"core"`. The rectangles are wider than the circle and lower, with a 45-degree corner at the top right or with rounded corners; they show a band of the same map with the player below the middle, and a blip beyond the edge stands on the edge. The game's own radar stays round. Defaults to "rect_bevel".
---@field hud_show "always"|"context"|nil When the health, armor, breath, money and weapon of `game_hud` show, whoever draws them. `"context"` shows the health, armor, breath and money for about five seconds when the player presses the Show HUD stats key (Left Alt by default) and the health and armor when they change, the money when it changes, the breath while the player is under water, and the weapon with its ammo while one is in the player's hands, fists excepted. The wanted stars show while the player is wanted either way. Defaults to "context".
---@field hud_arrangement "game"|"column"|nil How the components stand in their own places. `"game"` keeps the game's arrangement. `"column"` stands them in one column at the top right: the ammo over the weapon's icon, the wanted stars while the player is wanted, the money, then the bars; the `clock` stands in the top right corner of the radar, or centered under a round one, and shows with it. A component moved to another place stacks there either way. Defaults to "column".
---@field radar_zoom number|nil How far the radar sees, 0.5..2 times the game's own range; the game still widens it at speed in a vehicle. Defaults to 1.
---@field radar_zoom_out boolean|nil Whether the player's Radar zoom out key (Z by default) widens the radar four times for two seconds. The game's own key for it does nothing either way. Defaults to true.
---@field radar_rotation "camera"|"north"|nil Whether the radar turns with the camera or keeps the north up. Defaults to "camera".
---@field radar_frame integer|nil The width of that radar's frame, 0..8 pixels at a screen height of 1080; 0 draws none. Defaults to 4.
---@field radar_frame_gradient "none"|"vertical"|"horizontal"|"diagonal"|"around"|nil How the frame runs from `color_radar_frame` to `color_radar_frame_end`: top to bottom, left to right, corner to corner, or around from the top to the bottom and back. "none" draws it in `color_radar_frame` alone. Defaults to "none".
---@field color_radar_frame integer|nil 0xRRGGBB. Defaults to 0x03040A.
---@field color_radar_frame_end integer|nil 0xRRGGBB. Defaults to 0xB548FF.
---@field style_game_hud "rail"|"chip"|"board"|nil The look of the `"core"` components of `game_hud`: bars on the frame, bars on a dark band, or numbers. Defaults to "rail".
---@field voice_place "bottom"|"top"|"bottom_left"|"bottom_right"|nil Where the microphone of the voice chat transmit indicator stands: centered above the speedometer, centered under the countdown, or in the bottom row to the left or right of the speedometer. No theme hides the indicator. Defaults to "bottom".
---@field font "sans"|"mono"|nil
---@field font_size integer|nil 10..48
---@field chat_rows integer|nil 1..40
---@field chat_width number|nil 0.1..1
---@field opacity number|nil 0..1, darkness of bands and panels; below about 0.5, text on a bright frame relies on its shadow
---@field glow number|nil 0..1, glow strength of the line, 0 for none; a player's own setting can lower it further
---@field color_text integer|nil
---@field color_name integer|nil
---@field color_time integer|nil
---@field color_line integer|nil start of the line
---@field color_accent integer|nil end of the line, its node and group titles
---@field color_panel integer|nil
---@field color_icon integer|nil cause icon in the kill feed
---@field color_health integer|nil health bar on nametags and of the `"core"` health component
---@field color_armor integer|nil the `"core"` armor component
---@field color_breath integer|nil the `"core"` breath component
---@field color_money integer|nil the `"core"` money component
---@field font_money "strong"|"text"|"mono"|"oxanium"|"teko"|nil The face of the `"core"` money: the theme's bold or regular face, the mono face, or the Oxanium or Teko display face the client ships. Its digits stand as tall as the bold face's whatever the face. Defaults to "strong".

---Sets fields of the built-in UI theme on every client, on top of the current values. An unknown field or a wrong type
---raises a Lua error; a value out of range fails with `nil, err`. The calling resource holds the theme until it calls
---`dlmp.reset_ui_theme` or stops (the default is then restored); calls from other resources fail meanwhile. A hidden
---widget still receives its data.
---@param theme DlmpUiTheme
---@return boolean|nil ok, string|nil err
function dlmp.set_ui_theme(theme) end

---Restores the default theme and releases it; fails while another resource holds the theme.
---@return boolean|nil ok, string|nil err
function dlmp.reset_ui_theme() end

---Returns the current built-in UI theme with every field set.
---@return DlmpUiTheme
function dlmp.ui_theme() end

-- --- Input actions ---

---Declares an input action on every client. The player binds its key on the keys screen; `default_key` is only a
---suggestion: a key name (`"A"`..`"Z"`, `"0"`..`"9"`, `"F1"`..`"F12"`, `"Space"`, `"Enter"`, `"Backspace"`, `"Tab"`,
---`"CapsLock"`, `"PageUp"`, `"PageDown"`, `"Home"`, `"End"`, `"Insert"`, `"Delete"`, `"Left"`, `"Up"`, `"Right"`,
---`"Down"`, `"LeftShift"`, `"RightShift"`, `"LeftCtrl"`, `"RightCtrl"`, `"LeftAlt"`, `"RightAlt"`, `"Numpad0"`..
---`"Numpad9"`, `"NumpadMultiply"`, `"NumpadAdd"`, `"NumpadSubtract"`, `"NumpadDecimal"`, `"NumpadDivide"`,
---`"Semicolon"`, `"Equals"`, `"Comma"`, `"Minus"`, `"Period"`, `"Slash"`, `"Backquote"`, `"LeftBracket"`,
---`"Backslash"`, `"RightBracket"`, `"Apostrophe"` (punctuation keys by their place on a US keyboard), `"MouseLeft"`,
---`"MouseRight"`, `"MouseMiddle"`, `"MouseX1"`, `"MouseX2"`), optionally prefixed with any of `Ctrl+`, `Shift+`, `Alt+`
---(`"Ctrl+Z"`; such a chord may use a key that the core or the game uses without modifiers), or nil for none. The server receives only `player_action(player, name, pressed)`, never the
---key. The client suppresses the action while the player is typing or in a menu, but the server cannot verify this; the
---action also fires before spawn and while dead, so check the player before acting on it. Unregistering a held action
---fires its release; a disconnect does not, so clear a player's held actions on `player_disconnect`. If a client's
---controls already use the key, that client leaves the action unbound until the player binds a key. Fails with
---`nil, err` for a name that is not lowercase letters, digits and `_` up to 32 bytes, a description over 64 bytes or
---longer than one line, an already declared name, more than 64 actions, or a default key used by the client (T, Y,
---B, O, CapsLock, F1, F2, F5, F7, F8, F11, F12, Backspace), by the game's stock controls (the left, right and middle
---mouse buttons among them), by a platform action or by another action. The stock key of a platform action (K, L, G,
---LeftAlt, Tab, Z) is available only to the resource that moved that action or turned it off with
---`dlmp.set_platform_action_key`. The calling resource owns the action until `dlmp.unregister_action` or until the
---resource stops.
---@param name string
---@param description string
---@param default_key? string
---@return boolean|nil ok, string|nil err
function dlmp.register_action(name, description, default_key) end

---Removes an action declared by this resource from every client.
---@param name string
---@return boolean|nil ok, string|nil err
function dlmp.unregister_action(name) end

---Changes the default key of a platform action or, with `false`, disables it for everyone. The actions and their stock
---keys are `engine` (K), `lights` (L), `passenger` (G, enter a vehicle as a passenger), `show_hud` (LeftAlt, show the HUD
---stats), `player_list` (Tab, held) and `radar_zoom_out` (Z). A key the player bound themselves is kept; a disabled
---action stays disabled. While the action is moved or disabled, this resource may give its stock key to an action of its
---own with `dlmp.register_action`:
---```lua
---dlmp.add_event_handler("resource_start", dlmp.resource_root, function()
---    dlmp.set_platform_action_key("show_hud", false)
---    dlmp.register_action("interact", "Interaction menu", "LeftAlt")
---end)
---```
---An unknown action or a key of the wrong type raises a Lua error. An unknown key name, a key that
---`dlmp.register_action` would reject, the stock key of another platform action, or an action whose key another resource
---holds fails with `nil, err`. The action's own stock key is accepted unless a declared action has it. The calling
---resource holds the key until `dlmp.reset_platform_action_key` or until the resource stops; the stop removes the
---resource's actions first, then restores the stock key.
---@param action "engine"|"lights"|"passenger"|"show_hud"|"player_list"|"radar_zoom_out"
---@param key string|false
---@return boolean|nil ok, string|nil err
function dlmp.set_platform_action_key(action, key) end

---Restores a platform action's stock key and releases it. Fails with `nil, err` while a declared action has that key:
---call `dlmp.unregister_action` first.
---@param action "engine"|"lights"|"passenger"|"show_hud"|"player_list"|"radar_zoom_out"
---@return boolean|nil ok, string|nil err
function dlmp.reset_platform_action_key(action) end

---Shows one player a prompt such as "[J] Sit" in the single prompt slot on the screen, replacing the previous one. The
---client inserts whichever key the player bound to the action; the press arrives through `player_action` like any
---other. If the client has no key bound to the action, the prompt says so. Repeating the same action and text sends
---nothing, so a script may call this every tick. Death does not hide the prompt. It is removed by
---`dlmp.hide_action_prompt`, when the action is removed, or when the resource that last wrote it stops. An undeclared
---action, or a text that is empty or over 64 bytes, fails with `nil, err`.
---@param player Player
---@param action string A name registered with `dlmp.register_action` by any resource.
---@param text string
---@return boolean|nil ok, string|nil err
function dlmp.show_action_prompt(player, action, text) end

---Hides the player's action prompt. With `action`, it hides only a prompt of that action, so a script does not take
---down a prompt another resource has shown since; an undeclared action fails with `nil, err`.
---@param player Player
---@param action? string
---@return boolean|nil ok, string|nil err
function dlmp.hide_action_prompt(player, action) end

-- --- Vehicles ---

---@class VehicleSpec The position must lie within the world (|x|, |y| <= 6650, -200 <= z <= 4000).
---@field model integer Vehicle model id (400..611), or a resource vehicle model from `dlmp.get_model`, which plays as its base. A train engine spawns a whole train on the track nearest to x, y, z: 537 (freight, three flatcars), 538 (passenger, three coaches), 449 (a tram); carriages (569, 570, 590) cannot be spawned on their own.
---@field x number
---@field y number
---@field z number Height of the bottom of the vehicle's collision, usually the ground level. A vehicle on wheels other than a trailer then stands on the nearest ground within 5 units above or below; a trailer or a boat falls from there.
---@field heading? number Degrees (default 0); a train faces along its track instead.
---@field clockwise? boolean Whether a train faces along its track (true, the default) or against it.
---@field color1? integer Primary color index, 0 .. 127 (default 0).
---@field color2? integer Secondary color index, 0 .. 127 (default 0).
---@field variant? integer[] The extras it shows, as `dlmp.set_vehicle_variant` takes them. Without it the server picks them at random by the model's rules, as the game does.
---@field dirt? integer Its dirt level, 0 (clean) .. 15. Without it the server picks one at random from 0 .. 14, as the game does.
---@field damage_proof? boolean Whether it is created damage-proof (default false); see `dlmp.set_vehicle_damage_proof`.
---@field respawn_delay? integer Seconds it may stand idle before the server respawns it at its creation point, 0 .. 86400 (default 0 = never); see `dlmp.set_vehicle_respawn_delay`.
---@field virtual_world? integer
---@field interior? integer

---@alias VehicleDoorName "bonnet"|"boot"|"front_left"|"front_right"|"rear_left"|"rear_right"

---A helicopter's winch: the magnet, or the small magnet (lifts only the RC Tiger).
---@alias VehicleWinch "magnet"|"small_magnet"

---Visible damage of a vehicle, one list per part type.
---@class VehicleDamageStatus
---@field panels? integer[] 7 entries: front-left wing, front-right wing, rear-left wing, rear-right wing, windscreen, front bumper, rear bumper; 0 intact .. 3 worst.
---@field doors? integer[] 6 entries: bonnet, boot, front-left, front-right, rear-left, rear-right; 0 intact, 2 bashed, 4 missing.
---@field lights? integer[] 4 entries: front-left, front-right, rear-right, rear-left; 0 intact, 1 smashed.
---@field wheels? integer[] 4 entries: front-left, rear-left, front-right, rear-right; 0 intact, 1 burst, 2 missing.

---Returns all vehicles, from every resource.
---@return Vehicle[]
function dlmp.vehicles() end

---Creates a vehicle owned by this resource (removed when the resource stops) and streams it to players in range. Each
---player sees the vehicles it sits in and the nearest others within 200 units, 1000 in all; the server holds up to 4096
---vehicles.
---@param spec VehicleSpec
---@return Vehicle|nil vehicle, string|nil err
function dlmp.create_vehicle(spec) end

---@param vehicle Vehicle
---@return boolean|nil ok, string|nil err
function dlmp.destroy_vehicle(vehicle) end

---Seats a player instantly (seat 0 = driver), removing them from their current vehicle first. Fails when the vehicle is
---in a different virtual world or interior from the player, and for seat 0 when the player is cuffed. A train numbers its carriages' seats after the engine's: 0
---is the driver, 1..5 are the engine's passengers, then five per carriage in train order (21 seats for 537 and 538).
---@param player Player
---@param vehicle Vehicle
---@param seat? integer
---@return boolean|nil ok, string|nil err
function dlmp.put_player_in_vehicle(player, vehicle, seat) end

---@param player Player
---@return boolean|nil ok, string|nil err
function dlmp.remove_player_from_vehicle(player) end

---Hitches `trailer` to `tractor`: every copy of the trailer is moved to the tractor's tow bar and follows the tractor
---from then on. Only pairs the game itself hitches are allowed: the tow truck (525) and the farm tractor (531) tow any
---car that is not a trailer (531 also its farm trailer 610); the semi trucks (403, 514, 515) and the baggage trailers
---(606, 607) tow any trailer; the utility van (552) tows its trailer 611; the baggage tug (485) and the tug (583) tow
---the trailers 606..608. Both vehicles must be intact, in the same world, within 25 of each other and not frozen. The
---trailer must have no driver and must not be hitched to another tractor, the tractor must tow nothing else, and the
---chain may be at most four links long. Repeating an existing hitch does nothing.
---@param trailer Vehicle
---@param tractor Vehicle
---@return boolean|nil ok, string|nil err
function dlmp.attach_trailer(trailer, tractor) end

---Unhitches `trailer` from the vehicle towing it; fails when nothing is towing it.
---@param trailer Vehicle
---@return boolean|nil ok, string|nil err
function dlmp.detach_trailer(trailer) end

---Sets a train's speed in km/h in the direction it faces (negative = reversing; at most 720 either way) on every copy.
---A driver continues from that speed; a train without a driver brakes to a stop. A driven train derails if it takes a
---curve too fast. Fails for a train that is off its rails.
---@param train Vehicle
---@param kmh number
---@return boolean|nil ok, string|nil err
function dlmp.set_train_speed(train, kmh) end

---Turns a train to face along its track (clockwise) or against it; all carriages turn with it. The carriages keep their
---positions on the track, so a turned train pushes them.
---@param train Vehicle
---@param clockwise boolean
---@return boolean|nil ok, string|nil err
function dlmp.set_train_direction(train, clockwise) end

---Derails a train (every carriage then moves freely), or puts it back at rest on the nearest point of its track. A
---player-driven train derails on its own when it takes a curve too fast. Players cannot enter a derailed train on their
---own; `dlmp.put_player_in_vehicle` still seats them.
---@param train Vehicle
---@param derailed boolean
---@return boolean|nil ok, string|nil err
function dlmp.set_train_derailed(train, derailed) end

---Lets the game derail a train when its driver takes a curve too fast (`true`, the default), or keeps it on its rails
---at any speed. `dlmp.set_train_derailed` derails it either way. A respawn keeps the setting.
---@param train Vehicle
---@param derailable boolean
---@return boolean|nil ok, string|nil err
function dlmp.set_train_derailable(train, derailable) end

---Puts a train at rest `meters` along a track (0..3), every carriage behind it, on every copy; a distance past the end
---of the track wraps around it. The train, with anyone inside, is at once where the track runs there, for streaming
---and `Vehicle:position` too. Without `track` the train stays on the track it is on, which fails until a player has
---reported it for a new or respawned train (see `Vehicle:train_track`). Fails for a train that is off its rails. Frames
---its driver sent before the move are dropped, as after `dlmp.set_vehicle_position`.
---@param train Vehicle
---@param meters number 0..100000
---@param track? integer
---@return boolean|nil ok, string|nil err
function dlmp.set_train_position(train, meters, track) end

---Gives `player` remote control of the RC vehicle `rc` (models 441, 464, 465, 501, 564, 594, which no one sits in): the
---player's camera and keys drive the RC while their body stays in place, and everyone sees the RC move. The player must
---be alive, on foot, not cuffed, in the RC's world and within `dlmp.rc_range()` of it, and no one else may be driving
---the RC. Any
---RC the player was driving before is released. The gamemode controls the engine (`dlmp.set_vehicle_engine`): an RC
---with the engine off does not move, and no one can sit in it to start it.
---@param player Player
---@param rc Vehicle
---@return boolean|nil ok, string|nil err
function dlmp.set_remote_vehicle(player, rc) end

---Releases the RC that `player` is driving; also returns true when there is none.
---@param player Player
---@return boolean|nil ok, string|nil err
function dlmp.remove_remote_vehicle(player) end

---Sets whether the fire key blows up `rc`, and whether an RC Bandit also blows up when it crashes into something (on by
---default, as in the game). Kills from the explosion are credited to the driver. When off, the RC Tiger fires its
---minigun on the fire key instead. A damage-proof RC does not detonate, whatever this setting
---(`dlmp.set_vehicle_damage_proof`).
---@param rc Vehicle
---@param on boolean
---@return boolean|nil ok, string|nil err
function dlmp.set_vehicle_rc_detonation(rc, on) end

---Sets how far (meters, 0..180, default 150) an RC may move from its driver's body before the server takes control
---back (`player_remote_exit` "range"). Server-wide: the setting persists after the resource stops.
---@param meters number
---@return boolean|nil ok, string|nil err
function dlmp.set_rc_range(meters) end

---@return number meters
function dlmp.rc_range() end

---Sets whether players may take vehicles from the players driving them (on by default). Server-wide: the setting
---persists after the resource stops.
---@param on boolean
---@return boolean|nil ok, string|nil err
function dlmp.set_vehicle_jacking(on) end

---@return boolean
function dlmp.vehicle_jacking() end

---Respawns a vehicle, wrecked or intact, at its respawn point (`Vehicle:respawn_point`) with full health and removes all
---occupants. The respawned vehicle starts with default parameters: engine and lights off, doors closed, unlocked.
---@param vehicle Vehicle
---@return boolean|nil ok, string|nil err
function dlmp.respawn_vehicle(vehicle) end

---Makes the server respawn the vehicle once it has stood idle for `seconds`, 0 .. 86400 (0 = never, the default). A
---vehicle is idle with no player or actor in its seats, nobody driving it remotely and no tow or winch link holding
---it. The count starts when its last user leaves or it becomes a wreck, and stops when someone uses it; a vehicle
---nobody has used since its spawn and no wreck never counts. A new delay keeps the start of a count already running. The respawn raises
---`vehicle_respawn` like `dlmp.respawn_vehicle` does.
---@param vehicle Vehicle
---@param seconds integer
---@return boolean|nil ok, string|nil err
function dlmp.set_vehicle_respawn_delay(vehicle, seconds) end

---Sets where a respawn puts the vehicle, by the server or `dlmp.respawn_vehicle`; the vehicle stays where it is. The
---point must be within the world, as for `dlmp.set_vehicle_position`.
---@param vehicle Vehicle
---@param x number
---@param y number
---@param z number
---@param heading? number Degrees (default 0).
---@return boolean|nil ok, string|nil err
function dlmp.set_vehicle_respawn_point(vehicle, x, y, z, heading) end

---Moves a vehicle's origin and its occupants to x, y, z for everyone and stops it there (a frozen vehicle is held there).
---A vehicle on a tow link or a winch is released first. The position must be within the world (|x|, |y| <= 6650, -200 <= z <= 4000).
---Not for trains or wrecks.
---@param vehicle Vehicle
---@param x number
---@param y number
---@param z number
---@return boolean|nil ok, string|nil err
function dlmp.set_vehicle_position(vehicle, x, y, z) end

---Rotates a vehicle for everyone, in degrees: `pitch` (nose up), `roll` (right side down) and `heading` (as in
---`dlmp.teleport`), applied in the order heading, pitch, roll; the vehicle's motion is unchanged.
---`0, 0, vehicle:heading()` rights a vehicle lying on its roof. A vehicle on a tow link or a winch is released first.
---Not for trains or wrecks.
---@param vehicle Vehicle
---@param pitch number
---@param roll number
---@param heading number
---@return boolean|nil ok, string|nil err
function dlmp.set_vehicle_rotation(vehicle, pitch, roll, heading) end

---Sets a vehicle's velocity for everyone, in m/s along the world axes (up to 200); the vehicle continues moving from
---there. Not for frozen vehicles, trains or wrecks.
---@param vehicle Vehicle
---@param x number
---@param y number
---@param z number
---@return boolean|nil ok, string|nil err
function dlmp.set_vehicle_velocity(vehicle, x, y, z) end

---Sets a vehicle's turn velocity for everyone, in rad/s about the world axes (up to 25); otherwise works like
---`dlmp.set_vehicle_velocity`. A vehicle at rest on its wheels with no throttle immediately loses any spin about the
---vertical axis; give it some velocity as well, or lift it off the ground.
---@param vehicle Vehicle
---@param x number
---@param y number
---@param z number
---@return boolean|nil ok, string|nil err
function dlmp.set_vehicle_turn_velocity(vehicle, x, y, z) end

---Freezes a vehicle for everyone at its server-side position and rotation, or unfreezes it. A vehicle that has not moved
---since its spawn or respawn is held where and as it stands on its wheels, tilted on a slope, unless
---`dlmp.set_vehicle_rotation` has set its rotation. A frozen vehicle cannot be driven or pushed; `dlmp.set_vehicle_position` and `dlmp.set_vehicle_rotation` still move it. Freezing releases its tow links
---and winch, and a frozen vehicle cannot be hitched or picked up by a winch. A respawn keeps the frozen state. Not for
---trains or wrecks.
---@param vehicle Vehicle
---@param frozen boolean
---@return boolean|nil ok, string|nil err
function dlmp.set_vehicle_frozen(vehicle, frozen) end

---Gives a vehicle another model on every client: a vehicle model of the game or a resource vehicle model, as
---`dlmp.create_vehicle` takes it. The vehicle keeps its id, position, rotation, speeds, health, colors, number plate,
---dirt, its own handling properties and the occupants of the seats the new model has; each client replaces its copy in
---place without an exit or an entry. Occupants of other seats get out and tow, winch and remote links the new model
---cannot keep end, without events. Parts the new model does not take come off, the paintjob is removed and the extras
---are picked at random among the new model's; the siren and the handling profile become the new model's; visible
---damage is kept only for a model of the same kind (car, bike, boat, and so on). Fails for a wreck, for a train and for
---a train model, and when the vehicle's own handling properties would not hold on the new model. Setting the current
---model succeeds and sends nothing.
---@param vehicle Vehicle
---@param model integer
---@return boolean|nil ok, string|nil err
function dlmp.set_vehicle_model(vehicle, model) end

---Paints a vehicle for everyone with two color indices (0 .. 127, as in `dlmp.create_vehicle`); a paintjob still covers
---them. A respawn keeps the colors. Not for wrecks.
---@param vehicle Vehicle
---@param color1 integer
---@param color2 integer
---@return boolean|nil ok, string|nil err
function dlmp.set_vehicle_colors(vehicle, color1, color2) end

---Shows other extras on a vehicle for everyone. Extras are alternative parts of a model's body, such as a van's signs or
---a golf cart's bags, numbered from 1 to `dlmp.vehicle_extras(model)`; a vehicle shows at most two different ones, and
---`{}` shows none. Each client replaces its copy in place, without an exit or an entry, as for `dlmp.set_vehicle_model`.
---The extras it shows, in either order, change nothing. A respawn keeps the extras; a model change picks the new model's
---at random. Not for wrecks.
---@param vehicle Vehicle
---@param extras integer[]
---@return boolean|nil ok, string|nil err
function dlmp.set_vehicle_variant(vehicle, extras) end

---Sets a vehicle's health for everyone (1000 = full; below 250 it catches fire and explodes). Not for wrecks.
---@param vehicle Vehicle
---@param health number 0 .. 100000
---@return boolean|nil ok, string|nil err
function dlmp.set_vehicle_health(vehicle, health) end

---Makes a vehicle damage-proof (`true`) or not. A damage-proof vehicle loses no health and shows no new damage from
---bullets, blows, crashes, falls, lying on its roof, fire or explosions; its tyres do not burst, and it neither catches
---fire nor explodes (an RC does not detonate either, and the RC Tiger fires its minigun on the fire key instead). It
---still sinks and drowns in deep water, a ram or a blast still pushes it, and its occupants are hurt as usual (see
---`Player:set_damage_proof`). The rider of a damage-proof motorbike, bicycle or quad bike is not thrown off in a crash.
---Turning it on also puts every client's copy at the health and damage the server holds (a health below 0 becomes 0); a
---vehicle that is already burning (health below 250) burns on without exploding until you raise its health.
---`dlmp.set_vehicle_health` and `dlmp.set_vehicle_damage_status` still apply. A respawn and a model change keep the
---setting. Not for wrecks.
---@param vehicle Vehicle
---@param proof boolean
---@return boolean|nil ok, string|nil err
function dlmp.set_vehicle_damage_proof(vehicle, proof) end

---Gives a vehicle a gravity of its own, so it drives on walls and ceilings: a vector that points where the vehicle is
---pulled, in the units of `dlmp.set_world_gravity`. (0, 0, -0.008) is the game's own gravity, (0, 0.008, 0) pulls the
---vehicle north as hard as the game pulls it down, and (0, 0, 0) makes it float. The vector is at most 0.1 long. Nil in
---place of it makes the vehicle follow the gravity of its world again.
---
---Every player sees the vehicle fall the same way, whoever drives or syncs it, and the camera behind it turns so that
---the pull points down on the driver's screen. A car burns when it lies on its roof as its own gravity has it. The people
---who get out fall with their own gravity. To keep a vehicle on a curved surface, set the vector again as the surface
---turns; 10 times a second is enough, as the camera smooths the steps.
---
---The gravity survives a respawn and a model change. It cannot be set on a train or a wreck.
---@param vehicle Vehicle
---@param x number|nil
---@param y? number
---@param z? number
---@return boolean|nil ok, string|nil err
function dlmp.set_vehicle_gravity(vehicle, x, y, z) end

---Sets a vehicle's visible damage for everyone; parts that become detached fly off. An omitted list means those parts
---are intact. Not for wrecks.
---@param vehicle Vehicle
---@param status VehicleDamageStatus
---@return boolean|nil ok, string|nil err
function dlmp.set_vehicle_damage_status(vehicle, status) end

---Restores full health and removes all damage, for everyone. Not for wrecks.
---@param vehicle Vehicle
---@return boolean|nil ok, string|nil err
function dlmp.repair_vehicle(vehicle) end

---Starts or stops the engine; a vehicle with its engine off cannot be driven. Not for wrecks.
---@param vehicle Vehicle
---@param on boolean
---@return boolean|nil ok, string|nil err
function dlmp.set_vehicle_engine(vehicle, on) end

---Switches the lights on or off. Not for wrecks.
---@param vehicle Vehicle
---@param on boolean
---@return boolean|nil ok, string|nil err
function dlmp.set_vehicle_lights(vehicle, on) end

---Locks or unlocks the doors. Players cannot enter a locked vehicle on their own (`dlmp.put_player_in_vehicle` still
---seats them); exiting always works. Not for wrecks.
---@param vehicle Vehicle
---@param locked boolean
---@return boolean|nil ok, string|nil err
function dlmp.set_vehicle_locked(vehicle, locked) end

---Locks or unlocks the vehicle for a single player (`nil` reverts to the vehicle's own lock,
---`dlmp.set_vehicle_locked`); a locked-out player cannot enter on their own. Respawning the vehicle or the player
---leaving clears the setting: a gamemode that keeps a vehicle locked for a player this way must set it again after
---`dlmp.respawn_vehicle` (and after the vehicle explodes and respawns).
---@param vehicle Vehicle
---@param player Player
---@param locked boolean|nil
---@return boolean|nil ok, string|nil err
function dlmp.set_vehicle_locked_for(vehicle, player, locked) end

---Shows or hides the objective marker (an arrow above the vehicle) for a single player. Respawning the vehicle or the
---player leaving clears it.
---@param vehicle Vehicle
---@param player Player
---@param on boolean
---@return boolean|nil ok, string|nil err
function dlmp.set_vehicle_objective(vehicle, player, on) end

---Turns the alarm on or off; it sounds (the horn beeps, the lights flash while the engine runs) until switched off.
---Audible only on cars and motorbikes. Not for wrecks; a respawn switches it off.
---@param vehicle Vehicle
---@param on boolean
---@return boolean|nil ok, string|nil err
function dlmp.set_vehicle_alarm(vehicle, on) end

---Switches the siren on or off. The driver can also toggle it with a short horn press, so this does not keep it off (to
---keep it off, remove the siren with `dlmp.set_vehicle_has_siren`). Only for a vehicle that has a siren
---(`Vehicle:has_siren`), not for wrecks; a respawn switches it off.
---@param vehicle Vehicle
---@param on boolean
---@return boolean|nil ok, string|nil err
function dlmp.set_vehicle_siren(vehicle, on) end

---Gives the vehicle a siren that its driver toggles with a short horn press, or removes it (which also switches it
---off). By default, a vehicle has its model's own siren (Firetruck, Ambulance, Mr Whoopee, the police and FBI cars and
---motorbike; not the Rhino or the Predator boat); an added siren sounds without flashing lights. Only cars, bikes and
---the Vortex accept one: on a boat, plane, helicopter, train, trailer or RC model it would stay silent, so the call
---fails. A respawn keeps the setting. Not for wrecks.
---@param vehicle Vehicle
---@param has boolean
---@return boolean|nil ok, string|nil err
function dlmp.set_vehicle_has_siren(vehicle, has) end

---Lowers (`true`) or raises the landing gear of a plane whose gear retracts (the Rustler, Shamal, Hydra, Nevada, AT-400
---and Andromada), with or without a pilot. Every client moves it from where it stands, as the landing gear key does, so
---it takes about a second to get there; the pilot can move it again afterward. A plane whose gear is up has no wheels to
---stand on. Fails for any other vehicle and for wrecks; a respawn lowers it.
---@param vehicle Vehicle
---@param down boolean
---@return boolean|nil ok, string|nil err
function dlmp.set_vehicle_landing_gear_down(vehicle, down) end

---Aims the turret of a Rhino, Firetruck or SWAT van that has no driver: `yaw` in degrees from straight ahead,
---counterclockwise seen from above (any value, wrapped to -180 .. 180), and `pitch` in degrees, up is positive
---(-90 .. 90). The game does not limit an empty turret, so a pitch outside the one a driver can reach (about -7 .. 35 on
---the Rhino) shows as set. Fails while a player (whose aim turns the turret) or an actor sits in the driver's seat, for
---any other model and for wrecks; a respawn turns it straight ahead.
---@param vehicle Vehicle
---@param yaw number
---@param pitch number
---@return boolean|nil ok, string|nil err
function dlmp.set_vehicle_turret(vehicle, yaw, pitch) end

---Moves the moving part of a vehicle that has no driver (see `Vehicle:moving_part`) to `position`, from 0 (at rest) to 1
---(fully moved), at once on every client; the ramp, blade, forks, bed and cargo door carry their collision with them.
---Fails while a player (whose controls move the part) or an actor sits in the driver's seat, for a model without a
---moving part and for wrecks; a respawn puts it at rest.
---@param vehicle Vehicle
---@param position number
---@return boolean|nil ok, string|nil err
function dlmp.set_vehicle_moving_part(vehicle, position) end

---Installs a part on the vehicle, replacing the installed part of the same type (a new spoiler replaces the old one);
---paired parts (side skirts, some bumpers) include their other side. Only parts the model accepts according to the
---game's own data (`dlmp.vehicle_compatible_components`): cars, monster trucks and quads accept the parts on their own
---list, and all of them accept wheels, nitro, hydraulics and the stereo. A resource vehicle model accepts the parts of
---its base it has the tuning point or frame for. A respawn keeps the parts. Not for wrecks.
---@param vehicle Vehicle
---@param component integer part model id, 1000..1193
---@return boolean|nil ok, string|nil err
function dlmp.add_vehicle_component(vehicle, component) end

---Removes a part (and its other side) from the vehicle; fails if the vehicle does not have it. Not for wrecks.
---@param vehicle Vehicle
---@param component integer
---@return boolean|nil ok, string|nil err
function dlmp.remove_vehicle_component(vehicle, component) end

---Returns the part type (slot) of a component (0..16: 0 hood, 1 vents, 2 spoiler, 3 side skirt, 4 front bullbar,
---5 rear bullbar, 6 lamps, 7 roof, 8 nitro, 9 hydraulics, 10 stereo, 11 unused, 12 wheels, 13 exhaust, 14 front
---bumper, 15 rear bumper, 16 misc); a vehicle carries one part of each type. Returns `nil` for an id that is
---not a part.
---@param component integer
---@return integer|nil slot
function dlmp.vehicle_component_slot(component) end

---Returns every part a vehicle model accepts (empty if the model accepts none). A resource vehicle model accepts the
---parts of its base it has the tuning point or frame for.
---@param model integer
---@return integer[] components
function dlmp.vehicle_compatible_components(model) end

---Returns the number of extras a vehicle model has (0 .. 6; 0 for most models), the parts `dlmp.set_vehicle_variant`
---shows. A resource vehicle model has its own: its frames `extra1` .. `extra6`.
---@param model integer
---@return integer count
function dlmp.vehicle_extras(model) end

---Returns the number of paintjobs a vehicle model has (0 for most models); a resource vehicle model has its own.
---@param model integer
---@return integer count
function dlmp.vehicle_paintjobs(model) end

---A vehicle model as `dlmp.vehicle_model_info` describes it.
---@class DlmpVehicleModelInfo
---@field name string The name players know the model by, as the vehicle catalog lists it; a resource vehicle model's name in `resource.toml`.
---@field type "car"|"monster_truck"|"quad"|"helicopter"|"plane"|"boat"|"train"|"bike"|"bicycle"|"trailer" How the game moves it. A resource vehicle model has its base's type, and a remote-controlled model the type of the full-size vehicle it copies: the RC Baron is a plane.
---@field seats integer The seats players sit in, the driver's included, as `dlmp.put_player_in_vehicle` numbers them: 0 for a trailer and for a remote-controlled model, which is driven from outside. A train counts the seats of its carriages too.

---Returns the name, type and seats of a vehicle model `dlmp.create_vehicle` accepts: a game model (400..611, but not a
---train carriage) or a running resource vehicle model, which has the type and seats of its base. Returns `nil` for any
---other number. Resource models are known inside handlers and timers; while the scripts load, only the game's models
---are.
---@param model integer
---@return DlmpVehicleModelInfo|nil
function dlmp.vehicle_model_info(model) end

---The vehicle model `dlmp.create_vehicle` accepts that a command argument names, as in `/veh infernus` or `/veh 411`.
---An integer, or text made only of digits, is a model number. Any other text is a name, compared by its letters and
---digits without case, so `fire_truck` and `firetruck` both name the "Fire Truck": a model whose whole name it is comes
---first, then the one model whose name contains it. Text without a letter, such as `+500`, matches whole names only.
---The names are those `dlmp.vehicle_model_info` gives, resource models included as there. Returns `nil, err` when the
---text is `nil` or empty, when it names no model and when several models match; the error then names the first five of
---them with their numbers. Raises on any other argument type.
---@param text? string|integer
---@return integer|nil model, string|nil err
function dlmp.find_vehicle_model(text) end

---Applies one of the model's paintjobs (0 .. `dlmp.vehicle_paintjobs(model)` - 1) to the vehicle, or restores its plain
---colors (`nil`). A respawn keeps the paintjob. Not for wrecks.
---@param vehicle Vehicle
---@param paintjob integer|nil
---@return boolean|nil ok, string|nil err
function dlmp.set_vehicle_paintjob(vehicle, paintjob) end

---Sets the vehicle's license plate: up to 8 characters from A-Z, 0-9 and space (lowercase is converted to uppercase);
---the plate design follows the city, as with the game's own plates. `nil` gives each copy a random game plate again. A
---respawn keeps the plate. Not for wrecks.
---@param vehicle Vehicle
---@param text string|nil
---@return boolean|nil ok, string|nil err
function dlmp.set_vehicle_plate(vehicle, text) end

---Sets the vehicle's dirt level, 0 (clean) .. 15. Every copy keeps this level: driving through dirt, water or rain does
---not change it. A respawn and a model change keep it. Not for wrecks.
---@param vehicle Vehicle
---@param level integer
---@return boolean|nil ok, string|nil err
function dlmp.set_vehicle_dirt(vehicle, level) end

---Sets one handling property of the vehicle on every copy (in HANDLING.CFG units), or reverts it to the model's value
---(`nil`): the model's profile (`dlmp.set_model_handling`) where it sets the property, the game's otherwise. A property
---set on the vehicle takes precedence over the model's profile. A respawn keeps it. Not for wrecks. Properties and ranges: `mass` 1 .. 100000 (kg),
---`turn_mass` 1 .. 10000000, `drag_coeff` 0 .. 200, `center_of_mass_x` / `_y` / `_z` -10 .. 10 (m),
---`traction_multiplier` -100 .. 100, `traction_loss` 0 .. 100, `traction_bias` 0 .. 1, `brake_deceleration` 0 .. 1000,
---`brake_bias` 0 .. 1, `abs` (boolean), `steering_lock` 0 .. 360 (degrees), `suspension_force_level` 0 .. 100,
---`suspension_damping` 0 .. 100, `suspension_high_speed_damping` 0 .. 600, `collision_damage_multiplier` 0 .. 10,
---`max_velocity` 0.1 .. 1000 (km/h), `engine_acceleration` 0 .. 1000, `engine_inertia` 0.01 .. 1000,
---`number_of_gears` 1 .. 5 (integer), `drive_type` (`"fwd"`, `"rwd"` or `"awd"`: the wheels the engine drives),
---`suspension_upper_limit` / `suspension_lower_limit` -1 .. 1 (m: how far the wheel rises above and drops below its rest
---position; together they set the ride height and wheel travel), `suspension_front_rear_bias` 0 .. 1 (the share of the
---spring force on the front axle), `suspension_anti_dive_multiplier` 0 .. 10 (how much the body resists pitching under
---braking and acceleration), `steer_rear_wheels` (boolean: the rear wheels steer opposite to the front ones),
---`handbrake_rear_wheel_steer` (boolean: with the handbrake on, the rear wheels steer instead of locking). The last seven
---act on cars only; changing them leaves other vehicles of the model as they are. With a suspension limit set, the upper
---limit must stay at least 0.01 above the lower one and `suspension_force_level` at least 0.01, counting the model's
---value for a property not set. The rule also holds over every profile the model may fall back to: the game's values and
---each profile a running resource set for the model. A call that breaks it fails and changes nothing. Model flags and
---the other handling flags cannot be set.
---
---With a profile instead of a property, sets every handling property of the vehicle at once: the properties in the table
---take its values, the rest go back to the model's (`nil` resets all of them). The whole profile is checked first; an
---unknown property, a value of the wrong type or out of range, or a broken suspension fails the call and changes nothing.
---@param vehicle Vehicle
---@param property string|VehicleHandlingProfile|nil
---@param value? number|boolean|string|nil
---@return boolean|nil ok, string|nil err
function dlmp.set_vehicle_handling(vehicle, property, value) end

---Handling properties keyed by name, with values as `dlmp.set_vehicle_handling` takes them, for example
---`{ traction_multiplier = 0.7, drive_type = "rwd", steering_lock = 60 }`.
---@alias VehicleHandlingProfile table<string, number|boolean|string>

---Gives every vehicle of game model `model` (400 .. 611) the handling `profile`: the existing vehicles and the ones
---created later, on every copy, after a respawn and for players who join later. Properties not in the profile keep the
---game's values, and a property set on a vehicle (`dlmp.set_vehicle_handling`) takes precedence over the profile. The
---call replaces this resource's earlier profile for the model. Several resources may set a profile for the same model:
---the latest one set applies. `dlmp.reset_model_handling` or the resource's stop takes it away, and the profile set
---before it applies again, or the game's values. The whole profile is checked first: an unknown property, a value of the
---wrong type or out of range, or a suspension that breaks the rule of `dlmp.set_vehicle_handling` on the model or on any
---of its vehicles with their own properties fails the call and changes nothing. At most 1024 profiles exist at once.
---@param model integer
---@param profile VehicleHandlingProfile
---@return boolean|nil ok, string|nil err
function dlmp.set_model_handling(model, profile) end

---Takes away the profile this resource set for model `model`: the profile set before it applies again, or the game's
---values. Nothing to do when this resource set none.
---@param model integer
---@return boolean|nil ok, string|nil err
function dlmp.reset_model_handling(model) end

---The handling of game model `model` as a vehicle of it gets it with nothing set on the vehicle: its latest profile over
---the game's values, keyed as `Vehicle:handling()`.
---@param model integer
---@return table<string, number|boolean|string>|nil handling, string|nil err
function dlmp.model_handling(model) end

---Sets the remaining nitro charges of a vehicle with nitro, 0 .. 100. Installing a nitro part again refills them, and
---so does a respawn. Held nitro (`dlmp.set_vehicle_nitro_mode`) spends none. Not for wrecks.
---@param vehicle Vehicle
---@param charges integer
---@return boolean|nil ok, string|nil err
function dlmp.set_vehicle_nitro_charges(vehicle, charges) end

---How the nitro of a vehicle burns: `"charges"` as the game burns it, one 20 s charge per press with a refill between
---charges, or `"hold"` while the driver holds the Nitro key, going out on release, with no charges spent and no refill.
---@alias NitroMode "charges"|"hold"

---Sets how the nitro of a vehicle burns, on every copy; vehicles start in `"charges"`. The mode stays on a vehicle
---without a nitro component and applies to one installed later; a respawn and a model change keep it. Not for wrecks.
---@param vehicle Vehicle
---@param mode NitroMode
---@return boolean|nil ok, string|nil err
function dlmp.set_vehicle_nitro_mode(vehicle, mode) end

---Switches the taxi light of a taxi (420, 438) on or off. Not for wrecks.
---@param vehicle Vehicle
---@param on boolean
---@return boolean|nil ok, string|nil err
function dlmp.set_vehicle_taxi_light(vehicle, on) end

---Gives a helicopter a winch, replaces it or removes it (`nil`); a vehicle hanging from it falls. The pilot lowers and
---raises the rope; the magnet picks up a vehicle it touches (`winch_attach`), and the pilot releases it
---(`winch_detach`). The "magnet" lifts cars, monster trucks, motorbikes without a rider, the Dinghy and the Vortex; the
---"small_magnet" lifts only the RC Tiger. A vehicle with a driver or on a tow link is not picked up. Only for
---helicopters, not for wrecks; a respawn removes the winch.
---@param heli Vehicle
---@param winch VehicleWinch|nil
---@return boolean|nil ok, string|nil err
function dlmp.set_vehicle_winch(heli, winch) end

---Opens or closes one door once; afterwards the door moves as usual (it swings and shuts when someone gets in). Not for
---wrecks.
---@param vehicle Vehicle
---@param door VehicleDoorName
---@param open boolean
---@return boolean|nil ok, string|nil err
function dlmp.set_vehicle_door(vehicle, door, open) end
