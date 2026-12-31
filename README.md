# DarqlineMP Server

DarqlineMP is a multiplayer platform for Grand Theft Auto: San Andreas – The Definitive Edition.
This repository contains the open-source server and sample Lua game modes. The server manages players,
vehicles, weapons and the game world. The closed-source client communicates with the server over
[the DarqlineMP protocol](docs/protocol/README.md).

DarqlineMP is in alpha. The Lua API and protocol may change between releases.
The client and server must use the same protocol revision.

## Running a server

For release downloads, Docker and Pterodactyl, see [Hosting](docs/server/README.md).
To build from source on Windows or Linux, install the Rust version specified by
`rust-version` in [Cargo.toml](Cargo.toml) or newer. From the repository root, run `cargo build --release --locked`.

| Platform | Start command |
|---|---|
| Linux | `./target/release/darqlinemp-server` |
| Windows (PowerShell) | `.\target\release\darqlinemp-server.exe` |

See [Run a server](docs/start/README.md) to connect to your server and [Configuration](docs/server/configuration.md)
to change the defaults in [server.toml](server.toml).

## Writing game modes

A game mode is one or more Lua resources in `resources/<name>/`, each with a `resource.toml` manifest. The bundled
resources are a good starting point:

- `hello` is the example from [Your first resource](docs/start/first-resource.md).
- `demo` is the default freeroam game mode.
- `sandbox` adds chat commands for testing each API feature manually. It gives any player vehicles, weapons and money,
  so do not run it on a public server.
- `map_editor` is an in-game map editor.
- `local_chat` limits chat to the players nearby, with whisper, shout and global chat commands. Run it with a game
  mode that does not handle chat itself.
- `accounts` signs players in with accounts tied to their launcher installation.
- [`model_showcase`](resources/model_showcase/README.md) demonstrates custom models, collision, textures and effects.
- [`screen_showcase`](resources/screen_showcase/README.md) displays web pages and live camera feeds on objects.

The [documentation site](https://docs.darqline.com) is built from `docs/`. These pages and examples will help
you get started.

- [Lua scripting](docs/scripting/README.md) covers resources, elements, events, errors and the sandbox.
- [Guides](docs/guides/chat-and-commands.md) walk through the bundled resources.
- [Migration](docs/migration/README.md) explains how to port game modes from other platforms.
- [Lua API definitions](resources/.types/dlmp.lua) provide editor completions and type checks.
  [`.luarc.json`](.luarc.json) configures the Lua Language Server to use them.
- [`view_preact`](resources/view_preact/README.md) is a Vite, TypeScript and Preact template for resource views.
  [`darqlinemp.d.ts`](resources/.types/darqlinemp.d.ts) defines the page API.
- [`web-auth-provider`](examples/web-auth-provider/README.md) demonstrates web sign-in with the `sandbox` resource.
- [`migration-deathmatch`](docs/migration/example.md) compares a Pawn game mode with its Lua port.
- [`zone-capture`](docs/guides/testing.md) includes headless tests and serves as the example in the testing
  and coding agent guides.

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
