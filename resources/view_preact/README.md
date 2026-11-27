# view_preact

A template for a resource view built with [Vite](https://vite.dev), TypeScript and [Preact](https://preactjs.com): a
counter page that receives a snapshot from the server and proposes two actions. The guide is
[Building views](../../docs/guides/views.md).

## Use

```sh
npm install
npm run dev      # the page in a browser, with a stand-in for the client's bridge
npm run build    # type-checks and writes the page to ui/
```

The resource does not start before its first build: `ui/` is not committed. After a build, run
`resource start view_preact` in the server console (`resource reload view_preact` after a later
build), join the server and type `/panel`, or `/panel regions` for a panel under a cursor.

To start your own view, copy this folder under `resources/` and change `name` in `resource.toml` to the new folder
name.

## Layout

| Path                                  | Contents                                                                          |
| ------------------------------------- | --------------------------------------------------------------------------------- |
| `resource.toml`                       | the manifest; `[client].files = ["ui/"]` declares the whole build output          |
| `server.lua`                          | the server side: opens the view, sends the state, handles the actions             |
| `index.html`, `src/`                  | the page; `src/bridge.ts` connects components to the client's `darqlinemp` object |
| `dev/mock-bridge.js`, `dev/mock.json` | the stand-in bridge of `npm run dev` and the data it delivers                     |
| `ui/`                                 | the build output, not committed                                                   |
| `vite.config.ts`                      | build settings a view needs: relative URLs, stable file names, no inlined assets  |

`npm run lint` runs ESLint, `npm run format` Prettier, `npm run typecheck` the TypeScript compiler alone. The types of
`darqlinemp` come from [`../.types/darqlinemp.d.ts`](../.types/darqlinemp.d.ts).
