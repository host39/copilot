-- create_chats: the `chat` domain, chats with their tool overrides and approvals, messages, and
-- turn snapshots. Columns follow .claude/rules/postgres-column-alignment.md; references to tool
-- servers carry their owner as create_tool_servers describes.

-- A conversation with an assistant or an agent. `updated_at` moves with every
-- message write (not with settings changes) and orders the chat list. `tags` are the LiteLLM
-- tags its answers send: NULL uses the connection's, an empty array sends none. `forked_from_id`
-- is the chat a fork was copied from, and `caller_chat_id` the one that gave a specialist this
-- chat's task. The main thread of an assistant has the assistant's id and never closes. A closed
-- one (`closed_at`) is out of the lists until it is reopened. Of an ended one (`ended`) only the
-- notes are left, and this row for them: no query for chats finds it. `past_answers` and
-- `past_calls` hold the usage numbers of deleted messages by day, as `PastUsage` in the core.
CREATE TABLE chats (
  created_at     timestamptz NOT NULL,
  updated_at     timestamptz NOT NULL,
  last_read_at   timestamptz,
  closed_at      timestamptz CHECK (closed_at IS NULL OR id <> persona_id),
  id             uuid        PRIMARY KEY,
  user_id        uuid        NOT NULL REFERENCES auth.users (id) ON DELETE CASCADE,
  persona_id     uuid        NOT NULL,
  model_id       uuid        REFERENCES models (id) ON DELETE SET NULL,
  schedule_id    uuid,
  forked_from_id uuid,
  caller_chat_id uuid,
  pinned         boolean     NOT NULL DEFAULT false,
  voice_replies  boolean     NOT NULL DEFAULT false,
  ended          boolean     NOT NULL DEFAULT false CHECK (NOT ended OR closed_at IS NOT NULL),
  title          text        NOT NULL,
  instructions   text        NOT NULL DEFAULT '',
  reasoning      text        CHECK (reasoning IN ('off', 'low', 'medium', 'high')),
  builtin_tools  text[]      CHECK (builtin_tools <@ ARRAY['schedules', 'files']),
  tags           text[]      CHECK (cardinality(tags) <= 16),
  past_answers   jsonb       NOT NULL DEFAULT '[]' CHECK (jsonb_typeof(past_answers) = 'array'),
  past_calls     jsonb       NOT NULL DEFAULT '[]' CHECK (jsonb_typeof(past_calls) = 'array'),
  UNIQUE (id, user_id),
  FOREIGN KEY (persona_id, user_id) REFERENCES personas (id, user_id) ON DELETE CASCADE,
  FOREIGN KEY (schedule_id, user_id) REFERENCES schedules (id, user_id)
    ON DELETE SET NULL (schedule_id),
  FOREIGN KEY (forked_from_id, user_id) REFERENCES chats (id, user_id)
    ON DELETE SET NULL (forked_from_id),
  FOREIGN KEY (caller_chat_id, user_id) REFERENCES chats (id, user_id)
    ON DELETE SET NULL (caller_chat_id)
);

CREATE INDEX chats_user_id_updated_at_idx ON chats (user_id, updated_at DESC);
CREATE INDEX chats_persona_id_idx ON chats (persona_id);
CREATE INDEX chats_model_id_idx ON chats (model_id);
CREATE INDEX chats_schedule_id_idx ON chats (schedule_id);
CREATE INDEX chats_forked_from_id_idx ON chats (forked_from_id);
CREATE INDEX chats_caller_chat_id_idx ON chats (caller_chat_id);

-- The schedule's reference to the chat it was created in, now that `chats` exists.
ALTER TABLE schedules
  ADD CONSTRAINT schedules_source_chat_id_fkey
  FOREIGN KEY (source_chat_id, user_id) REFERENCES chats (id, user_id)
  ON DELETE SET NULL (source_chat_id);

