# Requirements and Gaps

Where each part of [the requirements](./requirements.md) stands, checked against the code and the issues on 2026-12-22. "Built" means it works in the repository now.

## Requirements

| Requirement | State | Where |
| --- | --- | --- |
| Assistants as the entry point | Built | One is built in, and the user adds others with their own name, personality, and instructions ([ADR-016](../adr/016-several-assistants.md)) |
| The assistant routes work to others | Open | [#24](https://github.com/host39/copilot/issues/24) |
| Isolated domain agents with their own context, files, and tools | Open | [#24](https://github.com/host39/copilot/issues/24). Assistants and agents already hold instructions, files, and tools |
| Reusable and private agents, and talking to them directly | Open | [#25](https://github.com/host39/copilot/issues/25) |
| Log a meal through Fitness and a tracker | Built | The [smoke test](../../scripts/tests/mockllm/README.md#routed-tools) checks approval and the result with a local tracker |
| Notion, Home Assistant, and host39 apps in a chat | Partly built | The assistant delegates to agents using MCP. Local checks cover a simulated Notion lookup on Auto and an approved virtual light in Home Assistant. Live checks are [#145](https://github.com/host39/copilot/issues/145) |
| Tools do not load into every conversation | Partly built | Tools are chosen per assistant, agent, and chat. Loading by need is [#24](https://github.com/host39/copilot/issues/24) |
| Find context in documents, kept current | Partly built | Text files are searched by word ([ADR-009](../adr/009-memories-and-search.md)). PDF and Word files are read, searched, and cited by page or heading where the operator turns it on, and also searched by meaning with an embedding model and `pgvector` ([ADR-012](../adr/012-optional-rag.md)). Scanned pages are read by a vision model the operator names |
| Remember things about the user and an assistant | Open | [#14](https://github.com/host39/copilot/issues/14) |
| Answer across chats and memories | Open | [#15](https://github.com/host39/copilot/issues/15) |
| Go on past the context window, soft and hard limit | Built | [#18](https://github.com/host39/copilot/issues/18) |
| Compact or delete history | Built | Summaries with dated notes that the user can read, correct, and delete, and whole chats. Deleting single messages is not planned |
| See specialist activity and history | Open | [#24](https://github.com/host39/copilot/issues/24), [#25](https://github.com/host39/copilot/issues/25) |
| Optional optimizer, retention, and a storage cap | Built | Messages go 90 days after they were written, once notes cover them, and closed threads after 7 days. Settings, Retention changes the days, or keeps everything, and can limit the size ([ADR-017](../adr/017-lasting-chats.md)). Settings, Usage shows the speed, cost, and failures of answers, and models may read them when the user allows it. Settings, Review has a model read picked chats and write a report that changes nothing |
| Phone and desktop chat | Built | Web app, Linux app, and Android app, with the same chats, tools, and approvals. The Linux app can also run tool servers on the user's computer |
| Local inference | Partly built | Ollama, llama.cpp, vLLM, and LiteLLM connect. Hardware advice is in [Local Models and Voice Hardware](./local-inference.md) |
| Voice-first home device | Later | Home Assistant's device first ([recommendation](./local-inference.md#voice)) |

## Overlaps to Avoid

- [#13](https://github.com/host39/copilot/issues/13) and [#27](https://github.com/host39/copilot/issues/27) share one retrieval layer. #13 builds it, #27 adds the document agent on top.
- [#15](https://github.com/host39/copilot/issues/15) is the read-only start of [#25](https://github.com/host39/copilot/issues/25): it should become an agent, not a second kind of thing.
- [#26](https://github.com/host39/copilot/issues/26) needs no new connector code for services with an MCP server. Its [local checks](../../scripts/tests/mockllm/README.md#routed-tools) run without the owner's accounts.
- [#47](https://github.com/host39/copilot/issues/47) installs tool servers through the existing tool server service, with the same approvals.

## Gaps Without an Issue

None that block a planned issue.
