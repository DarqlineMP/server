# Resources draw web pages and camera views on surfaces

Status: Accepted (2026-12-06); extends [ADR 0049](0049-resource-client-files-and-views.md),
[ADR 0082](0082-retexturing-game-models.md) and [ADR 0087](0087-entity-textures.md); revised 2026-12-12: a frame
copies only what changed into the texture, off the game thread

## Context

Images ([ADR 0082](0082-retexturing-game-models.md), [ADR 0087](0087-entity-textures.md)) are still: a scoreboard in a
stadium, a screen with the next race, a billboard with the leader's name or a monitor of a security camera has content
that changes while the game runs. MTA draws such surfaces with render targets that a client script fills with DX
drawing, a browser, or the picture of a second camera, and a shader that puts the target on a world texture.

DarqlineMP has no client scripts. A resource already ships web pages ([ADR 0049](0049-resource-client-files-and-views.md))
that the client renders in its out-of-process browser and fills with snapshots from the server. The client can put
pixels it gets at run time into a texture that a surface draws, every frame if it must, and copy only the part of a frame
that changed: a ticker that changes a fifth of a 256 × 192 page costs about 0.01 ms of a frame. It can also render the scene from a second point of view into a texture. That
second view renders the scene again: on a test machine at 1280 × 720 one such camera added about 3400 draw calls and
1.5 ms to every frame, much the same at 512 and at 1024 pixels.

## Decision

- **Screens.** A resource declares screens in `resource.toml` as `[screens.<name>]`, each with its size in pixels (up to
  1024 × 1024) and one source:
  - `page`: an HTML page of the resource's client files. The page runs isolated as a view does
    ([ADR 0049](0049-resource-client-files-and-views.md)), gets the theme but no player input, and cannot send actions.
    `dlmp.send_screen(screen, topic, table)` sends it a snapshot by topic, latest-wins, under the limits of a view's
    snapshots; every player gets the same snapshots. The page may animate on its own, up to 30 frames a second.
  - `camera`: the scene from a camera that the resource places with `dlmp.set_screen_camera(screen, args)`: the
    position `x, y, z`, the point it looks at `look_x, look_y, look_z`, `fov`, and the `virtual_world` and `interior`
    it is in, both 0 by default. The camera shows the world as each client has it loaded: far from the player, the map
    and entities there are not loaded and do not show. A client renders the camera only while its player is in the
    camera's virtual world and interior, so the camera never shows entities of another world; elsewhere its surfaces
    show their own look, not its last frame.
- **Surfaces.** A screen goes wherever an image goes, by the same texture name or pattern
  ([ADR 0107](0107-surface-effects.md)): `screen = "<name>"` in place of `image` in `[textures]`, and the screen's name
  in place of an image's in `set_texture`. Objects get `object:set_texture` for images and screens, so a placed
  television or billboard shows one. Effects apply over a screen as over an image. A screen and an image of one
  resource cannot share a name: such a manifest does not start.
- **What a client renders.** A client renders a screen only while a surface that shows it is drawn near the player: up
  to four pages and two cameras at once, the nearest first. A screen that is not rendered keeps its last frame; one that
  never was shows the surface's own look. A camera renders at most every other frame when two are active.
- **Budget.** A screen's frame is a texture of the screen's size, four bytes per pixel, without mipmaps. It counts
  toward the image budget of loaded models ([ADR 0074](0074-resource-models.md)) and is released 30 seconds
  after no surface draws it; the surface then shows its own look until the screen renders again.
- **Without a browser.** A client built without the browser shows the surfaces of page screens with their own look.
- **Lifetime.** A screen lives as long as its resource; its snapshots and camera last until changed or the stop.
- **Authority.** A screen changes only the look. A page on a surface takes no input and sends nothing to the server;
  what a camera sees is the client's own picture and never reaches the server.

## Alternatives

- **Images that the server replaces at run time.** Every change of a scoreboard would send a compressed image to every
  player; a page gets a snapshot of a few bytes and draws it itself.
- **Drawing commands from the server.** A stream of rectangles and texts is the TextDraw interface that DarqlineMP does
  not offer for the screen either; a page already lays out text and pictures.
- **Interactive pages on surfaces.** Pointing at a surface in the world needs an input model of its own; a page with
  input stays a view on the screen.
- **No limit on cameras.** Each one renders the scene again; two keep the cost of a frame bounded on modest hardware.

## Consequences

- Scoreboards, screens, billboards and security monitors are pages and cameras of a resource with no client code.
- Every page screen near a player costs that player a browser page; resources should share one page between surfaces
  that show the same content.
- A camera far from the player shows an empty world.
- MTA's `dxCreateRenderTarget` with `dxSetRenderTarget` and DX drawing, and `createBrowser` drawn on a world texture,
  map to page screens; there is no counterpart for drawing that a script does per frame on the client.
