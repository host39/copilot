-- create_providers: revert everything the .up.sql file does.
DROP TABLE model_grants;
DROP TABLE provider_deployments;
DROP TABLE models;
DROP FUNCTION model_shared;
DROP TABLE providers;
DROP FUNCTION reference_owner;
