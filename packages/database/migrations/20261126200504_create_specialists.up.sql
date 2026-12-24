-- create_specialists: the `specialist` domain. Every build has the table; a build without the
-- feature never writes it. Columns follow .claude/rules/postgres-column-alignment.md.

-- The projects with a role: the user's own assistants, and the agents and experts that other chats
-- hand work to. An expert with a parent is private to that agent,
-- and goes with it, so it never becomes one that everybody can reach.
CREATE TABLE specialists (
  created_at timestamptz NOT NULL,
  updated_at timestamptz NOT NULL,
  project_id uuid        PRIMARY KEY,
  user_id    uuid        NOT NULL,
  parent_id  uuid,
  tier       text        NOT NULL CHECK (tier IN ('assistant', 'agent', 'expert')),
  purpose    text        NOT NULL,
  UNIQUE (project_id, user_id),
  CONSTRAINT specialists_parent_id_check CHECK (parent_id IS NULL OR tier = 'expert'),
  FOREIGN KEY (project_id, user_id) REFERENCES projects (id, user_id) ON DELETE CASCADE,
  FOREIGN KEY (parent_id, user_id) REFERENCES specialists (project_id, user_id) ON DELETE CASCADE
);

CREATE INDEX specialists_user_id_idx ON specialists (user_id);
CREATE INDEX specialists_parent_id_idx ON specialists (parent_id);
