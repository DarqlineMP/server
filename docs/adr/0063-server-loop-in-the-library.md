# The server loop is a library type; the binary only wires it

Status: Accepted (2026-11-26); revised 2026-12-11: the game socket's send side belongs to sender threads
([ADR 0112](0112-overload-sheds-frames-not-players.md))

## Context

Every input of the server (a datagram, a tick, a resource timer, a storage answer, a control-channel input, a console
line) runs as one step: the loop sets the step time ([ADR 0046](0046-server-step-time.md)), lets the input act, sends
what the step produced, counts the step for the performance report, and then takes what voice chat and the control
channel decided. When the loop lived in the binary's `main`, each `select!` branch repeated these rules by hand, and the
console, the remote console and its audit trail could not be reached from the library's tests. A test of the remote
console had to copy the branch it exercised, so the test and the real loop could drift apart.

## Decision

- **`ServerLoop` lives in the library (`src/server_loop/`).** It owns the game listener, which hands the loop's
  datagrams to its sender threads ([ADR 0112](0112-overload-sheds-frames-not-players.md)), the `Session`, the
  `ResourceHost`, the control hub and the performance counters. Voice rides the game connection's listener
  ([ADR 0051](0051-server-relayed-voice-chat.md)).
- **One step function.** A private `step` sets the time, runs the input, counts the step and processes the outputs of
  voice chat and the control channel. Each input has its own method, and every `select!` branch calls one of them. A
  server-list query is counted for the report but opens no step: it reads no state the step time moves.
- **The console moves with the loop.** The console built-ins (`src/console.rs`), the operator dispatcher
  (`src/operator/`, [ADR 0026](0026-operator-control-plane-dispatcher.md)) and the handling of `resource ...` lines and
  remote lines run inside the loop.
- **The binary only wires.** `main.rs` parses the arguments, loads the configuration, binds the sockets, starts the
  subsystems and the startup resources, and runs the loop until a stop signal or a `shutdown` line.

## Consequences

- Tests drive the loop's own methods, including the control branch the remote console arrives on; no test copies a
  branch.
- The loop is the one place that sets the step time; the other readers of the real clock are the limits listed in
  [ADR 0046](0046-server-step-time.md).
- The library exposes `ServerLoop`, `Parts` and `Inputs`; the binary does not reach into the loop's state.

## Alternatives considered

- **A `step` helper in `main.rs`.** It removes the repetition but leaves the console and the remote console out of the
  library's tests.
- **A loop generic over its inputs (a trait for the sockets and channels).** There is one implementation of each input,
  so the trait would add an abstraction without a second user.
