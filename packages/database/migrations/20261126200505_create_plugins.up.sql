-- create_plugins: the `plugin` domain. Every build has the tables; a build without the feature
-- never writes them. Columns follow .claude/rules/postgres-column-alignment.md.

-- Marketplaces and repositories a user added by link. `catalogs` is what the last refresh found
-- (`Catalog::to_json`), and `error` what was wrong with the link's own file.
CREATE TABLE plugin_sources (
  created_at timestamptz NOT NULL,
  updated_at timestamptz NOT NULL,
  id         uuid        PRIMARY KEY,
  user_id    uuid        NOT NULL REFERENCES auth.users (id) ON DELETE CASCADE,
  kind       text        NOT NULL CHECK (kind IN ('marketplace', 'repository')),
  url        text        NOT NULL,
  revision   text,
  name       text        NOT NULL,
  error      text,
  catalogs   jsonb       NOT NULL,
  UNIQUE NULLS NOT DISTINCT (user_id, kind, url, revision)
);

-- Installed plugins, each with a copy of the text the user reviewed. An MCP or WASM plugin goes
-- with the tool server it made. `module` is what the user reviewed of a WASM plugin, as JSON text
-- (`Module::to_json`): `jsonb` would change the text its digest names.
CREATE TABLE plugins (
  created_at           timestamptz NOT NULL,
  updated_at           timestamptz NOT NULL,
  id                   uuid        PRIMARY KEY,
  user_id              uuid        NOT NULL REFERENCES auth.users (id) ON DELETE CASCADE,
  tool_server_id       uuid,
  tool_server_owner_id uuid,
  tool_server_shared   boolean,
  enabled              boolean     NOT NULL,
  kind                 text        NOT NULL CHECK (kind IN ('skill', 'rule', 'workflow', 'mcp', 'wasm')),
  url                  text        NOT NULL,
  revision             text,
  key                  text        NOT NULL,
  name                 text        NOT NULL,
  description          text        NOT NULL,
  version              text,
  location             text        NOT NULL,
  content              text        NOT NULL,
  module               text,
  UNIQUE (id, user_id),
  UNIQUE NULLS NOT DISTINCT (user_id, url, revision, key),
  CONSTRAINT plugins_tool_server_id_check CHECK ((kind IN ('mcp', 'wasm')) = (tool_server_id IS NOT NULL)),
  CONSTRAINT plugins_module_check CHECK ((kind = 'wasm') = (module IS NOT NULL)),
  CONSTRAINT plugins_tool_server_owner
    CHECK (tool_server_owner_id = user_id OR tool_server_shared),
  CONSTRAINT plugins_tool_server_id_fkey
    FOREIGN KEY (tool_server_id, tool_server_owner_id, tool_server_shared)
    REFERENCES tool_servers (id, user_id, shared) ON DELETE CASCADE ON UPDATE CASCADE
);

CREATE TRIGGER plugins_tool_server_owner BEFORE INSERT OR UPDATE OF tool_server_id ON plugins
  FOR EACH ROW EXECUTE FUNCTION reference_owner(
    'tool_server_id', 'tool_server_owner_id', 'tool_server_shared', 'tool_servers');

CREATE INDEX plugins_tool_server_id_idx ON plugins (tool_server_id);

-- The file of a WASM plugin, which the user's devices fetch and check before they run it.
CREATE TABLE plugin_modules (
  plugin_id uuid  PRIMARY KEY,
  user_id   uuid  NOT NULL,
  file      bytea NOT NULL,
  FOREIGN KEY (plugin_id, user_id) REFERENCES plugins (id, user_id) ON DELETE CASCADE
);

-- What one persona chose for a plugin, in place of the plugin's own `enabled`.
CREATE TABLE persona_plugins (
  persona_id uuid    NOT NULL,
  plugin_id  uuid    NOT NULL,
  user_id    uuid    NOT NULL,
  enabled    boolean NOT NULL,
  PRIMARY KEY (persona_id, plugin_id),
  FOREIGN KEY (persona_id, user_id) REFERENCES personas (id, user_id) ON DELETE CASCADE,
  FOREIGN KEY (plugin_id, user_id) REFERENCES plugins (id, user_id) ON DELETE CASCADE
);

CREATE INDEX persona_plugins_plugin_id_idx ON persona_plugins (plugin_id);
