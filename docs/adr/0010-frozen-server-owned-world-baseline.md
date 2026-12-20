# The server owns time of day and weather; the clock stands still unless the server runs it

Status: Accepted (2026-06-24); revised 2026-12-17: a world weather for every player, a player's own time and weather
kept until reset, and reading the clock and the weather.

## Context

A player should enter the world the server defines, not whatever default the client happens to start with. Time of day
and weather are the two global parts of that presentation. "The server owns the time" can mean three things: the server
sets the time once on join and lets each client's clock tick on its own; the server sets the time and the client holds
it; or the server streams its clock to every client continuously. The first drifts: two players who joined at different
moments see different times, so the time is not global. The third costs a continuous channel for a value the client can
compute itself.

Interior and virtual world are not part of this presentation: they decide what a player sees, not how the world looks,
and are covered by [ADR 0035](0035-player-streaming-by-world-scope.md).

## Decision

- **One global clock policy per server, held by the server.** It has three modes:
  - **frozen** (the default, at 12:00): the time stands still;
  - **running**: the clock advances from an anchor time at a server rate of `minute_ms` real milliseconds per game
    minute (10..=3 600 000; 1000 is the game's own pace);
  - **realtime**: the server's calendar at a fixed UTC offset (UTC-12:00..UTC+14:00, no daylight saving), at one game
    minute per real minute.

  The server computes the current time on demand from the anchor; nothing ticks on the server. Resources switch the
  modes with `dlmp.freeze_clock`, `dlmp.run_clock` and `dlmp.realtime_clock`.
- **The client holds or runs the clock as told, never by itself.** [ServerHello](../protocol/connection.md#serverhello-0x02)
  carries the current time of the global clock. A frozen clock is held at that time;
  [SetTime](../protocol/world.md#settime-0x21) freezes it at another one. A running or realtime clock is sent as
  [RunClock](../protocol/world.md#runclock-0x23): on connect, on a change of mode or rate (critical), and as a periodic
  resync every 45 s (droppable, since the next one replaces a lost one). Between resyncs the client runs its own clock at
  the server rate and corrects drift on each resync. A frozen clock needs no resync, so freezing it sends `SetTime` to
  every player on the world clock as critical.
- **One world weather per server, forced and held.** The world weather starts as id 1 (clear), and resources change it
  with `dlmp.set_world_weather`. `ServerHello` carries it, and a change goes to every connected player without a
  weather of its own as [SetWeather](../protocol/world.md#setweather-0x22), as critical, since nothing resyncs the
  weather. The client has no weather cycle of its own: it switches to the weather it was given and keeps it.
- **A player can have its own time and weather until a reset.** `Player:set_time` stops one player's clock at a time
  of its own with [SetTime](../protocol/world.md#settime-0x21), and `Player:set_weather` gives it a weather of its own
  with [SetWeather](../protocol/world.md#setweather-0x22). The server keeps both. Changes of the world clock and
  weather, and the clock's resyncs, skip a player that has its own value. `Player:reset_time` returns the player to the
  world clock (`SetTime` while it is frozen, `RunClock` while it advances), and `Player:reset_weather` sends it the
  world weather. The server validates hours `0..=23`, minutes `0..=59` and weather ids `0..=22` (the complete set the
  game has); the client decoder rejects anything else.
- **Resources read what players see.** `dlmp.clock_time` returns the world clock's time now and `dlmp.world_weather`
  the world weather. `Player:time` and `Player:weather` return what one player sees: its own value, or the world's.
- **The clock and the world weather are server-wide.** Each has one value, the latest call replaces it, and it stays
  after the resource that set it stops. They do not layer per resource as values that resources share by key do
  ([ADR 0092](0092-values-several-resources-set.md)): they present the whole server's world, which the gamemode owns,
  so a resource that changes them holds them until the gamemode sets them again.
- **The client hides the game's HUD clock.** The time on screen is server policy, and a game clock that pretends to run
  on its own would mislead.

## Consequences

- Every player without its own time and weather sees the same ones without a continuous stream: the steady cost is one
  small packet per player every 45 s, and only while the clock runs.
- A rejoining or late player gets the exact current time and the world weather in `ServerHello`, and the running clock
  on connect. A connection that waited for the auth resource gets the time and the weather again when it is accepted,
  since they may have changed while it waited.
- A player's own time and weather end with its connection: the gamemode sets them again after a join if it wants them.
- A player's own time stands still. Per-player running clocks and persisting the clock and the weather across restarts
  are not provided.
- The global clock modes are server facade operations (`run_clock`, `freeze_clock`, `realtime_clock` and `clock_time`
  in `src/sdk/server.rs`); the world weather and each player's own time and weather are in `src/sdk/world.rs`.

## Alternatives considered

- **Set the time once on join and let the client clock tick.** Clients drift apart; the time is not global.
- **Stream the server clock continuously.** A heavy per-frame channel for a value the client computes from an anchor and
  a rate; rare resyncs fix the drift instead.
- **A player's time and weather that the next world change replaces.** A player's time would last at most until the
  next resync of a running clock, and a change of the world weather would undo a weather the gamemode gave one player
  on purpose.
- **A separate world-defaults packet at join.** The join already has a packet for server-wide configuration,
  `ServerHello`; changes after the join have packets of their own.
