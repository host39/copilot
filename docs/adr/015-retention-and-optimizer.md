# ADR-015: Retention and an Optional Optimizer

## Status

Proposed, 2026-12-22 (issue #29). The owner decides the questions at the end. Nothing is built.

## Context

Chats stay until the user deletes them, also the messages that a summary already covers. Only files have a storage limit. The requirements ask for an optimizer that is off by default, reviews chats the user opted in, reports what could be better, and clears stale history under a limit the user sets. Chat must not depend on it.

These are two things with different risks. Deleting cannot be undone but needs no model. A review costs money and shows chats to a model, but changes nothing.

## Decision

### Retention: Rules, Without a Model

Three settings of each user, all off by default:

| Setting | What it removes | What stays |
| --- | --- | --- |
| Delete chats that were not used for a number of days (30 to 3,650) | The whole chat with its files | Nothing |
| Delete messages that a summary covers after a number of days (30 to 3,650) | The original messages | The summary and the messages after it |
| Limit for chats, in megabytes | The chats that were not used the longest, until the rest fits | Everything under the limit |

- **Kept in any case:** pinned chats, chats with an answer running or waiting for approval, chats a schedule still writes to, and the chats of agents and experts that such a chat uses.
- **Nobody is surprised.** Turning a setting on shows how many chats it would remove now, and asks. The first removal comes a week later. Settings show what the last run removed, as numbers.
- **One job a day** removes in small steps. Memories, projects, and project files are never removed.
- **Encrypted accounts** do this on a device, since the server cannot read dates or sizes inside sealed records. The other devices follow through sync.
- **An operator sets no retention for others** in the first version. The storage limit for files stays the operator's.

### Optimizer: Numbers First, Then a Review

- **Numbers without a model.** Copilot already keeps the time, tokens, cost, and errors of each answer. A page and a tool for the assistant sum them up by model, project, and specialist: slow answers, failed tool calls, chats close to their limit. This needs no opt-in, because it reads no message text and only the user sees it.
- **A review by a model, off by default.** The user picks projects or chats and a model. The review runs as a schedule, weekly unless changed, in a chat of its own, with read-only access to the picked chats and no other tools. It has a token budget for each run.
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

| Question | Recommended |
| --- | --- |
| Do original messages stay after a summary? | Yes, until the user sets a number of days |
| Does a new account have a limit? | No |
| May the review ever apply a change on its own? | No |
| What is built first? | Retention, then the numbers, then the review |
