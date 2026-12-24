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

-- Half precision takes less than half the space and is read faster, and the order of the results
-- hardly changes. A piece the model refused has no vector. There is no index: a search compares all pieces of the files it may read.
CREATE TABLE vectors.chunks (
  part      integer NOT NULL,
  file_id   uuid    NOT NULL,
  model_id  uuid    NOT NULL REFERENCES vectors.models (id) ON DELETE CASCADE,
  embedding halfvec,
  PRIMARY KEY (file_id, part),
  FOREIGN KEY (file_id, part) REFERENCES public.file_chunks (file_id, part) ON DELETE CASCADE
);

-- What it gave for the notes. One corrected since then (`notes.corrected_at` is another) counts
-- as not given, because the table of the notes knows nothing of this one.
CREATE TABLE vectors.notes (
  corrected_at timestamptz,
  note_id      uuid        PRIMARY KEY REFERENCES public.notes (id) ON DELETE CASCADE,
  model_id     uuid        NOT NULL REFERENCES vectors.models (id) ON DELETE CASCADE,
  embedding    halfvec
);
