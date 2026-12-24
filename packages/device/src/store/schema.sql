-- The tables of packages/database/migrations without the owner. Values are stored as `db.rs`
-- describes, so the declared types matter. What a check of Postgres refuses never gets here:
-- it was made by the same core.

CREATE TABLE user_settings (
  created_at       TIMESTAMPTZ NOT NULL,
  updated_at       TIMESTAMPTZ NOT NULL,
  message_tokens   INTEGER     NOT NULL,
  user_id          UUID        PRIMARY KEY,
  memories         BOOLEAN     NOT NULL,
  propose_memories BOOLEAN     NOT NULL,
  search           BOOLEAN     NOT NULL,
  documents        BOOLEAN     NOT NULL,
  specialists      BOOLEAN     NOT NULL,
  plugins          BOOLEAN     NOT NULL,
  statistics       BOOLEAN     NOT NULL,
  instructions     TEXT        NOT NULL
);

CREATE TABLE retention (
  created_at       TIMESTAMPTZ NOT NULL,
  updated_at       TIMESTAMPTZ NOT NULL,
  starts_at        TIMESTAMPTZ,
  ran_at           TIMESTAMPTZ,
  message_days     INTEGER,
  limit_mb         INTEGER,
  removed_chats    INTEGER     NOT NULL,
  removed_messages INTEGER     NOT NULL,
  user_id          UUID        PRIMARY KEY
);

-- The person's own connections, each with its key. `id` is made from the connection's name, and a
-- model's from its connection and name, so all devices give them the same ids.
CREATE TABLE connections (
  created_at TIMESTAMPTZ NOT NULL,
  updated_at TIMESTAMPTZ NOT NULL,
  id         UUID        PRIMARY KEY,
  definition JSON        NOT NULL
);

-- What the connections offer, as each device asked for it. Nothing refers to these tables with a
-- key: a chat keeps the model it used while a connection is gone.
CREATE TABLE providers (
  created_at TIMESTAMPTZ NOT NULL,
  updated_at TIMESTAMPTZ NOT NULL,
  id         UUID        PRIMARY KEY,
  in_use     BOOLEAN     NOT NULL
);

CREATE TABLE models (
  created_at        TIMESTAMPTZ NOT NULL,
  updated_at        TIMESTAMPTZ NOT NULL,
  context_window    INTEGER,
  max_output_tokens INTEGER,
  id                UUID        PRIMARY KEY,
  provider_id       UUID        NOT NULL REFERENCES providers (id) ON DELETE CASCADE,
  available         BOOLEAN     NOT NULL,
  remote_id         TEXT        NOT NULL,
  display_name      TEXT        NOT NULL,
  capabilities      JSON        NOT NULL,
  UNIQUE (provider_id, remote_id)
);

CREATE TABLE provider_deployments (
  provider_id UUID NOT NULL REFERENCES providers (id) ON DELETE CASCADE,
  id          TEXT NOT NULL,
  name        TEXT NOT NULL,
  PRIMARY KEY (provider_id, id)
);

CREATE TABLE tool_servers (
  created_at                 TIMESTAMPTZ NOT NULL,
  updated_at                 TIMESTAMPTZ NOT NULL,
  tools_fetched_at           TIMESTAMPTZ,
  oauth_expires_at           TIMESTAMPTZ,
  id                         UUID        PRIMARY KEY,
  enabled                    BOOLEAN     NOT NULL,
  tools_review_required      BOOLEAN     NOT NULL,
  oauth_refreshable          BOOLEAN     NOT NULL,
  name                       TEXT        NOT NULL,
  slug                       TEXT        NOT NULL,
  transport                  TEXT        NOT NULL,
  url                        TEXT,
  command                    TEXT,
  args                       JSON,
  env_sealed                 BYTEA,
  cwd                        TEXT,
  device                     TEXT,
  approval                   TEXT        NOT NULL,
  auth_mode                  TEXT        NOT NULL,
  headers_sealed             BYTEA,
  oauth_client_id            TEXT,
  oauth_client_secret_sealed BYTEA,
  oauth_client_issuer        TEXT,
  oauth_tokens_sealed        BYTEA,
  protocol_version           TEXT,
  tool_modes                 JSON        NOT NULL,
  tools_cached               JSON
);

