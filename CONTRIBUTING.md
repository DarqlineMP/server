# Contributing

Thank you for helping with the DarqlineMP server. Bug reports, fixes, documentation and Lua improvements are welcome.

## Before you start

- **Bug reports:** include the server version (run `version` in the console), steps to reproduce, the expected
  result, what happened and the relevant log entries.
- **Larger changes:** open an issue first and describe the problem. New packets, changes to packet fields
  and changes to which side controls game state require coordination with the closed-source client.
  We cannot merge those changes in isolation.
- **Security issues:** follow [SECURITY.md](SECURITY.md) to report vulnerabilities privately.

## Pull requests

- Focus each pull request on one change and explain how it affects server owners or resource authors.
  Include tests for Rust changes.
- Run the following CI checks locally.

  ```sh
  cargo fmt --check
  cargo clippy --all-targets -- -D warnings
  cargo test
  stylua --check resources
  ```

- For PostgreSQL storage changes, run the integration tests against every supported version. With Docker,
  [`scripts/postgres-for-tests.sh`](scripts/postgres-for-tests.sh) starts a server and prints its connection string:

  ```sh
  export DLMP_TEST_POSTGRES=$(scripts/postgres-for-tests.sh start 16)
  cargo test --lib postgres -- --ignored
  scripts/postgres-for-tests.sh stop 16
  ```

- For MySQL or MariaDB storage changes, test each supported release of both products using [`scripts/mysql-for-tests.sh`](scripts/mysql-for-tests.sh):

  ```sh
  export DLMP_TEST_MYSQL=$(sh scripts/mysql-for-tests.sh start mariadb 11.8)
  cargo test --lib mysql -- --ignored
  sh scripts/mysql-for-tests.sh stop mariadb 11.8
  ```

- If you change the game connection (`game/`) or how the server reads network data, run each fuzz target in
  [`fuzz/`](fuzz/fuzz_targets) on Linux. You need stable Rust and
  [cargo-fuzz](https://github.com/rust-fuzz/cargo-fuzz); without a sanitizer they build on the stable toolchain:

  ```sh
  cargo install cargo-fuzz
  cargo fuzz list
  cargo fuzz run -s none session_datagram -- -max_total_time=600
  ```

  Include a regression test with each crash fix. An independent implementation in
  [`scripts/game_connection_vectors.py`](scripts/game_connection_vectors.py) generates the
  [game connection test vectors](docs/fixtures/protocol/game_connection.txt).
  Run `uv run scripts/game_connection_vectors.py` to regenerate them. Run `cargo test` to check the crate against them.

- Write comments and documentation in US English. Use comments to explain design decisions, invariants
  and pitfalls. Update the documentation when behavior changes.
- Read each changed page from the reader's perspective. Check instructions and examples against the
  implementation, verify links and use consistent terminology.
- New dependencies need a reason; their licenses must pass `cargo deny check` ([`deny.toml`](deny.toml)).

The maintainer publishes releases from a separate development repository. Accepted pull requests are
squash-merged here and then applied to that repository.

## Contributor License Agreement

Before we can merge your first pull request, sign the DarqlineMP Contributor License Agreement.
Follow the link in the CLA Assistant comment and sign in with GitHub. One agreement covers all DarqlineMP
repositories. You retain copyright and grant the project a license to use your contribution, including
under other licenses and in other parts of DarqlineMP.

## License of contributions

Contributions are published under the license of the path they change: MPL-2.0 for the server code, MIT for
`resources/`, CC BY 4.0 for `docs/` (see the [README](README.md#license)).
