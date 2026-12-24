# ADR-017: Lasting Chats Instead of Sessions

## Status

Proposed, 2026-12-24. Nothing here is built. Once accepted, it supersedes [ADR-010](./010-specialists-are-projects.md) where that keeps plain projects, and changes [ADR-009](./009-memories-and-search.md), [ADR-015](./015-retention-and-optimizer.md), and [ADR-016](./016-several-assistants.md) as described below.

## Context

An assistant has its own instructions, model, tools, files, memories, and schedules ([ADR-016](./016-several-assistants.md)). A plain project has the same and adds nothing. A list of separate chats also makes the user decide which one to go on in, while the assistant is the same in all of them.

There are also three words for roles: assistant, agent, and expert. In the code, an agent differs from an expert in one thing: it may hand work to others, its own experts included. An assistant differs from an agent in two: it reaches every agent, and it may set up and change the others.

A chat that never ends needs a way to forget. Today:

- Older messages are folded into one summary of at most 4,096 tokens. Each folding rewrites it, so details fade.
- Folding starts by size, at 75% of the model's context window. With a large window it may not happen for months.
- Messages that the summary covers can be deleted after a number of days, which is off by default. A deleted message is no longer found by search.
- Memories are at most 50 short facts that go into every request. They cannot hold a history.

## Decision

### Who the User Talks To

Two words stay. "Expert" goes, and "agent" takes its meaning:

| New name | Called today | What it does | Whom it asks | Its chats |
| --- | --- | --- | --- | --- |
| Assistant, privileged | Assistant | Talks to the user, is pinned in the sidebar, sets up and changes the others with the user's approval | The other assistants without privileges, and shared agents | One that never ends |
| Assistant, not privileged | Agent | Looks after one area, such as fitness, mostly on tasks it is given | Its own agents and shared agents | Threads |
| Agent | Expert | Does one narrow job | Nobody | Threads |

- **Privileged is a setting of an assistant that only the user changes.** No model can give it to itself or to another. Who may ask whom stays as it is.
- **Every chat belongs to an assistant or an agent.** Plain projects go away, and so do chats outside every project. The built-in assistant becomes an ordinary privileged one that every account starts with.
- **A privileged assistant has one chat, and it never ends.** Opening the assistant opens the chat. New Chat, Recents, pinned chats, and forks go away with it.
- **All others have threads.** Each task handed to one already runs in a chat of its own. The user can read these, reply in them, and start one. One endless chat would mix unrelated tasks.
- **A schedule reports in the privileged assistant's chat.** The run works apart, as today, and only its result arrives as a message. Schedules of the others start a thread.
- **Assistants are always there.** `FEATURE_SPECIALISTS` turns off everything except privileged assistants.

### What One Lasting Chat Needs

These rules close the gaps in "Use Cases Checked".

- **New Topic draws a line in the chat.** The model starts fresh below it: it no longer gets the messages or the summary from above, but still finds them by search. The user can delete a topic with its notes. There is no list of topics.
- **Handed-over work does not block the chat.** The assistant says that a task is under way, the user goes on, and the answer arrives as a message.
- **What goes to the model has a limit of its own,** 50,000 tokens of messages unless changed, and less for a model with a smaller window. Older messages are folded.
- **"Approve for this chat" becomes "Approve for this topic"** and ends after a day at the latest. In a chat without an end it would last forever.
- **Only the last question can be edited or answered again.** Today both remove everything after the message, which could be months.
- **The chat loads in pages,** and a search result opens the place in the chat.
- **Folding uses the assistant's own model,** also when the last answer came from one that only draws pictures. It cannot be turned off while messages expire.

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
- **Threads end as a whole.** A thread not used for the same number of days leaves its notes with its assistant or agent, and is removed.
- **Encrypted accounts** do all of this on the device, as with retention today.

## Use Cases Checked

Checked on 2026-12-24 against the code, the changelog, the [requirements](../product/requirements.md), and the issues. Nothing was tried with real users.