CREATE TABLE oauth_flows (
  created_at     TIMESTAMPTZ NOT NULL,
  expires_at     TIMESTAMPTZ NOT NULL,
  attempts       INTEGER     NOT NULL,
  id             UUID        NOT NULL UNIQUE,
  tool_server_id UUID        PRIMARY KEY REFERENCES tool_servers (id) ON DELETE CASCADE,
  state_hash     BYTEA       NOT NULL UNIQUE,
  sealed         BYTEA       NOT NULL,
  confirm_hash   BYTEA
);

CREATE TABLE plugin_sources (
  created_at TIMESTAMPTZ NOT NULL,
  updated_at TIMESTAMPTZ NOT NULL,
  id         UUID        PRIMARY KEY,
  kind       TEXT        NOT NULL,
  url        TEXT        NOT NULL,
  revision   TEXT,
  name       TEXT        NOT NULL,
  error      TEXT,
  catalogs   JSON        NOT NULL
);

CREATE TABLE plugins (
  created_at     TIMESTAMPTZ NOT NULL,
  updated_at     TIMESTAMPTZ NOT NULL,
  id             UUID        PRIMARY KEY,
  tool_server_id UUID        REFERENCES tool_servers (id) ON DELETE CASCADE
    DEFERRABLE INITIALLY DEFERRED,
  enabled        BOOLEAN     NOT NULL,
  kind           TEXT        NOT NULL,
  url            TEXT        NOT NULL,
  revision       TEXT,
  key            TEXT        NOT NULL,
  name           TEXT        NOT NULL,
  description    TEXT        NOT NULL,
  version        TEXT,
  location       TEXT        NOT NULL,
  content        TEXT        NOT NULL,
  module         TEXT
);

-- Only on this device: another one reads the file from the plugin's repository.
CREATE TABLE plugin_modules (
  plugin_id UUID  PRIMARY KEY REFERENCES plugins (id) ON DELETE CASCADE,
  file      BYTEA NOT NULL
);

CREATE INDEX plugins_tool_server_id_idx ON plugins (tool_server_id);

CREATE TABLE personas (
  created_at       TIMESTAMPTZ NOT NULL,
  updated_at       TIMESTAMPTZ NOT NULL,
  id               UUID        PRIMARY KEY,
  default_model_id UUID,
  parent_id        UUID        REFERENCES personas (id) ON DELETE CASCADE,
  pinned           BOOLEAN     NOT NULL,
  privileged       BOOLEAN     NOT NULL,
  kind             TEXT        NOT NULL,
  name             TEXT        NOT NULL,
  icon             TEXT        NOT NULL,
  purpose          TEXT        NOT NULL,
  instructions     TEXT        NOT NULL,
  reasoning        TEXT,
  builtin_tools    JSON        NOT NULL
);

CREATE INDEX personas_parent_id_idx ON personas (parent_id);

CREATE TABLE persona_tool_servers (
  persona_id     UUID NOT NULL REFERENCES personas (id) ON DELETE CASCADE,
  tool_server_id UUID NOT NULL REFERENCES tool_servers (id) ON DELETE CASCADE,
  PRIMARY KEY (persona_id, tool_server_id)
);

CREATE INDEX persona_tool_servers_tool_server_id_idx ON persona_tool_servers (tool_server_id);

CREATE TABLE persona_plugins (
  persona_id UUID    NOT NULL REFERENCES personas (id) ON DELETE CASCADE,
  plugin_id  UUID    NOT NULL REFERENCES plugins (id) ON DELETE CASCADE,
  enabled    BOOLEAN NOT NULL,
  PRIMARY KEY (persona_id, plugin_id)
);

CREATE INDEX persona_plugins_plugin_id_idx ON persona_plugins (plugin_id);

