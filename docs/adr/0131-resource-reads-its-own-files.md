# A resource reads the files of its own folder, whole and read-only

Status: Accepted (2026-12-18)

## Context

A game mode ships data along with its code: spawn points, a list of words for a chat game, the prices of a shop. A
resource has no file access of its own ([Errors and the sandbox](../scripting/errors-and-sandbox.md#files-and-network)),
so such data has to be written into Lua tables, even when it already exists as a JSON file, and `dlmp.json.decode` has
nothing to decode. MTA resources read and write files of their own (`fileOpen`, `fileRead`, `xmlLoadFile`), and SA:MP
game modes read `scriptfiles/`.

The data a resource writes already has a home. Storage ([ADR 0054](0054-resource-storage.md)) gives each resource a
database with migrations and transactions on any backend the operator picks, and map documents
([ADR 0043](0043-edit-session-and-map-documents.md)) are the files the server writes for a resource. What is missing is
a way to read what the author put in the folder.

## Decision

- **`dlmp.read_file(path)` reads a whole file of the resource's folder** and returns its bytes as a Lua string, or
  `nil, err`. The string holds any bytes, so a script decodes JSON, splits lines or hashes it with the functions it
  already has. Load-time code may call it, so a resource builds its tables from its data at start.
- **A path names a file inside the folder.** It is relative to the folder: segments of ASCII letters, digits, `_`, `-`
  and `.`, separated by `/`, none of them `.` or `..`. This leaves out absolute paths, drive letters, backslashes and
  the characters Windows gives a meaning of its own, such as `:` and `*`. The file at the end of every link must be a regular file inside
  the folder, the rule that every file the server reads for a resource follows; a link to another place in the folder
  works.
- **A file is at most 4 MiB**, the most `dlmp.json.decode` reads. A larger file is refused without being read.
- **The read is synchronous.** It runs on the server's loop within the callback's time limit and is bounded by the
  size limit.
- **Every failure is `nil, err`**: a path of another shape, a missing file, a directory, a file over the limit or behind
  a link out of the folder. The error names the path as the script wrote it, never the folder's place on disk or what
  the file holds. Only a path that is not a string raises an error.
- **A resource reads nothing else.** There is no write, no listing of a folder and no access to another resource's
  folder.

## Consequences

- Data ships as files next to the code and changes with the resource: a new version of the resource brings new data,
  and a `resource reload` reads it again.
- A resource that has to keep what it writes uses `dlmp.db`; files stay what the author or the operator put there.
- A read in a callback holds the server's loop for as long as the disk takes. A resource reads its data at start and
  keeps it in tables, rather than reading a file for every event; the [performance
  report](../server/README.md#performance-report) shows a callback that reads too much.
- Files a resource reads never reach clients and add nothing to the protocol. Client files remain a list in
  `resource.toml` ([ADR 0049](0049-resource-client-files-and-views.md)).

## Alternatives considered

- **Writing files, as MTA's `fileWrite` and `xmlSaveFile`.** A second store beside `dlmp.db`, without transactions,
  migrations or the operator's choice of backend, inside a folder that an update of the resource replaces. Data the
  resource writes stays in its database.
- **An asynchronous read, as storage answers.** Load-time code cannot wait for an answer, and the size limit already
  bounds what one read costs.
- **An XML or TOML parser beside the read.** JSON covers the data a resource ships, and `dlmp.json.decode` already reads
  it under the same limits.
- **Listing a folder and testing for a file.** A resource knows the files it ships; a missing one is the `nil, err` of
  the read.
- **Reading another resource's files.** Resources reach each other only through exports
  ([ADR 0027](0027-import-over-public-exports.md)); the owner of the data exports it.
