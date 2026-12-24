-- create_personas: the `persona` domain, assistants and agents and their tool servers. Columns follow
-- .claude/rules/postgres-column-alignment.md; references to tool servers carry their owner as
-- create_tool_servers describes.

-- Whom a user talks to. An assistant looks after an area and an agent does one narrow job. Only an
-- assistant can be `privileged`, and only the user makes it so. An agent with a parent is private to
-- that assistant and goes with it, so it never becomes one that others can reach. `purpose` is how a
-- model picks whom to ask. Deleting the default model clears the reference.
CREATE TABLE personas (
  created_at       timestamptz NOT NULL,
  updated_at       timestamptz NOT NULL,
  id               uuid        PRIMARY KEY,
  user_id          uuid        NOT NULL REFERENCES auth.users (id) ON DELETE CASCADE,
  default_model_id uuid        REFERENCES models (id) ON DELETE SET NULL,
  parent_id        uuid,
  pinned           boolean     NOT NULL DEFAULT false,
  privileged       boolean     NOT NULL DEFAULT false,
  kind             text        NOT NULL DEFAULT 'assistant' CHECK (kind IN ('assistant', 'agent')),
  name             text        NOT NULL,
  icon             text        NOT NULL DEFAULT '',
  purpose          text        NOT NULL DEFAULT '',
  instructions     text        NOT NULL DEFAULT '',
  reasoning        text        CHECK (reasoning IN ('off', 'low', 'medium', 'high')),
  builtin_tools    text[]      NOT NULL DEFAULT '{files}'
    CHECK (builtin_tools <@ ARRAY['schedules', 'files']),
  UNIQUE (id, user_id),
  CONSTRAINT personas_parent_id_check CHECK (parent_id IS NULL OR kind = 'agent'),
  CONSTRAINT personas_privileged_check CHECK (NOT privileged OR kind = 'assistant'),
  FOREIGN KEY (parent_id, user_id) REFERENCES personas (id, user_id) ON DELETE CASCADE
);

CREATE INDEX personas_user_id_idx ON personas (user_id);
CREATE INDEX personas_default_model_id_idx ON personas (default_model_id);
CREATE INDEX personas_parent_id_idx ON personas (parent_id);

-- The tool servers a persona enables, saved with the persona in one transaction.
CREATE TABLE persona_tool_servers (
  persona_id           uuid    NOT NULL,
  tool_server_id       uuid    NOT NULL,
  user_id              uuid    NOT NULL,
  tool_server_owner_id uuid    NOT NULL,
  tool_server_shared   boolean NOT NULL,
  PRIMARY KEY (persona_id, tool_server_id),
  FOREIGN KEY (persona_id, user_id) REFERENCES personas (id, user_id) ON DELETE CASCADE,
  CONSTRAINT persona_tool_servers_tool_server_owner
    CHECK (tool_server_owner_id = user_id OR tool_server_shared),
  CONSTRAINT persona_tool_servers_tool_server_id_fkey
    FOREIGN KEY (tool_server_id, tool_server_owner_id, tool_server_shared)
    REFERENCES tool_servers (id, user_id, shared) ON DELETE CASCADE ON UPDATE CASCADE
);

CREATE INDEX persona_tool_servers_tool_server_id_idx ON persona_tool_servers (tool_server_id);

CREATE TRIGGER persona_tool_servers_owner BEFORE INSERT OR UPDATE OF tool_server_id ON persona_tool_servers
  FOR EACH ROW EXECUTE FUNCTION reference_owner(
    'tool_server_id', 'tool_server_owner_id', 'tool_server_shared', 'tool_servers');