CREATE TABLE schedules (
  created_at           TIMESTAMPTZ NOT NULL,
  updated_at           TIMESTAMPTZ NOT NULL,
  next_run_at          TIMESTAMPTZ,
  last_run_at          TIMESTAMPTZ,
  consecutive_failures INTEGER     NOT NULL,
  id                   UUID        PRIMARY KEY,
  persona_id           UUID        NOT NULL REFERENCES personas (id) ON DELETE CASCADE,
  model_id             UUID,
  source_chat_id       UUID        REFERENCES chats (id) ON DELETE SET NULL,
  enabled              BOOLEAN     NOT NULL,
  name                 TEXT        NOT NULL,
  cron                 TEXT        NOT NULL,
  timezone             TEXT        NOT NULL,
  prompt               TEXT        NOT NULL,
  reasoning            TEXT,
  on_ask               TEXT        NOT NULL,
  on_missed            TEXT        NOT NULL,
  created_by           TEXT        NOT NULL,
  last_status          TEXT,
  last_error           TEXT,
  disabled_reason      TEXT,
  review               JSON
);

CREATE INDEX schedules_persona_id_idx ON schedules (persona_id);
CREATE INDEX schedules_source_chat_id_idx ON schedules (source_chat_id);

-- `no` is the row's number in the text index.
CREATE TABLE chats (
  no             INTEGER     PRIMARY KEY,
  created_at     TIMESTAMPTZ NOT NULL,
  updated_at     TIMESTAMPTZ NOT NULL,
  last_read_at   TIMESTAMPTZ,
  closed_at      TIMESTAMPTZ,
  id             UUID        NOT NULL UNIQUE,
  persona_id     UUID        NOT NULL REFERENCES personas (id) ON DELETE CASCADE,
  model_id       UUID,
  schedule_id    UUID        REFERENCES schedules (id) ON DELETE SET NULL,
  forked_from_id UUID        REFERENCES chats (id) ON DELETE SET NULL,
  caller_chat_id UUID        REFERENCES chats (id) ON DELETE SET NULL,
  pinned         BOOLEAN     NOT NULL,
  voice_replies  BOOLEAN     NOT NULL,
  ended          BOOLEAN     NOT NULL DEFAULT false,
  title          TEXT        NOT NULL,
  instructions   TEXT        NOT NULL,
  reasoning      TEXT,
  builtin_tools  JSON,
  tags           JSON,
  past_answers   JSON        NOT NULL DEFAULT '[]',
  past_calls     JSON        NOT NULL DEFAULT '[]'
);

CREATE INDEX chats_updated_at_idx ON chats (updated_at DESC, id DESC);
CREATE INDEX chats_persona_id_idx ON chats (persona_id);
CREATE INDEX chats_schedule_id_idx ON chats (schedule_id);
CREATE INDEX chats_forked_from_id_idx ON chats (forked_from_id);
CREATE INDEX chats_caller_chat_id_idx ON chats (caller_chat_id);

CREATE TABLE persona_access (
  persona_id UUID PRIMARY KEY REFERENCES personas (id) ON DELETE CASCADE,
  mode       TEXT NOT NULL
);

CREATE TABLE persona_access_chats (
  persona_id  UUID NOT NULL REFERENCES personas (id) ON DELETE CASCADE,
  readable_id UUID NOT NULL REFERENCES chats (id) ON DELETE CASCADE,
  PRIMARY KEY (persona_id, readable_id)
);

CREATE INDEX persona_access_chats_readable_id_idx ON persona_access_chats (readable_id);

CREATE TABLE chat_access (
  chat_id UUID PRIMARY KEY REFERENCES chats (id) ON DELETE CASCADE,
  mode    TEXT NOT NULL
);

CREATE TABLE chat_access_chats (
  chat_id     UUID NOT NULL REFERENCES chats (id) ON DELETE CASCADE,
  readable_id UUID NOT NULL REFERENCES chats (id) ON DELETE CASCADE,
  PRIMARY KEY (chat_id, readable_id)
);

CREATE INDEX chat_access_chats_readable_id_idx ON chat_access_chats (readable_id);

CREATE TABLE chat_tool_servers (
  chat_id        UUID    NOT NULL REFERENCES chats (id) ON DELETE CASCADE,
  tool_server_id UUID    NOT NULL REFERENCES tool_servers (id) ON DELETE CASCADE,
  enabled        BOOLEAN NOT NULL,
  PRIMARY KEY (chat_id, tool_server_id)
);

CREATE INDEX chat_tool_servers_tool_server_id_idx ON chat_tool_servers (tool_server_id);

CREATE TABLE chat_tool_approvals (
  chat_id        UUID NOT NULL REFERENCES chats (id) ON DELETE CASCADE,
  tool_server_id UUID NOT NULL REFERENCES tool_servers (id) ON DELETE CASCADE,
  tool_name      TEXT NOT NULL,
  PRIMARY KEY (chat_id, tool_server_id, tool_name)
);

