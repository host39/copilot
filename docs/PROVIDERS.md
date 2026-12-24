# AI Connections

Copilot reaches models through connections, and the operator writes them in one TOML file, the providers file. `PROVIDERS_FILE` holds its path ([ENV.md](./ENV.md)). Without the file, or with no connection in it, Copilot runs without AI: chats can be read, and nothing can be sent.

The server reads the file when it starts, so restart it after a change. A mistake in the file stops the start with `api.config.providers.invalid`, which names the line or the connection and the setting, and never repeats a value. Keys and headers stay in the server's memory: they are not in the database, the API, or the log.

## Example

```toml
# The model new chats start with: <connection id>/<model id>.
default_model = "openai/gpt-5"

# Every model OpenAI lists, for everyone.
[[connection]]
id = "openai"
preset = "openai"
api_key = { env = "OPENAI_API_KEY" }

# One Claude model, for the people an administrator picks.
[[connection]]
id = "claude"
name = "Claude"
preset = "anthropic"
api_key = { env = "ANTHROPIC_API_KEY" }
access = "selected"

[[connection.models]]
id = "claude-sonnet-4-5"
name = "Claude Sonnet"
price = { input = 3, output = 15, cache_read = 0.3, cache_write = 3.75 }

# A gateway of your own behind Cloudflare Access.
[[connection]]
id = "gateway"
preset = "custom"
base_url = "https://llm.example.com/v1"
api_key = { file = "/run/secrets/gateway-key" }
tags = ["copilot"]

[connection.headers]
CF-Access-Client-Id = { env = "CF_ACCESS_CLIENT_ID" }
CF-Access-Client-Secret = { env = "CF_ACCESS_CLIENT_SECRET" }
```

The model names and prices above are examples: take current ones from your provider. [`apps/api/providers.sample.toml`](../apps/api/providers.sample.toml) is a file to start from.

## Connection Settings

