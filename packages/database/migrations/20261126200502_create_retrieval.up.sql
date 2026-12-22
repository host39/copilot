-- create_retrieval: the `retrieval` domain. Every build has the tables; a build without the
-- feature never writes them. Columns follow .claude/rules/postgres-column-alignment.md.

-- Which other chats a chat may read, once the user chose. Without a row a chat has its project's
-- choice, and without that it reads the chats of its project, or all of the user's outside one.
CREATE TABLE chat_access (
  chat_id uuid PRIMARY KEY,
  user_id uuid NOT NULL,
  mode    text NOT NULL CHECK (mode IN ('none', 'selected', 'project', 'account')),
  FOREIGN KEY (chat_id, user_id) REFERENCES chats (id, user_id) ON DELETE CASCADE
);

-- The chats a `selected` chat reads.
CREATE TABLE chat_access_chats (
  chat_id     uuid NOT NULL,
  readable_id uuid NOT NULL,
  user_id     uuid NOT NULL,
  PRIMARY KEY (chat_id, readable_id),
  FOREIGN KEY (chat_id, user_id) REFERENCES chats (id, user_id) ON DELETE CASCADE,
  FOREIGN KEY (readable_id, user_id) REFERENCES chats (id, user_id) ON DELETE CASCADE
);

CREATE INDEX chat_access_chats_readable_id_idx ON chat_access_chats (readable_id);

-- The choice for a project's chats, the same way.
CREATE TABLE project_access (
  project_id uuid PRIMARY KEY,
  user_id    uuid NOT NULL,
  mode       text NOT NULL CHECK (mode IN ('none', 'selected', 'project', 'account')),
  FOREIGN KEY (project_id, user_id) REFERENCES projects (id, user_id) ON DELETE CASCADE
);

CREATE TABLE project_access_chats (
  project_id  uuid NOT NULL,
  readable_id uuid NOT NULL,
  user_id     uuid NOT NULL,
  PRIMARY KEY (project_id, readable_id),
  FOREIGN KEY (project_id, user_id) REFERENCES projects (id, user_id) ON DELETE CASCADE,
  FOREIGN KEY (readable_id, user_id) REFERENCES chats (id, user_id) ON DELETE CASCADE
);

CREATE INDEX project_access_chats_readable_id_idx ON project_access_chats (readable_id);

-- The text of a document, one row for each page that has any. A Word file has no fixed pages:
-- each of its headings starts one.
CREATE TABLE document_pages (
  page    integer NOT NULL CHECK (page > 0),
  file_id uuid    NOT NULL REFERENCES files (id) ON DELETE CASCADE,
  scanned boolean NOT NULL DEFAULT false,
  content text    NOT NULL,
  PRIMARY KEY (file_id, page)
);

-- The text of scanned pages that came from an encrypted account (docs/adr/013-encrypted-accounts.md).
-- The next reading of the file uses it instead of asking a model again.
CREATE TABLE file_scans (
  page    integer NOT NULL CHECK (page > 0),
  file_id uuid    NOT NULL REFERENCES files (id) ON DELETE CASCADE,
  content text    NOT NULL,
  PRIMARY KEY (file_id, page)
);

-- Files a search can find, each cut into the pieces it finds. Files never change.
CREATE TABLE file_indexes (
  created_at timestamptz NOT NULL,
  file_id    uuid        PRIMARY KEY REFERENCES files (id) ON DELETE CASCADE
);

-- `page` is set for a piece of a PDF, which never crosses a page, and `heading` for one of a Word
-- file that stands under a heading.
CREATE TABLE file_chunks (
  part    integer NOT NULL CHECK (part > 0),
  page    integer CHECK (page > 0),
  file_id uuid    NOT NULL REFERENCES files (id) ON DELETE CASCADE,
  scanned boolean NOT NULL DEFAULT false,
  heading text,
  content text    NOT NULL,
  PRIMARY KEY (file_id, part)
);

CREATE INDEX file_chunks_content_idx ON file_chunks
  USING gin (to_tsvector('simple', content));
