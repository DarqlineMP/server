-- The account key the server keeps roles under: a random token, so no other account ever gets it, not even one that
-- reuses a deleted account's id after the storage is created anew. New accounts get theirs from the resource.
ALTER TABLE accounts ADD COLUMN account_key VARCHAR(64) UNIQUE;
UPDATE accounts SET account_key = LOWER(HEX(RANDOM_BYTES(16)));
