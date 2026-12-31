# A garbage collector pause of 150 for resource Lua VMs

Status: Accepted (2026-12-10).

## Context

Each resource runs in a separate Lua 5.4 VM with incremental garbage collection. The pause setting
determines when the next cycle starts. At the default of 200, the heap must reach twice the size
it had at the end of the previous cycle.

Player and vehicle handles, including a callback's `dlmp.source`, are Lua userdata with finalizers.
When Lua detects an unreachable handle, it runs the finalizer but retains the handle until the next
collection cycle. The retained memory counts toward the threshold for that next cycle.

If all garbage consists of handles, each cycle retains the handles discarded since the previous cycle.
Doubling the threshold each time allows the heap to grow without bound. If only some garbage consists
of handles, the heap stabilizes at a higher level as the proportion of handles increases.
The server creates a `dlmp.source` handle for every callback. A resource that retrieves handles in a loop
can produce many more.

The final step of each cycle visits every object with a finalizer, including live ones. It runs without
interruption, so as the heap grows, the server spends longer in that step.

In a 30-minute test with 1,000 simulated players and the bundled resources, the Lua heap grew from
17 to 73 MiB while live data stayed at 1.2 MiB. The server's resident memory rose from 124 to 215 MiB.
The two completed cycles blocked the server loop for 46 and 88 ms respectively, against a 50 ms step
budget. A full collection at the end took 321 ms.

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
