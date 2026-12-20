# Hosting

## The server folder

The server uses its working directory as its data folder and does not start unless that folder contains `resources/`.
Everything it reads and writes is stored next to `resources/`:

| Path | Contents |
|---|---|
| `resources/` | The installed resources, one folder per resource. |
| `server.toml` | The [configuration](configuration.md). Optional: every setting has a default. |
| `server_identity.key` | The server's identity key, created on the first start. |
| `server_identity.rotation` | The signed record of identity key rotations, written by `rotate-identity`. |
| `server_secrets.key` | The key that encrypts what resources seal in their storage, created on the first start. |
| `bans.toml` | The ban list, updated when a resource adds or removes a ban. |
| `roles.toml` | Who holds which [role](roles.md), updated when a role is given, taken away or ends. |
| `data/` | Storage for resources that declare `[storage]`. |

Back up `server_identity.key`, `server_identity.rotation`, `server_secrets.key`, `roles.toml` and `data/`. An update replaces the
server binary and never touches these files or `resources/`.

On Unix the server creates the key files, `bans.toml` and `roles.toml` readable by its own user only, and `data/` as a directory
only that user can open. Files and folders that already exist keep their permissions.

### Resources run as trusted code

Install only resources you trust as much as the server binary. A resource cannot open files, processes or sockets of
its own, and it gets a time limit per callback and a memory limit per resource
([Errors and the sandbox](../scripting/errors-and-sandbox.md)). These limits stop mistakes, not attacks: a resource
runs inside the server process, shares its memory with the other resources, and acts with the full authority of the
scripting API over every player. Review a resource from a third party before you put it into `resources/`.

## The identity key

The server signs its responses with the key in `server_identity.key`. A player's launcher remembers the key of each
server it has joined and rejects a server at the same address that presents a different key. Keep this file when you
move or reinstall the server; with a new key, returning players' launchers will refuse to connect.

To replace the key on purpose, for example after a staff change, stop the server and run this in the server folder:

```sh
darqlinemp-server rotate-identity
```

