# The server learns of a lost event from the acks, not only from its timeout

Status: Accepted (2026-11-11); the timer's resends back off only while the peer is silent
([ADR 0060](0060-backoff-for-a-silent-peer.md))

## Context

[ADR 0058](0058-adaptive-reliable-rto.md) made the server's retransmission timeout follow each connection's round trip.
On a link with a 360 ms round trip and 5 % loss, it cut the resends from 512696 to 107459 in ten minutes of world
changes, but the slowest 1 % of events took 3.3 s to arrive instead of 1.0 s. The fixed 250 ms timeout had resent
everything every quarter of a second: almost all of it was waste, but it also repaired a real loss early. With a timeout
near a second, and doubled for each further loss, a lost event now waited much longer. The reliable lane is Go-Back-N
([ADR 0007](0007-reliable-event-lane.md)): the receiver drops everything after a gap, so those events waited a full
timeout more after the gap was filled.

The acks already say more than the timer does. The receiver answers every reliable datagram with its cumulative ack, so
an ack that does not move the queue means a datagram arrived past a gap, or a duplicate did.

## Decision

- **Fast retransmit.** Two acks in a row that leave the oldest unacked event pending mark it lost, and the server's next
  resend check, at most 100 ms later, sends it again without waiting for the timeout. One event is marked this way at
  most once per round trip, so the acks of the datagrams still in flight do not trigger a second copy.
- **Go back after a filled gap.** When an ack covers an event that was resent, the receiver had dropped every later
  event that reached it before the resend did. The events the server sent before that resend are marked lost and go
  out at the next check; the events sent after it are already on their way.
- **The timer stays the last resort.** A loss the acks cannot show, such as the newest event or an ack lost on the way,
  is resent after the timeout of ADR 0058. Only the timer's resends double the wait.

The server endpoint is `src/reliable.rs`; the wire format and the client do not change.

## Consequences

- A loss is repaired about one round trip after it happened rather than one timeout after the send, and no copy goes
  out while the acks show the event arrived.
- A duplicate datagram on the link produces an ack that moves nothing; one alone does not resend anything.
- The resends of a lost event no longer back off, as long as the acks keep showing the loss; a peer that stops acking
  gives no such acks and is left to the timer.

## Alternatives considered

- **Back to a fixed 250 ms timeout.** Fast repair on lossy links, but every bundle resent once or more on a link with a
  round trip above 250 ms. Rejected.
- **Selective acks.** They would name exactly what is missing, but change the wire format and both endpoints, and
  Go-Back-N with these two rules already repairs a loss in about one round trip. Rejected for now.
- **Three duplicate acks, as in TCP.** A world change sends a client only a few bundles at once, so a third datagram
  past a gap often never comes. Rejected.
