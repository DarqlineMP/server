# Remote console

Use the remote console to run [server commands](README.md#console) from another computer.
The client verifies the server's public key before sending credentials over the encrypted
[control channel](../protocol/control-channel.md). Remote access is disabled until you configure an operator.

## Add an operator

1. Generate an operator token. Save the token now. The command displays it only once.

   ```sh
   darqlinemp-server operator-token night-shift
   ```

2. Add the following entries to [`server.toml`](configuration.md). Replace `…` with the `token_sha256` hash
   from the command output. Keep the token itself out of the file. This example uses a limited role
   in place of the generated `owner` role.

   ```toml
   [roles.night-watch]
   rank = 20
   rights = ["players", "info", "demo:ban", "demo:unban"]

   [[operators]]
   name = "night-shift"
   token_sha256 = "…"
   roles = ["night-watch"]
   ```

   Each built-in command or subcommand requires a specific [right](roles.md#rights). Resources specify
   the right required for each console command they register. At most one assigned role can have a rank.
   A role with `rights = ["*"]` grants access to every command, including `shutdown`, `resource` and `password`.
   The server rejects entries that use the obsolete `allow` key.

3. Restart the server and give the token to the operator over a private channel.

You can configure up to 16 operators. To revoke access, remove the operator's entry and restart the server.
To replace a token, generate a new one, update the hash, restart the server and deliver the new token privately.

## Connect

Set `DARQLINEMP_RCON_TOKEN` to the operator's 64-digit hexadecimal token. In Bash, you can enter it
at a hidden prompt. Replace the example address and enter the server's public key when prompted.

```bash
read -rsp 'Operator token: ' DARQLINEMP_RCON_TOKEN
echo
export DARQLINEMP_RCON_TOKEN
read -rp 'Server public key: ' server_key
darqlinemp-server rcon play.example.org:23277 "$server_key" night-shift players
unset DARQLINEMP_RCON_TOKEN
```

The general command syntax is `darqlinemp-server rcon <host:port> <server-key> <operator> [command ...]`.

| Argument | Value |
|---|---|
| `host:port` | The server's address and its control port: the game port's number unless `control_port` is set. |
| `server-key` | The 64 hexadecimal digits after `key` in the startup log (`server identity … (key …)`). Use the public key, not the fingerprint. |
| `operator` | The operator's name from `server.toml`. |
| `command ...` | One console line to run. Without it, the client reads lines from standard input until it ends. |

The client reads the token from the environment, so it does not appear in the command line.
If the public key does not match, the client disconnects before sending the token or any commands.

The client prints the same response as the local console. For resource commands, this includes output
from `print`. An exit code of 0 means the last command succeeded.

## Limits

- Commands must be 1–1,024 bytes long. The server truncates responses at 60,000 bytes.
- Each operator can send a burst of 20 commands, then 10 per second.
- The server closes connections after 15 minutes without input.
- After five failed attempts in a minute, the server blocks the address for the rest of that minute.
- Each address can open a burst of 20 connections, then one per second, with up to eight active at once.
  Local connections are exempt. If you use a local proxy or tunnel, enforce connection limits there.

## Audit

The server logs each command with the operator's name, source address and outcome.
If the operator lacks the required right, the server rejects the command and logs a warning.

```
INFO [AUDIT] remote console operator=night-shift address=203.0.113.7 command="ban 5 60" outcome=Success
WARN [AUDIT] remote console operator=night-shift address=203.0.113.7 command="shutdown" outcome=Forbidden
```

The server quotes commands and escapes characters that could introduce extra log lines or fields.
It redacts arguments after `password set`, other forms of `password` and `login`.
Resource commands can log their arguments, so never pass secrets to them.
For `resource start`, supply a folder name under `resources/` without a path.

## Writing a client

The console client is a thin wrapper over the channel. Any TLS 1.3 stack that can pin a certificate's public key can
implement the [operator role](../protocol/control-channel.md#open-0x01) and the
[`operator` consumer](../protocol/control-channel.md#operator-consumer-2).
