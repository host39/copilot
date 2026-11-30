-- add_litellm_tags_and_answer_details: revert. Connections and chats lose their tags, and
-- answers their details.

ALTER TABLE messages DROP COLUMN details;

ALTER TABLE chats DROP COLUMN tags;

ALTER TABLE providers DROP COLUMN tags;
