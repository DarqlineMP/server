# DarqlineMP Server

The open-source game server of DarqlineMP, a multiplayer platform for Grand Theft Auto: San Andreas – The Definitive
Edition. The server owns the game state: players, vehicles, weapons, health and the world. Game modes are Lua
resources that run inside it. The game client is a separate, closed-source program; it talks to this server over the
protocol documented in [`docs/protocol/`](docs/protocol/README.md).

DarqlineMP is in alpha. The protocol and the Lua API still change between releases, and a client only connects to a
server of the same protocol revision.

## Running a server

You need Rust (the version in `rust-version` of [`Cargo.toml`](Cargo.toml) or newer) on Windows or Linux.

```sh
cargo build --release --locked
target/release/darqlinemp-server            # Linux; game port 23277 (UDP), client files on TCP 23277
.\target\release\darqlinemp-server.exe      # Windows, in PowerShell
```

[Run a server](docs/start/README.md) covers building it from source and joining it; [Hosting](docs/server/README.md) the files the server
keeps, its identity key, ports and console; [`server.toml`](server.toml) lists every setting.

## Writing game modes

A game mode is one or more Lua resources in `resources/<name>/`, each with a `resource.toml` manifest. The bundled
resources are a good starting point:

- `hello` is the example from [Your first resource](docs/start/first-resource.md).
- `demo` is a freeroam game mode that uses the API the way game modes are meant to.
- `sandbox` adds chat commands for testing each API feature manually. It gives any player vehicles, weapons and money,
  so do not run it on a public server.
- `map_editor` is an in-game map editor.
- `local_chat` limits chat to the players nearby, with whisper, shout and global chat commands. Run it with a game
  mode that does not handle chat itself.
- `accounts` signs players in with accounts tied to their launcher installation.
- `model_showcase` places one example of each kind of model a resource can bring: see its
  [README](resources/model_showcase/README.md).
- `screen_showcase` shows the resource's own web pages and camera views on surfaces in the world: see its
  [README](resources/screen_showcase/README.md).

The documentation site [docs.darqline.com](https://docs.darqline.com) is built from `docs/`.

- [`docs/scripting/`](docs/scripting/README.md) explains resources, elements, events, errors and the sandbox;
  [`docs/guides/`](docs/guides/chat-and-commands.md) walks through the bundled resources;
  [`docs/migration/`](docs/migration/README.md) maps game modes from other multiplayer platforms to DarqlineMP.
- [`resources/.types/dlmp.lua`](resources/.types/dlmp.lua) is the API reference, written as Lua Language Server
  annotations; [`.luarc.json`](.luarc.json) configures the language server to use it.
- [`resources/view_preact/`](resources/view_preact/README.md) is a template for a resource view built with Vite,
  TypeScript and Preact; [`resources/.types/darqlinemp.d.ts`](resources/.types/darqlinemp.d.ts) types the page API.
- [`examples/web-auth-provider/`](examples/web-auth-provider/README.md) is a minimal web sign-in provider for the
  `accounts` resource.
- [`examples/migration-deathmatch/`](docs/migration/example.md) is a small Pawn game mode and its port to a resource.
- [`examples/zone-capture/`](docs/guides/testing.md) is a small game mode with headless tests, the example of the
  testing and coding agent guides.

## Repository layout

| Path | Contents |
|---|---|
| `src/` | the server crate: the `darqlinemp-server` binary and the `dlmp_server` library |
| `resources/` | the Lua resources that ship with the server and the API reference |
| `docs/protocol/` | the wire protocol and its golden examples in `docs/fixtures/protocol/` |
| `docs/start/`, `docs/server/` | running and hosting a server |
| `docs/scripting/`, `docs/guides/`, `docs/migration/` | the Lua scripting guide, walkthroughs and the migration mapping |
| `docs/api/` | the API reference pages, built from `resources/.types/dlmp.lua` |
| `docs/adr/` | architecture decisions: what was decided about the server, the protocol and the SDK, and why |
| `docs/.vitepress/` | the documentation site ([VitePress](https://vitepress.dev)) |
| `examples/` | programs that work with the server from outside, and example resources for the guides |

## Development

```sh
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
stylua --check resources
```

`cargo test` also checks that the codec still produces the golden protocol examples byte for byte.

The documentation site needs Node.js 22 or newer:

```sh
cd docs
npm ci
npm run dev      # a local preview that reloads on edits
npm run build    # the static site in .vitepress/dist
```

See [CONTRIBUTING.md](CONTRIBUTING.md) before you open a pull request, and [SECURITY.md](SECURITY.md) to report a
vulnerability.

## License

| Path | License |
|---|---|
| everything not listed below | [Mozilla Public License 2.0](LICENSE) |
| `resources/` | [MIT](resources/LICENSE) |
| `docs/` | [Creative Commons Attribution 4.0](docs/LICENSE) |

Copyright 2026 darkstussy and DarqlineMP contributors. Attribution for the documentation: "DarqlineMP".

The licenses cover the code and the documentation, not the DarqlineMP name or logo: see [TRADEMARKS.md](TRADEMARKS.md).

DarqlineMP is an independent, non-commercial project. It is not affiliated with, endorsed or sponsored by Rockstar
Games or Take-Two Interactive. Grand Theft Auto and Grand Theft Auto: San Andreas are trademarks of Take-Two
Interactive Software, Inc. You need your own legal copy of the game to use DarqlineMP.
