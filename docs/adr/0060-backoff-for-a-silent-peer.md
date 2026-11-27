# A resend backs off only while the peer is silent

Status: Accepted (2026-11-11)

## Context

[ADR 0058](0058-adaptive-reliable-rto.md) doubled the wait before each further resend of an event by the timer, up to
2 s. With the losses the acks reveal resent at once ([ADR 0059](0059-reliable-loss-from-acks.md)), the timer is left
with the losses the acks cannot show: the last bundle of a burst, or the ack of it. On a link with a 360 ms round trip
and 5 % loss, an event lost twice that way waited the timeout, then twice the timeout: the slowest 1 % of events took
1.9 s to arrive, against 1.0 s with the fixed 250 ms timeout of before.

Backing off is meant for a link that is down or overloaded. A client that keeps sending frames and answering keepalives
is neither: it lost a datagram, and waiting longer only delays the repair.

## Decision

The wait doubles only for a peer the server has heard nothing from since the event's last send. Any packet the session
accepts from it counts: a frame, an ack, a keepalive answer. A peer heard from waits the plain RTO of ADR 0058 for
every resend.

The server endpoint is `src/reliable.rs`; the wire format and the client do not change.

## Consequences

- A live client on a lossy link gets each lost event again one RTO after the previous copy, however many copies were
  lost.
- A client that stops sending everything is still resent to less and less often, until the timeout or the 15 s stall
  limit of [ADR 0007](0007-reliable-event-lane.md) removes it.

## Alternatives considered

- **No backoff at all.** A dead peer would get one resend per event every RTO until it is removed. Rejected.
- **A cap of one doubling.** It halves the delay of a second loss on a live link but keeps it, and still resends often
  to a dead one. Rejected.
