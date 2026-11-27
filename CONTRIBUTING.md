# Contributing

Thank you for helping with the DarqlineMP server. Bug reports, fixes, documentation and Lua improvements are welcome.

## Before you start

- **Bugs:** open an issue with the server version (`version` in the console), what you did, what you expected and what
  happened, and the server log around it.
- **Larger changes:** open an issue first and describe the problem you want to solve. The server, the protocol and the
  closed game client move together, so a change that needs a new packet or field, or a different authority over some
  state, is planned together with the client; a pull request for it alone cannot be merged.
- **Security issues** are never reported in public issues: see [SECURITY.md](SECURITY.md).

## Pull requests

- Keep one change per pull request, with a test when the change is in Rust (`cargo test` runs them all) and a clear
  description of what changes for a server owner or a resource author.
- Run the checks CI runs:

  ```sh
  cargo fmt --check
  cargo clippy --all-targets -- -D warnings
  cargo test
  stylua --check resources
  ```

- Write code comments and documentation in US English. A comment says what the code cannot: the reason for a
  non-obvious choice, an invariant, a trap. Update the documentation in `docs/` when behavior changes.
- New dependencies need a reason; their licenses must pass `cargo deny check` ([`deny.toml`](deny.toml)).

This repository is published from the maintainer's development repository. An accepted pull request is squash-merged
here and carried over there; later updates arrive as release commits.

## Contributor License Agreement

Before your first pull request can be merged you sign the DarqlineMP Contributor License Agreement: the CLA Assistant
bot comments on the pull request with a link, and signing takes one click with your GitHub account. You keep the
copyright to your contribution; the agreement gives the project a license to use it, including under other licenses
and in other parts of DarqlineMP. It is one agreement for all DarqlineMP repositories.

## License of contributions

Contributions are published under the license of the path they change: MPL-2.0 for the server code, MIT for
`resources/`, CC BY 4.0 for `docs/` (see the [README](README.md#license)).
