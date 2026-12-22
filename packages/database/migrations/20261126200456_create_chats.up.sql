-- create_chats: the `chat` domain, chats with their tool overrides and approvals, messages, and
-- turn snapshots. Columns follow .claude/rules/postgres-column-alignment.md; references to models,
-- connections, and tool servers carry their owner as create_providers describes.

-- A conversation with one model, in a project or standalone. `updated_at` moves with every
-- message write (not with settings changes) and orders the chat list. `tags` are the LiteLLM
-- tags its answers send: NULL uses the connection's, an empty array sends none. `forked_from_id`
-- is the chat a fork was copied from.
CREATE TABLE chats (
  created_at     timestamptz NOT NULL,
  updated_at     timestamptz NOT NULL,
  last_read_at   timestamptz,
  id             uuid        PRIMARY KEY,
  user_id        uuid        NOT NULL REFERENCES auth.users (id) ON DELETE CASCADE,
  project_id     uuid,
  model_id       uuid,
  model_owner_id uuid,
  schedule_id    uuid,
  forked_from_id uuid,
  pinned         boolean     NOT NULL DEFAULT false,
  voice_replies  boolean     NOT NULL DEFAULT false,
  model_shared   boolean,
  title          text        NOT NULL,
  instructions   text        NOT NULL DEFAULT '',
  reasoning      text        CHECK (reasoning IN ('off', 'low', 'medium', 'high')),
  builtin_tools  text[]      CHECK (builtin_tools <@ ARRAY['schedules']),
  tags           text[]      CHECK (cardinality(tags) <= 16),
  UNIQUE (id, user_id),
  FOREIGN KEY (project_id, user_id) REFERENCES projects (id, user_id) ON DELETE CASCADE,
  CONSTRAINT chats_model_owner CHECK (model_owner_id = user_id OR model_shared),
  CONSTRAINT chats_model_id_fkey
    FOREIGN KEY (model_id, model_owner_id, model_shared)
    REFERENCES models (id, user_id, shared) MATCH FULL
    ON DELETE SET NULL ON UPDATE CASCADE,
  FOREIGN KEY (schedule_id, user_id) REFERENCES schedules (id, user_id)
    ON DELETE SET NULL (schedule_id),
  FOREIGN KEY (forked_from_id, user_id) REFERENCES chats (id, user_id)
    ON DELETE SET NULL (forked_from_id)
);

CREATE INDEX chats_user_id_updated_at_idx ON chats (user_id, updated_at DESC);
CREATE INDEX chats_project_id_idx ON chats (project_id);
CREATE INDEX chats_model_id_idx ON chats (model_id);
CREATE INDEX chats_schedule_id_idx ON chats (schedule_id);
CREATE INDEX chats_forked_from_id_idx ON chats (forked_from_id);

-- The schedule's reference to the chat it was created in, now that `chats` exists.
ALTER TABLE schedules
  ADD CONSTRAINT schedules_source_chat_id_fkey
  FOREIGN KEY (source_chat_id, user_id) REFERENCES chats (id, user_id)
  ON DELETE SET NULL (source_chat_id);

-- Per-chat tool server overrides: `enabled` true adds a server, false removes a project server
-- in this chat.
CREATE TABLE chat_tool_servers (
  chat_id              uuid    NOT NULL,
  tool_server_id       uuid    NOT NULL,
  user_id              uuid    NOT NULL,
  tool_server_owner_id uuid    NOT NULL,
  enabled              boolean NOT NULL,
  tool_server_shared   boolean NOT NULL,
  PRIMARY KEY (chat_id, tool_server_id),
  FOREIGN KEY (chat_id, user_id) REFERENCES chats (id, user_id) ON DELETE CASCADE,
  CONSTRAINT chat_tool_servers_tool_server_owner
    CHECK (tool_server_owner_id = user_id OR tool_server_shared),
  CONSTRAINT chat_tool_servers_tool_server_id_fkey
    FOREIGN KEY (tool_server_id, tool_server_owner_id, tool_server_shared)
    REFERENCES tool_servers (id, user_id, shared) ON DELETE CASCADE ON UPDATE CASCADE
);

