---@meta
-- LuaLS definitions for headless resource tests: the files in a resource's `tests` folder that
-- `darqlinemp-server test <resource>` and the MCP server's `run_tests` run. Editor-only, like dlmp.lua; these globals
-- exist in test files only, never in a resource's scripts. A test file has the standard library without `coroutine`, and
-- its `print` writes to the test's log. Guide: docs/guides/testing.md.

---A fresh server for one test: the resource under test and its dependencies are running, nobody is connected, and
---time moves only when the test moves it. Storage starts empty for every test; outbound HTTPS is not available.
---@class TestWorld
local TestWorld = {}

---Connects a virtual player as a guest. Its game asks for the spawn at once and is spawned if the resource spawns it
---in `player_connect`; otherwise it keeps asking, as the game does, while time moves. Raises with the server's reason
---when the server or a `player_connecting` handler refuses the connection. The default name is `player<n>`.
---@param name? string
---@return TestPlayer player
function TestWorld:join(name) end

---`join` for a test of the refusal itself: returns `nil, reason` when the connection is refused.
---@param name? string
---@return TestPlayer|nil player, string|nil reason
function TestWorld:try_join(name) end

---Moves the clock on by `ms` milliseconds (at most a day). Timers fire at their times; every 100 ms each virtual
---player sends its position and acknowledges what it received, and every second the server runs its tick.
---@param ms number
function TestWorld:advance(ms) end

---Calls the export `name` of the running resource `resource`, as `dlmp.import(resource).name(...)` would from another
---resource, and returns its results. Raises when the resource is not running or does not export `name`.
---@param resource string
---@param name string
---@param ... any
---@return any ...
function TestWorld:call(resource, name, ...) end

---A virtual player: a client that sends what a player's game sends. Its actions go through the server's checks like a
---real player's and reach the resources as events; a call returns once the resources have handled them. The reads come
---from the server's view of the player and return `nil` once it is gone.
---@class TestPlayer
local TestPlayer = {}

---Sends a chat line, as typed into the chat box.
---@param text string
function TestPlayer:chat(text) end

---Sends a command; the leading `/` is optional.
---@param text string
function TestPlayer:command(text) end

---Presses the key of the input action `name` the resource registered with `dlmp.register_action`. Raises when no such
---action was declared to this player.
---@param name string
function TestPlayer:press(name) end

---Releases the key of the input action `name`.
---@param name string
function TestPlayer:release(name) end

---Runs on foot in a straight line to the point at 7 m/s while the clock moves on with it, so zones on the way are
---entered and left as the server checks them. Raises when the player is not alive.
---@param x number
---@param y number
---@param z number
function TestPlayer:walk_to(x, y, z) end

---Runs to the pickup `id` the player was shown (see `pickups`) and touches it. Raises for a pickup not shown to it.
---@param id integer
function TestPlayer:pickup(id) end

---Reports the player's death. With `killer`, the game first reports a lethal punch by that player, which the server
---credits only when the killer stands within reach and was shown to this player (walk them together first); `killer`
---then reaches `player_death`. While dead, the player asks for its respawn as time moves.
---@param killer? TestPlayer
function TestPlayer:die(killer) end

---Closes the connection, as a game that quits: `player_disconnect` fires with reason `quit`.
function TestPlayer:leave() end

---@return string name The name the player joined with.
function TestPlayer:name() end

---@return boolean
function TestPlayer:is_connected() end

---Why the connection ended (a kick's reason, a refusal, `left`); nil while it is open.
---@return string|nil reason
function TestPlayer:disconnect_reason() end

---Whether the connect spawn was granted.
---@return boolean
function TestPlayer:is_spawned() end

---The lines the player was shown, oldest first: server messages with `from = nil`, chat lines with the sender's name.
---@return { text: string, from: string|nil }[]
function TestPlayer:messages() end

---The text of the last line the player was shown, or nil.
---@return string|nil
function TestPlayer:last_message() end

---The pickups shown to the player now.
---@return { id: integer, model: integer, x: number, y: number, z: number }[]
function TestPlayer:pickups() end

---@return integer|nil id The player's id, as `Player:id` returns it in the resources.
function TestPlayer:id() end

---Whether the server holds the player spawned and alive.
---@return boolean
function TestPlayer:is_alive() end

---@return number|nil
function TestPlayer:health() end

---@return number|nil
function TestPlayer:armor() end

---@return integer|nil
function TestPlayer:money() end

---@return integer|nil
function TestPlayer:interior() end

---@return integer|nil
function TestPlayer:virtual_world() end

---The position the server last took from the player.
---@return number|nil x, number|nil y, number|nil z
function TestPlayer:position() end

---Registers a test of this file; a name is used once per file. Each test runs on a fresh world.
---@param name string
---@param fn fun(w: TestWorld)
function test(name, fn) end

---Raises `expected <expected>, got <actual>` at the caller's line unless `actual == expected`; returns `actual`.
---@generic T
---@param actual T
---@param expected any
---@param message? string
---@return T
function assert_eq(actual, expected, message) end

---Raises unless the number `actual` is within `tolerance` (default 0.01) of `expected`; returns `actual`.
---@param actual number|nil
---@param expected number
---@param tolerance? number
---@param message? string
---@return number
function assert_near(actual, expected, tolerance, message) end
