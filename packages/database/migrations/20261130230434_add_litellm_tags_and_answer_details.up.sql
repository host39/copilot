-- add_litellm_tags_and_answer_details: LiteLLM tags on provider connections and chats, and the
-- details of how each assistant answer was served. Columns follow
-- .claude/rules/postgres-column-alignment.md (`ALTER TABLE ... ADD COLUMN` appends, and every new
-- column is variable-length, after the fixed-width ones).

-- A connection's default tags, sent as `x-litellm-tags` with every answer of a chat that names
-- none of its own. Existing connections send none.
ALTER TABLE providers
  ADD COLUMN tags text[] NOT NULL DEFAULT '{}' CHECK (cardinality(tags) <= 16);

-- A chat's tags: NULL uses the connection's, an empty array sends none.
ALTER TABLE chats
  ADD COLUMN tags text[] CHECK (cardinality(tags) <= 16);

-- A `DetailsRecord` on assistant messages: the requested and served model, the API base, the
-- tags sent, Copilot's timings, the reported cost, and LiteLLM's allow-listed routing headers.
-- Answers saved before this migration have none.
ALTER TABLE messages
  ADD COLUMN details jsonb CHECK (details IS NULL OR role = 'assistant');
