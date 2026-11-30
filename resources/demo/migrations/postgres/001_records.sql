-- What a player keeps between sessions, by the account id of the `accounts` resource.
CREATE TABLE players (
    account bigint PRIMARY KEY,
    name text NOT NULL,
    wins integer NOT NULL DEFAULT 0,
    completions integer NOT NULL DEFAULT 0
);

-- The best time of an account on a route, in milliseconds.
CREATE TABLE route_times (
    account bigint NOT NULL,
    route text NOT NULL,
    best_ms bigint NOT NULL,
    PRIMARY KEY (account, route)
);
