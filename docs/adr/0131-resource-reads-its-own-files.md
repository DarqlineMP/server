# Read-only access to files in a resource's own directory

Status: Accepted (2026-12-18)

## Context

Resources often include data files with spawn points, word lists or shop prices.
The [Lua sandbox](../scripting/errors-and-sandbox.md#files-and-network) blocks direct file access.
Without a read API, authors have to convert even existing JSON data into Lua tables.
Authors migrating from MTA may already use `fileOpen`, `fileRead` and `xmlLoadFile` for resource data.
SA:MP game modes often store similar data in `scriptfiles/`.

Resources already have [database storage](0054-resource-storage.md) for mutable data and
[map documents](0043-edit-session-and-map-documents.md) for saved maps.
Reading files bundled with a resource is a separate need.

## Decision

- **`dlmp.read_file(path)` reads an entire file** and returns its bytes as a Lua string. Scripts can
  parse JSON with `dlmp.json.decode`, split lines or hash the contents. The function is available while the resource loads.
- **Paths are relative to the resource directory.** Use `/` to separate segments. Each segment may contain
  ASCII letters, digits, `_`, `-` and `.`. A segment cannot be `.` or `..`. Absolute paths, drive letters,
  backslashes and special characters such as `:` and `*` are invalid. After resolving all links, the target
  must be a regular file inside the resource directory. Links within the directory are valid.
- **The size limit is 4 MiB**, matching `dlmp.json.decode`. The server rejects larger files before reading them.
- **Reads are synchronous.** The server reads the file on the main loop within the callback's time limit.
- **File errors return `nil, err`.** Invalid paths, missing files, directories, oversized files and links outside
  the resource directory all follow this rule. The error includes the path supplied by the script and omits
  the absolute location and file contents. Passing a value other than a string raises a Lua error.
- **Access is read-only.** Scripts cannot list directories, write files or read another resource's directory.

## Consequences

- Authors can distribute data alongside scripts and load updated data with `resource reload`.
- Resources use `dlmp.db` to persist changes.
- Disk reads block the server loop. Load data at startup and cache it in Lua tables instead of reading a file
  for every event. The [performance report](../server/README.md#performance-report)
  helps identify slow callbacks.
- Reading a file does not send it to clients or change the protocol. Resources must declare client files
  separately in [`resource.toml`](0049-resource-client-files-and-views.md).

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
- **Reading another resource's files.** The resource that owns the data can expose it through
  [an export](0027-import-over-public-exports.md).
