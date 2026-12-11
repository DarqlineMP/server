# Resources change the hours of the day a timed object model is drawn

Status: Accepted (2026-12-06)

## Context

Some object models of the game are drawn only between two hours of the day: lit windows, neon signs, night lamps and
their daytime counterparts. Each such model carries its hours, and the client creates and removes the look of every
object of the model as its clock passes them. A resource model can be one of them by declaring `hours` in its manifest
([ADR 0083](0083-breakable-timed-animated-resource-models.md)). A server cannot change these hours: a neon sign placed
as an object stays dark until the night, and a night prop cannot be shown during a daytime event.

The game's own map does not follow these hours. Its buildings of a timed model never get the look the hours would
create, by day or by night; most of them have no mesh at all, and a few draw a mesh around the clock that lights by its
material. The lit windows of the map come from a lighting system of the game that follows the time of day alone. The
hours of a model therefore decide what is drawn only for the objects a server places.

## Decision

- **Call.** `dlmp.set_model_hours(model, on, off)` sets the hours of an object model: a game object model that has
  hours of the day, or the number of a resource object model that declares `hours`. Any other model is refused.
  `dlmp.reset_model_hours(model)` takes back the hours the resource set.
- **Hours.** `on` is a whole hour from 0 to 23 and `off` from 0 to 24, different from `on`. An object of the model is
  drawn while the player's clock is at or past `on` and before `off`, through midnight when `off` is smaller; `0, 24`
  draws it all day. The clock is the one the server sets for each player.
- **What changes.** Every object of the model follows the hours, the objects shown when the call is made and those shown
  later; the client creates or removes their look within a few frames. An object keeps its collision all day, as under
  the game's hours. The game's map buildings of the number stay as they are.
- **Several resources.** The latest call applies ([ADR 0092](0092-values-several-resources-set.md)). Each resource holds
  at most one value per model and a new call replaces its own. A reset or the stop of the resource removes its value,
  and the hours set before it apply again, or the model's own if none remains. Every value of a resource model also ends
  when the resource that declares the model stops.
- **Limit.** At most 1024 values exist at a time over every model and resource, so a player who joins gets the hours in
  force in a few packets; a call for another value past that fails.
- **Every player.** The hours are the server's: every player sees the same, and a player who joins gets them before any
  object can show.
- **Replaced models.** A timed game model replaced by a resource model ([ADR 0081](0081-replacing-game-models.md)) is
  still a timed model of the game: its objects draw the replacement within the hours it has.
- **Authority.** Hours change only what is drawn. Collision, hit checks, streaming and every rule stay as they are.

## Alternatives

- **Hours on the game's map buildings.** The client could hide the map's meshes of a model outside the hours. That gives
  hours to buildings the game never times, while the lit look of the map at night does not come from these models, so
  a lit building by day would still not be possible.
- **Hours for any object model.** The client could give an untimed model a timed description. A model that needs hours
  of its own is a resource model with `hours`; the game's untimed models can follow when a gamemode needs one.
- **One holder for a model.** A call that sets a value follows the latest-call rule of ADR 0092; a race can show a
  freeroam map's night props by day and give the map its hours back when it ends.

## Consequences

- A gamemode shows a neon sign or a night lamp it placed at any hour, or keeps a daytime prop for daytime only, with one
  call per model.
- A model's hours cannot make the map look like night or day; that remains the time of day the server sets.
- MTA's `engineSetModelVisibleTime` changes a timed model on one client, without the server knowing, and with the map's
  buildings of the model in SA Classic. Here the server sets it for every player, the stop of the resource takes it back,
  and only objects follow the hours.
