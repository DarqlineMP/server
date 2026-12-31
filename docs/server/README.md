# Hosting

## The server folder

Start the server in a directory that contains `resources/`. The server uses this directory for configuration,
keys and local storage. If `resources/` is missing, startup fails.

| Path | Contents |
|---|---|
| `resources/` | The installed resources, one folder per resource. |
| `server.toml` | The [configuration](configuration.md). Optional: every setting has a default. |
| `server_identity.key` | The server's private identity key. The server generates it on first startup. |
| `server_identity.rotation` | The signed record of identity key rotations, written by `rotate-identity`. |
| `server_secrets.key` | The encryption key for secrets stored by resources. The server generates it on first startup. |
| `bans.toml` | The ban list, updated when a resource adds or removes a ban. |
| `roles.toml` | [Role assignments](roles.md). The server updates this file when a role is granted, revoked or expires. |
| `data/` | Local SQLite databases for resources that declare `[storage]`. |

Back up your configuration, resources, keys, rotation records, bans, role assignments and resource data.
If you use [an external database](configuration.md), include it in your backup plan.
Keep the key files private.

On Unix, the server restricts access to newly created key files, `bans.toml`, `roles.toml` and `data/`
to the user running the server. It preserves permissions on existing files and directories.

### Resources run as trusted code

Review third-party resources before installing them. A resource runs inside the server process and can
use the scripting API to affect every player. The [Lua sandbox](../scripting/errors-and-sandbox.md)
limits memory and callback execution time and blocks direct access to files, processes and sockets.
These safeguards help contain programming errors. A malicious resource can still abuse the scripting API.

## The identity key

The server signs its responses with the private key in `server_identity.key`. The launcher remembers
the public key for each server a player joins. Keep the key file when moving or reinstalling the server.
If you replace it without a signed rotation record, returning players cannot reconnect automatically.

To rotate the key, stop the server and run this command in the server directory:

```sh
darqlinemp-server rotate-identity
```

The command saves the previous key as `server_identity.key.old`, generates a new key and appends a signed
record to `server_identity.rotation`. Keep the rotation file with the new key. If the old key may have
leaked, destroy the `.old` copy.