It writes a new `server_identity.key`, keeps the old one as `server_identity.key.old`, and adds a statement to
`server_identity.rotation` in which the old key hands the identity over to the new one. Returning players see both
fingerprints once and choose whether to accept the new key
([Key rotation](../protocol/connection.md#key-rotation)). Keep `server_identity.rotation` with the key file, destroy
`server_identity.key.old` if the old key may have leaked, and give the new key to remote console operators. A server
in the DarqlineMP server list needs its [list entry](listing.md) updated as well. A launcher follows at most two rotations: a player
who was away for three is refused. Without the old key no statement can be made, so a lost key cannot be rotated.

## Ports

| Port | Protocol | Default | Purpose |
|---|---|---|---|
| Game | UDP | 23277 | All game traffic and [voice chat](../protocol/voice.md), encrypted, and the server list queries. |
| Client files | TCP | Same as the game port | Files for resources with [views](../scripting/resources.md#client-files-and-views), downloaded when a player joins. |
| Control channel | TCP | Same as the game port | Encrypted requests: logins with a password and the [remote console](remote-console.md). It may share its port with the client files. |

Open every port in your firewall; with the defaults that is one number for UDP and TCP. Ports given on the command line
override the configuration:
`darqlinemp-server [game_port [client_files_port]]`.

The server asks for 4 MiB receive and send buffers on the game port. A step that sends to every player hands the
system a datagram for each of them at once, and their acknowledgments arrive at once too; a smaller buffer drops some
of either, and a dropped reliable packet or acknowledgment delays delivery by a resend. Linux caps the buffers at
`net.core.rmem_max` and `net.core.wmem_max` (208 KiB by default), and the server logs a warning when it gets less. Raise
the caps on the host, also for a container or a Pterodactyl node:

```sh
printf 'net.core.rmem_max = 8388608\nnet.core.wmem_max = 8388608\n' | sudo tee /etc/sysctl.d/90-darqlinemp.conf
sudo sysctl --system
```

Each TCP connection takes an open file. On Linux the server raises its soft limit of open files to the hard limit at
start and logs a warning when that is below the roughly 3700 its TCP connection limits allow; past it, new connections
fail before those limits are checked. Raise the hard limit with `ulimit -Hn`, `LimitNOFILE=` in a systemd unit or
`ulimits: nofile:` in Docker Compose.

## Console

The server reads commands from standard input:

| Command | Description |
|---|---|
| `help` | Lists the built-in commands. |
| `status`, `uptime`, `version` | Shows the server version, uptime and current state. |
| `perf` | Prints a [performance report](#performance-report) for the time since the previous one. |
| `perf memory` | Prints the live memory of the resources' Lua states (see [Performance report](#performance-report)). |
| `players` | Lists connected players with their accounts and roles, and their addresses for a holder of `players_ip`. |
| `password set <text>`, `password clear` | Sets or removes the join password until the server restarts; `server.toml` is not changed. |
| `resource list` | Lists installed resources and shows which are running. |
| `resource start <name>`, `resource stop <name>`, `resource reload <name>` | Starts, stops or restarts a resource. A start or restart reads the resource's files in the background and answers once the resource runs; a restart whose files fail keeps the running resource. |
| `role list [<target>]`, `role add <target> <role> <minutes> [reason]`, `role remove <target> <role> [reason]` | Lists and changes the roles of accounts; see [Roles and rights](roles.md#handing-out-roles). |
| `shutdown [reason]` | Stops all resources, waits for their pending storage writes and exits. A start or restart still reading its files starts nothing and answers that the server is stopping. |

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

`darqlinemp-server import-map <file> <resource> <map>`, run in the server folder, converts a SA:MP or MTA mapping into a
map of a resource and prints what it left out. See [Importing a mapping](../migration/map-import.md).

## Importing a model

`darqlinemp-server import-model <dff> <resource> <model>`, run in the server folder, converts a DFF file with its TXD
and COL files into a model of a resource, adds it to the resource's `resource.toml` and prints what it left out. See
[Importing models](../migration/model-import.md).

## Performance report

The server always keeps performance counters. The `perf` command prints them, and `[metrics] log_interval_seconds` in
[`server.toml`](configuration.md) writes the same report to the log at a fixed interval. Each report covers the time
since the previous one, whichever of the two printed it, and then resets the counters. Every line starts with
`perf <section>` followed by `key=value` pairs:

| Section | Contents |
|---|---|
| `window` | Length of the period, players past the auth gate, connections still waiting for the auth resource, running resources, their active timers and the memory their Lua states hold (`lua_kib`), garbage not collected yet included. |
| `traffic` | Game packets per second received and sent, in bytes and packets as the game hands them to its connections, and the average and largest bytes and packets per second sent to one connection. A sent packet counts once it left the socket. Server list answers and packets to addresses that are not connected at report time count toward the totals only. |
| `wire` | What the game port put on the network: UDP payload bytes and datagrams per second received and sent, with the encryption's overhead, handshakes, closes and voice, the average and largest bytes and average datagrams per second sent to one connection (its game packets and voice frames), the game packets dropped in the period because the socket did not take them after waiting up to 5 ms for room, or they did not fit one datagram (`dropped`), the frames not sent because the socket's send buffer had no room for them past the quarter kept for reliable packets (`shed`), and the game packets the queue to the server loop dropped for a full share (`in_dropped`; see the protocol's [connection's share](../protocol/connection.md#session-datagrams)). |
| `load` | How busy the server is: the share of the time the loop's steps take, or the busiest sender's work if that is more, smoothed over about half a second, now and at its highest in the period (`busy`, `busy_max`), and the frame share now and at its highest: each viewer gets one in so many frames of a player or vehicle while the server is behind (`frame_share`, `frame_share_max`; 1 is every frame). The load also paces the [join line](../protocol/connection.md#the-join-line). |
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
`DarqlineMP server v0.1.0-alpha.6 (build …), protocol v261`. In the launcher, **Settings** shows the revision of the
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
- **Discord**: every server release is announced in `#announcements` on the
  [DarqlineMP Discord](https://discord.gg/BmXUarnZkZ), with its version, its protocol revision and whether the protocol
  changed. To get these posts in a channel of your own Discord server, use **Follow** in `#announcements`.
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
