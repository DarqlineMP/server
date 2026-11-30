# Resources make HTTPS requests to public addresses

Status: Accepted (2026-11-30)

## Context

Game modes talk to other services: they post to webhooks, call web APIs and keep part of their state in a backend of
their own. The sandbox gives a resource no network access ([Errors and sandbox](../scripting/errors-and-sandbox.md)),
so none of this was possible. A request takes far longer than a server step, so it cannot block the loop, and its
answer has to reach Lua the way storage answers do ([ADR 0054](0054-resource-storage.md),
[ADR 0068](0068-lua-tasks.md)).

The server usually runs next to things that must not be reachable from a script: a database on loopback, the hosting
provider's metadata service on a link-local address, other machines of a private network. A resource is the operator's
code, but it often comes from someone else, and it builds URLs from what players type.

## Decision

- **`dlmp.http.request(request, callback?)` and `dlmp.http.request_await(request)`.** The request is a table: `url`,
  and optionally `method`, `headers`, `body` and `timeout`. The call starts the request and returns `true` at once, or
  `nil, err` when the resource already has its share waiting; the response or `nil, err` reaches the callback in a
  later step, or resumes the task of `request_await`. Every HTTP status is a response. An unknown field and any value
  that breaks the limits below raise, as a malformed argument does everywhere in the SDK. A failure nobody waits for is
  logged with the host only: the path and query may carry tokens.
- **HTTPS only.** The URL must be `https://`. The server verifies the certificate against the web's root certificates
  (the Mozilla set built into the server), with TLS 1.2 or 1.3. A request with a secret in it never goes out in the
  clear, and nobody between the server and the service can change the answer.
- **Public addresses only.** The server resolves the host itself and connects only to the addresses that are public:
  loopback, private, shared (CGNAT), link-local, multicast, documentation, benchmarking and reserved ranges are
  refused, and an IPv4 address inside IPv6 is judged as IPv4. A host without a public address fails with
  `<host> has no public address` before any connection. The check is on the address the server connects to, so a name
  that resolves to a private address, a numeric form of an address and a DNS answer that changes between two requests
  all lead nowhere. The well-known NAT64 prefix `64:ff9b::/96` is refused; a NAT64 translator on a prefix of the
  operator's own network is part of that network, and the server cannot tell its addresses from public ones.
- **No redirects.** A `3xx` comes back as the response, with its `location` header. A resource that follows it makes
  a new request, which passes the same checks.
- **HTTP/1.1, one request per connection.** The server writes `Host`, `Content-Length` and `Connection: close` itself
  and refuses them and the other framing headers in `headers`; header values are printable ASCII. A response is read
  by its `Content-Length`, as chunks, or to the end of the connection; other transfer codings fail. The response is
  read while the body is still being sent, so a server that answers early (`413`) without taking the body is heard.
  Header values reach Lua as the bytes the server sent. Content codings are not decoded: a resource that asks for
  `gzip` gets the bytes.
- **Limits.**

  | Limit | Value |
  |---|---|
  | Requests of one resource waiting | 16 |
  | URL | 2048 bytes |
  | Request headers | 32, 4 KiB each |
  | Request body | 1 MiB; none on GET and HEAD |
  | Response status line and headers | 32 KiB, 100 headers |
  | Response body | 4 MiB |
  | Time for the whole request | 10 s by default, at most 60 s |

  The time covers the name lookup, the connection, TLS and the whole response, so a slow peer cannot hold a request
  open for longer. A name lookup blocks a thread, and a request that times out or is aborted cannot stop its lookup:
  16 lookups run at once on the whole server, counting those no request waits for any more, and the others wait.
- **Off the loop.** The requests run on a runtime of their own. The server delivers at most 64 answers per step and
  dispatches the events they raise after each one, as for storage answers (ADR 0068).
- **A stop aborts.** Stopping or reloading a resource aborts its requests and closes their connections; their
  callbacks never run and their tasks never resume.

## Consequences

- The wire protocol does not change.
- A resource reaches a service on the server's own machine or network only through a public address with a
  certificate the web trusts. An operator who needs a local backend publishes it like any other service.
- Answers of storage and HTTP requests share one sequence of tickets, so a task waits on exactly one request.
- The server carries a small HTTP/1.1 client of its own; it needs no HTTP library.

## Alternatives considered

- **Plain HTTP as well.** Webhook URLs and API keys would cross the network readable and changeable by anyone on the
  path, and a certificate is free for every public service.
- **An operator allowlist of private addresses.** No current game mode needs one; it can be added to `server.toml`
  when one does.
- **Following redirects.** Each hop would need the same checks and a limit, and a resource could not see where a
  request went. The resource follows a redirect when it wants to.
- **A general HTTP library.** It would bring connection pools, HTTP/2 and content decoding that a few requests per
  resource do not need, and its own resolver would have to be replaced to check every address it connects to.
- **A server-wide limit instead of one per resource.** One resource could then take every request the server allows.
