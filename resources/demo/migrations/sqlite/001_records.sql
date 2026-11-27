-- What a player keeps between sessions, by the account id of the `accounts` resource.
CREATE TABLE players (
    account INTEGER PRIMARY KEY,
    name TEXT NOT NULL,
    wins INTEGER NOT NULL DEFAULT 0,
    completions INTEGER NOT NULL DEFAULT 0
);

-- The best time of an account on a route, in milliseconds.
CREATE TABLE route_times (
    account INTEGER NOT NULL,
    route TEXT NOT NULL,
    best_ms INTEGER NOT NULL,
    PRIMARY KEY (account, route)
) WITHOUT ROWID;
