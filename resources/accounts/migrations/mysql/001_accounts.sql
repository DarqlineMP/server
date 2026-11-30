-- One account per device credential, for MySQL and MariaDB alike. InnoDB keeps its AUTO_INCREMENT counter across
-- restarts, so the id of a deleted account is never handed out again and data other resources keep by account id
-- cannot pass to someone else. The server's sessions run in UTC.
CREATE TABLE accounts (
    id BIGINT NOT NULL AUTO_INCREMENT PRIMARY KEY,
    credential VARCHAR(255) NOT NULL UNIQUE,
    name VARCHAR(255) NOT NULL,
    sign_ins INT NOT NULL DEFAULT 1,
    created_at DATETIME NOT NULL DEFAULT CURRENT_TIMESTAMP,
    last_seen_at DATETIME NOT NULL DEFAULT CURRENT_TIMESTAMP
) ENGINE = InnoDB;