CREATE INDEX chat_tool_approvals_tool_server_id_idx ON chat_tool_approvals (tool_server_id);

CREATE TABLE memories (
  created_at TIMESTAMPTZ NOT NULL,
  updated_at TIMESTAMPTZ NOT NULL,
  id         UUID        PRIMARY KEY,
  persona_id UUID        REFERENCES personas (id) ON DELETE CASCADE,
  chat_id    UUID        REFERENCES chats (id) ON DELETE SET NULL,
  accepted   BOOLEAN     NOT NULL,
  enabled    BOOLEAN     NOT NULL,
  source     TEXT        NOT NULL,
  content    TEXT        NOT NULL
);

CREATE INDEX memories_persona_id_idx ON memories (persona_id);
CREATE INDEX memories_chat_id_idx ON memories (chat_id);

CREATE TABLE chat_memories_off (
  chat_id   UUID NOT NULL REFERENCES chats (id) ON DELETE CASCADE,
  memory_id UUID NOT NULL REFERENCES memories (id) ON DELETE CASCADE,
  PRIMARY KEY (chat_id, memory_id)
);

CREATE INDEX chat_memories_off_memory_id_idx ON chat_memories_off (memory_id);

-- `seq` counts within a chat. Two devices may give the same one, and then the older id is first.
CREATE TABLE messages (
  no             INTEGER     PRIMARY KEY,
  seq            BIGINT      NOT NULL,
  created_at     TIMESTAMPTZ NOT NULL,
  updated_at     TIMESTAMPTZ NOT NULL,
  id             UUID        NOT NULL UNIQUE,
  chat_id        UUID        NOT NULL REFERENCES chats (id) ON DELETE CASCADE,
  model_id       UUID,
  provider_id    UUID,
  role           TEXT        NOT NULL,
  status         TEXT        NOT NULL,
  finish_reason  TEXT,
  context_hash   BYTEA,
  parts          JSON        NOT NULL,
  provider_state JSON,
  usage          JSON,
  error          TEXT,
  text_content   TEXT        NOT NULL,
  details        JSON
);

CREATE INDEX messages_chat_id_seq_idx ON messages (chat_id, seq, id);
CREATE INDEX messages_open_idx ON messages (chat_id) WHERE status IN ('streaming', 'awaiting_approval');

-- `id` is made from the chat and the hash (`messages.rs`), as on the server.
CREATE TABLE turn_contexts (
  created_at      TIMESTAMPTZ NOT NULL,
  id              UUID        PRIMARY KEY,
  chat_id         UUID        NOT NULL REFERENCES chats (id) ON DELETE CASCADE,
  window_start_id UUID,
  reasoning       TEXT,
  hash            BYTEA       NOT NULL,
  memories        JSON        NOT NULL,
  system          TEXT        NOT NULL,
  summary         TEXT,
  tools           JSON        NOT NULL,
  files           JSON        NOT NULL
);

CREATE INDEX turn_contexts_chat_id_idx ON turn_contexts (chat_id);

CREATE TABLE chat_summaries (
  source_tokens      BIGINT      NOT NULL,
  tokens             BIGINT      NOT NULL,
  input_tokens       BIGINT,
  output_tokens      BIGINT,
  duration_ms        BIGINT      NOT NULL,
  created_at         TIMESTAMPTZ NOT NULL,
  chat_id            UUID        PRIMARY KEY REFERENCES chats (id) ON DELETE CASCADE,
  through_message_id UUID        NOT NULL REFERENCES messages (id) ON DELETE CASCADE,
  model              TEXT        NOT NULL,
  summary            TEXT        NOT NULL
);

CREATE INDEX chat_summaries_through_message_id_idx ON chat_summaries (through_message_id);

CREATE TABLE notes (
  no           INTEGER     PRIMARY KEY,
  starts_at    TIMESTAMPTZ NOT NULL,
  ends_at      TIMESTAMPTZ NOT NULL,
  created_at   TIMESTAMPTZ NOT NULL,
  corrected_at TIMESTAMPTZ,
  id           UUID        NOT NULL UNIQUE,
  chat_id      UUID        NOT NULL REFERENCES chats (id) ON DELETE CASCADE,
  deleted      BOOLEAN     NOT NULL DEFAULT false,
  -- Another note says the same. It goes with the messages, and counts again if they went without it.
  replaced     BOOLEAN     NOT NULL DEFAULT false,
  content      TEXT        NOT NULL
);

