-- One account per device credential. An identity never hands out the id of a deleted account again, so data other
-- resources keep by account id cannot pass to someone else.
CREATE TABLE accounts (
    id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    credential text NOT NULL UNIQUE,
    name text NOT NULL,
    sign_ins integer NOT NULL DEFAULT 1,
    created_at timestamptz NOT NULL DEFAULT now(),
    last_seen_at timestamptz NOT NULL DEFAULT now()
);
