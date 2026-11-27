# Web auth provider example

A minimal auth site for DarqlineMP web login, to try the flow on one computer. Node 20+, no dependencies.

The auth resource of a game server shows its login form in the game. The form posts the name, the password and a
one-time ticket to an auth site over HTTPS. The site answers a JWT that names the user for that game server and ticket.
The game server checks the JWT and tells the auth resource who signed in; the resource maps the `(provider, subject)`
pair to its own account.

## Run

1. Start the game server once and copy its key from the log line `server identity ... (key <64 hex digits>)`.
2. Start the site:

   ```
   node server.mjs --audience <that key>
   ```

   It makes `provider-key.pem` on the first run and prints the `[[auth.providers]]` entry for `server.toml`.
3. Put the entry into `server.toml`, set the auth resource that shows the form (the `sandbox` resource shows it to
   everyone while the `example` site is configured), and restart the game server:

   ```toml
   [resources]
   startup = ["accounts", "demo", "sandbox"]

   [auth]
   resource = "sandbox"

   [[auth.providers]]
   id = "example"
   origin = "http://127.0.0.1:8090"
   public_key = "..."
   ```

4. Join: the login form opens before the game lets you in. The first login of a name registers it.

## What a real site needs

- HTTPS on its own domain name (not an IP address or a single-label host): `http://` is accepted only on `127.0.0.1`
  and `localhost`, and a client takes it only from a game server on the same computer.
- CORS for `https://<resource>.dlmp.invalid`, the origin of the resource's page.
- A JWT signed with EdDSA (Ed25519) and its public key in `server.toml`. Claims: `iss` is the provider `id`, `aud` is
  the game server's key in hex, `sub` the user (1..128 bytes, stable), `nonce` the ticket, `exp` at most 10 minutes
  ahead.
- Its own user storage, a strong password KDF, rate limits and 2FA as it needs.
- Sign-in by what the player types only, never by a cookie or another ambient session: every game server's page has the
  same origin, so the site cannot tell its own server's login page from another one.

A Discord or Google account is linked on the site itself: the player signs in to the site in a browser, links the
account there with ordinary OAuth, and from then on the site knows which Discord user its `sub` is. The login screen in
the game stays the site's own form.
