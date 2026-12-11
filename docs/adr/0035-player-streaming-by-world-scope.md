# Players are shown only to players in the same world scope, within distance and up to a cap

Status: Accepted (2026-10-26); revised 2026-12-11: the cap of 200 players, frames by distance and view, and how
the streaming passes run.

## Context

A world scope (`virtual_world` + `interior`) already separated pickups and vehicles. Players were not separated: their
frames, shots, projectiles, deaths and animations went to every connection. A player in another virtual world was
visible as a copy, and its shots hit through the worlds. Sending everything to everyone also does not scale with
distance: a player far away needs no frames at all.

The server decides what each player is shown (players, vehicles, pickups, objects, labels, blips and the rest) in a
streaming pass. Measurements shaped how the pass runs:

- A resource often makes many changes in one callback: a match that starts moves a dozen players to its world and
  creates their entities from one timer. With a pass per change, a callback with 135 changes ran 135 passes in a row
  and held the server step for tens of milliseconds with 32 players.
- A pass that compared every viewer with every entity grew with the square of the player count. With a thousand players
  spread over the map, most comparisons were between viewers and entities kilometers apart, and the tick paid them every
  second even when nobody moved.
- Even a pass over only the viewers whose surroundings changed took 43 to 65 ms with 800 moving players on a small VPS
  when it ran once a second in one step, against a budget of 50 ms for a step.

