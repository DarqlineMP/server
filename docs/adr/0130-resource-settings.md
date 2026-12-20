# A resource declares its settings, and the operator sets their values in `server.toml`

Status: Accepted (2026-12-18)

## Context

A resource someone else wrote, such as one from a shared repository, often has numbers and texts an operator wants to
change: how far chat carries, how many rounds a match has, what a joining player reads. Without a place for them, the
operator edits the resource's Lua, and every update of the resource undoes the edit. The operator's own file,
`server.toml` ([ADR 0050](0050-server-config-file.md)), holds only the launch parameters of the host.

A setting has two owners. The resource knows which settings exist, what type and range each takes and what it does
without a value from the operator. The operator chooses the values. Neither should be able to break the other silently:
a value the resource cannot use, or a key that matches no setting, is a mistake the operator must hear about.

## Decision

- **The resource declares its settings in `resource.toml`.** Each `[settings.<name>]` table gives `type` (`boolean`,
  `integer`, `number` or `string`), `default`, and `description`, which tells the operator what the setting does. An
  `integer` or `number` setting may give `min` and `max`, inclusive. A name is `[a-z0-9_]`, 1 to 32 bytes, so the
  operator writes it as a bare TOML key. A default of another type or outside the range, a range on a boolean or a
  string, `min` above `max`, an empty description or a non-finite number refuses the resource's start like any other
  manifest error.
- **The operator sets values in `server.toml`.** `[resources.settings.<resource>]` holds one key per setting the operator
  changes; a setting without a key takes its default. The server checks at its start that each table names an installed
  resource by its exact folder name, and the resource's start checks the values: a key the resource does not declare, a value of another type or
  outside the range refuses the start, and the error names the setting. An integer stands for a `number`; nothing else
  converts. Settings come from the file only, without environment variables.
- **The resource only reads.** `dlmp.setting(name)` returns the value of a declared setting, as a Lua boolean, integer,
  float or string; any other name raises an error. Load-time code may call it, so a resource sets its constants from its
  settings. A resource cannot write a setting or read another resource's.
- **A change applies at the next start of the resource.** Every start of a resource, `resource start` and
  `resource reload` included, reads its table of `server.toml` again; the rest of the file still applies only at the
  server's start. Values stay the same while the resource runs, and there is no change event. A reload whose new values
  do not fit fails before the running resource stops, so it keeps running with the values it had.

## Consequences

- An operator changes a setting by editing `server.toml` and running `resource reload <name>`, without a server
  restart. The players see the resource restart, as with any reload.
- A resource needs no code for changes: a value is a constant for its run. A setting that has to change without a
  restart, such as a mode an administrator switches during a match, is the resource's own state, changed through its
  commands or exports.
- `server.toml` stays the single source of the operator's values. Nothing writes the file back, and no value lives only
  in memory.
- The developer kit's worlds run resources with the defaults of their settings.
- Settings never reach clients and add nothing to the protocol.

## Alternatives considered

- **A change event and a runtime write, as MTA's `set` and `onSettingChange`.** A console command or a resource could
  change a value while the resource runs. Every resource would need a handler for each setting to apply the change, a
  resource that skips it would run with values the operator no longer sees, and a value set at runtime would either be
  lost at the next start or have to be written back to the operator's file.
- **Values read once at the server's start.** One read for the whole file, but changing a chat distance would restart
  the server and disconnect every player.
- **A settings file of its own next to `server.toml`.** It would keep `server.toml` read once, at the cost of a second
  file for the operator to find; the values belong with the rest of the operator's configuration.
- **Untyped values the resource checks itself.** Each resource would write its own checks and its own error messages,
  and a typo in a key would pass unnoticed.
