# The server's retransmission timeout follows each connection's round trip

Status: Accepted (2026-11-11); the acks show a loss before the timeout does, and only the timer's resends back off
([ADR 0059](0059-reliable-loss-from-acks.md)), and only for a silent peer ([ADR 0060](0060-backoff-for-a-silent-peer.md))

## Context

The reliable lane resent an unacked event once 250 ms had passed since its last send, whatever the connection
([ADR 0007](0007-reliable-event-lane.md)). An ack cannot arrive sooner than one round trip, so on a link whose round
trip, with its jitter, comes near 250 ms, the server resends events the client already has. The same happens on a link
whose queue fills: when the whole server changes world, a player gets a burst of bundles, the router in front of a slow
connection queues them, and the acks come back late. Each early resend adds traffic to the queue that delayed the ack.
A test with 30 bots behind one home connection showed it: in one burst-heavy window the server sent 22915 resends, the
bots received every bundle in order and counted 1571 duplicates, and the delivery time of the slowest 1 % of events
grew to 950 ms. A player with a high ping would see the same pattern at a smaller scale, all the time.

## Decision

- **An RTO per connection.** The server estimates each connection's round trip as TCP does (RFC 6298): a smoothed
  round trip and its variation. The RTO is the smoothed round trip plus four times the variation, kept between 250 ms
  and 2 s. Until the first sample, it is 250 ms.
- **The old timeout is the floor.** A link that acks well within 250 ms keeps its earlier behavior: a lost event goes
  out again 250 to 350 ms after its last send.
- **Samples without ambiguity.** The answer to a keepalive gives a sample once a second. An ack gives one when the
  newest event it covers was sent only once. The ack of a resent event is not sampled, since it cannot tell which copy
  it answers (Karn's algorithm). A link slower than the RTO is therefore still measured by its keepalives.
- **Backoff per event.** Each resend of an event doubles the time before its next one, up to 2 s. An event that was
  due but deferred by the resend budget, or one behind a gap that has just been filled, waits only the base RTO.
- **The client keeps a fixed RTO.** The Client → Server stream carries few events, and its RTO stays at 250 ms. The
  client can adopt the same rule when a measured problem calls for it.

The server endpoint is `src/reliable.rs`; the wire format does not change.

## Consequences

- On a slow or congested link the server stops resending what the client already has, and its resends no longer feed
  the queue that delayed the acks.
- On such a link a really lost event waits the longer RTO before its resend. Before, the earlier resend arrived no
  sooner than the round trip allowed either.
- The smoothed round trip no longer counts the wait for a resend under loss. Server rules that scale with the round
  trip, such as how long a hit may take to arrive, follow the measured link instead of growing with its losses.
- A peer that stops acking is resent to less often as its events back off, up to one resend per event every 2 s; the
  15 s stall limit of ADR 0007 still disconnects it.

## Alternatives considered

- **A larger fixed RTO.** It would slow the recovery from loss on every link to serve the slow ones. Rejected.
- **A floor below 250 ms.** Faster recovery on a quick link, but the server checks for resends every 100 ms and a step
  can delay a send by tens of milliseconds, so the gain is small and early resends would come back. Rejected for now.
- **Backoff per connection.** One doubled RTO for the whole lane would also delay the events that the resend budget
  deferred and the events behind a filled gap, which were never lost. Rejected.
- **Sampling resent events from their first send.** The earlier rule. The wait for the resend would raise the RTO,
  which would raise the next wait. Rejected.
