# Resources keep a HUD page on every player's screen

Status: Accepted (2026-12-12); extends [ADR 0049](0049-resource-client-files-and-views.md); revised 2026-12-13: the
resource may give its HUD page a player's input as a view, in the page's place or where a view is drawn

## Context

A view ([ADR 0049](0049-resource-client-files-and-views.md)) is a page a resource opens for one player, one at a time,
to take the player's input: an inventory, a shop, a sign-in screen. Game modes also need web pages that stay on the
screen and take no input: a logo in a corner, counters above the radar, a scoreboard strip, their own chat. A view in
display-only mode is a poor fit for them: opening any other view replaces it, two resources cannot both show one, and
the resource has to open it for every player again after each connection.

Other multiplayer platforms keep such pages on the screen all the time. In FiveM every resource may declare one
`ui_page`, which every client loads and draws over the game, and a client script gives it input only when needed. In
RAGE Multiplayer a client script creates browsers that cover the screen, and marks one of them as the chat. DarqlineMP
has no client scripts, so whatever a client script decides there must be declared by the resource and carried out by
the client. A view takes about 80 ms to its first frame once the browser runs, while a page on the screen already could
take the input at once: an inventory or a menu over the game opens faster from the HUD page, and the page keeps the
state it already shows.

## Decision

- **Declaration.** A resource declares one HUD page in `resource.toml`: `[client] hud = "<path>.html"`, a page among
  its client files. A path that is not one of them refuses the start. At most four running resources may have a HUD
  page; the start of a fifth fails.
- **Lifetime.** Every player's client loads the page once the start's client files are verified and keeps it while the
  resource runs. A new start of the resource loads the page of the new start; a stop removes it. A connection waiting
  for sign-in ([ADR 0052](0052-auth-gate-preauth.md)) gets no HUD page.