After restarting, give [remote console operators](remote-console.md#connect) **only the new public key**
from the startup log. Never send them `server_identity.key` or its backup. If the server appears in
the DarqlineMP server list, update its [listing](listing.md) too.

Returning players see both fingerprints and choose whether to trust the new key. The launcher can verify
up to two consecutive [rotations](../protocol/connection.md#key-rotation). It rejects a longer chain.
If you lose the old key, you cannot sign a rotation record.

## Ports

| Port | Protocol | Default | Purpose |
|---|---|---|---|
| Game | UDP | 23277 | All game traffic and [voice chat](../protocol/voice.md), encrypted, and the server list queries. |
| Client files | TCP | Same as the game port | Files for resources with [views](../scripting/resources.md#client-files-and-views), downloaded when a player joins. |
| Control channel | TCP | Same as the game port | Encrypted requests: logins with a password and the [remote console](remote-console.md). It may share its port with the client files. |

Open every port in your firewall; with the defaults that is one number for UDP and TCP. Ports given on the command line
override the configuration:
`darqlinemp-server [game_port [client_files_port]]`.

The server requests 4 MiB each for the UDP send and receive buffers. Broadcasting updates to all players
can cause bursts of outgoing packets and incoming acknowledgments. If either buffer fills up, packet loss
can delay reliable messages until the next retransmission.

Linux limits buffer sizes through `net.core.rmem_max` and `net.core.wmem_max`. The server logs a warning
if it receives less than requested. To raise these limits, run the following commands on the host,
including the host of a Docker container or Pterodactyl node:

```sh
printf 'net.core.rmem_max = 8388608\nnet.core.wmem_max = 8388608\n' | sudo tee /etc/sysctl.d/90-darqlinemp.conf
sudo sysctl --system
```

Each TCP connection uses a file descriptor. On Linux, the server raises its soft limit to the hard limit
at startup and warns if the limit is below roughly 3,700 descriptors. A lower limit can cause connections
to fail before the server reaches its own connection limits. Check the hard limit with `ulimit -Hn`.
You can configure it with `LimitNOFILE=` in systemd or `ulimits.nofile` in Docker Compose.

## Console

The server reads commands from standard input:

| Command | Description |
|---|---|
| `help` | Lists the built-in commands. |
| `status`, `uptime`, `version` | Shows the server version, uptime and current state. |
| `perf` | Prints a [performance report](#performance-report) for the time since the previous one. |
| `perf memory` | Prints the live memory of the resources' Lua states (see [Performance report](#performance-report)). |
| `players` | Lists connected players, accounts and roles. Operators with `players_ip` also see IP addresses. |
| `password set <text>`, `password clear` | Sets or removes the join password until the server restarts; `server.toml` is not changed. |
| `resource list` | Lists installed resources and shows which are running. |
| `resource start <name>`, `resource stop <name>`, `resource reload <name>` | Starts, stops or restarts a resource. The server reads files in the background and reports success once the resource is running. If it cannot load the files during a reload, the current resource keeps running. |
| `role list [<target>]`, `role add <target> <role> <minutes> [reason]`, `role remove <target> <role> [reason]` | Lists and changes the roles of accounts; see [Roles and rights](roles.md#handing-out-roles). |
| `shutdown [reason]` | Stops all resources, waits for their pending storage writes and exits. Pending starts and reloads that are still reading files return an error indicating that the server is shutting down. |

Ctrl-C and SIGTERM trigger the same shutdown as `shutdown`. Resources can register their own commands with
[`dlmp.add_console_command`](../../resources/.types/dlmp.lua#dlmp.add_console_command).

The same commands run from another machine through the [remote console](remote-console.md), for the operators the
configuration lists, each line within the rights of the operator's [roles](roles.md). Players run them from the game
with `/rcon <line>`, within the rights of their roles; `password` never runs from the game
([The console from the game](roles.md#the-console-from-the-game)).

## Developer tools

Three more commands of the binary, run in the server folder, check resources without the game:

- `darqlinemp-server test <resource> [filter]` runs the resource's headless tests ([Testing without the game](../guides/testing.md)).
- `darqlinemp-server check-map <resource> [map]` checks the resource's maps as `dlmp.load_map` would.
- `darqlinemp-server mcp` runs a developer server for a coding agent ([Developing with a coding agent](../guides/agents.md)).

## Importing a mapping

`darqlinemp-server import-map <file> <resource> <map>`, run in the server folder, converts a SA:MP or MTA map into a
resource map and lists any objects or settings it skipped. See [Importing a mapping](../migration/map-import.md).

## Importing a model

From the server directory, run `darqlinemp-server import-model <dff> <resource> <model>` to convert a DFF model.
You can also supply TXD textures and COL collision data. The command updates `resource.toml` and reports
anything it could not convert. See
[Importing models](../migration/model-import.md).

## Performance report

The server always keeps performance counters. The `perf` command prints them, and `[metrics] log_interval_seconds` in
[`server.toml`](configuration.md) writes the same report to the log at a fixed interval. Each report covers the time
since the previous one, whichever of the two printed it, and then resets the counters. Every line starts with
`perf <section>` followed by `key=value` pairs:

| Section | Contents |
|---|---|
| `window` | Reporting period, authenticated players, connections awaiting authentication, running resources, active timers and Lua memory in KiB (`lua_kib`), including memory awaiting garbage collection. |
| `traffic` | Incoming and outgoing game traffic in packets and bytes per second, plus average and peak outgoing rates per connection. Outgoing packets count once the socket sends them. Server list responses and traffic to addresses no longer connected at report time contribute only to the totals. |
| `wire` | UDP payload bytes and datagrams per second in both directions, including encryption overhead, handshakes, connection teardown and voice. Per-connection figures cover game packets and voice frames and show average and peak outgoing byte rates and the average outgoing datagram rate. `dropped` counts game packets too large for one datagram or still blocked after 5 ms. `shed` counts skipped frames when only the quarter of the send buffer reserved for reliable traffic remains. `in_dropped` counts incoming packets dropped when the [connection's queue share](../protocol/connection.md#session-datagrams) is full. |
| `load` | Current and peak utilization (`busy`, `busy_max`), smoothed over roughly half a second. The server reports the higher of the main loop's utilization and the busiest sender's. Under load it sends each viewer one in every N player or vehicle frames (`frame_share`, peak `frame_share_max`). A value of 1 means every frame. Load also controls the [join line](../protocol/connection.md#the-join-line). |
| `step` | One line per kind of work the server loop does: a game packet, a server list query, a part of the tick (ten a second, each for a tenth of the players), the 100 ms reliable tick, a voice pass (every 100 ms, and when a speaker starts), resource timers, storage answers, HTTP answers, a console command, `resource start/stop/reload`, a frame of the control channel and the frames flush (every 10 ms). Each line gives the count and the 50th, 95th and 99th percentile and largest duration in milliseconds, then the part of a step spent handing its datagrams to the senders (95th percentile and largest, in milliseconds) and the number of datagrams a step handed over, one for each packet and recipient (95th percentile and largest). |
| `send` | The sender threads, which encrypt the loop's datagrams and hand them to the network, each for its share of the connections: their number (one for each core beyond two the server may use, at most four), the largest share of the period one of them was busy (`busy_max`), and how long the loop's datagrams waited from the step that sent them until they left (50th and 99th percentile and largest, in milliseconds). |
| `lua` | One line per resource that ran Lua code in the period, most time first: the number of calls into its Lua, their total and largest time in milliseconds, and how many took longer than `[metrics] slow_lua_call_ms`. |
| `lua_call` | The five slowest calls of the period, slowest first: the time, the resource, the kind of call (`load` for a script at the resource's start, `event`, `command` for a player's command, `console` for a console command of the resource, `timer`, `callback` for a function called back by a dialog, a menu, an offer, a view, a password job, a storage or HTTP answer or web sign-in, `task` for a task resumed with the answer it waited for, or `export`), its name (the event, command, export or file, the kind of callback or what the task waited for; `-` for a timer) and `at`, the file and line where its function is defined. |
| `reliable` | Reliable events acknowledged by players: the time from sending to acknowledgment (50th and 99th percentile and largest), the 99th percentile and largest queue length of one player with unacknowledged events per 100 ms, the number of resends, and the median and largest retransmission timeout of one player with unacknowledged events per 100 ms. |
| `voice` | Voice chat, when it is on: the players in voice, voice frames and envelope bytes per second received and relayed, and the frames dropped in the period because they were no voice envelope, because the speaker may not transmit (to that target), because they went into a channel the speaker is not in, because they were late or jumped ahead, because the speaker sent faster than real time, or because the relay's queue was full, and the copies the socket did not take or that were held back for game packets: while its send buffer was half full, and for 0.1 s after it refused a datagram. The sealed voice datagrams count in the `wire` line too. |
| `entities` | Vehicles, objects, pickups, labels, blips, markers, gang zones, checkpoints, colshapes and teams that exist right now. |

Percentiles are accurate to about 6 %. A step that takes much longer than the others stalls the whole server, because
the loop handles one thing at a time. A wait in the `send` line that grows toward the frames flush interval (10 ms)
means the senders fall behind; the load then thins frames, as it does for a busy loop. If the counts in `entities` or the live Lua memory keep growing while the number
of players stays the same, a resource is leaking.

`lua_kib` in the `window` line includes garbage the collector has not freed yet, so it rises and falls with the
collector's pace. The `perf memory` command gives the live memory instead: it runs a full garbage collection in every
running resource's Lua state and prints `perf memory lua_live_kib=<KiB> lua_gc_ms=<ms>`, the second value being how
long the collection paused the server. It does not end the report's period. With large resources the collection takes
tens of milliseconds, so use it for leak checks rather than at a fixed interval.

The `lua` and `lua_call` lines show which resource and which call took a slow step. A call's time is its own: an
exported function it called counts for the resource that exports it, so the totals of the resources add up to the time
the server spent in Lua. Lua collects garbage in small steps while a resource allocates, and that time counts toward the
call that allocated. A call longer than `[metrics] slow_lua_call_ms` (50 ms by default) is also logged as a warning
that names the resource, the call and its place in the code; after five such warnings the log takes at most one every
five seconds, and the next warning that passes says how many were left out.

## Release downloads

Each release on the [releases page](https://github.com/DarqlineMP/server/releases) has these files:

| File | Contents |
|---|---|
| `darqlinemp-server-<version>-linux-x86_64.tar.gz` | The server for Linux with glibc 2.35 or newer, an example `server.toml` and the licenses. |
| `darqlinemp-server-<version>-windows-x64.zip` | The same for Windows. |
| `darqlinemp-resources-<version>.tar.gz`, `.zip` | The starter resources, in two formats: extracted into the server folder, either gives `resources/`. |
| `SHA256SUMS` | The checksums of the files above. |

Extract the server archive, extract the resources archive into the same folder, and start the server there. To update
the server, replace its binary. The starter resources are versioned separately, so an update never overwrites resources
you changed: take a resource from a newer archive only when you want its new version.

The release workflow attests every file it builds. To check that a download was built from this repository, run
`gh attestation verify <file> --repo DarqlineMP/server`.

## Docker

The image `ghcr.io/darqlinemp/server` holds the server and its licenses, but no resources. The `<version>` tag is one
release, and `alpha` follows the newest alpha. `/srv/darqlinemp` in the container is the server folder: mount a folder
that contains `resources/` there.

```sh
mkdir server && tar -xzf darqlinemp-resources-<version>.tar.gz -C server && sudo chown -R 1000:1000 server
docker run -d --name darqlinemp -p 23277:23277/udp -p 23277:23277/tcp -v ./server:/srv/darqlinemp \
  ghcr.io/darqlinemp/server:alpha
```

The server runs as uid 1000 and writes its key files and storage into the folder, so that user needs write access to
it; alternatively, run the container with `--user` set to the folder's owner. Pulling a newer image updates only the
server. [`packaging/compose.yaml`](../../packaging/compose.yaml) is the same setup for Docker Compose; it keeps the
server log to five files of 20 MB.

Configure the server with a `server.toml` in the folder or with `DARQLINEMP_*` environment variables
(`-e DARQLINEMP_NAME="My server"`). If you set a separate client files port or control port, publish it too with
`-p <port>:<port>/tcp`. `docker stop` shuts the server down cleanly. To verify the image, run
`gh attestation verify oci://ghcr.io/darqlinemp/server:<version> --repo DarqlineMP/server`; to build it yourself, run
`docker build -t darqlinemp-server .` in the repository.

On Linux, `--network host` instead of `-p` saves CPU: the server sends a datagram per player and event, and Docker's
port mapping makes each of them pass the network stack twice. With the host's network, open the game port in the host's
firewall yourself.

## Pterodactyl

Import [`packaging/egg-darqlinemp.json`](../../packaging/egg-darqlinemp.json) in the panel (**Admin** → **Nests** →
**Import Egg**) and create a server from it with one allocation: its port carries the game over UDP and the client files
and the control channel over TCP. The installation adds the starter resources of the release named in **Resources
version**, after checking the archive against the release's `SHA256SUMS`; a download that doesn't match stops it. Reinstalling adds the resources that are missing and keeps the ones that are there. The egg's variables set
the matching `DARQLINEMP_*` environment variables, and the panel's stop button runs the console command `shutdown`.

## Versions and compatibility

A client can only join a server that uses the same protocol revision. During the alpha, most client releases change the
protocol, so a server stays joinable only if you update it together with the client. Players get a new client the next
time they start the launcher. From then on they can't join a server on the old revision, and the server list hides it
as incompatible.

The server prints its version and protocol revision when it starts and on the `version` command:
`DarqlineMP server v0.1.0-alpha.7 (build …), protocol v271`. In the launcher, **Settings** shows the revision of the
installed client, and a server's details show the server's revision next to it. The [protocol](../protocol/README.md)
documents the current revision.

Each server release comes out shortly before the client release that uses its revision, so the newest server release
matches the client that players get next. Update once the launcher installs that client (**Settings** shows its
revision): until then, players still run the previous client and can't join the new server. When a client release
changes the protocol, its notes on the [client releases page](https://github.com/DarqlineMP/releases/releases) name the
server version it plays on; a client release that names none plays on the same servers as the release before it.

### Following releases

- **GitHub**: on [DarqlineMP/server](https://github.com/DarqlineMP/server), choose **Watch** → **Custom** →
  **Releases** to get a notification for every server release.
- **Discord**: every server release is announced in `#dev-updates` on the
  [DarqlineMP Discord](https://discord.gg/BmXUarnZkZ), with its version, its protocol revision and whether the protocol
  changed.
- **Docker image**: the `alpha` tag always points to the newest alpha, while a `<version>` tag never changes. Pin a
  version tag if you want to choose when to update.

### Updating

Every method below replaces only the server: your `server.toml`, the key files, the ban list, the resources and their
storage stay as they are. The starter resources of a release are written for the Lua API of the same release: if one
of your resources fails to start after an update, compare it with the same resource in the new resources archive.

- **Release archives**: stop the server with `shutdown`, replace the binary with the one from the new server archive and
  start it again.
- **Docker**: run `docker pull ghcr.io/darqlinemp/server:alpha`, then shut the server down and remove its container with
  `docker stop darqlinemp && docker rm darqlinemp` and start it again with the same `docker run` command. With a
  version tag, run it with the new tag instead.
- **Docker Compose**: run `docker compose pull` and then `docker compose up -d` next to `compose.yaml`; with a version
  tag, change the tag in `compose.yaml` first.
- **Pterodactyl**: restart the server in the panel. Wings pulls the egg's image, `ghcr.io/darqlinemp/server:alpha`,
  every time it starts a server, so a restart runs the newest release. If the pull fails, Wings starts the copy of the
  same tag that the node already has, so run `version` in the console after the restart to check the revision.
  Reinstalling the server is only needed to add starter resources that are missing, and it keeps the ones that are
  there.
