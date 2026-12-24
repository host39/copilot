# ADR-016: Several Assistants

## Status

Accepted, 2026-12-24, by the owner. Supersedes [ADR-007](./007-one-assistant.md). [ADR-017](./017-lasting-chats.md) removed plain projects, so an assistant is a thing of its own, and the built-in one is an ordinary assistant that every account starts with.

## Context

[ADR-007](./007-one-assistant.md) answered [#23](https://github.com/host39/copilot/issues/23) with one assistant as a working default. The owner has now decided for several, each with its own name, personality, and system prompt. A project already has a name, an icon, instructions, a model, tools, files, memories, schedules, and chats of its own, and [ADR-010](./010-specialists-are-projects.md) already gives projects roles.

## Decision

- **An assistant is a project with the role `assistant`.** Its instructions are its personality and system prompt. It joins `agent` and `expert`, and needs no purpose, because no model picks it.
- **The built-in assistant stays.** A chat outside every project is still Copilot's own. A new chat starts there unless the user picks another assistant.
- **An assistant knows its name.** The system text says it, also while handing work to specialists is off.
- **Every assistant has the same reach.** Each may ask the agents and the general experts. Nobody asks an assistant, so assistants do not talk to each other.
- **Only the user makes and changes assistants.** No model can, the assistant itself included. An assistant may still set up and change agents and experts, with the user's approval.
- **A chat has an assistant or a project, not both.** The assistant is the chat's project.
- **What ADR-007 said about delegation stays.** Specialists are called like tools and never take over a conversation, they get only their own tools and files, and handing work over never skips an approval.

## Consequences

### Positive

- Assistants get files, memories, schedules, encryption, and sync without code of their own.
- Each assistant's chats, files, and memories stay apart from the others'.

### Negative

- An assistant cannot be used inside another project. Work that needs both puts the files with the assistant.
- The user chooses who to talk to, which ADR-007 wanted to avoid. The built-in assistant is there for a chat without a choice.

### Neutral

- Personal instructions and memories for every chat apply to every assistant.
- A server with `FEATURE_SPECIALISTS=false` has no assistants besides the built-in one.

## Alternatives Considered

| Alternative | Why rejected |
| --- | --- |
| A separate assistant entity that a chat has beside its project | Two sets of instructions, models, and tools to merge in every turn, and a second copy of what projects do |
| A name and a prompt in the user's settings | Gives one assistant another name, not several assistants |
| A separate personality field | It would only be added to the same system prompt |
| Assistants that ask each other | Loops, and personal areas that mix |

## References

- [Product requirements](../product/requirements.md)
- [ADR-010: Specialists Are Projects](./010-specialists-are-projects.md)
