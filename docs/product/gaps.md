# Requirements and Gaps

Where each part of [the requirements](./requirements.md) stands, checked against the code and the issues on 2026-12-22. "Built" means it works in the repository now.

## Requirements

| Requirement | State | Where |
| --- | --- | --- |
| Assistants as the entry point | Built | One is built in, and the user adds others with their own name, personality, and instructions ([ADR-016](../adr/016-several-assistants.md)) |
| The assistant routes work to agents and experts | Open | [#24](https://github.com/host39/copilot/issues/24) |
| Isolated domain agents with their own context, files, and tools | Open | [#24](https://github.com/host39/copilot/issues/24). Projects already hold instructions, files, and tools |
| Reusable and private experts, and talking to them directly | Open | [#25](https://github.com/host39/copilot/issues/25) |
| Log a meal through Fitness and a tracker | Open | [#26](https://github.com/host39/copilot/issues/26) |
| Notion, Home Assistant, and host39 apps in a chat | Partly built | Any MCP server connects today, with sign-in and approvals. Use through specialists is [#26](https://github.com/host39/copilot/issues/26) |
| Tools do not load into every conversation | Partly built | Tools are chosen per project and chat. Loading by need is [#24](https://github.com/host39/copilot/issues/24) |
| Find context in documents, kept current | Partly built | Text files are searched by word ([ADR-009](../adr/009-memories-and-search.md)). PDF and Word files are read, searched, and cited by page or heading where the operator turns it on, and also searched by meaning with an embedding model and `pgvector` ([ADR-012](../adr/012-optional-rag.md)). Scanned pages are read by a vision model the operator names |
| Remember things about the user and a project | Open | [#14](https://github.com/host39/copilot/issues/14) |
| Answer across chats and memories | Open | [#15](https://github.com/host39/copilot/issues/15) |
| Go on past the context window, soft and hard limit | Built | [#18](https://github.com/host39/copilot/issues/18) |
| Compact or delete history | Built | Summaries with dated notes that the user can read, correct, and delete, and whole chats. Deleting single messages is not planned |
| See specialist activity and history | Open | [#24](https://github.com/host39/copilot/issues/24), [#25](https://github.com/host39/copilot/issues/25) |
| Optional optimizer, retention, and a storage cap | Built | Settings, Retention removes unused chats, summarized messages, and chats above a size, all off by default ([ADR-015](../adr/015-retention-and-optimizer.md)). Settings, Usage shows the speed, cost, and failures of answers, and models may read them when the user allows it. Settings, Review has a model read picked chats and write a report that changes nothing |
| Phone and desktop chat | Built | Web app, Linux app, and Android app, with the same chats, tools, and approvals. The Linux app can also run tool servers on the user's computer |
| Local inference | Partly built | Ollama, llama.cpp, vLLM, and LiteLLM connect. Hardware advice is in [Local Models and Voice Hardware](./local-inference.md) |
| Voice-first home device | Later | Home Assistant's device first ([recommendation](./local-inference.md#voice)) |

## Overlaps to Avoid

- [#13](https://github.com/host39/copilot/issues/13) and [#27](https://github.com/host39/copilot/issues/27) share one retrieval layer. #13 builds it, #27 adds the document expert on top.
- [#15](https://github.com/host39/copilot/issues/15) is the read-only start of [#25](https://github.com/host39/copilot/issues/25): the named agent should become an expert, not a second kind of thing.
- [#26](https://github.com/host39/copilot/issues/26) needs no new connector code for services with an MCP server. Its live checks need the owner's Notion and Home Assistant.
- [#47](https://github.com/host39/copilot/issues/47) installs tool servers through the existing tool server service, with the same approvals.

## Gaps Without an Issue

None that block a planned issue.
