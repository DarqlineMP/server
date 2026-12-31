# Lua API reference

Use the `dlmp` table and the handles its functions return to interact with the game. The API reference
and your editor's completions and type checks use the same [Lua type definitions](../../resources/.types/dlmp.lua).

- **The dlmp table** groups functions and their options by topic, from
  [Resources](../../resources/.types/dlmp.lua#Dlmp) to [Vehicles](../../resources/.types/dlmp.lua#dlmp.create_vehicle).
- **Handles** identify objects such as a [`Player`](../../resources/.types/dlmp.lua#Player),
  [`Vehicle`](../../resources/.types/dlmp.lua#Vehicle) or [`Timer`](../../resources/.types/dlmp.lua#Timer).
  Methods access the current state of the object when you call them. Some methods also have a
  `dlmp` function that accepts the handle as its first argument.

## Reading an entry

- A parameter marked *optional* can be omitted or `nil`.
- Most actions return `boolean|nil ok, string|nil err`: `true` on success, or `nil` and the reason the server refused.
  A bug in the script, such as an argument of the wrong type, raises an error instead. See
  [Errors and the sandbox](../scripting/errors-and-sandbox.md).
- Events and their arguments are listed under [`dlmp.add_event_handler`](../../resources/.types/dlmp.lua#dlmp.add_event_handler)
  and explained in [Events, commands and timers](../scripting/events.md).
