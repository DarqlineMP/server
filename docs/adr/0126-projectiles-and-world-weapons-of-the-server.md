# The server launches projectiles and stands weapons in the world; every client runs its own copy

Status: Accepted (2026-12-16)

## Context

Gamemodes need fire that no player holds: an air strike of rockets or bombs, a turret's rocket, a grenade dropped as a
trap, a gun turret that guards a gate. Players' projectiles and shots are relayed from the client that fired them, and a
static actor fires only the weapon in its hands ([ADR 0124](0124-actor-health-and-attacker-reported-hits.md)). Nothing
let the server itself launch a projectile, or fire a weapon nobody holds.

The server has no physics and no collision world: it cannot fly a projectile or trace a bullet. A client's game can, and
every client's game must agree on what hurts whom, which [ADR 0033](0033-area-damage-cause-correlation.md) and ADR 0124
already settle for projectiles and for the shots of server-placed shooters: the victim's client confirms the damage it
took, and the server checks it against an accepted cause.

## Decision

### Projectiles

The gamemode launches a projectile of one of the game's types (grenade, teargas, molotov, rocket, heat-seeking rocket,
freefall bomb, flare) from a point, in a direction and at a speed, and optionally names a creator and, for a
heat-seeking rocket, a vehicle to home on. The server sends it to every spawned player of its world, in order with
explosions and fires, and every client creates it natively with that velocity and orientation. From then on each copy
flies, homes and blows up on its own.

- With a creator, a spawned player of that world, the projectile is the creator's on every client and becomes the
  creator's cause as a thrown or launched projectile is (ADR 0033): its blast and fire near its flight are credited to the
  creator, with the projectile's weapon. Since the gamemode can launch it fast and from far, its reach grows with the
  distance it flies at its launch speed, and a bomb, which has no fuse, counts in the column below its start.
- Without a creator, nobody is credited: its damage is environmental, as an explosion's or a fire's without one.
- A satchel is not one: it goes off by its thrower's detonator only.
- A heat-seeking rocket blows up at full strength on every client, whoever created it, so its copies hurt alike.

### World weapons

The gamemode stands a hitscan weapon in the world on its own. It aims at a player, a vehicle or a point, or along its own
rotation, and fires at its pace while the gamemode says so, and once for each single shot the gamemode fires, with
unlimited rounds. It belongs to the resource that created it and goes when that resource stops.

- Every client that is shown the weapon fires its own copy of each shot, at the std skill tier (the game's own fire of a
  weapon nobody holds), so every copy deals the same damage. Each client's ray is its own.
- The player a ray hits confirms the damage, naming the world weapon. The server accepts it only from a player the weapon
  is shown to, in its world, while the weapon fires or within 2 s after it fired a single shot or stopped (a copy fires
  when the command reaches it), and when the victim stood near the line from the weapon toward its aim (along its
  rotation when the victim is not shown the aimed player or vehicle) within the weapon's reach and the spread of server
  shooters. The line is the one the weapon holds, or one it fired along before it moved or changed its aim: for 2 s
  after the change if it was firing, else for 2 s after its last single shot along it, since a copy fires along the old
  line until the change reaches it. While the weapon fires, the reports of one victim within half its fire interval
  belong to one shot; besides, each single shot and each stop within those 2 s (a stop stands for the last shot of a
  copy it has not reached yet) is one more shot. Reports of one shot count up to its pellets, and the health ledger
  takes at least the std tier's floor.
- `player_damage` and `player_death` then have no player attacker and give the world weapon as their last argument, to
  the resource that created it only, as for an actor's shot (ADR 0124). Like environmental damage, such a hit does not
  clear the vehicle killer window.

## Consequences

- A gamemode builds air strikes, turrets and traps from the game's own projectiles and weapons, and what they hurt
  reaches it as damage and deaths.
- Each copy of a projectile or a shot is its client's: a copy may land a little apart from another, and the player hit
  on their own copy is the one who reports. A player can name a world weapon for damage that its line of fire explains,
  as for an actor.
- A projectile without a creator gives nobody a kill; a gamemode that wants one names a creator.
- World weapons hold no ammo or clip, and fire only bullets; a gamemode launches rockets and grenades as projectiles.

## Alternatives considered

- **One client fires for everyone (a syncer) and relays its shots.** That client could aim the weapon at anyone and the
  others would replay its claims; the copies would also depend on one connection staying up.
- **A hidden ped holds the weapon.** It would take a character of every client's pool per weapon, play animations and
  collide, for a weapon that should be only a weapon.
- **The resource as the attacker.** A resource is not a participant of the fight; naming the world weapon tells the
  gamemode which of its weapons hit, and a projectile names its creator if the gamemode wants a player credited.
