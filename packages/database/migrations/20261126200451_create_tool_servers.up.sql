-- create_tool_servers: the `tool` domain, MCP servers, their sign-ins in progress, and the
-- grants and per-user credentials of shared servers (docs/adr/005-copilot-architecture.md, MCP
-- OAuth Sign-In and Built-In stdio Servers). Columns follow
-- .claude/rules/postgres-column-alignment.md.
--
-- Tenant isolation is database-enforced. Every owner-scoped table has `user_id`, and a
-- reference between owner-scoped rows is a composite foreign key on (id, user_id), so a row can
-- never point at another user's row. Administrators share tool servers with everyone or with
-- selected users (docs/adr/005-copilot-architecture.md, Shared Tool Servers). A shared server
-- keeps its owner (`user_id`, the administrator whose rights it runs on), and a reference to a
-- tool server carries its owner and whether it is shared: `<ref>_owner_id` and `<ref>_shared`,
-- with a foreign key on (<ref>_id, <ref>_owner_id, <ref>_shared) to (id, user_id, shared) and a
-- `CHECK` that the owner is the row's own user or the server is shared. A row can therefore name
-- its own servers, or a shared one, and never another user's personal server.
--
-- Every sealed bytea below is a complete RSAuth value under AUTH_ENCRYPTION_KEY, bound to its
-- account, column and primary key. This baseline requires a fresh database. Old tool credentials
-- and account display names cannot be opened in this format.
--
-- The `reference_owner` trigger fills the two columns before every write: the referenced row's
-- owner and `true` when it is shared, else the writing row's own user and `false`. Pointing at
-- another user's personal server so gives a key that does not exist (a foreign key violation),
-- whatever the statement wrote; the constraints, not the trigger, are what forbid it.
--
-- Changes cascade (`ON UPDATE CASCADE`): sharing marks every reference shared, and moving a
-- shared server to another administrator moves its owner in every reference. Unsharing would turn
-- other users' references into references to a personal server, which the constraints refuse, so
-- the repository clears them first, as a delete would (`ToolServerRepository::share`). Grants are
-- checked when a server is used, not when it is referenced: revoking one leaves the reference,
-- and the server behaves like a removed one for that user until it is granted again.

-- Fills `<ref>_owner_id` and `<ref>_shared` (TG_ARGV[1], TG_ARGV[2]) from the row of TG_ARGV[3]
-- that `<ref>_id` (TG_ARGV[0]) names. A null reference clears both. The triggers fire on writes
-- of `<ref>_id` only, which the cascades include.
CREATE FUNCTION reference_owner() RETURNS trigger
LANGUAGE plpgsql AS $$
DECLARE
  target uuid;
  owner uuid;
  shared boolean;
BEGIN
  EXECUTE format('SELECT ($1).%I', TG_ARGV[0]) INTO target USING NEW;
  IF target IS NOT NULL THEN
    EXECUTE format('SELECT user_id, shared FROM %I WHERE id = $1', TG_ARGV[3])
      INTO owner, shared
      USING target;
    IF shared IS NOT TRUE THEN
      owner := NEW.user_id;
      shared := false;
    END IF;
  END IF;
  NEW := jsonb_populate_record(NEW, jsonb_build_object(TG_ARGV[1], owner, TG_ARGV[2], shared));
  RETURN NEW;
END
$$;

