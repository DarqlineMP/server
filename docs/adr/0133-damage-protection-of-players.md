# A player protected from a class of damage refuses it on its own client, and the server credits none of it

Status: Accepted (2026-12-19)

## Context

A gamemode needs players who cannot be hurt: a safe zone around a spawn, a few seconds of protection after spawning, a
lobby or a menu, a race in which the racers cannot hurt each other, an administrator's god mode. Damage is applied by
the victim's client at the moment of the hit, synchronously ([ADR 0045](0045-server-vital-ledger.md)): when the server
hears of it, the health is already gone, so `player_damage` cannot be refused. A very large health does not help either:
`set_health` takes at most 200, and the server keeps the health of each life itself.

The victim's client already refuses one kind of damage before it applies: the damage of a teammate while friendly fire is
off ([ADR 0039](0039-friendly-fire-damage-group.md)). Protection uses the same point and the same rule for the server.

## Decision

### Classes

Protection is a set of classes of damage that the gamemode sets for each player. Every hit belongs to exactly one class:

- `players`: damage another player deals, with any weapon or vehicle: bullets, blows, ramming, running over, rotor
  blades, and the projectiles, explosions and fire credited to that player (including the explosion of a vehicle it
  destroyed and the gamemode's explosions, fire and projectiles created on its behalf). A stealth kill is in this class.
  A gamemode effect has its creator only on the clients that are shown the creator; on any other client it has no
  creator, so its damage there is `environment`.
- `environment`: all other damage: falls, drowning, fire and explosions with no player behind them, the player's own
  weapons, static actors and world weapons.

The split is the attacker of a damage report: a report that names another player is `players`, one that names nobody, a
static actor or a world weapon is `environment`. The explosion of a vehicle is `players` for an occupant when the server
credited a killer other than that occupant ([ADR 0034](0034-vehicle-kill-attribution.md)), and `environment` otherwise.

### The victim's client refuses

- The victim's client refuses a hit of a protected class before it applies, as it refuses a teammate's: no loss of
  health or armor, no hit reaction, no choking, no report.
- A protected class also covers the death that the game deals without damage: an occupant of a vehicle that blew up
  stays alive when it is protected from the class of that explosion.
- A player protected from both classes does not catch fire. A player protected from one class catches fire as before,
  and the fire goes out after its first refused tick, as a teammate's fire does.
- The others' copies of the player refuse the same classes, so its attacker sees no hit reaction either. The blood of a
  bullet, which the shooter's game draws before the damage, still shows.

### What the clients learn

The owner receives its own classes in a reliable command
([`SetDamageProof`](../protocol/player.md#setdamageproof-0xd7)); the players it is shown to receive them in its
[`PlayerTraits`](../protocol/player.md#playertraits-0xc7). Both travel on the reliable lane, so a change of protection
and the explosion of the vehicle the player sits in reach its client in the order the server decided them. The server
sends a client the changed `PlayerTraits` of a vehicle's occupants before the explosion of that vehicle, so the other
clients get them in that order too. A client judges the occupants of an exploding vehicle by the protection it held
when the explosion arrived, even if it applies the explosion a frame later.

### The server credits nothing of a protected class

- A damage report of a protected class is discarded: no `player_damage`, no last damage, no floor, no change of the
  ledger.
- A stealth kill of a player protected from `players` is refused.
- An occupant protected from the class of a vehicle explosion is neither counted dead by it nor given its killer.
- The server judges a report by the protection it holds when the report arrives, like a team change
  ([ADR 0039](0039-friendly-fire-damage-group.md)). A hit the victim's client applied before it received the protection
  is therefore discarded, and the frame that shows the loss lowers the ledger without attribution: frames only lower it
  ([ADR 0045](0045-server-vital-ledger.md)). A removal takes effect for the server at once; until the victim's client
  receives it, the client still refuses, and a refused hit sends no report.
- The `god_mode` detector does not count a bullet through the player as unfelt while its client may refuse it: while the
  protection covers `players`, and after a removal until 2 s past the client's acknowledgement of it. Bullets that are
  still waiting to be judged when the protection comes are dropped.
- Protection covers damage, not the gamemode's commands: `set_health` and `set_armor` set any value, including 0, which
  kills a protected player.

### Lifetime and interface

- Protection is a state of the player, like its team: it survives death and respawn and ends with the connection. It
  may be set before the first spawn.
- Lua: `player:set_damage_proof(class, proof)` changes one class, `player:is_damage_proof(class)` reads it; the class
  `"all"` names both.

## Consequences

- Wire: the `SetDamageProof` command and a byte of classes in `PlayerTraits`.
- The classes of a player are visible to everyone it is shown to, as its damage group is.
- A hostile client gains nothing from claiming protection it does not have: refusing damage on its own was always
  possible, and the ledger and the damage floor handle it ([ADR 0045](0045-server-vital-ledger.md)). A protected client
  can still report a protected hit; the server discards it.
- A vehicle is not protected with its occupants: it can still be damaged and destroyed, and only its protected occupants
  survive the explosion. A vehicle has a protection of its own ([ADR 0134](0134-damage-proof-vehicles.md)).
- Not covered, because it is not damage: the push of a ram or a blast, and falling off a bike after a collision.
- A gamemode cannot refuse a single cause, such as falls alone.
- A protected player can still hurt others: protection is about the damage a player takes.

## Alternatives considered

- **A refusable `player_damage` event.** The damage is already applied when the server hears of it; refusing it would
  need a correction of a living player, which ADR 0045 rejects.
- **A health above 200.** The ledger would hold a value no client shows, every hit would still play its reaction, and a
  large enough hit or a death inside an exploded vehicle would still kill.
- **The game's own invulnerability of a character.** It does not cover the damage that vehicles deal or the death inside
  a vehicle that blew up, and it cannot tell who dealt the damage. Only its fire-proofing is used, for a player protected
  from both classes.
- **Crediting a hit the victim applied before it received the protection.** It needs the protection's revision echoed
  in every report for a window of one delivery, and the gamemode would see damage after it protected the player.
- **Protection cleared by a respawn.** A spawn-protected or god-mode player would be exposed until the gamemode noticed;
  respawning is the server's decision, not the gamemode's intent to end protection.
- **One class per cause (bullets, blows, fire, falls).** No use case needs more than "other players" and "the rest"
  yet, and every class is one more rule for the gamemode to keep consistent.
