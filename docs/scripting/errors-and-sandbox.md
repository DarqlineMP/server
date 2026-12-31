# Errors and the sandbox

## Error model

The scripting API reports a failure in one of two ways, depending on whose mistake it is.

### `nil, err`: the server said no

A call that is well formed but cannot be done returns `nil` and a readable error message instead of raising. On
success it returns `true`, a handle or the value it reads.

```lua
local ok, err = player:set_health(100)
if not ok then
    print("set_health failed: " .. err)
end

local vehicle, err = dlmp.create_vehicle({ model = 411, x = 2470.0, y = -1660.0, z = 13.3 })
```

Typical reasons: the element is gone (a player who left, a destroyed vehicle), a value is out of range, or the current
state forbids it (a seat that is taken, a wreck). The server checks every request itself; the message is for logs and
for the player, not for parsing. A few lookups answer `nil` without a message when there is simply nothing to find:
`dlmp.get_player(id)` for a free id.

### Raised errors: the script is wrong

A programming mistake raises a Lua error inside the running callback:

- an argument of the wrong type, a missing required field, or a handle of the wrong family
  (`dlmp.destroy_vehicle(pickup)`);
- anything but `true`, `false` or `nil` where the reference types the parameter or field as `boolean`: `0` and `"false"`
  raise, and `nil` is `false` or the default of the field;
- a number with a fractional part where the reference types the parameter as `integer`: `2.0` passes, `2.5` raises,
  as Lua's own `string.rep("x", 2.5)` does;
- a string outside a fixed set where the API names one (an unknown `priority`, an unknown option field where the
  reference says so);
- a call that reads or changes the game at load time, at the top level of a script or module: the server is reachable
  only from callbacks, while registration (`dlmp.add_event_handler`, `dlmp.add_command_handler`,
  `dlmp.add_console_command`, `dlmp.set_timer`, `require`, `dlmp.import`) works at load time;
