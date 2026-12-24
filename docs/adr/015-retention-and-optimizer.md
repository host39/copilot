# ADR-015: Retention and an Optional Optimizer

## Status

Accepted, 2026-12-23 (issue #29), with the recommended answers to the questions at the end, which the owner can still change. Retention, the numbers, and the review are built.

[ADR-017](./017-lasting-chats.md#when-messages-go) replaces the part about retention: the rule for unused chats is gone, messages go after 90 days unless the user chooses otherwise, files stay, and deleted messages stay in the numbers. The notice of a week, the daily run, and the review are as described here.

## Context

Chats stay until the user deletes them, also the messages that a summary already covers. Only files had a storage limit. The requirements ask for an optimizer that is off by default, reviews chats the user opted in, reports what could be better, and clears stale history under a limit the user sets. Chat must not depend on it.

These are two things with different risks. Deleting cannot be undone but needs no model. A review costs money and shows chats to a model, but changes nothing.

## Decision

### Retention: Rules, Without a Model

Three settings of each user, all off by default:

| Setting | What it removes | What stays |
| --- | --- | --- |
| Delete chats that were not used for a number of days (30 to 3,650) | The whole chat with its files | Nothing |
| Delete messages that a summary covers after a number of days (30 to 3,650) | The original messages | The summary and the messages after it |
| Limit for chats, in megabytes | The chats that were not used the longest, until the rest fits | Everything under the limit |

- **Kept in any case:** pinned chats, and chats with an answer running or waiting for approval. A chat and the chats that its agents and experts work in are used, kept, and removed as one. A schedule starts a chat for each run, so no chat has to stay for one.
- **Used** means that the chat got a message or was opened. The limit for the size never removes a chat of the last 7 days, or a single large file could empty the list.
- **Messages:** the last question that the summary covers stays with everything after it, because the summary needs the message it ends with. Files go when only removed messages name them. Trimming a chat does not count as using it.
- **Nobody is surprised.** Turning a setting on shows how many chats it would remove now, and asks. The first removal comes a week later, and again a week after each stricter rule. Settings show what the last run removed, as numbers.
- **One job a day** removes in small steps, one chat at a time, and leaves a chat alone that was used since it looked. Memories, projects, and project files are never removed.
- **Encrypted accounts** do this on a device, since the server cannot read dates or sizes inside sealed records. The device asks the server first, so only one of them does each run, and the others follow through sync.
- **An operator sets no retention for others** in the first version. The storage limit for files stays the operator's.

### Optimizer: Numbers First, Then a Review

- **Numbers without a model.** Copilot already keeps the time, tokens, cost, and errors of each answer. A page and a tool for the assistant sum them up by model, project, and specialist: slow answers, failed tool calls, chats close to their limit. The page needs no opt-in, because it reads no message text and only the user sees it. The tool is a switch in Settings, Features, off by default: its answer goes to the model's provider with the names of projects, tools, and the fullest chats, and offering a tool costs tokens in every request. Agents and experts never get it, because these names go beyond the chats they may read. Removed chats and the cost of summaries are not in the numbers.
- **A review by a model, off by default.** The user picks projects or chats and a model. The review runs as a schedule, weekly unless changed, in a chat of its own, with read-only access to the picked chats and no other tools. It has a token budget for each run.
- **What it reads is a file in its chat.** Copilot writes the picked chats into a file and attaches it, so the user sees exactly what the provider got, and the model has no tool to read more. Each run covers the chats used since the last report, at most 50, and long chats keep their newest messages. Tools appear by name and outcome, without what they were given or returned. Reports are never reviewed, and the review's chat never gets tools, also when the user goes on asking in it.
- **It suggests, and changes nothing.** Its report names a prompt, a limit, or a model to change, with the reason. The user takes a suggestion to the assistant, whose changes ask for approval as they do today.
- **Never up for suggestion by the review:** permissions, approvals of tools, retention, and which chats it may read.

### What the Settings Say

> **Retention.** Copilot keeps your chats until you delete them. Turn on a limit to remove old ones. Removed chats cannot be brought back, except from your server's backups.
>
> **Review.** Once a week, the model you pick reads the chats you pick and writes a report. The model's provider receives those chats. The review changes nothing.

## Consequences

- With everything off, nothing changes for anyone.
- Backups keep removed chats until they expire themselves.
- Search and fork no longer reach the originals of a summarized message once they are gone.
- Text from a chat can try to steer the review. Without tools that write, the worst result is a bad suggestion.

## Alternatives Considered

| Alternative | Why rejected |
| --- | --- |
| A limit of 3 GB for everyone from the start | Would delete chats nobody agreed to lose. The number was an illustration |
| The model decides what is stale | A mistake cannot be undone, and nobody could predict it |
| The optimizer applies its own suggestions | It would change prompts and limits unseen |
| A trigger when answers get slow | A slow provider would start work and cost. The numbers show it without one |
| An archive before deletion | A second place for old chats that needs a limit too. An export can come later if it is missed |

## Questions for the Owner

Built with the recommended answers.

| Question | Recommended |
| --- | --- |
| Do original messages stay after a summary? | Yes, until the user sets a number of days |
| Does a new account have a limit? | No |
| May the review ever apply a change on its own? | No |
| What is built first? | Retention, then the numbers, then the review |
