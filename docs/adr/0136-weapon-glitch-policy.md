# Server policy for rapid fire and instant reload glitches

Status: Accepted (2026-12-22); revised 2026-12-31: fast fire is for a shooter on foot

## Context

Crouching or standing immediately after firing interrupts the shooting animation and lets a player
fire again sooner. This technique, known as the C-bug, reduces the interval between Desert Eagle shots
from 0.8 seconds to about 0.6 seconds. Switching weapons and switching back can also refill a magazine
without a reload. Some duel modes rely on these behaviors, while others prohibit them.

If the server alone enforces the firing interval, the shooter sees and hears shots that other players
never receive. Clients need to know which rules the server enforces.

## Decision

- **Two glitches, server-wide.** `dlmp.set_glitch_allowed(glitch, allowed)` switches `fast_fire` and `quick_reload` for the
  whole server, like the other weapon rules (`dlmp.set_weapon_property`, `dlmp.set_weapon_allowed`). The setting stays
  when the resource stops.
- **Both glitches are disabled by default.** Game modes must explicitly enable each one.
- **The client enforces the firing interval.** With `fast_fire` disabled, players can still crouch.
  The client delays the next shot from the same weapon until the previous firing animation would have
  finished. It applies the same timing to remote players so animations stay in sync with shots.
- **The weapon retains its ammunition count.** With `quick_reload` disabled, switching weapons preserves
  the number of rounds left in the magazine. A reload already in progress still completes.
- **The server checks the average firing rate.** With `fast_fire` disabled, the server uses the normal
  interval between shots. When enabled, it uses the weapon's firing time, the earliest point at which a
  restarted animation can produce a shot. Seated shooters cannot crouch, so their normal interval still
  applies. Single-shot weapons also keep the normal interval because they reload after each shot.
  For five seconds after disabling `fast_fire`, the server accepts the higher rate to allow for shots
  fired before clients received the change.
- **Clients report the magazine count.** The server does not check this count for quick reloads.
  It enforces the total ammunition limit and firing rate.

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