- `dlmp.import` of a resource that is neither a declared dependency nor a running resource that depends on the caller,
  and a call through an import that cannot be made
  ([Calling other resources](resources.md#calling-other-resources));
- a `require` that cannot load its module;
- the [time limit](#time-limit).

`pcall` catches a raised error like any Lua error, except past the [time limit](#time-limit). The reference
[`dlmp.lua`](../../resources/.types/dlmp.lua) notes the cases that raise where the rules above do not make them obvious.

### Errors in callbacks

An error that escapes a callback is logged with its resource and stops only that callback. The resource keeps running,
and what the callback already did before the error stays done: the server applies each call when it is made, there is
no rollback.

| Callback | What an escaping error does |
|---|---|
| top-level script code, a module loaded at start | the start fails and is rolled back ([Start](resources.md#start)) |
| `resource_start` handler | the start fails; what the start created is removed |
| `resource_stop` handler | logged; the stop goes on |
| handler of a refusable event | logged; counts as a refusal; the other handlers still run |
| `player_auth` handler | logged; the connection is turned away, unless the handler had already accepted or rejected it |
| any other event handler | logged; the other handlers still run |
| player command handler | logged; the command is not consumed and the next handler runs |
| console command, timer, storage, HTTP, view, dialog, menu and offer callbacks | logged; a repeating timer keeps running |
| a task ([`dlmp.async`](../../resources/.types/dlmp.lua#dlmp.async)) | logged with a traceback; the task ends, and the code that started it goes on. A task that signs a waiting connection in turns it away, unless it was already accepted or rejected |
| an exported function | raised again in the caller, at the import call |

### Refusable events fail closed

A refusable event ([Refusable events](events.md#refusable-events)) is refused when any handler returns `false`, raises
an error or runs past the time limit, also when the handler caught the time-limit error itself with `pcall`. A broken
filter therefore blocks what it was meant to judge instead of letting it through
([ADR 0038](../adr/0038-refusable-events-fail-closed.md)). The same holds for the auth resource: a `player_auth` handler
that fails turns the connection away.

## Sandbox and runtime limits

The sandbox keeps a broken resource from taking the server down with it: a resource has no file, process or network
access of its own, an endless loop ends with its callback, and a VM that keeps allocating hits its memory limit. It is
not isolation from hostile code: every resource shares the server's process and memory, so a server runs only
resources its operator trusts ([Server](../server/README.md)).

### One VM per resource

Every resource runs in a Lua 5.4 VM of its own. Resources share no globals, tables or handles; they meet only through
exports, whose arguments are copied ([Calling other resources](resources.md#calling-other-resources)). Scripts never see
the server's internals, the network or the wire protocol: they act only through `dlmp`.

### Libraries

| Available | Not available |
|---|---|
| the base library without `load`, `loadfile` and `dofile`; `print` writes to the server log, tagged `[lua:<resource>]` | `os`, `io`, `debug`, `package` |
| `setmetatable` with any metatable but one with a `__gc` field, which raises an error | finalizers (`__gc`): Lua runs them where the time limit cannot stop them |
| `string`, `utf8`, `table`, `math` | `coroutine` (tasks are [`dlmp.async`](../../resources/.types/dlmp.lua#dlmp.async)) |
| `require` for the resource's own modules ([Modules](resources.md#modules-require)) | native modules |

`string` works on bytes: `#s` and `string.sub` count bytes, and a cut at a byte limit can split a character of
Cyrillic or any other text outside ASCII. `utf8` works on characters: `utf8.len(s)` counts them,
`utf8.offset(s, n)` gives the byte where the `n`-th one starts, and for `#s > limit`,
`s:sub(1, utf8.offset(s, 0, limit + 1) - 1)` keeps at most `limit` bytes without splitting one: with `n = 0`,
`utf8.offset` moves back from byte `limit + 1` to the start of its character. Text from players can be malformed:
`utf8.len` returns `nil` and the byte position of the first bad sequence, `utf8.codes` and `utf8.codepoint` raise an
error at a bad sequence, and `utf8.offset` with any `n` but `0` raises an error when it starts at a continuation byte.

### Files and network

A resource has no general file, process or network access. It reaches only:

- its own `.lua` modules, read through `require`;
- any file of its folder, read whole as a string through
  [`dlmp.read_file`](../../resources/.types/dlmp.lua#dlmp.read_file), up to 4 MiB and without writing
  ([Data files](resources.md#data-files), [ADR 0131](../adr/0131-resource-reads-its-own-files.md));
- its own map documents in `maps/<name>.toml`, read and written through `dlmp.read_map`, `dlmp.save_map`,
  `dlmp.list_maps` and `dlmp.load_map` ([ADR 0043](../adr/0043-edit-session-and-map-documents.md));
- its own storage namespace through `dlmp.db` ([ADR 0054](../adr/0054-resource-storage.md));
- its client files, which the server reads at start and serves to players;
- HTTPS services on public addresses through [`dlmp.http`](../../resources/.types/dlmp.lua#DlmpHttp.request)
  ([ADR 0076](../adr/0076-outbound-https-from-resources.md)). Loopback, private and link-local addresses stay out of
  reach, also through a name that resolves to one.

Every file the server reads for a resource (`resource.toml`, scripts, modules, migrations, client files, maps and data
files) is followed through links and must end at a regular file inside the resource folder. A link to another place in
the folder works; a link out of it fails the start, the `require`, the map call or the read, and the error names the
path, never the content of the file. The resource folder itself may be a link.

### Time limit

Every entry into a resource's Lua code has a budget of 1 second of wall-clock time: a script at load, an event
handler, a command, a timer, a callback, the resume of a task and an exported function called by another resource
(which gets a budget of its own). A module runs on the budget of the code that requires it: a script and the modules it
loads share one second. A task runs on the budget of the code that starts it until its first wait.

- The VM checks the budget every 10 000 instructions. Past it, the check raises
  `resource callback exceeded the time limit`, and keeps raising at every later check.
- Past the budget, `pcall` and `xpcall` raise that error again when the call they protect returns, and `xpcall` no
  longer runs its message handler: catching the error buys no time, also in a loop.
- The caller's budget keeps running while an exported function it called runs on its own budget. A caller past its
  budget gets the error when the export returns, so a loop of export calls ends with the caller's budget too.
- The budget also stops the library functions whose work does not depend only on the size of their arguments:
  `string.find`, `string.match`, `string.gmatch` and `string.gsub` with a pattern that backtracks, and
  `table.insert`, `table.remove` and `table.move` with a length or a range far past the table's contents. To search
  for a text a player typed, pass `plain` (`string.find(s, text, 1, true)`): as a pattern, it can raise an error or
  spend the whole budget. Other library calls run to their end, which their arguments bound: sorting a huge table is
  noticed only after it returns. Each `utf8` function reads its string at most once, and `utf8.char` writes one
  character per argument. `dlmp.json.encode` and `dlmp.json.decode` stop at 4 MiB of JSON. `dlmp.base64_encode`,
  `dlmp.base64_decode`, `dlmp.url_encode`, `dlmp.sha256` and `dlmp.hmac_sha256` read each argument once and take at
  most 4 MiB. `dlmp.read_file` reads at most 4 MiB from disk, which holds the server's loop for as long as the disk
  takes: a resource reads its data at start rather than in every event.
- The error is handled like any other error of that callback ([Errors in callbacks](#errors-in-callbacks)); the VM
  goes on running.
- A resource that has slow work to do splits it over timers; storage and HTTP requests run off the main loop by
  design, and a task that waits for one holds no time while it waits.
- The server times every entry. The [performance report](../server/README.md#performance-report) shows the Lua time of
  each resource and its slowest calls, and a call longer than `[metrics] slow_lua_call_ms` (50 ms by default) is
  logged with the file and line of its function.

### Memory

Each VM may hold 256 MiB. An allocation past it raises `not enough memory` in the running callback, which `pcall`
catches like any error; the VM goes on running, and what it holds stays held. One call that asks for more at once, such
as `string.rep("x", 1 << 30)`, fails the same way without allocating. The limit is per VM: many resources together can
still use more.

Each VM runs Lua's incremental garbage collector with a pause of 150 instead of Lua's 200. Handles, such as players
and vehicles, have finalizers, and Lua frees them a cycle later than other garbage; at the default pause, garbage made
only of handles grows the heap without bound, and garbage made mostly of handles lets it level off far above what the
resource keeps alive ([ADR 0122](../adr/0122-resource-vms-collect-garbage-at-a-pause-of-150.md)).
`collectgarbage` changes the collector of the resource's own VM only.

### Threading and timing

- All Lua code runs on the server's main loop, one callback at a time; nothing runs in parallel, and no callback is
  interrupted by another. A callback runs to its end before the server goes on.
- A callback cannot wait. Work that takes time answers later through a callback: storage requests in a later server
  step, a player's dialog answer when it comes, a timer when it is due.
- A task started with [`dlmp.async`](../../resources/.types/dlmp.lua#dlmp.async) waits in an `_await` call such as
  [`dlmp.db.query_await`](../../resources/.types/dlmp.lua#DlmpDb.query_await) or in
  [`dlmp.sleep`](../../resources/.types/dlmp.lua#dlmp.sleep): the server resumes it with the answer, or when the time
  comes, in a later step, as a callback of its own. Between two segments other callbacks run and the world changes, so a task
  checks again what it relies on ([ADR 0068](../adr/0068-lua-tasks.md)).
- A server step has one time ([ADR 0046](../adr/0046-server-step-time.md)); timers count from the time of the step
  that set them.
- Recursion between resources is bounded: export calls and events between resources nested more than 16 deep together
  raise an error.