| Setting | Required | Meaning |
| --- | --- | --- |
| `id` | Yes | Names the connection in `default_model`, in chats, and in the log. Changing it makes a new connection: chats on the old one need another model, and access has to be granted again |
| `name` | No | The name people see (default: the `id`) |
| `preset` | Yes | The service, see [Presets](#presets) |
| `kind` | No | `openai` or `anthropic`, the API a `custom` server speaks (default `openai`) |
| `api` | No | `responses` or `chat_completions`, for the `openai` and `custom` presets |
| `base_url` | For `custom` | The address, up to and including `/v1` for the OpenAI API |
| `api_key` | No | The key, see [Keys and Headers](#keys-and-headers) |
| `headers` | No | Extra headers sent with every request |
| `tags` | No | LiteLLM tags sent with every answer request; a chat can choose its own |
| `access` | No | `everyone` (default) or `selected`, see [Access](#access) |
| `models` | No | The models to offer, see [Models](#models). Without it, every model the provider lists |

## Presets

| Preset | Default address | Notes |
| --- | --- | --- |
| `openai` | `https://api.openai.com/v1` | Uses the Responses API. Set `api = "chat_completions"` for audio models |
| `anthropic` | `https://api.anthropic.com` | The Messages API; no audio |
| `gemini` | `https://generativelanguage.googleapis.com/v1beta/openai` | Google's OpenAI-compatible endpoint |
| `openrouter` | `https://openrouter.ai/api/v1` | Capabilities come from OpenRouter's model list |
| `ollama` | `http://localhost:11434/v1` | No key. In Docker, `localhost` is the container: set `base_url` |
| `custom` | none | LiteLLM, vLLM, LM Studio, llama.cpp, or another server that speaks the OpenAI API, or the Messages API with `kind = "anthropic"`. Uses Chat Completions unless `api = "responses"` |

Connections in this file belong to the operator, so they may reach private addresses unless `ALLOW_PRIVATE_NETWORK` is `none` ([Private Network and Ollama](./SELF-HOSTING.md#private-network-and-ollama)).

## Keys and Headers

`api_key` and each value under `headers` take one of three forms:

| Form | Value |
| --- | --- |
| `{ env = "NAME" }` | The environment variable `NAME` |
| `{ file = "/path" }` | The content of a file, such as a Docker secret |
| `"text"` | The text itself; keep the file private then |

A variable or file that is missing or blank stops the start. Headers that Copilot sets itself (`Authorization`, `x-api-key`, `Content-Type`, and the like) are refused.

## Models

Without `models`, a connection offers every model its provider lists. With it, only those models are offered. Copilot reads the provider's list when it starts and every 15 minutes (`MODEL_REFRESH_SECS`).

| Setting | Meaning |
| --- | --- |
| `id` | The provider's model id (required) |
| `name` | The name people see |
| `context_window`, `max_output_tokens` | Limits in tokens, when the provider reports none or a wrong one |
| `vision`, `pdf`, `tools`, `audio_in`, `audio_out`, `image_out`, `image_only`, `reasoning` | `true` or `false`, in place of what the provider or the preset says |
| `price` | US dollars per million tokens: `input`, `output`, and optionally `cache_read` and `cache_write` (default: `input`) |

### Models That Draw

Two settings say that a model returns images. `image_out` is for a chat model that draws when asked. `image_only` is for a model that does nothing else: every message is a prompt, and it gets no instructions, tools, or earlier messages.

| Provider | What works without a setting | What to add |
| --- | --- | --- |
| `openrouter` | Its list names the models that draw, and the ones that only draw | Nothing |
| `openai` | `gpt-image-*` models | `image_out = true` on a chat model, which then draws with OpenAI's own image tool. It needs the Responses API, the default |
| `gemini` | Models with `-image` in their id | Nothing. They cannot change an image: Google's OpenAI-compatible endpoint only makes new ones |
| `custom` | `gpt-image-*` models | `image_out = true` for a model that returns images on Chat Completions (LiteLLM does so for Gemini's), or `image_only = true` for one behind `/images/generations` |
| `anthropic` | Nothing | Claude models do not return images |

```toml
[[connection.models]]
id = "gpt-5"
image_out = true
```

Listing one model hides the others of the connection, so list every model you want to offer. To change an earlier image, the model must also read images (`vision`). A provider may charge for each image, and the estimate from `price` counts tokens only.

## Embeddings

With documents on (`FEATURE_RAG`, [ENV.md](./ENV.md#optional-features)), one embedding model turns the pieces of documents, and the notes on older messages, into vectors, so a search can find a passage or a note that says the same in other words. The file names it once, for the whole server:

```toml
[[connection]]
id = "local"
preset = "ollama"
base_url = "http://127.0.0.1:11434/v1"

[embedding]
model = "local/embeddinggemma"
dimensions = 768
query_prefix = "task: search result | query: "
document_prefix = "title: {title} | text: "
```

Get the model first, with `ollama pull embeddinggemma`. A hosted one:

```toml
[embedding]
model = "openai/text-embedding-3-small"
dimensions = 1536
price = 0.02
```

| Setting | Required | Meaning |
| --- | --- | --- |
| `model` | Yes | `<connection id>/<model id>`, on a connection that speaks the OpenAI API and has `/embeddings`. `anthropic` connections have none |
| `dimensions` | Yes | How many numbers a vector has, 1 to 4096. An answer of another length is refused |
| `query_prefix`, `document_prefix` | No | Text the model expects before a question and before a piece of a document (its model card says so). `{title}` becomes the file's name |
| `price` | No | US dollars per million tokens (default `0`) |

**The model receives the text of every document** of the users who turn documents on, whatever the `access` of its connection says. A local model keeps it at home. Files of an assistant or agent that are in every prompt are not searched and not sent.

The search needs a Postgres with `pgvector` ([Search by Meaning](./SELF-HOSTING.md#search-by-meaning)). A file that waits for its vectors is found by word meanwhile, and so is every file while the service is down.

**Another model, size, or prefix starts over**, because vectors of two models cannot be compared. When files or notes are waiting for it, the new model gets nothing until an administrator starts it under Settings, Providers, or over the API: `GET /api/embedding` says how many files and notes, about how many tokens, and what they cost, and `POST /api/embedding/confirm` starts and deletes the old vectors.

## Scans

A scanned page is a picture, so a PDF has no text for it. With documents on, one vision model can write the text down. The file names it once, for the whole server; without it, such pages are counted and not read:

```toml
[scans]
model = "local/qwen3-vl:2b-instruct"
```

Get the model first, with `ollama pull qwen3-vl:2b-instruct`. Any model that takes pictures works, on a connection of any preset.

| Setting | Required | Meaning |
| --- | --- | --- |
| `model` | Yes | `<connection id>/<model id>` |
| `max_pages` | No | A document with more scanned pages than this waits until its user presses Read Scans (default `20`; `0` always asks) |
| `page_price` | No | US dollars per page, about, to show what a document will cost (default `0`, no cost shown) |
| `prompt` | No | What the model is told with each page, for a model that expects words of its own, such as `OCR:` for `glm-ocr` |

**The model receives a picture of every page without text**, blank ones included, of the users who turn documents on, whatever the `access` of its connection says. Settings, Features names its connection. A page is sent once: a copy of the file takes the text along, and another model reads only what is still unread.

Pages are read one at a time, after all other documents. A local model without a graphics card needs minutes for each, and has to begin its answer within five. When the service is down, the pages wait and are tried again. A page the model refuses, or does not begin to answer in that time, counts as empty.

**The text of a scan can be wrong.** A model can misread a number, leave out a line, or make one up, without a sign of it. So a source from a scan says "scan", its passage says that a model read it from a picture, and the model that answers is told too. Check the original for anything that matters.

## Answer Costs

The details of an answer show what it cost. A cost the provider reports (LiteLLM, OpenRouter) always wins. Otherwise Copilot estimates it from the model's `price` and the token counts, and marks it as an estimate. A model without a price, or an answer without token counts, shows no cost.

LiteLLM leaves the cost out of streamed answers unless asked, so Copilot asks `custom` servers for it with `x-litellm-include-cost-in-streaming-usage: true`. A proxy too old for that header needs `include_cost_in_streaming_usage: true` under `litellm_settings`.

## Access

`access = "everyone"` offers the connection to every account. `access = "selected"` offers it to nobody until an administrator grants models to people, on the connection's page in Settings, Providers or on a person's page in Settings, Users. Administrators need a grant too. Only administrators see the list of connections, and nobody can read a key in the app.
