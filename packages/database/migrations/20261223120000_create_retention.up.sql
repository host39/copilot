-- create_retention: the `retention` domain (docs/adr/015-retention-and-optimizer.md).
-- Columns follow .claude/rules/postgres-column-alignment.md.

-- What a user wants removed, one row per user, written on the first save. NULL removes nothing.
-- `removed_*` count what the run at `ran_at` removed.
CREATE TABLE retention (
  created_at       timestamptz NOT NULL,
  updated_at       timestamptz NOT NULL,
  starts_at        timestamptz,
  ran_at           timestamptz,
  chat_days        integer     CHECK (chat_days BETWEEN 30 AND 3650),
  message_days     integer     CHECK (message_days BETWEEN 30 AND 3650),
  limit_mb         integer     CHECK (limit_mb BETWEEN 10 AND 1000000),
  removed_chats    integer     NOT NULL DEFAULT 0 CHECK (removed_chats >= 0),
  removed_messages integer     NOT NULL DEFAULT 0 CHECK (removed_messages >= 0),
  user_id          uuid        PRIMARY KEY REFERENCES auth.users (id) ON DELETE CASCADE,
  CHECK ((starts_at IS NULL) = (num_nonnulls(chat_days, message_days, limit_mb) = 0))
);

-- The daily run's look for those it is due for.
CREATE INDEX retention_ran_at_idx ON retention (ran_at) WHERE starts_at IS NOT NULL;
