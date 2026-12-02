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
| `data/` | Storage for resources that declare `[storage]`. |

Back up `server_identity.key`, `server_identity.rotation`, `server_secrets.key` and `data/`. An update replaces the
server binary and never touches these files or `resources/`.

On Unix the server creates the key files and `bans.toml` readable by its own user only, and `data/` as a directory
only that user can open. Files and folders that already exist keep their permissions.

### Resources run as trusted code

Install only resources you trust as much as the server binary. A resource cannot open files, processes or sockets of
its own, and it gets a time limit per callback and a memory limit per resource
([Errors and the sandbox](../scripting/errors-and-sandbox.md)). These limits stop mistakes, not attacks: a resource
runs inside the server process, can hold the server in a single long library call, and acts with the full authority of
the scripting API over every player. Review a resource from a third party before you put it into `resources/`.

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
in the DarqlineMP server list needs its list entry updated as well. A launcher follows at most two rotations: a player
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

The server asks for a 4 MiB receive buffer on the game port: when every player gets packets in the same step, their
acknowledgments arrive at once, and a smaller buffer drops some of them, which delays delivery by a resend. Linux caps
the buffer at `net.core.rmem_max` (208 KiB by default), and the server logs a warning when it gets less. Raise the cap
on the host, for a container too:

```sh
echo 'net.core.rmem_max = 8388608' | sudo tee /etc/sysctl.d/90-darqlinemp.conf && sudo sysctl --system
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
| `players` | Lists connected players. |
| `password set <text>`, `password clear` | Sets or removes the join password until the server restarts; `server.toml` is not changed. |
| `resource list` | Lists installed resources and shows which are running. |
| `resource start <name>`, `resource stop <name>`, `resource reload <name>` | Starts, stops or restarts a resource. A start or restart reads the resource's files in the background and answers once the resource runs; a restart whose files fail keeps the running resource. |
| `shutdown [reason]` | Stops all resources, waits for their pending storage writes and exits. |

Ctrl-C and SIGTERM trigger the same shutdown as `shutdown`. Resources can register their own commands with
[`dlmp.add_console_command`](../../resources/.types/dlmp.lua#dlmp.add_console_command).

The same commands run from another machine through the [remote console](remote-console.md), for the operators the
configuration lists.

## Developer tools

Three more commands of the binary, run in the server folder, check resources without the game:

- `darqlinemp-server test <resource> [filter]` runs the resource's headless tests ([Testing without the game](../guides/testing.md)).
- `darqlinemp-server check-map <resource> [map]` checks the resource's maps as `dlmp.load_map` would.
- `darqlinemp-server mcp` runs a developer server for a coding agent ([Developing with a coding agent](../guides/agents.md)).

## Importing a mapping

`darqlinemp-server import-map <file> <resource> <map>`, run in the server folder, converts a SA:MP or MTA mapping into a
map of a resource and prints what it left out. See [Importing a mapping](../migration/map-import.md).

## Performance report

The server always keeps performance counters. The `perf` command prints them, and `[metrics] log_interval_seconds` in
[`server.toml`](configuration.md) writes the same report to the log at a fixed interval. Each report covers the time
since the previous one, whichever of the two printed it, and then resets the counters. Every line starts with
`perf <section>` followed by `key=value` pairs:

| Section | Contents |
|---|---|
| `window` | Length of the period, players past the auth gate, connections still waiting for the auth resource, running resources, their active timers and the live memory of their Lua states. The report runs a full garbage collection in every Lua state first, so garbage not collected yet does not hide a leak; the collection pauses the server for a few milliseconds. |
| `traffic` | Game packets per second received and sent, in bytes and packets as the game hands them to its connections, and the average and largest bytes and packets per second sent to one connection. Server list answers and packets to addresses that are not connected at report time count toward the totals only. |
| `wire` | What the game port put on the network: UDP payload bytes and datagrams per second received and sent, with the encryption's overhead, handshakes, closes and voice, the average and largest bytes and average datagrams per second sent to one connection (its game packets and voice frames), and the game packets dropped in the period because the socket did not take them (on Windows, after waiting up to 5 ms for room) or they did not fit one datagram. |
| `step` | One line per kind of work the server loop does: a game packet, a server list query, the 1-second tick, the 100 ms reliable tick, resource timers, storage answers, HTTP answers, a console command, `resource start/stop/reload` and a frame of the control channel. Each line gives the count and the 50th, 95th and 99th percentile and largest duration in milliseconds, then the part of a step spent handing datagrams to the network (95th percentile and largest, in milliseconds) and the number of datagrams a step sent (95th percentile and largest). |
| `reliable` | Reliable events acknowledged by players: the time from sending to acknowledgment (50th and 99th percentile and largest), the 99th percentile and largest queue length of one player per 100 ms, the number of resends, and the median and largest retransmission timeout of one player per 100 ms. |
| `voice` | Voice chat, when it is on: the players in voice, voice frames and envelope bytes per second received and relayed, and the frames dropped in the period because they were no voice envelope, because the speaker may not transmit (to that target), because they went into a channel the speaker is not in, because they were late or jumped ahead, because the speaker sent faster than real time, or because the relay's queue was full, and the copies the socket did not take or that were held back for game packets: while its send buffer was half full, and for 0.1 s after it refused a datagram. The sealed voice datagrams count in the `wire` line too. |
| `entities` | Vehicles, objects, pickups, labels, blips, markers, gang zones, checkpoints, colshapes and teams that exist right now. |

Percentiles are accurate to about 6 %. A step that takes much longer than the others stalls the whole server, because
the loop handles one thing at a time. If the counts in `entities` or the Lua memory keep growing while the number of
players stays the same, a resource is leaking.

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

A client can only join a server that uses the same protocol revision; the `version` command prints the server's
revision. When a launcher update moves players to a new revision, update the server as well. The
[protocol](../protocol/README.md) documents the current revision.
