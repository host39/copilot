# Features

## Scope and Shared Rules

Copilot is a self-hosted assistant for work and the homelab. The operator runs the server and chooses shared AI connections and optional features. Account holders use a browser, Linux desktop application or Android client. An assistant is a general or domain-specific conversation persona; an agent is a narrow worker with its own tools and instructions. Edit, review, approval, data ownership and deletion are attributable to the signed-in person. A tool setup or model choice grants no wider access than its configured owner, current sharing, policy and active connection.

## Feature Index

| ID | Outcome | Status |
| --- | --- | --- |
| [F-001](#f-001-create-accounts-and-sign-in-to-a-self-hosted-server) | Create accounts and sign in to a self-hosted server | Supported |
| [F-002](#f-002-use-copilot-on-browser-linux-and-android) | Use Copilot on browser, Linux and Android | Supported |
| [F-003](#f-003-configure-operator-owned-ai-connections-and-visibility) | Configure operator-owned AI connections and visibility | Supported |
| [F-004](#f-004-send-attachments-generate-images-and-use-voice) | Send attachments, generate images and use voice | Supported |
| [F-005](#f-005-adopt-the-shared-account-recovery-flow) | Adopt the shared account recovery flow | Required |
| [F-006](#f-006-configure-and-talk-to-assistants-and-agents) | Configure and talk to assistants and agents | Supported |
| [F-007](#f-007-start-enter-pin-and-fork-chat-threads) | Start, enter, pin and fork chat threads | Supported |
| [F-008](#f-008-stream-stop-retry-and-search-chats) | Stream, stop, retry and search chats | Supported |
| [F-009](#f-009-compact-close-and-recover-long-conversations) | Compact, close and recover long conversations | Supported |
| [F-010](#f-010-apply-retention-and-inspect-usage) | Apply retention and inspect usage | Supported |
| [F-011](#f-011-search-document-and-memory-context) | Search document and memory context | Supported |
| [F-012](#f-012-delegate-work-to-eligible-assistants-and-agents) | Delegate work to eligible assistants and agents | Supported |
| [F-013](#f-013-search-permitted-chats-and-use-durable-memories) | Search permitted chats and use durable memories | Supported |
| [F-014](#f-014-connect-and-approve-remote-mcp-tools) | Connect and approve remote MCP tools | Supported |
| [F-015](#f-015-finish-remote-tool-oauth-sign-in-safely) | Finish remote tool OAuth sign-in safely | Supported |
| [F-016](#f-016-share-model-and-tool-access-deliberately) | Share model and tool access deliberately | Supported |
| [F-017](#f-017-run-approved-stdio-programs-on-server-or-linux-desktop) | Run approved stdio programs on server or Linux desktop | Supported |
| [F-018](#f-018-schedule-a-task-and-distinguish-its-result) | Schedule a task and distinguish its result | Supported |
| [F-019](#f-019-browse-install-and-update-marketplace-plugins) | Browse, install and update marketplace plugins | Supported |
| [F-020](#f-020-allow-a-wasm-plugin-on-a-particular-device) | Allow a WASM plugin on a particular device | Supported |
| [F-021](#f-021-complete-verified-specialist-and-plugin-provider-workflows) | Complete verified specialist and plugin provider workflows | Required |
| [F-022](#f-022-enable-native-device-only-private-mode) | Enable native device-only private mode | Supported |
| [F-023](#f-023-use-encrypted-data-ai-and-tools-locally) | Use encrypted data, AI and tools locally | Supported |
| [F-024](#f-024-sync-and-restore-private-records-across-devices) | Sync and restore private records across devices | Supported |
| [F-025](#f-025-turn-off-private-mode-through-an-authorized-device) | Turn off private mode through an authorized device | Supported |
| [F-026](#f-026-bring-private-mode-to-the-approved-current-rsauth-contract) | Bring private mode to the approved current RSAuth contract | Required |
| [F-027](#f-027-validate-complete-routed-and-cross-chat-workflows) | Validate complete routed and cross-chat workflows | Required |

## Accounts, Apps and Model Connections

### F-001 Create accounts and sign in to a self-hosted server

**Supported**. The first account is administrator. The operator can disable registration (default), require approval or open it. RSAuth password sign-in is bound to the configured public URL and protected by rate and lockout rules, with previously signed-in devices given their own allowance. An administrator creates or resets another account with a single-use link for password setup. Users see the sessions allowed for their account and can sign out. Ended sessions cannot read private chats or open tool approvals. Restore a server by running restore cleanup before allowing access so ended sessions and affected authorizations remain ended.

### F-002 Use Copilot on browser, Linux and Android

**Supported**. The browser app is installable on eligible clients; sealed private mode is native-only. Linux ships a Debian package and AppImage, and Android an arm64 APK where release artifacts are available. Use the same server scope and accessible chats across ordinary clients. The web PWA can open its shell while offline and show retry, but does not cache private server responses; a released update offers reload instead of interrupting drafts. Layout includes wide-screen sidebar collapse saved on-device, mobile drawer, Settings and search overlays, account controls and an on-device accent. Keyboard shortcuts include search, new thread, Settings, model selection, copy and stopping an answer. Reduced motion disables animated loading.

### F-003 Configure operator-owned AI connections and visibility

**Supported**. Supply a designated connection set with provider endpoint, adapter, model list or discovery, credentials and optional headers. Connect named hosted providers or supported local/self-hosted endpoints such as Ollama, llama.cpp, vLLM or LiteLLM; no specific external account is mandatory. A default is identified by connection/model. Allow a connection for everyone or only explicitly selected users, including administrator accounts where applicable. The picker shows eligible models; invalid, removed, ungranted or non-chat models refuse the corresponding action. Refresh a model list without exposing keys. Show reason levels only as the selected model supports.

### F-004 Send attachments, generate images and use voice

**Supported** with appropriate models. Attach permitted documents or images to a turn. Compatible image models generate images and retain them with the chat, where the next prompt can send them for editing. The Files tool is enabled by default and can create downloadable text outputs such as Markdown, CSV, JSON or code without a separate approval. Disable it in the thread or persona. Default conventional upload and storage caps are 25 MB per file and 1 GB per user. Push-to-talk records 16 kHz WAV clips up to five minutes for models accepting audio, and supported spoken replies are saved as WAV. Hide or decline unsupported audio/image capabilities, such as audio for Claude models. Turning off a generated reply or changing providers never retries through an unrelated provider without user choice.

### F-005 Adopt the shared account recovery flow

**Required**. Add the approved shared RSAuth recovery methods and screen/error states when the required contract is available. Test an eligible account recovering through a method it enrolled, and reject expired or wrong proof. Resetting ordinary account access must not silently recover an unavailable device-only vault key.

## Assistants, Agents and Long Conversations

### F-006 Configure and talk to assistants and agents

**Supported**. Begin with one built-in assistant, and add or rename others with personality, instructions and optional emoji. Each assistant or agent screen can configure model, reasoning, files, tools, plugins, memories and schedules when enabled. Choosing no assistant opens the first. Directly enter a privileged assistant's main thread or a nonprivileged assistant/agent's list. Changes to one agent's context do not add files or tools to the others. Optional features are controlled at build, server and user settings level; unavailable capabilities are hidden.

### F-007 Start, enter, pin and fork chat threads

**Supported**. A privileged assistant has one persistent main thread, created as needed. Separate threads represent topics. Start directly, or copy one question and answer with Continue in Thread. Privileged assistants can offer a new thread in a user turn, name recent open threads and present a thread card without automatically moving messages. Thread cards show state and recency; archived subjects appear where applicable. Pin and rename scopes as the owner. Fork copies a whole chat or through a selected message, with settings, attachments and prior results, records origin and closes previously waiting tool approvals as denied. Copies count toward storage, and the original remains available. Clear a main thread without deleting its persistent identity. Undo, Restore or a new message reopens a closed thread and removes its closing notes so the next closure can regenerate them. Test reopening the first assistant and finding the same main thread.

### F-008 Stream, stop, retry and search chats

**Supported**. Start a turn using the active model, stream assistant output, close a tab and reattach from another authorized device. Stop a running answer, Continue where eligible, retry failed work and regenerate or edit/resend from eligible turns. Regenerating an earlier answer in a normal thread replaces subsequent history there; in the permanent main thread only the last question is eligible. Open with newest 20 turns and pull earlier pages or open a matching search position. Search matches owned content; another user cannot read or mutate the chat. Deleted chats cannot appear in results. Show errors such as missing models and unread/approval state.

### F-009 Compact, close and recover long conversations

**Supported**. The default budget for messages sent to the model is 50,000 tokens or a smaller model window; user setting allows 10,000 to 1,000,000. Begin background compaction above 75% after a minute of inactivity, or immediately at a hard limit. Use the answering or eligible default model under that thread's connection. The summary replaces earlier context but original messages remain until separate retention. Failed compaction falls back to the fitting latest messages. Thread closing writes persistent notes and retries failed work hourly. Autoclose idle threads after 14 days or eligible handed-off work after one day; main, pinned, active, or approval-waiting threads do not auto-close. Closed threads can be restored during seven days; old approvals do not return. Delete only when notes cover the needed history. Test a closed thread that has a failed summary and check original messages stay.

### F-010 Apply retention and inspect usage

**Supported**. Settings offers per-account retention, retain all, and a storage limit. Default policy prunes raw messages only after they are covered by notes and 90 days old, and ages closed covered threads after 7 days; surviving notes remain searchable with source context. Users can inspect and correct or delete notes and delete entire chats. Usage includes response time, context, external costs and failures. Answer Details shows requested and actual model, safe endpoint origin, sent tags, timer to first token and total time, tokens, gateway details, cost and call ID when available. Reported cost wins over configured estimates. Request Settings can inherit the connection’s LiteLLM tags, send a custom list or send none; use up to 16 distinct ASCII tags of 1–64 characters, via the x-litellm-tags header. A user can opt in to let a model inspect usage or review chosen chats; Review defaults off and can run weekly on selected sources within its token budget. Each report includes the reviewed material as an attachment and changes neither prompts nor content. Test storage reaching the cap without blocking authorized deletions.

### F-011 Search document and memory context

**Supported** at the documented available levels. Ask about plain text by keyword. Structured retrieval needs the server feature and the user’s Documents setting. Read eligible PDF and Word files, up to the configured limits (defaults 100 MiB, 5,000 PDF pages and 16 MiB extracted text), cite PDF pages or document headings, and optionally search by meaning with a selected embedding model and pgvector. A named vision model can read scanned pages; above 20 unrecognized pages by default, show estimated cost and wait for Read Scans. Show reading status and Try Again after failure. Changing an embedding model while files wait requires operator confirmation before sending their text under the new configuration. Reindex when needed and avoid citing removed or unowned material. Persona memories and retained notes stay in their allowed scope. Broad cross-chat memory actions remain a separate requirement.

### F-012 Delegate work to eligible assistants and agents

**Supported** with Ask Assistants and Agents enabled. A privileged assistant can ask other assistants and shared agents; a nonprivileged assistant asks its own agents or shared agents; agents cannot delegate. A handed-over job uses its own thread, instructions, authorized files and tools. Approvals wait within that thread and Activity lists delegated work. Privileged assistants can propose administrative changes; users approve them and control privileges. Test an agent refusing to delegate and a permitted coordinator delegating without sharing the source thread’s private files.

### F-013 Search permitted chats and use durable memories

**Supported** when search and memory are enabled. Set per-chat access to none, selected chats, its persona’s chats, or all eligible owned chats. Read and cite relevant owned threads, notes and files; a user can disable a memory for one thread and accept a proposed memory only when configured. Each persona or user memory collection allows up to 50. Delete or correct a retained note and confirm later search respects the change. Full workflow validation follows F-027.

## Tools, Schedules and Plugins

### F-014 Connect and approve remote MCP tools

**Supported**. Configure an eligible Streamable HTTP server, with no auth, restricted headers or bearer credential, or supported OAuth. Discover tools and choose Off, Ask or Auto per tool. A changed tool list triggers explicit review and keeps asking until the accepted revision is current. Approval cards show actual tool name and arguments; deny or approve once, and optionally approve for a finite thread, ending that approval on close. The main thread has no perpetual approve-for-thread option. A revoke or role change stops newly unauthorized calls or answers. Test changing the exposed tool list after review and verify the prior consent does not authorize it.

### F-015 Finish remote tool OAuth sign-in safely

**Supported**. Discover compatible authorization and use PKCE with registered client, eligible client document or dynamic registration. Bind a configured client to its authorization origin. Store and refresh the tokens only after the signed-in owner confirms the browser flow. Linux and Android use the system browser, a same-server/app return link and an available code fallback within 20 minutes; a different account does not see usable link/code. Show Signed In, Expired or Needs Sign-In, and allow sign-out. A first-party settings screen can finish by link or by copying the returned one-use confirmation code. Private-account local OAuth follows F-023.

### F-016 Share model and tool access deliberately

**Supported** for administrators of ordinary accounts. Grant tool servers to everyone or selected users; the viewer sees authorized names, tools and approval policy, but never the owner's token, address, headers or program. Their OAuth or manual credentials are personal unless the administrator explicitly shares credentials. A shared server stops serving others if its administrator owner is disabled or loses role; another active administrator can take over by saving. Access revocation stops dependent runs and prevents use through assistants or direct calls. Verify a revoked user cannot send with the tool or regenerate through it.

### F-017 Run approved stdio programs on server or Linux desktop

**Supported**. When operator enables server stdio, an administrator can save the explicit command and secret variable names after reviewing them. Run directly without shell, isolated to its working directory and supplied variables, per turn, with a 30-second start bound and process cleanup. Recheck administrator status before every run. Linux desktop users can authorize a program on their computer even if server stdio is off; actual command and credential values stay on that computer. Eligible ordinary chats on other clients can use those tools only while the authorized host is connected. Android cannot run local stdio programs. Test closing the Linux host and see its remote tools become unavailable.

### F-018 Schedule a task and distinguish its result

**Supported**. Set a cron schedule in the owner's time zone and choose what to do when more than one hour late, once or skip. Owner reviews AI-proposed schedules. Each run uses a distinct thread. A privileged assistant receives a linked result, failure or approval request in its main conversation, while Nothing to report stays silent. Nonprivileged assistants and agents keep their own run threads. On private accounts, an open and synchronized device claims each run once. Linux can stay open after closing the window; Android runs while on-screen and should not be relied upon for precise background scheduling. Verify two devices online do not perform one private scheduled action twice.

### F-019 Browse, install and update marketplace plugins

**Supported**. Add one or more marketplace JSON URLs or direct repositories. Review origin, type, description and content before installation. Skill provides on-demand instructions, Rule persistent instructions, Workflow defined steps, MCP a connected tool server and WASM an on-device tool server. Assign installed plugins to chosen assistants or agents, and inspect provenance and changes before enabling updates. Failed update retains prior version, tools, credentials and module together. Removing a plugin withdraws its capability.

### F-020 Allow a WASM plugin on a particular device

**Supported** in compatible browser, Linux and Android hosts. Review declared tools, allowed network/service access and secrets, then authorize the exact module digest on the current device. An upgrade needs new approval on every device. Browser plugin access uses HTTPS and the target service must allow the exact Copilot origin by CORS. Only eligible tools are callable, with approval policy still in force. The module and secret access remain local where the mode requires it; return values can be visible to Copilot and its selected model. Native hosts keep secrets in system secure storage; browser-hosted credentials are forgotten when Copilot closes. Signing out clears them; resetting local plugin data or withdrawing trust ends access. Test installing a plugin on one device and verify a second needs its own approval. Plugin private-browser sign-in behavior remains subject to the exact supported host/contract.

### F-021 Complete verified specialist and plugin provider workflows

**Required**. Exercise Notion and Home Assistant with appropriately authorized real accounts, and verify the private browser sign-in handoff for plugins through the approved kit contract, including expiry, user consent and originating account checks. The existing generic MCP/OAuth workflow and local plugins remain independent.

## Device-Only Encryption

### F-022 Enable native device-only private mode

**Supported** on Linux and Android, off by default. Create the account key using RSAuth vault, record the recovery key and stop shared tool ownership if it prevents migration. Freeze plaintext writes and schedules and stop active answers during sealing. Native app uploads encrypted records/files, verifies completeness and removes plaintext in the successful finish. Interrupted transitions can be completed or undone from an authorized device; never drop both complete copies. Ordinary personal server endpoints return 422 ENCRYPTION_REQUIRED and the browser cannot open the account after enabling. Server metadata still includes ownership, sizes, record kinds and times. Earlier backups can retain earlier plaintext. Test aborting before finish and verify the previous complete data survives.

### F-023 Use encrypted data, AI and tools locally

**Supported**. An enrolled device unlocks through password, passphrase or recovery key, then stores the key in the OS secret store and keeps an encrypted local database. Offline changes sync later. Private mode uses the account's own model connections, its own tools and local document extraction/search. Server-shared tools and server stdio are unavailable. A locally authorized program stays on its device. OAuth token handling stays on-device; native loopback callback uses port 47823, open for at most ten minutes. If that port is occupied or the server rejects the redirect, show the sign-in failure. Schedules require a synchronized device connected to the server, though ordinary local operations can continue offline.

### F-024 Sync and restore private records across devices

**Supported**. Changes carry record version and key ID. Fetch newer records when the server rejects a stale write. Deletion wins for normal conflicts; threads preserve independent answers, reopen on newer activity and keep unaffected notes during summary reconciliation. Restore a locally used thread that another device aged out into a new thread as appropriate. Warn before using a replaced key or when an already-known encrypted account unexpectedly claims to be plaintext; never silently downgrade. Test two offline devices making different thread edits and confirm uncovered messages survive synchronization.

### F-025 Turn off private mode through an authorized device

**Supported**. Upload plaintext in a staging phase while maintaining sealed records. Complete in one transaction only after record and file validation, and remove the vault key after the transition is authorized. Other devices ask whether turning it off was intentional. Up to 20 restored schedules stay active; extra ones are disabled. More than 100 assistants/agents prevents migration until reduced. Private-provider settings do not become normal server connections. A full storage allowance can still synchronize deletions or turn encryption off. Test an interrupted migration with a missing file and verify sealed data stays readable on the authorized device.

### F-026 Bring private mode to the approved current RSAuth contract

**Required**. Update private-mode account/vault handling and close the owner-approved compatibility gaps with explicit upgrade, recovery and stale-device cases. Keep schedules and other server work unavailable in private mode. When ending it, require recent sign-in before deleting the key after validated plaintext restoration; a different device must ask for confirmation if the server claims private mode ended. Keep server-side encryption of ordinary chat records as a separate paused decision, without promising it through this work.

### F-027 Validate complete routed and cross-chat workflows

**Required.** Verify logging a meal through Fitness and a real tracker, authorized Notion and homelab use, and continuity across compacted/closed threads with the intended model. Include cases where a specialist must refuse unrelated data or tools, and make it possible to trace whether each step ran or was only proposed. The shipped routing and cross-chat mechanics are in F-012 and F-013.

## Open Questions

- F-012, F-013 and F-021. Confirm orchestration/delegation semantics, specialist memory use, private plugin sign-in handoff and live Notion/Home Assistant end-to-end behavior. Validate long-thread notes with a real model.
- F-017 and F-020. Verify device-specific application lifecycle and trusted plugin behavior on physical phone and desktop, especially private Android OAuth background behavior.
- F-022 to F-026. Confirm exact upgrade compatibility with RSAuth recovery and device vault changes, and the owner decision for ordinary-chat at-rest encryption. Decide shared sign-in conflict and key replacement UX for devices that become stale during long outages.
- Operational model benchmarks, local inference hardware and voice-first hardware remain open research. Local inference-compatible endpoints are already supported through F-003.
