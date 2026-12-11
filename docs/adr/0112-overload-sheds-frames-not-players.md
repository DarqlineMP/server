# The server packs frames, seals off its loop and, under overload, sheds frames rather than players

Status: Accepted (2026-12-08); revised 2026-12-11: frames share datagrams, and sender threads seal and send.

## Context

The server loop runs on one thread, and most of its time went to outgoing datagrams: each one was sealed and handed to
the socket on its own, 3.9 to 7.5 µs per datagram measured over the whole loop, while the machine's other cores were
idle. With 1000 players and 20 of them visible to each, the players' frames alone come to more than 250 000 datagrams a
second, more than one core sent in any measured profile, and each datagram adds 53 bytes on the wire (25 of the
connection's protection and 28 of IP and UDP) to a frame of 137 to 179 bytes.

Once the loop could not keep up, the server did not slow down gracefully; it fell apart:

1. The queue between the socket's reader and the loop filled up and dropped packets regardless of their type. The
   acknowledgements of the reliable lane were lost together with movement frames.
2. Both ends resent what had not been acknowledged, so there was even more traffic in both directions.
3. A connection's reliable queue reached its limit, or nothing on it was acknowledged for 15 seconds, and the server
   disconnected the player ([ADR 0007](0007-reliable-event-lane.md)), although the player's client had done nothing
   wrong: its acknowledgements were waiting, or had been dropped, inside the server.
4. The disconnected players came back all at once, and every join cost a streaming pass and a player list row for
   everyone already online.

After a restart under 500 players, every client connected again within seconds, the server disconnected more than a
hundred players, and thousands of joins failed; the same 500 players joining in steps held without a single loss.

Frames are the part of the traffic that can be delayed and thinned without harm. A frame is latest-wins state: the next
frame of the same player or vehicle replaces it, and a viewer that misses one sees the next. Reliable events,
acknowledgements and joins are different: losing them costs a connection or a stuck game state.

## Decision

### Incoming packets

- **Each connection has its own queue, and the loop serves them in turn.** The reading thread decodes every packet and
  puts it in its connection's queue, in arrival order; on Linux one `recvmmsg` call takes up to 32 waiting datagrams.
  The loop takes the connections round robin and handles everything one connection has waiting before it moves on, so a
  busy connection cannot hold up the others, and the packets of one connection are never reordered.
- **The queue keeps the newest movement, not a backlog.** A frame (`PlayerSync`, `VehicleFrame`, `EditCamera`) takes
  out the waiting frame of the same subject and goes to the end of the queue; a frame older than the waiting one is
  dropped instead. Acknowledgements (`ClientAck`) that come one after another merge into the newest one, which keeps the
  count of repeated values, so repeats still trigger the fast resend of [ADR 0007](0007-reliable-event-lane.md); the
  loop handles no more repeats of one value than that rule counts.
- **Reliable events have a share of their own.** Reliable events, acknowledgements, keepalive answers and the end of a
  connection never take the place of frames or of other unreliable packets, and are never dropped for them: one
  connection may have 64 of them waiting and all connections 16384. Other unreliable packets keep their shares of 64 per
  connection and 4096 in all, and a connection has frames of at most 8 subjects waiting. What the queue drops is
  counted in the performance report.
- **A hello of another protocol revision is closed at once,** before it waits for its turn, so a client never reads a
  waiting notice it cannot understand.

### Outgoing datagrams

- **Sender threads seal and send.** The loop hands every datagram it sends, unencrypted, to a sender thread. A server
  runs one sender for each core it may use beyond two (one for the loop and one for the reading thread): at least one
  and at most four. Each connection belongs to one sender, chosen from its address. The sender seals with the
  connection's key and sends in batches. A sender holds at most 4096 hand-offs of the loop; past them the loop waits
  for it, so a sender that cannot keep up slows the loop down instead of holding ever more datagrams.
- **A connection's datagrams keep their order.** A sender sends a connection's datagrams in the order the loop handed
  them over. A close leaves after everything handed over for that connection before, and a closed connection's address
  is released through its sender after them, so a new connection from that address never receives a datagram of the
  old session. Datagrams of different connections have no order between them.
- **The connection table's lock is off the hot path.** A sender keeps the connections whose hello the loop answered and
  takes the table's lock only to answer a hello, to close a connection, and to release the address of a connection the
  client closed. The reading thread, the voice relay and each sender count their own traffic.
- **Frames wait for a flush every 10 ms.** The loop keeps the frames each step relays and hands them to the senders
  every 10 ms; every other packet leaves at the end of the step that made it. At the flush a sender packs the frames for
  one connection into one datagram, as many as fit, oldest first, in a `packets` frame of the connection
  ([ADR 0066](0066-encrypted-game-connection.md)): two or more game packets, each after its length, at most 1175 bytes
  in all. A frame that travels alone goes in a packet frame. Only the server packs packets; the client takes them in
  order as if each had come alone, and the server drops a `packets` frame from a client.
- **The frames that do not fit wait for the next flush.** They go first at the next flush, ahead of the frames relayed
  since. A newer frame of the same player or vehicle takes the place of a waiting one, so a connection never has more
  frames waiting than subjects it is shown. A sender holds one flush at most: while it has not started on its last
  flush, the loop keeps the frames for the next one. The frames waiting for a connection that closed are dropped.
- **Reliable packets come first on the wire.** At a flush, frames go after everything handed over before it, and only
  as many datagrams of frames as fit in the socket's send buffer beyond a quarter of it, which stays free for the
  reliable packets of the next steps. The senders share that room: each uses at most its share of the room free at that
  moment, less the room other senders took for frames they have not sent yet. Frames beyond the room are not sealed at
  all and are counted. Where the send buffer cannot be measured, every frame goes.

### Overload

- **The load is the busier of the loop and the busiest sender.** Each is the share of wall time its work took,
  smoothed over about half a second. A flush counts as a step of the loop.
- **Joins wait in line.** Every 100 ms the loop lets in up to 10 joins at a load of half or less, fewer as the load
  approaches 85 %, one at 85 % and above, and one every half second once frames are already thinned as far as they go.
  The line is first come, first served. While a join waits, its client keeps sending its `ClientHello` every 500 ms and
  the server answers each one with [`JoinQueued`](../protocol/connection.md#joinqueued-0xc5), which tells how many joins
  are ahead of it at most. A join whose client stops asking for 10 seconds leaves the line, and its connection is closed
  with `busy`. A waiting join keeps its place in the connection table, so one address can hold no more of the line
  than its connection limit and its handshake rate allow.
- **Each viewer gets fewer frames.** When the load stays above 85 %, the server raises the frame share one step every
  300 ms, up to 16: each viewer then gets one in so many frames of each player and vehicle. The frames that go are
  different for each viewer and chosen by a counter of the server's and a secret phase of each viewer, so all viewers
  still see everyone move, and no client can choose or tell which of its frames another viewer misses. A frame that
  carries something a viewer replays once (a key change, a weapon switch, a reload, a pause, a respawn) goes to every
  viewer. The share comes down one step at a time, at most every 2 seconds, and only when the load leaves room for the
  frames it brings back. Frames by distance and view are paced on top of this
  ([ADR 0035](0035-player-streaming-by-world-scope.md)).
- **The server's own backlog disconnects nobody.** A connection whose packets are waiting in the server's queue is not
  timed out, and its reliable lane is not stuck: the waiting packets may hold its acknowledgements. Both 15-second rules
  of [Disconnect](../protocol/connection.md#disconnect) apply once nothing of the connection is waiting. A lane that has
  moved nothing for 30 seconds is stuck even while packets of its connection wait: the server's own backlog is one pass
  over the connections, far shorter, so only a client that keeps its queue full without acknowledging anything gets
  there.

## Consequences

- The loop's time no longer grows with the number of datagrams it sends; the cores it does not use seal and send. A
  datagram leaves slightly later than the step that sent it, and the performance report's `send` line gives the number
  of senders, the busiest one's share of time and how long datagrams waited for their sender.
- A connection gets at most one datagram of frames per flush, 100 a second and at most 117.5 KB of frames a second, and
  the 53 bytes of overhead are shared by the frames of a datagram. A client shown more frames than that gets each
  subject's frames less often. A frame waits up to 10 ms longer, 5 ms on average, and a later packet such as a shot can
  arrive before a frame relayed earlier: receivers order frames by their `seq`, and a shot carries its own weapon and
  ray.
- On an overloaded server, remote players and vehicles move in coarser steps, while reliable events still arrive and
  nobody is disconnected for the server's own delay. Key changes in frames that are replaced or thinned are missed, as
  when a datagram is lost on the way. A join to a busy server takes longer, and the launcher shows the place in line.
- With several senders, the frames of one sender can be shed while another still has room. Shedding happens only when
  the send buffer is nearly full, and the addresses spread the connections evenly.
- When the server stops, the senders send the closes after everything handed over before, and the stop waits at most
  2 seconds for them. If a sender stops, the reading thread stops too, and the server stops.

## Alternatives considered

- **Priorities by packet type in one shared queue.** Acknowledgements would go first, but a backlog of frames would
  still grow without bound and delay everything else. Replacing waiting frames is what bounds the backlog. Rejected.
- **Refusing joins over the pace with "busy, try again in N seconds".** Every retry would be a new handshake, with two
  key agreements and a signature, and the order of the joins would be random. Rejected.
- **Dropping frames only when the socket refuses them.** The loop would still spend its time sealing frames that never
  leave, and the refusals would hit reliable packets as well. Rejected.
- **Packing frames per step, or in a game packet like the reliable bundle.** A step relays one subject's frame to its
  viewers, so each viewer would still get a datagram per frame; a container packet would make every client decode it
  in its packet layer, while the connection already names what a datagram carries. Rejected.
- **As many datagrams per flush as the frames need.** The number of datagrams would again grow with the frames.
  Rejected.
- **Packing reliable packets too.** Acknowledgements and answers would wait for the flush for no gain: they already
  share datagrams within a step. Rejected.
- **A longer flush interval.** Every frame would wait longer; 10 ms stays well under the interval between two frames of
  the fastest sender, a driver at about 30 frames a second. Rejected.
- **One sender thread, or a pool of threads over one shared queue.** One sender runs into the same limit of one core;
  a pool keeps no order for a connection unless each connection is locked while one thread sends for it. Rejected.
- **Sealing in the loop and only sending on another thread.** Sealing is a large part of the work even with AES-GCM.
  Rejected.
- **A socket for each sender (`SO_REUSEPORT`).** The kernel would also spread incoming datagrams over the sockets, so
  every socket would need its own reader and the handshake state would be split. Rejected for now.
