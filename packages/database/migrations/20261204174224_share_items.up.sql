-- share_items: administrators share provider connections and tool servers with everyone or with
-- selected users (issue #12, docs/adr/005-copilot-architecture.md, Shared Connections and Tool
-- Servers). Columns follow .claude/rules/postgres-column-alignment.md: new tables are sorted,
-- and `ALTER TABLE ... ADD COLUMN` appends.
--
-- Tenant isolation stays database-enforced. Until now every reference between owner-scoped rows
-- was a composite key on (id, user_id), so a row could only name its owner's rows. A shared item
-- keeps its owner (`user_id`, the administrator whose rights it runs on), and a reference to a
-- connection's model, a connection, or a tool server now carries the referenced row's owner and
-- whether it is shared: `<ref>_owner_id` and `<ref>_shared`, with a foreign key on
-- (<ref>_id, <ref>_owner_id, <ref>_shared) to (id, user_id, shared) and a `CHECK` that the owner
-- is the row's own user or the item is shared. A row can therefore name its own items, or a
-- shared item, and never another user's personal item.
--
-- The `reference_owner` trigger fills the two columns before every write: the referenced row's
-- owner and `true` when it is shared, else the writing row's own user and `false`. Pointing at
-- another user's personal item so gives a key that does not exist (a foreign key violation),
-- whatever the statement wrote; the constraints, not the trigger, are what forbid it.
--
-- Changes cascade (`ON UPDATE CASCADE`): sharing marks every reference shared, and moving a
-- shared item to another administrator moves its owner in every reference (and in its models
-- and deployments). Unsharing would turn other users' references into references to a personal
-- item, which the constraints refuse, so the repository clears them first, as a delete would
-- (`ProviderRepository::share`, `ToolServerRepository::share`). Grants are checked when an item
-- is used, not when it is referenced: revoking one leaves the reference, and the item behaves
-- like a turned-off model or a removed tool server for that user until it is granted again.

-- Fills `<ref>_owner_id` and `<ref>_shared` (TG_ARGV[1], TG_ARGV[2]) from the row of TG_ARGV[3]
-- that `<ref>_id` (TG_ARGV[0]) names. A null reference clears both. The triggers fire on writes
-- of `<ref>_id` only, which the cascades below include.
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

-- Connections. `audience` is who may use a shared connection: everyone, or the users granted
-- one of its models (`model_grants`). Only administrators share; `user_id` is the administrator
-- whose rights it runs on (network scope), and it stops serving other users while that account
-- is not an active administrator, until another administrator saves it and takes it over.
ALTER TABLE providers
  ADD COLUMN shared boolean NOT NULL DEFAULT false,
  ADD COLUMN audience text CHECK (audience IN ('everyone', 'selected')),
  ADD CONSTRAINT providers_shared_audience CHECK (shared = (audience IS NOT NULL)),
  ADD CONSTRAINT providers_id_user_id_shared_key UNIQUE (id, user_id, shared);

-- A model is shared with its connection (`ON UPDATE CASCADE` keeps both the same).
ALTER TABLE models
  ADD COLUMN shared boolean NOT NULL DEFAULT false,
  DROP CONSTRAINT models_provider_id_user_id_fkey,
  ADD CONSTRAINT models_provider_id_user_id_shared_fkey
    FOREIGN KEY (provider_id, user_id, shared) REFERENCES providers (id, user_id, shared)
    ON DELETE CASCADE ON UPDATE CASCADE,
  ADD CONSTRAINT models_id_user_id_shared_key UNIQUE (id, user_id, shared);

-- A new model of a shared connection is shared too.
CREATE FUNCTION model_shared() RETURNS trigger
LANGUAGE plpgsql AS $$
BEGIN
  NEW.shared := coalesce(
    (SELECT p.shared FROM providers p WHERE p.id = NEW.provider_id AND p.user_id = NEW.user_id),
    false
  );
  RETURN NEW;
END
$$;

CREATE TRIGGER models_shared BEFORE INSERT ON models
  FOR EACH ROW EXECUTE FUNCTION model_shared();

ALTER TABLE provider_deployments
  DROP CONSTRAINT provider_deployments_provider_id_user_id_fkey,
  ADD CONSTRAINT provider_deployments_provider_id_user_id_fkey
    FOREIGN KEY (provider_id, user_id) REFERENCES providers (id, user_id)
    ON DELETE CASCADE ON UPDATE CASCADE;