CREATE INDEX chat_tool_servers_tool_server_id_idx ON chat_tool_servers (tool_server_id);

-- "Approve for this chat" decisions, by server and original tool name (never by alias).
CREATE TABLE chat_tool_approvals (
  chat_id              uuid    NOT NULL,
  tool_server_id       uuid    NOT NULL,
  user_id              uuid    NOT NULL,
  tool_server_owner_id uuid    NOT NULL,
  tool_server_shared   boolean NOT NULL,
  tool_name            text    NOT NULL,
  PRIMARY KEY (chat_id, tool_server_id, tool_name),
  FOREIGN KEY (chat_id, user_id) REFERENCES chats (id, user_id) ON DELETE CASCADE,
  CONSTRAINT chat_tool_approvals_tool_server_owner
    CHECK (tool_server_owner_id = user_id OR tool_server_shared),
  CONSTRAINT chat_tool_approvals_tool_server_id_fkey
    FOREIGN KEY (tool_server_id, tool_server_owner_id, tool_server_shared)
    REFERENCES tool_servers (id, user_id, shared) ON DELETE CASCADE ON UPDATE CASCADE
);

CREATE INDEX chat_tool_approvals_tool_server_id_idx ON chat_tool_approvals (tool_server_id);

-- Messages, ordered by `seq`. `parts` is a `PartRecord` array, `provider_state` is
-- provider-opaque output (never sent to clients), and `text_content` joins the text parts for
-- search. `context_hash` is set on assistant messages only, and so is `details`, a
-- `DetailsRecord` of how the answer was served: the requested and served model, the API base,
-- the tags sent, Copilot's timings, the reported cost, and LiteLLM's allow-listed routing
-- headers.
CREATE TABLE messages (
  seq               bigint      GENERATED ALWAYS AS IDENTITY,
  created_at        timestamptz NOT NULL,
  updated_at        timestamptz NOT NULL,
  id                uuid        PRIMARY KEY,
  user_id           uuid        NOT NULL,
  chat_id           uuid        NOT NULL,
  model_id          uuid,
  model_owner_id    uuid,
  provider_id       uuid,
  provider_owner_id uuid,
  model_shared      boolean,
  provider_shared   boolean,
  role              text        NOT NULL CHECK (role IN ('user', 'assistant', 'tool')),
  status            text        NOT NULL CHECK (
    status IN ('streaming', 'complete', 'awaiting_approval', 'cancelled', 'error', 'refused')
  ),
  finish_reason     text        CHECK (
    finish_reason IN ('stop', 'tool_calls', 'length', 'refusal', 'error', 'other', 'tool_limit')
  ),
  context_hash      bytea       CHECK (octet_length(context_hash) = 32),
  parts             jsonb       NOT NULL,
  provider_state    jsonb,
  usage             jsonb,
  error             text,
  text_content      text        NOT NULL DEFAULT '',
  details           jsonb,
  CHECK (context_hash IS NULL OR role = 'assistant'),
  CHECK (details IS NULL OR role = 'assistant'),
  UNIQUE (id, user_id),
  FOREIGN KEY (chat_id, user_id) REFERENCES chats (id, user_id) ON DELETE CASCADE,
  CONSTRAINT messages_model_owner CHECK (model_owner_id = user_id OR model_shared),
  CONSTRAINT messages_provider_owner CHECK (provider_owner_id = user_id OR provider_shared),
  CONSTRAINT messages_model_id_fkey
    FOREIGN KEY (model_id, model_owner_id, model_shared)
    REFERENCES models (id, user_id, shared) MATCH FULL
    ON DELETE SET NULL ON UPDATE CASCADE,
  CONSTRAINT messages_provider_id_fkey
    FOREIGN KEY (provider_id, provider_owner_id, provider_shared)
    REFERENCES providers (id, user_id, shared) MATCH FULL
    ON DELETE SET NULL ON UPDATE CASCADE
);

