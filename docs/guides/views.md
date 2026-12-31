# Building views

A view is a web page that a resource displays in the game. The page renders data from the server
and sends action requests back to the resource, which decides how to handle them.

See [Client files and views](../scripting/resources.md#client-files-and-views) for the manifest,
[`dlmp.open_view`](../../resources/.types/dlmp.lua#dlmp.open_view) for the Lua API and
[ADR 0049](../adr/0049-resource-client-files-and-views.md) for design details. This guide covers the page itself.

A page can be three hand-written files, as in the [`sandbox`](../../resources/sandbox/) resource, or the output of a
build tool. The platform does not depend on any framework.

A [HUD page](../scripting/resources.md#hud-pages) can display a logo, counters or custom chat on every
player's screen. Use `dlmp.focus_hud` to make the page interactive. HUD pages have additional restrictions,
including no support for `secure`. To try the `sandbox` example (`ui/hud.html`), use `/hudpage` to display
the page and `/hudmenu` to interact with its menu.

## Start from the template

[`resources/view_preact`](../../resources/view_preact/) is a complete view resource: Vite, TypeScript and Preact, with
ESLint and Prettier configured. It needs Node.js 20.19, 22.13 or later.

```sh
cd resources/view_preact
npm install
npm run build
```

The build writes the page to `ui/`, and the manifest declares the whole folder:

```toml
[client]
files = ["ui/"]
```

Start the resource from the server console with `resource start view_preact`, join the server and type `/panel`. To
make it yours, copy the folder, then change `name` in `resource.toml` to the new folder name.

## The page API

The client exposes a global `darqlinemp` object before running any scripts on the page.

| Member | Purpose |
|---|---|
| `on(topic, handler)` | Calls `handler(data, revision)` with every snapshot the resource sends with `view:send(topic, data)`. |
| `action(name, fields)` | Proposes an action the resource declared in `dlmp.open_view`. `fields` is a flat object of booleans, numbers and strings. |
| `revision` | The current view revision, initially 0. The page includes it with every action. The server discards actions with outdated revisions. Only `view:send` advances the revision during HUD focus. |
| `setInputRegions(rects)` | Defines the rectangles that receive mouse input in a view opened with `input = "regions"`. |
| `onTheme(handler)` | Calls the handler immediately with the client's UI colors and font and again whenever they change. |
| `onVoice(handler)` | Reports the local player's voice state as `idle`, `transmitting` or `muted`. |
| `onHud(handler)` | Provides the local player's HUD data for custom displays. |

[`resources/.types/darqlinemp.d.ts`](../../resources/.types/darqlinemp.d.ts) declares all of it with the limits of each
call. The template's `tsconfig.json` includes the file; a plain script gets the same checking with two comment lines:

```js
// @ts-check
/// <reference path="../../.types/darqlinemp.d.ts" />
```

**Register `on` handlers while the page's scripts first run.** The client delivers the snapshots it holds once, right
after the page loads, and does not replay them. A handler registered later, for example in a component's effect, misses
the first snapshot. The template's `src/bridge.ts` registers each topic at module level and lets components subscribe
to the kept value.

## Develop in a browser

`npm run dev` serves the page in an ordinary browser with a stand-in for the client's bridge,
[`dev/mock-bridge.js`](../../resources/view_preact/dev/mock-bridge.js). The stand-in:

- delivers the theme, the voice state, the HUD readout and the snapshots of `dev/mock.json` after the page loads;
- logs every action the page proposes, with its fields and revision, and marks one the client would drop;
- outlines the rectangles the page passes to `setInputRegions`.

The mock logs actions without running them; your Lua resource handles them in game. To see the page in another state, edit
`dev/mock.json` and press **Resend**:

```json
{
  "voice": "idle",
  "hud": null,
  "snapshots": [{ "topic": "state", "revision": 1, "data": { "name": "Player", "count": 3 } }]
}
```

The stand-in is one plain script, so a page without a build tool can use it too: load it before the page's own scripts
with `<script src="dev/mock-bridge.js" data-mock="dev/mock.json"></script>`, and leave it out of `[client].files`.
Inside the client it does nothing.

## Test in the game

1. `npm run build`
2. `resource reload <name>` in the server console.

Reloading closes the view and tells clients which files are available. Clients cache files by content
and download only the files that changed. Reopen the view to see your changes.

Two things help when a page misbehaves in the game:

- **The client log.** `console.warn`, `console.error` and uncaught errors of the page are written to
  `%LOCALAPPDATA%\DarqlineMP\Logs\darqlinemp.log` as `[VIEW] <resource> console.error: ...`. A page gets 20 lines at
  once and one per second after that; a line holds the first 300 bytes of the message.
- **DevTools.** Add `cef_devtools=1` to `Documents\DarqlineMP\darqlinemp.cfg` and restart the client. While a view is
  open, F12 opens Chromium DevTools for it in a separate window, so run the game windowed or borderless; without a
  view, F12 opens them for the HUD page on top. The client
  shows a notice on the screen for as long as the setting is on. Turn it off when you are done: DevTools can read
  everything a page holds, a sign-in page included. The client never opens a remote debugging port.

## What a page can and cannot do

A page runs isolated from the game, the network and the player's files. The rules that most often surprise:

- **No inline scripts and no `eval`.** Scripts load only from the resource's own files, and code built from strings
  (`eval`, `new Function`) is blocked. Frameworks that compile ahead of time work: React, Preact, Svelte, Solid. Vue
  works only with templates compiled at build time (the default with single-file components), not with the in-browser
  template compiler. Alpine.js does not work in its standard build. Inline styles are allowed.
- **No network.** Every request outside the resource's own files is canceled: no CDN, no web fonts, no analytics. Ship
  your fonts and icons as client files.
- **Fonts load only from files.** A font inlined as a `data:` URL is blocked; images may be `data:` or `blob:` URLs. The
  template sets Vite's `assetsInlineLimit` to 0 for this reason.
- **No workers, frames, popups, JavaScript dialogs, file pickers, clipboard writes or printing.**
- **Web storage lasts as long as the view.** Keep state on the server.
- **WebGL 2 works** on the player's graphics card, so a page can draw 3D, for example with three.js. Ship models as
  `.glb` client files and load them by relative URL, for example with three.js `GLTFLoader`.

You can also use this page as an [in-world screen](../scripting/resources.md#screens).
The client renders it at the screen's resolution. It receives `dlmp.send_screen` snapshots through
`darqlinemp.on` and theme updates through `darqlinemp.onTheme`. Screens receive no input, HUD data or
voice state. The client ignores `action` calls and rejects `secure` requests with `forbidden`.

## Files a build may produce

Keep only files the page needs in the build directory. The server validates every file under a declared
directory. If a file fails validation, the resource cannot start and the error identifies the file.

- Limit a resource to 4,096 client files and 256 MiB in total. Web assets such as HTML, scripts, fonts
  and PNGs have a 4 MiB limit per file. See [Resource client files](../protocol/resources.md#resource-client-files)
  for supported extensions and the separate limits for compiled images and audio.
- Disable source maps or write them outside the declared directory.
- Keep relative paths within 95 bytes. Use lowercase ASCII letters, digits, underscores, periods and hyphens
  in each path segment. Check source filenames too, since bundlers may preserve them.

The client caches files by content, so filenames do not need a content hash.
The template's `vite.config.ts` uses relative URLs (`base: "./"`), stable filenames and no inline assets.
Other bundlers work with the same settings.
