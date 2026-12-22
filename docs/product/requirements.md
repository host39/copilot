# Product Requirements

## Product Promise

Copilot is a self-hosted assistant for work and home life. Its job is to turn a request into an answer or a completed action across tools, not just generate a chat reply. It should be useful for personal projects and home automation, in the phone and desktop chat experiences already underway. Local inference is the intended direction once hardware is available. A voice-first home device, possibly with a display, is a later surface rather than a requirement for the chat product.

## Who the User Talks To

- **Assistant:** The default person-facing entry point. The user can ask about their life without needing to know which tool or domain owns the answer. It decides where to route work, can work with general experts directly, and can create agents or experts as needed. Start from one assistant; revisit multiple personas only if they make real workflows clearer rather than requiring the user to choose the right front door.
- **Agent:** A coordinator for a bounded domain such as fitness. It has its own context, files, artifacts and specialists. It can break work into steps, request help and follow up on results. An agent should not quietly inherit other domains' information or privileges; if it needs cross-domain help it goes through the assistant. Whether an agent can change its own prompt and tools is a decision to settle, not assumed permission.
- **Expert:** A narrow specialist such as Notion, a web researcher, a document retrieval worker, or a fitness tracker. It should know enough to do its job but cannot alter its own instructions or tools. A domain can reuse an existing expert, tailor a copy or keep a specialist private to that domain. The user can also talk directly to an agent or expert when that is the clearest route.

### Additional Project Details

- Assistant: user's representative and normal entry point. Routes requests across domains, can add tools, create agents and experts, and call its general experts directly (e.g. general Notion lookup or Taskies work after adding that MCP server). It can create a specialist on request or when useful.
- Agent: the former project coordinator concept. An isolated domain workspace with system prompt, context files, uploaded files, artifacts, and its own tools. It manages its context, assigns work, receives replies, and can reuse/copy a general expert, narrow it, or make a private expert only callable through that agent. Cross-domain access or messaging goes through the assistant, which can allow or deny it. Decide whether an agent can change its own prompt/tools or must ask the assistant; both options were discussed.
- Expert: tentative name, also called sub-agent or subject-matter expert. A narrow worker with fixed tools and prompt that it cannot change. It can ask its parent for help. Examples: Notion expert with workspace context and its MCP tools; web researcher; RAG expert that ingests, updates, removes and retrieves documents in the background. In a hub-and-spoke exchange, a specialist needing another specialist's data asks its domain agent to broker it rather than getting broad access.
- File a design decision, if not already tracked, on one assistant versus multiple personas. Discuss with the owner at implementation; compare the Claude/OpenAI multi-persona examples raised in the recording and justify any added complexity. Confirm final specialist terminology.

## End-to-End Experiences

- **Log a meal:** The user tells Copilot what they ate. The assistant routes the request to Fitness; Fitness determines what the tracker needs; the tracker expert updates it. The user can tell what was done, and the tracker expert does not need unrelated project or personal files.
- **Find and use context:** The assistant can query Notion or request help from a researcher. A document expert can keep an index current as the owner's documents change and retrieve relevant material on request. A specialist that needs material from another specialist asks its coordinator, rather than receiving broad tool access by default.
- **Act in the home lab:** The user can control an authorized Home Assistant action, such as turning on a light, or use supported host39 tools from the same conversation. Adding an integration should make its capability available where useful without loading every tool into every conversation.

### Additional Project Details

- The current partial build has chat, with phone and desktop interfaces in progress. Connect host39 apps and third-party services, e.g. Notion via MCP and Home Assistant to turn on a light. Consider dedicated, locally backed Alexa-like hardware later: always-listening where enabled, possibly a screen or tablet form factor.

## Long-Running Conversations and Oversight

- Continue a conversation beyond a single model context window without requiring the user to start over. If the chat is near a soft limit, compact when the user steps away; if it is about to hit the hard limit, compact and then resume. Prioritize continuity, speed and answer quality. The numbers in the recording are examples, not thresholds the product must use.
- Let users see specialist activity and available history, and compact or delete what they no longer need. Decide what raw history survives compaction, for how long, and what useful record remains after removal.
- An optional optimizer should be off by default. If enabled, it can examine opted-in chats, prompts, failure patterns and speed, suggest improvements and reduce stale history under a configurable budget. Decide which adjustments it may apply and which should be reviewed. Ordinary chat should not depend on enabling it.

### Additional Project Details

- Let the human talk directly to any tier and inspect expert activity/history where available, with controls to compact, delete or remove history. Example: Assistant sends a nutrition update to Fitness; Fitness formats it; the tracker expert updates the tracker via its MCP integration.
- Research model-specific quality and latency before selecting limits. Compact automatically at a soft threshold when the user is idle or leaves the chat; at the hard threshold compact immediately and then continue. Illustrative numbers only: 600k soft, 900k–1M hard, and leaving a 750k chat triggers background compaction. Support long-running conversations without requiring a reset. Consider stats the assistant can inspect and a specialist that can tune limits/prompts for speed and accuracy.
- Consider a scheduled optimizer in settings, disabled by default. It can review chats, prompts, context sizes and speed across tiers, find failures, report them to the assistant for discussion or adjustment, and compact/archive/remove obsolete chat data. Decide raw-chat retention after compaction. Consider a configurable storage cap (3 GB was illustrative) or performance trigger; do not assume indefinite message retention.

## What to Validate

A new request routes to the right domain without extra user work; an expert cannot access an unrelated domain; a conversation still makes sense after compaction; and the user can distinguish what an agent suggested from what it actually did. Keep choices about orchestration, model thresholds, interfaces and storage open for further investigation.
