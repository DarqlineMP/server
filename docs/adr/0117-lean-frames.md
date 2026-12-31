# Fixed-point motion in frames and server-controlled traits in events

Status: Accepted (2026-12-09); revised 2026-12-14: the owner's frame carries every game control in `keys` (u32), the
relay only the replayed ones (u16).

## Context

After the frames for one connection began to share datagrams ([ADR 0112](0112-overload-sheds-frames-not-players.md))
and far players began to send fewer frames ([ADR 0035](0035-player-streaming-by-world-scope.md)), the frames
themselves became most of the server's outgoing traffic. A relayed player frame (`RemotePlayerSync`) was 137 bytes and
a relayed vehicle frame (`RemoteVehicleFrame`) 179, sent 10 to 30 times a second to every viewer, and most of those
bytes changed rarely or carried nothing:

- every float was a full `f32`, although a receiver cannot tell a millimeter of position or a hundredth of a degree;
- the player frame carried the owner's echoes (revisions and claims only the server reads) and two fields no receiver
  read: the animation shift and the life generation;
- skin, appearance, styles, head, damage group, body gravity and the relation to the recipient were stamped into every
  frame, although only the game mode changes them;
- the vehicle frame carried the fields of every vehicle class: a car sent the flight controls, rotor, turret, rails,
  winch, bike leans, nitro and hydraulics as zeros.

## Decision

- **Fixed point.** A frame field travels as a whole number of steps, rounded to the nearest and saturated to its width:
  a position in i24 of 1/1024 m, headings in 1/65536 of a turn, unit vectors and quaternions in i16, velocities in i16
  of 1/4096 unit per step, health and armor in 1/64 (a positive value never becomes 0), a nitro level in 1/32768 (a
  burning, negative level never becomes 0), the driving inputs in i8. Every
  scale but the inputs' is a power of two, so a decoded value is exact and encodes back to the same bytes; both codecs
  round the same way, and the fixtures hold them to it. A frame cannot carry NaN or an infinity.
- **Only what is there.** The jetpack controls of a player frame and the per-class fields of a vehicle frame (doors, bike
  leans, bicycle pedalling, flight controls, moving part, turret, train, winch, nitro, hydraulics) travel in blocks that
  a flag or a mask announces, only while a field of the block is not at its default.
- **Only what the receiver uses.** The owner's echoes travel only from client to server. The animation shift and the
  life generation leave the frame in both directions: no receiver read them, and the server kept its own generation.
  A future life check of combat traffic carries its own life number.
- **Server-set traits ride an event.** `PlayerTraits` carries a player's skin, appearance variant, walking and fighting
  styles, head, damage group and body gravity, with its relation to the recipient, on the recipient's reliable lane. A
  show sends it first in its snapshot, and every change sends it to the players the subject is shown to. A change of a
  damage group also sends its member the traits of every player shown to it, as their relation to it changed. A client
  builds a copy only once it has the traits of the copy's generation, so a frame that overtook the snapshot waits.
- Shots, projectiles, detonations and server effects keep their own relation stamp: an unreliable packet must not be
  judged by a `PlayerTraits` it overtook.

## Consequences

- A pedestrian's relayed frame is 52 bytes instead of 137, a car's 59 instead of 179; from client to server 60 bytes
  instead of 107 and 166. The owner's `keys` is a u32 of every game control the server reads; the relay carries a u16
  of the keys receivers replay, so controls only the server reads cost the viewers nothing.
- A trait change reaches observers with the next streaming pass and the reliable lane's delivery, not with the
  subject's next frame. Per recipient and pass, at most one `PlayerTraits` goes per shown player, so a large team
  changing its friendly fire is bounded by the show cap, and a recipient whose queue is full gets it from a later pass.
- A copy appears at most one reliable delivery later than its first frame.
- The wire cannot carry a value past a field's range; the bounds checks of the decoded values stay where they were,
  except that a bound between two steps holds at the step nearest it and a vector length allows half a step per
  component, so a value within a bound still passes after rounding.

## Alternatives considered

- **Delta frames against the last acknowledged one.** Frames are unreliable; a delta needs per-frame acknowledgment and a
  baseline per viewer, for a saving the steps above already take.
- **Extend `SetSkin`, `SetWalkingStyle` and the rest with a subject.** For the owner these are commands with side
  effects (`SetGravity` takes part in the physics revision); for an observer they are state. A damage group and a
  relation have no owner packet at all.
- **Keep the relation in the frame.** Five bytes in every frame of every player and vehicle, for a value that only a
  game mode command changes.
- **A smallest-three quaternion.** One byte less per vehicle frame for a more complex codec.