CREATE INDEX notes_chat_id_idx ON notes (chat_id);

CREATE TABLE files (
  created_at      TIMESTAMPTZ NOT NULL,
  size_bytes      BIGINT      NOT NULL,
  text_bytes      BIGINT,
  token_estimate  INTEGER     NOT NULL,
  page_count      INTEGER,
  blank_pages     INTEGER,
  unscanned_pages INTEGER,
  id              UUID        PRIMARY KEY,
  persona_id      UUID        REFERENCES personas (id) ON DELETE CASCADE,
  chat_id         UUID        REFERENCES chats (id) ON DELETE CASCADE,
  included        BOOLEAN     NOT NULL,
  scan_requested  BOOLEAN     NOT NULL DEFAULT 0,
  name            TEXT        NOT NULL,
  media_type      TEXT        NOT NULL,
  read_failure    TEXT,
  sha256          BYTEA       NOT NULL,
  CHECK ((persona_id IS NULL) <> (chat_id IS NULL))
);

CREATE INDEX files_persona_id_idx ON files (persona_id);
CREATE INDEX files_chat_id_idx ON files (chat_id);

-- Content that is not here is on the server (`Server`). `sent`: the server has it too.
CREATE TABLE file_contents (
  file_id UUID    PRIMARY KEY REFERENCES files (id) ON DELETE CASCADE,
  sent    BOOLEAN NOT NULL,
  bytes   BYTEA   NOT NULL
);

CREATE TABLE document_pages (
  page    INTEGER NOT NULL,
  file_id UUID    NOT NULL REFERENCES files (id) ON DELETE CASCADE,
  scanned BOOLEAN NOT NULL,
  content TEXT    NOT NULL,
  PRIMARY KEY (file_id, page)
);

CREATE TABLE file_scans (
  page    INTEGER NOT NULL,
  file_id UUID    NOT NULL REFERENCES files (id) ON DELETE CASCADE,
  content TEXT    NOT NULL,
  PRIMARY KEY (file_id, page)
);

CREATE TABLE file_indexes (
  file_id UUID PRIMARY KEY REFERENCES files (id) ON DELETE CASCADE
);

CREATE TABLE file_chunks (
  no      INTEGER PRIMARY KEY,
  part    INTEGER NOT NULL,
  page    INTEGER,
  file_id UUID    NOT NULL REFERENCES files (id) ON DELETE CASCADE,
  scanned BOOLEAN NOT NULL,
  heading TEXT,
  content TEXT    NOT NULL,
  UNIQUE (file_id, part)
);

-- What the embedding model gave for the pieces, on each device for itself: numbers of four bytes,
-- of length 1 together. `vector_files` are the files that it was given all of.
CREATE TABLE vector_model (
  id UUID PRIMARY KEY
);

CREATE TABLE vector_files (
  file_id UUID PRIMARY KEY REFERENCES files (id) ON DELETE CASCADE
);

-- One that is NULL was refused.
CREATE TABLE vectors (
  no     INTEGER PRIMARY KEY REFERENCES file_chunks (no) ON DELETE CASCADE,
  vector BYTEA
);

-- What it gave for the notes. One corrected since then counts as not given.
CREATE TABLE note_vectors (
  no           INTEGER PRIMARY KEY REFERENCES notes (no) ON DELETE CASCADE,
  corrected_at TIMESTAMPTZ,
  vector       BYTEA
);

-- The text indexes hold no copy of the text.
CREATE VIRTUAL TABLE chat_words USING fts5 (
  title, content = 'chats', content_rowid = 'no', tokenize = 'unicode61 remove_diacritics 0');
CREATE TRIGGER chat_words_insert AFTER INSERT ON chats BEGIN
  INSERT INTO chat_words (rowid, title) VALUES (new.no, new.title);
END;
CREATE TRIGGER chat_words_update AFTER UPDATE OF title ON chats BEGIN
  INSERT INTO chat_words (chat_words, rowid, title) VALUES ('delete', old.no, old.title);
  INSERT INTO chat_words (rowid, title) VALUES (new.no, new.title);