- **Look.** The page covers the whole screen, with a transparent background where it draws nothing. It is drawn over
  the game world and its labels (nametags, 3D labels, markers), under the client's own HUD widgets and chat, and under
  views, dialogs, menus and the client's screens, unless its focus raises it (below). The HUD pages of several
  resources are stacked in the order the resources started, the earliest at the bottom. A resource that replaces a
  built-in widget hides it with the theme ([UiTheme](../protocol/ui.md#uitheme-0x61)), as a view does.
- **No input by default.** A HUD page takes neither the mouse nor the keyboard, and the player keeps full control of
  the game; its `action` and `setInputRegions` calls go nowhere, and its `secure` calls never go anywhere. The
  exceptions are the focus and the chat below.
- **Focus on the server's request.** `dlmp.focus_hud(player, {input?, actions?, layer?}, callbacks?)` gives the
  resource's HUD page the player's input: it opens a view ([ADR 0049](0049-resource-client-files-and-views.md)) whose
  page is the HUD page the client has loaded already, and returns its view handle. The focus is a view in every other
  respect:
  - It takes the place of the player's open view, and a view opened later, by this resource or another, takes its
    place; the replaced one hears `replaced`. A player has at most one page with the input.
  - Its input modes (`full`, `regions`, `none`), the actions the resource declares with their schema, revision and
    rate limit, `view:send` snapshots, `on_ready`, the close reasons, Esc and the pause menu are those of a view. The
    pause menu hides the page and releases the input without ending the focus.
  - The client reports the view ready as soon as the page has loaded, at once when it has already, so the input needs
    no page load. A page that failed, files that did not arrive and a client without a browser fail the view as they
    fail any view (`page`, `download` or `integrity`, `unavailable`).
  - The page gets `darqlinemp.onFocus(true)` when the focus starts and `darqlinemp.onFocus(false)` when it ends. Each
    focus starts at revision 0. Snapshots of `view:send` reach `darqlinemp.on` with the view's revision; snapshots of
    `dlmp.send_hud` keep revision 0 and do not change the revision the page's actions carry. A resource keeps the two
    on separate topics.
  - The resource chooses where the page is drawn while it has the input. With `layer = "hud"`, the default, the page
    keeps its place among the HUD pages, under the client's HUD widgets and chat; a resource hides the built-in widgets
    its page covers with the theme. With `layer = "view"` the page is drawn where a view is: over the other HUD pages,
    the client's HUD widgets, notifications and chat, and under dialogs, the server's menus and offers, the chat input
    (the chat page while its input is open) and the client's screens. The theme applies to every player, so it cannot
    clear the screen for the one player who has the focus; the layer can, and a menu or an inventory on the HUD page
    needs it. When the focus ends, the page goes back to its place among the HUD pages at once.
  - While the page has the input it stays visible when the player hides the interface (F7) or the HUD widgets are
    off, as a view does, on either layer.
  - When the view closes (`view:close`, a new view, a stop, a departure, a failure), the page stays on the screen
    without input; a stop removes the page anyway.
  - A connection waiting for sign-in has no HUD page, so `focus_hud` takes only players.
- **Hidden with the HUD.** The client hides HUD pages while the pause menu is open, while the player hides the interface
  (F7), while the client's HUD widgets are off, and while a tool's own screen covers the game; a page with the input
  hides only under the pause menu and a tool's screen. A hidden page does not paint and runs its timers slowly. The page that draws the chat stays visible while its chat input is open, except
  under the pause menu, as the client's own chat input does.
- **Server to page.** `dlmp.send_hud(topic, data)` sends a JSON snapshot of `data` under `topic` to every player, and
  `dlmp.send_hud(player, topic, data)` to one player. A snapshot is JSON of up to 16 KiB, as a view's. The server keeps
  the latest snapshot of each topic for all players, at most 8 topics, and gives it to players who connect later; it
  keeps each player's own snapshots, at most 8 topics a player, until the player leaves. For one player, the newer of
  the two snapshots of a topic wins. Snapshots go on the reliable lane whenever it has room, the longest-waiting first,
  and a newer snapshot replaces one that has not left yet. The page receives the latest snapshot of each topic through
  `darqlinemp.on`, with revision 0, including those that arrived before it loaded, and all of them again after every
  load.
- **Client to page.** As a view does, the page gets the client's theme (`darqlinemp.onTheme`), the voice transmit
  state (`darqlinemp.onVoice`) and the HUD readout (`darqlinemp.onHud`).
- **Page to server.** Only the actions of a page with the focus, as a view's. Without the focus the page sends nothing
  and the client reports nothing about it: a resource learns that a HUD page loaded only from a focus's `on_ready`, and
  nothing in its logic may depend on a page it has not focused.
- **Isolation.** A HUD page runs isolated as a view does: on its resource's own origin, from verified files only, with no
  network and no access to the game ([ADR 0049](0049-resource-client-files-and-views.md)).
- **Chat.** A resource with a HUD page may declare `[client] chat = true`; only one running resource may do so, and the
  start of a second fails. While it runs:
  - the client does not draw its own chat and hands the page every chat line as its chat would show it
    (`darqlinemp.onChat`): the author's id, name and color for a player's line, the colored runs for a server line, and
    the text. After each load the page gets the lines the client keeps;
  - the core chat key ([ADR 0037](0037-key-binding-layers.md)) opens the page's chat input instead of the client's: the
    page gets `darqlinemp.onChatInput(true)` and the keyboard, and the game gets no input, as with the client's own
    chat input;
  - the input closes when the page calls `darqlinemp.closeChat()`, when the player presses Esc, or when another core
    widget takes the input; the page gets `darqlinemp.onChatInput(false)`;
  - while the input is open, `darqlinemp.chat(text)` sends a line as the player: a chat message, or a command when it
    starts with `/`, through the same packets and limits as the client's own chat input. Outside the input it goes
    nowhere, so a page cannot speak for a player who is not typing.
- **Without a browser.** A client built without the browser loads no HUD page and keeps drawing its own chat.

## Consequences

- New packets on the reliable lane announce a start's HUD page and carry its snapshots, flags of the view's opening
  make the view the HUD page and choose its layer, and the Lua SDK gains `dlmp.send_hud` and `dlmp.focus_hud`.
- Logos, counters, strips and custom chats need no view and no per-player bookkeeping. An inventory or a menu that the
  HUD page draws opens without a page load; a page of its own stays a separate view.
- Every HUD page costs each player a browser page that runs all the time, so the limit is four per server, and a page
  should repaint only the parts that change: the client copies only the changed area of a frame.

## Alternatives considered

- **A display-only view.** One view per player, replaced by the next one and opened again for every player. Rejected.
- **One HUD page per server.** Resources would have to share one page. Rejected in favor of one per resource.
- **All HUD pages as frames of one browser, as FiveM does.** It saves a browser per page but needs frames inside the
  page sandbox and a bridge per frame, and one page that hangs stops the others. Rejected.
- **Packets of their own for the focus and the HUD page's actions.** They would repeat the schema, revision, rate limit
  and closing of a view for one more kind of page, and the order between a focus and a view would need rules of its
  own. Rejected in favor of a view whose page is the HUD page.
