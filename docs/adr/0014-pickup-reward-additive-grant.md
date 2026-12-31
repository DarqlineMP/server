# Additive health and armor rewards with server-defined limits

Status: Accepted (2026-06-24)

## Context

When a player collects a health or armor pickup, the server may still be waiting for a damage report.
Its [health and armor ledger](0045-server-vital-ledger.md) can therefore differ from the current values
on the player's client. Sending an absolute target could undo recent damage. Sending an amount to add
lets the client apply the reward to its current value.

This extends the grant primitive of [ADR 0013](0013-grant-primitive-typed-single-variant.md) and uses the server facade of
[ADR 0009](0009-server-domain-facade-shape.md).

## Decision

- **A reward is an additive grant with a server-chosen ceiling.**
  [`GiveHealth` / `GiveArmor`](../protocol/combat.md#givehealth-0x17--givearmor-0x18) carry `amount` and `max`. The
  client computes `min(current + amount, max)` if `current` is below `max`. If the current value already meets or exceeds
  `max`, it stays unchanged. The server updates its ledger the same way when it sends the grant.
  Only the recipient receives the grant on the reliable event lane. Other players see the updated value
  through normal synchronization.
- **Each reward includes its own limit.** A game mode can choose a ceiling above the default of 100.
- **The facade verbs are `add_health(player, amount, max)` and `add_armor(player, amount, max)`.** In Lua:
  `player:add_health(amount, max)` / `dlmp.add_health(player, amount, max)`, and the same for armor. `amount` and `max`
  must be finite, positive and at most 200.
- **Health and armor rewards require a living player.** The server rejects grants before the first
  frame of a life or once it considers the player dead. Lua receives `nil, err`. A client that receives
  a grant after death discards it. These rules do not apply to weapon grants.
- **Pickup state and rewards travel separately.** The client sees the pickup appear and disappear.
  The [game mode](0019-pickup-interaction-handoff.md) decides which reward to send.
- **Absolute values use separate commands.** `set_health` and `set_armor` can lower the current value.
  See [`SetHealth` and `SetArmor`](../protocol/combat.md#sethealth-0x1e--setarmor-0x1f).

## Consequences

- Rewarding a player at or above the ceiling is harmless: the value does not change. A game mode that wants the classic
  "cannot pick it up at full health" behavior declines the pickup itself, reading `player:health()` /
  `player:armor()` ([ADR 0019](0019-pickup-interaction-handoff.md)).
- Adding applies cleanly on top of damage in flight; no update is lost.

## Alternatives considered

- **An absolute target computed on the server and pushed down.** Rejected: the server's value trails the client, so a
  pushed target could overwrite damage or healing the client has not reported yet.
- **A fixed ceiling of 100 in the client.** Rejected: the ceiling is gameplay policy and belongs to the server.
- **Deferring a vital grant on the client until the player is alive again.** Rejected: the server counts a grant when it
  sends it, so a grant held back on the client would leave the server's ledger and the client apart. The server refuses
  the grant instead, and a dead client drops one that crosses a death in flight.
