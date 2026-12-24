# ADR-010: Specialists Are Projects

## Status

Accepted, 2026-12-22 (issues #15 and #24 to #27). [ADR-017](./017-lasting-chats.md) renamed the roles and removed plain projects and the `specialists` table: an agent is now an assistant without privileges, and an expert is an agent. Who may ask whom, handing over tasks, and approvals stay as written here.

## Context

An assistant ([ADR-016](./016-several-assistants.md)) should hand work to agents, which coordinate one area such as fitness, and experts, which do one narrow job. Each needs instructions, a model, tools, files, memories, and a history of its own, apart from every other area.

## Decision

- **A specialist is a project with a role.** The `specialists` table adds only the tier, the purpose, and an expert's agent. Everything else is the project's, so the user talks to a specialist, reads its history, and changes it as with any project.
- **Reach is fixed by the tier.** An assistant, which is also a chat outside every project with a role, asks agents and general experts. An agent asks its private experts and the general ones. An expert asks nobody. A chain is therefore at most two specialists deep, and one area reaches another only through the assistant.
- **A handed-over task is a chat of its own.** `ask_specialist` runs it in a new chat of the specialist's project, linked by `caller_chat_id`, and returns the answer. The specialist sees its project and the task, never the caller's messages. The run ends with the caller's and has a time limit.
- **Approvals stay where the call is.** A tool that asks pauses the specialist's chat. The user decides there, and the caller reads the answer later with `specialist_answer`.
- **Only an assistant changes specialists.** `create_specialist` and `change_specialist` always ask the user, and exist only in a chat the user is in. A specialist cannot change its own instructions or tools.
- **A project's chats can have a reach.** Which chats they may read is set once for the project, and a chat can still have its own choice. A specialist reads its own project's chats by default.
- **Taking a role away keeps the project.** An agent's private experts lose their role with it and never become general.

## Consequences

- There is no second set of settings, limits, or screens to keep in step with projects.
- Memories for every chat of the user also reach a specialist's chats. Only a project's own memories are private to it.
- A specialist's answer is tool output for the caller, with the same prompt-injection risk as any tool result. Tools that change something still ask.
- One question can cost several model runs. The feature is off for each user until they turn it on.

## Alternatives Considered

| Alternative | Why rejected |
| --- | --- |
| A separate agent entity | Repeats the settings, files, tools, and history that projects have |
| Passing the caller's whole conversation | Leaks one area into another and costs tokens |
| Showing a specialist's approval in the caller's chat | Two chats would own one decision |
| Letting specialists ask each other | Loops, and access that no one place controls |
