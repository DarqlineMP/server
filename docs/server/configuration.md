# Configuration

The server reads [`server.toml`](../../server.toml) once at startup, from the folder that contains `resources/`. The
copy in the repository is the reference: it lists every setting with its default value, valid range and environment
variable.

- A missing file or key uses the default value.
- Environment variables (`DARQLINEMP_*`) override the file, and ports given on the command line override both.
- An unknown key, a value of the wrong type or a value out of range prevents the server from starting, so a typo never
  goes unnoticed.
- `name` is the server name shown in the launcher's server list.
- `[network] max_connections_per_ip` limits how many players may connect from one address (5 by default; local
  connections have no limit). Raise it when many players share one address, such as a LAN event behind one router.
- `[network] connection_attempts_per_minute` limits how fast one address may start new connections: 5 at once, then
  this many per minute (30 by default; local connections have no limit). The game port completes twice as many
  encrypted handshakes for one address, 10 at once. Raise it together with
  `max_connections_per_ip` when many players join from one address at the same time.
- `[network] limit_local_connections` gives connections from this machine (loopback) the limits of any other address.
  It is off by default, so bots and local clients run without limits. Turn it on when a tunnel or a proxy on the same
  machine forwards the players: they all arrive from loopback. Every player then shares one address, so the limits
  per address count them together and a ban of that address turns them all away; the server log warns once about this
  when the first local connection arrives while the setting is off.
- `[network] control_port` moves the [secure control channel](../protocol/control-channel.md) to a TCP port of its
  own. By default it shares the game port's number with the client files.
- `[voice]` controls [voice chat](../protocol/voice.md), which travels on the game port: `enabled` turns it on or
  off and `distance` is how far a voice carries by default, in meters (5..200). A
  game mode can mute single players with `player:set_voice_muted`, give a player's voice its own distance with
  `dlmp.set_voice_distance` and put players into team or radio channels with `dlmp.create_voice_channel`.
- `[[operators]]` lists who may use the [remote console](remote-console.md) and which commands each may run. Without
  an entry the remote console is closed.
- `[resources] startup` lists the resources that start with the server; see
  [Resources](../scripting/resources.md#startup-list-and-console).
- `[auth]` names the resource that decides who may join. The bundled `accounts` resource keeps one profile per launcher
  installation.
- `[metrics] log_interval_seconds` writes the [performance report](README.md#performance-report) to the log at that
  interval; 0 turns it off.

[ADR 0050](../adr/0050-server-config-file.md) explains the design of the file.

## Default file

<<< @/../server.toml
