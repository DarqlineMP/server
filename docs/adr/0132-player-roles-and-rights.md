# Operator-defined roles and server-side permission checks

Status: Accepted (2026-12-18); revised 2026-12-18: the data of a resource's audit entry is plain data that encodes as JSON,
and an answer to the game names paths relative to the server folder.

## Context

Moderators, builders and event hosts often use tools from different authors. A chat resource may let
moderators mute players, a map editor may restrict editing sessions to builders, and an admin panel may
manage both permissions. If one resource stored all permissions, every other tool would have to depend
on its exports or [events](0129-events-between-resources.md).

For [remote console](0062-secure-control-channel.md) operators in `[[operators]]` in `server.toml`,
checking only the first word of each command cannot distinguish a temporary ban from a permanent one or listing resources from stopping them.
Staff also need to perform authorized actions in the game.

The [authentication resource](0052-auth-gate-preauth.md) determines how to recognize a returning player.
It can use device profiles, password accounts or web login. A
[device credential](0053-server-scoped-credential-proof.md) identifies a device. Names alone cannot
establish a player's identity because a client can request any name.

## Decision

### Roles and rights

- **The operator defines roles in `server.toml`.**

  ```toml
  [roles.helper]
  rank = 10
  rights = ["players", "moderation:kick"]

  [roles.moderator]
  rank = 20
  includes = ["helper"]
  rights = ["moderation:ban"]
  grants = ["helper"]

  [roles.admin]
  rank = 30
  includes = ["moderator"]
  rights = ["moderation:ban_permanent", "moderation:ban_ip", "players_ip", "roles_view"]
  grants = ["moderator", "helper", "builder"]
  confirm = true

  [roles.builder]
  rights = ["map_editor:edit"]
  ```

  A role is a set of rights. `includes` adds every right and every grant of the listed roles and of the roles they
  include, so admin levels build on each other without repeating rights; the definitions may not form a cycle. A role
  with a `rank` (1..100) is a staff level, and only a role of a higher rank may include it. A role without a rank, such
  as `builder`, adds rights without making its holder outrank anybody, and it passes its rights only to a role that
  includes it. `grants` lists the roles a holder may hand out and take away (see below); `"*"` in it means every role.
  `confirm` makes the role wait for the auth resource in every session (see below); a role that includes a role with
  `confirm`, directly or through other roles, waits too, so including a role never skips its second factor. A role is
  named `[a-z0-9_-]`, 1..32 bytes. The definitions change with a restart.
- **A right names one action.** It is one of the server's own rights or `"<resource>:<right>"`, a right that a resource
  declares in `resource.toml` as `[server] rights`: names of `[a-z0-9_]`, 1..32 bytes, in a resource named
  `[a-z0-9_-]`, 1..31 bytes. `"*"` grants every right. A right is never the name of a console command: the server maps
  each of its own commands, and each subcommand that does something else, to a right of its own, and a resource names
  the right of each console command it registers. The server's rights are:

  | Right | Allows |
  |---|---|
  | `info` | `status`, `uptime`, `version`, `perf` |
  | `players` | `players`: ids, names, accounts and roles |
  | `players_ip` | the addresses of players in `players` |
  | `password` | `password set` and `password clear` |
  | `shutdown` | `shutdown` |
  | `resources_view` | `resource list` |
  | `resources_manage` | `resource start`, `stop`, `reload` and `reload_models`, which run any installed resource |
  | `roles_view` | `role list` |

  `help` needs no right. Handing roles out needs `grants`, not a right.
- **An account holds one role with a rank and any number of roles without one.** Its rights are the union of the
  rights of all of them; its rank is the rank of its role with a rank, and 0 without one.

### Accounts and sessions

- **The authentication resource assigns account keys.** `pending:accept(account)` associates the connection
  with a key of 1–64 printable ASCII characters excluding spaces. A key must never be reassigned, even after
  deleting an account or recreating its storage. Use a random token stored with the account to avoid recycling
  database row IDs. The server stores and compares the key for the session without interpreting it.
  Players without an account, including all players on servers without an authentication resource, are guests
  and have no roles. Each connection inherits the account's roles. The authentication resource decides
  whether to allow simultaneous connections.
- **Roles marked `confirm` require session confirmation.** The role's rank protects the account immediately.
  The player can exercise its rights, grants and rank only after the authentication resource calls
  `confirm_roles()` on the pending connection before acceptance or on the player afterward. It may require
  a second factor. Only the authentication resource can confirm a session.
  Every connection starts unconfirmed. Confirmation lasts until disconnect and also covers roles granted
  later in the session. Repeating confirmation has no effect and raises no event.
  When an unconfirmed player receives such a role, the authentication resource can use
  `player_role_change` to prompt for confirmation.