-- Tool servers. `credentials` is how a shared server's bearer token or headers are found:
-- `per_user` (each user enters their own in `tool_server_credentials`) or `shared` (the
-- server's own `headers_sealed`, sent for every user). OAuth sign-ins of a shared server are
-- always per user, so its own `oauth_tokens_sealed` stays empty, and so do its headers while
-- they are per user.
ALTER TABLE tool_servers
  ADD COLUMN shared boolean NOT NULL DEFAULT false,
  ADD COLUMN audience text CHECK (audience IN ('everyone', 'selected')),
  ADD COLUMN credentials text NOT NULL DEFAULT 'per_user'
    CHECK (credentials IN ('per_user', 'shared')),
  ADD CONSTRAINT tool_servers_shared_audience CHECK (shared = (audience IS NOT NULL)),
  ADD CONSTRAINT tool_servers_shared_credentials CHECK (
    NOT shared OR (oauth_tokens_sealed IS NULL
      AND (credentials = 'shared' OR headers_sealed IS NULL))
  ),
  ADD CONSTRAINT tool_servers_id_user_id_shared_key UNIQUE (id, user_id, shared);

-- The references to models (projects, schedules, chats, and messages) and to tool servers
-- (projects' and chats' servers, approvals, and sign-ins in progress, which are now one per
-- server and user: a shared OAuth server signs every user in apart). Every existing reference
-- names its owner's own item.
ALTER TABLE projects
  ADD COLUMN default_model_owner_id uuid,
  ADD COLUMN default_model_shared boolean;
ALTER TABLE schedules ADD COLUMN model_owner_id uuid, ADD COLUMN model_shared boolean;
ALTER TABLE chats ADD COLUMN model_owner_id uuid, ADD COLUMN model_shared boolean;
ALTER TABLE messages
  ADD COLUMN model_owner_id uuid,
  ADD COLUMN provider_owner_id uuid,
  ADD COLUMN model_shared boolean,
  ADD COLUMN provider_shared boolean;
ALTER TABLE project_tool_servers
  ADD COLUMN tool_server_owner_id uuid,
  ADD COLUMN tool_server_shared boolean;
ALTER TABLE chat_tool_servers
  ADD COLUMN tool_server_owner_id uuid,
  ADD COLUMN tool_server_shared boolean;
ALTER TABLE chat_tool_approvals
  ADD COLUMN tool_server_owner_id uuid,
  ADD COLUMN tool_server_shared boolean;
ALTER TABLE oauth_flows
  ADD COLUMN tool_server_owner_id uuid,
  ADD COLUMN tool_server_shared boolean;

UPDATE projects SET default_model_owner_id = user_id, default_model_shared = false
 WHERE default_model_id IS NOT NULL;
UPDATE schedules SET model_owner_id = user_id, model_shared = false WHERE model_id IS NOT NULL;
UPDATE chats SET model_owner_id = user_id, model_shared = false WHERE model_id IS NOT NULL;
UPDATE messages SET model_owner_id = user_id, model_shared = false WHERE model_id IS NOT NULL;
UPDATE messages SET provider_owner_id = user_id, provider_shared = false
 WHERE provider_id IS NOT NULL;
UPDATE project_tool_servers SET tool_server_owner_id = user_id, tool_server_shared = false;
UPDATE chat_tool_servers SET tool_server_owner_id = user_id, tool_server_shared = false;
UPDATE chat_tool_approvals SET tool_server_owner_id = user_id, tool_server_shared = false;
UPDATE oauth_flows SET tool_server_owner_id = user_id, tool_server_shared = false;

ALTER TABLE projects
  DROP CONSTRAINT projects_default_model_id_user_id_fkey,
  ADD CONSTRAINT projects_default_model_owner
    CHECK (default_model_owner_id = user_id OR default_model_shared),
  ADD CONSTRAINT projects_default_model_id_fkey
    FOREIGN KEY (default_model_id, default_model_owner_id, default_model_shared)
    REFERENCES models (id, user_id, shared) MATCH FULL
    ON DELETE SET NULL ON UPDATE CASCADE;

ALTER TABLE schedules
  DROP CONSTRAINT schedules_model_id_user_id_fkey,
  ADD CONSTRAINT schedules_model_owner CHECK (model_owner_id = user_id OR model_shared),
  ADD CONSTRAINT schedules_model_id_fkey
    FOREIGN KEY (model_id, model_owner_id, model_shared)
    REFERENCES models (id, user_id, shared) MATCH FULL
    ON DELETE SET NULL ON UPDATE CASCADE;

ALTER TABLE chats
  DROP CONSTRAINT chats_model_id_user_id_fkey,
  ADD CONSTRAINT chats_model_owner CHECK (model_owner_id = user_id OR model_shared),
  ADD CONSTRAINT chats_model_id_fkey
    FOREIGN KEY (model_id, model_owner_id, model_shared)
    REFERENCES models (id, user_id, shared) MATCH FULL
    ON DELETE SET NULL ON UPDATE CASCADE;

ALTER TABLE messages
  DROP CONSTRAINT messages_model_id_user_id_fkey,
  DROP CONSTRAINT messages_provider_id_user_id_fkey,
  ADD CONSTRAINT messages_model_owner CHECK (model_owner_id = user_id OR model_shared),
  ADD CONSTRAINT messages_provider_owner CHECK (provider_owner_id = user_id OR provider_shared),
  ADD CONSTRAINT messages_model_id_fkey
    FOREIGN KEY (model_id, model_owner_id, model_shared)
    REFERENCES models (id, user_id, shared) MATCH FULL
    ON DELETE SET NULL ON UPDATE CASCADE,
  ADD CONSTRAINT messages_provider_id_fkey
    FOREIGN KEY (provider_id, provider_owner_id, provider_shared)
    REFERENCES providers (id, user_id, shared) MATCH FULL
    ON DELETE SET NULL ON UPDATE CASCADE;

ALTER TABLE project_tool_servers
  ALTER COLUMN tool_server_owner_id SET NOT NULL,
  ALTER COLUMN tool_server_shared SET NOT NULL,
  DROP CONSTRAINT project_tool_servers_tool_server_id_user_id_fkey,
  ADD CONSTRAINT project_tool_servers_tool_server_owner
    CHECK (tool_server_owner_id = user_id OR tool_server_shared),
  ADD CONSTRAINT project_tool_servers_tool_server_id_fkey
    FOREIGN KEY (tool_server_id, tool_server_owner_id, tool_server_shared)
    REFERENCES tool_servers (id, user_id, shared) ON DELETE CASCADE ON UPDATE CASCADE;

ALTER TABLE chat_tool_servers
  ALTER COLUMN tool_server_owner_id SET NOT NULL,
  ALTER COLUMN tool_server_shared SET NOT NULL,
  DROP CONSTRAINT chat_tool_servers_tool_server_id_user_id_fkey,
  ADD CONSTRAINT chat_tool_servers_tool_server_owner
    CHECK (tool_server_owner_id = user_id OR tool_server_shared),
  ADD CONSTRAINT chat_tool_servers_tool_server_id_fkey
    FOREIGN KEY (tool_server_id, tool_server_owner_id, tool_server_shared)
    REFERENCES tool_servers (id, user_id, shared) ON DELETE CASCADE ON UPDATE CASCADE;

ALTER TABLE chat_tool_approvals
  ALTER COLUMN tool_server_owner_id SET NOT NULL,
  ALTER COLUMN tool_server_shared SET NOT NULL,
  DROP CONSTRAINT chat_tool_approvals_tool_server_id_user_id_fkey,
  ADD CONSTRAINT chat_tool_approvals_tool_server_owner
    CHECK (tool_server_owner_id = user_id OR tool_server_shared),
  ADD CONSTRAINT chat_tool_approvals_tool_server_id_fkey
    FOREIGN KEY (tool_server_id, tool_server_owner_id, tool_server_shared)
    REFERENCES tool_servers (id, user_id, shared) ON DELETE CASCADE ON UPDATE CASCADE;

ALTER TABLE oauth_flows
  ALTER COLUMN tool_server_owner_id SET NOT NULL,
  ALTER COLUMN tool_server_shared SET NOT NULL,
  DROP CONSTRAINT oauth_flows_tool_server_id_user_id_fkey,
  DROP CONSTRAINT oauth_flows_tool_server_id_key,
  ADD CONSTRAINT oauth_flows_tool_server_id_user_id_key UNIQUE (tool_server_id, user_id),
  -- A user's sign-in to another user's shared server goes with the user's account.
  ADD CONSTRAINT oauth_flows_user_id_fkey
    FOREIGN KEY (user_id) REFERENCES auth.users (id) ON DELETE CASCADE,
  ADD CONSTRAINT oauth_flows_tool_server_owner
    CHECK (tool_server_owner_id = user_id OR tool_server_shared),
  ADD CONSTRAINT oauth_flows_tool_server_id_fkey
    FOREIGN KEY (tool_server_id, tool_server_owner_id, tool_server_shared)
    REFERENCES tool_servers (id, user_id, shared) ON DELETE CASCADE ON UPDATE CASCADE;

-- Who may use a shared connection with `selected` audience, model by model. A grant names a
-- shared model only (`CHECK`); unsharing deletes the grants first.
CREATE TABLE model_grants (
  created_at     timestamptz NOT NULL,
  model_id       uuid        NOT NULL,
  user_id        uuid        NOT NULL REFERENCES auth.users (id) ON DELETE CASCADE,
  model_owner_id uuid        NOT NULL,
  model_shared   boolean     NOT NULL,
  PRIMARY KEY (model_id, user_id),
  CHECK (model_shared),
  FOREIGN KEY (model_id, model_owner_id, model_shared) REFERENCES models (id, user_id, shared)
    ON DELETE CASCADE ON UPDATE CASCADE
);

CREATE INDEX model_grants_user_id_idx ON model_grants (user_id);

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

CREATE TRIGGER projects_default_model_owner BEFORE INSERT OR UPDATE OF default_model_id ON projects
  FOR EACH ROW EXECUTE FUNCTION reference_owner(
    'default_model_id', 'default_model_owner_id', 'default_model_shared', 'models');
CREATE TRIGGER schedules_model_owner BEFORE INSERT OR UPDATE OF model_id ON schedules
  FOR EACH ROW EXECUTE FUNCTION reference_owner(
    'model_id', 'model_owner_id', 'model_shared', 'models');
CREATE TRIGGER chats_model_owner BEFORE INSERT OR UPDATE OF model_id ON chats
  FOR EACH ROW EXECUTE FUNCTION reference_owner(
    'model_id', 'model_owner_id', 'model_shared', 'models');
CREATE TRIGGER messages_model_owner BEFORE INSERT OR UPDATE OF model_id ON messages
  FOR EACH ROW EXECUTE FUNCTION reference_owner(
    'model_id', 'model_owner_id', 'model_shared', 'models');
CREATE TRIGGER messages_provider_owner BEFORE INSERT OR UPDATE OF provider_id ON messages
  FOR EACH ROW EXECUTE FUNCTION reference_owner(
    'provider_id', 'provider_owner_id', 'provider_shared', 'providers');
CREATE TRIGGER project_tool_servers_owner BEFORE INSERT OR UPDATE OF tool_server_id ON project_tool_servers
  FOR EACH ROW EXECUTE FUNCTION reference_owner(
    'tool_server_id', 'tool_server_owner_id', 'tool_server_shared', 'tool_servers');
CREATE TRIGGER chat_tool_servers_owner BEFORE INSERT OR UPDATE OF tool_server_id ON chat_tool_servers
  FOR EACH ROW EXECUTE FUNCTION reference_owner(
    'tool_server_id', 'tool_server_owner_id', 'tool_server_shared', 'tool_servers');
CREATE TRIGGER chat_tool_approvals_owner BEFORE INSERT OR UPDATE OF tool_server_id ON chat_tool_approvals
  FOR EACH ROW EXECUTE FUNCTION reference_owner(
    'tool_server_id', 'tool_server_owner_id', 'tool_server_shared', 'tool_servers');
CREATE TRIGGER oauth_flows_owner BEFORE INSERT OR UPDATE OF tool_server_id ON oauth_flows
  FOR EACH ROW EXECUTE FUNCTION reference_owner(
    'tool_server_id', 'tool_server_owner_id', 'tool_server_shared', 'tool_servers');
CREATE TRIGGER model_grants_owner BEFORE INSERT OR UPDATE OF model_id ON model_grants
  FOR EACH ROW EXECUTE FUNCTION reference_owner(
    'model_id', 'model_owner_id', 'model_shared', 'models');
CREATE TRIGGER tool_server_grants_owner BEFORE INSERT OR UPDATE OF tool_server_id ON tool_server_grants
  FOR EACH ROW EXECUTE FUNCTION reference_owner(
    'tool_server_id', 'tool_server_owner_id', 'tool_server_shared', 'tool_servers');
CREATE TRIGGER tool_server_credentials_owner BEFORE INSERT OR UPDATE OF tool_server_id ON tool_server_credentials
  FOR EACH ROW EXECUTE FUNCTION reference_owner(
    'tool_server_id', 'tool_server_owner_id', 'tool_server_shared', 'tool_servers');

CREATE INDEX models_shared_idx ON models (provider_id) WHERE shared;
CREATE INDEX providers_shared_idx ON providers (id) WHERE shared;
CREATE INDEX tool_servers_shared_idx ON tool_servers (id) WHERE shared;
