# Architecture decisions

Each record explains one decision about the server, the wire protocol or the Lua SDK: the problem, what was decided and
why, and the options that were rejected. A record describes the decision in force: when a decision changes, its record
is rewritten, and a record that no longer holds is removed. Numbers are not contiguous: the numbering is shared with
decisions about parts of DarqlineMP that are not in this repository, and removed records leave gaps.

| ADR | Decision |
|-----|----------|
| [0004](0004-protocol-v2-envelope.md) | A protocol envelope: revision check, stale-packet protection and strict decoding |
| [0007](0007-reliable-event-lane.md) | Discrete events travel on one reliable, ordered lane per connection and direction, in bundles, resent by the round trip and the acks |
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
| [0035](0035-player-streaming-by-world-scope.md) | Players are shown only to players in the same world scope, within distance and up to 200; the tick and joins stream only the viewers they touch |
| [0037](0037-key-binding-layers.md) | Players own every key; servers declare actions, not keys |
| [0038](0038-refusable-events-fail-closed.md) | Refusable events fail closed; chat is one of them |
| [0039](0039-friendly-fire-damage-group.md) | Friendly fire is refused by the victim's client through damage groups |
| [0040](0040-held-movement-and-suspicion-event.md) | The server holds movement to plausible limits; the game mode decides on suspicion |
| [0041](0041-shot-rewind-on-the-recipient.md) | A shot rewinds its recipient instead of deciding the hit for it |
| [0042](0042-session-secret-and-return-address-cookie.md) | A secret session token, a public generation and per-address limits |
| [0043](0043-edit-session-and-map-documents.md) | Map editing proposes and the owning resource applies; maps are documents the core validates |
| [0045](0045-server-vital-ledger.md) | The server keeps each life's health; the victim confirms the hit |
| [0046](0046-server-step-time.md) | Domain code does not read the clock: every server step has one time |
| [0047](0047-protocol-owns-the-wire-contract.md) | The protocol module owns the whole wire contract |
| [0048](0048-game-event-stream.md) | Resources receive game events as one stream, in the order the server committed them |
| [0049](0049-resource-client-files-and-views.md) | Resources ship web pages as views; the server keeps all authority |
| [0050](0050-server-config-file.md) | Server configuration is a strict `server.toml` with environment overrides |
| [0051](0051-server-relayed-voice-chat.md) | Voice chat travels inside the game connection, relayed by the game server to the listeners of each speaker |
| [0052](0052-auth-gate-preauth.md) | Login is decided in PreAuth by one auth resource named in the config |
| [0053](0053-server-scoped-credential-proof.md) | A server-scoped device credential, proven in the handshake and kept by the launcher |
| [0054](0054-resource-storage.md) | Resource storage is asynchronous SQL in a namespace per resource, with migrations per backend |
| [0055](0055-web-auth-assertion.md) | Web login: an in-game form posts to the server's auth site over HTTPS, and the core verifies a signed JWT |
| [0062](0062-secure-control-channel.md) | A TLS control channel next to the game's UDP, pinned to the server identity |
| [0063](0063-server-loop-in-the-library.md) | The server loop is a library type; the binary only wires it |
| [0064](0064-refusable-request-resolution-on-the-facade.md) | A refusable request is resolved on the facade |
| [0066](0066-encrypted-game-connection.md) | The game connection is an encrypted UDP protocol without a fingerprint, sealed with AES-256-GCM |
| [0068](0068-lua-tasks.md) | A resource waits for storage in a task the server resumes |
| [0069](0069-postgresql-storage.md) | Resource storage on PostgreSQL: a schema and two roles per resource, made by the server |
| [0070](0070-mysql-mariadb-storage.md) | Resource storage on MySQL and MariaDB: a database and two users per resource, made by the server |
| [0071](0071-building-removal-by-world-scope.md) | Resources remove the game's buildings by model and sphere, per world scope |
| [0072](0072-sea-level-by-world-scope.md) | Resources set the sea level per world scope |
| [0073](0073-native-studio-driven-by-the-editing-resource.md) | The Studio is a client tool that the editing resource drives with typed data |
| [0074](0074-resource-models.md) | Resources ship models as glTF files the server compiles and numbers, and clients load them on demand |
| [0076](0076-outbound-https-from-resources.md) | Resources make HTTPS requests to public addresses, answered off the server loop |
| [0077](0077-map-scenarios-run-in-the-loading-resource.md) | A map's scenario runs in the resource that loaded the map |
| [0078](0078-developer-kit.md) | Resources are tested without the game: a headless world and a developer MCP server |
| [0079](0079-resource-vehicles.md) | Resources ship vehicle models as glTF scenes of named frames on a game vehicle base |
| [0080](0080-resource-peds.md) | Resources ship ped models as skinned glTF meshes on a game skin base |
| [0081](0081-replacing-game-models.md) | Resources replace the game's models with their own, for every player or the players a script chooses |
| [0082](0082-retexturing-game-models.md) | Resources retexture the game's models: one image for one texture of one game model number |
| [0083](0083-breakable-timed-animated-resource-models.md) | Resource object models break into a look of their own and pieces, show by the hour and move their parts |
| [0085](0085-model-draw-distance.md) | Resources set how far a model draws, for every player |
| [0086](0086-cj-clothing.md) | The player character wears clothing items by body slot, from the game's catalog and from resources |
| [0087](0087-entity-textures.md) | Resources give one vehicle, player or actor textures of its own |
| [0088](0088-resource-animations.md) | Resources ship character animations and replace the game's on one player or actor |
| [0089](0089-advanced-vehicle-handling.md) | Gamemodes set a vehicle's drive type, suspension travel and steering flags |
| [0090](0090-vehicle-wheel-contact.md) | Gamemodes read which wheels of a vehicle are on the ground |
| [0091](0091-model-handling-profiles.md) | Gamemodes give a vehicle model a handling profile and set a vehicle's handling at once |
| [0092](0092-values-several-resources-set.md) | Resources that set the same shared value: one holder for a manifest, the latest call for a script |
| [0093](0093-world-gravity-by-world-scope.md) | Resources set the gravity per world scope |
| [0094](0094-world-markers.md) | World markers are their own element, apart from checkpoints and objective markers |
| [0095](0095-sounds-placed-in-the-world.md) | Sounds placed in the world are elements, and a game sound can follow an entity |
| [0103](0103-vehicle-spawn-height.md) | A vehicle's spawn height is the bottom of its collision; a show marks a vehicle placed by play |
| [0104](0104-hours-of-time-models.md) | Resources change the hours of the day a timed object model is drawn, for every player |
| [0105](0105-changing-the-model-of-an-object-or-a-vehicle.md) | Objects and vehicles change their model in place, keeping their id, place and occupants |
| [0107](0107-surface-effects.md) | Resources put effects and images on surfaces by texture name and pattern |
| [0108](0108-pages-and-cameras-on-surfaces.md) | Resources draw web pages and camera views on surfaces |
| [0109](0109-physical-properties-of-game-object-models.md) | Resources set the physical properties of the game's object models, for every player |
| [0110](0110-collision-surfaces-and-surface-properties.md) | Resource models give their collision surfaces, and resources set surface properties for every player |
| [0111](0111-rejoin-replaces-the-session-of-the-same-device.md) | A rejoin that proves the same device credential replaces the lingering session |
| [0112](0112-overload-sheds-frames-not-players.md) | The server packs frames, seals off its loop and, under overload, sheds frames rather than players |
| [0117](0117-lean-frames.md) | Frames carry fixed-point motion, and server-set traits ride an event |
| [0122](0122-resource-vms-collect-garbage-at-a-pause-of-150.md) | Resource VMs collect garbage at a pause of 150 |
| [0123](0123-resource-hud-pages.md) | Resources keep a HUD page on every player's screen |
| [0124](0124-actor-health-and-attacker-reported-hits.md) | Actor health is the server's; the attacker reports a hit on an actor |
| [0125](0125-moving-a-player-to-another-server.md) | A server offers a player a move to another server; the player agrees and the launcher joins it |
| [0126](0126-projectiles-and-world-weapons-of-the-server.md) | The server launches projectiles and stands weapons in the world; every client runs its own copy |
| [0127](0127-sky-fog-and-weather-looks.md) | Resources set the sky, fog and weather looks per world scope and per player, over the weather |
| [0128](0128-standing-on-moving-vehicles-and-objects.md) | A player who stands on a moving vehicle or object names it in its frames; the server places the body on its own carrier |
| [0129](0129-events-between-resources.md) | A resource raises the events it declares, and the resources that depend on it handle them |
| [0130](0130-resource-settings.md) | A resource declares its settings, and the operator sets their values in `server.toml` |
| [0131](0131-resource-reads-its-own-files.md) | A resource reads the files of its own folder, whole and read-only |
| [0132](0132-player-roles-and-rights.md) | Players hold roles that the operator defines, and the server answers every rights check |
| [0133](0133-damage-protection-of-players.md) | A player protected from a class of damage refuses it on its own client, and the server credits none of it |
| [0134](0134-damage-proof-vehicles.md) | A damage-proof vehicle takes no damage on any copy, and the server takes no loss from it |
| [0135](0135-ghost-modes.md) | Players and the vehicles they move pass through each other by a ghost mode the server sets |
| [0136](0136-weapon-glitch-policy.md) | The server allows or forbids weapon glitches; clients hold every player to the policy, and the server checks the fire pace by it |
| [0137](0137-world-properties-by-world-scope.md) | Resources turn on flying cars, cars on water, high bicycle hops and high jumps per world scope |
| [0138](0138-flight-ceilings-by-world-scope.md) | Resources set how high jetpacks and aircraft fly per world scope; the server holds aircraft to it |
| [0139](0139-game-speed-by-world-scope.md) | Resources set how fast the game runs per world scope; the server measures what the game times on a game clock |
| [0140](0140-mod-shops-and-resprays.md) | The server runs the game's mod shops and Pay'n'Sprays; the game mode may refuse every step |
| [0141](0141-interior-entrances.md) | The server runs the game's interior entrances; the game mode opens them and may refuse every passage |
| [0142](0142-traffic-lights.md) | The server runs one traffic light cycle for everyone; resources stop it or set the lights per world scope |
| [0143](0143-vehicle-gravity.md) | A vehicle may have its own gravity, a vector, on every copy; the camera, the movement checks and burning on the roof follow it |
