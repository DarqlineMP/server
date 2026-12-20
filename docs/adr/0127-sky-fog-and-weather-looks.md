# Resources set the sky, fog and weather looks per world scope and per player

Status: Accepted (2026-12-16)

## Context

Gamemodes shape the atmosphere of a place: a horror world in thick fog, a red evening sky for an event, a storm over a
race, a tinted screen for a player who is drunk. A weather id ([ADR 0010](0010-frozen-server-owned-world-baseline.md))
sets all of it at once and only as the game combines it. Authors coming from MTA expect separate controls for the sky
colors, fog distance, draw distance, rain, wind, sun, moon, clouds, heat haze and color filter.

In SA DE these parts come from the weather. The game derives the rain, wind, cloud cover and heat haze from the current
and next weather, and draws the sky, sun, moon, clouds and fog from curves for each weather and hour. Nearly all of it is
presentation. Two parts touch the simulation:

- Wind tilts helicopters and planes as they fly. The pilot's client steps the aircraft, and every other client steps
  its copy between frames, so two clients with different wind disagree about where the aircraft goes.
- Wet roads lose grip, but the game takes the wetness of roads from the weather, not from the amount of rain that
  falls.

The game also has no single far plane. Each building and object is drawn up to its model's draw distance
([ADR 0085](0085-model-draw-distance.md)), the detailed world reaches as far as the player's draw distance setting
allows, and simplified proxies of the map fill the view to the horizon.

## Decision

- **An atmosphere setting is a resource element.** A resource sets one parameter for a world scope (a virtual world and
  interior) or for one player. The parameters are:
  - the sky: the color of its top and of its bottom, at every hour and in every weather;
  - fog: the distance where it starts, the distance where it hides everything, and optionally its color;
  - the sun: its color, which tints the sun and its light, and its size;
  - the moon: its size;
  - clouds: shown or hidden;
  - rain: how much falls, from none to a downpour;
  - heat haze: its strength;
  - a color filter: a color and how strongly it tints the picture;
  - wind: a direction and strength, for a world scope only.

  A setting belongs to the resource that made it, and the resource's stop removes it.
- **Each parameter has its own layers.** For each parameter a player sees its own setting if it has one, otherwise the
  setting of its world scope, otherwise the game's value for the weather and hour. As
  [ADR 0092](0092-values-several-resources-set.md) states for values set by calls, a resource holds one setting per
  parameter and scope or player, a new call replaces its own, and the setting made last applies. Resetting it or
  stopping its resource brings back the setting made before it. Parameters do not merge: a resource that sets fog leaves
  the sky of another resource alone.
- **Settings sit on top of the weather.** A parameter without a setting keeps following the weather and the clock. A
  setting replaces only its own parameter, the weather keeps changing beneath it, and a reset returns to what the
  weather shows at that moment.
- **The server resolves the layers.** The server sends each player the value of every parameter that player should see.
  A player who joins, or who moves to another world scope, receives the values of the new place at once.
- **A change can take time.** A setting or a reset of any parameter except wind may give a duration of up to 60 s; the
  client blends from what the player sees to the new value over that time. A change of world scope applies at once.
- **Wind belongs to a world scope.** A wind setting gives every client in the scope the same wind for stepping
  aircraft, as gravity does ([ADR 0093](0093-world-gravity-by-world-scope.md)), and a change of it applies at once:
  clients that blend from different values would step the same aircraft with different wind until the blend ends. A
  player-level wind would make the copies of that player's aircraft drift from its frames on the other clients.
  Without a wind setting, each client takes the wind and its gusts from its own weather, so a weather set for one player
  ([ADR 0010](0010-frozen-server-owned-world-baseline.md)) also gives that player its own wind.
- **Rain does not change grip.** The amount of rain changes what players see and hear; roads stay as wet as the
  weather makes them.
- **No server-set far plane.** To limit the view, a resource sets fog that hides everything beyond a distance; the game
  still draws what lies behind the fog. To extend the view, the player raises the game's draw distance setting, since
  the cost falls on the player's hardware. The near plane of the camera is not a setting either: the in-car and
  first-person views depend on it.
- **The color filter tints the world.** The game's HUD and resource interfaces keep their colors.
- **Heat haze has a strength only.** MTA's other heat haze values describe a shader that SA DE does not have.
- **Limits.** Colors are 8-bit RGB. Fog distances are from 0 to 6000 m, and fog hides everything at least 1 m beyond the
  point where it starts. Rain, heat haze and filter strength are from 0 to 1. Sun and moon sizes are multiples from 0
  to 10 of the game's own size. Wind is a vector up to 2 game units long; the game's stormiest weather blows at about 1.
  At most 1024 atmosphere settings exist at once.

## Alternatives

- **One atmosphere value per world scope with every parameter in it.** Two resources that change different parts would
  replace each other's values, and a reset would lose both.
- **Per-player settings only, as MTA's client functions are.** A gamemode would have to repeat each call for every
  player of a world, players who join later included, while one look for a whole world is the common case.
- **A far plane set by the server.** SA DE has no far plane to move, and a longer view costs the player's hardware.
- **Wind per player.** The copies of an aircraft would disagree with its pilot between frames.
- **Replacing the game's weather tables or curves.** It ties resources to one build of the game and to the way it
  stores its look, instead of to what players see.

## Consequences

- Fog hides players, vehicles and objects only from sight. The server still streams them, and markers and name tags
  that resources draw still show through; a hide-and-seek mode has to hide those as well.
- A player who chose the game's classic lighting sees the same settings over that look.
- The weather stays the base layer: a gamemode can set the weather and change only the parts it wants to.
