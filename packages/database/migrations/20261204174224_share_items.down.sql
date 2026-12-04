-- share_items: revert. Shared items become their owners' personal items again: grants and
-- per-user tool server credentials are dropped, and other users' references to them are cleared
-- the way unsharing clears them (models and servers leave chats, projects, and schedules; answers
-- keep their text without the model or connection).

DROP TRIGGER projects_default_model_owner ON projects;
DROP TRIGGER schedules_model_owner ON schedules;
DROP TRIGGER chats_model_owner ON chats;
DROP TRIGGER messages_model_owner ON messages;
DROP TRIGGER messages_provider_owner ON messages;
DROP TRIGGER project_tool_servers_owner ON project_tool_servers;
DROP TRIGGER chat_tool_servers_owner ON chat_tool_servers;
DROP TRIGGER chat_tool_approvals_owner ON chat_tool_approvals;
DROP TRIGGER oauth_flows_owner ON oauth_flows;
DROP TRIGGER models_shared ON models;

DROP TABLE tool_server_credentials;
DROP TABLE tool_server_grants;
DROP TABLE model_grants;

UPDATE projects
   SET default_model_id = NULL, default_model_owner_id = NULL, default_model_shared = NULL
 WHERE default_model_owner_id <> user_id;
UPDATE schedules SET model_id = NULL, model_owner_id = NULL, model_shared = NULL
 WHERE model_owner_id <> user_id;
UPDATE chats SET model_id = NULL, model_owner_id = NULL, model_shared = NULL
 WHERE model_owner_id <> user_id;
UPDATE messages SET model_id = NULL, model_owner_id = NULL, model_shared = NULL
 WHERE model_owner_id <> user_id;
UPDATE messages
   SET provider_id = NULL, provider_owner_id = NULL, provider_shared = NULL
 WHERE provider_owner_id <> user_id;
DELETE FROM project_tool_servers WHERE tool_server_owner_id <> user_id;
DELETE FROM chat_tool_servers WHERE tool_server_owner_id <> user_id;
DELETE FROM chat_tool_approvals WHERE tool_server_owner_id <> user_id;
DELETE FROM oauth_flows WHERE tool_server_owner_id <> user_id;

ALTER TABLE oauth_flows
  DROP CONSTRAINT oauth_flows_user_id_fkey,
  DROP CONSTRAINT oauth_flows_tool_server_id_fkey,
  DROP CONSTRAINT oauth_flows_tool_server_owner,
  DROP CONSTRAINT oauth_flows_tool_server_id_user_id_key,
  DROP COLUMN tool_server_shared,
  DROP COLUMN tool_server_owner_id,
  ADD CONSTRAINT oauth_flows_tool_server_id_key UNIQUE (tool_server_id),
  ADD CONSTRAINT oauth_flows_tool_server_id_user_id_fkey
    FOREIGN KEY (tool_server_id, user_id) REFERENCES tool_servers (id, user_id) ON DELETE CASCADE;

ALTER TABLE chat_tool_approvals
  DROP CONSTRAINT chat_tool_approvals_tool_server_id_fkey,
  DROP CONSTRAINT chat_tool_approvals_tool_server_owner,
  DROP COLUMN tool_server_shared,
  DROP COLUMN tool_server_owner_id,
  ADD CONSTRAINT chat_tool_approvals_tool_server_id_user_id_fkey
    FOREIGN KEY (tool_server_id, user_id) REFERENCES tool_servers (id, user_id) ON DELETE CASCADE;

ALTER TABLE chat_tool_servers
  DROP CONSTRAINT chat_tool_servers_tool_server_id_fkey,
  DROP CONSTRAINT chat_tool_servers_tool_server_owner,
  DROP COLUMN tool_server_shared,
  DROP COLUMN tool_server_owner_id,
  ADD CONSTRAINT chat_tool_servers_tool_server_id_user_id_fkey
    FOREIGN KEY (tool_server_id, user_id) REFERENCES tool_servers (id, user_id) ON DELETE CASCADE;

