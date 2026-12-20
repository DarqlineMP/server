# Players hold roles that the operator defines, and the server answers every rights check

Status: Accepted (2026-12-18); revised 2026-12-18: the data of a resource's audit entry is plain data that encodes as JSON,
and an answer to the game names paths relative to the server folder.

## Context

Every server with players has staff: administrators, moderators, helpers, and on large servers also builders, event
hosts, support and other departments. Their rights are checked by independent resources from different authors: a chat
resource mutes, a map editor opens editing sessions, a game mode kicks, an admin panel does all of it and hands out the
roles. Rights that one resource kept could reach the others only through its exports and events
([ADR 0129](0129-events-between-resources.md)), so every resource that checks a right would depend by name on whichever
resource keeps the rights on that server, and every server would write its own rights system.

Until now only console operators had rights. Each `[[operators]]` entry in `server.toml` listed the console commands it
may run, by the first word of a line, and operators reached the console only over the
[control channel](0062-secure-control-channel.md). A moderator in the game could not ban a player or open an editing
session, and no right could tell a temporary ban from a permanent one or reading the resource list from stopping a
resource.

The core does not know accounts. Who a player is across visits is the decision of the
[auth resource](0052-auth-gate-preauth.md): a profile per device, a password account or a web login. The
[device credential](0053-server-scoped-credential-proof.md) identifies a computer, not a person, and a player name
identifies nobody, because any client can claim any name.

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

- **The auth resource names the account.** `pending:accept(account)` gives the connection its account: a key of 1..64
  printable ASCII characters without spaces. The key names one player for good: the auth resource never gives it to
  anybody else, even after the account is deleted or its storage is created anew, so a key should be a random token
  stored with the account rather than a row number. The core keeps the key for the session and compares it, but does not
  interpret it. A player accepted without an account, and every player on a server without an auth resource, is a guest
  and holds no role. Every connection of an account holds its roles; whether one account may be connected twice at once
  is the auth resource's decision.
- **A role with `confirm` acts only in a session that the auth resource confirmed.** The account holds the role from
  the moment it is given, and its rank protects the account at once. Its rights, its grants and its rank count for what
  the player does only after the auth resource confirms the session with `confirm_roles()`, on its pending handle before
  it accepts the connection or on the player afterwards, for example after a second factor. The confirmation lasts until
  the session ends: a role given in a confirmed session acts at once, one given in a session that is not confirmed
  waits, and every connection of an account starts unconfirmed. Confirming a confirmed session again changes nothing and
  raises no event. Only the auth resource confirms, and when it does so is its policy; it hears `player_role_change`
  when a player in a session that is not confirmed gets such a role and can ask the player then.
- **One player outranks another when the first one's rank, from the roles that act in their session, is higher than
  the rank of the second one's account.**
- **Roles stay with the accounts of one auth resource.** The server keeps who holds which role in `roles.toml`, next to
  `resources/` like `bans.toml`, and the file names the auth resource whose accounts it lists. A file that names another
  auth resource than `[auth] resource` stops the server, because the new resource may give the same key to somebody
  else. An operator who moves accounts to another auth resource with their keys changes that name in the file; one who
  empties the auth resource's storage deletes the file.
- **Operators and the local console are not accounts.** An `[[operators]]` entry names its `roles` from `[roles]`, at
  most one of them with a rank; they give the operator's rights, grants and rank, need no confirmation and change with
  the configuration. The local console on the server's standard input has every right, may hand out every role and
  outranks everybody.

### Handing out roles

- **Every change goes through one check, one write and one audit entry.** The `role` console command and the Lua
  methods below call the same server function:
  - `role list [<target>]` shows the roles and who holds them, or the roles of one account;
  - `role add <target> <role> <minutes> [reason]` gives a role, for good when `minutes` is 0; giving a role the account
    holds again replaces its end;
  - `role remove <target> <role> [reason]` takes it away.

  The target is a connected player's id, or `account:<key>` for an account that may be offline.
- **Delegation is explicit.** An issuer may give or take away a role only if the role is in the issuer's grants and the
  issuer outranks the target account; nobody changes their own roles. Only an issuer of a higher rank gives or takes
  away a role with a rank, and giving an account a role with a rank replaces the one it held, which the issuer must be
  allowed to take away as well. A grant does not need to be a subset of the issuer's own rights: the operator who writes
  `grants` decides what each role may hand out.
