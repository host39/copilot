-- create_providers: the `provider` domain, connections, their models and LiteLLM deployments,
-- and the grants of shared connections. Columns follow .claude/rules/postgres-column-alignment.md.
--
-- Tenant isolation is database-enforced. Every owner-scoped table has `user_id`, and a
-- reference between owner-scoped rows is a composite foreign key on (id, user_id), so a row can
-- never point at another user's row. Administrators share connections and tool servers with
-- everyone or with selected users (docs/adr/005-copilot-architecture.md, Shared Connections and
-- Tool Servers). A shared item keeps its owner (`user_id`, the administrator whose rights it runs
-- on), and a reference to a connection's model, a connection, or a tool server carries the
-- referenced row's owner and whether it is shared: `<ref>_owner_id` and `<ref>_shared`, with a
-- foreign key on (<ref>_id, <ref>_owner_id, <ref>_shared) to (id, user_id, shared) and a `CHECK`
-- that the owner is the row's own user or the item is shared. A row can therefore name its own
-- items, or a shared item, and never another user's personal item.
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

-- A user's connection to a model provider. `api_key_sealed` is AES-256-GCM sealed and bound to
-- the row; `headers_sealed` is the sealed JSON object of custom header name to value (for
-- example the `CF-Access-Client-Id` of a gateway behind Cloudflare Access), bound the same way.
-- The readonly role never reads either. `api` is which OpenAI API an `openai` connection's
-- answers use: `chat_completions` (`POST {base}/chat/completions`) or `responses`
-- (`POST {base}/responses` with `store: false`); `anthropic` connections have none. `tags` are
-- the default LiteLLM tags, sent as `x-litellm-tags` with every answer of a chat that names
-- none of its own.
--
-- `audience` is who may use a shared connection: everyone, or the users granted one of its
-- models (`model_grants`). Only administrators share; `user_id` is the administrator whose
-- rights it runs on (network scope), and it stops serving other users while that account is not
-- an active administrator, until another administrator saves it and takes it over.
CREATE TABLE providers (
  created_at     timestamptz NOT NULL,
  updated_at     timestamptz NOT NULL,
  id             uuid        PRIMARY KEY,
  user_id        uuid        NOT NULL REFERENCES auth.users (id) ON DELETE CASCADE,
  enabled        boolean     NOT NULL DEFAULT true,
  shared         boolean     NOT NULL DEFAULT false,
  kind           text        NOT NULL CHECK (kind IN ('openai', 'anthropic')),
  preset         text        NOT NULL
    CHECK (preset IN ('openai', 'anthropic', 'gemini', 'openrouter', 'ollama', 'custom')),
  name           text        NOT NULL,
  base_url       text        NOT NULL,
  api_key_sealed bytea,
  api            text        CHECK (api IN ('chat_completions', 'responses')),
  headers_sealed bytea,
  tags           text[]      NOT NULL DEFAULT '{}' CHECK (cardinality(tags) <= 16),
  audience       text        CHECK (audience IN ('everyone', 'selected')),
  UNIQUE (id, user_id),
  UNIQUE (id, user_id, shared),
  CONSTRAINT providers_api_kind CHECK ((kind = 'openai') = (api IS NOT NULL)),
  CONSTRAINT providers_shared_audience CHECK (shared = (audience IS NOT NULL))
);

CREATE INDEX providers_user_id_idx ON providers (user_id);
CREATE INDEX providers_shared_idx ON providers (id) WHERE shared;

-- Models a refresh found. A refresh never deletes one: a model the provider no longer lists
-- becomes unavailable. `capabilities` is the detected `CapabilitiesRecord`; user overrides live
-- apart, so a refresh never touches them. A model is shared with its connection
-- (`ON UPDATE CASCADE` keeps both the same).
CREATE TABLE models (
  created_at           timestamptz NOT NULL,
  updated_at           timestamptz NOT NULL,
  context_window       integer     CHECK (context_window >= 0),
  max_output_tokens    integer     CHECK (max_output_tokens >= 0),
  id                   uuid        PRIMARY KEY,
  user_id              uuid        NOT NULL,
  provider_id          uuid        NOT NULL,
  enabled              boolean     NOT NULL DEFAULT false,
  available            boolean     NOT NULL DEFAULT true,
  shared               boolean     NOT NULL DEFAULT false,
  remote_id            text        NOT NULL,
  display_name         text        NOT NULL,
  capabilities         jsonb       NOT NULL,
  capability_overrides jsonb       NOT NULL DEFAULT '{}',
  UNIQUE (id, user_id),
  UNIQUE (id, user_id, shared),
  UNIQUE (provider_id, remote_id),
  FOREIGN KEY (provider_id, user_id, shared) REFERENCES providers (id, user_id, shared)
    ON DELETE CASCADE ON UPDATE CASCADE
);

CREATE INDEX models_user_id_idx ON models (user_id);
CREATE INDEX models_shared_idx ON models (provider_id) WHERE shared;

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

-- The deployments of a LiteLLM connection, as its proxy last listed them
-- (`GET {base}/model/info`), so an answer's `x-litellm-model-id` becomes the name of the model a
-- router sent the request to without asking the proxy each time. Rows are rewritten whenever
-- Copilot reads the list again.
CREATE TABLE provider_deployments (
  updated_at  timestamptz NOT NULL,
  provider_id uuid        NOT NULL,
  user_id     uuid        NOT NULL,
  id          text        NOT NULL,
  name        text        NOT NULL,
  PRIMARY KEY (provider_id, id),
  FOREIGN KEY (provider_id, user_id) REFERENCES providers (id, user_id)
    ON DELETE CASCADE ON UPDATE CASCADE
);

CREATE INDEX provider_deployments_user_id_idx ON provider_deployments (user_id);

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

CREATE TRIGGER model_grants_owner BEFORE INSERT OR UPDATE OF model_id ON model_grants
  FOR EACH ROW EXECUTE FUNCTION reference_owner(
    'model_id', 'model_owner_id', 'model_shared', 'models');
