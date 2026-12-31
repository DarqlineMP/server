# Game modes decide when to consume pickups and grant rewards

Status: Accepted (2026-06-26); revised 2026-12-16: a pickup can be shown to one player or hidden per player, and only a
player who is shown the pickup can touch it.

## Context

The server places pickups in the world, streams them to nearby players, validates touches and handles removal
and respawning. The game mode decides what each pickup does and whether a player can collect it.
For example, a health pickup can remain available when a player at full health walks over it. Keeping this
decision in the game mode lets authors add rewards and eligibility rules without changing the server core.

This builds on the server facade ([ADR 0009](0009-server-domain-facade-shape.md)), the grant verbs
([ADR 0013](0013-grant-primitive-typed-single-variant.md), [ADR 0014](0014-pickup-reward-additive-grant.md)) and the
event stream that carries player actions to resources ([ADR 0048](0048-game-event-stream.md)). The wire did not change.

## Decision

- **The core owns the lifecycle; the game mode owns the effect and the decision to consume.** A resource creates a
  pickup with `dlmp.create_pickup(spec)` (model, position, scale, highlight, `behavior` "collectible" or "static",
  `respawn_ms`, world and interior, and `player` for a pickup only that player sees); the pickup belongs to that
  resource and is removed when the resource stops or its only player leaves. `pickup:show(player)` and
  `pickup:hide(player)` choose who sees it, per player or for everyone. A map loaded with `dlmp.load_map` creates
  pickups too and hands their attributes to the mode. The core streams the pickup to the players it is shown to,
  validates each [`PickupTouch`](../protocol/world.md#pickuptouch-0x13) (reliable order, spawned and alive player,
  active pickup streamed and shown to that player in its world, last known position within the radius) and raises
  `pickup_interact(player, pickup, info)`, where `info` holds `behavior` and `model`. The event is sourced at the
  pickup, so it reaches the owning resource's `dlmp.resource_root` handlers and `dlmp.root` handlers.
- **The core never consumes a collectible by itself.** The game mode consumes it with `dlmp.collect_pickup(pickup)`,
  which removes it and schedules its respawn. Until then the client keeps re-touching at a low rate and the event fires
  again on each accepted touch. A static pickup is never consumed; it fires once per entry per player, and showing it
  again to a player it was hidden from counts as a new entry.
- **The game mode defines rewards.** It can look up an effect by pickup ID and call
  `player:give_weapon(weapon, ammo, set_current)`, `player:add_health(amount, max)` or
  `player:add_armor(amount, max)`. Unknown pickups have no effect unless the game mode handles them.
- **The server keeps `Grant` internal.** The API distinguishes additive rewards, which can only increase
  a value, from `set_health` and `set_armor`, which can also lower it.
- **The game mode checks reward limits.** The bundled `demo` resource reads `player:health()` or
  `player:armor()` from the server. At or above the reward limit, it leaves the pickup active and skips
  the reward. If the value drops while the player remains nearby, the next accepted touch can collect
  the pickup. This check does not apply to weapon pickups or pickups without an effect.

## Consequences

- New kinds of pickups, new rewards and new rules need no change in the core.
- The core raises the interaction on every accepted touch of an unconsumed collectible, so a game mode handler must be
  idempotent until it consumes the pickup (`collect_pickup` returns `nil, err` for a pickup already consumed).
- The operator console has no reward pickups; rewards exist only where a resource defines them.

## Alternatives considered

- **An opaque tag stored on the core pickup, mapped to an effect by the game mode.** Rejected: even an opaque tag is
  per-pickup game mode state in the core; all game mode state stays in the game mode.
- **The core consumes a collectible on touch and the full-vital rule is dropped.** Tried and rejected after an in-game
  check: additive grants made the touch harmless, but the pickup visibly vanished and respawned at full health, which is
  wrong for the game.
- **The core applies the full-vital rule, knowing the effect's ceiling.** Rejected: it would bring effect knowledge back
  into the core.
