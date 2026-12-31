# Web auth provider example

Use this example to test web sign-in on one computer. It requires Node.js 20 or later and has no external
dependencies. Use a local test server. The `sandbox` resource gives players access to administrative test commands.

The game server's authentication resource displays a sign-in form. The form sends the username, password
and a one-time ticket to the provider. The provider returns a signed JWT that identifies the user and
binds the login to the server and ticket. The game server verifies the token and passes the identity to
the resource, which maps the `(provider, subject)` pair to a local account.

## Run

1. Start the game server once and copy its public key from the log line `server identity ... (key <64 hex digits>)`.
2. From `examples/web-auth-provider/`, run the following command with the 64 hexadecimal digits from the log.

   ```
   node server.mjs --audience <that key>
   ```

   On first startup, the provider creates `provider-key.pem` and prints a `[[auth.providers]]` entry for `server.toml`.
3. Update the existing `[resources]` and `[auth]` sections in `server.toml` and add the provider entry.
   Replace `...` with the provider's public key from step 2. Restart the game server.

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

4. Join the server. With the `example` provider configured, `sandbox` displays the form for every connection.
   Signing in with a new username creates an account.

## What a real site needs

- HTTPS on its own domain name (not an IP address or a single-label host): `http://` is accepted only on `127.0.0.1`
  and `localhost`, and a client takes it only from a game server on the same computer.
- CORS for `https://<resource>.dlmp.invalid`, the origin of the resource's page.
- A JWT signed with EdDSA (Ed25519) and its public key in `server.toml`. Claims: `iss` is the provider `id`, `aud` is
  the game server's key in hex, `sub` the user (1..128 bytes, stable), `nonce` the ticket, `exp` at most 10 minutes
  ahead.
- Store accounts in a persistent database. Use a strong password hashing function, rate limits and two-factor
  authentication where appropriate.
- Require explicit credentials on every sign-in. Pages from different game servers can share a resource origin,
  so the provider cannot distinguish them by origin alone. Do not rely on cookies or an existing browser session.

To support Discord or Google accounts, let players link those accounts on your website using OAuth.
The provider can then associate the external identity with its own `sub` claim. Players still use the
same in-game sign-in form.
