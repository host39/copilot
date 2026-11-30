-- add_provider_headers: custom headers a provider connection sends with every request
-- (docs/design/copilot.md, Providers and Models), for example the `CF-Access-Client-Id` and
-- `CF-Access-Client-Secret` of a gateway behind Cloudflare Access. `headers_sealed` is the
-- AES-256-GCM sealed JSON object of header name to value, bound to the row like
-- `api_key_sealed`; the readonly role never reads it. `ADD COLUMN` appends it after `api`, both
-- variable-length, so the row alignment holds.

ALTER TABLE providers ADD COLUMN headers_sealed bytea;
