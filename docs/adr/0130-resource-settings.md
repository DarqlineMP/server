# Resource settings and operator overrides in `server.toml`

Status: Accepted (2026-12-18)

## Context

Server operators often need to adjust chat range, the number of rounds in a match or a welcome message.
Editing a resource's Lua files makes those changes easy to lose during upgrades.

The resource author defines each setting's type, range and default value. The operator chooses overrides
in [`server.toml`](0050-server-config-file.md). Both need clear errors for invalid values and misspelled keys.

## Decision

- **The resource declares its settings in `resource.toml`.** Each `[settings.<name>]` table gives `type` (`boolean`,
  `integer`, `number` or `string`), `default`, and `description`, which tells the operator what the setting does. An
  `integer` or `number` setting may give `min` and `max`, inclusive. A name is `[a-z0-9_]`, 1 to 32 bytes, so the
  operator writes it as a bare TOML key. Invalid declarations prevent startup. The default must match the declared type and
  range. Only numeric settings accept bounds, and `min` cannot exceed `max`. Descriptions cannot be empty,
  and numbers must be finite.
- **The operator sets values in `server.toml`.** Each entry under `[resources.settings.<resource>]` overrides
  one default. At startup, the server verifies that each table names an installed resource by its exact
  directory name. When the resource starts, it checks for unknown settings, incorrect types and out-of-range
  values. A validation error identifies the setting and prevents the resource from starting. A `number`
  accepts integers. No other conversions apply. Environment variables cannot override these settings.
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
