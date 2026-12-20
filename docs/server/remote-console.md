# Remote console

The remote console runs [console commands](README.md#console) on a server from another machine. It uses the server's
[secure control channel](../protocol/control-channel.md): an encrypted connection that reaches only the server whose
identity key you name. Nobody can use it until the configuration lists an operator.

## Add an operator

1. Make a token. The command prints the token once and the configuration entry for it:

   ```sh
   darqlinemp-server operator-token night-shift
   ```

2. Paste the entry into [`server.toml`](configuration.md) and name the operator's roles:

   ```toml
   [roles.night-watch]
   rank = 20
   rights = ["players", "info", "demo:ban", "demo:unban"]

   [[operators]]
   name = "night-shift"
   token_sha256 = "…"
   roles = ["night-watch"]
   ```

   The rights of the roles decide which lines the operator may run: each of the server's commands and subcommands
   needs a right of its own, and a resource's console command needs the right the resource named for it
   ([Roles and rights](roles.md#rights)). A role with `rights = ["*"]` runs every command, including `shutdown`,
   `resource` and `password`. At most one of the roles has a rank. An entry with the former `allow` key does not load.

3. Restart the server and give the token to the operator over a private channel.

The server stores only the SHA-256 of the token. To revoke an operator, remove the entry and restart; to replace a
token, make a new one. Up to 16 operators can be listed.

## Connect

```sh
export DARQLINEMP_RCON_TOKEN=<token>
darqlinemp-server rcon <host:port> <server-key> <operator> [command ...]
```

| Argument | Value |
|---|---|
| `host:port` | The server's address and its control port: the game port's number unless `control_port` is set. |
| `server-key` | The server's identity key, 64 hex digits. The server prints it at start (`server identity … (key …)`). |
| `operator` | The operator's name from `server.toml`. |
| `command ...` | One console line to run. Without it, the client reads lines from standard input until it ends. |

The token is read from the `DARQLINEMP_RCON_TOKEN` environment variable, so it does not appear in the process list.
The client prints the console's answer and exits with 0 when the last command succeeded.

```console
$ darqlinemp-server rcon play.example.org:23277 e9a6…26a6 night-shift players
2 player(s):
  id=0 name=Carl skin=0 alive=true spawned=true
  id=1 name=Ryder skin=271 alive=true spawned=true
```

The client refuses to talk to a server that does not hold the key you gave, so a wrong address or a server posing as
yours gets neither the token nor a command.

A command answers a remote operator with the text it would write to the local console. A resource's console command
answers with what it printed with `print`.

## Limits

- An operator's line is 1..1024 bytes; an answer longer than 60000 bytes is cut.
- An operator may send 20 lines at once, then 10 per second.
- A connection that sends nothing for 15 minutes is closed.
- After 5 refused attempts within a minute, an address is turned away until the minute is over.
- An address may open 20 connections at once, then one per second, and hold 8 at a time. The server's own machine is
  not limited, so behind a local proxy or tunnel every operator counts as the server's machine: limit them there.

## Audit

Every remote line is written to the server log with the operator, the address it came from and how it ended; a line
the operator's rights do not allow is answered `Forbidden` and logged as a warning:

```
INFO [AUDIT] remote console operator=night-shift address=203.0.113.7 command="ban 5 60" outcome=Success
WARN [AUDIT] remote console operator=night-shift address=203.0.113.7 command="shutdown" outcome=Forbidden
```

The command is quoted, and a character that could pass for another line or field is escaped. Nothing typed after
`password set`, or after `password` or `login` in another form, is logged. A resource's console command is logged with its arguments, so do not pass secrets as
arguments to one. `resource start` takes the name of a folder in `resources/`, never a path.

## Writing a client

The console client is a thin wrapper over the channel. Any TLS 1.3 stack that can pin a certificate's public key can
implement the [operator role](../protocol/control-channel.md#open-0x01) and the
[`operator` consumer](../protocol/control-channel.md#operator-consumer-2).
