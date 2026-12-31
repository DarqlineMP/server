# Dialogs and the HUD

The code on this page comes from the [`demo`](../../resources/demo/) resource and, where noted, from
[`sandbox`](../../resources/sandbox/); the server's tests cover both.

## A list dialog

[`dlmp.show_dialog`](../../resources/.types/dlmp.lua#dlmp.show_dialog) opens a dialog for one player and calls your
callback with the button pressed and the item selected. This is the demo's city menu, shown on `/city`:

<<< @/../resources/demo/spawn.lua#city-menu

- `button` is `1` for the first button and `2` for the second; `item` is the selected row, starting at 1. Esc does
  not answer a dialog: it opens the pause menu, and the dialog stays open behind it.
- The callback receives the player as its first argument (`who` here); use it rather than the handle you opened the
  dialog with.
- A player sees one dialog at a time: a new dialog replaces the current one, and
  [`dlmp.hide_dialog`](../../resources/.types/dlmp.lua#dlmp.hide_dialog) closes it.

Input, password, table and form dialogs use the same call with a different `kind`; see
[`DialogSpec`](../../resources/.types/dlmp.lua#DialogSpec). Menus, offers and resource views with your own HTML are
documented in [Dialogs, menus and views](../../resources/.types/dlmp.lua#dlmp.open_view).

## Status lines and actions

A HUD widget can target one player or `dlmp.root` for everyone. The demo shows a server-wide total, a personal line for
each player and registers a key that players can rebind:

<<< @/../resources/demo/score.lua#status-lines

[`dlmp.register_action`](../../resources/.types/dlmp.lua#dlmp.register_action) declares an action and its default key;
a `player_action` handler then receives press and release events for it.

## Taking over a built-in key

A server with its own HUD may not need the built-in action that shows the HUD stats on Left Alt.
[`dlmp.set_platform_action_key`](../../resources/.types/dlmp.lua#dlmp.set_platform_action_key) turns the action off or
moves it to another key, and the same resource can then use Left Alt for an action of its own. The `sandbox` resource
does this on `/altmenu`:

<<< @/../resources/sandbox/actions.lua#interaction-key

- `engine`, `lights`, `passenger`, `player_list` (Tab) and `radar_zoom_out` (`Z`) work the same way.
- A key that the player chose for either action stays in place. If the player's own controls use Left Alt, as in the SA
  Classic layout, the new action has no key until the player binds one in the pause menu.
- When the resource stops, Left Alt shows the HUD stats again. Other servers are not affected.

## The kill feed

`player_death` passes the killer, or `nil` when no player caused the death, as in a fall:

<<< @/../resources/demo/score.lua#kill-feed

The other widgets (announcements, countdowns, progress bars, notifications and gauges) and the styling of the built-in
UI are documented in [HUD and theme](../../resources/.types/dlmp.lua#dlmp.show_announcement).

## Theme editor

Open the [theme editor](../theme-editor.md) to preview colors, fonts and HUD styles,
then copy the generated Lua code into your resource. The editor runs in your browser; it does not connect to a server.
Apply the theme with [`dlmp.set_ui_theme`](../../resources/.types/dlmp.lua#dlmp.set_ui_theme).
