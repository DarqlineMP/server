# A resource raises the events it declares, and the resources that depend on it handle them

Status: Accepted (2026-12-17); revised 2026-12-20: events the publisher raises during its `resource_stop` wait for the
handlers of that stop to return

## Context

Resources call each other through exports ([ADR 0025](0025-resource-exports-and-reload.md)), and a call needs a callee
the caller knows. Some news has many listeners that the source does not know: an accounts resource tells that a player
signed in, and a chat, a scoreboard and a game mode each react to it. With exports alone, the accounts resource would
have to import and call every listener, which turns its manifest into a list of everything installed on the server.

Lua values cannot cross between resource VMs, and the resource host is already borrowed while a callback runs, so an
event raised from Lua has to reach the listeners' VMs the way an export call reaches its callee. The game event stream
([ADR 0048](0048-game-event-stream.md)) carries what happens in the game, in the order the server committed it; a
resource's own news is a different thing.

## Decision

- **Events are declared in the publisher's manifest.** `[server] events = ["name", ...]` in `resource.toml` lists the
  events a resource raises: names of `[a-z0-9_]`, 1 to 32 bytes, without duplicates. The set is visible before any code
  runs, like the exports.
- **An event lives in its publisher's namespace.** Its full name is `<resource>:<event>`, as in `accounts:login`.
  Built-in events have no `:`, so the names never collide. Only the publisher raises its events:
  `dlmp.trigger_event(event, ...)` takes the short name, and a name the calling resource does not declare is a Lua
  error.
- **Subscribing goes along a declared dependency.** `dlmp.add_event_handler("<resource>:<event>", element, fn, opts)`
  accepts the resource's own events and the events of a resource in its `[server] dependencies`; any other name returns
  `nil, err`. While the publisher runs, the event must be one it declares. While it does not run, only the form of the
  name is checked: a name that no manifest can declare returns `nil, err`, and any other name is registered. The
  publisher does not know its subscribers; the subscribers know the publisher and are started after it.
- **The source is the publisher's resource root.** Handlers on `dlmp.root` hear every resource's events, and the
  publisher's own handlers may sit on its `dlmp.resource_root`. Who an event is about is an argument.
- **Arguments are copied as plain data,** by the rules of exports: nil, booleans, numbers, strings and tables of those,
  nested at most 16 levels deep. A player crosses as its `id()`. The arguments are copied out of the publisher once,
  before any handler runs; a function, a handle or a cycle raises an error in the publisher, and no handler runs. Every
  handler gets its own copy.
- **Dispatch is synchronous.** The handlers run inside `dlmp.trigger_event`, before it returns, by priority and then in
  the order they were registered across all resources, the same as built-in events. The set of handlers is fixed before
  the first one runs. While a handler runs, `dlmp.event_name` is the full name, `dlmp.source` the publisher's resource
  root and `dlmp.this_resource` the subscriber; a VM that was inside a callback of its own gets that context back
  afterwards.
- **Events raised while the publisher stops wait for its stop.** In its own `resource_stop` handler, a resource that
  announces an end for each of its players would spend its stop's time limit on its subscribers and leave the rest
  without the news. So while the handlers of its `resource_stop` run (its own, and those on `dlmp.root` of other
  resources, which may call its exports), its `dlmp.trigger_event` copies the arguments and returns at once; once the
  last of them returns, the server runs the queued events in order, each handler on its own time limit and none on the
  publisher's, before the resource's entities go and before the players of a stopping auth resource are disconnected.
  A stop queues at most 4096 events with at most 64 MiB of arguments together (the measure of exports); one more
  raises an error in the publisher.
- **An event carries no answer.** Return values are ignored, nothing can refuse an event, and `dlmp.trigger_event`
  returns nothing. A resource that needs an answer calls an export.
- **A failing subscriber does not fail the publisher.** An error in a handler, or a handler past its own time limit, is
  logged, and the other handlers still run. The time the handlers take counts against the publisher's time limit, as the
  time of an export call does: when the publisher's limit runs out, `dlmp.trigger_event` raises the time-limit error in
  the publisher after the handler that was running, and the remaining handlers do not run.
- **Nesting is bounded together with export calls.** An event raised from a handler of another event, an export call
  inside a handler and an event raised inside an export all add to one count of nested calls between resources, capped
  at 16. Past the cap, `dlmp.trigger_event` raises an error in the publisher and no handler runs.
- **Subscriptions belong to the subscriber and follow it.** A stop or reload of the subscriber revokes its handlers like
  everything else it registered. A subscription names the event, not a VM, so it outlives a stop or reload of the
  publisher and hears the publisher again once it raises the event. Nothing is queued while the publisher is down. A
  handler put on the publisher's resource root, kept from `dlmp.source`, hears only that run of the publisher: a reload
  gives the publisher a new resource root.
- **Events between resources are not game events.** They do not enter the game event stream and have no step time. An
  event raised from a handler of a game event is handled before that handler returns; the game events the subscribers
  cause go into the stream as always.

## Consequences

- A resource can announce news to any number of listeners without naming them, and a listener can be added or removed
  without touching the publisher.
- Every pair of resources that talk to each other is still linked by a dependency in one of their manifests, so a
  misspelled resource name fails at once.
- The publisher knows that its subscribers have seen the event when `dlmp.trigger_event` returns, and they see the
  state the publisher had when it raised it; during its `resource_stop`, they see it after the stop's handlers, with
  the state the publisher left. A subscriber may call the publisher back, so the publisher updates its own
  state before it raises an event.
- A slow subscriber slows the publisher, which waits for it.
- Handles cannot be passed; a player handle that crosses between VMs, and a source element other than the publisher's
  resource root, are not part of this decision. Events between resources do not reach clients.

## Alternatives considered

- **Declaring events at run time, as MTA's `addEvent`.** Rejected: the set of events would surface only when the code
  runs, and a misspelled event would be found late, as with exports registered at run time.
- **One global namespace of event names.** Rejected: two resources would collide on a name like `login`, a resource
  could raise another one's event, and nothing would tell a subscriber who raises it.
- **Subscribing without a declared dependency.** Rejected: the manifests would no longer name every pair of resources
  that talk to each other, and a subscription to a misspelled resource would wait in silence.
- **Queuing the event in the game event stream.** Rejected: the subscribers would see the event later, in a state the
  publisher has already changed, and the publisher could not rely on them having seen it, as an accounts resource
  needs when it announces a sign-out before the other resources take the player down.
- **Refusable events between resources.** Rejected: an answer is the job of an export, which reaches one declared
  partner; a refusal made of the votes of every subscriber would hide who decided.
- **Passing handles by converting them to ids and back.** Left out: it would change the rules of exports too and is a
  decision of its own.