The packet formats, radii and recipients are in [Player streaming](../protocol/player.md#player-streaming) and
[PlayerStreamOut](../protocol/player.md#playerstreamout-0x45).

## Decision

### Who is shown

- **The server keeps a shown set per recipient.** This set is the only filter for every relay about a subject, and it
  changes at once, independent of the send queue.
- **Scope, distance and a cap of 200.** A player is shown to a recipient when both are in the same scope and the player
  is within the stream distance of the recipient's stream center (the hide distance for one it is shown already). Of
  such players the nearest are shown, up to 200 in all; a shown player counts as nearer, at 0.8 of its distance, so two
  players at about the same distance do not take turns. The spectate target of the recipient's camera and the players
  seated in a vehicle it is shown are shown at any distance and at any number. A seated player other than the spectate
  target is shown exactly when its vehicle is, never by its own distance. Past the cap, a player is hidden as by
  distance.
- **Showing is a snapshot.** On show the recipient gets the subject's current state (skills, nametag, the playing
  animation) on the reliable lane, and the copy appears with the next frame; a dead subject appears as a corpse.
- **Hiding is an explicit event, not a leave.** `PlayerStreamOut` carries the subject's last relayed frame `seq`: older
  frames are dropped, a newer one means the next show. A hide not yet sent goes before the next show; death and respawn
  that happen while the subject is hidden are not sent, and a new show always builds the copy from a living frame.
- **A seated player is always in its vehicle's scope.** A scope change of the player first takes it out of the seat
  (the vehicle stays in its scope); a server-side seating into a vehicle of another scope is refused.
- **Spawn and respawn set the interior of the spawn point** (0, outside, by default); the virtual world is kept.
- **Damage respects the scope.** An instant-hit shot counts only in the scope it was fired in, a melee blow only in the
  victim's current scope. Area damage and vehicle kills check the scope of their own cause.
- **Chat stays global.** Chat per world is gamemode policy (`player_chat`, `send_chat` recipients), not a platform rule.
- **Resources see the decision.** `player_stream_in` and `player_stream_out` report changes of the shown set.

### Frames by distance and view

- **A viewer gets every frame only of what is near and in view.** A viewer gets every frame of a player or a vehicle
  within 100 m of its stream center that its camera may show. Of any other, it gets at most one frame every 200 ms. A
  frame that is not held back goes at once: the first one after a show, and the first one after the subject comes into
  view or within 100 m. A frame that carries an edge the viewer replays (a key change, a weapon switch, a reload, a
  pause, a spawn) goes to every viewer, and the 200 ms count again from it. Under overload the frame share of
  [ADR 0112](0112-overload-sheds-frames-not-players.md) thins these frames further.
- **The view comes from the viewer's own frames.** Its direction is `cam` of the viewer's latest `PlayerSync`: on foot
  and seated alike, the front of the camera the game shows. The view is a cone around that direction, 75° to each side,
  from a point 15 m behind what the camera follows, the viewer's body or the RC it drives: the camera follows it from
  behind, farther in a vehicle, and the angle takes in the corners of the widest picture the game draws with room for a
  turn between two frames. A viewer under a camera not its own (fixed, spectating, free), a dead one, one whose respawn
  has not reached its frames yet and one that has not sent a direction yet get frames by distance alone. A camera
  switch the server commands (the end of spectating, an RC given or taken) moves the cone when the server sends it.
- **The cap, the distances and the cone are server constants.** A gamemode does not change them.

### Streaming passes

- **A pass finds entities through a grid.** Each pass puts the players, vehicles, pickups, objects, labels, actors,
  effects and sounds in a grid of square cells per world scope, the cells no smaller than the stream distance, and
  compares a viewer only with the entities in the cells around it, walking them in the order of their collection.
  Blips without a distance, objective markers, world markers, gang zones, building removals and checkpoints are shown at
  any distance or to named players and are walked whole. The grids are built by each pass from the positions it reads,
  not kept up to date between passes: every position frame would move entities between cells.
- **Inside a resource callback, a change marks the pass as wanted instead of running it.** Everything a dispatch runs
  (event handlers, timers, commands, exports) shares one deferred pass, which runs after the callback, its packets
  following the callback's own. Every other action runs the deferred pass first, so it sees and addresses exactly what
  each client is shown, and the packets of that early pass go before the action's own, even when the action fails. Only
  the actions whose result does not depend on the shown sets, and whose packets either travel with the next show or go
  to every client, leave the pass deferred: creating and destroying entities, a player's world change, accepting a
  pending player, the world clock modes, and reads that do not consult the shown sets. A new action runs the pass first
  unless it is marked deferrable.
- **Authoritative state is never deferred.** A spectate whose target left the spectator's world ends, and a vehicle held
  by a frozen driver is held or let go, at the change itself. A world scope change hides the player from its observers
  at once: their copy drops the player's satchels with that stream-out, so the hide is not coalesced even when the
  callback brings the player back.
- **The tick reconciles only the viewers whose surroundings changed.** Every pass that reconciles every viewer, and
  every tick, records a footprint of each entity: where it stands, how far a viewer's stream reads it from, and a stamp
  of the rest of what the streams read of it (a player's seat and visibility, a vehicle's occupants, revisions). The
  tick compares the footprints with the previous ones and reconciles:
  - the viewers within reach of an entity that moved, changed, came or went;
  - the viewers whose own stream center, scope, seat, camera target or spawn changed;
  - the viewers owed something by a pass or a change: a queue too full for what a pass wanted to send, a packet a change
    could not queue yet, a camera move or spawn grant under way, a water level or gravity not yet applied for sure, a
    zone or form to send again.

  Every change made outside a resource callback and outside the tick runs a pass over every viewer.
- **The tick runs in ten parts, 100 ms apart.** Part *k* reconciles the viewers whose player id leaves
  remainder *k* when divided by ten, then delivers the stream events its pass raised. Part 0 also runs the world's step,
  keepalives and timeouts, which keep their once-a-second cadence. The viewers a change touched that are not in the
  current part are owed and reconciled when their own part comes, and so are the viewers of other parts that look from
  elsewhere than at their last reconcile; a pass over every viewer clears that debt. Each part starts 100 ms after the
  end of the one before, so keepalives never go out twice within a second, and a round of ten parts takes a second
  plus the parts' own time. A viewer is reconciled by the tick at most once a round, and at least once a round when
  anything near it changed.
- **A join streams the new player and the viewers that can see it.** The new player gets everything around it, the
  viewers whose stream center is within the player stream distance of its spawn point get it, and every viewer's player
  list gets its row. The joins accepted in one resource callback share one such pass at the end of the callback. The
  viewers a join pass reconciled are reconciled again by their next tick part, as the world may have moved under them.
- **Colshape checks look only near the collider.** A check of a player or vehicle walks the colshapes whose ground area
  holds its position, those too wide for the grid, and those it is inside of or was last announced to be inside of.
- **A vehicle's syncer is chosen among the players it is streamed to.**

## Consequences

- The player radius (420 m) is larger than the vehicle radius (200 m): seated players disappear before players on foot,
  and shots from a vehicle do not reach past the vehicle radius. The player radius covers the longest instant-hit ray,
  so a shot never goes to a player the shooter is not shown to; a gamemode weapon range extends it. In a crowd of up to
  200 players being shown is mutual; past 200, a player hurts only the players it is shown to.
- A copy out of view moves on its last frame between frames 200 ms apart, and the client corrects its error smoothly
  when the camera turns to it. The server learns of a turn only from the viewer's next frame, which the client sends on
  a heartbeat of 100 ms when its input does not change.
- A viewer that lies about its camera gets at most every frame of what it is shown, or fewer frames for itself. It
  cannot choose which frames other viewers get.
- A client draws up to 200 copies of players. A show of 200 players at once fills the reliable lane; the shows wait for
  room and go over several passes.
- The player list does not depend on streaming: the gamemode decides who is listed, and a join's row goes to every
  player.
- A callback that moves players between worlds and creates or destroys entities costs one pass, and an entity created
  and destroyed within it reaches no client. `player_stream_in` and `player_stream_out` of deferred changes come after
  the callback's other events; the `player_stream_out` of a world scope change comes with the change.
- The streams of a pass cost in proportion to the viewers it reconciles and the entities near them. Every pass still
  walks every player and entity once to build its view of the world, reconciles every player list, and runs the
  reconcilers of entity textures, looks and animation replacements over every player. The longest tick step is about a
  tenth of a whole pass plus the world's step.
- Two viewers that cross each other's stream distance at the same moment can see the other appear up to a round of
  ten parts apart. `perf` counts a tick step per part, and its tick percentiles describe a part. Tests that call the
  session's
  tick run every part in one step.
- A new kind of streamed entity must leave a footprint, or the tick misses the changes made between passes; a new kind
  of debt to a viewer must be added to what the tick checks. The tests compare the result of every kind of pass with a
  pass that walks every entity for every viewer. An entity whose reach is unlimited touches every viewer of its scope
  when its footprint changes.

## Alternatives considered

- **Filter relays by scope without hiding on the client.** Copies from another world would freeze in place forever.
  Rejected.
- **Hide with `PlayerLeave`.** A leave retires the subject's generation, so the same player could never be shown again.
  Rejected.
- **A driver's scope change moves the vehicle with every passenger.** Other players would change worlds without a
  gamemode decision. The gamemode moves a vehicle explicitly. Rejected.
- **One scope check before damage is classified.** A grenade thrown before a world change would not count. Rejected.
- **A cap of 50 players.** Being shown would be one-sided in every crowd past 50: a player's attacks would not reach
  the players with 50 others nearer to them. Comparable platforms show a client 110 to 200 players, and the game's ped
  pool on the client holds 1000. Rejected.
- **The camera's yaw (`cam_yaw`) as the view's direction, or a cone from the body.** The yaw is what the game turns
  on-foot movement by, while `cam` is what the camera shows in three dimensions; the camera stands behind the body, so a
  cone from the body would pace players beside it that are on screen. Rejected.
- **The real field of view.** The server knows neither the field of view nor the aspect of the client's screen, and a
  turn between frames needs room anyway. Rejected.
- **No frames at all out of view.** A copy behind the viewer would stop, and a turn of the camera would find it in the
  wrong place. Rejected.
- **The grid alone, with the tick over every viewer.** The tick's cost would still grow with every player connected,
  moving or not, and the join cost with every player online. Rejected.
- **A partial pass per change, or marking the touched viewers at each change.** Every kind of change would need its own
  pass or marking and would have to reproduce the side work of the full pass (seat holds, spectates, syncers, attached
  labels and blips) exactly. Footprints find every change by comparing what the pass reads anyway. Rejected.
- **Deferring every action until a check reads the shown sets.** Many actions address packets by the shown sets, and
  some of what they send is not part of a show; a missed one would fail silently. Rejected.
- **Deferring the pass to the next tick.** Shows would arrive up to a tick late, and changes made from packet handling
  would lose their order relative to their own packets. Rejected.
- **Reconciling a tenth of the viewers from one view of the world built once a second.** The later parts would stream
  positions up to a second old. Rejected.
- **Moving the pass off the loop thread.** The pass reads and writes every client's state, which only the loop thread
  owns; a copy of the world for another thread would cost more than the pass. Rejected.
