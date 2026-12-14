# Building views

A view is a web page of your resource on a player's screen. The page shows what the resource sends and proposes
actions; the resource decides what they do. [Client files and views](../scripting/resources.md#client-files-and-views)
covers the manifest, [`dlmp.open_view`](../../resources/.types/dlmp.lua#dlmp.open_view) the Lua side, and
[ADR 0049](../adr/0049-resource-client-files-and-views.md) the design. This guide is about the page itself.

A page can be three hand-written files, as in the [`sandbox`](../../resources/sandbox/) resource, or the output of a
build tool. The platform does not depend on any framework.

Everything here also applies to a [HUD page](../scripting/resources.md#hud-pages): a page of your resource that stays
over the game on every player's screen, for a logo, counters or a custom chat, and takes the input only while the
resource gives it the focus (`dlmp.focus_hud`). The `sandbox` resource has one as well, `ui/hud.html`, shown with
`/hudpage`, with a menu that `/hudmenu` gives the input.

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

The client gives every view page a global `darqlinemp` object before any script of the page runs.

| Member | Purpose |
|---|---|
| `on(topic, handler)` | Calls `handler(data, revision)` with every snapshot the resource sends with `view:send(topic, data)`. |
| `action(name, fields)` | Proposes an action the resource declared in `dlmp.open_view`. `fields` is a flat object of booleans, numbers and strings. |
| `revision` | The revision of the last snapshot the page received. Every action carries it, and the server drops an action whose revision the resource has already replaced. |
| `setInputRegions(rects)` | In a view opened with `input = "regions"`, names the rectangles that take the mouse. |
| `onTheme(handler)` | Gives the page the colors and font of the client's own interface, at once and on every change. |
| `onVoice(handler)` | Gives the page the local player's voice state: `idle`, `transmitting` or `muted`. |
| `onHud(handler)` | Gives the page what the local player's HUD shows, for a page that draws its own HUD. |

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

The reload closes the open view and announces the new files. A client keeps files by their content, so it downloads
only the files the build changed. Open the view again to see the new page.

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

The same page can be a [screen](../scripting/resources.md#screens) that surfaces in the world show: it renders at the
screen's size, gets the snapshots of `dlmp.send_screen` through `darqlinemp.on` and the theme through
`darqlinemp.onTheme`, and gets no input, HUD or voice state; `action` and `secure` go nowhere from it.

## Files a build may produce

The limits of [Resource client files](../protocol/resources.md#resource-client-files) apply to every file of a declared
folder, and a file that breaks them refuses the resource's start with its name in the error:

- up to 4096 files, 4 MiB each and 256 MiB together;
- extensions `html`, `js`, `css`, `json`, `png`, `jpg`, `webp`, `svg`, `woff2`, `ttf`, `glb`: turn source maps off or write
  them elsewhere;
- names of lowercase letters, digits, `_`, `.` and `-`: name source assets in lowercase, since a bundler copies their
  names;
- a path of up to 95 bytes.

Content hashes in file names are unnecessary: the client already caches by content. The template's `vite.config.ts`
shows the settings for Vite: relative URLs (`base: "./"`), stable names and no inlined assets. Any other bundler works
with the same settings.
