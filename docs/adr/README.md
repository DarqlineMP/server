# Architecture decisions

Each record explains one decision about the server, the wire protocol or the Lua SDK: the problem, what was decided and
why, and the options that were rejected. A record describes the decision in force. Numbers are not contiguous: the
numbering is shared with decisions about parts of DarqlineMP that are not in this repository.

| ADR | Decision |
|-----|----------|
| [0004](0004-protocol-v2-envelope.md) | A protocol envelope: revision check, session token, stale-packet protection and strict decoding |
| [0007](0007-reliable-event-lane.md) | Discrete events travel on one reliable, ordered lane per connection and direction |
| [0009](0009-server-domain-facade-shape.md) | Gamemode code acts through a flat, id-based server facade |
| [0010](0010-frozen-server-owned-world-baseline.md) | The server owns time of day and weather; the clock stands still unless the server runs it |
| [0012](0012-server-owned-spawn-policy.md) | The server owns spawn-point selection, apart from the world baseline and the spawn packets |
| [0013](0013-grant-primitive-typed-single-variant.md) | One internal grant primitive, grown only by real consumers |
| [0014](0014-pickup-reward-additive-grant.md) | Health and armor rewards are additive grants the recipient applies to itself |
| [0016](0016-player-command-path-and-server-message.md) | Player commands are a packet of their own, handled by resources and answered with server messages |
| [0017](0017-lifecycle-reliable-events.md) | Death and respawn: server-owned life state plus reliable lifecycle events |
| [0019](0019-pickup-interaction-handoff.md) | The gamemode decides what a pickup does and when it is consumed |
| [0020](0020-gamemode-respawn-policy-decision.md) | The gamemode decides respawn delay and point for each death |
| [0021](0021-single-player-removal-cleanup-seam.md) | One removal path frees everything a departing player owned |
| [0022](0022-handshake-spawn-action-boundary.md) | The handshake accepts a session; spawning is a separate request and grant |
| [0023](0023-prespawn-sdk-seam.md) | The gamemode decides when and how a connected player spawns |
| [0024](0024-server-owned-weapon-inventory-reconciliation.md) | The server owns the weapon inventory and reconciles it only downward |
| [0025](0025-resource-exports-and-reload.md) | Resources call each other through marshalled exports and start in dependency order |
| [0026](0026-operator-control-plane-dispatcher.md) | The operator console is a typed, socket-free dispatcher over the server facade |
| [0027](0027-import-over-public-exports.md) | Cross-resource calls go only through a dependency-gated `dlmp.import` |
| [0029](0029-damage-event-and-death-attribution.md) | Damage events, and a death's killer from the last accepted damage |
| [0033](0033-area-damage-cause-correlation.md) | Explosion and fire damage is credited to an accepted cause |
| [0034](0034-vehicle-kill-attribution.md) | A destroyed vehicle's killer is the attacker the server can corroborate |
| [0035](0035-player-streaming-by-world-scope.md) | Players are shown only to players in the same world scope and within distance |
| [0037](0037-key-binding-layers.md) | Players own every key; servers declare actions, not keys |
| [0038](0038-refusable-events-fail-closed.md) | Refusable events fail closed; chat is one of them |
| [0039](0039-friendly-fire-damage-group.md) | Friendly fire is refused by the victim's client through damage groups |
| [0040](0040-held-movement-and-suspicion-event.md) | The server holds movement to plausible limits; the game mode decides on suspicion |
| [0041](0041-shot-rewind-on-the-recipient.md) | A shot rewinds its recipient instead of deciding the hit for it |
| [0042](0042-session-secret-and-return-address-cookie.md) | A secret session token and a stateless return-address cookie |
| [0043](0043-edit-session-and-map-documents.md) | Map editing proposes and the owning resource applies; maps are documents the core validates |
| [0045](0045-server-vital-ledger.md) | The server keeps each life's health; the victim confirms the hit |
| [0046](0046-server-step-time.md) | Domain code does not read the clock: every server step has one time |
| [0047](0047-protocol-owns-the-wire-contract.md) | The protocol module owns the whole wire contract |
| [0048](0048-game-event-stream.md) | Resources receive game events as one stream, in the order the server committed them |
| [0049](0049-resource-client-files-and-views.md) | Resources ship web pages as views; the server keeps all authority |
| [0050](0050-server-config-file.md) | Server configuration is a strict `server.toml` with environment overrides |
| [0051](0051-server-relayed-voice-chat.md) | Voice chat runs on its own encrypted channel, relayed by the game server (transport superseded by 0067) |
| [0052](0052-auth-gate-preauth.md) | Login is decided in PreAuth by one auth resource named in the config |
| [0053](0053-server-scoped-credential-proof.md) | A server-scoped device credential, proven in the handshake and kept by the launcher |
| [0054](0054-resource-storage.md) | Resource storage is asynchronous SQL in a namespace per resource, with migrations per backend |
| [0055](0055-web-auth-assertion.md) | Web login: an in-game form posts to the server's auth site over HTTPS, and the core verifies a signed JWT |
| [0056](0056-one-streaming-pass-per-resource-callback.md) | A resource callback's changes share one streaming pass |
| [0057](0057-reliable-bundles.md) | A step's reliable events for one client travel as one bundle |
| [0058](0058-adaptive-reliable-rto.md) | The server's retransmission timeout follows each connection's round trip |
| [0059](0059-reliable-loss-from-acks.md) | The server learns of a lost event from the acks, not only from its timeout |
| [0060](0060-backoff-for-a-silent-peer.md) | A resend backs off only while the peer is silent |
| [0062](0062-secure-control-channel.md) | A TLS control channel next to the game's UDP, pinned to the server identity |
| [0063](0063-server-loop-in-the-library.md) | The server loop is a library type; the binary only wires it |
| [0064](0064-refusable-request-resolution-on-the-facade.md) | A refusable request is resolved on the facade |
| [0066](0066-encrypted-game-connection.md) | The game connection is an encrypted UDP protocol without a fingerprint |
| [0067](0067-voice-on-the-game-connection.md) | Voice travels inside the encrypted game connection |
| [0068](0068-lua-tasks.md) | A resource waits for storage in a task the server resumes |
| [0069](0069-postgresql-storage.md) | Resource storage on PostgreSQL: a schema and two roles per resource, made by the server |
| [0070](0070-mysql-mariadb-storage.md) | Resource storage on MySQL and MariaDB: a database and two users per resource, made by the server |
| [0071](0071-building-removal-by-world-scope.md) | Resources remove the game's buildings by model and sphere, per world scope |
| [0072](0072-sea-level-by-world-scope.md) | Resources set the sea level per world scope |
| [0073](0073-native-studio-driven-by-the-editing-resource.md) | The Studio is a client tool that the editing resource drives with typed data |
| [0074](0074-resource-models.md) | Resources ship object models as glTF meshes with optional COL3 collision, numbered by the server |
| [0075](0075-resource-models-at-scale.md) | Thousands of resource models: free model numbers, manifests over HTTP, models loaded on demand |
| [0076](0076-outbound-https-from-resources.md) | Resources make HTTPS requests to public addresses, answered off the server loop |
| [0077](0077-map-scenarios-run-in-the-loading-resource.md) | A map's scenario runs in the resource that loaded the map |
| [0078](0078-developer-kit.md) | Resources are tested without the game: a headless world and a developer MCP server |
