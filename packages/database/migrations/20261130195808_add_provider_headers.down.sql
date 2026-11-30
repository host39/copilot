-- add_provider_headers: revert. Connections lose their custom headers.

ALTER TABLE providers DROP COLUMN headers_sealed;
