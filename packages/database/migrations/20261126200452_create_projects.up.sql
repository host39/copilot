-- create_projects: the `project` domain, projects and their tool servers. Columns follow
-- .claude/rules/postgres-column-alignment.md; references to models and tool servers carry their
-- owner as create_providers describes.

-- Reusable chat contexts. Deleting the default model clears the reference, never `user_id`.
CREATE TABLE projects (
  created_at             timestamptz NOT NULL,
  updated_at             timestamptz NOT NULL,
  id                     uuid        PRIMARY KEY,
  user_id                uuid        NOT NULL REFERENCES auth.users (id) ON DELETE CASCADE,
  default_model_id       uuid,
  default_model_owner_id uuid,
  pinned                 boolean     NOT NULL DEFAULT false,
  default_model_shared   boolean,
  name                   text        NOT NULL,
  icon                   text        NOT NULL DEFAULT '',
  instructions           text        NOT NULL DEFAULT '',
  reasoning              text        CHECK (reasoning IN ('off', 'low', 'medium', 'high')),
  builtin_tools          text[]      NOT NULL DEFAULT '{}'
    CHECK (builtin_tools <@ ARRAY['schedules']),
  UNIQUE (id, user_id),
  CONSTRAINT projects_default_model_owner
    CHECK (default_model_owner_id = user_id OR default_model_shared),
  CONSTRAINT projects_default_model_id_fkey
    FOREIGN KEY (default_model_id, default_model_owner_id, default_model_shared)
    REFERENCES models (id, user_id, shared) MATCH FULL
    ON DELETE SET NULL ON UPDATE CASCADE
);

CREATE INDEX projects_user_id_idx ON projects (user_id);
CREATE INDEX projects_default_model_id_idx ON projects (default_model_id);

-- The tool servers a project enables, saved with the project in one transaction.
CREATE TABLE project_tool_servers (
  project_id           uuid    NOT NULL,
  tool_server_id       uuid    NOT NULL,
  user_id              uuid    NOT NULL,
  tool_server_owner_id uuid    NOT NULL,
  tool_server_shared   boolean NOT NULL,
  PRIMARY KEY (project_id, tool_server_id),
  FOREIGN KEY (project_id, user_id) REFERENCES projects (id, user_id) ON DELETE CASCADE,
  CONSTRAINT project_tool_servers_tool_server_owner
    CHECK (tool_server_owner_id = user_id OR tool_server_shared),
  CONSTRAINT project_tool_servers_tool_server_id_fkey
    FOREIGN KEY (tool_server_id, tool_server_owner_id, tool_server_shared)
    REFERENCES tool_servers (id, user_id, shared) ON DELETE CASCADE ON UPDATE CASCADE
);

CREATE INDEX project_tool_servers_tool_server_id_idx ON project_tool_servers (tool_server_id);

CREATE TRIGGER projects_default_model_owner BEFORE INSERT OR UPDATE OF default_model_id ON projects
  FOR EACH ROW EXECUTE FUNCTION reference_owner(
    'default_model_id', 'default_model_owner_id', 'default_model_shared', 'models');
CREATE TRIGGER project_tool_servers_owner BEFORE INSERT OR UPDATE OF tool_server_id ON project_tool_servers
  FOR EACH ROW EXECUTE FUNCTION reference_owner(
    'tool_server_id', 'tool_server_owner_id', 'tool_server_shared', 'tool_servers');
