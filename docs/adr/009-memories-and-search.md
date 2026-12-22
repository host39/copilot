# ADR-009: Memories and Search Without Embeddings

## Status

Accepted, 2026-12-22 (issues #13, #14, and #16).

## Context

A chat knew only its own messages, the instructions, and the files in its prompt. Users wanted Copilot to remember facts, to answer from files too large for a prompt, and to find what an earlier chat said. The same features had to stay off older hardware when nobody wants them.

## Decision

- **An optional feature is an `Extension`.** It may add notes and tools to a turn, and runs its own tools. The composition root registers it, so the conversation engine never names one. Each has a Cargo feature, a `FEATURE_*` variable, and a user's switch, in that order of precedence.
- **Memories are short, few, and all sent.** One line of at most 500 characters, 50 for the user and 50 per project. Every active one goes into the system text, so nothing has to pick the right ones. An answer keeps the ids of the memories it was given.
- **A model only proposes.** `propose_memory` writes a proposal that no chat uses until the user accepts it. It exists only while the user allows proposals, and only in a chat they are in, never in a scheduled run.
- **Instructions stay.** Personal and project instructions are how to answer, and memories are what to know.
- **Search is a tool, on Postgres full-text search.** `search_files` and `search_chats` run when the model asks. There are no embeddings, no extension, and no worker. A text file is cut into overlapping pieces when it is first searched. A word counts more the fewer pieces have it.
- **A chat's reach is the user's choice.** A chat in a project reads that project's chats, and any other chat reads all of the user's. The user can narrow or widen it per chat or per project: none, picked chats, the project, or all. A fork keeps the choice of its chat. No search crosses users.
- **The tools of these two never ask.** They read the user's own data within that reach, or write a proposal. An extension names the tools of its own that do ask.

## Consequences

- Search finds words, not meanings: a question in other words than the text finds nothing. The model can try again with other words.
- PDFs are not searched, because Copilot does not read their text itself. [ADR-012](./012-optional-rag.md) adds that as an option.
- The tables exist in every build, so turning a feature on needs no migration.
- What a file or an earlier chat says reaches the model as tool output, with the same prompt-injection risk as any tool result. Tools that change something still ask.

## Alternatives Considered

| Alternative | Why rejected |
| --- | --- |
| `pgvector` with an embedding model | Another extension, a model to run or pay for, and re-indexing when it changes; can be added as a third feature |
| Searching before every answer | Costs tokens and time on every turn, mostly for nothing |
| Sending only the matching memories | Needs a search that understands meaning, and the limits already bound the text |
| Indexing files on upload | Work for files nobody searches, and a worker to run it |
