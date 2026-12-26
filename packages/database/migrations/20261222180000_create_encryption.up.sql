-- create_encryption: accounts with end-to-end encryption (docs/adr/013-encrypted-accounts.md).
-- Their records are in `sealed_records` and `sealed_files`, and in no other table of this schema.
-- Columns follow .claude/rules/postgres-column-alignment.md.

-- Where an account is between plaintext and ciphertext. `version` is the one of the last change,
-- and never goes back while the account is encrypted.
CREATE TABLE sealed_accounts (
  version bigint NOT NULL,
  user_id uuid   PRIMARY KEY REFERENCES auth.users (id) ON DELETE CASCADE,
  phase   text   NOT NULL CHECK (phase IN ('sealing', 'sealed', 'opening', 'opened'))
);

-- `kid` names the key a record is sealed with, and `kind` is a number to the server
-- (`RecordKind`). A deleted record stays as a sealed note of it, so other devices learn of it.
CREATE TABLE sealed_records (
  updated_at timestamptz NOT NULL,
  version    bigint      NOT NULL,
  kind       smallint    NOT NULL,
  user_id    uuid        NOT NULL REFERENCES sealed_accounts (user_id) ON DELETE CASCADE,
  id         uuid        NOT NULL,
  kid        text        NOT NULL,
  sealed     bytea       NOT NULL,
  PRIMARY KEY (user_id, kind, id),
  UNIQUE (user_id, version)
);

-- The content of files, apart from the records that describe them.
CREATE TABLE sealed_files (
  updated_at timestamptz NOT NULL,
  user_id    uuid        NOT NULL REFERENCES sealed_accounts (user_id) ON DELETE CASCADE,
  id         uuid        NOT NULL,
  kid        text        NOT NULL,
  sealed     bytea       NOT NULL,
  PRIMARY KEY (user_id, id)
);

-- Ciphertext does not compress.
ALTER TABLE sealed_records ALTER COLUMN sealed SET STORAGE EXTERNAL;
ALTER TABLE sealed_files ALTER COLUMN sealed SET STORAGE EXTERNAL;

-- Rows that a device brings back until they move to their tables at once. Settings and
-- persona text is already sealed for its final column. Charge those records by the size
-- before sealing, so hex expansion does not consume their staging allowance.
CREATE TABLE opening_records (
  logical_bytes integer  CHECK (logical_bytes >= 0),
  kind          smallint NOT NULL,
  user_id       uuid     NOT NULL REFERENCES sealed_accounts (user_id) ON DELETE CASCADE,
  id            uuid     NOT NULL,
  rows          jsonb    NOT NULL,
  PRIMARY KEY (user_id, kind, id)
);

CREATE TABLE opening_files (
  user_id uuid  NOT NULL REFERENCES sealed_accounts (user_id) ON DELETE CASCADE,
  id      uuid  NOT NULL,
  bytes   bytea NOT NULL,
  PRIMARY KEY (user_id, id)
);

ALTER TABLE opening_files ALTER COLUMN bytes SET STORAGE EXTERNAL;
