# Run a server

This guide shows you how to build a DarqlineMP server from source on Windows or Linux and join it locally.
For [release downloads](../server/README.md#release-downloads), Docker or Pterodactyl, see [Hosting](../server/README.md).

## Build and start

Install Git and Rust. The minimum Rust version is listed under `rust-version` in [Cargo.toml](../../Cargo.toml).

```sh
git clone https://github.com/DarqlineMP/server.git
cd server
cargo build --release --locked
```

Start the server from the `server` directory so it can find `resources/`. Choose the command for your platform.

| Platform | Command |
|---|---|
| Linux | `./target/release/darqlinemp-server` |
| Windows (PowerShell) | `.\target\release\darqlinemp-server.exe` |

By default, the server starts `accounts` and the `demo` freeroam game mode. Wait for the log message
`DarqlineMP server listening on`. It lists the addresses and ports for the game, client files and control channel.

## Connect to it

In the DarqlineMP launcher, select **Direct connect** and enter `127.0.0.1:23277` to join from the same computer.
If you passed a different game port on the command line, use that port instead. For example, if you started
the server with `./target/release/darqlinemp-server 7777`, enter `127.0.0.1:7777`.

Players on other computers need the server's reachable address and game port. Allow UDP traffic for the game
and TCP traffic for client files and the control channel. All three use port 23277 by default.
See [Ports](../server/README.md#ports) if you configure them separately.

The game client and server must use the same protocol revision. See [Versions and compatibility](../server/README.md#versions-and-compatibility)
for help choosing a release.

## Next steps

- [Your first resource](first-resource.md): write an event handler and a command.
- [Configuration](../server/configuration.md): set the server name, player slots, password, ports and startup
  resources.
- [Hosting](../server/README.md): server files, the identity key, the console and updates.
