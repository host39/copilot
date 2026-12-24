# ADR-017: Lasting Chats Instead of Sessions

## Status

Proposed, 2026-12-24. Nothing here is built. Once accepted, it supersedes [ADR-010](./010-specialists-are-projects.md) where that keeps plain projects, and changes [ADR-009](./009-memories-and-search.md), [ADR-015](./015-retention-and-optimizer.md), and [ADR-016](./016-several-assistants.md) as described below.

## Context

An assistant has its own instructions, model, tools, files, memories, and schedules ([ADR-016](./016-several-assistants.md)). A plain project has the same and adds nothing. A list of separate chats also makes the user decide which one to go on in, while the assistant is the same in all of them.

A chat that never ends needs a way to forget. Today:

- Older messages are folded into one summary of at most 4,096 tokens. Each folding rewrites it, so details fade.
- Folding starts by size, at 75% of the model's context window. With a large window it may not happen for months.
- Messages that the summary covers can be deleted after a number of days, which is off by default. A deleted message is no longer found by search.
- Memories are at most 50 short facts that go into every request. They cannot hold a history.

## Decision

### Who the User Talks To

- **Every chat belongs to an assistant, an agent, or an expert.** Plain projects go away, and so do chats outside every project. The built-in assistant becomes an ordinary one that every account starts with.
- **An assistant has one chat, and it never ends.** Opening the assistant opens the chat. New Chat, Recents, pinned chats, and forks go away with it.
- **Agents and experts have threads.** Each task handed to one already runs in a chat of its own, and the user can start a thread too. One endless chat would mix unrelated tasks.
- **A schedule reports in the assistant's chat.** The run works apart, as today, and only its result arrives as a message.
- **Assistants are always there.** `FEATURE_SPECIALISTS` turns only agents and experts off.

### Three Layers of Remembering

| Layer | What it holds | When the model sees it | How long it stays |
| --- | --- | --- | --- |
| Memories | Short facts the user accepted | In every request | Until the user deletes them |
| Summary | Where the conversation stands now | In every request | Rewritten at each folding |
| Notes (new) | What mattered in one stretch of the chat, with its dates | When a search finds them | Until the user deletes them |

- **Notes are written when messages are folded,** in the same step as the summary. They keep decisions with their reasons, facts, names, numbers, results, and open promises. Small talk leaves no note.
- **A note is never rewritten by a model.** The user can read, correct, and delete it. Something newer gets a new note with a later date, and the model sees the dates.
- **Notes need no approval,** unlike memories. They only restate the user's own chat and are not in every request.
- **Search covers notes and the messages that still exist.** It works by word on every server. It also works by meaning for notes when the operator set up an embedding model ([ADR-012](./012-optional-rag.md)). Messages get no vectors.
- **Each assistant finds only its own notes,** unless the user gives it a wider reach, as with chats today.
- **A note is data, never an instruction.** It can repeat what a web page or a tool said.

### When Messages Go

- **Messages go 90 days after they were written, by default.** The user can pick 30 to 3,650 days, or keep everything.
- **Nothing goes without a note.** A message is removed only after the notes and the summary cover it. When the model fails, the messages stay and the next run tries again. A stretch with nothing worth keeping is marked as read.
- **Age starts a folding too,** not only size. Otherwise a chat with a large window would never be ready.
- **Too much text for one folding is spread over several.** Today the oldest part is left out of the summary, which must not happen to text that is about to be removed.
- **Files stay.** A document sent in a chat becomes the assistant's file when its message goes. It counts toward the storage limit until the user deletes it.
- **Threads end as a whole.** A thread not used for the same number of days leaves its notes with its agent or expert, and is removed.
- **Encrypted accounts** do all of this on the device, as with retention today.

## Consequences

### Positive

- One place for each assistant, on every device, with nothing to file or name.
- Old details stay findable after the messages are gone, for much less storage.
- Projects and roles become one thing in the code, the API, and the screens.

### Negative

- What a note misses is lost for good when its messages go. A small model writes worse notes.
- Unrelated topics share one context. An answer can pick up something from an earlier topic.
- Two devices cannot get two answers from the same assistant at once.
- Without an embedding model, a question in other words than the note finds nothing.
- Deleting a note does not take the same fact out of the summary until the next folding, which is told to leave it out.

### Neutral

- Development databases have to be created again. There is no migration for existing chats or projects.
- Writing notes makes each folding answer longer, so it costs a little more.

## Alternatives Considered

| Alternative | Why rejected |
| --- | --- |
| Only the summary, and delete the messages | Details fade with each rewrite, and nothing can bring them back |
| Turning notes into memories | Memories go into every request, so they must stay few |
| Vectors for every message | Costs more, finds small talk, and keeps what was meant to go |
| Letting the model decide what is deleted | Nobody could predict it, and a mistake cannot be undone. Age is a rule the user can check |
| Keeping every message forever | Simple and loses nothing, but grows without end. It stays available as a setting |
| One endless chat for agents too | Mixes tasks that have nothing to do with each other |

## Build Order

1. Notes: written at folding, folding by age, search by word, and a screen to read, correct, and delete them
2. Notes in the search by meaning
3. One lasting chat for each assistant, schedules that report in it, and threads for agents and experts
4. Removing plain projects, Recents, forks, and pinned chats
5. Messages go after 90 days
6. Encrypted accounts, and a security review

Removal by age comes after the notes have been in use, so their quality can be judged while the messages still exist.

## References

- [ADR-009: Memories and Search Without Embeddings](./009-memories-and-search.md)
- [ADR-012: Optional RAG Over Documents](./012-optional-rag.md)
- [ADR-015: Retention and an Optional Optimizer](./015-retention-and-optimizer.md)
- [Product requirements](../product/requirements.md)
