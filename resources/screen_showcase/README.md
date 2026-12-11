# screen_showcase

A resource that shows web pages of its own and the views of its cameras on surfaces in the world: a race board on a
scoreboard the script places, a news ticker on every TV of the game's model 1429, a camera over the square on a large TV
and a camera over downtown on a second scoreboard. The pages are client files of the resource; the script sends them
snapshots with `dlmp.send_screen` and places the cameras with `dlmp.set_screen_camera`, and every player's client draws
them. The rules screens follow are in [Resources § Screens](../../docs/scripting/resources.md#screens).

## Running it

```text
resource start screen_showcase
```

The resource places two scoreboards and two TVs at Pershing Square in world 0 and runs next to any game mode. It can also go
in `[resources] startup` of `server.toml`.

| Command | Does |
|---|---|
| `/screens` | Brings you to the square, facing the screens. |
| `/lead <name>` | Shows that name in the lead on the board, one lap more. |
| `/headline <text>` | Shows the headline on every TV with the news. |
| `/camera here` | The square's camera takes your view, in your world and interior; `/camera back` puts it over the scoreboards again. |
| `/citycam off` | Moves the city camera into world 1, where no player of the showcase is: its scoreboard shows its own face. `/citycam on` brings it back. |

`darqlinemp-server test screen_showcase` starts the resource without the game, which checks its screens and pages, and
runs the tests in `tests/`.

## What each screen shows

| Screen | Files | Shows | Rules |
|---|---|---|---|
| `scoreboard` | `screens/scoreboard.html`, `screens/scoreboard.js` | A basketball scoreboard (model 7617) that the script places draws the page in place of its face texture `scoreboardvgn_256`, set with `Object:set_texture`. The page shows the snapshots of the topics `board` and `clock`; the clock runs from a timer of the script, once a second. The accent color is the client's theme. | [Screens](../../docs/scripting/resources.md#screens), [Textures of one entity](../../docs/scripting/resources.md#textures-of-one-entity) |
| `news` | `screens/news.html`, `screens/news.js` | `[textures.tvs]` puts the page on the screen texture `cj_tv_screen` of every TV of model 1429, the one at the square and those in the game's interiors. The headline scrolls by a CSS animation, which the client draws up to 30 times a second. | [Screens](../../docs/scripting/resources.md#screens), [Retexturing the game's models](../../docs/scripting/resources.md#retexturing-the-games-models) |
| `square` | none: a camera | A camera over the race board, looking at the entrance, shown on a TV of model 1792 four times its size by `Object:set_texture` on its texture `cj_tv_screen`. `/camera here` places it at the player's eyes. | [Screens](../../docs/scripting/resources.md#screens) |
| `city` | none: a camera | A camera 110 m over the square, looking north over downtown, shown on a scoreboard (model 7617) 24 m west of the board's: the scoreboards are 21 m wide. Only players in world 0 and outside interiors see it; `/citycam off` moves it to world 1. | [Screens](../../docs/scripting/resources.md#screens) |