-- A user's MCP server. `slug` is immutable (repositories never update it). `tools_cached` (the
-- last `tools/list` result with `ttlMs`) and `tools_fetched_at` are set together.
--
-- `transport` is set when a server is added and never changes. A Streamable HTTP server has a
-- `url`; a stdio server has none, and instead its program's absolute path (`command`), its
-- arguments (`args`, passed as they are, never through a shell), the sealed JSON object of the
-- only environment variables it gets (`env_sealed`, bound to this row), and its working directory
-- relative to `MCP_STDIO_DIR` (`cwd`). A stdio server takes no credentials (`auth_mode` `none`):
-- its program reads them from its environment. A device server is a program on its owner's own
-- computer: only the computer's name (`device`) is stored, never the program, and it is never
-- shared. A plugin server is the module of a plugin (`plugins`), which runs on its owner's
-- devices, and is never shared either.
--
-- How an HTTP server's requests authenticate (`auth_mode`): no credentials, the sealed JSON map
-- of the bearer token and custom headers (`headers_sealed`), or an OAuth sign-in.
-- `oauth_client_id` and `oauth_client_secret_sealed` are a pre-registered client the user
-- entered, and `oauth_client_issuer` the authorization server it belongs to: set by the client's
-- first sign-in and checked by every later one, so the client's secret never reaches another
-- token endpoint. `oauth_tokens_sealed` holds the sealed access and refresh tokens with what a
-- refresh needs (token endpoint, client, resource), bound to this row; `oauth_expires_at` and
-- `oauth_refreshable` let the settings show the sign-in's state without opening it. Headers
-- exist only in `headers` mode and the OAuth columns only in `oauth` mode. The readonly role
-- reads none of the sealed columns.
--
-- `audience` is who may use a shared server: everyone, or the users in `tool_server_grants`.
-- `credentials` is how a shared server's bearer token or headers are found: `per_user` (each
-- user enters their own in `tool_server_credentials`) or `shared` (the server's own
-- `headers_sealed`, sent for every user). OAuth sign-ins of a shared server are always per user,
-- so its own `oauth_tokens_sealed` stays empty, and so do its headers while they are per user.
CREATE TABLE tool_servers (
  created_at                 timestamptz NOT NULL,
  updated_at                 timestamptz NOT NULL,
  tools_fetched_at           timestamptz,
  oauth_expires_at           timestamptz,
  id                         uuid        PRIMARY KEY,
  user_id                    uuid        NOT NULL REFERENCES auth.users (id) ON DELETE CASCADE,
  enabled                    boolean     NOT NULL DEFAULT true,
  tools_review_required      boolean     NOT NULL DEFAULT false,
  oauth_refreshable          boolean     NOT NULL DEFAULT false,
  shared                     boolean     NOT NULL DEFAULT false,
  name                       text        NOT NULL,
  slug                       text        NOT NULL CHECK (slug ~ '^[a-z0-9]{1,12}$'),
  transport                  text        NOT NULL DEFAULT 'http'
    CHECK (transport IN ('http', 'stdio', 'device', 'plugin')),
  url                        text,
  command                    text,
  args                       text[],
  env_sealed                 bytea,
  cwd                        text,
  device                     text,
  approval                   text        NOT NULL DEFAULT 'ask' CHECK (approval IN ('ask', 'auto')),
  auth_mode                  text        NOT NULL DEFAULT 'none'
    CHECK (auth_mode IN ('none', 'headers', 'oauth')),
  headers_sealed             bytea,
  oauth_client_id            text,
  oauth_client_secret_sealed bytea,
  oauth_client_issuer        text,
  oauth_tokens_sealed        bytea,
  protocol_version           text,
  tool_modes                 jsonb       NOT NULL DEFAULT '{}',
  tools_cached               jsonb,
  audience                   text        CHECK (audience IN ('everyone', 'selected')),
  credentials                text        NOT NULL DEFAULT 'per_user'
    CHECK (credentials IN ('per_user', 'shared')),
  UNIQUE (id, user_id),
  UNIQUE (id, user_id, shared),
  UNIQUE (user_id, slug),
  CHECK ((tools_cached IS NULL) = (tools_fetched_at IS NULL)),
  CONSTRAINT tool_servers_transport_check_columns CHECK (
    (transport = 'http' AND url IS NOT NULL AND command IS NULL AND args IS NULL
      AND env_sealed IS NULL AND cwd IS NULL AND device IS NULL)
    OR (transport = 'stdio' AND url IS NULL AND command IS NOT NULL AND args IS NOT NULL
      AND cwd IS NOT NULL AND auth_mode = 'none' AND device IS NULL)
    OR (transport = 'device' AND device IS NOT NULL AND url IS NULL AND command IS NULL
      AND args IS NULL AND env_sealed IS NULL AND cwd IS NULL AND auth_mode = 'none'
      AND NOT shared)
    OR (transport = 'plugin' AND device IS NULL AND url IS NULL AND command IS NULL
      AND args IS NULL AND env_sealed IS NULL AND cwd IS NULL AND auth_mode = 'none'
      AND NOT shared)
  ),
  CONSTRAINT tool_servers_auth_mode_check_columns CHECK (
    (headers_sealed IS NULL OR auth_mode = 'headers')
    AND (auth_mode = 'oauth' OR (
      oauth_client_id IS NULL AND oauth_client_secret_sealed IS NULL
      AND oauth_tokens_sealed IS NULL
    ))
    AND (oauth_client_secret_sealed IS NULL OR oauth_client_id IS NOT NULL)
    AND (oauth_tokens_sealed IS NOT NULL OR (oauth_expires_at IS NULL AND NOT oauth_refreshable))
  ),
  CONSTRAINT tool_servers_oauth_client_issuer_check
    CHECK (oauth_client_issuer IS NULL OR oauth_client_id IS NOT NULL),
  CONSTRAINT tool_servers_shared_audience CHECK (shared = (audience IS NOT NULL)),
  CONSTRAINT tool_servers_shared_credentials CHECK (
    NOT shared OR (oauth_tokens_sealed IS NULL
      AND (credentials = 'shared' OR headers_sealed IS NULL))
  )
);

CREATE INDEX tool_servers_shared_idx ON tool_servers (id) WHERE shared;

