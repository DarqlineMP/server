# Actor health is the server's; the attacker reports a hit on an actor

Status: Accepted (2026-12-14)

## Context

A static actor is a character the server places ([`ActorState`](../protocol/world.md#actorstate-0xa8)). Every client
holds its own copy, and no client owns it: there is no victim's client to confirm a hit, as there is for a player
([ADR 0045](0045-server-vital-ledger.md)). The server has no collision world, so it cannot tell on its own whether a
bullet, a blow, an explosion or a fire reached the actor. Gamemodes need actors that can be hurt and killed (guards,
targets, hostages), and actors that shoot back at players.

## Decision

### Health and death

The server keeps each actor's health and armor. An actor is created with 100 health, no armor, and invulnerable; the
gamemode makes it vulnerable (`Actor:set_vulnerable`) and sets its health and armor within `0..=200`. A hit takes armor
first. When health reaches 0, the server marks the actor dead, raises `actor_death` and shows the dead state to every
viewer; each client plays the default death pose. A viewer who first sees the actor dead shows it already lying. The
body stays until the gamemode calls `Actor:respawn` (100 health, no armor, standing where it is, with its weapon, aim
and animation) or removes the actor. The server never respawns or removes a dead actor on its own: when and where
a guard comes back is gameplay, and gameplay belongs to the gamemode. A dead actor takes no damage and refuses health
and armor commands.

### A hit on an actor

The attacker's client reports its own hit ([`ActorDamage`](../protocol/combat.md#actordamage-0xd1)): the actor, the
weapon or cause, the body part, the loss its game computed, and for a bullet the order of the
[`WeaponShot`](../protocol/combat.md#weaponshot-0x09) it came from. The other clients play the hit reaction on their
copies and report nothing. The server accepts the report only when the actor is shown to the attacker, vulnerable,
alive and in its world, and when the attacker's own accepted action explains the hit:

- a bullet: a recent accepted shot of that order and weapon whose ray passes the actor, at most once per shot over all
  actors (a shotgun's pellets each count, up to 15 in all);
- a blow: the attacker stands within reach and holds the weapon, one blow per swing (200 ms per weapon and actor);
- an explosion, a fire or spray: an accepted cause of the attacker near the actor, as for a player victim
  ([ADR 0033](0033-area-damage-cause-correlation.md)); a fire or spray counts at most once per 200 ms.

The loss is the attacker's claim, capped by what the cause can take from a player-ped: a bullet its weapon's damage at
the attacker's skill, kept at the player share; a blow the strongest move of the combos it can come from (the
attacker's server-owned fighting style for fists, knuckles and gun butts) at the strongest strength; an explosion twice
the full health and armor; a tick of fire or spray 25. A client that claims less hurts only itself. A client that claims
more gains at most the cap, and only with a real shot, blow or cause near the actor.

Damage without a player (an explosion or fire nobody is credited with, a gamemode's `create_explosion` or
`create_fire`) and a vehicle running into an actor do not hurt it: no client is accountable for such a hit. The
gamemode lowers health itself where it wants that. The killer of an actor is the player of its last accepted damage in
its life.

### An actor's shot

While `Actor:set_firing` holds, every client fires the actor's hand gun at its aim target at the weapon's own pace, as a
ray from the actor's muzzle to the target with a small spread, at the poor skill tier so that every copy deals the same
damage. Each client's ray is its own; the player a ray hits confirms the damage, as for any shot at a player
([`DamageReport`](../protocol/combat.md#damagereport-0x0b) with an actor attacker). The server accepts it only from a
player the actor is shown to, while the actor lives, fires that weapon from where it stands and aims near the victim;
reports of one shot count up to its pellets, and the ledger takes at least the poor tier's floor. `player_damage` and
`player_death` then have no player attacker and name the actor as their last argument, for the resource that owns the
actor only: an actor is a resource's element, and a script written for player attackers keeps working.

## Consequences

- An attacker can deal up to the cap per real hit: a modified client may claim the full damage of a weapon with every
  bullet that passes the actor, including one the actor's copy on another client would have stopped, and the strongest
  blow of its weapon with every swing within reach. The gamemode that
  needs a harder target raises the actor's health or armor.
- An actor whose copies stand in different places on two clients is hit where its attacker sees it. Actors do not move
  on their own, so their copies agree.
- The events of an actor reach only its owner resource, on its `resource_root`, like the hit of an object
  ([ADR 0029](0029-damage-event-and-death-attribution.md)).
- An actor fires at a dead player too until the gamemode stops it or changes its aim.
- A player hit by another player near a firing actor's line of fire can name the actor for that damage. The health
  ledger still takes the loss, and the vehicle killer window survives such a report, as it does environmental damage.
