# The server runs the game's interior entrances

Status: Accepted (2026-12-30); revised 2026-12-31: a shut entrance keeps who was refused, and world bounds shut an entrance

## Context

The game has a marker at the door of every shop, club, casino and safe house, and walking into it puts the player inside.
SA:MP keeps these markers on unless a game mode calls `DisableInteriorEnterExits`, and freeroam modes rely on them. Here
they were off: in the game they move the player on its own client, while the server decides where a player is and in which
interior.

## Decision

- **The server runs the entrances.** It holds the game's table of them, 192 doors with the places they lead to, and knows
  where every player stands, so no client reports that it walked into a marker. The client's own entrances stay off.
- **They are shut until a resource opens them**, all or some, with `dlmp.set_entrances_open`; `dlmp.entrances` lists them.
  The setting is server-wide, covers every virtual world and outlives the resource, like the mod shops
  ([ADR 0140](0140-mod-shops-and-resprays.md)).
- **An open entrance shows a marker to the players near it**, on both sides. It is an ordinary
  [`WorldMarker`](../protocol/world.md#worldmarker-0xbf), the arrow the game draws there, and shares the limit of the 12
  nearest with the markers of resources ([ADR 0094](0094-world-markers.md)). Resources do not see it as an element.
- **`player_use_entrance` asks the game mode first**, on the way in and on the way out
  ([ADR 0038](0038-refusable-events-fail-closed.md)). An allowed player is teleported to the other side like any player a
  resource teleports, so its interior, its streaming and the movement checks follow.
- **The camera turns with the player.** [`TeleportPlayer`](../protocol/player.md#teleportplayer-0x15) says so
  (`camera_behind`). With the old direction a player who keeps running forward could go straight back out.
- **A player is asked about once per visit to a marker.** A refused one has to step out of it first, even if the entrance
  is shut and opened again meanwhile. So has one that was put into a marker by a spawn or a teleport, whether or not the
  entrance was open then: otherwise a spawn point at a door would pull players in.
- **An entrance that leads out of a player's [world bounds](../protocol/player.md#setworldbounds-0x94) does nothing for
  that player.** The bounds would put the player at their edge instead of behind the door.
- **Only a player on foot goes through**, alive, not held in place, behind its own camera and outside an edit session.
- **Players come out where they went in**, as in the game. The server remembers the entrances a player came through until
  it is outdoors, and lets it out even if the entrance was shut meanwhile. Three entrances lead to a place that is
  outdoors itself, such as the roof of a tower: the server remembers those until the player goes back through, respawns
  or is teleported by the game mode. A player the game mode put inside comes out of the first open entrance that leads
  there.

## Consequences

- There is no claim of a client to check: a player who lies about its position is held by the same limits as
  anywhere else.
- Players who came through different doors of a chain of shops meet in the same interior, as in SA:MP. A mode that wants
  them apart sets a virtual world in its handler of `player_interior_change`.
- The door is not opened by hand and the screen does not fade, as they do in the game: the player is moved at once.
- The box of every door is taken as at least 1.8 m on each side. Some of the game's are only a step deep, and a running
  player could cross one between two of its frames.
- Left out are the burglary houses, which the game opens only for its burglary missions, one diner door it keeps shut at
  all hours, and the opening hours of two shops. A mode that wants hours refuses the event.

## Alternatives considered

- **The client reports that it entered.** The server would have to check the claim against the position it already has, so
  the claim adds a packet and nothing else.
- **The game's own transition on the client**, with the server told afterwards. The server would accept a jump of
  kilometers it did not order, and could no longer refuse it.
- **A resource with colshapes and teleports.** Every game mode would ship the same table and the same way back.
- **Open by default, as in SA:MP.** Existing modes place their own doors at the same spots, and a server that upgrades
  should not get a second set.
