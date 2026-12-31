# Architecture decisions

These architecture decision records (ADRs) explain how the server, network protocol and Lua SDK work.
Each record describes a problem, the chosen solution, its consequences and the alternatives considered.

We update each record when the decision changes and remove it when the decision no longer applies. Gaps in the numbering
reflect removed records and decisions about other parts of DarqlineMP maintained outside this repository.

| ADR | Decision |
|-----|----------|
| [0004](0004-protocol-v2-envelope.md) | Packet validation, protocol revisions and stale datagrams |
| [0007](0007-reliable-event-lane.md) | Reliable, ordered events in each direction |
| [0009](0009-server-domain-facade-shape.md) | A flat, ID-based server API for game modes |
| [0010](0010-frozen-server-owned-world-baseline.md) | Server control of the clock and weather |
| [0012](0012-server-owned-spawn-policy.md) | Server-side spawn point selection |
| [0013](0013-grant-primitive-typed-single-variant.md) | A shared internal API for granting rewards |
| [0014](0014-pickup-reward-additive-grant.md) | Additive health and armor rewards with server-defined limits |
| [0016](0016-player-command-path-and-server-message.md) | Player commands use a dedicated packet and resource handlers |
| [0017](0017-lifecycle-reliable-events.md) | Server-managed death and respawn with reliable events |
| [0019](0019-pickup-interaction-handoff.md) | Game modes decide when to consume pickups and grant rewards |
| [0020](0020-gamemode-respawn-policy-decision.md) | Game modes choose the respawn delay and location after each death |
| [0021](0021-single-player-removal-cleanup-seam.md) | A single cleanup path for disconnected players |
| [0022](0022-handshake-spawn-action-boundary.md) | Separate requests for connection and spawning |
| [0023](0023-prespawn-sdk-seam.md) | Game modes control the initial spawn |
| [0024](0024-server-owned-weapon-inventory-reconciliation.md) | Server-managed weapon inventories and limits on client updates |
| [0025](0025-resource-exports-and-reload.md) | Resource startup order and calls between Lua VMs |
| [0026](0026-operator-control-plane-dispatcher.md) | A typed console dispatcher independent of network transport |
| [0027](0027-import-over-public-exports.md) | Cross-resource calls through declared dependencies and `dlmp.import` |
| [0029](0029-damage-event-and-death-attribution.md) | Damage events and kill attribution based on the last accepted hit |
| [0033](0033-area-damage-cause-correlation.md) | Verifying the source of explosion and fire damage |
| [0034](0034-vehicle-kill-attribution.md) | Attributing vehicle destruction to a verified attacker |
| [0035](0035-player-streaming-by-world-scope.md) | Player visibility limits by world, distance and player count |
| [0037](0037-key-binding-layers.md) | Servers define actions and players choose key bindings |
| [0038](0038-refusable-events-fail-closed.md) | Cancelable events fail closed on handler errors |
| [0039](0039-friendly-fire-damage-group.md) | Client-side friendly fire checks using damage groups |
| [0040](0040-held-movement-and-suspicion-event.md) | Server movement limits and game mode responses to suspicious activity |
| [0041](0041-shot-rewind-on-the-recipient.md) | Client-side lag compensation for incoming shots |
| [0042](0042-session-secret-and-return-address-cookie.md) | Session tokens, public generations and per-address limits |
| [0043](0043-edit-session-and-map-documents.md) | Resource ownership and server validation of map edits |
| [0045](0045-server-vital-ledger.md) | Server health tracking and client hit confirmation |
| [0046](0046-server-step-time.md) | One timestamp per server step |
| [0047](0047-protocol-owns-the-wire-contract.md) | A single protocol module for the wire format |
| [0048](0048-game-event-stream.md) | Game events reach resources in server commit order |
| [0049](0049-resource-client-files-and-views.md) | Resource web views with server-side validation |
| [0050](0050-server-config-file.md) | Strict `server.toml` validation and environment overrides |
| [0051](0051-server-relayed-voice-chat.md) | Server-relayed voice chat over the game connection |
| [0052](0052-auth-gate-preauth.md) | One authentication resource handles login during PreAuth |
| [0053](0053-server-scoped-credential-proof.md) | Device credentials scoped to a server and stored by the launcher |
| [0054](0054-resource-storage.md) | Asynchronous SQL storage and migrations for each resource |
| [0055](0055-web-auth-assertion.md) | Web login over HTTPS with server-side JWT verification |
| [0062](0062-secure-control-channel.md) | A TLS control channel pinned to the game server's identity |
| [0063](0063-server-loop-in-the-library.md) | A reusable server loop with a separate executable |
| [0064](0064-refusable-request-resolution-on-the-facade.md) | Resolving cancelable requests through the server facade |
| [0066](0066-encrypted-game-connection.md) | Encrypted UDP game traffic |
| [0068](0068-lua-tasks.md) | Resuming Lua tasks after storage operations |
| [0069](0069-postgresql-storage.md) | A PostgreSQL schema and two roles per resource |
| [0070](0070-mysql-mariadb-storage.md) | A MySQL or MariaDB database and two users per resource |
| [0071](0071-building-removal-by-world-scope.md) | Removing buildings by model and radius in each world |
| [0072](0072-sea-level-by-world-scope.md) | Independent sea levels for each world |
| [0073](0073-native-studio-driven-by-the-editing-resource.md) | Resource control of the Studio map editor |
| [0074](0074-resource-models.md) | Server compilation and on-demand loading of glTF models |
| [0076](0076-outbound-https-from-resources.md) | Asynchronous HTTPS requests to public addresses |
| [0077](0077-map-scenarios-run-in-the-loading-resource.md) | Map scenarios run in the resource that loads the map |
| [0078](0078-developer-kit.md) | Headless resource tests and a development MCP server |
| [0079](0079-resource-vehicles.md) | Custom vehicle models built from named glTF frames |
| [0080](0080-resource-peds.md) | Custom ped models built from skinned glTF meshes |
| [0081](0081-replacing-game-models.md) | Model replacements for all players or selected players |
| [0082](0082-retexturing-game-models.md) | Replacing individual textures on game models |
| [0083](0083-breakable-timed-animated-resource-models.md) | Damage variants, timed visibility and moving parts for custom objects |
| [0085](0085-model-draw-distance.md) | Shared draw distances for individual models |
| [0086](0086-cj-clothing.md) | Clothing slots for built-in and custom items |
| [0087](0087-entity-textures.md) | Custom textures for individual vehicles, players and actors |
| [0088](0088-resource-animations.md) | Custom animations and per-character animation replacements |
| [0089](0089-advanced-vehicle-handling.md) | Vehicle drive type, suspension travel and steering flags |
| [0090](0090-vehicle-wheel-contact.md) | Wheel contact reporting for game modes |
| [0091](0091-model-handling-profiles.md) | Handling profiles for vehicle models and individual vehicles |
| [0092](0092-values-several-resources-set.md) | Ownership and precedence for shared resource settings |
| [0093](0093-world-gravity-by-world-scope.md) | Independent gravity settings for each world |
| [0094](0094-world-markers.md) | World markers as a distinct element type |
| [0095](0095-sounds-placed-in-the-world.md) | Sound elements and audio attached to entities |
| [0103](0103-vehicle-spawn-height.md) | Vehicle spawn height relative to the collision model |
| [0104](0104-hours-of-time-models.md) | Visibility schedules for timed object models |
| [0105](0105-changing-the-model-of-an-object-or-a-vehicle.md) | Changing object and vehicle models in place |
| [0107](0107-surface-effects.md) | Applying effects and images by texture name or pattern |
| [0108](0108-pages-and-cameras-on-surfaces.md) | Rendering web pages and camera views on surfaces |
| [0109](0109-physical-properties-of-game-object-models.md) | Shared physical properties for built-in object models |
| [0110](0110-collision-surfaces-and-surface-properties.md) | Collision surfaces and shared surface properties |
| [0111](0111-rejoin-replaces-the-session-of-the-same-device.md) | Reconnecting with the same device credential replaces a stale session |
| [0112](0112-overload-sheds-frames-not-players.md) | Frame batching and load shedding to keep players connected |
| [0117](0117-lean-frames.md) | Fixed-point motion in frames and server-controlled traits in events |
| [0122](0122-resource-vms-collect-garbage-at-a-pause-of-150.md) | A garbage collector pause of 150 for resource Lua VMs |
| [0123](0123-resource-hud-pages.md) | Persistent HUD pages for resources |
| [0124](0124-actor-health-and-attacker-reported-hits.md) | Server-managed actor health and attacker-reported hits |
| [0125](0125-moving-a-player-to-another-server.md) | Player-approved server transfers through the launcher |
| [0126](0126-projectiles-and-world-weapons-of-the-server.md) | Server-controlled projectiles and world weapons |
| [0127](0127-sky-fog-and-weather-looks.md) | Sky, fog and weather overrides for worlds and individual players |
| [0128](0128-standing-on-moving-vehicles-and-objects.md) | Tracking players on moving vehicles and objects |
| [0129](0129-events-between-resources.md) | Declared events between dependent resources |
| [0130](0130-resource-settings.md) | Resource settings and operator overrides in `server.toml` |
| [0131](0131-resource-reads-its-own-files.md) | Read-only access to files in a resource's own directory |
| [0132](0132-player-roles-and-rights.md) | Operator-defined roles and server-side permission checks |
| [0133](0133-damage-protection-of-players.md) | Player protection against specific damage types |
| [0134](0134-damage-proof-vehicles.md) | Vehicle damage protection on the server and all clients |
| [0135](0135-ghost-modes.md) | Server-controlled ghost modes for players and vehicles |
| [0136](0136-weapon-glitch-policy.md) | Server policy for rapid fire and instant reload glitches |
| [0137](0137-world-properties-by-world-scope.md) | Special movement rules for each world |
| [0138](0138-flight-ceilings-by-world-scope.md) | Jetpack and aircraft altitude limits for each world |
| [0139](0139-game-speed-by-world-scope.md) | Independent game speeds for each world |
| [0140](0140-mod-shops-and-resprays.md) | Server-managed vehicle modifications and resprays |
| [0141](0141-interior-entrances.md) | Server control of interior entrances |
| [0142](0142-traffic-lights.md) | Synchronized traffic lights and per-world overrides |
| [0143](0143-vehicle-gravity.md) | Custom gravity vectors for individual vehicles |
