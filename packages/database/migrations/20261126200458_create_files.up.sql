-- create_files: the `file` domain, persona files and chat attachments with their bytes.
-- Columns follow .claude/rules/postgres-column-alignment.md.

-- A file's metadata. It belongs to exactly one persona or one chat. `name` is for display
-- only, never a path. `page_count` is set for PDFs only. A document that was read has the size of
-- its text and the pages without any, or why it could not be read; both are empty until then.
-- `unscanned_pages` are those among them that no vision model was given yet, and `scan_requested`
-- says that the user asked for their text, however many there are.
CREATE TABLE files (
  created_at     timestamptz NOT NULL,
  size_bytes     bigint      NOT NULL CHECK (size_bytes >= 0),
  text_bytes     bigint      CHECK (text_bytes >= 0),
  token_estimate integer     NOT NULL CHECK (token_estimate >= 0),
  page_count     integer     CHECK (page_count >= 0),
  blank_pages    integer     CHECK (blank_pages >= 0),
  unscanned_pages integer    CHECK (unscanned_pages BETWEEN 0 AND blank_pages),
  id             uuid        PRIMARY KEY,
  user_id        uuid        NOT NULL,
  persona_id     uuid,
  chat_id        uuid,
  included       boolean     NOT NULL DEFAULT true,
  scan_requested boolean     NOT NULL DEFAULT false,
  name           text        NOT NULL,
  media_type     text        NOT NULL,
  read_failure   text        CHECK (read_failure IN ('damaged', 'encrypted', 'too_large', 'too_complex')),
  sha256         bytea       NOT NULL CHECK (octet_length(sha256) = 32),
  UNIQUE (id, user_id),
  CHECK (num_nulls(text_bytes, blank_pages, unscanned_pages) IN (0, 3)),
  CHECK (num_nonnulls(text_bytes, read_failure) <= 1),
  CHECK (num_nonnulls(persona_id, chat_id) = 1),
  FOREIGN KEY (persona_id, user_id) REFERENCES personas (id, user_id) ON DELETE CASCADE,
  FOREIGN KEY (chat_id, user_id) REFERENCES chats (id, user_id) ON DELETE CASCADE
);

CREATE INDEX files_user_id_idx ON files (user_id);
CREATE INDEX files_persona_id_idx ON files (persona_id);
CREATE INDEX files_chat_id_idx ON files (chat_id);
-- The documents nobody read yet.
CREATE INDEX files_unread_idx ON files (user_id, created_at, id)
  WHERE media_type IN (
    'application/pdf',
    'application/vnd.openxmlformats-officedocument.wordprocessingml.document'
  ) AND text_bytes IS NULL AND read_failure IS NULL;

-- The documents with pages a vision model could read.
CREATE INDEX files_unscanned_idx ON files (user_id, created_at, id) WHERE unscanned_pages > 0;

-- A fresh id binds each seal to one account and row. Inside the seal, the
-- file id, part and total length protect the placement of these 512 KiB chunks.
CREATE TABLE file_contents (
  part         integer NOT NULL CHECK (part >= 0),
  id           uuid    PRIMARY KEY,
  user_id      uuid    NOT NULL,
  file_id      uuid    NOT NULL,
  bytes_sealed bytea   NOT NULL CHECK (octet_length(bytes_sealed) BETWEEN 1 AND 525312),
  UNIQUE (file_id, part),
  FOREIGN KEY (file_id, user_id) REFERENCES files (id, user_id) ON DELETE CASCADE
);

ALTER TABLE file_contents ALTER COLUMN bytes_sealed SET STORAGE EXTERNAL;