- **Rank comparisons use the issuer's active roles.** A player outranks another player if the active rank
  in the first player's session exceeds the rank of the second player's account.
- **Role assignments belong to one authentication resource.** The server stores assignments in `roles.toml`
  next to `resources/`, like `bans.toml`, and records which authentication resource issued the account keys. If this name
  differs from `[auth] resource`, startup fails to prevent accidental reassignment. When migrating accounts
  with their existing keys, update the resource name in the file. If you clear account storage, remove
  the corresponding role assignments file.
- **Operators and the local console are not accounts.** An `[[operators]]` entry names its `roles` from `[roles]`, at
  most one of them with a rank; they give the operator's rights, grants and rank, need no confirmation and change with
  the configuration. The local console on the server's standard input has every right, may hand out every role and
  outranks everybody.

### Handing out roles

- **Console and Lua changes follow the same checks, persistence and audit rules.** Both call the same
  server function. A target is a connected player's ID or `account:<key>` for any account, including
  an offline one.
  - `role list [<target>]` lists roles and their holders, optionally for a single account.
  - `role add <target> <role> <minutes> [reason]` grants a role or updates its expiration.
    A duration of 0 makes the assignment permanent.
  - `role remove <target> <role> [reason]` revokes a role.
- **Delegation is explicit.** Issuers cannot change their own roles. To grant or revoke a role, the issuer
  must outrank the target account and have the role in their `grants` list. For a ranked role, the issuer
  must also outrank the role itself. Assigning a ranked role replaces any existing ranked role, so the issuer
  also needs permission to revoke the existing one. The operator controls delegation through `grants`.
  Delegated roles may include rights the issuer does not personally hold.
- **Temporary roles expire automatically.** Deadlines persist in `roles.toml` across restarts. On the first
  server step after the deadline, the server revokes the role, announces the change and records itself as
  the issuer in the audit log. Expiration does not restore a previous role. A moderator promoted to
  administrator for a week has no rank when the week ends. Use an unranked role to grant temporary
  rights while preserving the original rank.
- **Changes normally require a successful write.** The server rewrites the entire file before applying a change.
  A missing file means no assignments. An unreadable or malformed file, a role missing from `[roles]`, duplicate membership
  in one role or multiple ranked roles on one account prevent startup. Silently treating these errors as an
  empty list could erase all assignments on the next write.
  If a write fails, the request fails without changing assignments or raising events. Expiration is the
  exception. The role still expires because the deadline remains on disk and takes effect again at startup.

### Issuers

- **An issuer is the person behind a request, and only the server makes one.** `dlmp.issuer()` returns, in the
  resource whose handler received the request:
  - in a console command handler, the local console, the operator or the player who ran the line;
  - while the server dispatches a request that a player made (a command, an answer to a dialog or a menu, an action of a
    view or a HUD page, a key action), that player;
  - elsewhere, `nil`.
- **Resources are trusted.** An installed resource can kick players, ban them or change the server password.
  The issuer links role changes and audit entries to the person whose request the resource is processing.
  The resource remains responsible for deciding how to handle the request.
- **Issuer handles are scoped to a request.** Only the receiving resource can use the handle, inside its
  handler or in [tasks started by that handler](0068-lua-tasks.md). It expires at most 60 seconds after the
  request, allowing time for storage and HTTP operations. Saving the handle for a timer or another handler
  does not extend its validity. A player's handle also expires on disconnect, even if the server reuses the ID.
  Exports and events cannot transfer handles. The same scope rules apply to the local console and remote
  operators. The server checks current rights, grants and rank on every call.
- **Issuer methods.** `issuer:kind()` (`"console"`, `"operator"` or `"player"`),
  `issuer:name()`, `issuer:player()`, `issuer:account()`, `issuer:has_right(right)`, `issuer:outranks(target)`,
  `issuer:grantable_roles()`, `issuer:add_role(target, role, opts)` and `issuer:remove_role(target, role, opts)`, with
  `opts.seconds` for a time-limited role and `opts.reason`. A console command handler reads the issuer to decide what
  to do; a command that must not run from the game refuses an issuer of kind `"player"`.

### What resources read

