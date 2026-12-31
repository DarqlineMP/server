# view_preact

This [Vite](https://vite.dev), TypeScript and [Preact](https://preactjs.com) template shows how a resource
can display a counter and send two kinds of requests to the server. The server owns the counter and sends
the current value to the page. See [Building views](../../docs/guides/views.md).

## Use

Run `npm install` in this directory. To preview the page in a browser with a mock client bridge, run
`npm run dev`. Stop the preview when you're ready to test in the game.

1. Run `npm run build` to check the TypeScript code and generate `ui/`. The resource needs this directory
   to start. It is excluded from version control.
2. Run `resource start view_preact` in the server console.
3. Join the server. Type `/panel` for a full-screen view or `/panel regions` to interact with the panel
   while moving your character.
4. After changing the page, rebuild it and run `resource reload view_preact`.

To create your own view, copy this directory under `resources/` and set `name` in `resource.toml`
to match the new directory name.

## Layout

| Path                                  | Contents                                                                          |
| ------------------------------------- | --------------------------------------------------------------------------------- |
| `resource.toml`                       | the manifest; `[client].files = ["ui/"]` declares the whole build output          |
| `server.lua`                          | the server side: opens the view, sends the state, handles the actions             |
| `index.html`, `src/`                  | the page; `src/bridge.ts` connects components to the client's `darqlinemp` object |
| `dev/mock-bridge.js`, `dev/mock.json` | the stand-in bridge of `npm run dev` and the data it delivers                     |
| `ui/`                                 | the build output, not committed                                                   |
| `vite.config.ts`                      | build settings a view needs: relative URLs, stable file names, no inlined assets  |

Run `npm run lint` for ESLint, `npm run format` for Prettier or `npm run typecheck` to check types without building.
The client API types come from [`../.types/darqlinemp.d.ts`](../.types/darqlinemp.d.ts).
