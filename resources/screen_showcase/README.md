# screen_showcase

This example displays two web pages and two live camera feeds on objects in the game world.
The script sends page updates with `dlmp.send_screen` and positions cameras with `dlmp.set_screen_camera`.
Each client renders the screens locally. See [Screens](../../docs/scripting/resources.md#screens).

## Running it

```text
resource start screen_showcase
```

Run the command above in the server console. Join world 0 and type `/screens` to visit the two scoreboards
and two TVs at Pershing Square. The example runs alongside your game mode. To load it automatically,
add `"screen_showcase"` to the `startup` list under `[resources]` in `server.toml`.

| Command | Effect |
|---|---|
| `/screens` | Brings you to the square, facing the screens. |
| `/lead <name>` | Updates the leader's name on the scoreboard and increments the lap counter. |
| `/headline <text>` | Changes the headline on every TV showing the news ticker. |
| `/camera here` | Moves the camera to your viewpoint, including your world and interior. Use `/camera back` to return it to the square. |
| `/citycam off` | Moves the city camera to world 1. Players in world 0 see the original scoreboard texture. Run `/citycam on` to restore the feed. |

To validate the screens and pages and run the tests in `tests/` without launching the game,
run `darqlinemp-server test screen_showcase` from the server directory.

## What each screen shows

| Screen | Files | Shows | Rules |
|---|---|---|---|
| `scoreboard` | `screens/scoreboard.html`, `screens/scoreboard.js` | The script calls `Object:set_texture` to replace `scoreboardvgn_256` on a basketball scoreboard (model 7617). The page receives `board` and `clock` updates. A timer updates the clock once a second. The accent color follows the client's theme. | [Screens](../../docs/scripting/resources.md#screens), [Textures of one entity](../../docs/scripting/resources.md#textures-of-one-entity) |
| `news` | `screens/news.html`, `screens/news.js` | `[textures.tvs]` replaces `cj_tv_screen` on all TVs of model 1429, including those in interiors. A CSS animation scrolls the headline at up to 30 frames per second. | [Screens](../../docs/scripting/resources.md#screens), [Retexturing the game's models](../../docs/scripting/resources.md#retexturing-the-games-models) |
| `square` | Camera | A camera above the race board faces the entrance. `Object:set_texture` displays the feed on `cj_tv_screen` on a TV (model 1792) scaled to four times its normal size. Use `/camera here` to switch to your viewpoint. | [Screens](../../docs/scripting/resources.md#screens) |
| `city` | Camera | A camera 110 m above the square faces north over downtown. Its feed appears on a second scoreboard (model 7617), 24 m west of the first. Both boards are 21 m wide. By default, only players outdoors in world 0 see the feed. | [Screens](../../docs/scripting/resources.md#screens) |
