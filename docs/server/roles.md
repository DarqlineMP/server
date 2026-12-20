# Roles and rights

Staff on a server, such as administrators, moderators, helpers and builders, hold roles that you define in
`server.toml`. A role is a set of rights, and a right names one action: running `resource stop`, banning a player for
good, editing a map. The server checks a right at the moment of the action, and resources ask the server too, so a chat
resource, a map editor and an admin panel from different authors all follow the same roles.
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
| `includes` | Roles whose rights and grants this role has too, along with those of the roles they include. The definitions may not form a cycle. |
| `rank` | 1..100: the role is a staff level. Only a role with a higher rank may include it. |
| `grants` | The roles a holder may hand out and take away; `"*"` means every role. |
| `confirm` | The role acts only in a session the auth resource has confirmed, for example after a second factor (see [A second factor](#a-second-factor)). A role that includes such a role waits as well. |

A role without a rank, such as `builder`, adds rights without making its holder outrank anybody, and it passes its
rights only to a role that includes it. A role is named `[a-z0-9_-]`, 1..32 bytes; up to 128 roles may be defined.
A change to `[roles]` takes effect at the next start.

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

- **Players, by account.** The [auth resource](configuration.md) names each player's account when it lets the player
  in; the bundled `accounts` resource gives every profile a random key. A guest, and every player on a server without
  an auth resource, holds no role. An account holds at most one role with a rank and any number of roles without one;
  every connection of the account holds them.
- **Operators of the [remote console](remote-console.md).** An `[[operators]]` entry names its `roles`, at most one of
  them with a rank. They act without a confirmation and change with the configuration.
- **The local console** on the server's standard input holds every right, may hand out every role and outranks
  everybody.

A holder's rights are the union of the rights of all its roles, and its rank is that of its role with a rank, or 0.
One person outranks another when their rank is higher than the rank of the other's account.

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

An issuer may give or take away a role only if the role is in the issuer's grants and the issuer outranks the target
account. A role with a rank needs an issuer of a higher rank than that role. Giving an account a role with a rank
replaces the role with a rank it held, so the issuer must be allowed to take that one away as well. Nobody changes
their own roles. A grant does not have to be among the issuer's own rights: whoever writes `grants` decides what each
role may hand out.

### Time-limited roles

A role given for some minutes ends by itself in the first server step after its time, even across restarts; the change
is announced and logged like any other, with the server as the issuer. The server keeps no earlier role to return to:
a moderator promoted to administrator for a week has no role with a rank when the week is over. To lend rights for a
time, give a role without a rank.

## A second factor

A role with `confirm` acts only in a session that the auth resource has confirmed with `confirm_roles()`, on its pending
connection before it accepts it or on the player later, for example after the player enters a one-time code. The
account holds the role from the moment it is given, and its rank protects the account at once, but its rights, grants
and rank count for what the player does only after the confirmation. The confirmation lasts until the session ends:
every new connection starts unconfirmed. The auth resource hears `player_role_change` with `"granted"` when a session
that is not confirmed gets such a role, and can ask the player then. When and how to confirm is the auth resource's
policy; the bundled `accounts` resource confirms nobody.

## The role list

The server keeps who holds which role in `roles.toml`, next to `resources/`, and writes the whole file before a change
takes effect. When the write fails, the change is refused and nothing is announced.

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

**Trust.** Resources are code you installed: any of them can kick, ban or change the server password, and the issuer
does not confine them. What the issuer guarantees is that a role changes only while a resource handles the request of
a person who may hand it out or take it away, and that an audit entry names a person only while a resource handles
that person's request. `dlmp.audit` checks no rights: a resource checks the right for an action before it records the
action. The resource that handles the request answers for what it makes of it, so install staff tools only from authors
you trust, as with any resource.

Rights apply to people, not to resources: any resource can call any function of the API, and no function changes a
role without an issuer.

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
- **Duty.** Whether a staff member is on duty is state of the staff resource: it keeps the shift and checks it together
  with the right (`on_duty[player:id()] and player:has_right("staff:respond")`). Console commands and other resources do
  not see the shift. A role that holders would give themselves for a shift is not a substitute: it would outlive the role
  that allowed it when that role is taken away or ends.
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