END;
CREATE TRIGGER chat_words_delete AFTER DELETE ON chats BEGIN
  INSERT INTO chat_words (chat_words, rowid, title) VALUES ('delete', old.no, old.title);
END;

CREATE VIRTUAL TABLE message_words USING fts5 (
  text_content, content = 'messages', content_rowid = 'no', tokenize = 'unicode61 remove_diacritics 0');
CREATE TRIGGER message_words_insert AFTER INSERT ON messages BEGIN
  INSERT INTO message_words (rowid, text_content) VALUES (new.no, new.text_content);
END;
CREATE TRIGGER message_words_update AFTER UPDATE OF text_content ON messages
WHEN old.text_content <> new.text_content BEGIN
  INSERT INTO message_words (message_words, rowid, text_content) VALUES ('delete', old.no, old.text_content);
  INSERT INTO message_words (rowid, text_content) VALUES (new.no, new.text_content);
END;
CREATE TRIGGER message_words_delete AFTER DELETE ON messages BEGIN
  INSERT INTO message_words (message_words, rowid, text_content) VALUES ('delete', old.no, old.text_content);
END;

CREATE VIRTUAL TABLE note_words USING fts5 (
  content, content = 'notes', content_rowid = 'no', tokenize = 'unicode61 remove_diacritics 0');
CREATE TRIGGER note_words_insert AFTER INSERT ON notes BEGIN
  INSERT INTO note_words (rowid, content) VALUES (new.no, new.content);
END;
CREATE TRIGGER note_words_update AFTER UPDATE OF content ON notes
WHEN old.content <> new.content BEGIN
  INSERT INTO note_words (note_words, rowid, content) VALUES ('delete', old.no, old.content);
  INSERT INTO note_words (rowid, content) VALUES (new.no, new.content);
END;
CREATE TRIGGER note_words_delete AFTER DELETE ON notes BEGIN
  INSERT INTO note_words (note_words, rowid, content) VALUES ('delete', old.no, old.content);
END;

CREATE VIRTUAL TABLE chunk_words USING fts5 (
  content, content = 'file_chunks', content_rowid = 'no', tokenize = 'unicode61 remove_diacritics 0');
CREATE TRIGGER chunk_words_insert AFTER INSERT ON file_chunks BEGIN
  INSERT INTO chunk_words (rowid, content) VALUES (new.no, new.content);
END;
CREATE TRIGGER chunk_words_delete AFTER DELETE ON file_chunks BEGIN
  INSERT INTO chunk_words (chunk_words, rowid, content) VALUES ('delete', old.no, old.content);
END;

-- One row for each thing that is synchronized, also after it was deleted. `version` is the
-- server's, 0 before it has the record. `rev` counts the changes here, so that one made while a
-- record is being sent is not lost. `key_id` is the key the server's copy is sealed with.
CREATE TABLE records (
  changed_at TIMESTAMPTZ NOT NULL,
  version    BIGINT      NOT NULL DEFAULT 0,
  rev        BIGINT      NOT NULL DEFAULT 1,
  kind       INTEGER     NOT NULL,
  id         UUID        NOT NULL,
  dirty      BOOLEAN     NOT NULL DEFAULT 1,
  key_id     TEXT,
  PRIMARY KEY (kind, id)
);

CREATE INDEX records_dirty_idx ON records (kind, id) WHERE dirty;

-- Records from the server until everything they name is here. One without a key was plaintext there,
-- and the server still has to get it sealed.
CREATE TABLE incoming (
  changed_at TIMESTAMPTZ NOT NULL,
  version    BIGINT      NOT NULL,
  rev        BIGINT      NOT NULL,
  kind       INTEGER     NOT NULL,
  id         UUID        NOT NULL,
  key_id     TEXT,
  tables     JSON,
  PRIMARY KEY (kind, id)
);

-- While it has a row, changes are the server's and `records` is left alone.
CREATE TABLE quiet (id INTEGER PRIMARY KEY);

-- What the sync knows, by name, as JSON. SQLite would make a number of one in a JSON column.
CREATE TABLE sync_state (
  name  TEXT PRIMARY KEY,
  value TEXT NOT NULL
);
