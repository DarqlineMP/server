-- One account per device credential. AUTOINCREMENT: the id of a deleted account is never handed out again, so data other
-- resources keep by account id cannot pass to someone else.
CREATE TABLE accounts (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    credential TEXT NOT NULL UNIQUE,
    name TEXT NOT NULL,
    sign_ins INTEGER NOT NULL DEFAULT 1,
    created_at INTEGER NOT NULL DEFAULT (unixepoch()),
    last_seen_at INTEGER NOT NULL DEFAULT (unixepoch())
);
