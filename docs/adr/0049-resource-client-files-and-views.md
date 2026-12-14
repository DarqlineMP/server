# Resources ship web pages as views; the server keeps all authority

Status: Accepted (2026-11-06); revised 2026-12-05: the cache is kept per server, `[client].files` takes folders, the
manifest travels over HTTP with its hash in the session, and a reload of models announces a new manifest; revised
2026-12-12: no plaque over a page that has the keyboard, and resources keep HUD pages besides views, which a view may
give the input ([ADR 0123](0123-resource-hud-pages.md)); revised 2026-12-13: client files include audio files, which
play as audio streams and never in a page, and pages play no sound.

## Context

The client draws its core interface (chat, dialogs, menus, HUD) natively and starts its embedded browser (Chromium
Embedded Framework) only when a resource needs it. Some screens are too rich for the native widgets: a map editor
studio, a sign-in screen, a queue, a territory map. For these the client has to get the resource's HTML, CSS and
JavaScript, show it isolated from the game and the network, and exchange data with the resource without giving the page
any authority.

The game connection is a poor carrier for files: its reliable lane is Go-Back-N and sized for small events, so a
download over it would hold up chat messages and deaths until it finishes.

## Decision

### Files

- A resource lists its client files explicitly in `resource.toml` as `[client].files`. Paths, allowed extensions with
  their fixed MIME types and the limits (4096 files, 4 MiB per file, 256 MiB per resource) are in
  [Resource client files](../protocol/resources.md#resource-client-files). A violation refuses the resource's start
  (fail-closed).
- **Audio files** (`mp3`, `aac`, `m4a`, `wav`, `flac`, `wma`, up to 16 MiB each, a whole music track) are client files
  like the rest and download with them when the player connects. The resource plays them as audio streams
  ([ADR 0095](0095-sounds-placed-in-the-world.md)); the client plays one once every file of the start has arrived, so
  the first sound waits for the start, as its views do, rather than adding a second way to download.
- An entry that ends in `/` is a folder and stands for every file under it, so that the output of a build tool does not
  have to be listed by hand. The server resolves folders when the resource starts, into the same explicit list under
  the same rules: a file in the folder that breaks them refuses the start by name instead of being left out, so the
  folder never holds a file the players do not get. Clients and the wire see only the resulting list.
- On start and reload the server reads the files, hashes them with SHA-256 and keeps the bytes in memory: it serves
  exactly what it announced, even if the files on disk change. Every start of a resource gets a new `generation` from a
  counter shared by the whole server process. A reload of the start's models
  ([ADR 0074](0074-resource-models.md)) keeps the generation and announces a new manifest of it, every file
  at its index.
- **HTTP over TCP, by default on the same port number as the game's UDP.** A host may choose another TCP port
  (`client_files_port`, [ADR 0050](0050-server-config-file.md));
  [ServerHello](../protocol/connection.md#serverhello-0x02) announces it, and the client downloads from the game
  session's IP on that port. The server has a minimal built-in HTTP/1.1 server: only `GET /<resource>/<path>` of
  declared files of running resources from the in-memory snapshot, no listings, one request per connection, with limits
  on the request head, timeouts and connections in total and per address. The files are as public as anything every
  player receives: they hold no secrets.
- **The manifest is pinned by the authenticated game session.** Name, generation, the file count and the size and
  SHA-256 of the manifest go on the reliable lane ([ResourceFiles](../protocol/resources.md#resourcefiles-0x96)): on
  connect for every running resource with client files, to everyone on start or reload, and a removal on stop
  ([ResourceRemove](../protocol/resources.md#resourceremove-0x97)). The manifest itself, the path, size and SHA-256 of
  each file, is fetched over HTTP and used only when it matches ([ADR 0074](0074-resource-models.md)). The HTTP
  source is therefore untrusted, and the client checks size and hash before using a file. An external CDN base URL is
  left for when a real consumer needs it; the wire does not carry one.
- **The client caches by content, per server.** Files are stored by SHA-256 and written under their hash only after the
  hash matches, so a changed resource downloads only the files that changed. Each server identity key has a cache of its
  own: a cache hit sends no request, so a shared cache would let one server mark a player with a set of files and
  another read the mark, and the player's visits, from its own logs. The cache is bounded (2 GiB) across all servers; a
  manifest that cannot fit fails with `download`. Downloads start in the background as soon as the manifest arrives,
  resume interrupted transfers with `Range`, and back off on failures and on the server's `503`; the exact client
  behavior is under [Downloads](../protocol/resources.md#resource-client-files).

### Views

- **One view per player**, like the dialog: a new view replaces the open one. A view is a page from the resource's
  client files; the resource chooses the entry page and the input mode (`dlmp.open_view`,
  [ViewOpen](../protocol/resources.md#viewopen-0x98)). A view may also be the resource's HUD page, which the client has
  loaded already and which takes the input for as long as the view is open (`dlmp.focus_hud`,
  [ADR 0123](0123-resource-hud-pages.md)).
- **Isolation.** A page runs on its resource's own origin, `https://<resource>.dlmp.invalid/`, served only from verified
  cached files of the current generation. Every request outside that origin is canceled; popups, downloads, device
  permissions (camera, microphone and so on), JavaScript dialogs, printing, writes to the clipboard and client
  certificates are refused, and the page has no WebRTC. Every response carries a Content Security Policy of the page's
  own origin without inline scripts and without media. The browser has no route to the network either, so a connection that no request
  passes through (a DNS prefetch, a preconnect, the browser's own background requests) reaches nothing. The page cannot
  open a file dialog or change its origin. Web storage lives only as long as the view and never reaches a resource of
  the same name on another server or in another session. The page has no access to the game, the network transport or
  the client's storage; its only channel is the `darqlinemp` bridge object below, whose calls are limited in size and
  rate.
- **A page plays no sound.** It gets no audio file, and the browser's audio output is muted, so a sound the page
  makes itself is silent too. Sound in a browser would bypass the player's audio stream settings, which turn streams
  off and set their volume; a resource plays its audio files as audio streams instead, from the server, under those
  settings. [ADR 0055](0055-web-auth-assertion.md) adds the one exception: a sign-in view may talk to the server's
  configured auth sites. The bridge's `secure` call sends requests over the secure control channel; only the auth
  resource's own view is answered ([ADR 0062](0062-secure-control-channel.md)).
- **Server to page: JSON snapshots by topic.** The resource sends a Lua table under a topic name (`view:send`); the
  server serializes it to JSON of up to 16 KiB and sends it in parts
  ([ViewData](../protocol/resources.md#viewdata-0x9a)). The client assembles the parts of one topic and revision and
  hands the page the latest complete snapshot of each topic (`darqlinemp.on`), latest-wins, including those that
  arrived before the page loaded. A lost part does not break the view: the next snapshot replaces it.
- **Client theme to page.** The client itself gives the page the look of its core interface (font, size, opacity, glow,
  colors) after load and on every change (`darqlinemp.onTheme`), without a revision and without any traffic: the client
  already has the theme ([UiTheme](../protocol/ui.md#uitheme-0x61)), and a page styled like the core interface should
  not wait for the resource to notice a change.
- **Client voice state to page.** The same way, the client gives the page the local player's voice transmit state:
  `idle`, `transmitting` or `muted` (`darqlinemp.onVoice`). A page may show it in its own design; the client's own
  indicator stays on the screen either way ([ADR 0051](0051-server-relayed-voice-chat.md)). The page gets nothing else
  of the voice chat: no audio, no device, and nothing about other players.
- **Client HUD readout to page.** The same way, the client gives the page what the local player's HUD shows
  (`darqlinemp.onHud`): `health` and `armor` in points, `health_share` and `armor_share` (0 to 1, 100 points are 1),
  `breath_share` (0 to 1, `null` out of water), `money`, `weapon`, `clip`, `ammo`, `wanted`, `hours`,
  `minutes`, and the `area` and `vehicle` names. The value is `null` until the player is in the world. A page that
  draws its own HUD hides the components it replaces with the theme's `game_hud`
  ([UiTheme](../protocol/ui.md#uitheme-0x61)). The values come from the client's own game state and are for display
  only: a resource must never treat them as facts, and the server has its own copy of each.
- **Page to server: typed actions.** An action is a name with up to 16 flat fields of type boolean, number or string
  (`darqlinemp.action`, [ViewAction](../protocol/resources.md#viewaction-0x9c)); the server needs no JSON parser. When
  opening the view, the resource declares the allowed actions and the schema of their fields. The server accepts an
  action only from the open, loaded view of that connection, and only by name, schema, ranges, revision and rate limit.
- **Revision (optimistic concurrency).** The resource raises the view's revision together with a snapshot of its
  canonical state. The bridge stamps each action with the revision of the last snapshot the page received; an action
  with another revision is dropped, so a page never acts on state the resource has already replaced.
- **Status.** The client reports that the page loaded, or a failure: download, integrity, no browser in this client
  build, or a page error ([ViewStatus](../protocol/resources.md#viewstatus-0x9b)). A failure closes the view; the core
  native interface keeps working.
- **Input modes.**
  - `none`: display only.
  - `full`: the view takes the mouse and keyboard while it is open and visible.
  - `regions`: cursor mode. The mouse no longer controls the camera or weapons. The page names the rectangles of its
    panels (`darqlinemp.setInputRegions`); over them the mouse goes to the page, outside them to nobody, or to the
    editor's tool in an edit session. A drag that starts in a panel keeps the mouse until release. The keyboard belongs
    to the page only while one of its input fields has focus, and key bindings do not fire then; otherwise it belongs to
    the game. Esc removes the page's focus.

  While a core widget such as a dialog or the chat input is open above the view, the page receives no input. The
  game's pause menu hides the view and releases input without closing it. Esc never reaches a page that has all of the
  input: it opens the pause menu, so the player can always leave the page and the server. Alt+F4 always reaches the
  game. The client draws no mark of its own over a page: what keeps the player in control is the way out, which no page
  can take, not a label a player learns to ignore. The client never asks for a password or anything else secret in a
  screen of its own, so a page that looks like one has nothing to collect. When the session ends, the page closes at
  once.
- **Cursor.** The client draws one cursor for its own interface and for views, in the accent color of the server's
  theme and at the size the player chose. Over a page it takes the shape the page's CSS `cursor` asks for:
  `default`, `pointer`, `text`, `move` (also `grab` and `grabbing`), the `*-resize` family, `wait` (also `progress`)
  and `not-allowed` (also `no-drop`). Any other value, including `none` and a custom image, shows the arrow. A page
  cannot hide or replace the cursor, and its shape applies only while the pointer is the page's: over its regions,
  during a drag that started there, or anywhere in `full` mode.
- **Closing.** A view closes when the resource closes it (`view:close`), when a new view replaces it, when the resource
  stops or reloads, when the player disconnects, or when the client reports a failure. Each of these releases input and
  destroys the page. A replaced or failed view calls the resource's `on_close` with the reason (`replaced`, `download`,
  `integrity`, `unavailable`, `page`); a view the resource closed itself, a stop and a departure call back nothing. A
  departure reaches the resource as an event instead: `player_disconnect`, or `player_auth_disconnect` for the auth
  resource's login screen of a connection still waiting for login
  ([ADR 0052](0052-auth-gate-preauth.md)).

## Consequences

- New packets on the reliable lane and a public Lua API: `dlmp.open_view` and the view handle.
- A client built without the browser still downloads client files, which its models and audio streams use, and
  answers every view with "no browser in this client build".
- No gameplay logic runs on the client: the page is presentation only, and every decision stays with the resource on
  the server.

## Alternatives considered

- **Files over the game connection's reliable lane.** Discrete events would wait until a download finishes. Rejected.
- **A mandatory separate TCP port.** Every host would have to open a second port number for no gain. Rejected; a
  separate number is optional for hosts who need it (the port is taken, firewall rules), and by default the number is
  the same.
- **Several layered views.** Z-order and input routing between views have no consumer yet. Deferred until a real case.
- **A custom binary tree format both ways, or JSON both ways.** Either more codec code, or a JSON parser with an
  indirect schema on the server. Rejected in favor of JSON down and typed flat fields up.
- **A cache keyed by resource path.** Changing one file would download everything again. Rejected.
- **A page that plays its resource's audio files.** It would be the simplest way to put music behind a sign-in
  screen, but the sound would bypass the player's stream settings and exist only in builds with the browser. Rejected
  in favor of audio streams from the resource's files.
- **One cache shared by all servers.** It saves downloading a file another server already sent, but it lets servers
  track a player across servers and identities, as described above. Rejected.
