-- DarqlineMP demo gamemode, a freeroam: the reference consumer of the dlmp SDK. It owns its world (the freeroam map, what
-- its pickups do, the respawn of its vehicles), the hub and the spawn and respawn policy with the starter loadout, the
-- activities (routes, the intercept and the heist) with their records, the score, the chat and the operator bans; the server core
-- owns the existence of entities and the fallbacks.
-- Commands to try the SDK by hand are the `sandbox` resource. `-- #region` markers delimit code the documentation shows.

-- Each topic is a module of its own (resource-local `require`); it registers its handlers and commands as it loads.
-- The order is the order the handlers of one event run in.
require("world")
require("activity")
require("store")
require("score")
require("spawn")
require("garage")
require("route")
require("intercept")
require("heist")
require("hub")
require("chat")
require("bans")
