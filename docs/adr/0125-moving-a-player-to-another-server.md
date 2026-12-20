# A server offers a player a move to another server; the player agrees and the launcher joins it

Status: Accepted (2026-12-15)

## Context

Server networks and hubs send players between servers: a lobby that lists the modes of a network, a full server that
points to its twin, a server that moves to a new address. Without a way to do that, the player has to leave, find the
other server in the launcher and join it by hand.

A server is not trusted with where a player goes. It can name any address, including a server that claims to be one the
player knows. The launcher already guards every join the player starts: it checks the identity key a server presents
against the signed server list and against the key this computer remembers for that address, it asks the player to
confirm the identity of a server joined for the first time, and it keeps the nickname, the remembered passwords and the
per-server device credential ([ADR 0053](0053-server-scoped-credential-proof.md)). The client in the game process holds
none of that: it joins only the server the launcher's Connect names, with the key the launcher expects.

## Decision

- **A resource offers the move.** `dlmp.redirect_player(player, {host, port, password}, on_answer)` sends the player a
  [`RedirectOffer`](../protocol/connection.md#redirectoffer-0xd2) on the reliable lane. `host` is a DNS name or an
  IPv4 address; an empty one means the address the player joined this server by, which a server behind NAT or a name
  does not know itself. `password` is the other server's password, if it has one.
- **The player agrees in the game.** The client asks the player on its own card, with its own words and the address:
  the server cannot change what the question says. The player accepts or declines with the card's keys. A question
  that runs out of time, gives way to another question of the client, or cannot be acted on counts as declined. The
  client sends its answer back as [`RedirectResponse`](../protocol/connection.md#redirectresponse-0xd3), and the
  resource's `on_answer` gets `"accept"` or `"decline"`.
- **One offer at a time, and a new one replaces it.** A player has at most one open move. A second `redirect_player`
  replaces the first on the client's card; the replaced offer calls back no more. Neither does an offer whose player
  left or whose resource stopped. A stop does not take the question off the client's card: the player already sees the
  address and may still go there. The server keeps no timer: the client's card counts down only while the player can
  answer it, so the client, not the server, decides when the time is up.
- **The launcher joins the other server as if the player chose it.** On an accepted move the client hands the address
  and the password to the launcher. The launcher resolves the name, asks the server for its identity and applies the
  same checks as for a join from its list: a server listed with another key, a changed key or a server this computer
  has not joined before stops the move and shows the launcher's window, where the player decides. Otherwise the
  launcher sends Connect, and the client leaves the current server only then. The password from the move is used for
  this join only; the launcher does not remember it. No password from the move means the launcher's remembered one,
  or asks the player.
- **`"accept"` is the player's answer, not the departure.** The launcher may still stop the move, and the player may
  cancel it there. The player leaves the current server the usual way, with a normal disconnect.
- **Without a launcher.** A development (Debug) client that runs without a launcher joins an IPv4 address itself and
  takes the key the other server presents, as it does for its configured server; it has no password store, so it
  declines a move that carries a password without asking. A release client without a launcher cannot join anything,
  so it declines the offer and tells the player.

## Consequences

- A server can never take a player to another server without the player's consent, and a move never skips the
  identity checks a join from the list goes through.
- A hub learns that the player declined and can offer something else. A resource that needs to know whether the player
  arrived asks the other server, for example through the network's own storage or an HTTPS API.
- The first move to a server the player has never joined needs the launcher's window: the game stays open, and the
  player confirms the server there.
- The wire gains one Server → Client and one Client → Server packet; old clients cannot join a server of the new
  protocol revision anyway.

## Alternatives considered

- **A forced move, as in other multiplayer platforms.** A server could send players anywhere, including to an impostor
  of a known server, and the player would arrive somewhere they never chose.
- **The server names the other server's key.** The launcher would have to trust the first server about the second: a
  server could vouch for an impostor of a server the player knows and skip the changed-identity warning.
- **The client joins by itself in release builds.** The game process would need the server list, the remembered keys,
  the passwords and the credentials, which the launcher keeps outside the game on purpose.
- **A server-timed offer like `dlmp.show_offer`.** The card pauses while the player cannot answer it, for example in a
  full-screen view, so a server timer would end moves the player still sees and can accept.
