# Resources that set the same shared value: one holder for a manifest, the latest call for a script

Status: Accepted (2026-12-04); records the rule that ADRs 0071, 0072, 0081, 0082 and 0091 follow, with the draw
distance of [ADR 0085](0085-model-draw-distance.md) as its one exception

## Context

Some state of the server does not belong to an entity but to a key that any resource can name: a game model number, a
texture of a model, a virtual world and interior. Several running resources may set a value for the same key, and each
ADR that added such a value chose what happens then. Three answers exist:

- **One holder.** A replacement of a game model ([ADR 0081](0081-replacing-game-models.md)) and a retexture
  ([ADR 0082](0082-retexturing-game-models.md)) are declared in `resource.toml`; the start of a second resource that
  declares the same key is refused, and the error names both. A model's draw distance
  ([ADR 0085](0085-model-draw-distance.md)) is set by a call; a call from a second resource fails.
- **The latest wins.** A sea level ([ADR 0072](0072-sea-level-by-world-scope.md)) and a model's handling profile
  ([ADR 0091](0091-model-handling-profiles.md)) are set by calls. Each resource holds its own value, the one set last
  applies, and a reset or a stop brings back the value set before it.
- **Values add up.** Building removals ([ADR 0071](0071-building-removal-by-world-scope.md)) combine: a building stays
  removed while any removal covers it.

An author has to learn which answer applies where, and a new capability has no rule to follow.

## Decision

The answer follows from how the value is set:

- **Declared in the manifest: one holder.** A key declared by one running resource cannot be declared by another. The
  start of the second resource is refused, and the error names both. The conflict shows when the server owner starts
  the resources, before any player sees a mixture.
- **Set by a call: the latest wins.** Each resource holds at most one value per key, and a new call replaces its own.
  The value set last applies. A reset or the stop of its resource removes that value, and the most recent remaining one
  applies again, or the game's value if none remains. Values do not merge field by field. This lets a resource layer a
  change over another one, as a race does over a freeroam map, and take it back without the other resource repeating
  its call.
- **Values that combine without conflict add up.** When the result of two values is clear without an order, such as a
  union of removed buildings, every value applies and nothing is refused.

State of an entity (a vehicle's own handling, a player's textures and animations) is outside this rule: the entity
holds the last value set on it.

**Exception: the draw distance of a model** keeps one holder, although a call sets it. A draw distance tunes how a map
looks from afar; two resources that set it for the same model are two maps with conflicting looks, and the server owner
should see that as an error rather than get whichever map started last. No server has needed to layer draw distances.
The exception ends, and the draw distance follows the rule, when a gamemode needs to change a map's distances for a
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
