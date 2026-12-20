# Connection

How a client opens the game connection, authenticates the server and gets a session; the server query a launcher sends
before connecting; player ids, the player limit and every way a session ends; and the keepalive, acknowledgement, kick
and web auth packets.

## Transport

The game connection is an encrypted UDP protocol on the game's UDP port
([ADR 0066](../adr/0066-encrypted-game-connection.md)). A datagram in either direction carries at most 1200 bytes of
UDP payload and has no field in the clear: to anyone without the server's [identity key](#server-identity) it is random
bytes. Known-answer vectors of a handshake and of session datagrams both ways, with every random input fixed:
[`game_connection.txt`](../fixtures/protocol/game_connection.txt).

### Handshake datagrams

Until the handshake completes, every datagram is sealed with XChaCha20-Poly1305 under a key that anyone who knows the
server's public identity key can derive:

```
key      = BLAKE2s-256("DarqlineMP game mask\0" (21 bytes) ‖ identity_key)
datagram = nonce (24 random bytes) ‖ XChaCha20-Poly1305(key, nonce, no AAD, kind (u8) ‖ body ‖ zero padding)
```

A receiver ignores a datagram that does not open, and it ignores the padding.

| Kind | Name | Direction | Body | Datagram length |
|---|---|---|---|---|
| 1 | cookie request | C → S | nonce (16 random bytes) | 96..=192, random |
| 2 | cookie | S → C | the request's nonce (16) ‖ cookie (16) | 73..=the request's length, random |
| 3 | init | C → S | cookie (16) ‖ Noise message 1 (32) | 256..=384, random |
| 4 | response | S → C | Noise message 2 (112) ‖ signature (64) | 217..=the init's length, random |

The server ignores a cookie request shorter than 73 bytes and an init shorter than 217: no answer is longer than the
datagram it answers.

- **The cookie** proves the client's address before the server does any key work. It is the first 16 bytes of
  HMAC-SHA256 over the client's IP address octets and its port (big-endian) under a random server secret. The server
  replaces the secret every 60 s and still accepts the previous one, so a cookie holds for 60 to 120 s after the server gave it, even across a quiet period. A cookie
  request leaves no state on the server.
