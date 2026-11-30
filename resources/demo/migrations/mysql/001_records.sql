-- What a player keeps between sessions, by the account id of the `accounts` resource; for MySQL and MariaDB alike.
CREATE TABLE players (
    account BIGINT PRIMARY KEY,
    name VARCHAR(255) NOT NULL,
    wins INT NOT NULL DEFAULT 0,
    completions INT NOT NULL DEFAULT 0
) ENGINE = InnoDB;

-- The best time of an account on a route, in milliseconds.
CREATE TABLE route_times (
    account BIGINT NOT NULL,
    route VARCHAR(255) NOT NULL,
    best_ms BIGINT NOT NULL,
    PRIMARY KEY (account, route)
) ENGINE = InnoDB;