- **A role can end by itself.** A role given for a time is kept with its end in `roles.toml` across restarts, and the
  server takes it away in the first step after that moment; the change is announced and audited as any other, with the
  server as the issuer. The server keeps no earlier role to return to: a moderator promoted to administrator for a week
  has no role with a rank when the week is over. To lend rights for a time, give a role without a rank.
- **A change takes effect when it is stored.** The server rewrites the whole file before the change applies. A missing
  file is an empty list; a file that cannot be read or parsed, a role that `[roles]` does not define, an account listed
  twice under one role or holding two roles with a rank stops the server, because starting with an empty list would drop
  every role on the next write. When the write fails, nothing changes: the call fails, and no event is raised. An end
  that cannot be written still takes the role away, since the end stays in the file and applies again at the next
  start.

### Issuers

- **An issuer is the person behind a request, and only the server makes one.** `dlmp.issuer()` returns, in the
  resource whose handler received the request:
  - in a console command handler, the local console, the operator or the player who ran the line;
  - while the server dispatches a request that a player made (a command, an answer to a dialog or a menu, an action of a
    view or a HUD page, a key action), that player;
  - elsewhere, `nil`.
- **Resources are trusted, and the issuer ties their actions to requests.** Resources are code that the operator
  installed: any of them can kick, ban or change the server password, and the issuer does not confine them. It makes
  sure that a role changes, or an audit entry names a person, only while a resource handles that person's request; the
  resource that handles the request answers for what it makes of it.
- **An issuer lives as long as its request.** It works only in the resource that received the request: in the handler,
  and in the tasks the handler starts ([ADR 0068](0068-lua-tasks.md)), for at most 60 seconds after the request, which
  covers storage queries and HTTP requests. Kept anywhere else, such as in a table that a timer or another handler reads
  later, it fails; a player's issuer also fails once the player leaves, even if a new player gets the same id. Exports
  and events carry no handles, so an issuer never leaves its resource. The same holds for the local console and for
  operators. The rights, grants and rank an issuer acts with are read at every call.
- **The issuer carries the methods of authority.** `issuer:kind()` (`"console"`, `"operator"` or `"player"`),
  `issuer:name()`, `issuer:player()`, `issuer:account()`, `issuer:has_right(right)`, `issuer:outranks(target)`,
  `issuer:grantable_roles()`, `issuer:add_role(target, role, opts)` and `issuer:remove_role(target, role, opts)`, with
  `opts.seconds` for a time-limited role and `opts.reason`. A console command handler reads the issuer to decide what
  to do; a command that must not run from the game refuses an issuer of kind `"player"`.

### What resources read

- `player:has_right(right)` answers from the roles that act in the player's session at the moment of the call; a
  resource asks at every action and keeps no copy of the answer. A malformed name, an unknown right of the server and a
  right that a running resource does not declare raise an error, so a typo fails at once; for a resource that is not
  running, only the form is checked.
- `player:outranks(target)`, `player:rank()` (the rank that acts in the session), `player:roles()` and
  `player:account()`; the target of `outranks` is a player or an account key. Which actions need a higher rank than the
  target's is the resource's decision.
- `dlmp.roles()` lists the definitions, with the rights, grants and `confirm` that `includes` adds;
  `dlmp.role_assignments([account])` lists who holds which role, with the end, who gave it, when and why, for offline
  accounts as well.
- `player_role_change(player, role, held, reason)` reaches every resource for every connected player of the account
  whose role changed, at the point of the change in the [event stream](0048-game-event-stream.md), so the actions that
  the player sends after it come after it. `reason` is `"granted"`, `"revoked"` or `"expired"` for a change of the
  account's roles, and `"confirmed"` for each role with `confirm` that starts to act when the auth resource confirms the
  session; `held` is false only after `"revoked"` and `"expired"`. A resource that granted something lasting on a right,
  such as an editing session, ends it there, or checks the right at every action of that grant.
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

- **`/rcon <line>` runs a console line under the player's rights.** The core takes the command name `rcon` before any
  resource handler, and `dlmp.add_command_handler` refuses it. The line runs through the same router as the local and
  remote console ([ADR 0026](0026-operator-control-plane-dispatcher.md)), with the player as the issuer, when the
  player's rights allow its command, and is refused with a message otherwise. `password` does not run from the game: the
  client keeps a typed line in its input history.
- **The answer goes to the session that asked.** It comes back as server messages, one per line, up to 30 lines, and
  names the paths of the server's machine relative to the server folder, so it never shows where the server lives. An
  operation that finishes in a later step, such as `resource reload`, answers the session that started it, or nobody if
  that session has ended; the operation itself was allowed when it started and is not undone.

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
