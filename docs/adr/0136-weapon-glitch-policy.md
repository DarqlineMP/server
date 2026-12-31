# The server allows or forbids weapon glitches; clients hold every player to the policy, and the server checks the fire pace by it

Status: Accepted (2026-12-22); revised 2026-12-31: fast fire is for a shooter on foot

## Context

The game lets a player shoot more than the weapon does. Crouching or standing up right after a shot cuts the fire
animation, and the next shot comes sooner: players know this as the C-bug. A Desert Eagle fires every 0.8 s, and about
every 0.6 s with it. Switching to another weapon and back fills the clip without a reload. Some servers forbid both, and
others build their duels around them, so the choice belongs to the gamemode.

Until now the server refused shots past the game's own pace, and the client did not know. A player who used the C-bug saw
and heard shots that nobody else received. The quick reload worked for everyone and could not be switched off.

## Decision

- **Two glitches, server-wide.** `dlmp.set_glitch_allowed(glitch, allowed)` switches `fast_fire` and `quick_reload` for the
  whole server, like the other weapon rules (`dlmp.set_weapon_property`, `dlmp.set_weapon_allowed`). The setting stays
  when the resource stops.
- **Both are forbidden by default.** The server already refused fast fire, and a gamemode that wants either glitch says
  so.
- **The client keeps the pace, not the keys.** While fast fire is forbidden, a player may still crouch at any moment. The
  client only holds back the next shot of the same weapon until the fire loop of the last one would have ended. It does the
  same to its copies of other players, so their fire animation keeps the pace of their shots.
- **A weapon keeps its clip.** While the quick reload is forbidden, a weapon comes back with the clip it was put away with.
  A reload that was running when the weapon was put away still completes.
- **The server checks the average pace by the policy.** While fast fire is forbidden, it is the game's fire interval. While
  it is allowed, it is the weapon's fire time: a cut animation starts over and cannot reach the shot sooner. Only a
  shooter on foot can crouch, so a seated one keeps the pace it had. A weapon with
  one round in its clip keeps the game's interval, because it reloads between shots. For 5 s after fast fire is forbidden
  the server still takes the faster pace, for shots fired before the client learned of the change.
- **The client reports its clip, and the server does not check it for a quick reload.** Refills are bounded by the ammo the
  server owns and by the fire pace.

## Alternatives

- **Blocking the crouch key around a shot.** It stops the C-bug, but it also takes away crouching for cover, and every new
  way to cut the animation needs its own block.
- **A policy per virtual world or per player.** It would let one server run duels with and without the C-bug side by side.
  No server has asked for it, and the weapon properties that set the pace are server-wide too.
- **A separate switch for each way of cutting the animation.** The server sees only the pace of the shots, so it could not
  hold a client to one of them.
- **A fast sprint switch.** In the Definitive Edition, tapping sprint is no faster than holding it.

## Consequences

- A forbidden C-bug looks the same to the shooter and to everyone else: the shots come at the weapon's pace.
- While fast fire is allowed, a modified client can shoot faster than a player's hands can cut the animation, up to the
  weapon's fire time.
- A modified client can still fill its clip early while the quick reload is forbidden. It gains the time of a reload, not
  ammo.
