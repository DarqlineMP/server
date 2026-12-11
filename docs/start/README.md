# Run a server

A DarqlineMP server is a single program plus a `resources/` folder of Lua game modes. It runs on Windows and Linux:
from a release download, in Docker, under Pterodactyl or built from source. [Hosting](../server/README.md#release-downloads)
covers the downloads, the Docker image and the Pterodactyl egg; this page builds the server from source.

## Build and start

You need Rust, at least the version in `rust-version` of [`Cargo.toml`](../../Cargo.toml).

```sh
git clone https://github.com/DarqlineMP/server.git
cd server
cargo build --release --locked
```

Start it on Linux:

```sh
target/release/darqlinemp-server            # game port 23277 (UDP), client files on TCP 23277
target/release/darqlinemp-server 7777       # a different game port
```

or on Windows, in PowerShell:

```powershell
.\target\release\darqlinemp-server.exe
.\target\release\darqlinemp-server.exe 7777
```

The server looks for `resources/` in its working directory, so start it from the repository root or from a folder with
the same layout (see [Hosting](../server/README.md)). With the default configuration it starts the `demo` resource, a
freeroam game mode, and the `accounts` library it uses, and logs `listening on` when it is ready for players.

## Connect to it

Players connect through the DarqlineMP launcher with **Direct connect** and `host:port`, for example `127.0.0.1:23277`
for a server on the same computer. A client can only connect to a server with the same protocol revision, so run the
server release that matches your launcher.

For players on other computers, open the game port for UDP and the client files and control ports for TCP (all three
are one number unless you configure otherwise).

## Next steps

- [Your first resource](first-resource.md): write an event handler and a command.
- [Configuration](../server/configuration.md): set the server name, player slots, password, ports and startup
  resources.
- [Hosting](../server/README.md): server files, the identity key, the console and updates.
