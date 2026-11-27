# A step's reliable events for one client travel as one bundle

Status: Accepted (2026-11-10); a bundle stays within one game datagram, 1175 bytes since
[ADR 0066](0066-encrypted-game-connection.md)

## Context

Every reliable Server → Client packet took its own `event_id`, its own datagram and its own place in the recipient's
queue of unacked events ([ADR 0007](0007-reliable-event-lane.md)). A world change of a few dozen players produces
thousands of such packets in one server step: each player hides and shows the others, and each show is a skills
packet, a nametag and more. On a 30-player server the step that moved a match into its world sent up to 3900
datagrams, one system call each, and held the server for over 100 ms. Each recipient's queue grew to over 200
unacked events, close to the limit past which droppable events such as chat are refused, and a single lost datagram in
such a burst made the whole tail behind it wait for a resend.

## Decision

- **The events a step enqueues for one connection share an `event_id` while they fit in one datagram.** That group is
  a bundle: it is sent, acknowledged and resent as a unit. A bundle holds at most 255 packets and its datagram stays
  within 1200 bytes; the next event opens a new bundle with the next `event_id`.
- **A bundle of two packets or more travels as one `ReliableBundle` datagram.** It carries the `event_id` and the
  packets, each with its own length and in its own unchanged layout, including its `event_id` field, which equals the
  bundle's. A bundle of one packet is sent as that packet, exactly as before.
- **A bundle ends when its packets are handed to the wire.** The server ends every open bundle before each hand-off of
  a step's packets and at the start of every step, so an event never joins a bundle that has already left.
- **The receiver orders and acknowledges the bundle once.** It checks the whole bundle framing first and drops a
  malformed bundle whole. A delivered bundle's packets are then handled in order, each as if it had arrived alone,
  except that the bundle's ack replaces theirs.
- **The queue limits count bundles.** The 256 and 512 limits and the resend budget of 32 apply to bundles, and the
  queue depth and delivery time the server reports are measured in bundles. An event that joins an open bundle
  takes no room in the queue.
- **Only the Server → Client stream bundles.** A client sends far fewer events, and its stream is unchanged.

The wire format is in [Reliable bundle](../protocol/README.md#reliable-bundle); the server endpoint is
`src/reliable.rs`, and `session::datagrams` builds the datagrams.

## Consequences

- A step that moves many players costs one datagram per bundle instead of one per event, and a recipient's queue grows
  by the bundles of that step instead of by its events.
- A lost datagram costs a whole bundle, and the resend repeats it whole.
- `event_id` no longer orders the events of one bundle: they share it, and their order is their order in the bundle.
  Code that compares event ids, such as the fence that tells a throw sent before a world change from one sent after it,
  compares positions of bundles, which keep their order.
- A check for queue room before a group of events stays conservative: it counts a bundle per event, so it may refuse a
  group that would have fit in the open bundle.

## Alternatives considered

- **Pack the events into one datagram, each with an `event_id` of its own.** Fewer system calls, but the queue depth
  and the resends stay per event, so a burst still fills the queue. Rejected.
- **Move `event_id` out of every reliable packet into a frame header.** The cleanest wire, but it rewrites the layout
  of over a hundred packets on both sides for the same effect. Rejected.
- **Spread the shows of a world change over several ticks.** Lowers the cost of one step but not the number of
  datagrams or events, and every show arrives later. Rejected.
