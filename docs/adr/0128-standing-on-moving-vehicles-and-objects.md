# A player who stands on a moving vehicle or object names it in its frames

Status: Accepted (2026-12-16)

## Context

A player's frame carries a world position. In the owner's game a player on a vehicle roof, a train or a moving object
rides along with it. Other clients put the player's copy at the position of the latest frame, which is up to a frame
interval old, while their own copy of the vehicle or object has moved on. The copy trails behind the spot it stands
on and jerks with every frame, the more so the faster the carrier moves.

The movement check ([ADR 0040](0040-held-movement-and-suspicion-event.md)) credited the speed of any vehicle within
15 m of the player's accepted position, or of a moving object within 60 m. A train's carriages are not server vehicles:
on a carriage the check found no carrier and held the player to running speed. Once the accepted position fell more
than 15 m behind, it did not find the locomotive either. Other players then saw the rider fall off the train. A game
mode could not tell what a player stands on.

## Decision

- **The owner names its carrier.** While the player stands on a server vehicle or a server object, its frames name it,
  with the body's position in the carrier's axes (right, forward, up). A carriage of a train is named by its train and
  its place behind the locomotive.
- **The server checks the claim against its own carrier.** It accepts the carrier only if it is in the player's world
  scope and shown to the player, if a carriage belongs to a train on its rails, and if an object is solid and hangs on
  no player. The offset must stay within the carrier's model: as far as the model's collision box reaches from its
  origin, plus the height of a body above it. The server knows that reach for every game vehicle and object model, and
  for a resource model from its file. The frame's world position must be near the spot that the server's carrier and
  the offset give: within a margin plus the distance the carrier covers in half a second. A refused claim leaves the
  frame without a carrier.
- **A body gets onto a carrier by its own means.** The first frame that names a carrier, or another one, must fit what
  the body could do on its own since its accepted position. A body that the movement check holds back keeps riding the
  carrier that it was on, so a stall on a fast train does not throw it off.
- **A player does not ride a vehicle that it moves itself.** A vehicle that the player drives remotely, or syncs with
  nobody at the wheel, carries no claim of that player: its own frames would set the speed it rides at. A train that it
  syncs still carries it, because the train stays on its rails.
- **An accepted carrier places the body.** The server takes the player's position as that spot, so the server and
  every other player put the body at the same place on the carrier, apart from the carrier's own delay. The movement
  check holds this position to the player's limits plus the carrier's speed, and no longer searches for vehicles and
  objects around the accepted position. The carrier's speed is the speed of the point the body stands on (an object's
  turn counts at the body's offset), and no carrier goes faster than the fastest vehicle, a train at its top speed. An
  object's movement that has just ended still counts for as long as a client's copy may lag behind. The distance the
  carrier covers pays for the frame's own move and is not kept for later frames. When the player leaves an accepted
  carrier (a jump, a fall), the carrier's speed stays allowed and fades out over 4 seconds; a refused claim lends
  nothing.
- **The server works out where a carriage is.** It lays the carriages behind the locomotive along the track the way
  the game does, from the train's place on its track and the length of each carriage.
- **Receivers place the copy on their own carrier.** The relay carries the accepted carrier and offset. A receiver
  aims the copy at its own copy of the carrier plus the offset; between frames a vehicle carries the copy as the game
  carries any body, and an object carries it as it carries the local player. A receiver that does not have the carrier
  uses the world position.
- **An object carries a standing player around as it turns,** the local player and copies alike, so the offset of a
  player who stands still does not change.
- **The game mode reads the carrier** with `player:carrier()`: the vehicle or object, the offset and the carriage.

## Consequences

- A frame grows by 15 bytes while its player stands on a carrier.
- On a carrier, the server's position of the player moves with the server's latest state of the carrier: a vehicle by
  the frames of the player who drives or syncs it, a train by its place on its track, an object by its movement.
- A body may claim to stand anywhere within a carrier's box and a body's height, so it can hover just above a moving
  vehicle without the movement check calling it flying. A player who claims a carrier that it does not stand on gains
  no more than the carrier's speed next to it, and for 4 seconds after it leaves.
- A player alone next to an empty vehicle syncs it, so it does not ride that vehicle: its frames there are judged as on
  foot.
- A game model's reach is measured with the model loaded alone. A vehicle in the world can reach a little lower, to its
  wheels; the body's height margin covers that.
- A carriage of a derailed train, or of a train whose place on its track the server does not know, is no carrier.

## Alternatives considered

- **The offset in world axes, as MTA sends it.** It is wrong as soon as the carrier turns: a vehicle that turns
  swings the body around it, so the stored offset no longer points at the body.
- **Keep the frame's world position on the server and only check it.** A client could then show its copy at one spot
  of the carrier while the server judges shots at another, anywhere within the check's margin.
- **Name a train as one carrier, with the offset from the locomotive.** In a curve the carriages turn against the
  locomotive, so the offset of a body that stands still on a carriage changes all the time and arrives a frame late.
- **Send frames more often while on a carrier.** It shortens the trailing without removing it, and costs every rider
  more traffic.