ALTER TABLE project_tool_servers
  DROP CONSTRAINT project_tool_servers_tool_server_id_fkey,
  DROP CONSTRAINT project_tool_servers_tool_server_owner,
  DROP COLUMN tool_server_shared,
  DROP COLUMN tool_server_owner_id,
  ADD CONSTRAINT project_tool_servers_tool_server_id_user_id_fkey
    FOREIGN KEY (tool_server_id, user_id) REFERENCES tool_servers (id, user_id) ON DELETE CASCADE;

ALTER TABLE messages
  DROP CONSTRAINT messages_provider_id_fkey,
  DROP CONSTRAINT messages_model_id_fkey,
  DROP CONSTRAINT messages_provider_owner,
  DROP CONSTRAINT messages_model_owner,
  DROP COLUMN provider_shared,
  DROP COLUMN model_shared,
  DROP COLUMN provider_owner_id,
  DROP COLUMN model_owner_id,
  ADD CONSTRAINT messages_model_id_user_id_fkey
    FOREIGN KEY (model_id, user_id) REFERENCES models (id, user_id)
    ON DELETE SET NULL (model_id),
  ADD CONSTRAINT messages_provider_id_user_id_fkey
    FOREIGN KEY (provider_id, user_id) REFERENCES providers (id, user_id)
    ON DELETE SET NULL (provider_id);

ALTER TABLE chats
  DROP CONSTRAINT chats_model_id_fkey,
  DROP CONSTRAINT chats_model_owner,
  DROP COLUMN model_shared,
  DROP COLUMN model_owner_id,
  ADD CONSTRAINT chats_model_id_user_id_fkey
    FOREIGN KEY (model_id, user_id) REFERENCES models (id, user_id)
    ON DELETE SET NULL (model_id);

ALTER TABLE schedules
  DROP CONSTRAINT schedules_model_id_fkey,
  DROP CONSTRAINT schedules_model_owner,
  DROP COLUMN model_shared,
  DROP COLUMN model_owner_id,
  ADD CONSTRAINT schedules_model_id_user_id_fkey
    FOREIGN KEY (model_id, user_id) REFERENCES models (id, user_id)
    ON DELETE SET NULL (model_id);

ALTER TABLE projects
  DROP CONSTRAINT projects_default_model_id_fkey,
  DROP CONSTRAINT projects_default_model_owner,
  DROP COLUMN default_model_shared,
  DROP COLUMN default_model_owner_id,
  ADD CONSTRAINT projects_default_model_id_user_id_fkey
    FOREIGN KEY (default_model_id, user_id) REFERENCES models (id, user_id)
    ON DELETE SET NULL (default_model_id);

DROP INDEX tool_servers_shared_idx;
DROP INDEX providers_shared_idx;
DROP INDEX models_shared_idx;

ALTER TABLE tool_servers
  DROP CONSTRAINT tool_servers_id_user_id_shared_key,
  DROP CONSTRAINT tool_servers_shared_credentials,
  DROP CONSTRAINT tool_servers_shared_audience,
  DROP COLUMN credentials,
  DROP COLUMN audience,
  DROP COLUMN shared;

ALTER TABLE provider_deployments
  DROP CONSTRAINT provider_deployments_provider_id_user_id_fkey,
  ADD CONSTRAINT provider_deployments_provider_id_user_id_fkey
    FOREIGN KEY (provider_id, user_id) REFERENCES providers (id, user_id) ON DELETE CASCADE;

ALTER TABLE models
  DROP CONSTRAINT models_id_user_id_shared_key,
  DROP CONSTRAINT models_provider_id_user_id_shared_fkey,
  DROP COLUMN shared,
  ADD CONSTRAINT models_provider_id_user_id_fkey
    FOREIGN KEY (provider_id, user_id) REFERENCES providers (id, user_id) ON DELETE CASCADE;

ALTER TABLE providers
  DROP CONSTRAINT providers_id_user_id_shared_key,
  DROP CONSTRAINT providers_shared_audience,
  DROP COLUMN audience,
  DROP COLUMN shared;

DROP FUNCTION model_shared();
DROP FUNCTION reference_owner();