-- A sign-in in progress, one per server and user (a shared OAuth server signs every user in
-- apart): started by `POST /api/tool-servers/{id}/oauth/start` and used up by the first
-- callback that names its `state`. Only the SHA-256 of the `state` is stored; `sealed` holds the
-- PKCE verifier, the issuer the callback must name, and the token request's other parts, bound
-- to this row. Rows past `expires_at` are deleted when the next sign-in starts. A flow whose
-- callback came back holds the exchanged tokens (sealed) until the server's owner confirms them
-- with the code the returning browser was shown: `confirm_hash` is that code's SHA-256,
-- `attempts` counts the tries. Waiting flows have neither. A user's sign-in to another user's
-- shared server goes with the user's account.
CREATE TABLE oauth_flows (
  created_at           timestamptz NOT NULL,
  expires_at           timestamptz NOT NULL,
  attempts             integer     NOT NULL DEFAULT 0 CHECK (attempts >= 0),
  id                   uuid        PRIMARY KEY,
  user_id              uuid        NOT NULL REFERENCES auth.users (id) ON DELETE CASCADE,
  tool_server_id       uuid        NOT NULL,
  tool_server_owner_id uuid        NOT NULL,
  tool_server_shared   boolean     NOT NULL,
  state_hash           bytea       NOT NULL UNIQUE CHECK (octet_length(state_hash) = 32),
  sealed               bytea       NOT NULL,
  confirm_hash         bytea
    CHECK (confirm_hash IS NULL OR octet_length(confirm_hash) = 32),
  UNIQUE (tool_server_id, user_id),
  CONSTRAINT oauth_flows_tool_server_owner
    CHECK (tool_server_owner_id = user_id OR tool_server_shared),
  CONSTRAINT oauth_flows_tool_server_id_fkey
    FOREIGN KEY (tool_server_id, tool_server_owner_id, tool_server_shared)
    REFERENCES tool_servers (id, user_id, shared) ON DELETE CASCADE ON UPDATE CASCADE
);

CREATE INDEX oauth_flows_expires_at_idx ON oauth_flows (expires_at);

-- Who may use a shared tool server with `selected` audience.
CREATE TABLE tool_server_grants (
  created_at           timestamptz NOT NULL,
  tool_server_id       uuid        NOT NULL,
  user_id              uuid        NOT NULL REFERENCES auth.users (id) ON DELETE CASCADE,
  tool_server_owner_id uuid        NOT NULL,
  tool_server_shared   boolean     NOT NULL,
  PRIMARY KEY (tool_server_id, user_id),
  CHECK (tool_server_shared),
  FOREIGN KEY (tool_server_id, tool_server_owner_id, tool_server_shared)
    REFERENCES tool_servers (id, user_id, shared) ON DELETE CASCADE ON UPDATE CASCADE
);

CREATE INDEX tool_server_grants_user_id_idx ON tool_server_grants (user_id);

-- A user's own credentials for a shared tool server: the bearer token and headers of a
-- `per_user` server, or the OAuth sign-in of any shared OAuth server. Sealed and bound to
-- (this table, the server, this user), so they open for nobody else; neither administrators nor
-- the readonly role ever read them. `oauth_expires_at` and `oauth_refreshable` let the settings
-- show the sign-in's state without opening it.
CREATE TABLE tool_server_credentials (
  created_at           timestamptz NOT NULL,
  updated_at           timestamptz NOT NULL,
  oauth_expires_at     timestamptz,
  tool_server_id       uuid        NOT NULL,
  user_id              uuid        NOT NULL REFERENCES auth.users (id) ON DELETE CASCADE,
  tool_server_owner_id uuid        NOT NULL,
  tool_server_shared   boolean     NOT NULL,
  oauth_refreshable    boolean     NOT NULL DEFAULT false,
  headers_sealed       bytea,
  oauth_tokens_sealed  bytea,
  PRIMARY KEY (tool_server_id, user_id),
  CHECK (tool_server_shared),
  CHECK (oauth_tokens_sealed IS NOT NULL OR (oauth_expires_at IS NULL AND NOT oauth_refreshable)),
  FOREIGN KEY (tool_server_id, tool_server_owner_id, tool_server_shared)
    REFERENCES tool_servers (id, user_id, shared) ON DELETE CASCADE ON UPDATE CASCADE
);

CREATE INDEX tool_server_credentials_user_id_idx ON tool_server_credentials (user_id);

CREATE TRIGGER oauth_flows_owner BEFORE INSERT OR UPDATE OF tool_server_id ON oauth_flows
  FOR EACH ROW EXECUTE FUNCTION reference_owner(
    'tool_server_id', 'tool_server_owner_id', 'tool_server_shared', 'tool_servers');
CREATE TRIGGER tool_server_grants_owner BEFORE INSERT OR UPDATE OF tool_server_id ON tool_server_grants
  FOR EACH ROW EXECUTE FUNCTION reference_owner(
    'tool_server_id', 'tool_server_owner_id', 'tool_server_shared', 'tool_servers');
CREATE TRIGGER tool_server_credentials_owner BEFORE INSERT OR UPDATE OF tool_server_id ON tool_server_credentials
  FOR EACH ROW EXECUTE FUNCTION reference_owner(
    'tool_server_id', 'tool_server_owner_id', 'tool_server_shared', 'tool_servers');
