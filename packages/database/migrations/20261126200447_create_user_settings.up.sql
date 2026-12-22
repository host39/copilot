-- create_user_settings: the `settings` domain.
-- Columns follow .claude/rules/postgres-column-alignment.md.

-- Personal instructions and whether long chats are summarized, one row per user, written on the
-- first save. A missing row reads as empty instructions and summaries on, so registration (rsauth's) needs no hook into Copilot.
CREATE TABLE user_settings (
  created_at      timestamptz NOT NULL,
  updated_at      timestamptz NOT NULL,
  user_id         uuid        PRIMARY KEY REFERENCES auth.users (id) ON DELETE CASCADE,
  summarize_chats boolean     NOT NULL DEFAULT true,
  instructions    text        NOT NULL DEFAULT ''
);
