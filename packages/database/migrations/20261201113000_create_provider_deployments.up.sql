-- create_provider_deployments: the deployments of a LiteLLM connection, as its proxy last listed
-- them (`GET {base}/model/info`), so an answer's `x-litellm-model-id` becomes the name of the
-- model a router sent the request to without asking the proxy each time. Rows are rewritten
-- whenever Copilot reads the list again. Columns follow .ai/rules/postgres-column-alignment.md;
-- the owner reference is composite like every other (see create_providers).
CREATE TABLE provider_deployments (
  updated_at  timestamptz NOT NULL,
  provider_id uuid        NOT NULL,
  user_id     uuid        NOT NULL,
  id          text        NOT NULL,
  name        text        NOT NULL,
  PRIMARY KEY (provider_id, id),
  FOREIGN KEY (provider_id, user_id) REFERENCES providers (id, user_id) ON DELETE CASCADE
);

CREATE INDEX provider_deployments_user_id_idx ON provider_deployments (user_id);
