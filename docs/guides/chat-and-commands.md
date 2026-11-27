# Chat and commands

The code on this page comes from the [`demo`](../../resources/demo/) resource and is covered by the server's tests.

## Plain chat

Every line a player types that is not a command raises `player_chat`. Unless a handler returns `false`, the server
broadcasts the line to everyone. The demo limits chat to the sender's virtual world and replies to `!ping` privately:

<<< @/../resources/demo/chat.lua

- [`Player:send_message`](../../resources/.types/dlmp.lua#Player:send_message) shows a server message to one player.
- [`Player:send_chat`](../../resources/.types/dlmp.lua#Player:send_chat) sends a chat line in the player's name to the
  recipients you choose.
- Returning `false` cancels the event, which here suppresses the default broadcast. See
  [Events](../scripting/events.md#refusable-events) for which events can be canceled and how multiple handlers combine.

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