- **The handshake** is the Noise pattern `Noise_NN_25519_AESGCM_BLAKE2s` with the prologue
  `"DarqlineMP game\0"` (16 bytes) ‖ `identity_key`. Message 1 is the client's ephemeral key with an empty payload.
  Message 2 is the server's ephemeral key and an encrypted payload of two 32-byte mask keys chosen at random per
  connection: the client's, then the server's (see [Session datagrams](#session-datagrams)).
- **The signature** is the server's Ed25519 signature by its identity key over
  `"DarqlineMP game handshake\0"` (26 bytes) ‖ `h`, where `h` is the Noise handshake hash after message 2. The client
  checks it against the key it pinned for this server and sends nothing more when it fails. A server that holds
  another key cannot open the client's datagrams and stays silent; the client then sends a
  [server query](#server-query) to tell a changed key from a server that is down.
- **The binding** of a connection is `h`. Both ends have the same value, and it differs for every connection. The
  proofs of [`ClientHello`](#clienthello-0x01) sign it.
- **Resends.** A client sends its cookie request or its init again every 500 ms until it gets the answer. The server
  answers an init it already answered (the same message 1 from the same address) with the same response, until the
  connection's hello arrives: at most every 250 ms, and only to a datagram at least as long as the response. A client
  that gets an answer it cannot read, or one with a wrong signature, starts over with a new cookie request. When no
  valid answer came before its deadline, it reports a changed key only if a fresh query answer, signed over its own
  nonce, names another key.

### Session datagrams

After the handshake, each direction encrypts with its Noise transport key and numbers its datagrams from 0:

```
datagram = masked packet number (8) ‖ AES-256-GCM(transport key, n, no AAD, frame (u8) ‖ payload)
mask     = the first 8 bytes of AES-256(sender's mask key, sample)
sample   = the first 16 bytes after the packet number: the encrypted frame, then its tag for a frame under 16 bytes
masked   = n (u64, big-endian) XOR mask
```

The AEAD nonce is the packet number `n`, encoded as Noise encodes AESGCM nonces (32 zero bits, then `n` big-endian).
The mask is one AES block in ECB, as QUIC's header protection
([RFC 9001 §5.4.3](https://www.rfc-editor.org/rfc/rfc9001.html#section-5.4.3)). A receiver unmasks the number and
accepts a datagram only if it authenticates and its number is new: above the highest number it accepted, or one it
has not accepted among the 1024 numbers up to that one. A modified, replayed or very late datagram is dropped without a
word.

A key seals at most 2^28 datagrams, the bound of AES-GCM for packets of at most 2^11 bytes
([RFC 9001 Appendix B.1.1](https://www.rfc-editor.org/rfc/rfc9001.html#appendix-B.1.1)); every seal counts, also of a
datagram the socket did not send. An end that has sealed 2^28 − 2^16 datagrams closes the connection with
[`key_limit`](#close), and seals nothing past 2^28. The rest is room for the close and its repeats.

A session datagram costs 25 bytes: the packet number, the frame byte and the tag. A game packet is therefore at most
1175 bytes, and a packet frame carries one packet or one [reliable bundle](README.md#reliable-bundle). Nothing resends a
datagram: the [reliable event lane](README.md#reliable-event-lane) resends its own events.

| Frame | Name | Payload |
|---|---|---|
| 0 | hello | [`ClientHello`](#clienthello-0x01) from the client, [`ServerHello`](#serverhello-0x02) from the server |
| 1 | packet | One game packet or one reliable bundle |
| 2 | close | The close code (u8), then the reason |
| 3 | voice | One [voice](voice.md#voice-frames) envelope: `ClientVoice` from the client, `ServerVoice` from the server |
| 4 | packets | Two or more game packets, from the server only (below) |

- **Packets.** The server relays the frames of players and vehicles ([`RemotePlayerSync`](player.md#remoteplayersync-0x04),
  [`RemoteVehicleFrame`](vehicles.md#remotevehicleframe-0x3b)) at a flush every 10 ms, in one datagram per connection
  ([ADR 0112](../adr/0112-overload-sheds-frames-not-players.md)): as many frames as fit, oldest first. A packets frame carries two
  or more game packets of up to 1175 bytes in all, each after its length; a frame that travels alone goes in a packet
  frame. The client takes them in order, as if each came in a datagram of its own, and drops a packets frame that does
  not split into two or more packets this way. The server drops a packets frame from a client.

  ```
  payload = count × { [u16 len] [len bytes: one game packet] }    // count >= 2, len >= 1
  ```

  The frames that do not fit wait for the next flush, ahead of newer ones, and a newer frame of the same player or
  vehicle takes the place of a waiting one: a recipient shown more than 117.5 KB of frames a second gets each subject's
  frames less often. Frames go after everything sent before the flush. The other packets leave at the end of the server
  step that made them, so a packet sent after a frame may arrive before it.

- **The hello.** The client sends `ClientHello` as its first frame and again every 500 ms until the server answers. A
  hello of another `protocol_version`, or a hello frame without a `ClientHello`, closes the connection at once with code
  `version` or `protocol_error`. The server puts the first copy of any other hello in the [join line](#the-join-line)
  and answers each repeated copy with [`JoinQueued`](#joinqueued-0xc5) while the join waits there, at most every 250 ms.
  Once the session has answered, the server answers a repeated hello with the same `ServerHello`, at most every 250 ms,
  until the first packet or voice frame of the client.
- **The address.** The server names a connection by its remote address and holds at most one connection per address.
  While the connection waits for its hello, the address may start over: a cookie request is answered, and a new
  handshake replaces the connection. Past the hello, a handshake from the address gets no answer until the connection
  is gone: closed, its close lingered, and its session ended.
- **Limits.** The server holds at most 1100 connections, handshaking and closing ones included, and from one IPv4
  address or IPv6 /64 at most `max_connections_per_ip` + 4 (loopback is not limited unless `limit_local_connections` is set; see [Configuration](../server/configuration.md)). When the table is full, a new
  handshake takes the place of the oldest connection still waiting for its hello; with none to replace, or past the
  per-address limit, it gets no answer. One address that proved itself with a valid cookie may make the server complete 10 handshakes at
  once, then twice `connection_attempts_per_minute` per minute; addresses that find no room among the 4096 the server
  tracks share one budget 16 times as large. The server answers 16 cookie requests at once and then 4 per second from
  one address or IPv6 /64, and at most 5000 per second from all addresses together. The per-address share also bounds
  what a spoofed sender can reflect at another address; addresses share it by a keyed hash, so its memory is fixed.
  Loopback has no share of its own.
- **A connection's share.** The packets of each connection wait for the server in a queue of their own and in the
  order they came; the server takes the connections in turn ([ADR 0112](../adr/0112-overload-sheds-frames-not-players.md)).
  A frame (`PlayerSync`, `VehicleFrame`, `EditCamera`) replaces the waiting frame of the same player, vehicle or camera
  and takes its place at the end, unless its `seq` is older than that frame's: then it is dropped. A `ClientAck` right
  after another one merges into it, so under load the server handles fewer and newer frames instead of falling behind.
  Reliable packets, `ClientAck`, `ClientPong` and the connection's close are never dropped for other packets: at most 64
  of them of one connection, and 16384 of all connections, wait at a time. Of the other unreliable packets, at most 64
  of one connection and 4096 of all connections wait, and frames of at most 8 subjects of one connection. Past these
  shares the server drops a packet, as a congested link would. Hellos wait in a line of their own, so packets never hold
  up a new connection.
- **Timeouts.** `ClientHello` arrives within 3 s of the handshake, or the server forgets the connection. The server
  answers it within 10 s of the client's last copy, or closes the connection with `busy`: a join that waits in line
  keeps its place as long as its client keeps sending the hello. A session ends after 15 s without a game packet
  ([Disconnect](#disconnect)).

There is no plain mode. Anything on the game port that is neither a datagram of this protocol nor a
[server query](#server-query) gets no answer: a `ClientHello` of an older revision sent as a plain UDP datagram times
out.

### The join line

The server lets new connections in at a pace its load allows, first come, first served
([ADR 0112](../adr/0112-overload-sheds-frames-not-players.md)). Every 100 ms it takes up to 10 hellos from the line
while its loop and its busiest sender thread are busy half the time or less, fewer as the load approaches 85 %, one
at 85 % and above, and one every 500 ms once it sheds frames as far as it can. A hello it takes goes through the checks of
[ConnectReject](#connectreject-0x76) and gets `ServerHello` or a close, as without a line. A hello that waits gets
`JoinQueued` for each repeated copy; a join whose client stops sending the hello for 10 s leaves the line, and its
connection is closed with `busy`.

### Close

A close frame ends the connection. The client sends up to three copies of its close at once and answers nothing after
it. For 2 s after the server closes a connection, it answers every datagram of that connection it accepts, except a
close, with its close again; a server that is stopping does not wait out those 2 s. A connection the client closes
before its hello holds its place for those 2 s too. The code says why:

| Code | Name | Who | Meaning |
|---|---|---|---|
| 0 | `bye` | client | The player left. The server ends the session at once. |
| 1 | `refused` | server | The connection got no slot; the reason is the [`ConnectReject`](#connectreject-0x76). |
| 2 | `kicked` | server | A kick; the reason is the [`KickNotify`](#kicknotify-0x14). |
| 3 | `ended` | server | The session ended without a word: a timeout, a reliable lane that stopped moving, or a [rejoin](#rejoin) of the same device. |
| 4 | `shutdown` | server | The server is stopping. |
| 5 | `version` | server | `ClientHello` names another `protocol_version`. |
| 6 | `protocol_error` | server | The hello frame did not carry a `ClientHello`. |
| 7 | `busy` | server | Over the connection attempt limit, or the server could not answer in time. |
| 8 | `key_limit` | both | The closing end sealed 2^28 − 2^16 datagrams under its key ([Session datagrams](#session-datagrams)). The client connects again. |

## Handshake

```
Client                                 Server
  |  -- cookie request -->               |
  |  <-- cookie --                       |   (the address is proven)
  |  -- init -->                         |   Noise NN message 1
  |  <-- response --                     |   Noise NN message 2 + the identity key's signature
  |  -- ClientHello (hello, 195B) -->    |   (protocol_version, player name, password proof, credential)
  |  <-- ServerHello (hello, 59B) --     |   (player_id, session_token, player_token, world baseline, ports, PreAuth)
  |  -- RequestSpawn (packet) -->        |   (repeated on a timer until granted)
  |  <-- SpawnPlayer (packet) --         |   (spawn point + heading + area + skin + variant)
```

Instead of `ServerHello` the server may close the connection with code `refused` and a `ConnectReject` as the reason: no
slot was allocated, and the client shows the reason. Server packets of the same step may overtake `ServerHello`; the
client may keep them for after it or drop them, and the reliable ones are resent.

**The version is negotiated here only.** A `ClientHello` whose `protocol_version` differs from the server's
`PROTOCOL_VERSION` gets no `ServerHello`: the server closes the connection with code `version` (fail-closed). The client
also checks the version in `ServerHello`. Packets after the handshake carry no version byte.

### Server identity

The server's Ed25519 key lives in the file `server_identity.key` next to `resources/` (a 32-byte seed). The server
creates it on first start with permissions `600` and never replaces a key already written: servers started at once on
one directory end up with one key. A corrupt or unreadable file, a symbolic link in place of the file, and on Unix a file
owned by another user or accessible to group or others stop the start.

The key signs the game connection's handshake and the [server query](#server-query) answers, and it is the certificate
of the [secure control channel](control-channel.md). A client whose server does not
prove the key the launcher expects for this server does not join (`identity_changed`).

**Credential** ([ADR 0053](../adr/0053-server-scoped-credential-proof.md)). `ClientHello` may carry the player's
server-scoped credential: `credential_key` is an Ed25519 public key the launcher keeps for this server only, and
`credential_proof` is its signature over

```
"DarqlineMP credential\0" (22 bytes) ‖ server_key ‖ binding
```

An all-zero key means no credential, and the proof is not read. A key that is not a valid curve point, or a weak one,
fails verification (strict Ed25519 verification). The server checks the credential after the password, the name, the
connection limits and the attempt limit; a proof that does not verify for the server's own key and this connection's
binding gets `ConnectReject` `invalid_credential`, or `name_taken` when its key is that of the [rejoin](#rejoin) it
claims to be. A proof made for one connection is worth nothing on another, so a captured `ClientHello` opens nothing.
The [secure control channel](control-channel.md#open-0x01) asks for a proof of the credential the connection holds.

Only the auth resource sees the credential: an opaque id, the hex SHA-256 of the key, the same for this computer on this
server. Neither the name, the IP nor the credential is an account. The core uses the credential for one thing of its
own: it lets a [rejoin](#rejoin) of the same device take its name back.

**Server password.** A server with a password (config `password`, console `password set` / `password clear`, Lua
`dlmp.set_server_password`; empty means no password) admits a new connection only if `ClientHello.password_proof` is

```
HMAC-SHA256(K, "DarqlineMP password\0" (20 bytes) ‖ server_key ‖ binding)
K = PBKDF2-HMAC-SHA256(password as UTF-8, salt = "DarqlineMP password\0" ‖ server_key, 600 000 iterations, 32 bytes)
```

- The server derives `K` once per password. The password never crosses the network.
- The proof is bound to the connection (its binding) and the server (its key): it is useless on another connection or
  at another server with the same password. Nobody on the path sees it, so nobody can guess the password offline from
  captured traffic.
- The password is 1..=64 bytes of UTF-8 without control characters.
- The check comes after the ban and before the name; the proof is compared in constant time. A wrong or missing
  (all-zero) proof gets `ConnectReject` `wrong_password`.
- Wrong passwords from one IP: 5 at once, then 1 per 30 s; every connection with a wrong proof counts. Past the limit the
  password is not checked and the answer is `password_attempts` with the wait in `ban_seconds`. Addresses that found no
  room in the limit table (4096 entries) share one bucket: 5 at once and 1 per second for all of them together. Loopback
  is not limited, like every other per-IP limit, unless `limit_local_connections` is set.
- Changing the password does not affect connected players.

Example: [`client_hello.bin`](../fixtures/protocol/client_hello.bin) carries the proof of the password `пароль` for the
key with seed `0x42`×32 and the binding `0x5A`×32.

**session_token** is a 64-bit secret from the OS CSPRNG, never zero, that only `ServerHello` carries. The
[secure control channel](control-channel.md#open-0x01) presents it to bind itself to this game connection. No game
packet carries it: the connection authenticates every packet, and the server identifies the sender by its connection.

**player_token** is the public generation of a connection: a u32 that grows by one and is unique for the lifetime of the
server process. Server → Client packets carry it so that a packet about the previous owner of a reused `player_id` is
discarded; a client learns its own generation from `ServerHello`. In Client → Server packets it appears only as the name
of another player (`attacker_token`, `target_token`, the `hit` target) and authenticates nothing.

## Server query

A request for server information before connecting: name, players, revision, the fields the server list shows and proof
of the server identity. The
launcher uses it to decide whether to trust the server; the public server list (`api.darqline.com`) polls with the same
request. It goes to the game UDP port as a plain datagram, outside any connection: the server tells it apart by its
first byte and magic; a game datagram that starts with them by chance is lost, as any datagram may be. The format is frozen and independent of `PROTOCOL_VERSION`: answer fields are only ever appended to the end of the body, so a launcher of any version tells an
older server from a newer one without connecting.

Request:

```
[u8  packet_id = 0xFF]
[u8  magic[4] = "DQRY"]
[u8  query_version]      // the newest version the asker reads; currently 2
[u8  nonce[32]]          // random per request
[u8  zero...]            // zeros up to 512 or 1024 bytes: an answer is never larger than the request
```

The server answers only a request of at least 512 bytes with this `packet_id` and magic; anything else gets no answer.
A request of at least 1024 bytes gets the listing fields after the rotations; a shorter one gets the answer up to the
rotations. The server does not read `query_version`.
Limits: 4 answers at once and 1 per second per IP address or IPv6 /64, 1000 per second for the whole server; past either
limit there is no answer. Addresses share the per-address budgets by a keyed hash, so their memory is fixed and a new
address is never refused for want of room. A request leaves no state.

Answer:

```
[u8  packet_id = 0xFF]
[u8  magic[4] = "DQRY"]
[u8  query_version]          // the server's format version, currently 2
[u8  server_key[32]]         // public key of the server identity
[u8  signature[64]]          // Ed25519 over "DarqlineMP query\0" (17 bytes) ‖ request nonce ‖ header with the key ‖ body
--- body ---
[u16 protocol_version]       // the server's PROTOCOL_VERSION
[str server_version]         // server SemVer, up to 32 bytes
[str minimum_client_version] // SemVer, up to 32 bytes; empty means no minimum
[str name]                   // name from the config, up to 64 bytes
[str mode]                   // dlmp.set_mode_text, up to 32 bytes; empty until a resource sets it
[u16 players]                // connected players, spawned or not
[u16 max_players]
[u8  flags]                  // bit 0: a password is required (see Handshake); other bits 0
[u8  rotation_count]         // 0..2: the newest key rotations, oldest first (see Key rotation)
rotation_count × {
  [u8 previous_key[32]]      // the identity key before this rotation
  [u8 signature[64]]         // Ed25519 by previous_key over "DarqlineMP rotation\0" (20 bytes) ‖ previous_key ‖ next key
}
--- listing fields: only for a request of at least 1024 bytes; empty strings when unset ---
[str map]                    // dlmp.set_map_text, up to 32 bytes
[str language]               // `language` from the config, up to 48 bytes: English names separated by commas
[str website]                // `website` from the config, up to 128 bytes: an https:// link to a DNS name
[str discord]                // `discord` from the config, up to 64 bytes: https://discord.gg/<code> or
                             // https://discord.com/invite/<code>, a code of 2..32 letters, digits and hyphens
```

`str` is `[u8 n][n bytes of UTF-8]`. The "header with the key" is the first 38 bytes (`packet_id`, magic,
`query_version`, `server_key`). The answer is at most 466 bytes without the listing fields and 742 bytes with them. An
answer that ends before `flags` means no password, one that ends before `rotation_count` means no rotations, and one
that ends before a listing field leaves it and the fields after it empty.

A website link is `https://`, a DNS name of two or more labels whose last label is letters only (no IP address), an
optional port, and an optional path, query and fragment of the characters RFC 3986 allows, with `%` only in a `%XX`
escape; it carries no credentials. The server refuses to start with a link that breaks these rules, and the launcher
shows a link only if it follows them, so it never opens anything else.

The launcher accepts only an answer with a valid signature over its own `nonce` and strings without control or format
characters, and skips fields after the ones it knows. A listing field that is broken, longer than its limit, or a link
that breaks the rules above does not void the answer: the launcher leaves it and the fields after it empty. Byte
examples (key seed `0x42`×32, `nonce` `0x5A`×32, password required):
[`query_request.bin`](../fixtures/protocol/query_request.bin) and
[`query_answer.bin`](../fixtures/protocol/query_answer.bin) for a 512-byte request;
[`query_request_fields.bin`](../fixtures/protocol/query_request_fields.bin) and
[`query_answer_fields.bin`](../fixtures/protocol/query_answer_fields.bin) for a 1024-byte request, with the map
`Las Venturas`, the language `English, Russian`, the website `https://example.org/server` and the Discord link
`https://discord.gg/darqline`; and [`query_answer_rotated.bin`](../fixtures/protocol/query_answer_rotated.bin), the
512-byte answer after two rotations, from the keys of seeds `0x40`×32 and `0x41`×32.

### Key rotation

A server can move its identity to a new key without losing the players who remember the old one. The operator runs
`darqlinemp-server rotate-identity` ([Hosting](../server/README.md#the-identity-key)): the old key signs a statement
that hands the identity over to the new key, and the server keeps the statements of every rotation.

The query answer carries the two newest statements. Each names the key before the rotation and is signed by it; the
key after is the `previous_key` of the following statement, or `server_key` of the answer for the last one. A launcher
that remembers a key and gets an answer from another one looks for the remembered key among the `previous_key` values
and checks every signature from there to `server_key`. If the chain holds, it shows the player both fingerprints and
asks whether to accept the new key; on a yes it remembers the new key and joins, with the credential and the
remembered password it kept for the old key, so the server goes on knowing the player. Without a valid chain, the change
is refused as before. Every other part of the protocol, the handshake and the
[secure control channel](control-channel.md) included, only ever takes the one key the launcher gave it.

A key that comes from the server list is never replaced this way: the list names the key of a listed server, and its
entry has to be updated. A statement proves only that the holder of the old key signed it; if the old key was stolen,
the thief can sign one too. A launcher more than two rotations behind refuses the server.

## Player session

### Player IDs and the player limit

- `player_id` satisfies `0 <= id < MAX_PLAYERS` (currently `MAX_PLAYERS = 1000`).
- On registration the server assigns the **lowest free** id; a released id is reused.
- `max_players` slots are open (server config, `1..=MAX_PLAYERS`, all by default). When they are taken, a new connection
  gets `ConnectReject` (`server_full`), and no id reaches `max_players` or above.
- At most `max_connections_per_ip` connections per IP (server config, `1..=MAX_PLAYERS`, 5 by default;
  `too_many_connections`), except loopback unless `limit_local_connections` is set.
- At most 5 new connections at once per IP, then `connection_attempts_per_minute` (server config, `1..=6000`, 30 by
  default), except loopback unless `limit_local_connections` is set. A `ClientHello` over the rate gets no answer: the
  server closes the connection with code
  `busy`.
- A banned IP (`banned`) is refused by the first check, before the name and the limits. The ban list is server state in
  `bans.toml` next to `resources/` (address, reason, expiry in unix seconds) and survives a restart; if the server
  cannot read the file, it does not start. The gamemode sets and lifts bans (`dlmp.ban_ip`); a ban closes every
  connection of that IP (`KickNotify`).

### Disconnect

The server removes a player (the id is released and the others get `PlayerLeave`) in five cases:

1. **The connection closes.** The client closes it with code `bye` when the player leaves. The slot is released at
   once.
2. **Timeout.** No game packet from the client for longer than `CLIENT_TIMEOUT` (15 s), although the connection is
   open, and none waiting for the server either. The server closes the connection with code `ended`.
3. **Kick.** A server-side decision: the server removes the connection and closes it with code `kicked` and the
   [`KickNotify`](#kicknotify-0x14) as the reason.
4. **Overflow.** A guard of reliable delivery: when the client's never-drop critical queue overflows, or when unacked
   events have waited with no acknowledgement advancing the queue for 15 s, or for 30 s while packets of the client still
   wait for the server (the peer stopped sending `ClientAck` but keeps the connection alive with other packets, so the
   timeout does not catch it), the server drops the dead connection
   instead of growing the queue without bound. The removal takes the same path as a timeout: the connection is closed
   with code `ended`, and the others get `PlayerLeave`.
5. **Rejoin.** A new connection of the same device takes the player's name ([Rejoin](#rejoin)). The connection is
   closed with code `ended`.

The client ends the session itself when the connection closes, and after 15 s without a game packet from the server: the
server died, the link is lost, or the server already removed it. There is no automatic reconnect: after a kick it would
bring the player back against the gamemode's will.

### Rejoin

A player whose link dropped often connects again before the server notices: the old session holds the name for up to
15 s. A `ClientHello` that proves the same device credential as the holder of its name replaces that session instead of
getting `name_taken` ([ADR 0111](../adr/0111-rejoin-replaces-the-session-of-the-same-device.md)):

- the holder is a player or a connection in PreAuth whose `ClientHello` proved a credential key, and the new
  `ClientHello` proves the same key for its own connection; a holder without a credential, or with another key, keeps
  the name, and a `ClientHello` without a credential never replaces anybody; a proof of the holder's key that does not
  verify gets `name_taken`, as another key does;
- the old session ends only after the checks of [ConnectReject](#connectreject-0x76), and a connection refused by
  them leaves it as it was; the checks run again after the resources have handled the old session's departure, so a
  resource that then bans the address, changes the server password or lowers the slot limit refuses the new connection
  after the old session has ended;
- while resources are behind on the server's game events, the old session stays and the new connection gets
  `name_taken`;
- a player leaves as on a timeout (the others get `PlayerLeave`), a connection in PreAuth ends without a decision, and
  the old connection is closed with code `ended`;
- the new connection joins as a new one: the lowest free id, a new session token and `player_token`, and on a server
  with an auth resource PreAuth again. Nothing carries over from the old session.

### Moving to another server

A resource offers a player a move to another server with
[`dlmp.redirect_player`](../../resources/.types/dlmp.lua#dlmp.redirect_player)
([ADR 0125](../adr/0125-moving-a-player-to-another-server.md)):

1. The server sends [`RedirectOffer`](#redirectoffer-0xd2) with the address and, if the other server has one, its
   password. A newer offer replaces the open one, and the server no longer takes an answer to the replaced one.
2. The client asks the player on its own card, in its own words, with the address; the server sets no text of it. An
   answer comes back as [`RedirectResponse`](#redirectresponse-0xd3). A question that runs out of time or gives way to
   another question of the client is declined. The server keeps no timer.
3. On an accepted move the client hands the address and the password to the launcher, which joins that server with the
   same identity checks as a join from its server list. The client leaves this server with code `bye` only once the
   launcher's join starts, after the server has acknowledged the answer or at most 1 s later. A client that cannot make the move, such as one without a launcher, declines it without
   asking.

Resends of reliable events are limited to 32 per connection per tick (100 ms), oldest first; the rest wait for the next
tick.

Every Client → Server packet of a connection with a session refreshes `last_seen`. The client sends `PlayerSync` once a
fresh local snapshot exists; with unchanged keys a heartbeat goes at least once every 100 ms.

## Packets

### ClientHello (0x01)

Client → Server, in the client's hello frames: the server takes the first one (see [Session datagrams](#session-datagrams)).

```
[u8  packet_id = 0x01]
[u16 protocol_version]      // PROTOCOL_VERSION; a mismatch closes the connection with code `version`
[u8  name[64]]              // UTF-8 nickname, NUL-padded
[u8  password_proof[32]]    // server password proof for this connection (see Handshake); zeros without a password
[u8  credential_key[32]]    // the player's credential public key for this server (see Handshake); zeros: none
[u8  credential_proof[64]]  // Ed25519 by that key over the context, server_key and binding; zeros without a key
```

Total: 195 bytes (exact). Any other length, or anything else in the hello frame, closes the connection with code
`protocol_error`. A server without a password does not read `password_proof`. A `ClientHello` in a packet frame is
dropped. Example: [`client_hello.bin`](../fixtures/protocol/client_hello.bin).

**Player name.** One rule for `ClientHello` and for a rename by the gamemode:

- UTF-8 up to the first NUL, with only zeros after it (a character is never cut by the field);
- 3..=32 Unicode scalar values (at most 64 bytes, the field width);
- no control or format (Unicode Cf) characters;
- words are separated by a single ordinary space (U+0020): a leading or trailing space, two spaces in a row and any
  other whitespace character are not allowed;
- no other player holds it: names compare case-insensitively (Cyrillic included), and `_` equals a space; a
  [rejoin](#rejoin) of the same device takes the name back.

Otherwise the answer is `ConnectReject`. The core imposes no roleplay name format ("First Last"); the gamemode checks
that in `player_connecting`.

### ServerKeepalive (0x8C)

Server → Client, unreliable.

```
[u8  packet_id = 0x8C]
[u32 nonce]            // random for every keepalive to every connection
[u16 rtt_ms]           // the connection's RTT as the server measures it, ms; 65535: not measured yet, larger values 65534
```

Total: 7 bytes. Sent once per second to every connection, PreSpawn and PreAuth included. Without it a player with no
events would hear nothing from the server (see [Disconnect](#disconnect)). The client answers at once with `ClientPong`
carrying this `nonce` and shows `rtt_ms` as its ping (diagnostics screen). The client drops a packet of any other
length. A connection in PreAuth always gets `rtt_ms` 65535. Example:
[`server_keepalive.bin`](../fixtures/protocol/server_keepalive.bin).

**Connection RTT.** The server keeps one smoothed RTT per connection: `rtt = (7 × rtt + sample) / 8`, the first sample
taken as is. Samples come from the answer to a keepalive (from sending it to the `ClientPong` with its `nonce`) and from a
`ClientAck` that acknowledges a new event (from the first send of the newest event it acknowledges), so a player standing
still with no events still gets an RTT update every second. The shot and death windows
([Health accounting and death](combat.md#health-accounting-and-death)) and `Player:ping` read this RTT. Only the last
keepalive can be answered: an RTT above one second is measured only by event acknowledgements.

### JoinQueued (0xC5)

Server → Client, in a hello frame instead of `ServerHello`: the answer to a repeated `ClientHello` while the join waits
in [the join line](#the-join-line).

```
[u8  packet_id = 0xC5]
[u16 ahead]           // joins the server lets in before this one at most
```

Total: 3 bytes. The client keeps sending its `ClientHello` every 500 ms and waits for `ServerHello` or a close; while
`JoinQueued` keeps coming, the server is there. `ahead` may count joins that left the line before their turn. Example:
[`join_queued.bin`](../fixtures/protocol/join_queued.bin).

### ConnectReject (0x76)

Server → Client, the reason of the connection's close with code `refused`.

```
[u8  packet_id = 0x76]
[u8  reason]          // 1 invalid_name, 2 name_taken, 3 server_full, 4 gamemode, 5 too_many_connections, 6 banned,
                      // 7 wrong_password, 8 password_attempts, 9 auth_unavailable, 10 invalid_credential
[u8  text[20]]        // gamemode or ban reason: NUL-padded printable UTF-8; zeros for other reasons
                      // (its own width, not the name's)
[u32 ban_seconds]     // banned: seconds until the ban ends (rounded up), 0 = permanent; password_attempts: seconds
                      // until the next password check; 0 for other reasons
```

Total: 26 bytes. The answer to a `ClientHello` that gets no slot. It leaves no state on the server; the next connection
from that address is a new one. An incompatible version gets no `ConnectReject` (code `version`). Example:
[`connect_reject.bin`](../fixtures/protocol/connect_reject.bin).

Checks run in this order:

1. IP ban (`banned`);
2. server password (`password_attempts` while the address must wait, else `wrong_password`);
3. name (`invalid_name`), name taken (`name_taken`) unless the holder is replaced by a [rejoin](#rejoin);
4. connections per IP (`too_many_connections`), free slots (`server_full`); the connection and slot a rejoin replaces
   count as free;
5. the per-IP attempt limit: 5 at once, then 1 per 2 s, except loopback unless `limit_local_connections` is set; past
   it the connection is closed with code
   `busy`;
6. credential (`invalid_credential`; `name_taken` for the holder's key of a [rejoin](#rejoin));
7. the refusable gamemode event `player_connecting(name, ip)` (`gamemode`; a handler error refuses,
   [ADR 0038](../adr/0038-refusable-events-fail-closed.md));
8. `auth_unavailable`: the server names an auth resource that is not running.

A connection that passes every check gets its slot. If it is a rejoin, the session it replaces ends first.

The client drops a `ConnectReject` with an unknown `reason`; with a `text` that holds invalid UTF-8, control or format
characters, or nonzero bytes after the NUL; with a non-empty `text` for any reason other than `gamemode` and `banned`;
or with a nonzero `ban_seconds` for any reason other than `banned` and `password_attempts`; such a close tells it only
that it was refused.

### ServerHello (0x02)

Server → Client, in a hello frame, the answer to `ClientHello`.

```
[u8  packet_id = 0x02]
[u16 protocol_version]          // the server's revision (the client checks it too)
[u32 player_id]                 // the unique id the server assigned
[u64 session_token]             // the connection's secret for the secure control channel
[u32 player_token]              // public generation of this connection
[u8  time_hours]                // world baseline: CURRENT time of the global clock, hour (0..23)
[u8  time_minutes]              //   minute (0..59)
[u8  weather]                   //   world weather (the game's weather id)
[u16 driveby_interval × 12]     // drive-by intervals of weapons 22..=33 (see DriveByIntervals)
[u64 garage_doors]              // open garage doors, one bit per id (see GarageDoors)
[u16 client_files_port]         // TCP port of the client files on the game server's address, 1..65535; 0 rejects the packet
[u16 control_port]              // TCP port of the secure control channel on the same address, 1..65535; 0 rejects the packet
[u8  auth_pending]              // 1: the connection waits for the auth resource (PreAuth); 0: it joined; anything else
                                // rejects the packet
[u8  voice]                     // 1: the server relays voice chat on this connection once it joined; 0: it has none;
                                // anything else rejects the packet
```

Total: 60 bytes ([ADR 0022](../adr/0022-handshake-spawn-action-boundary.md)). Example:
[`server_hello.bin`](../fixtures/protocol/server_hello.bin).

`ServerHello` is **session accept plus server-wide configuration**. It carries no spawn info and no money: the spawn
point, heading, skin and variant come in [`SpawnPlayer`](player.md#spawnplayer-0x2a) in response to
[`RequestSpawn`](player.md#requestspawn-0x29), and money only in [`SetMoney`](player.md#setmoney-0x28). Until
`SpawnPlayer` the player is connected but not materialized (PreSpawn). The walking style is per player and owned by the
gamemode ([`SetWalkingStyle`](player.md#setwalkingstyle-0x2d)). Later changes of the drive-by intervals and garage doors
come in [`DriveByIntervals`](combat.md#drivebyintervals-0x46) and [`GarageDoors`](world.md#garagedoors-0x51).

`control_port` is where the [secure control channel](control-channel.md) listens. It may equal `client_files_port`. A
client opens the channel only to the address this session was accepted on, and only with the key this connection's
handshake proved as the pinned key.

**PreAuth** ([ADR 0052](../adr/0052-auth-gate-preauth.md)). On a server with an auth resource, a new connection waits
for that resource's decision after `ServerHello`: it holds a slot, but for other resources, broadcasts and streaming
there is no player.

- The client gets only `ServerHello` with `auth_pending` 1, `ServerKeepalive`, and on the reliable event lane the auth resource's login screen if it opened one: the manifest of
  its client files and its view's events ([`ViewOpen`](resources.md#viewopen-0x98),
  [`ViewData`](resources.md#viewdata-0x9a), [`ViewClose`](resources.md#viewclose-0x99);
  [ADR 0055](../adr/0055-web-auth-assertion.md)).
- The server accepts from it `RequestSpawn` (never granted), `ClientAck`, `ClientPong`, the close of its connection,
  [`ViewStatus`](resources.md#viewstatus-0x9b) and [`ViewAction`](resources.md#viewaction-0x9c) of that
  view, and [`AuthAssertion`](#authassertion-0xa2); everything else is dropped before any decision.
- An accepted connection gets [`AuthAccepted`](#authaccepted-0xa1) as the next event of the same lane, then the world's
  current time and weather, which may have changed since its `ServerHello` ([`SetTime`](world.md#settime-0x21) while
  the global clock is frozen, [`SetWeather`](world.md#setweather-0x22)), then the same as a guest right after
  `ServerHello` ([`PlayerSkills`](player.md#playerskills-0x10), weapon properties, manifests, streaming, `RunClock`
  while the clock runs).
- A refusal by the resource, a failure of its handler, a decision timeout (`[auth] timeout_seconds`, 120 s by default)
  and the resource stopping each end the connection with [`KickNotify`](#kicknotify-0x14) carrying the reason.
  `PlayerLeave` is not broadcast: for the others the player never existed.

`time_*` and `weather` are the server-owned **world baseline**
([ADR 0010](../adr/0010-frozen-server-owned-world-baseline.md)): the presentation of the world a newcomer enters, the
same for everyone. The client applies it when the world is revealed: it forces the weather and holds the time. The time
is **frozen** by default (noon): the client keeps it at the server's value. `time_*` carries the **current** value of the
global clock, so with a running clock a newcomer enters at the right time, and `weather` the current world weather.
Runtime changes ([`SetTime`](world.md#settime-0x21) / [`SetWeather`](world.md#setweather-0x22)) and the **running
clock** ([`RunClock`](world.md#runclock-0x23)) come in their own packets on top of the baseline; the continuous
`PlayerSync` frame does not carry them.

### PlayerLeave (0x06)

Server → Client, to the other clients when a player is removed (see [Disconnect](#disconnect)).

```
[u8  packet_id = 0x06]
[u32 player_id]
[u32 player_token]     // generation of the player who left
```

Total: 9 bytes. The client retires this `player_id` only when the generation matches; a stale leave of another
generation is ignored. Example: [`player_leave.bin`](../fixtures/protocol/player_leave.bin).

### ClientAck (0x0E)

Client → Server, unreliable.

```
[u8  packet_id = 0x0E]
[u32 ack]              // cumulative ack: the highest contiguous event_id delivered from the Server → Client lane
```

Total: 5 bytes. The client acknowledges the server's [reliable event lane](README.md#reliable-event-lane). The server
drops everything with `event_id <= ack` from its per-recipient queue of unacked events. Like any packet of the
connection, it refreshes `last_seen`, so a client that only listens stays alive. Example:
[`client_ack.bin`](../fixtures/protocol/client_ack.bin).

### ClientPong (0x9F)

Client → Server, unreliable, sent as soon as a `ServerKeepalive` arrives.

```
[u8  packet_id = 0x9F]
[u32 nonce]            // nonce of the last ServerKeepalive
```

Total: 5 bytes. A sample counts only if `nonce` matches the last keepalive sent to this connection, and only once: an
answer to an earlier keepalive, a foreign `nonce` and a repeat change nothing. Like any packet of the connection, it
refreshes `last_seen`. Example: [`client_pong.bin`](../fixtures/protocol/client_pong.bin).

### ServerAck (0x0F)

Server → Client, unreliable.

```
[u8  packet_id = 0x0F]
[u32 ack]              // cumulative ack: the highest contiguous event_id delivered from the Client → Server lane
```

Total: 5 bytes. The server acknowledges the client's [reliable event lane](README.md#reliable-event-lane). The client
drops everything with `event_id <= ack` from its queue of unacked events. Example:
[`server_ack.bin`](../fixtures/protocol/server_ack.bin).

### KickNotify (0x14)

Server → Client, the reason of the connection's close with code `kicked`.

```
[u8       packet_id = 0x14]
[u8 × 64  reason]      // KICK_REASON_LEN, NUL-padded UTF-8, the kick reason
```

Total: 65 bytes. The notice to the kicked client. A kick is a server-side decision (for example the console command
`kick <id> [reason]`; see [ADR 0009](../adr/0009-server-domain-facade-shape.md)). The server removes the player by id,
like a close or a timeout (the slot and its state are released), and closes the connection with this packet as the
reason. The others get a normal `PlayerLeave` with the kicked player's generation. The client decodes the reason as UTF-8, replacing invalid sequences, ends the
session and shows the reason. The server refuses a reason longer than `KICK_REASON_LEN` instead of truncating it.
Example: [`kick_notify.bin`](../fixtures/protocol/kick_notify.bin).

### AuthAccepted (0xA1)

Server → Client, reliable event lane, critical (never dropped from the queue). The auth resource accepted the connection
out of PreAuth ([ADR 0053](../adr/0053-server-scoped-credential-proof.md)).

```
[u8  packet_id = 0xA1]
[u32 event_id]         // position in the per-recipient Server → Client lane: after the login screen events, if any
```

Total: 5 bytes. Sent only after a `ServerHello` with `auth_pending` 1, before anything else of the player's join; a guest
never gets it. Until it arrives the client treats the login as undecided: a `KickNotify` or server silence means the
login was refused, not that a session ended. Example: [`auth_accepted.bin`](../fixtures/protocol/auth_accepted.bin).

### AuthAssertion (0xA2)

Client → Server, reliable event lane, only from a connection in PreAuth; dropped from a joined player. The identity an
auth site signed, as received by the login screen page ([ADR 0055](../adr/0055-web-auth-assertion.md)).

```
[u8  packet_id = 0xA2]
[u32 event_id]
[u16 len]              // 1..1024
[u8  jwt[1024]]        // compact JWT: three base64url parts joined by dots; only zeros after len
```

Total: 1031 bytes. The decoder rejects any other alphabet (only `A–Z a–z 0–9 - _ .`), any number of parts other than
three, and a nonzero tail. Example: [`auth_assertion.bin`](../fixtures/protocol/auth_assertion.bin).

Limits: 3 in a row, then one per 2 s, and at most 10 per connection, valid or not. The server still acknowledges an
assertion over a limit (`ServerAck`), but does nothing with it and reports no outcome.

Only the server verifies the JWT; the auth resource never sees it. Checks, in order:

- header `alg` = `EdDSA`, no `crit` member;
- `iss` is the `id` of an entry of `[[auth.providers]]` in the server config, and the signature (over the header and
  payload parts with the dot between them) verifies with that provider's Ed25519 key;
- `aud` is the server identity key in lowercase hex (a string, or one element of an array);
- `sub` is 1..128 bytes without control characters;
- `exp` is later than now and at most 10 minutes from now; `nbf`, if present, is not later than now;
- `nonce` equals the connection's current ticket (issued by the auth resource through `pending:web_auth` for this same
  provider), compared in constant time.

Any assertion that passes the rate limits spends the connection's ticket: one ticket, one attempt. The outcome goes to
the auth resource's callback: `(provider, subject)`, or the reason `invalid` (malformed, unknown issuer, bad signature,
bad `sub`, `exp` too far ahead or a missing claim), `audience` (signed for another server), `ticket` (no current ticket,
another provider's, or a different `nonce`) or `expired` (`exp` passed or `nbf` not reached).

### RedirectOffer (0xD2)

Server → Client, reliable event lane, to one player: a move to another server for the player to agree to (see
[Moving to another server](#moving-to-another-server)).

```
[u8  packet_id = 0xD2]
[u32 event_id]
[u32 redirect_id]      // monotonic: an answer to a replaced move never matches the open one
[u8  host[253]]        // a DNS name or an IPv4 address, ASCII, NUL-padded; empty: the address the player joined this server by
[u16 port]             // 1..=65535
[u8  password[64]]     // the other server's password, NUL-padded UTF-8 without control characters; empty: none
```

Total: 328 bytes. A host is ASCII letters, digits, `-` and `.`, in labels of 1..=63 bytes that neither start nor end with
`-`; the server sends it in lowercase. The client drops a packet with another host, a port of 0, a password that is not
UTF-8 or has a control character, or a nonzero byte after the padding of either field. The password is never shown or
logged. Example: [`redirect_offer.bin`](../fixtures/protocol/redirect_offer.bin).

### RedirectResponse (0xD3)

Client → Server, reliable event lane: the player's answer to the open move.

```
[u8  packet_id = 0xD3]
[u32 event_id]         // position in the Client → Server reliable stream
[u32 redirect_id]
[u8  accept]           // 1 the player goes, 0 the player stays
```

Total: 10 bytes. Dropped silently (but acknowledged): no move is open on this connection, another `redirect_id`,
`accept` other than 0 or 1, above the per-connection limit of 5 at once and 2 per second; rejected answers also spend the
limit. An accepted answer closes the move, and the resource that offered it gets `"accept"` or `"decline"` once. Example:
[`redirect_response.bin`](../fixtures/protocol/redirect_response.bin).
