# Thousands of resource models: free model numbers, manifests over HTTP, models loaded on demand

Status: Accepted (2026-11-30); amends [ADR 0049](0049-resource-client-files-and-views.md) (how the manifest travels,
the file limits, the cache) and [ADR 0074](0074-resource-models.md) (numbers, per-server budgets)

## Context

[ADR 0074](0074-resource-models.md) gave resource models 256 numbers at the top of the game's model space and loaded
every announced model on every client when its files arrived, with the images of all of them within 256 MiB. A map
pack or a server with its own props needs hundreds or thousands of models, and a single resource could ship at most 64
client files in 16 MiB.

The game keeps 20 000 model numbers. Of them, 4820 above 1000 have no model of the game and no model data, the same on
every client of the supported build. Numbers below 1000 are left alone: the game takes some of them while it runs.
Going past 20 000 would mean moving the game's model arrays, which is not needed while this many are free.

Raising the limits within the old design breaks two other things. A manifest of 2048 files sent as packets of 7 entries
takes about 300 reliable packets per resource, more than a connection's reliable queue holds when a player joins a
server with several such resources. And loading every model on every client costs memory and load time for models the
player never sees.

## Decision

- **Numbers.** Resource models take the 3739 free numbers listed in
  [Resource models](../protocol/resources.md#resourcemodels-0xb4); the free numbers 18919..19999 stay with clients for
  scaled copies of the game's models. The list is part of the protocol: a client checks every announced
  number against it. A server runs up to 3739 resource models at once.
- **Limits.** A resource has up to 1024 models and up to 2048 client files of up to 4 MiB each and 256 MiB together.
  Up to 64 running resources have client files, as many as a client holds manifests of, with up to 16 384 files and
  1 GiB together; a start past any of these limits is refused.
- **The manifest goes over HTTP, its hash over the session.** `ResourceFiles` carries the number of files and the size
  and SHA-256 of the manifest; the client fetches the manifest from `GET /<resource>/manifest` like a client file and
  uses it only when its size and hash match and its entries keep the limits. The session still authenticates every
  byte the client uses, and one packet announces a resource whatever its size. `ResourceModels` goes in parts of 128
  models.
- **Models load on demand.** A client loads a model when an object of it is shown to it or the Studio's library shows
  its card, and unloads it when neither has asked for it for 30 seconds. The images of the loaded models stay within
  67 108 864 pixels (256 MiB at 4 bytes a pixel): a model past that waits while models nothing uses go, longest unused
  first, and its objects wait with it. The server no longer counts images across resources; a model's own image limit
  stays.
- **Lua names numbers back.** `dlmp.get_model_name(number)` gives the model and resource that hold a number, so a
  resource that takes model numbers from players can tell the game's models from resource models.

## Alternatives

- **Send the manifest in more session packets, as the queue drains.** It keeps HTTP out of the trust chain, but needs a
  per-connection send state for every resource and still costs hundreds of packets per join. The hash in the session
  gives the same guarantee with one packet.
- **Load every model, as before, with a larger budget.** Simple, but memory and join time grow with every model a server
  ships rather than with what a player sees.
- **Move the game's model arrays past 20 000.** More numbers, at the cost of patching every place that bounds a model
  number; not needed for 3739 models.

## Consequences

- A server can run thousands of models, and a player pays for the ones near them: memory and load time follow what is
  shown, not what is announced.
- An object of a model that is not loaded yet appears a moment later than the others: a model loads in a few
  milliseconds a frame, one at a time. A scene whose shown models need more than 256 MiB of images shows some of them
  only when others go.
- Model numbers lie inside the game's range rather than after it, so a number alone does not say whether a model is
  the game's: resources ask `dlmp.get_model_name`.
- The protocol revision changes: an older client cannot read the new `ResourceFiles` and `ResourceModels`.
