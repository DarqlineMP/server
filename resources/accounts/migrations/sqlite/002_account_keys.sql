-- The account key the server keeps roles under: a random token, so no other account ever gets it, not even one that
-- reuses a deleted account's id after the storage is created anew. New accounts get theirs from the resource.
ALTER TABLE accounts ADD COLUMN account_key TEXT;
UPDATE accounts SET account_key = lower(hex(randomblob(16)));
CREATE UNIQUE INDEX accounts_account_key ON accounts (account_key);
