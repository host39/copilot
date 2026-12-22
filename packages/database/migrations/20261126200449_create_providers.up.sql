-- create_providers: the `provider` domain, the connections of the providers file, their models and
-- LiteLLM deployments, and the grants of connections for selected users. Columns follow
-- .claude/rules/postgres-column-alignment.md.
--
-- Connections belong to the whole instance. The providers file (docs/SELF-HOSTING.md) defines
-- them, and these rows only give other tables something to name.

-- A connection of the providers file. `id` is derived from `key`, the file's id for it, so a
-- connection keeps its id over restarts and restores. Its address, key, and headers are never
-- stored. `in_use` is false once the file no longer names it: its models are then unavailable, and
-- what references them works again when it returns. `audience` is who may use it: everyone, or the
-- users granted one of its models (`model_grants`).
CREATE TABLE providers (
  created_at timestamptz NOT NULL,
  updated_at timestamptz NOT NULL,
  id         uuid        PRIMARY KEY,
  in_use     boolean     NOT NULL,
  key        text        NOT NULL UNIQUE,
  audience   text        NOT NULL CHECK (audience IN ('everyone', 'selected'))
);

-- Models a connection offers. One it no longer offers becomes unavailable, and is deleted when
-- nothing names it. `capabilities` is the detected `CapabilitiesRecord`; the providers file's
-- overrides are applied when a model is read.
CREATE TABLE models (
  created_at        timestamptz NOT NULL,
  updated_at        timestamptz NOT NULL,
  context_window    integer     CHECK (context_window >= 0),
  max_output_tokens integer     CHECK (max_output_tokens >= 0),
  id                uuid        PRIMARY KEY,
  provider_id       uuid        NOT NULL REFERENCES providers (id) ON DELETE CASCADE,
  available         boolean     NOT NULL,
  remote_id         text        NOT NULL,
  display_name      text        NOT NULL,
  capabilities      jsonb       NOT NULL,
  UNIQUE (provider_id, remote_id)
);

-- The deployments of a LiteLLM connection, as its proxy last listed them
-- (`GET {base}/model/info`), so an answer's `x-litellm-model-id` becomes the name of the model a
-- router sent the request to without asking the proxy each time. Rows are rewritten whenever
-- Copilot reads the list again.
CREATE TABLE provider_deployments (
  updated_at  timestamptz NOT NULL,
  provider_id uuid        NOT NULL REFERENCES providers (id) ON DELETE CASCADE,
  id          text        NOT NULL,
  name        text        NOT NULL,
  PRIMARY KEY (provider_id, id)
);

-- Who may use a connection with `selected` audience, model by model.
CREATE TABLE model_grants (
  created_at timestamptz NOT NULL,
  model_id   uuid        NOT NULL REFERENCES models (id) ON DELETE CASCADE,
  user_id    uuid        NOT NULL REFERENCES auth.users (id) ON DELETE CASCADE,
  PRIMARY KEY (model_id, user_id)
);

CREATE INDEX model_grants_user_id_idx ON model_grants (user_id);
