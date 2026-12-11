# Get your server listed

The launcher lists the servers of the DarqlineMP server list, which the project signs. A listed server is shown as
**Verified**: the launcher joins it only while it presents the identity key in the list, so nobody else can take over
its name in the list. A server that isn't listed can still be joined by its address.

## Requirements

- The server answers at the address and port of the request with the identity key of the request.
- It uses the protocol revision of the client that the launcher installs, so the launcher doesn't show it as
  incompatible ([Versions and compatibility](README.md#versions-and-compatibility)).
- The address is a DNS name or an IPv4 address that doesn't change.
- The name has 1 to 48 characters. It doesn't present the server as DarqlineMP or as run by the DarqlineMP project, and
  it contains no name of a game, a publisher or another trademark.
- The operator can be reached through the request or the contact it gives.

## Requesting a listing

1. Start the server and copy the identity line of its log: `server identity <fingerprint> (key <hex>)`.
2. Open a [Server listing request](https://github.com/DarqlineMP/releases/issues/new?template=server-listing.yml) with
   **Add my server** and fill it in.
3. The request is checked against the requirements by joining the server from the launcher. When the server is in a
   published list, the issue is closed. Launchers fetch the list when they start and on **Refresh**.

For another name, address, language or key, open a request with **Change my server's entry**. The list holds one key
per server, and the launcher doesn't follow a [key rotation](README.md#the-identity-key) for a listed server: after a
key change, players can't join until a list with the new key is published. Open the request right after the change.

Change and removal requests are accepted from the GitHub account that requested the listing. A request from another
account is accepted once the operator confirms it through the contact given in the listing request.

## Leaving the list

A server is taken off the list when:

- it doesn't answer or runs an older protocol revision at a daily check on 7 days in a row;
- it presents a key other than the listed one without a change request from its operator;
- it no longer meets another requirement, such as the rules for its name;
- its operator asks for it with **Remove my server**.

A server taken off the list can be requested again once the reason is gone. Each list with community servers is valid
for 30 days, so a server taken off stops being verified within 30 days even for a player whose launcher never fetched a
newer list. Players who joined it before see it as **Previously verified** and can join it while it presents the same
key.
