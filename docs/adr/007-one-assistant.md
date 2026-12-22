# ADR-007: One Assistant, Not Several Personas

ADR-006 is reserved for the plugin marketplace ([#45](https://github.com/host39/copilot/issues/45)).

## Status

Accepted as the working default. The owner may revisit it when real use shows a need.

## Context

[The requirements](../product/requirements.md) start from one assistant that knows where work belongs, with domain agents and experts behind it, and leave open whether several person-facing personas would serve better ([#23](https://github.com/host39/copilot/issues/23)). They also leave open whether an agent may change its own instructions or tools. Routing and specialists ([#24](https://github.com/host39/copilot/issues/24), [#25](https://github.com/host39/copilot/issues/25)) need both answers first.

The two examples the issue names split along the same line:

- **Personas the user picks:** custom GPTs are separate assistants, each with its own instructions, files, and actions, chosen before the chat starts. The user must know which one owns the question.
- **Workspaces:** a Claude Project keeps one assistant and changes the context it works in. Copilot's projects already do this.
- **Specialists behind one assistant:** agent toolkits describe two ways to delegate. In a handoff the specialist takes over the conversation; with agents as tools the caller stays in charge, gets a result back, and writes the answer.

## Decision

- **One person-facing assistant.** A new chat never asks who should answer. Projects stay the way to give a chat its own instructions, files, and tools.
- **Specialists are called like tools.** The assistant sends a task, gets a result, and answers. It never hands the conversation over, so the user always knows who speaks. A user who wants a specialist directly opens a chat with it.
- **Terms.** *Assistant* is the entry point. *Agent* is the coordinator of one domain. *Expert* is a narrow worker with a fixed prompt and fixed tools. *Specialist* means either of the last two.
- **Permission boundaries.**
  - No specialist can change its own instructions or tools, agents included. Only the user does, or the assistant with the user's approval on each change.
  - A specialist has the tools and files it was given and nothing else. It never inherits the caller's.
  - An agent reaches only its own experts and the general ones. Anything from another domain goes through the assistant, which may refuse.
  - Delegating never widens access: a tool that asks for approval in a chat also asks when a specialist calls it.

## Consequences

### Positive

- The user needs no map of who owns what.
- Every chat stays small: a specialist's tools and prompt load only in its own run.
- One rule for permissions, enforced in core, whichever tier calls.

### Negative

- Each delegation adds a model request, so routed answers take longer than direct ones.
- An agent cannot improve its own prompt; the user or the assistant has to.

### Neutral

- Separate personas can be added later as chats with their own instructions, without changing the tiers.

## Alternatives Considered

| Alternative | Why rejected |
| --- | --- |
| Several personas the user picks from | The user has to choose the right front door, which the requirements want to avoid |
| Handoffs, where a specialist takes over the chat | It is unclear who speaks and whose permissions apply, and the specialist sees the whole conversation |
| Agents that edit their own prompt and tools | A document or tool result could talk an agent into giving itself more access |

## References

- [Idea](../product/idea.md) and [product requirements](../product/requirements.md)
- [OpenAI Agents SDK](https://openai.github.io/openai-agents-python/) on agents as tools and handoffs
