# Web login: an in-game form posts to the server's auth site over HTTPS, and the core verifies a signed JWT

Status: Accepted (2026-11-09); amended 2026-11-27: an https site must resolve to public addresses

## Context

A server with its own accounts (a password, a second factor) wants to show its login form right in the game. Game
traffic is not encrypted, so a password cannot travel in a Client → Server packet or a view action. A resource view is
isolated from the network ([ADR 0049](0049-resource-client-files-and-views.md)), and a connection in PreAuth
([ADR 0052](0052-auth-gate-preauth.md)) would otherwise have no reliable event lane, so neither the resource's client
files nor its view could reach it. A string field of a view action holds at most 255 bytes, which a JWT does not fit.

## Decision

- **The reliable lane starts with `ServerHello`.** A PreAuth connection has its lane from the start, and the accept
  moves it into the player without a reset: [`AuthAccepted`](../protocol/connection.md#authaccepted-0xa1) is the next
  event on it, not the first. Before the accept the lane carries only the manifest of the auth resource's client files
  and the events of its view; the other manifests follow the accept.
- **The auth resource can open a view for a pending connection.** `pending:open_view(spec, callbacks)` has the same
  contract as `dlmp.open_view`; `view:player()` returns `nil` until the accept. PreAuth input grows by the lane's acks,
  this view's status and actions, and [`AuthAssertion`](../protocol/connection.md#authassertion-0xa2).
- **Auth sites are configured in `server.toml`.** Each `[[auth.providers]]` entry has an `id` (`[a-z0-9_-]`, up to 31
  bytes), an `origin` and a `public_key` (Ed25519, 32 bytes in base64url, the JWK `x` value); up to 4 entries. The origin
  is `https://host[:port]` with a DNS name under a top-level domain (no IP literal, no single-label name, no
  `.localhost`), or `http://` for `127.0.0.1` or `localhost` only; a default port is not written. An invalid value stops
  the start.
- **The login view may reach those sites and nothing else.** [`ViewOpen`](../protocol/resources.md#viewopen-0x98) of a
  view opened for a pending connection carries the providers' origins. The client lets that page make `fetch` and XHR
  requests to them, and only while the login is pending; navigation, popups and all other requests stay blocked. The
  client makes these requests itself, outside the page's network, with the CORS preflight the browser would make and
  without cookies; the page has no route of its own to the sites, so a WebSocket or a WebTransport session to them does
  not open. After `AuthAccepted` new requests are cancelled and those in flight end without an answer. A loopback site
  is accepted only from a server on the same computer, and then the page may reach loopback only, never the player's
  local network. An `https://` site must resolve to public addresses, and the client connects only to an address it
  checked: a server cannot point a name of its choosing at the player's own network.
- **A ticket binds the login to the connection.** `pending:web_auth(provider_id, on_identity)` returns
  `{ticket, origin}`: a one-time ticket (32 random bytes, base64url) and the site's address. A connection has one active
  ticket (a new one replaces it), valid until PreAuth ends. The resource passes both to its page, and the page sends the
  ticket with the login and password to the auth site over HTTPS.
- **The assertion is a JWT.** The auth site answers with a compact JWS: header `alg = "EdDSA"`; claims `iss` = the
  provider id, `aud` = the server identity key in hex (as the launcher shows it), `sub` (1..128 bytes), `nonce` = the
  ticket, and `exp`. The page hands it to the client through the bridge call `darqlinemp.submitAuth(jwt)`, and the
  client sends it in `AuthAssertion` (up to 1024 bytes) on the lane.
- **The core verifies the assertion before the resource sees anything.** It applies a rate limit and a per-connection
  cap, parses the token, finds the provider by `iss`, checks the signature with that provider's key, `aud`, the
  `nonce` against the active ticket (in constant time), and that `exp` is in the future and at most 10 minutes ahead.
  Any assertion spends the ticket: one attempt per ticket, and after a failure the resource issues a new one. The
  resource gets `on_identity(provider_id, subject)` or `on_identity(nil, reason)` with `invalid`, `audience`, `ticket`
  or `expired`; it never sees the JWT. Mapping `(provider_id, subject)` to a local account and linking it with the
  device credential ([ADR 0053](0053-server-scoped-credential-proof.md)) is the resource's business.
- **A runnable example.** `examples/web-auth-provider` is a minimal auth site in Node without dependencies (HTTP on
  loopback, users in memory, signing with `crypto.sign`). The sandbox resource's `weblogin` module shows the form and
  links the identity to its own in-memory account; a real auth resource keeps that link in `dlmp.db`.

## Consequences

- The wire changes: `ViewOpen` carries origins, `AuthAssertion` is a new Client → Server packet, and the lane starts
  with `ServerHello`. This replaces the narrower PreAuth input of [ADR 0052](0052-auth-gate-preauth.md) and makes
  `AuthAccepted` an ordinary event of the lane rather than its first.
- The server gains a dependency on `serde_json` for the JWT claims; base64url is parsed in place.
- The auth site must answer CORS for `https://<resource>.dlmp.invalid`, the origin of a resource page. That origin is
  the same on every server, so the site cannot tell its own server's page from another server's copy: it must log in
  only by the entered data and use no cookies or other ambient sessions. A foreign server that shows a copy of the form
  is ordinary phishing, which the protocol cannot prevent. Each view has its own in-memory storage, and no cookies pass
  between servers.
- `exp` and `nbf` are checked against the Unix time of the server step: the server loop pins the wall clock to it once
  per tick ([ADR 0046](0046-server-step-time.md)).

## Alternatives considered

- **The password in a view action over UDP.** Plain text on the network. Rejected.
- **The system browser with a loopback redirect (RFC 8252).** Needed for OAuth providers that forbid embedded browsers,
  but it takes the player out of the game. Deferred until such a provider is supported.
- **Navigating the view to the auth site's page.** A foreign origin would get the bridge, or redirects would have to be
  trusted. Rejected: the form is the resource's page, and the network is reached only by `fetch`.
- **The JWT in a view action.** It does not fit the field, and the resource would see an unverified token. Rejected.
- **A custom binary assertion format.** Every auth site would need its own signing implementation, while JWT libraries
  exist for every stack. Rejected.
- **A secure control channel with its own TLS transport.** It needs no separate site, but it is a transport of its own
  to build and maintain. Not taken for web login; it was later built for sign-in to an account the auth resource keeps
  itself ([ADR 0062](0062-secure-control-channel.md)).
