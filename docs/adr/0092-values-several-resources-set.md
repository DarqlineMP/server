# Ownership and precedence for shared resource settings

Status: Accepted (2026-12-04); records the rule that ADRs 0071, 0072, 0081, 0082 and 0091 follow, with the draw
distance of [ADR 0085](0085-model-draw-distance.md) as its one exception

## Context

Several resources can change the same shared setting, identified by a model ID, a texture name
within a model, or a virtual world and interior. Existing features use three conflict resolution rules.

- **One holder.** A replacement of a game model ([ADR 0081](0081-replacing-game-models.md)) and a retexture
  ([ADR 0082](0082-retexturing-game-models.md)) are declared in `resource.toml`; the start of a second resource that
  declares the same key is refused, and the error names both. A model's draw distance
  ([ADR 0085](0085-model-draw-distance.md)) is set by a call; a call from a second resource fails.
- **The latest wins.** A sea level ([ADR 0072](0072-sea-level-by-world-scope.md)) and a model's handling profile
  ([ADR 0091](0091-model-handling-profiles.md)) are set by calls. Each resource holds its own value, the one set last
  applies, and a reset or a stop brings back the value set before it.
- **Values add up.** Building removals ([ADR 0071](0071-building-removal-by-world-scope.md)) combine: a building stays
  removed while any removal covers it.

Authors need a consistent way to predict which rule applies. New features need to follow the same rules.

## Decision

The way a resource supplies the value determines how the server resolves conflicts.

- **Manifest declarations require exclusive ownership.** If two resources declare the same key,
  the second fails to start. The error identifies both resources.
- **The most recent API call wins.** Each resource stores one value per key. Setting a new value replaces
  that resource's previous value. Resetting it or stopping the resource restores the latest remaining
  value, or the game's default if none remains. Individual fields never merge. This lets a race temporarily
  override a freeroam map's settings without requiring the map to reapply them after the race.
- **Independent changes combine.** When order makes no difference, all changes apply. For example,
  a building stays hidden while any active removal covers it.

Individual entities keep the last value assigned to them. This applies to a vehicle's handling and to a player's
textures and animations.

**Exception: the draw distance of a model** keeps one holder, although a call sets it. A draw distance tunes how a map
looks from afar; two resources that set it for the same model are two maps with conflicting looks, and the server owner
should see that as an error rather than get whichever map started last. No server has needed to layer draw distances.
The exception ends, and the draw distance follows the rule, when a game mode needs to change a map's distances for a
while and give them back.

## Alternatives

- **One holder everywhere.** A race could not change the handling or the sea of a freeroam map it runs on, and its stop
  would leave the game's values rather than the map's.
- **The latest wins everywhere, manifests included.** Two resources that replace the same model would make the result
  depend on their start order, and the stop of one would bring back a model the server owner may not know is there.
- **Changing the draw distance now.** It would change a published API without a server that needs it.

## Consequences

- A new capability that resources share by key picks its behavior from this rule; one that does not follow it records
  why in its ADR.
- An author predicts the behavior from the place of the setting: an error at start for the manifest, layering for
  calls.
- A call that sets a draw distance can still fail because of another resource, unlike the other calls.
