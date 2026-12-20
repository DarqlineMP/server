# Cross-resource calls go only through a dependency-gated `dlmp.import`

Status: Accepted (2026-07-07); revised 2026-12-12: a resource may also call a running resource that depends on it

## Context

[ADR 0025](0025-resource-exports-and-reload.md) defines how one resource calls another's exports: lazy by-name
resolution, marshalled plain data, reload-safe proxies. The public entry to that mechanism decides whether the
dependency contract in the manifest means anything. A global table of every running resource's exports would let a
resource call any other one without declaring it in `[server] dependencies`; dependencies would then only order the
start, not say who calls whom, and an internal registry detail would look like public SDK.

Some resources are built to have others plug into them. A coordinator that moves players between game modes asks a
mode to take a player and needs the answer at once, refusal reason included, while each mode calls the coordinator to
hand a player back. The modes come and go as the operator adds and removes them, and they cannot be listed in the
coordinator's manifest: the dependency graph is acyclic, and every new mode would mean editing and restarting the
coordinator.

## Decision

- **`dlmp.import("<resource>")` is the only public entry to another resource's exports.** It is allowed for a resource
  listed in the caller's `[server] dependencies`, and for a running resource that lists the caller in its own
  `[server] dependencies`. Any other name raises a Lua error at the call site. It returns a proxy whose functions
  resolve lazily by name at call time.
- **Importing a dependency checks only the caller's manifest.** Whether the target is running, whether it exports the
  function and whether the callee fails are checked on each call through the proxy, with the loud errors of
  [ADR 0025](0025-resource-exports-and-reload.md). If `import` captured the running state, the proxy would break when
  the dependency reloads; checking lazily keeps it working across reloads.
- **Importing a dependent checks the dependent's manifest, on import and on every call.** That edge is declared by the
  target, and the server knows a manifest only while its resource runs, so the target must be running when it is
  imported. Here a resource counts as running from its `resource_start` handlers on, once its exports exist; while its
  scripts load, it cannot be imported yet. Each call through the proxy checks again that the target runs and still
  lists the caller: a reload that drops the dependency cuts the calls off, and a restart that keeps it lets the same
  proxy work again. A dependent usually makes itself known from its `resource_start` handler by calling the resource
  it depends on, which imports it at that point.
- **There is no global exports table.** The registry and dispatch behind the proxies are internal.
- **Calls back into a dependent may recurse.** A resource cannot import itself (a manifest may not list itself as a
  dependency), but `a -> b -> a` is a legitimate exchange: a mode calls the coordinator, which calls the mode back. The
  nesting cap of ADR 0025 (16 calls) bounds it, and a deeper chain raises a Lua error.

## Consequences

- Every pair of resources that call each other is linked by a dependency in one of their manifests; a call to an
  unrelated resource fails immediately and visibly.
- A resource can take plug-ins without changing its manifest: a plug-in declares the dependency and announces itself.
- A misspelled dependency fails at `import`; a dependency that is down fails at the call and recovers after its restart.
  A dependent that is down cannot be imported, and calls through an existing proxy fail until it runs again.
- A callee can be entered again while one of its own calls is still running, so a resource that calls back into its
  caller must not rely on state it has not finished updating.
- Typed stubs for import proxies, permissions on cross-resource calls, optional dependencies and versions are not part
  of this decision.

## Alternatives considered

- **Keeping a global exports table as a compatibility shim next to `import`.** Rejected: any second, ungated path to
  another resource's exports voids the dependency gate. There were no external users to keep compatible.
- **Checking a dependency on every call instead of at `import`.** Rejected: checking the caller's manifest once at
  `import` gives an early, clear error for a manifest typo, and that manifest cannot change while the caller runs. A
  dependent's manifest can change on its reload, which is why that direction is checked on every call.
- **Gating cross-resource calls with an access-control list instead of declared dependencies.** Rejected for now: the
  declared dependency is the minimal contract between two resources, and the server has no access-control model.
- **Events between resources ([ADR 0129](0129-events-between-resources.md)) for the reverse direction.** Rejected: an
  event carries no answer, so the coordinator could not learn at once that a mode refused a player and why, and events
  reach every listener instead of one declared partner.
- **Having the coordinator poll its plug-ins for players to hand back.** Rejected: the coordinator would still have to
  list every plug-in as its dependency, and a removed plug-in would fail its start.