CREATE INDEX messages_chat_id_seq_idx ON messages (chat_id, seq);
-- Open turns: unread approval flags per chat, and `recover` at startup.
CREATE INDEX messages_open_idx ON messages (chat_id, status)
  WHERE status IN ('streaming', 'awaiting_approval');
CREATE INDEX messages_text_content_idx ON messages
  USING gin (to_tsvector('simple', text_content));
CREATE INDEX messages_model_id_idx ON messages (model_id);
CREATE INDEX messages_provider_id_idx ON messages (provider_id);

-- Turn snapshots: what the model saw (system prompt, summary, tools, file preamble, window start,
-- reasoning level), keyed by chat and context hash, so continuations and replays use the
-- same context.
CREATE TABLE turn_contexts (
  created_at      timestamptz NOT NULL,
  chat_id         uuid        NOT NULL,
  user_id         uuid        NOT NULL,
  window_start_id uuid,
  reasoning       text        CHECK (reasoning IN ('off', 'low', 'medium', 'high')),
  hash            bytea       NOT NULL CHECK (octet_length(hash) = 32),
  system          text        NOT NULL,
  summary         text,
  tools           jsonb       NOT NULL,
  files           jsonb       NOT NULL,
  PRIMARY KEY (chat_id, hash),
  FOREIGN KEY (chat_id, user_id) REFERENCES chats (id, user_id) ON DELETE CASCADE
);

-- The rolling summary that stands in for a chat's messages up to `through_message_id` in
-- requests, with what the last compaction read, cost, and took. Deleting that message (an edit
-- or a regenerate before it) deletes the summary.
CREATE TABLE chat_summaries (
  source_tokens      bigint      NOT NULL CHECK (source_tokens >= 0),
  tokens             bigint      NOT NULL CHECK (tokens >= 0),
  input_tokens       bigint,
  output_tokens      bigint,
  duration_ms        bigint      NOT NULL CHECK (duration_ms >= 0),
  created_at         timestamptz NOT NULL,
  chat_id            uuid        PRIMARY KEY,
  user_id            uuid        NOT NULL,
  through_message_id uuid        NOT NULL,
  model              text        NOT NULL,
  summary            text        NOT NULL,
  FOREIGN KEY (chat_id, user_id) REFERENCES chats (id, user_id) ON DELETE CASCADE,
  FOREIGN KEY (through_message_id, user_id) REFERENCES messages (id, user_id) ON DELETE CASCADE
);

CREATE INDEX chat_summaries_through_message_id_idx ON chat_summaries (through_message_id);

CREATE TRIGGER chats_model_owner BEFORE INSERT OR UPDATE OF model_id ON chats
  FOR EACH ROW EXECUTE FUNCTION reference_owner(
    'model_id', 'model_owner_id', 'model_shared', 'models');
CREATE TRIGGER chat_tool_servers_owner BEFORE INSERT OR UPDATE OF tool_server_id ON chat_tool_servers
  FOR EACH ROW EXECUTE FUNCTION reference_owner(
    'tool_server_id', 'tool_server_owner_id', 'tool_server_shared', 'tool_servers');
CREATE TRIGGER chat_tool_approvals_owner BEFORE INSERT OR UPDATE OF tool_server_id ON chat_tool_approvals
  FOR EACH ROW EXECUTE FUNCTION reference_owner(
    'tool_server_id', 'tool_server_owner_id', 'tool_server_shared', 'tool_servers');
CREATE TRIGGER messages_model_owner BEFORE INSERT OR UPDATE OF model_id ON messages
  FOR EACH ROW EXECUTE FUNCTION reference_owner(
    'model_id', 'model_owner_id', 'model_shared', 'models');
CREATE TRIGGER messages_provider_owner BEFORE INSERT OR UPDATE OF provider_id ON messages
  FOR EACH ROW EXECUTE FUNCTION reference_owner(
    'provider_id', 'provider_owner_id', 'provider_shared', 'providers');