- `player:has_right(right)` checks the roles currently active in the player's session. Check each action
  separately because roles can change during play. Malformed names, unknown server rights and rights
  missing from a running resource's declarations raise errors. For a stopped resource, the server only
  checks the name's syntax.
- `player:rank()` returns the active rank. `player:outranks(target)` accepts a player or account key.
  The resource decides which actions require a higher rank. `player:roles()` and `player:account()`
  expose the player's roles and account.
- `dlmp.roles()` lists role definitions, including inherited rights, grants and confirmation requirements.
  `dlmp.role_assignments([account])` lists assignments, including those for offline accounts, with their
  expiration, issuer, grant time and reason.
- `player_role_change(player, role, held, reason)` reaches every resource for each connected player on
  the affected account. The [event stream](0048-game-event-stream.md) delivers the change before any
  subsequent actions from that player. For account changes, `reason` is `"granted"`, `"revoked"` or
  `"expired"`. On session confirmation, each role marked `confirm` generates an event with reason
  `"confirmed"`. Only `"revoked"` and `"expired"` set `held` to false.
  A resource that grants continuing access, such as a map editing session, should revoke it when the
  right expires or check the right on every action.
- **A console command has one right to run it, and its handler checks the rest.**
  `dlmp.add_console_command(name, fn, { right = "<right>" })` names the right, one the resource declares, that lets an
  issuer run the command at all; a command without a right runs only for the local console and holders of `"*"`. A
  command whose arguments choose actions of different weight checks the finer rights in its handler with
  `dlmp.issuer():has_right(...)`, as the shipped `ban` does for a permanent ban and for a ban by address. When a
  resource starts, the server logs a warning for every right of that resource that a role lists and the resource does
  not declare.
- Rights apply to people, not to resources: any resource calls any function of the API. No Lua function changes roles
  without an issuer.

### The console from the game

- **`/rcon <line>` uses the player's permissions.** The server reserves `rcon`, so resources cannot register
  it with `dlmp.add_command_handler`. The [console router](0026-operator-control-plane-dispatcher.md)
  handles the command with the player as issuer and reports permission failures to the player.
  The `password` command is unavailable in game because the client stores typed commands in its history.
- **Only the requesting session receives the response.** The server sends up to 30 lines, one server message
  per line. Paths are relative to the server directory to avoid revealing its absolute location.
  If an authorized operation such as `resource reload` finishes after the session ends, the server discards
  the reply. The operation still takes effect.

### Audit

- **The server log is the trail, and resources get it as an event.** The log gets an `[AUDIT]` line for every remote and
  in-game console line, run or refused (the text of `password set` is left out), for every role change and for every
  entry a resource adds. Role changes and resource entries also raise `audit(entry)` in every resource, so a resource
  can keep its own history of staff actions. An entry holds the time, the action (`role_add`, `role_remove`,
  `role_expire` or `"<resource>:<action>"`), the issuer (kind, name, account, player id), the target (account, name,
  player id), the reason and, for a role change, the role, its end and the account's roles before and after.
- **A resource adds entries for its own actions.** `dlmp.audit(action, { issuer, target, reason, data })` names the
  action in the resource's own namespace and takes plain data that encodes as JSON, as `dlmp.json` does, so the log
  line and every resource read the same data. The issuer must still work, as for a role change; without one, the entry
  names the resource itself as the issuer.

### Limits

Up to 128 roles, each with up to 1024 rights of its own and up to 128 included and granted roles; up to 256 rights per
resource; up to 10,000 role assignments; a reason of up to 256 bytes; an audit entry's data of up to 4 KiB of JSON.
Roles are for staff and permissions, which run to hundreds of accounts even on a large server. Membership in game
groups, such as factions, jobs or donor perks, belongs in the game mode's storage.

## Consequences

- `server.toml` gains `[roles.<name>]`, and an `[[operators]]` entry names `roles` in place of `allow`. A configuration
  that still has `allow` does not load, and the error names `roles` as its replacement.
- The server keeps `roles.toml` next to `bans.toml`.
- `pending:accept` takes an optional account, and the pending handle and the player gain `confirm_roles()` for the auth
  resource. The shipped `accounts` resource gives every account a random key and passes it.
- The shipped `ban` command runs with a right for bans for a time and checks the rights for a permanent ban and a ban by
  address in its handler; reading the ban list, with its addresses, has a right of its own.
