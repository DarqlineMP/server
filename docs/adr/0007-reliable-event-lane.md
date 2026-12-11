# Discrete events travel on one reliable, ordered lane per connection and direction

Status: Accepted (2026-06-17); revised 2026-12-11: bundles, an adaptive timeout and loss detection from the acks.

## Context

Continuous state (`PlayerSync` and the other frames) is unreliable and latest-wins: a lost frame is replaced by the
next one. Discrete, state-changing events are different: a lost chat line, death or vehicle entry is simply gone, and
two events applied out of order can leave the receiver in a state the sender never had. Such events need delivery that
survives loss, removes duplicates and keeps order, without slowing down the state stream and without rewriting every
packet of the protocol.

Measurements shaped the server's side of the lane:

- A world change of a few dozen players produces thousands of reliable packets in one server step: each player hides
  and shows the others, and each show is a skills packet, a nametag and more. On a 30-player server, with one
  `event_id` and one datagram per packet, such a step sent up to 3900 datagrams and held the server for over 100 ms,
  and each recipient's queue grew past 200 unacked events.
- An ack cannot arrive sooner than one round trip. With a fixed 250 ms timeout, a link whose round trip comes near it,
  or whose router queues a burst, receives copies of what it already has: 30 bots behind one home connection counted
  1571 duplicates in one burst-heavy window, and the slowest 1 % of events took 950 ms.
- A timeout that follows the round trip removes the waste, but on a link with a 360 ms round trip and 5 % loss it made
  a lost event wait much longer: the slowest 1 % took 3.3 s instead of 1.0 s, because the receiver drops everything
  after a gap and the timer alone repaired the gap.

## Decision

### The lane

- **One reliable lane, ordered.** Each connection has one reliable stream per direction, and every reliable packet of
  that direction shares it. Continuous state stays off the lane and keeps its own unreliable, latest-wins path, so
  resends never delay a frame.
