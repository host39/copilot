# ADR-012: Optional RAG Over Documents

## Status

Accepted, 2026-12-22. Built so far: the feature and its switch, reading PDF and Word files, search by word that names the page or heading, and answers that cite those passages ([#62](https://github.com/host39/copilot/issues/62), [#63](https://github.com/host39/copilot/issues/63), [#64](https://github.com/host39/copilot/issues/64)). It adds to [ADR-009](./009-memories-and-search.md), which stays the default, and changes one rule of [ADR-005](./005-copilot-architecture.md) while the feature is on (see "Forwarding only" below).

## Context

Copilot searches text files and chats with Postgres full-text search. That needs no extra service, but it has three gaps:

- **Documents are not read.** A PDF goes whole to a model that takes PDFs, and any other model gets a notice. No search looks inside one. Word files cannot be uploaded.
- **Search finds words, not meanings.** A question in other words than the text finds nothing.
- **Sources are vague.** An answer lists the files it used, not which page supports which sentence.

Closing them costs a parser for untrusted files, a background worker, an embedding model, and a Postgres extension. Many installs want none of that, so all of it is optional.

## Decision

### One Feature, Off by Default, in Two Steps

`FEATURE_RAG` (default `false`, Cargo feature `rag`, which includes `retrieval`) turns it on for the server. Each user then has a `documents` switch in Settings, Features, also off by default.

| Step | What the operator does | What users get | What it needs |
| --- | --- | --- | --- |
| 0 | Nothing | Search as today | Nothing new |
| 1 | `FEATURE_RAG=true` | PDF and Word files are read, searched by word, and cited by page | Plain Postgres |
| 2 | Also `[embedding]` in the providers file | Search by meaning as well | Postgres with `pgvector`, and an embedding model |

Step 1 is useful alone and sends nothing to a new place. With the feature off, no worker starts, no document is parsed, and no vector exists.

### Reading Documents

- **Formats:** PDF and DOCX first. Text, Markdown, HTML, and code already work as text.
- **PDF text comes from the `pdf-extract` crate**, page by page (see "Measurements"). DOCX is a zip of XML and needs only a zip and an XML reader.
- **Each document is read in a child process.** The server starts itself with a `read-document` command, an empty environment, a memory limit, and a time limit, and passes the bytes over stdin. A crafted file can then crash or stall only that child. A page with no text is counted and reported, never guessed.
- **The text is stored by page and cut into the same pieces as today**, never across pages, so every piece has a page number. A DOCX has no fixed pages and uses its headings instead.
- **A model that cannot take PDFs gets the text** in place of today's notice, within the same limits as a text file. Models that take PDFs still get the original.
- **Scanned pages come last and are a separate choice:** page images go to a vision model that the operator names. Until then, the file's row says how many pages have no text.

### Embeddings

- **Forwarding only still holds.** Copilot runs no model. It asks a connection of the providers file for embeddings, as it asks for answers. ADR-005 also ruled out converting documents, and that part changes: with the feature on, Copilot reads their text itself.
- **One embedding model per instance**, because vectors of two models cannot be compared:

  ```toml
  [embedding]
  model = "local/embeddinggemma"   # <connection id>/<model id>
  dimensions = 768
  query_prefix = "task: search result | query: "
  document_prefix = "title: {title} | text: "
  price = 0                        # US dollars per million tokens
  ```

- **It uses the OpenAI-compatible `/embeddings` endpoint.** Ollama, OpenAI, and Gemini document one. `anthropic` connections are refused at start. The prefixes are settings because models differ: EmbeddingGemma and Gemini Embedding 2 expect them, and a model without them leaves both empty. The server checks the length of every vector, because a service may ignore `dimensions`.
- **The recommended setup is local:** EmbeddingGemma through Ollama, so document text stays home. With a hosted model, the user's switch names the service that receives their text.

### Storage and Search

- **`pgvector` in the same database.** One dump stays the whole backup, a deleted file takes its vectors with it, and the same `user_id` rule separates users.
- **The vector tables are the one exception to "every build has the tables".** They have a schema and a migration history of their own. `migrate` applies them only when `FEATURE_RAG` is on and the server offers `pgvector`. Step 2 without them stops the start and names the fix. The Compose file gets a variable for the Postgres image, and the default image does not change.
- **No vector index.** Every search is limited to the files one chat may read, and comparing all of those is fast enough and exact. An approximate index would filter after searching and could miss results.
- **Words and meanings together.** Each search takes the best 40 pieces by word and the best 40 by meaning, merges them by rank (reciprocal rank fusion), and returns 8, as today. Names, numbers, and codes need the word half.
- **Vectors carry the id of their model, size, and prefixes.** A changed `[embedding]` never mixes vectors. Settings shows an administrator how many files need work, the estimated tokens, and the cost, and nothing is sent until they confirm. Search by word works meanwhile.

### When Documents Are Read

- **In the background, after an upload** by a user whose switch is on, and for their existing files when they turn it on. Reading a long file during a search would hold up the answer. ADR-009's index at first search stays for text files without step 2.
- **Only the outcome is stored on the file:** the size of its text and its empty pages, or the reason it cannot be read. A document without an outcome, of a user whose switch is on, still has to be read, so a restart needs no recovery. One worker takes one file at a time, and users take turns. A failure of the server (no process, no database) is not an outcome and is tried again with growing delays.
- **A copied file is not read twice.** A forked chat or a second upload of the same bytes by the same user reuses the text and vectors.
- Turning a switch off stops the work and keeps the rows, as for other features. Deleting the file removes them.

### Answering With Sources

- **Search stays a tool the model calls.** `search_files` keeps its name and gains pages. A second tool, `read_pages`, reads on from a hit, or from a page of its file, a few passages at a time.
- **Every passage has a short reference** made from the start of its file's content hash and its piece, such as `[[3fa91c08:14]]`. The model writes it after what it supports. The reference stays the same in later turns and in a fork, so an old source can be cited again.
- **The server checks each reference** against the passages that chat was given. A valid one becomes a numbered source with file and page, which opens the passage. An unknown one is never listed. The stored answer keeps what the model wrote, and the apps hide the references in it. The same works with every provider.
- **A source shows where to look, not that the answer is right.** The interface says "Source", never "verified".

### Safety

- Document text is untrusted. It reaches the model as tool output, and tools that change something still ask.
- Every read of text, vectors, and passages is limited to the user's own rows, and tests try to cross that line.
- Logs carry file ids, counts, and times, never text, names, or vectors.

## Measurements

A small trial on 2026-12-22, on a 4-core Linux container. It guides the choice and is not a benchmark.

Three PDFs, 174 pages in all (two research papers and a 142-page tax guide), compared with the output of Poppler's `pdftotext`:

| Crate | Words found | Longest file | Peak memory | Test binary | Crates |
| --- | --- | --- | --- | --- | --- |
| `pdf-extract` 0.12.1 | 96 to 97% | 0.9 s | 181 MB | 2.2 MB | about 70 |
| `lopdf` 0.48.0 | 95 to 97% | 0.7 s | 173 MB | 2.3 MB | about 70 |
| `pdf_oxide` 0.3.78 | 97 to 99% | 2.7 s | 278 MB | 8.3 MB | about 165 |

`lopdf` ran table rows together. `pdf_oxide` finds slightly more, for four times the size. All three refused a cut-off file. None was tried on scans, right-to-left text, or forms.

Comparing every vector, with 768 numbers each, one CPU core, and random data in memory: about 20 ms for 5,000 pieces (20 files) and about 160 ms for 50,000 pieces (200 files). These took 202 MB on disk. This ran on Postgres 16 with `pgvector` 0.6.0, so the build repeats it on Postgres 19, for which `pgvector` 1.0.0 publishes an image.

## Consequences

- An install that leaves the feature off runs as before. Its image grows by the PDF reader, about 2 MB before compression, and the footprint budgets need a deliberate raise.
- Step 2 means another Postgres image, and a backup from it restores only where `pgvector` exists.
- A hosted embedding model receives the text of every document of users who turned the switch on, not only the passages an answer uses.
- Tables, formulas, and multi-column pages lose some of their layout.
- A model without tool use gets no search, as today.
- Chats are still searched by word. Embedding every message is a cost of its own and is left out.

## Alternatives Considered

| Alternative | Why rejected |
| --- | --- |
| A separate vector database (Qdrant, Chroma) | A second store to run, back up, and keep in step with deletes |
| Vectors without an extension, compared in Rust | Loads every vector of the search into the server for each question |
| An embedding model inside the server | Breaks "Copilot runs no model", and adds a runtime and model files |
| A document service such as Tika or Docling | Another container for what a small library mostly covers; could be added for hard layouts |
| Search before every answer | Costs tokens and time on every turn, mostly for nothing |
| Anthropic's own citation blocks | One provider only; can be added in its adapter later, behind the same sources |
| A reranking model | A second model to run; worth it only if the build's quality test shows the need |
| An embedding model per user or project | Several sets of vectors and settings for little gain |
| Meaning search alone | Misses exact names, numbers, and codes |

## Build Order

1. [#62](https://github.com/host39/copilot/issues/62): PDF reading, the switch, and the worker (step 1)
2. [#63](https://github.com/host39/copilot/issues/63): Word documents
3. [#64](https://github.com/host39/copilot/issues/64): cited passages
4. [#65](https://github.com/host39/copilot/issues/65): embeddings from a connection
5. [#66](https://github.com/host39/copilot/issues/66): `pgvector` and search by meaning (step 2)
6. [#67](https://github.com/host39/copilot/issues/67): the screens
7. [#68](https://github.com/host39/copilot/issues/68): security review
8. [#69](https://github.com/host39/copilot/issues/69): scanned pages, separate and last

## References

- [pgvector 1.0.0](https://pgxn.org/dist/vector/1.0.0/)
- [Ollama embeddings endpoint](https://docs.ollama.com/api/openai-embeddings.md)
- [OpenAI embeddings guide](https://developers.openai.com/api/docs/guides/embeddings.md)
- [Gemini embeddings](https://ai.google.dev/gemini-api/docs/embeddings) and [OpenAI compatibility](https://ai.google.dev/gemini-api/docs/openai)
- [EmbeddingGemma](https://ai.google.dev/gemma/docs/embeddinggemma)
- [Claude search result blocks](https://platform.claude.com/docs/en/build-with-claude/search-results)