- The `players` console command shows each player's account and roles, and addresses only with `players_ip`.
- The player command name `rcon` belongs to the core ([ADR 0016](0016-player-command-path-and-server-message.md)).
- Neither the wire protocol nor the client changes: roles live in the server, the in-game console uses
  [ClientCommand](../protocol/ui.md#clientcommand-0x19), and its answers use
  [ServerMessage](../protocol/ui.md#servermessage-0x1a).
- A server that wants staff needs an auth resource; the shipped `accounts` resource is enough.
- Staff tools are resources on top of these rights, not rights systems of their own:
  - duty: the staff resource keeps who is on duty and checks the shift together with the right; console commands and
    other resources do not see the shift;
  - limits on punishments, reports, statistics and mentoring: a resource checks rights and ranks, keeps its counters
    and assignments in its storage and builds its history from `audit`;
  - a second factor for staff: the operator marks staff roles with `confirm`, and the auth resource asks for a code at
    sign-in or when `player_role_change` with `"granted"` gives such a role to a session that is not confirmed, then
    confirms the session;
  - admin panels: `dlmp.roles`, `dlmp.role_assignments`, `issuer:grantable_roles` and the issuer's `add_role` and
    `remove_role` in the handlers of the panel's actions;
  - faction ranks: game data of the faction resource, which may use rights for the staff who manage factions.

## Alternatives considered

- **The device credential as the subject.** The core already knows it, but one person on two computers would be two
  subjects, reinstalling Windows would lose the role, and servers with passwords or web logins know their players by
  account, not by computer. The `accounts` resource already turns the credential into an account, so servers without
  passwords keep that behavior. Rejected.
- **The player name as the subject.** Any client can claim any name. Rejected.
- **One role per account.** A builder who is also a moderator would need a combined role for every combination.
  Rejected.
- **Several roles with a rank per account, like MTA ACL groups.** An account would have several ranks, and "outranks"
  would have no single answer. Rejected.
- **Numbered admin levels only.** Resources would hard-code thresholds, and a helper could differ from a moderator only
  by a number. Rejected.
- **Every role holding the rights of all roles of a lower rank.** A role outside the chain of levels, such as a builder,
  would pass its rights to every higher role. Rejected.
- **Delegation by rank alone.** A role with a high rank and narrow rights could hand out a lower role with rights it
  does not have, and a department could not be allowed to manage only its own roles. Rejected.
- **Allowing only grants whose rights the issuer holds.** What a role may hand out would follow from the rights of every
  role instead of a list the operator writes, and an event lead could not appoint event hosts without hosting. Rejected.
- **Roles that holders give themselves, such as an on-duty role.** Such a role would outlive the role that allowed it
  when that role is taken away or ends; a shift is state of the staff resource. Rejected.
- **Returning the previous role when a time-limited one ends.** The server would keep a history of roles per account and
  decide which one comes back; a role without a rank lends rights for a time. Rejected.
- **Console command names as rights.** A right could not tell `resource list` from `resource stop`, or a temporary ban
  from a permanent one, and a command name could collide with a resource's right. Rejected.
- **An issuer passed as a player handle.** Any resource can get a handle of any player, so any resource could act in the
  name of an online administrator. Rejected.
- **An issuer that works until the person leaves.** A resource could keep it from any request, such as opening a menu,
  and change roles in the person's name later. Rejected.
- **`confirm` that `includes` does not pass on.** A role that includes a role with `confirm` would give its rights
  without the second factor. Rejected.
- **A second factor in the core.** How players prove who they are is the auth resource's policy
  ([ADR 0052](0052-auth-gate-preauth.md)); the core only holds back the rights of the roles that ask for it. Rejected.
- **Changes to roles only from the console.** Admin panels could not hand out roles, and the console would be the only
  check. Rejected.
- **Role holders in `server.toml`.** A change made in the game would have to rewrite the operator's configuration, or
  holders would come from two sources with precedence rules. Rejected.
- **Role holders in the storage backend.** The core has no namespace of its own, and a few thousand rows that change
  rarely do not need asynchronous writes: a file next to `bans.toml` keeps them. Rejected.
- **A rights resource named in the configuration, like the auth resource.** The core checks console lines and role
  changes itself, and every right would vanish while that resource is stopped. Rejected.
- **Separate models for operators and players.** Two vocabularies of rights would drift apart, and an operator would
  hand out roles without the delegation check. Rejected.
- **A flag that hides a console command from the game.** The handler reads the issuer's kind and refuses, and the core
  refuses `password` itself. Rejected.
- **Rights in player command handlers (`add_command_handler` with a right).** One `has_right` call in the handler does
  the same and keeps the answer to a refused player in the resource's hands. Rejected.
