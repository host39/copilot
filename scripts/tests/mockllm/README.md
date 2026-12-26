# mockllm

A scriptable fake model server for trying Copilot by hand and for the smoke test (`scripts/tests/smoke.sh`). It speaks every wire format Copilot's adapters use (OpenAI's Chat Completions and Responses APIs, and Anthropic's Messages API) and serves a tiny MCP server, all on one port. Words in the last user message decide what it answers, so every path of the chat view (streaming, reasoning, tool calls with approvals, refusals, provider errors, broken streams, spoken replies) can be reached without a real key.

Dev only: no Copilot crate depends on it (`pnpm boundaries`), the release build never compiles it, and the image never contains it.

## Run It

```bash
make mockllm       # http://127.0.0.1:4010, key "fake-key"
```

`GET /health` answers `ok`. Each answer logs one line (`mockllm.openai.answered`, `mockllm.anthropic.failed`, `mockllm.mcp.called`, `mockllm.litellm.proxied`, ...).

## Connect Copilot

Add one connection per format (or both) to `apps/api/providers.toml` and restart the API:

```toml
[[connection]]
id = "fake"
preset = "custom"
api = "responses"
base_url = "http://127.0.0.1:4010/v1"
api_key = "fake-key"

[[connection]]
id = "fake-claude"
preset = "custom"
kind = "anthropic"
base_url = "http://127.0.0.1:4010"
api_key = "fake-key"
```

Leave `api` out to use Chat Completions. The server is on loopback, so `ALLOW_PRIVATE_NETWORK` must not be `none`. Each connection lists five models:

| Model | OpenAI-compatible reports | Anthropic reports |
| --- | --- | --- |
| `fake-chat` | images, PDFs, tools | images, PDFs |
| `fake-reasoner` | images, PDFs, tools, reasoning | images, PDFs, adaptive thinking with low, medium, and high effort |
| `fake-audio` | text and audio in, text and audio out, tools | images, PDFs (Claude models have no audio, and Copilot locks it) |
| `fake-artist` | text, images, and PDFs in, text and images out, tools | images, PDFs (Claude models do not draw) |
| `fake-image` | text and images in, only images out: Chat Completions answers `404`, the Images API draws | images, PDFs |

Three more mounts serve the same models for checks of their own.

