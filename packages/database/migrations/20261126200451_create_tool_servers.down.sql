-- create_tool_servers: revert everything the .up.sql file does.
DROP TABLE tool_server_credentials;
DROP TABLE tool_server_grants;
DROP TABLE oauth_flows;
DROP TABLE tool_servers;
DROP FUNCTION reference_owner;