| Use today | In the new shape |
| --- | --- |
| Everyday questions, reminders, "what did I say about ..." | Better: one place that remembers |
| Logging a meal, controlling the home, Notion through a specialist | Same. The live check is still open ([#26](https://github.com/host39/copilot/issues/26)) |
| An area with its own files and instructions (a project) | Same, as an assistant without privileges. The limit of 50 has to grow, because it did not count plain projects |
| Voice, phone and desktop, answers on another device | Same |
| Usage numbers, memories, plugins, tool servers | Same, by assistant or agent instead of by project |
| A quick question about something else | Worse without a line between topics. New Topic |
| Several things at once | Breaks: a chat answers one message at a time, and a handed-over task holds it for up to 15 minutes. Background tasks |
| A short question late in a long chat | Slower and dearer: messages pile up to 75% of the model's window, and each question sends them. The limit of 50,000 tokens |
| "Approve for this chat" | Unsafe: it would never end. Approve for this topic |
| Editing or regenerating an earlier message | Dangerous: it removes everything after it. Only the last question |
| Deleting a conversation | Breaks: there is only one. Delete a topic with its notes |
| Finding and opening an old chat by its title | Changes: search opens the place in the chat, or a note once the messages are gone |
| Schedules | Same, but one that runs often would fill the chat. A run with nothing to report stays silent, and a schedule can belong to an agent |
| Drawing pictures | Same, with folding by the assistant's own model. The pictures stay as files and count toward the storage limit |
| Long documents and research with cited sources | Same in a thread or topic. Sources in expired messages go with them, so a note names the file and page |
| The weekly review of picked chats | Has to read by date, since it picks chats that were used |
| Retention by unused chats and by size | The first applies to threads only. The size limit removes the oldest messages that notes cover |
| Encrypted accounts on two devices, both offline | Worse: both now write in the same chat, so their messages have to be put in order, and the later summary replaces the other. The messages are folded again |
| Model, tools, tags, and instructions for one chat | Go to the assistant. A thread keeps its own |
| Forking a chat to try another way | Lost. New Topic or a thread comes closest |
| Moving a chat to a project, Save as Project | Lost. The assistant can set up another assistant or agent instead |

## Consequences

### Positive

- One place for each assistant, on every device, with nothing to file or name.
- Old details stay findable after the messages are gone, for much less storage.
- Projects and roles become one thing in the code, the API, and the screens.
- Two words to learn instead of three.

### Negative

- What a note misses is lost for good when its messages go. A small model writes worse notes.
- Without New Topic, unrelated topics share one context, and an answer can pick up something from an earlier one.
- Forks and settings for a single chat are gone for privileged assistants.
- Without an embedding model, a question in other words than the note finds nothing.
- Deleting a note does not take the same fact out of the summary until the next folding, which is told to leave it out.

### Neutral

- "Agent" gets a new meaning, so the code, the API, the screens, and the documentation change together.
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
| One endless chat for everyone | Mixes tasks that have nothing to do with each other |
| Only privileged assistants and agents that ask nobody | Nothing would look after an area with agents of its own, and the assistant would have to know every detail of each area |

## Build Order

1. Notes: written at folding, folding by age, search by word, and a screen to read, correct, and delete them
2. Notes in the search by meaning
3. The new names, and removing plain projects
4. One lasting chat for each privileged assistant with everything in "What One Lasting Chat Needs", its schedules, threads for the others, and removing Recents, forks, and pinned chats
5. Messages go after 90 days
6. Encrypted accounts, and a security review

Removal by age comes after the notes have been in use, so their quality can be judged while the messages still exist.

## References

- [ADR-009: Memories and Search Without Embeddings](./009-memories-and-search.md)
- [ADR-012: Optional RAG Over Documents](./012-optional-rag.md)
- [ADR-015: Retention and an Optional Optimizer](./015-retention-and-optimizer.md)
- [Product requirements](../product/requirements.md)