- `/chat-only` (base URL `http://127.0.0.1:4010/chat-only/v1`): the model list and Chat Completions without the Responses API, so `POST /chat-only/v1/responses` answers `404`.
- `/access` (base URL `http://127.0.0.1:4010/access/v1`, or `http://127.0.0.1:4010/access` for the Anthropic format): every model route behind a stand-in for Cloudflare Access, which answers `403` unless the request carries the custom headers `CF-Access-Client-Id: fake-access-id` and `CF-Access-Client-Secret: fake-access-secret`.
- `/litellm` (base URL `http://127.0.0.1:4010/litellm/v1`, or `http://127.0.0.1:4010/litellm` for the Anthropic format): every model route answered as a [LiteLLM proxy](https://docs.litellm.ai/docs/proxy/response_headers) answers. A successful answer carries `x-litellm-call-id` (`litellm-<request id>`), `x-litellm-model-id: mockllm-deployment-1`, `x-litellm-model-api-base: https://upstream.mockllm.invalid/v1`, `x-litellm-model-group` (the requested model), `x-litellm-attempted-fallbacks: 1`, `x-litellm-attempted-retries: 0`, `x-litellm-overhead-duration-ms`, `x-litellm-response-duration-ms`, `x-litellm-response-cost: 0.0001`, `x-litellm-version`, and the request's `x-litellm-tags` echoed back. Its body names the upstream's model (`upstream/<requested>`, so the served model differs from the requested one), and its usage reports cached tokens (half the prompt, rounded up; on the Anthropic format `cache_read_input_tokens` equal to `input_tokens`) and, on the OpenAI-compatible formats, a `cost` of 1 dollar per million prompt tokens and 4 per million output tokens, which differs from the header's. Streamed Chat Completions always end with usage there, as with LiteLLM's `always_include_stream_usage` (`general_settings`). A whole answer always reports its `usage.cost`; a streamed one only when the request sends `x-litellm-include-cost-in-streaming-usage: true`, as a real proxy without `include_cost_in_streaming_usage: true` under `litellm_settings` answers. Copilot sends that header with every answer request to an own server (the `custom` preset), never to a hosted provider. A real proxy may also send no `x-litellm-response-cost` on a stream; Copilot then estimates the cost when the model has a `price`. `GET /litellm/v1/model/info` lists the deployments, so `mockllm-deployment-1` is named `Mock Routed Model`. Failures pass through without the LiteLLM headers.

`POST /v1/images/generations` (JSON) and `POST /v1/images/edits` (a form with `image[]`) take `fake-image` and answer with one PNG as `b64_json` with usage. Of the keywords only `failed <status>` counts there.

`POST /v1/embeddings` has one model, `fake-embedding`, which no list names. The same words give the same vector, and texts that share words are close. It takes `dimensions` from 1 to 4096 (default 768).

Every model reports a 128,000-token context window and 8,192 output tokens. For tools, add a tool server in Settings, Tool servers, with the URL `http://127.0.0.1:4010/mcp`. Test lists `echo` (answers with its `text`) and `add` (answers with the sum of `a` and `b`).

## Routed Tools

With the [development setup](../../../docs/DEV.md) and Postgres running, use `bash scripts/tests/smoke.sh` from the repository root. The test creates a temporary database and sends the assistant's requests through two agents. Each gets one MCP server, with Ask as the default.

| Agent | Local server | Tool and input | Expected result |
| --- | --- | --- | --- |
| Fitness | `/tracker/mcp` | `log_meal {"meal":"oatmeal"}` | Waits in Fitness's chat for approval, then reports “Logged oatmeal for breakfast.” |
| Notes | `/notion/mcp` | `lookup_page {"title":"Trip plan"}` | With Auto set for this lookup, the assistant reports the 09:30 train in one turn |

Both servers give fixed answers. To include a real Home Assistant server, run this with Docker running locally and curl 7.82 or newer.

```bash
SMOKE_HOME_ASSISTANT=1 bash scripts/tests/smoke.sh
```

The test starts Home Assistant 2026.5.4 on a random loopback port with a [virtual lamp](../home-assistant.yaml). It creates a temporary account, enables the built-in MCP server at `/api/mcp`, and gives the Home agent only `HassTurnOn` on Ask. Home Assistant must report the lamp off while the call waits and on after approval. The container and its configuration are removed on exit. Checks with the owner's accounts are tracked in [#145](https://github.com/host39/copilot/issues/145).

## Keywords

Words match whole and in any case; punctuation around them is ignored. Only the newest message counts: Copilot leaves a refused answer (and a failed one without text) out of the next request, so its prompt merges into the next user message, and the fake reads the last text of the last user message and the attachments after it. Text Copilot writes for a file (an inlined text file, `<file name="...">`, or a notice such as `[audio "clip.wav" omitted: ...]` or `[file "a.txt" was deleted]`) counts as an attachment, not as the message.

| Message | Answer |
| --- | --- |
| anything else | `You said: <message>` in a few chunks, then usage (`(with N attachments)` is added when the message has images, files, or audio). OpenAI-compatible streams send usage only when the request asks for it (`stream_options.include_usage`, which Copilot sends for the OpenAI and Ollama presets), as the real API does |
| `failed <status>` (for example `failed 403`, `failed 429`, `failed 500`) | That HTTP status (400 to 599) with the format's error body; `429` adds `Retry-After: 2` |
| `midstream error` | A little text, then an error chunk (Chat Completions), `response.failed` (Responses), or `error` event (Anthropic) instead of the end |
| `slow` | The reply streams with `MOCKLLM_SLOW_MS` between chunks |
| `long` | A long Markdown reply (a heading, 24 paragraphs, a list, a code block) |
| `think` | Reasoning first: `reasoning_content` deltas, a reasoning summary with `encrypted_content` (Responses), or a `thinking` block with a signature |
| `tool <name> <json>` | A call to that tool with exactly those arguments (`{}` when none; text that is not JSON is sent as it is). The name matches an offered tool by name or by Copilot's alias (`<slug>__<name>`) |
| `refuse` | A little text, then a refusal: finish reason `content_filter`, a `refusal` content part "I can't help with that." (Responses), or stop reason `refusal` with `stop_details` |
| `tags` | `Tags: <value>` with the request's `x-litellm-tags` header as received (`Tags: none` without one), on every mount |
| `draw` (on `fake-artist`, OpenAI-compatible) | A picture between two short texts: `images` with a data URL (Chat Completions), or an `image_generation_call` item (Responses, only when the request offers the `image_generation` tool) |
| `audio` (on `fake-audio`, OpenAI-compatible) | A one-second 440 Hz tone as 24 kHz PCM16 `audio` deltas with the transcript "Here is a short tone."; without Speak replies (no `audio` in `modalities`) a text reply says to turn it on |

When the request ends with tool results (the turn after an approved call), the answer is `Tool said: <result>` whatever the message was. A result with passages of Copilot's file search is cited: the answer ends with the first passage's reference and a made-up one (`[[00000000:1]]`), which Copilot must not list as a source. Otherwise `failed` wins over every other keyword; then a `tool` command, `refuse`, `midstream error`, `audio`, `draw`, `long`, and `tags`, in that order. `think` and `slow` combine with any streamed reply, also when they come before `tool` (`think tool add {"a": 1, "b": 2}`). `tool` only counts when the name is the last word or a `{` follows it, so "which tool do you use" is plain text.

`fake-reasoner` also reasons without `think` whenever the request turns reasoning on: on Chat Completions unless `reasoning_effort` is `none`, on Responses unless `reasoning.effort` is `none`, on the Anthropic format when `thinking.type` is `adaptive` or `enabled`. The Responses API takes no audio, so `audio` there gets the text reply that asks for Speak replies.

## Checks

The fake refuses what the real APIs refuse, so a client bug shows up here rather than only against a paid key:

- A missing or wrong key: `401` (`Authorization: Bearer` for the OpenAI-compatible format, `x-api-key` for Anthropic's).
- A model it does not list: `404`.
- Responses (`POST /v1/responses`, stateless as with `store: false`): a body without `model` (`400`, as OpenAI validates the body first), `previous_response_id` (`404`, nothing is stored), a replayed `reasoning` item without `encrypted_content` (`404`, "Items are not persisted when `store` is set to false") or with one this server did not give for its summary and the request's model (`400`; a model without reasoning answers OpenAI's "Reasoning input items can only be provided to a reasoning or computer use model"), a `function_call` without its `function_call_output` in the same input, and an output without a call before it: `400`. Each request that replays verified reasoning logs `mockllm.responses.reasoning-replayed`.
- OpenAI-compatible: an assistant message with `tool_calls` that is not followed by `tool` messages answering each call (the message lists the ids that got no answer), and a `tool` message that answers no call of the assistant message before its run of `tool` messages: `400`.
- Anthropic: a missing `anthropic-version` header or `max_tokens`, a conversation that ends with an assistant message (prefill), a `tool_use` whose `tool_result` is not at the start of the next message, a `tool_result` that answers no `tool_use` of the message before it, and a replayed `thinking` block whose signature is not the one this server gave it: `400`.

Every format answers streamed (`"stream": true`) and whole requests; a whole request with `midstream error` gets a `500`. Responses streams named events (`response.created`, `response.output_item.added`, the deltas and their `.done` events, `response.output_item.done`, `response.completed` with usage).

## Plugins

`/plugins/marketplace.json` is a plugin marketplace that lists `/plugins`, a repository with one plugin of each type. The MCP plugin is this server's `/mcp`.

## Settings

| Variable | Default | Description |
| --- | --- | --- |
| `MOCKLLM_HOST` | `127.0.0.1` | Bind address |
| `MOCKLLM_PORT` | `4010` | Port |
| `MOCKLLM_KEY` | `fake-key` | The one API key both formats accept |
| `MOCKLLM_CHUNK_MS` | `30` | Pause between streamed chunks |
| `MOCKLLM_SLOW_MS` | `500` | Pause between chunks of a `slow` reply |
| `MOCKLLM_MCP_TOKEN` | none | When set, every MCP route answers `401` without `Authorization: Bearer <token>` (to try a tool server's bearer token) |

## From the Command Line

```bash
curl -N http://127.0.0.1:4010/v1/chat/completions \
  -H 'authorization: Bearer fake-key' -H 'content-type: application/json' \
  -d '{"model":"fake-chat","stream":true,"messages":[{"role":"user","content":"think hello"}]}'

curl -N http://127.0.0.1:4010/v1/responses \
  -H 'authorization: Bearer fake-key' -H 'content-type: application/json' \
  -d '{"model":"fake-reasoner","stream":true,"store":false,"input":"tool add {\"a\":1,\"b\":2}","tools":[{"type":"function","name":"add","parameters":{"type":"object"}}]}'

curl -N http://127.0.0.1:4010/v1/messages \
  -H 'x-api-key: fake-key' -H 'anthropic-version: 2026-10-21' -H 'content-type: application/json' \
  -d '{"model":"fake-chat","max_tokens":256,"stream":true,"messages":[{"role":"user","content":"refuse"}]}'
```
