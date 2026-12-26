-- create_vectors: what an embedding model gave for the pieces of files and for notes. `migrate` applies this
-- folder only with FEATURE_RAG on and a Postgres that has pgvector.

CREATE EXTENSION IF NOT EXISTS vector;

-- The model in use, named by its id, size, and prefixes. Without a row nothing is sent to it.
CREATE TABLE vectors.models (
  confirmed_at timestamptz NOT NULL,
  id           uuid        PRIMARY KEY
);

-- Files whose pieces all have their vector. More pieces make a new index, which ends this.
CREATE TABLE vectors.files (
  file_id  uuid PRIMARY KEY REFERENCES public.file_indexes (file_id) ON DELETE CASCADE,
  model_id uuid NOT NULL REFERENCES vectors.models (id) ON DELETE CASCADE
);

-- A refused piece has no embedding. Otherwise the server seals up to 16,000
-- half-precision values. The size bound includes room for the seal and keeps
-- each page of 64 embeddings within 2 MiB. Each row has its own sealing context.
CREATE TABLE vectors.chunks (
  part             integer NOT NULL,
  id               uuid    PRIMARY KEY,
  user_id          uuid    NOT NULL,
  file_id          uuid    NOT NULL,
  model_id         uuid    NOT NULL REFERENCES vectors.models (id) ON DELETE CASCADE,
  embedding_sealed bytea   CHECK (octet_length(embedding_sealed) BETWEEN 1 AND 32768),
  UNIQUE (file_id, part),
  FOREIGN KEY (file_id, user_id) REFERENCES public.files (id, user_id) ON DELETE CASCADE,
  FOREIGN KEY (file_id, part) REFERENCES public.file_chunks (file_id, part) ON DELETE CASCADE
);

-- A correction invalidates the previous answer. The note id and its owner bind
-- the sealed value to the same logical row across updates.
CREATE TABLE vectors.notes (
  corrected_at     timestamptz,
  note_id          uuid        PRIMARY KEY,
  user_id          uuid        NOT NULL,
  model_id         uuid        NOT NULL REFERENCES vectors.models (id) ON DELETE CASCADE,
  embedding_sealed bytea       CHECK (octet_length(embedding_sealed) BETWEEN 1 AND 32768),
  FOREIGN KEY (note_id, user_id) REFERENCES public.notes (id, user_id) ON DELETE CASCADE
);

CREATE INDEX notes_owner_model_idx ON vectors.notes (user_id, model_id, note_id);
