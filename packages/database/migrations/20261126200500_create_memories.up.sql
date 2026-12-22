-- create_memories: the `memory` domain. Every build has the tables; a build without the feature
-- never writes them. Columns follow .claude/rules/postgres-column-alignment.md.

-- Facts Copilot keeps for a user, for every chat (`project_id` NULL) or for one project's
-- chats. A model's proposal is not `accepted` until the user takes it over. `chat_id` is the
-- chat it was proposed in.
CREATE TABLE memories (
  created_at timestamptz NOT NULL,
  updated_at timestamptz NOT NULL,
  id         uuid        PRIMARY KEY,
  user_id    uuid        NOT NULL REFERENCES auth.users (id) ON DELETE CASCADE,
  project_id uuid,
  chat_id    uuid,
  accepted   boolean     NOT NULL,
  enabled    boolean     NOT NULL,
  source     text        NOT NULL CHECK (source IN ('user', 'model')),
  content    text        NOT NULL,
  UNIQUE (id, user_id),
  FOREIGN KEY (project_id, user_id) REFERENCES projects (id, user_id) ON DELETE CASCADE,
  FOREIGN KEY (chat_id, user_id) REFERENCES chats (id, user_id) ON DELETE SET NULL (chat_id)
);

CREATE INDEX memories_user_id_idx ON memories (user_id, project_id);
CREATE INDEX memories_project_id_idx ON memories (project_id);
CREATE INDEX memories_chat_id_idx ON memories (chat_id);

-- Memories the user turned off for one chat.
CREATE TABLE chat_memories_off (
  chat_id   uuid NOT NULL,
  memory_id uuid NOT NULL,
  user_id   uuid NOT NULL,
  PRIMARY KEY (chat_id, memory_id),
  FOREIGN KEY (chat_id, user_id) REFERENCES chats (id, user_id) ON DELETE CASCADE,
  FOREIGN KEY (memory_id, user_id) REFERENCES memories (id, user_id) ON DELETE CASCADE
);

CREATE INDEX chat_memories_off_memory_id_idx ON chat_memories_off (memory_id);
