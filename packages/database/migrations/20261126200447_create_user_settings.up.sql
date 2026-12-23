-- create_user_settings: the `settings` domain.
-- Columns follow .claude/rules/postgres-column-alignment.md.

-- Personal instructions and switches, one row per user, written on the first save. A missing row
-- reads as the defaults, so registration (rsauth's) needs no hook into Copilot.
CREATE TABLE user_settings (
  created_at       timestamptz NOT NULL,
  updated_at       timestamptz NOT NULL,
  user_id          uuid        PRIMARY KEY REFERENCES auth.users (id) ON DELETE CASCADE,
  summarize_chats  boolean     NOT NULL DEFAULT true,
  memories         boolean     NOT NULL DEFAULT true,
  propose_memories boolean     NOT NULL DEFAULT false,
  search           boolean     NOT NULL DEFAULT false,
  documents        boolean     NOT NULL DEFAULT false,
  specialists      boolean     NOT NULL DEFAULT false,
  plugins          boolean     NOT NULL DEFAULT true,
  statistics       boolean     NOT NULL DEFAULT false,
  instructions     text        NOT NULL DEFAULT ''
);
