# ADR-017: Lasting Chats Instead of Sessions

## Status

Accepted, 2026-12-24, by the owner. All steps of the [build order](#build-order) are built. It supersedes [ADR-010](./010-specialists-are-projects.md) where that keeps plain projects, and changes [ADR-009](./009-memories-and-search.md), [ADR-015](./015-retention-and-optimizer.md), and [ADR-016](./016-several-assistants.md) as described below.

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
| Assistant, privileged | Assistant | Talks to the user, is pinned in the sidebar, sets up and changes the others with the user's approval | The other assistants without privileges, and shared agents | A main thread that never ends, and other threads |
| Assistant, not privileged | Agent | Looks after one area, such as fitness, mostly on tasks it is given | Its own agents and shared agents | Threads |
| Agent | Expert | Does one narrow job | Nobody | Threads |

- **Privileged is a setting of an assistant that only the user changes.** No model can give it to itself or to another. Who may ask whom stays as it is.
- **In the code and the API both are a persona** (`/api/personas`), with a `kind`, and `privileged` for assistants. People and models never see that word.
- **An assistant without privileges can have agents of its own,** which only it may ask. It cannot be deleted, get privileges, or become an agent while it has some. The last privileged assistant cannot be deleted or lose its privileges.
- **Every chat belongs to an assistant or an agent.** Plain projects go away, and so do chats outside every project. The built-in assistant becomes an ordinary privileged one that every account starts with.
- **Every assistant and agent has threads.** The user can start, name, pin, fork, and delete them, and have several going at once. The list of recent chats across everything goes away.
- **A privileged assistant also has a main thread that never ends.** Opening the assistant opens it, so nobody has to choose where to go on. A separate subject gets a thread of its own, for as long as it is being talked about.
- **All threads of an assistant share what it remembers:** its memories and its notes, but not the messages that are in the context of another thread.
- **A schedule reports in the main thread.** The run works apart, as today, and only its result arrives as a message, with a link to the run. A run with nothing to report stays silent, one that failed or waits for approval says so, and one that the user stopped says nothing. Schedules of the others start a thread.
  - A report is a record for the model, like a file, because a run can read anything. The report of a review only says that it is ready, since nothing that read other chats may act.
  - A report can arrive while a question is being answered or waits for approval. The model then reads it before that question. The question cannot be sent again afterwards, because the report would go with the answer.
- **Assistants are always there.** `FEATURE_SPECIALISTS` turns off everything except privileged assistants.

### The Screen

It should feel like talking to one assistant, with threads as places to look into.

- **The sidebar lists assistants and agents, not threads.** Opening a privileged assistant shows its main thread.
- **A thread is a card in the main thread,** where it was started: its name, whether it is open or done, and when it was last used. A closed one says how many notes it left and until when it can be restored.
- **Opening a card shows that thread in the same place.** Only its messages are on the screen, because only they go to the model. Its name is at the top, with the way back to the assistant.
- **"Talking about: Lisbon Trip" stands above the message field** while a thread is open. Everything the user writes stays in that thread. Removing the tag goes back to the main thread.
- **A Threads button lists all of them:** open ones first, then the closed ones that can be restored, and New Thread. On phones it is a sheet from the bottom.
- **A thread starts in three ways:** New Thread, Continue in Thread on a message, which takes the question and its answer along, or by the assistant when a subject needs room (`start_thread`). It does that only in a turn the user is in. The thread begins once the answer is written and takes that question and answer along. They stay in the main thread too, so Undo only deletes the new thread, and it stands on the card until the thread is used.
- **The main thread knows the names of the open threads,** so the assistant can say what is still open, and offers the card when the user brings up a subject that has one (`show_thread`). It knows the 30 used last, by name only. It never moves a message into a thread by itself.
- **An assistant without privileges and an agent open on their list of threads,** because they have no main one.

### How the Main Thread Is Built

- **The main thread has the assistant's id,** so it needs no field of its own and there can be only one. It is made when it is first opened. In the code and the API a thread is still a chat.
- **It has no settings of its own** except spoken replies. The model, reasoning, and tools in its message field are the assistant's and change there. Without a default model, the usual one answers.
- **Clearing deletes its messages, files, and notes.** The next opening makes it again, empty.
- **Continue in Thread copies one question with its answer,** and the thread is named after the question.
- **An assistant that loses its privileges keeps what was its main thread** in its list, with the same limits.

### Threads Close Themselves

Every thread but the main one is for a subject that is being worked on.

- **The assistant closes a thread when its subject is done:** the user says so, or the question is clearly settled. It can do that only in a turn the user is in. A line in the thread and in the main thread says that it was closed, with Undo.
- **A thread nobody used for 14 days closes too.** So does one that worked on a handed-over task, a day after its answer, because a follow-up often comes soon. The user can close any thread by hand.
- **Closing writes the notes** of everything that has none yet. What was still open is in them. They are written in the background, right after the thread closed. What fails is tried again every hour, and the messages stay until it worked.
- **A closed thread leaves the list of open ones at once and is deleted after 7 days.** Until then it can be restored from its card or the list. Restoring it, writing in it, or a follow-up task brings it back. Then its notes from closing go, and the next closing writes them again. After the 7 days only the notes and the files are left. Its name and its assistant stay with the notes, so a search still says where they are from and only finds them for who may read them. Deleting the last note deletes the rest.
- **Approvals of a thread end when it closes,** and do not come back with it.
- **These never close by themselves:** the main thread, pinned threads, and threads with an answer running or waiting for approval.

### What a Thread Without an End Needs

- **"Approve for this chat" becomes "Approve for this thread"** and ends when the thread closes. There is no other time limit. The main thread does not offer it, because there it would never end. It offers to approve once, or to set the tool to Auto in the settings, where the choice stays visible.
- **In the main thread only the last question can be edited or answered again.** Doing that to an earlier one removes everything after it, which could be months. Other threads stay as they are today.
- **What goes to the model has a limit of its own,** 50,000 tokens of messages unless changed, and less for a model with a smaller window. Older messages are folded. Attached files count against the window only, so a long document stays while it is being asked about.
- **Threads load in pages** of 20 turns, and a search result opens the place in the thread with everything after it.
- **Folding uses the model that answers the thread,** which is the assistant's own in the main thread. The assistant's own takes over when a thread's model is gone or only draws pictures. A thread that the user keeps on a local model is not sent elsewhere to be folded. Folding cannot be turned off, because without it a thread that never ends would silently lose its older messages.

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
- **Files stay.** A file sent or made in a chat becomes the assistant's when its message goes, left out of the prompt but found by a search. It counts toward the storage limit until the user deletes it.
- **Usage numbers stay.** Deleted messages leave how many answers there were on a day, with their time, tokens, cost, and failures, for the 365 days that Settings, Usage goes back.
- **The size limit spares files,** because deleting messages does not free their space. Above it, the threads unused for longest close, and go with the next daily run that finds their notes written. When that is not enough, the main threads lose the messages that notes cover, but none of the last 7 days.
- **A thread whose assistant only draws pictures stays closed and is not deleted,** because no model can write its notes.
- **These days matter for the main thread and for threads that stay open long.** A closed thread goes after its 7 days.
- **Deleting a thread by hand deletes its notes too,** unlike closing it. The main thread can be cleared the same way.
- **Encrypted accounts** do all of this on the device, as with retention today.

## Use Cases Checked

Checked on 2026-12-24 against the code, the changelog, the [requirements](../product/requirements.md), and the issues. Nothing was tried with real users.

| Use today | In the new shape |
| --- | --- |
| Everyday questions, reminders, "what did I say about ..." | Better: the main thread, and one memory over all threads |
| Logging a meal, controlling the home, Notion through a specialist | Same. The live check is still open ([#26](https://github.com/host39/copilot/issues/26)) |
| An area with its own files and instructions (a project) | Same, as an assistant without privileges. The limit is 100 for assistants and agents together |
| Voice, phone and desktop, answers on another device | Same |
| Usage numbers, memories, plugins, tool servers | Same, by assistant or agent instead of by project |
| A quick question about something else | Same: a new thread |
| Several things at once | Same: a thread answers one message at a time, and others go on meanwhile |
| A short question late in a long chat | Slower and dearer: messages pile up to 75% of the model's window, and each question sends them. The limit of 50,000 tokens |
| "Approve for this chat" | Same in a thread. The main thread does not offer it |
| Editing or regenerating an earlier message | Same in a thread. In the main thread only the last question |
| Deleting a conversation | Same: delete the thread, and its notes with it |
| Going back to a finished conversation weeks later | Worse: its words are gone and only the notes are left. Pin the thread to keep it |
| Finding and opening an old chat by its title | Same while the thread is open, and for 7 days after. Then search finds its notes |
| Schedules | Same, but the result arrives in the main thread instead of a new chat for each run |
| Drawing pictures | Same, with folding by the assistant's own model. The pictures stay as files and count toward the storage limit |
| Long documents and research with cited sources | Same. Sources in expired messages go with them, so a note names the file and page |
| The weekly review of picked chats | Has to read by date, since it picks chats that were used |
| Retention by unused chats and by size | Closing takes the place of the first. The size limit stays. In the main thread it removes the oldest messages that notes cover |
| Encrypted accounts on two devices, both offline | Worse in the main thread, where both now write: their questions are put in order by time, each with its answers, and one of the two summaries stays. What it did not read is folded again ([rules](../encryption.md#threads-on-two-devices)) |
| Model, tools, tags, and instructions for one chat | Same in a thread. The main thread uses the assistant's |
| Forking a chat to try another way | Same: the fork is another thread |
| Moving a chat to a project, Save as Project | Lost. The assistant can set up another assistant or agent instead |

## Consequences

### Positive

- One place to go on for each assistant, and threads only for those who want them.
- Old details stay findable after the messages are gone, for much less storage.
- Projects and roles become one thing in the code, the API, and the screens.
- Two words to learn instead of three.
- The list of threads shows what is being worked on, and nobody has to clean it up.

### Negative

- What a note misses is lost for good when its messages go, for a closed thread after a week. A small model writes worse notes.
- The assistant can close a thread too early. The user then has 7 days to notice.
- Two places to write, the main thread and the others. A detail can be in one when the user looks in the other, until search finds it.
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
| Letting the model decide what is deleted | Nobody could predict it, and a mistake cannot be undone. Age is a rule the user can check. The model may close a thread, but only the 7 days delete it |
| Keeping every message forever | Simple and loses nothing, but grows without end. It stays available as a setting |
| One endless chat for each assistant and nothing else | Needs a line between topics, approvals that run out, and tasks in the background. Threads give all three |
| Deleting a thread the moment it closes | A model that misjudges the end would delete a conversation that was still going on |
| An endless main thread for agents too | Mixes tasks that have nothing to do with each other |
| Only privileged assistants and agents that ask nobody | Nothing would look after an area with agents of its own, and the assistant would have to know every detail of each area |

## Build Order

1. Notes: written at folding, folding by age, search by word, and a screen to read, correct, and delete them
2. Notes in the search by meaning
3. The new names, and removing plain projects
4. Threads for every assistant and agent, the main thread with everything it needs, its schedules, and removing Recents
5. Threads that close themselves, then deleting closed threads and old messages
6. Encrypted accounts, and a security review

Deleting anything comes after the notes have been in use, so their quality can be judged while the messages still exist.

The security review of 2026-12-24 read every new route, query, background job, and model tool: who owns what, encrypted accounts, approvals in the main thread and in closed and copied threads, the privileges a model can give, and what untrusted text reaches a model. It found one thing, now fixed: the names of open threads, which a model can choose, went into the main thread's instructions without being marked as data. Nobody tried a real model against it.

## References

- [ADR-009: Memories and Search Without Embeddings](./009-memories-and-search.md)
- [ADR-012: Optional RAG Over Documents](./012-optional-rag.md)
- [ADR-015: Retention and an Optional Optimizer](./015-retention-and-optimizer.md)
- [Product requirements](../product/requirements.md)
