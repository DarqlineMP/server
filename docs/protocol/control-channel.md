# Secure control channel

The control channel is a TLS 1.3 connection over TCP to the port that [`ServerHello`](connection.md#serverhello-0x02)
announces as `control_port`. It carries bounded requests and their replies, such as a password a player types into a
login form or an operator's console line. It carries no game state, chat, files or media. The reasons for its shape are in
[ADR 0062](../adr/0062-secure-control-channel.md).

The channel has a revision of its own, **`VERSION = 1`**, independent of the game protocol's revision. Every
multi-byte value is little-endian.

| Role | Who opens it | Consumer it may ask |
|---|---|---|
| player | a game client, bound to its game connection | [`auth`](#auth-consumer-1) |
| operator | a console client with an operator's token | [`operator`](#operator-consumer-2) |

## Transport

- **TLS 1.3 only.** A client that offers an older version gets a fatal `protocol_version` alert. There is no plain-text
  mode and nothing to fall back to.
- **ALPN `darqlinemp-control`.** A handshake that agrees on another application protocol, or on none, is closed.
- **The certificate is the server identity.** The server presents one self-signed X.509 certificate whose
  subject public key is its Ed25519 [identity key](connection.md#server-identity), the key of the game connection's
  certificate and of the query answers. A client accepts the certificate only if that public key equals the key it already trusts for this
  server, and checks the handshake signature with it. The names and dates in the certificate mean nothing and are not
  checked.
- **No session resumption.** Every connection does the full handshake.
- **The port may be shared.** `control_port` may be the TCP port of the
  [client files](resources.md#resource-client-files). The server tells the two apart by the first byte a connection
  sends: `0x16` starts a TLS handshake, anything else is an HTTP request. A connection that sends nothing for 3 seconds
  is closed.

The **binding** of a connection is 32 bytes of TLS exporter output (RFC 8446 §7.5) with the label
`EXPORTER-DarqlineMP-control` and no context. Both ends derive the same value, and it differs for every connection.

## Frames

After the handshake both sides send frames:

```
[u16 length]      // bytes after this field: 1..2048 from the client, 1..65535 from the server
[u8  type]
[...]             // the frame's fields
```

| Type | Frame | Direction |
|---|---|---|
| `0x01` | [`Open`](#open-0x01) | Client → Server |
| `0x02` | [`Request`](#request-0x02) | Client → Server |
| `0x03` | [`Cancel`](#cancel-0x03) | Client → Server |
| `0x81` | [`OpenOk`](#openok-0x81) | Server → Client |
| `0x82` | [`OpenReject`](#openreject-0x82) | Server → Client |
| `0x83` | [`Reply`](#reply-0x83) | Server → Client |
| `0x84` | [`Closed`](#closed-0x84) | Server → Client |

Decoding is strict: a frame with an unknown type, a wrong length, an unknown enum value or trailing bytes ends the
connection with `Closed` `protocol_error`. So does a second `Open`, a frame before `Open`, and more than 50 frames in
one second.

### Open (0x01)

The first frame of a connection, due within 10 seconds of the handshake.

```
[u16 version]             // the channel revision the client speaks
[u8  role]                // 1 player, 2 operator

role 1, player:
[u32 player_id]           // from ServerHello
[u64 session_token]       // from ServerHello
[u8  proof_len]           // 0 or 64
[u8  proof[proof_len]]    // Ed25519 by the connection's credential key over
                          // "DarqlineMP control\0" ‖ server_key[32] ‖ binding[32]

role 2, operator:
[u8  name_len] [name]     // the operator's name: [a-z0-9_-], 1..32 bytes
[u8  token[32]]           // the operator's token
[u8  session[16]]         // the client's own random id of this console session
```

**Player.** The server finds the game connection that holds `player_id`, a player or one still in
[PreAuth](connection.md#serverhello-0x02), and compares `session_token` with that connection's secret. If the
connection brought a [credential](connection.md#clienthello-0x01) in its `ClientHello`, `proof` must be that
credential's signature over this TLS connection's binding; without a credential, `proof` is not read. A game connection
holds the credential its `ClientHello` proved for that connection ([Handshake](connection.md#handshake)), so a client
that sent one knows the server asks for its proof. `session_token` travels only inside the game connection's
encryption and this channel's, so without a credential the binding is as strong as the game connection. The channel
session is bound to that game connection and ends with it.

**Operator.** The server compares the SHA-256 of `token` with the hash configured for `name`. `session` names one
console session of that operator: a connection that opens with the same value continues it.

One reason covers every refusal of a role, so a refusal tells nothing about which part was wrong.

### OpenOk (0x81)

```
[u16 version]              // the channel revision, the same as in Open
[u32 last_request_id]      // the highest request id this channel session has seen; 0 for a new session
[u8  max_in_flight]        // requests that may wait for their replies at once: 4
[u16 request_timeout_secs] // the server answers every request within this: 30
```

### OpenReject (0x82)

```
[u8  reason]   // 1 version, 2 refused, 3 busy
[u16 version]  // the channel revision the server speaks
```

The server closes the connection after it. `busy` means too many console sessions of the operator are connected, or 5
opens from the address for the same player id, or 5 console opens from it, were refused within a minute: until that
minute is over every such `Open` is answered `busy` without being read, except a player `Open` that carries that
player's current session secret: only its player knows it, so the refusals of others behind the same address, or of
someone guessing, never keep a player out of their own channel. An address has at most 4 player ids counted apart, and
its further ids count together, so one address cannot fill the count. The server counts the refused opens of 4096 such pairs at
once; those of further pairs are refused but not counted. A refused open is logged with its address, within the log budget of
that address, and so is every console session that opens.

### Request (0x02)

```
[u32 request_id]        // above every earlier request id of this channel session
[u8  consumer]          // 1 auth, 2 operator; 3 is retired and answered `unsupported`
[u8  consumer_version]  // the revision of that consumer's schema
[...]                   // the consumer's request body
```

### Reply (0x83)

```
[u32 request_id]
[u8  status]
[...]          // the consumer's reply body when status is 0, else nothing
```

| Status | Name | Meaning |
|---|---|---|
| 0 | `done` | The consumer answered; its body follows. |
| 1 | `unsupported` | No such consumer or consumer version. |
| 2 | `forbidden` | The role may not ask this consumer, or the operator may not run this command. |
| 3 | `busy` | `max_in_flight` requests are already waiting. |
| 4 | `rate_limited` | Over the request budget. |
| 5 | `timeout` | The consumer did not answer within `request_timeout_secs`. |
| 6 | `cancelled` | The client cancelled the request. |
| 7 | `stale` | The id is not above the session's last one and no reply is stored for it. |
| 8 | `unavailable` | The consumer is not running. |
| 9 | `malformed` | The body does not follow the consumer's schema. |

Every request gets exactly one reply. Whatever its status, the reply is the final answer to that `request_id`: to try
again, the client sends a new request with a new id.

### Cancel (0x03)

```
[u32 request_id]
```

Ends a request that is still waiting: it is answered `cancelled`, and a later answer from the consumer is dropped. A
`Cancel` of any other id does nothing. What the consumer already did stays done.

### Closed (0x84)

```
[u8 reason]
```

The last frame before the server closes the connection.

| Reason | Name | Meaning |
|---|---|---|
| 1 | `session_ended` | The game connection the channel was bound to has ended. |
| 2 | `replaced` | Another connection opened the same channel session. |
| 3 | `idle` | An operator's connection asked nothing for 15 minutes. |
| 4 | `protocol_error` | The peer broke the framing rules above. |
| 5 | `shutdown` | The server is stopping. |
| 6 | `overloaded` | The peer did not read its replies. |

The frame is sent on a best-effort basis: a peer that is still writing may see the connection reset instead.

## Channel sessions and repeated requests

A **channel session** holds the request ids and replies of one binding, and it outlives its TCP connection:

- a player's session belongs to its game connection. The client may reconnect and send `Open` again at any time while
  that game connection lives; the newer connection replaces the older one, which gets `Closed` `replaced`;
- an operator's session is named by `session` in `Open`. It is kept for 60 seconds after its connection closes. An
  operator holds at most 4 sessions; a new one displaces the session that has been without a connection longest, or is
  refused as `busy` when all 4 are connected.

A session keeps its last 8 replies. A `Request` whose id:

- is waiting for its reply: is dropped, the reply will come;
- has a stored reply: gets that reply again, and the consumer is not asked a second time;
- is otherwise not above the session's last id: is answered `stale`.

So after a lost connection the client reopens the channel and resends the unanswered request with the same id: the
request runs once. It resends several unanswered requests in the order of their ids: one that never reached the server
and is sent after a higher id is answered `stale`.

A request waits at most 30 seconds. A consumer's answer that arrives later, or after a `Cancel`, is dropped.

## Limits

| Limit | Value |
|---|---|
| Connections at once | 1100, and 8 from one address (an IPv6 /64 is one address; the server's own machine has no per-address limit) |
| New connections from one address | 20 at once, then 1 per second; a connection past that is closed before the TLS handshake |
| TLS handshake, then `Open` | 10 seconds each |
| Frames from one connection | 50 per second |
| Requests waiting in one session | 4 |
| Player requests | 5 at once, then 1 every 2 seconds |
| Player requests before login | 20 per game connection in total; 10 if the connection brought no credential |
| Operator requests | 20 at once, then 10 per second |
| Refused opens | 5 per address and player id, or per address for the console, per minute |

A connection whose peer takes no frame for 10 seconds, or lets 32 frames queue up, is closed.

## Auth consumer (1)

Consumer version 1. Only a player channel may ask it. Requests go to the server's
[auth resource](../scripting/events.md#secure-requests) and to nobody else; without a configured auth resource, or
while it is not running or has no handler, the reply is `unavailable`.

Request body:

```
[u32 view_id]                  // the open view whose page asks (ViewOpen.view_id); the client fills it in, not the page
[u8  action_len] [action]      // what the page asks for: [a-z0-9_], 1..32 bytes
[u8  field_count]              // 0..4
field_count × { [u16 len] [bytes] }   // UTF-8, 0..256 bytes each
```

Reply body (status `done`):

```
[u8  ok]                       // 1: the resource took the request; 0: it refused
[u8  field_count]              // 0..8
field_count × { [u16 len] [bytes] }   // UTF-8, 0..512 bytes each
```

`view_id` must name the view that is open on this game connection, and the auth resource must own it; otherwise the
reply is `forbidden`. A page of any other resource therefore cannot reach the auth resource, whatever it sends.

The meaning of the action and of the fields is the auth resource's. The server does not log field contents.

## Operator consumer (2)

Consumer version 1. Only an operator channel may ask it.

Request body:

```
[u16 len] [line]    // one console line: UTF-8, 1..1024 bytes, no control characters
```

Reply body (status `done`):

```
[u8  outcome]       // 0 success, 1 unknown command, 2 wrong arguments, 3 refused by the server
[u8  truncated]     // 1: the console's answer was longer and `text` is its beginning
[u16 len] [text]    // the console's answer: UTF-8, 0..60000 bytes
```

The line runs on the server's [console](../server/README.md#console) exactly as a line typed there, and `text` is what
the console answers. The rights of the operator's roles must allow the line's command and subcommand
([Roles and rights](../server/roles.md#rights)); otherwise the reply is `forbidden` and nothing runs. Every line, run or refused, leaves a line in the server log
([Remote console](../server/remote-console.md#audit)).
