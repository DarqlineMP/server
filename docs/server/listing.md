# Get your server listed

The launcher displays servers from the signed DarqlineMP server list. A **Verified** server must present
the public identity key in its listing before the launcher connects. Players can also connect directly
to unlisted servers by address.

## Requirements

- The server responds at the address and port in your request and presents the public identity key you submitted.
- The server uses the same [protocol revision](README.md#versions-and-compatibility) as the current game client.
- Use a DNS name or a static IPv4 address.
- Choose a name between 1 and 48 characters long. Avoid game names, publisher names and other trademarks.
  The name must not suggest that DarqlineMP runs your server.
- Provide a way to contact you through the request or the contact details you include.

## Requesting a listing

1. Start the server and copy the startup log line `server identity <fingerprint> (key <hex>)`. It includes
   the public key. Keep `server_identity.key` private.
2. Open a [server listing request](https://github.com/DarqlineMP/releases/issues/new?template=server-listing.yml),
   select **Add my server** and complete the form.
3. A reviewer connects through the launcher to verify your submission. The issue closes once the updated list
   is published. Launchers fetch the list on startup and when players select **Refresh**.

To change your server's name, address, language or key, select **Change my server's entry**.
Only one public key can appear per server. For listed servers the launcher checks that key directly,
so after [rotating your key](README.md#the-identity-key), request an update immediately.
Players cannot connect through the listing until the new key appears in the published list.

Use the GitHub account that submitted the original request for changes or removals. If you use another
account, the operator must confirm the request through the contact details in the original submission.

## Leaving the list

A server may lose its listing if any of the following applies.

- It fails to respond or runs an older protocol revision at seven consecutive daily checks.
- It presents a different identity key without a pending change request from its operator.
- It no longer meets the listing requirements.
- Its operator requests removal using **Remove my server**.

You can reapply once the issue is resolved. Signed community lists expire after 30 days.
Even if the launcher never downloads a newer list, verification expires within that period.
Returning players see **Previously verified** and can reconnect if the server still presents the same key.
