# Resources give one vehicle, player or actor textures of its own

Status: Accepted (2026-12-04); revised 2026-12-11: a model change removes the entity's textures even when it is
undone right away.

## Context

[ADR 0082](0082-retexturing-game-models.md) lets a resource redraw a texture of a game model on every entity of that
model. Gamemodes also need the opposite: two cars of one model where only the police car wears the police livery, a gang
member whose jacket has the gang's colors while other pedestrians of that skin keep theirs, a player whose clothes show
the team they joined this round. That look belongs to the entity and changes while the game runs, so a declaration that
lives as long as its resource does not fit it.

The client can give one entity's materials an image without touching the other entities of its model. Vehicles and the
game's skins already have materials of their own per entity, which take the image directly; other materials get an
instance of their own on that entity. A car's paint is the exception: the texture a car's paint draws is a layer of dirt
that fades as the car is clean, so an image there is barely visible. A full livery is drawn the way the game draws a
paintjob, as a picture over the body that the vehicle's color tints.

Models of resources have no texture names: their images come from the author's glb, whose materials have names.

## Decision

- **Images.** A resource declares images in `resource.toml` as `[images.<name>]` with a PNG or JPEG file; each becomes a
  client file of the resource and follows the limits of a model's image. The server checks them when the resource
  starts.
- **Lua.** `vehicle:set_texture(texture, image)`, `player:set_texture(texture, image)` and `actor:set_texture(texture,
  image)` give that one entity the image `image` in place of `texture`: a bare name is an image of the calling
  resource, `<resource>.<image>` an image of a running resource. `image` nil gives the entity the texture its model
  draws again. `:textures()` returns the entity's textures as a table of texture name
  to `<resource>.<image>`. An entity holds up to 16 textures.
- **Naming the texture.** On a game model the name is the one [ADR 0082](0082-retexturing-game-models.md) uses (the
  game's texture name without `T_` and `_BC`, variants included; on a uniformed skin, the body's texture under the
  uniform, which the image replaces with the uniform). On a model of a resource it is the name of a material
  of the model's glb, 1..63 bytes without control characters; the server knows the model's materials and refuses a
  name the model does not have. The name, not a slot number, goes to clients, and each model file carries the names of
  its materials, so every client finds the material in the model it draws, whichever version of the model that is. On
  a vehicle,
  `paintjob` is the livery of the body: the image covers the body as a paintjob does and the vehicle's color tints it.
- **What changes.** Only the color map, as in ADR 0082: the surface keeps its relief, shininess and the entity's color
  tint. A livery replaces the game's paintjob while it is set and follows every color change of the vehicle.
- **Precedence.** An entity's texture takes precedence over a texture of its model (ADR 0082), which takes precedence
  over the game's. Removing an entity's texture shows what the model draws now, the model's texture included.
- **Model changes.** A texture belongs to the model the entity had when it was set. When a player or an actor changes
  skin, or a vehicle or an object changes model ([ADR 0105](0105-changing-the-model-of-an-object-or-a-vehicle.md)), the
  server removes all of the entity's textures, even if the entity gets its former model back right away; the gamemode
  sets them again for the new model.
- **Owner and lifetime.** Any running resource may set a texture of any entity, and the last call wins. A texture lasts
  until it is removed, the entity is destroyed, its model changes or the resource whose image it shows stops.
- **Streaming and budget.** Every client that is shown the entity draws its textures, again whenever the entity streams
  back in. A client loads an image when an entity that uses it is shown and unloads it when none has been for 30
  seconds; images count toward the image budget of loaded models ([ADR 0074](0074-resource-models.md)). Until
  the image is loaded the entity draws its model's look.
- **Patterns, screens and objects.** A texture name may be a pattern ([ADR 0107](0107-surface-effects.md)); a screen
  may take the place of an image, and placed objects get `object:set_texture`
  ([ADR 0108](0108-pages-and-cameras-on-surfaces.md)).
- **Authority.** A texture changes only the look: no rule, collision, hit check or entity state depends on it. A client
  that could not load the image draws the model's look. A name the model draws nowhere changes nothing.

## Alternatives

- **A path to any client file in the call.** The server could check the file only at the call, and a typo would fail at
  run time in the middle of a round. Declared images fail at start, and their names are short.
- **Keeping textures across a model change.** Texture and material names belong to a model, so on another model the
  same name means another surface or nothing; keeping them would show liveries on the wrong parts.
- **The body's own texture as the livery.** It is the dirt layer of the paint: a livery there shows only on a dirty car.
- **Material slot numbers for resource models.** They change whenever the author rebuilds the model; material names are
  what the author sees in the modeling tool.

## Consequences

- Liveries, team colors and uniforms are per entity and need neither a model per variant nor a resource per look.
- A livery is drawn on the body's texture coordinates: an image made for one model does not fit another.
- A gamemode that changes a skin or recreates a vehicle sets its textures again.
- MTA draws a texture on one element with `engineApplyShaderToWorldTexture` on each client; here the server sets it and
  every player sees it.
