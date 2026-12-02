# Chat and commands

The code on this page comes from the [`demo`](../../resources/demo/) and [`local_chat`](../../resources/local_chat/)
resources and is covered by the server's tests.

## Plain chat

Every line a player types that is not a command raises `player_chat`. Unless a handler returns `false`, the server
broadcasts the line to everyone. The demo limits chat to the sender's virtual world and replies to `!ping` privately:

<<< @/../resources/demo/chat.lua

- [`Player:send_message`](../../resources/.types/dlmp.lua#Player:send_message) shows a server message to one player.
- [`Player:send_chat`](../../resources/.types/dlmp.lua#Player:send_chat) sends a chat line in the player's name to the
  recipients you choose.
- Returning `false` cancels the event, which here suppresses the default broadcast. See
  [Events](../scripting/events.md#refusable-events) for which events can be canceled and how multiple handlers combine.

## Nearby chat

The bundled [`local_chat`](../../resources/local_chat/server.lua) resource limits chat to the players near the speaker
and shows each line as a bubble over the speaker. Start it next to a game mode that does not handle `player_chat`
itself, such as `hello`: `resource start local_chat` on the console, or add it to `[resources] startup` in
`server.toml`. Stopping it puts the default broadcast back and takes its bubbles down.

A line carries as far as voice chat does by default; whisper and shout distances derive from the same constant:

<<< @/../resources/local_chat/server.lua#distances

The recipients are the spawned players in the speaker's virtual world and interior within that distance, the speaker
included:

<<< @/../resources/local_chat/server.lua#nearby

The `player_chat` handler sends the line to them and returns `false`, so the server does not broadcast it as well.
[`Player:set_chat_bubble`](../../resources/.types/dlmp.lua#Player:set_chat_bubble) takes the same distance. The line
goes to the players within it when it is sent, while each client measures the bubble's distance from its camera and
hides it behind walls, so near the edge one may show without the other:

<<< @/../resources/local_chat/server.lua#speak

`/w` whispers, `/s` shouts and `/o` writes to everyone on the server:

<<< @/../resources/local_chat/server.lua#commands

Handlers and commands go away with the resource, but a bubble it set stays until it expires, so the resource takes its
unexpired bubbles down when it stops:

<<< @/../resources/local_chat/server.lua#cleanup

## Colored messages

A message is either a string or a list of runs, each with its own color:

<<< @/../resources/demo/spawn.lua#welcome

[`dlmp.show_announcement`](../../resources/.types/dlmp.lua#dlmp.show_announcement) shows a title in the center of the
screen for a set time.

## Commands with arguments

For `/city sf`, the handler receives the player and `"sf"`. Arguments always arrive as strings: validate them before
use, and reply with a usage line when one is invalid:

<<< @/../resources/demo/spawn.lua#city-command

The handler returns `true` in every branch, so the demo handles `/city` whatever arguments follow it.
[Commands](../scripting/events.md#commands) covers priorities, case sensitivity and console commands.
