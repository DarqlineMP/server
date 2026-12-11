# Resource VMs collect garbage at a pause of 150

Status: Accepted (2026-12-10).

## Context

Each resource runs in its own Lua 5.4 VM with Lua's incremental garbage collector. The collector starts a cycle when the
heap reaches its pause, a percentage of what the previous cycle left: 200 by default, so a cycle starts once the heap
has doubled.

Every handle the server gives a resource, such as a player, a vehicle or the `dlmp.source` of a callback, is a userdata
with a finalizer. Lua frees an object with a finalizer one cycle later than other garbage: the cycle that finds it dead
runs its finalizer and keeps it, and counts it in what it left. When all of the garbage is handles, each cycle leaves
at least every handle that died since the cycle before, and the next cycle waits until the heap doubles that. The
collector never catches up, and the heap grows without bound. When only part of the garbage is handles, the heap levels
off, but the larger that part, the higher it levels off, with no limit as the part nears the whole. Such garbage is
common: the server makes a `dlmp.source` handle for every callback, and a resource that reads handles from the server
in a loop makes more.

The step that ends a cycle runs all at once and walks every object with a finalizer, dead or alive, so it gets longer
as the heap grows.

On a test bench with a thousand bots and the bundled resources, the Lua heap grew by 2.4 MiB a minute while its live
part stayed at 1.2 MiB: from 17 to 73 MiB in 30 minutes, and the server's resident memory from 124 to 215 MiB. The two
cycles that ended in that time held the server loop for 46 and 88 ms, against a budget of 50 ms for one step, and a
full collection at the end took 321 ms.

## Decision

- **Each resource VM's incremental collector runs with a pause of 150.** Lua 5.4 stores the pause in steps of 4, so it
  takes effect as 148. The step multiplier and the step size stay at Lua's defaults.
- **The server sets the pause when it creates the VM**, before any of the resource's code runs. A resource may change
  its own VM's collector with `collectgarbage`.

## Consequences

- The heap levels off whatever share of the garbage is handles: a cycle starts once the heap has grown by 48 % of what
  the last cycle left, so each cycle keeps fewer than half as many handles as the one before plus those of its own run.
  When all garbage is handles, the heap peaks at about three times its live part plus what one cycle allocates.
- The step that ends a cycle walks only the handles of about one cycle, so it stays short.
- Cycles start sooner, so the collector is at work more of the time and does more work for each byte a resource
  allocates. In a 30-minute run on the same bench at this pause, the Lua heap stayed between 1.7 and 2.3 MiB, the
  longest tick step of a minute stayed under 11 ms, and a full collection at the end took 2 ms. The slowest handler
  call of a minute went from a median of 0.8 ms to 2.2 ms, with the worst one unchanged at 8 ms.

## Alternatives considered

- **The generational collector.** Rejected: its major collections run a full collection in one step. In a test VM with
  23 MiB of live data, one callback took 35 ms in generational mode against 4 ms with the incremental collector at a
  pause of 150.
- **One `dlmp.source` handle per element instead of one per callback.** Rejected as the fix: it removes only the
  server's own garbage, while a resource that reads handles from the server in a loop makes the same kind. The cache
  would also have to follow elements as they come and go.
- **A lower pause, such as 120.** Not needed: it keeps the heap closer to its live part, but cycles start more often,
  and 150 already bounds the heap.
- **A full collection from the server loop at intervals.** Rejected: a full collection runs in one step that grows
  with the heap; under a thousand bots, collecting 10 MiB of garbage took 46 ms.
