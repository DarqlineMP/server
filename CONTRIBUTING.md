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

- A change to the PostgreSQL storage also runs its integration tests against each supported version. With Docker,
  [`scripts/postgres-for-tests.sh`](scripts/postgres-for-tests.sh) starts a server and prints its connection string:

  ```sh
  export DLMP_TEST_POSTGRES=$(scripts/postgres-for-tests.sh start 16)
  cargo test --lib postgres -- --ignored
  scripts/postgres-for-tests.sh stop 16
  ```

- A change to the MySQL and MariaDB storage runs its integration tests against each supported release of both
  products in the same way, with [`scripts/mysql-for-tests.sh`](scripts/mysql-for-tests.sh):

  ```sh
  export DLMP_TEST_MYSQL=$(sh scripts/mysql-for-tests.sh start mariadb 11.8)
  cargo test --lib mysql -- --ignored
  sh scripts/mysql-for-tests.sh stop mariadb 11.8
  ```

- A change to the game connection (`game/`) or to how the server reads the network also runs the fuzz targets in
  [`fuzz/`](fuzz/fuzz_targets) for a while each. They need Linux, stable Rust and
  [cargo-fuzz](https://github.com/rust-fuzz/cargo-fuzz); without a sanitizer they build on the stable toolchain:

  ```sh
  cargo install cargo-fuzz
  cargo fuzz list
  cargo fuzz run -s none session_datagram -- -max_total_time=600
  ```

  A crash is fixed together with a test that repeats it. The game connection's known-answer vectors,
  [`docs/fixtures/protocol/game_connection.txt`](docs/fixtures/protocol/game_connection.txt), come from an
  implementation of their own in [`scripts/game_connection_vectors.py`](scripts/game_connection_vectors.py)
  (`uv run scripts/game_connection_vectors.py` writes them); `cargo test` checks the crate against them.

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