- **Reliability is local to the packets that need it.** A packet is on the lane when its layout carries
  `event_id: u32`; two small packets carry the acknowledgements: [`ClientAck`](../protocol/connection.md#clientack-0x0e)
  for the Server → Client stream and [`ServerAck`](../protocol/connection.md#serverack-0x0f) for the Client → Server
  stream. Other packets keep their layouts. There is no channel id on the wire while there is one stream per direction.
- **Go-Back-N with a cumulative ack.** The receiver delivers only the next expected `event_id` and discards duplicates
  and events ahead of a gap. Every reliable datagram it receives is answered with the highest `event_id` delivered
  without a gap, so a lost ack repairs itself and a gap makes the sender resend from the gap. Ordering and
  deduplication fall out of the scheme; there is no reorder buffer and no selective ack.
- **Both hops are reliable.** A client resends its events until the server acks them, and the server keeps a separate
  queue for each recipient and resends to each until that recipient acks. A broadcast event is therefore delivered end
  to end, not only to the server.
- **A fresh stream per connection.** `event_id` starts at 1 on every connection, and a reconnect or a reused
  `player_id` gets new endpoints on both sides. Events carry no generation tag: every datagram is authenticated by its
  encrypted connection ([ADR 0066](0066-encrypted-game-connection.md)), so a packet of an earlier connection, a forged
  event or a forged ack never reaches the lane.

### Bundles

- **The events a step enqueues for one connection share an `event_id` while they fit in one datagram.** That group is
  a bundle: it is sent, acknowledged and resent as a unit. A bundle holds at most 255 packets and fits in one game
  datagram (1175 bytes of game packet, [ADR 0066](0066-encrypted-game-connection.md)); the next event opens a new
  bundle with the next `event_id`.
- **A bundle of two packets or more travels as one `ReliableBundle`.** It carries the `event_id` and the packets, each
  with its own length and in its own unchanged layout, including its `event_id` field, which equals the bundle's. A
  bundle of one packet is sent as that packet.
- **A bundle ends when its packets are handed to the wire.** The server ends every open bundle before each hand-off of
  a step's packets and at the start of every step, so an event never joins a bundle that has already left.
- **The receiver orders and acknowledges the bundle once.** It checks the whole bundle framing first and drops a
  malformed bundle whole. A delivered bundle's packets are then handled in order, each as if it had arrived alone,
  except that the bundle's ack replaces theirs.
- **Only the Server → Client stream bundles.** A client sends far fewer events.

### Retransmission

- **The client resends after a fixed 250 ms.** Its stream carries few events.
- **The server's timeout follows each connection's round trip.** The server estimates the round trip as TCP does
  (RFC 6298): the RTO is the smoothed round trip plus four times its variation, kept between 250 ms and 2 s, and
  250 ms until the first sample. The answer to a keepalive gives a sample once a second; an ack gives one when the
  newest event it covers was sent only once, since the ack of a resent event cannot tell which copy it answers (Karn's
  algorithm).
- **The acks report a loss before the timer does.** Two acks in a row that leave the oldest unacked bundle pending
  mark it lost, at most once per round trip, so the acks of datagrams still in flight do not trigger a second copy.
  When an ack covers a bundle that was resent, the bundles sent before that resend are marked lost too: the receiver
  dropped them behind the gap. A marked bundle goes out at the next resend check.
- **The timer is the last resort, and it backs off only for a silent peer.** A loss the acks cannot show, such as the
  newest bundle or a lost ack, is resent one RTO after its last send. The wait doubles with each further resend, up to
  2 s, only while the server has heard nothing from the peer since that send; any packet the session accepts counts.
  A bundle that was due but deferred by the resend budget, or one behind a gap that has just been filled, waits only
  the base RTO.
- **Resends are checked every 100 ms and bounded.** The interval is only the granularity; the bundle's age decides.
  Per connection and check the server resends at most 32 due bundles, oldest first: a lost bundle makes every later
  one due, so the budget has to outrun the rate at which a busy lane fills.

### Limits

- **No give-up per event.** An event is never abandoned while its connection lives; giving up after a number of
  retries would turn a live connection's "reliable" event into a silent loss. A dead peer is removed by the
  [disconnect](../protocol/connection.md#disconnect) rules, and its queues die with it.
- **Bounded queues on the server, counted in bundles.** With 256 unacked bundles on a connection, new droppable events
  (such as chat, skills, pickups and wanted level) are not queued for that recipient. Events whose loss would break
  the game state, such as lifecycle edges ([ADR 0017](0017-lifecycle-reliable-events.md)), are still queued up to 512,
  and reaching that limit disconnects the client. An event that joins an open bundle takes no room in the queue. A
  refused event never consumes an `event_id`, so the stream has no gaps.
- **A stalled lane ends the connection.** A connection whose unacked events have waited 15 s without an ack moving the
  queue is disconnected, even if other packets keep it alive. While packets the client sent still wait for the server
  to handle them, the limit is 30 s instead ([ADR 0112](0112-overload-sheds-frames-not-players.md)): those packets may
  hold the ack.

The wire rules are in [Reliable event lane](../protocol/README.md#reliable-event-lane) and
[Reliable bundle](../protocol/README.md#reliable-bundle); the server endpoint is `src/reliable.rs`, and
`session::datagrams` builds the datagrams.

## Consequences

- Every new discrete event joins the existing lane by adding `event_id` to its packet; no new transport is needed.
- One stream per direction means head-of-line blocking: a lost bundle delays every later one of that connection until
  it is resent. A loss is repaired about one round trip after it happened.
- A step that moves many players costs one datagram per bundle instead of one per event, and a recipient's queue grows
  by the bundles of that step. A lost datagram costs a whole bundle, and the resend repeats it whole.
- `event_id` does not order the events of one bundle: they share it, and their order is their order in the bundle. Code
  that compares event ids, such as the fence that tells a throw sent before a world change from one sent after it,
  compares positions of bundles.
- A check for queue room before a group of events is conservative: it counts a bundle per event, so it may refuse a
  group that would have fit in the open bundle.
- On a slow or congested link the server does not resend what the client already has. The smoothed round trip does not
  count the wait for a resend, so server rules that scale with the round trip, such as how long a hit may take to
  arrive, follow the measured link instead of its losses.
- A live client on a lossy link gets a lost bundle again one RTO after the previous copy at the latest; a peer that
  stops sending everything is resent to less often, until the 15 s stall limit removes it.

## Alternatives considered

- **A generic envelope with lane and sequence fields on every packet.** It would rewrite the whole protocol and every
  fixture to serve the few packets that need reliability. Rejected.
- **Five lanes up front (state, unreliable events, reliable events, requests, bulk).** Only reliable events had a
  consumer. Rejected.
- **Selective acks and a reorder buffer.** They would name exactly what is missing, but change the wire format and
  both endpoints, while Go-Back-N with the two ack rules repairs a loss in about one round trip. Rejected.
- **Bounded retries, then drop.** Silent loss on a live connection. Rejected.
- **An `event_id` per packet inside a shared datagram.** Fewer system calls, but the queue depth and the resends stay
  per event, so a burst still fills the queue. Rejected.
- **Moving `event_id` out of every reliable packet into a frame header.** The cleanest wire, but it rewrites the layout
  of over a hundred packets on both sides for the effect of bundles. Rejected.
- **Spreading the shows of a world change over several ticks.** It lowers the cost of one step but not the number of
  datagrams or events, and every show arrives later. Rejected.
- **A larger fixed timeout, or a floor below 250 ms.** The first slows the recovery from loss on every link to serve
  the slow ones. The second gains little: resends are checked every 100 ms and a step can delay a send by tens of
  milliseconds, so early resends would come back. Rejected.
- **Backoff per connection.** One doubled RTO for the whole lane would also delay the bundles that the budget deferred
  and those behind a filled gap, which were never lost. Rejected.
- **Three duplicate acks before a fast resend, as in TCP.** A world change sends a client only a few bundles at once,
  so a third datagram past a gap often never comes. Rejected.
- **Backoff for a live peer, or no backoff at all.** Backing off on a peer that keeps sending only delays the repair of
  a lost datagram; never backing off resends to a dead peer every RTO until it is removed. Rejected.
