# Roles and rights

Define staff roles in `server.toml`. Each role grants rights to perform specific actions, such as stopping a
resource, permanently banning a player or editing a map. The server checks rights when someone performs an action.
Resources can use the same checks, so your chat commands, map editor and admin panel can share one policy.
[ADR 0132](../adr/0132-player-roles-and-rights.md) explains the design.

## Defining roles

```toml
[roles.helper]
rank = 10
rights = ["players", "demo:ban"]

[roles.moderator]
rank = 20
includes = ["helper"]
rights = ["roles_view"]
grants = ["helper"]

[roles.admin]
rank = 30
includes = ["moderator"]
rights = ["demo:ban_permanent", "demo:ban_ip", "players_ip", "resources_view"]
grants = ["moderator", "helper", "builder"]
confirm = true

[roles.builder]
rights = ["map_editor:edit"]
```

| Key | Meaning |
|---|---|
| `rights` | The rights the role grants; `"*"` grants every right. Up to 1024. |
| `includes` | This role inherits rights and grants from all included roles, including nested ones. Cycles are invalid. |
| `rank` | 1..100: the role is a staff level. Only a role with a higher rank may include it. |
| `grants` | Roles the holder can grant or revoke. `"*"` covers every role. |
| `confirm` | The holder must [confirm the session](#a-second-factor) to use the role's permissions. Roles that include this role also require confirmation. |

An unranked role such as `builder` grants permissions without changing the holder's rank. Only roles that
include it inherit its rights. You can define up to 128 roles. Each name must contain 1–32 bytes from
`[a-z0-9_-]`. Restart the server to apply changes to `[roles]`.

## Rights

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

`help` needs no right, and handing out roles needs `grants` rather than a right. Every other right belongs to a
resource and is named `"<resource>:<right>"`. A resource declares its rights in `resource.toml` as `[server] rights`;
when it starts, the server logs a warning for each right of that resource that a role lists but the resource does not
declare. The bundled resources declare these:

| Resource | Rights |
|---|---|
| `demo` | `ban` (the `ban` console command, for up to 365 days, of a player whom the issuer outranks, as every other player at that player's address), `ban_permanent` (a ban for good, with 0 minutes, or for longer than 365 days), `ban_ip` (a ban of an address rather than a player), `unban` (lifting a ban, and replacing one with a ban that ends sooner), `bans` (the list of bans with their addresses) |
| `map_editor` | `sessions` (`editor` and `editor_end`, which open and end another player's editing session; not the issuer's own), `edit` (`/edit <map>`, which opens an editing session of the player's own; the session ends when the player loses the right) |

## Who holds roles

- **Players** share their account's roles across all connections. The [authentication resource](configuration.md)
  assigns an account at login. The bundled `accounts` resource generates a random key for each profile.
  Guests and players on servers without an authentication resource have no roles.
- **[Remote console operators](remote-console.md)** use the roles listed in their `[[operators]]` entry.
  These assignments come from the server configuration and require no session confirmation.
- **The local console** has every right, can grant every role and outranks every user.

Each account or operator can hold at most one ranked role. Permissions combine across all assigned roles.
An unranked user has rank 0. To outrank another account, your rank must be strictly higher than theirs.

## Handing out roles

The `role` console command changes the roles of accounts, and a resource such as an admin panel does the same in the
name of the player who asked (see [Issuers](#issuers)):

| Command | Effect |
|---|---|
| `role list` | Lists the roles, with their ranks, rights and grants, and who holds each. Needs `roles_view`. |
| `role list <target>` | Lists the roles of one account. Needs `roles_view`. |
| `role add <target> <role> <minutes> [reason]` | Gives a role, for good with 0 minutes. Giving a role the account already holds replaces its end. |
| `role remove <target> <role> [reason]` | Takes a role away. |

The target is the id of a connected player, or `account:<key>` for an account that may be offline; `players` shows
the keys.

```console
> role add 4 helper 0 passed the trial
role add: helper given for good
> role list 4
account 9f86d081884c7d659a2feaa0c55ad015:
  helper for good by=console reason="passed the trial"
```

To grant or revoke a role, you must outrank the target account and have the role in your `grants` list.
For a ranked role, your rank must also exceed the role's rank. Assigning a ranked role replaces any existing
ranked role, so you need permission to revoke the old one too. You cannot change your own roles.

The `grants` list controls which roles you can assign. You can grant a role even if you lack some of its rights.

### Time-limited roles

A temporary role expires on the first server step after its deadline, even if the server restarted in the meantime.
The server logs and announces the change under its own name. Expiration does not restore a previous role.
For example, a moderator promoted to administrator for a week loses both ranks when the week ends.
To grant extra rights temporarily while keeping the original rank, assign a role without a rank.

## A second factor

A role marked `confirm` protects the account from lower-ranked users as soon as it is assigned.
The holder can use its rights, grants and rank only after the authentication resource calls `confirm_roles()`.
Confirmation lasts for the current session. Each new connection requires a fresh confirmation.

The authentication resource can call `confirm_roles()` on a pending connection before accepting it or on the
connected player after verifying a one-time code. If an unconfirmed player receives a role during a session,
the resource can prompt for a code when it receives `player_role_change` with `"granted"`.
The bundled `accounts` resource does not confirm roles.

## The role list

The server stores role assignments in `roles.toml` next to `resources/`. It writes the file before applying
each change. If the write fails, the server rejects the change without announcing it.

```toml
auth_resource = "accounts"

[[role]]
account = "9f86d081884c7d659a2feaa0c55ad015"
role = "helper"
given_by = "console"
given_at = 1800000000
reason = "passed the trial"
```

A missing file is an empty list. A file that cannot be read or parsed, that names a role `[roles]` does not define, or
that lists an account twice under one role or with two roles with a rank stops the server, because starting with an
empty list would drop every role on the next write. The file names the auth resource whose account keys it lists: a
file of another auth resource than `[auth] resource` stops the server too, because the new resource may give the same
key to somebody else. After moving the accounts with their keys to another auth resource, change the name in the file;
after emptying the accounts, delete the file. Back it up with the other files of the
[server folder](README.md#the-server-folder).

## The console from the game

A player runs a console line with `/rcon <line>`, within the rights of the roles that act in the player's session:

```console
/rcon players
/rcon ban 7 60 spam
/rcon role add 7 helper 0 passed the trial
```

The line goes through the same commands and the same rights checks as a line of the
[remote console](remote-console.md), and a line the player's rights do not allow is refused with a message. A
resource's console command sees the player as its [issuer](#issuers), so the bundled `ban` checks the player's right to
a permanent ban, and a command that must not run from the game refuses an issuer of kind `"player"`.

- `password` never runs from the game, whatever the player's rights, because the client keeps typed lines in its input
  history. Set the password on the server's console or the remote console.
- The answer goes to that player as server messages, one per line, up to 30 lines; a longer answer ends with a line
  that says how many lines were left out. Paths on the server's machine are written relative to the server folder.
- `resource start`, `reload` and `reload_models` answer once the resource's files are read, if the same player is still
  connected; a player who joins later with the same id never gets the answer. The operation is not undone when the
  player leaves. If the server stops before the files are read, the resource does not start and the answer says so.
- The server holds the command `rcon` itself: no resource sees it, and `dlmp.add_command_handler("rcon", ...)` returns
  `nil, err`.

Every line except an empty one is written to the server log with the player as they were when they sent it: the name,
the id, the account and the roles. A line the player's rights do not allow, and every `password` line, is logged as a
warning:

```
INFO [AUDIT] game console player="Trin" id=4 account="9f86…" roles=moderator command="ban 7 60 spam" outcome=Success
WARN [AUDIT] game console player="Neo" id=3 account="-" roles= command="shutdown" outcome=Forbidden
```

Nothing typed after `password set`, or after `password` or `login` in another form, is logged. A resource's console
command is logged with its arguments, so do not pass secrets as arguments to one.

## Audit

Every role change, including the end of a time-limited role, and every entry a resource adds are written to the server
log:

```
INFO [AUDIT] role action="role_add" issuer="operator night-shift" target_account="9f86…" target_name="Trin" target_id=4 role="helper" ends_at=never before="" after="helper" reason="passed the trial"
INFO [AUDIT] role action="role_expire" issuer="server" target_account="9f86…" role="builder" ends_at=1800003600 before="helper,builder" after="helper"
INFO [AUDIT] resource action="reports:close" issuer="player Neo" issuer_account="7c4a…" issuer_id=3 target_account="9f86…" target_name="Trin" target_id=4 reason="spam" data="{\"report\":17}"
```

Every value that could hold any text is quoted, and a character that could pass for another line or field is escaped.
Remote console lines are logged as described in [Audit](remote-console.md#audit), and lines from the game as described
in [The console from the game](#the-console-from-the-game).

The same entries reach every resource as the `audit(entry)` event, so a resource can keep its own history of staff
actions, show it in a panel or send it to a chat channel:

```lua
local history = {}

dlmp.add_event_handler("audit", dlmp.root, function(entry)
    -- entry.action: "role_add", "role_remove", "role_expire" or "<resource>:<action>"
    -- entry.issuer: { kind, name, account, id }; entry.target: { account, name, id } or nil
    -- entry.role, entry.ends_at, entry.before, entry.after: for a role change; entry.data: for a resource's entry
    table.insert(history, entry)
end)
```

A resource adds an entry for an action of its own with `dlmp.audit(action, { issuer, target, reason, data })`. The
entry names the action `"<resource>:<action>"`; `issuer` must be an issuer that still works, and without one the entry
names the resource itself as the issuer. `data` is plain data that encodes as JSON in up to 4 KiB.

```lua
dlmp.add_command_handler("warn", function(player, id, ...)
    local issuer = dlmp.issuer()
    local n = math.tointeger(tonumber(id))
    local target = n and n >= 0 and n <= 0xFFFFFFFF and dlmp.get_player(n)
    if not issuer or not player:has_right("moderation:warn") or not target then
        return true
    end
    local reason = table.concat({ ... }, " ")
    target:send_message("Warning: " .. reason)
    dlmp.audit("warn", { issuer = issuer, target = target, reason = reason })
    return true
end)
```

## In resources

Resources read rights from the server and keep no rights of their own; the functions are listed in
[`dlmp.lua`](../../resources/.types/dlmp.lua):

- `player:has_right(right)` answers from the roles that act in the player's session at the moment of the call, so ask
  at every action and keep no copy of the answer. A malformed name, an unknown right of the server and a right that a
  running resource does not declare raise an error, so a typo fails at once.
- `player:outranks(target)`, `player:rank()`, `player:roles()` and `player:account()`; `dlmp.roles()` and
  `dlmp.role_assignments([account])` list the definitions and who holds what, offline accounts included.
- `player_role_change(player, role, held, reason)` fires for every connected player of an account whose role changed.
  A resource that granted something lasting on a right, such as an editing session, ends it there, or checks the right
  at every action.
- `dlmp.add_console_command(name, fn, { right = "<right>" })` names the right, one the resource declares, that lets an
  operator or a player with [`/rcon`](#the-console-from-the-game) run the command at all; a command without a right
  runs only for the local console and holders of `"*"`. A command whose arguments choose actions of different weight
  checks the finer rights in its handler with [`dlmp.issuer()`](#issuers), as the bundled `ban` does. A handler that
  refuses returns `false`, so the audit records the command as failed rather than run:

  ```lua
  dlmp.add_console_command("ban", function(target, minutes, ...)
      -- A console command handler always has an issuer.
      if tonumber(minutes) == 0 and not assert(dlmp.issuer()):has_right("demo:ban_permanent") then
          print("ban: refused: a permanent ban needs the right demo:ban_permanent")
          return false
      end
      -- ...
  end, { right = "ban" })
  ```

## Issuers

An issuer is the person behind a request, and only the server makes one. `dlmp.issuer()` returns it in the resource
whose handler received the request:

| Request | Issuer |
|---|---|
| A line in a [console command](../scripting/events.md#console-commands)'s handler | The local console, the operator, or the player who ran it with [`/rcon`](#the-console-from-the-game) |
| A player's command, an answer to a dialog, a pick or close of a menu, an action of a view or a HUD page, a key action (`player_action`) other than the release the server raises when it takes a held action back | The player |

Anywhere else, such as in a timer, in another event or in another resource, `dlmp.issuer()` returns `nil`. An issuer
works in the handler and in the tasks the handler starts, for at most 60 seconds after the request, which covers
storage queries and HTTP requests; a request that reaches its handler later than that has no issuer, so a handler
checks that `dlmp.issuer()` returned one before it acts. Kept anywhere else, every method of the issuer raises an error.
A player's issuer also stops working once the player leaves, even if a new player gets the same id.

The issuer carries the methods of authority: `kind()`, `name()`, `player()`, `account()`, `has_right(right)`,
`outranks(target)`, `grantable_roles()`, and `add_role(target, role, { seconds, reason })` and
`remove_role(target, role, { reason })`, which go through the same checks, the same write and the same audit entry as
the `role` console command. The rights, grants and rank an issuer acts with are read at every call: a role taken away
after the request no longer counts.

**Trust.** Only install resources you trust. Any resource can kick players, ban them or change the server password.
The issuer identifies whose request the resource is handling. Role changes require an issuer with permission to grant
or revoke that role. Audit records can name a user only while the resource is handling that user's request.

`dlmp.audit` records an action without checking permissions. The resource must check the user's rights
before performing the action and logging it.

## Staff tools

Staff tools are resources built on these rights rather than rights systems of their own:

- **Admin panels.** A panel lists the roles with `dlmp.roles()` and who holds them with `dlmp.role_assignments()`,
  offers the roles from `issuer:grantable_roles()`, and calls `issuer:add_role` or `issuer:remove_role` in the handler
  of the panel's action, such as a view action, a dialog answer or a command, so every change runs in the name of the
  staff member who made it:

  ```lua
  on_action = function(view, name, args)
      local issuer = dlmp.issuer()
      if name == "give_role" and issuer then
          local ok, err = issuer:add_role(args.account, args.role, { reason = args.reason })
          view:send("result", { ok = ok == true, error = err })
      end
  end
  ```
- **Duty.** Track shifts in the staff resource and check both duty status and permission
  (`on_duty[player:id()] and player:has_right("staff:respond")`). Other resources and console commands
  cannot see that local state. A self-assigned shift role could remain active after the role that authorized it expires.
- **Limits on punishments.** A moderation resource checks rights and ranks (`player:outranks(target)`), keeps its
  counters, such as bans per hour, in its storage, and builds reports and statistics from the `audit` event.
- **A second factor.** Mark staff roles with `confirm`; the auth resource asks for a code at sign-in, or when
  `player_role_change` with `"granted"` gives such a role to a session that is not confirmed, then calls
  `confirm_roles()` (see [A second factor](#a-second-factor)).
- **Faction ranks** are game data of the faction resource, which may use rights for the staff who manage factions.

## Limits

Up to 128 roles, each with up to 1024 rights of its own and up to 128 included and granted roles; up to 256 rights per
resource; up to 10,000 role assignments; a reason of up to 256 bytes; the data of an audit entry of up to 4 KiB of
JSON. Roles are meant for staff and permissions, which run to hundreds of accounts even on a large server. Keep
membership in game groups, such as factions, jobs or donor perks, in the game mode's storage.
