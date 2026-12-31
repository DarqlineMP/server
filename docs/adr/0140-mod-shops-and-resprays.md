# The server runs the game's mod shops and Pay'n'Sprays

Status: Accepted (2026-12-30); revised 2026-12-31: a changed model ends a visit, and world bounds keep a driver out

## Context

In SA:MP a driver tunes a car at TransFender and repairs it at Pay'n'Spray, and the game mode hears of it through
`OnVehicleMod`, `OnVehiclePaintjob`, `OnVehicleRespray` and `OnEnterExitModShop`. Here these garages were shut: a vehicle
belongs to the server, and a garage that changes it on one client would leave the clients with different vehicles.

In the game itself a mod shop belongs to the story: a script drives the car into an interior, shows the menu, moves the
camera, tries a part on and takes the money. DarqlineMP runs no story scripts. A Pay'n'Spray is part of the engine, but
decides on each client by itself.

## Decision

- **The server runs both, for vehicles it already tracks.** It knows where every vehicle stands and how fast it moves, so
  no client reports that it entered a shop. A driver who stops at the entrance of an open mod shop, or inside an open
  Pay'n'Spray, is served once and then left alone until the vehicle drives off. A driver whose
  [world bounds](../protocol/player.md#setworldbounds-0x94) leave out a shop's interior is not served there: the bounds
  would pull the vehicle back out of it.
- **They are shut until a resource opens them**, with `dlmp.set_mod_shops_open` and `dlmp.set_resprays_open`. The setting
  is server-wide, like the garage doors, and outlives the resource. An open shop keeps the door of its garage open.
- **Every step the game mode may refuse is a refusable event** ([ADR 0038](0038-refusable-events-fail-closed.md)):
  `mod_shop_enter`, `vehicle_mod`, `vehicle_paintjob` and `vehicle_respray`. `mod_shop_leave` tells that a visit ended.
- **The server moves no money.** The menu shows the game's prices times a factor the resource sets, and the event carries
  the price the menu shows, even if the factor changes while it is open; the game mode charges it or refuses the
  purchase. A Pay'n'Spray does not clear the wanted level either.
- **A mod shop is a visit in an instance of its own.** The vehicle and everyone aboard move into the shop's interior,
  held in place under the shop's camera. `virtual_world` and `interior` alone would put every visitor of a shop in the
  same spot, so the world scope has a third part, `instance`: the id of the vehicle in a shop, 0 everywhere else.
  Resources do not see it.
- **The menu is an ordinary menu of the server.** The driver's moves and picks arrive as
  [`MenuInput`](../protocol/ui.md#menuinput-0x82), which names a line of the level the server put on the screen, so a
  client cannot ask for a part the shop did not offer. The list holds what the game's shop sells and the vehicle takes: a
  lowrider goes to Loco Low Co., a street racer to Wheel Arch Angels, every other car to TransFender. A resource vehicle
  is served as its base model, with the parts it has the frames for.
- **A look is shown before it is bought.** While a line is lit, those aboard are sent the vehicle as it would look; the
  server's vehicle does not change until the purchase is allowed. A refusal, another line or the end of the visit sends
  the vehicle as it is.
- **A visit ends** when the driver steps out of the menu, another menu replaces it, the driver leaves the wheel or
  changes virtual worlds, new world bounds leave the shop out, the vehicle respawns, explodes or gets another model, or
  the shops shut. The vehicle goes back to where it stopped, and whoever got out inside comes out beside it.

## Consequences

- The clients need nothing new to buy a part. Only the move between interiors with everyone aboard is new on the wire:
  [`VehicleTransform`](../protocol/vehicles.md#vehicletransform-0x54) names the interior to the occupants.
- The menu looks like the menus of resources, not like the game's shop, and works with resource vehicles.
- A handler that charges the player should be the last to run, or a handler after it may refuse what was already paid.
- A vehicle that carries an actor is not served: an actor does not follow its vehicle into an interior.
- A Pay'n'Spray serves one vehicle at a time, in every virtual world, because its door is one for the whole server.

## Alternatives considered

- **Running the game's own shop script on the driver's client.** It has the original menu, but it teleports the vehicle,
  takes the player's money and controls and changes traffic, and each of these would have to be caught and given back to
  the server. Every purchase would be a claim of the client.
- **Only the events, with the shop left to resources.** Each game mode would build the same menu, prices and cameras, and
  events between resources cannot be refused ([ADR 0129](0129-events-between-resources.md)).
- **Serving the vehicle in the garage, without the interior.** Players outside would see the parts being tried on, and the
  cameras of the game's shops would not fit.
- **A virtual world per visitor.** Game modes use virtual worlds for their own purposes and would see a player change
  worlds at the shop door.