-- Per-chat tool server overrides: `enabled` true adds a server, false removes a persona server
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
-- the tags and memories sent, Copilot's timings, the reported or estimated cost, and LiteLLM's allow-listed routing
-- headers.
CREATE TABLE messages (
  seq            bigint      GENERATED ALWAYS AS IDENTITY,
  created_at     timestamptz NOT NULL,
  updated_at     timestamptz NOT NULL,
  id             uuid        PRIMARY KEY,
  user_id        uuid        NOT NULL,
  chat_id        uuid        NOT NULL,
  model_id       uuid        REFERENCES models (id) ON DELETE SET NULL,
  provider_id    uuid        REFERENCES providers (id) ON DELETE SET NULL,
  role           text        NOT NULL CHECK (role IN ('user', 'assistant', 'tool')),
  status         text        NOT NULL CHECK (
    status IN ('streaming', 'complete', 'awaiting_approval', 'cancelled', 'error', 'refused')
  ),
  finish_reason  text        CHECK (
    finish_reason IN ('stop', 'tool_calls', 'length', 'refusal', 'error', 'other', 'tool_limit')
  ),
  context_hash   bytea       CHECK (octet_length(context_hash) = 32),
  parts          jsonb       NOT NULL,
  provider_state jsonb,
  usage          jsonb,
  error          text,
  text_content   text        NOT NULL DEFAULT '',
  details        jsonb,
  CHECK (context_hash IS NULL OR role = 'assistant'),
  CHECK (details IS NULL OR role = 'assistant'),
  UNIQUE (id, user_id),
  FOREIGN KEY (chat_id, user_id) REFERENCES chats (id, user_id) ON DELETE CASCADE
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
-- same context. `memories` are the ids of the memories in `system`, which may be deleted by now.
-- `id` names a snapshot in an encrypted account (docs/adr/013-encrypted-accounts.md).
CREATE TABLE turn_contexts (
  created_at      timestamptz NOT NULL,
  id              uuid        NOT NULL UNIQUE GENERATED ALWAYS AS (
    encode(substr(sha256(uuid_send(chat_id) || hash), 1, 16), 'hex')::uuid
  ) STORED,
  chat_id         uuid        NOT NULL,
  user_id         uuid        NOT NULL,
  window_start_id uuid,
  reasoning       text        CHECK (reasoning IN ('off', 'low', 'medium', 'high')),
  hash            bytea       NOT NULL CHECK (octet_length(hash) = 32),
  memories        uuid[]      NOT NULL DEFAULT '{}',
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

-- What mattered in the messages of a chat from `starts_at` to `ends_at`, written together with
-- its summary. It stays when old messages are removed. A `deleted` one waits, out of sight, for
-- the next summary, which leaves out what it says.
CREATE TABLE notes (
  starts_at    timestamptz NOT NULL,
  ends_at      timestamptz NOT NULL,
  created_at   timestamptz NOT NULL,
  corrected_at timestamptz,
  id           uuid        PRIMARY KEY,
  user_id      uuid        NOT NULL,
  chat_id      uuid        NOT NULL,
  deleted      boolean     NOT NULL DEFAULT false,
  content      text        NOT NULL,
  UNIQUE (id, user_id),
  CHECK (starts_at <= ends_at),
  FOREIGN KEY (chat_id, user_id) REFERENCES chats (id, user_id) ON DELETE CASCADE
);

CREATE INDEX notes_user_id_idx ON notes (user_id, id);
CREATE INDEX notes_chat_id_idx ON notes (chat_id);
CREATE INDEX notes_content_idx ON notes USING gin (to_tsvector('simple', content));

CREATE TRIGGER chat_tool_servers_owner BEFORE INSERT OR UPDATE OF tool_server_id ON chat_tool_servers
  FOR EACH ROW EXECUTE FUNCTION reference_owner(
    'tool_server_id', 'tool_server_owner_id', 'tool_server_shared', 'tool_servers');
CREATE TRIGGER chat_tool_approvals_owner BEFORE INSERT OR UPDATE OF tool_server_id ON chat_tool_approvals
  FOR EACH ROW EXECUTE FUNCTION reference_owner(
    'tool_server_id', 'tool_server_owner_id', 'tool_server_shared', 'tool_servers');
