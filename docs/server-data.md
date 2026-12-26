# Data on the Server

What a Copilot server stores, field by field, and what [encrypted accounts](./encryption.md) change. This page follows the schema and the code as of December 2026. Accounts, sessions and keys are in [RSAuth's page](https://github.com/atb00ker/rsauth/blob/main/docs/server-data.md).

Encryption is a switch for the whole account and off by default. It works in the Linux and Android apps only, because the browser gets its page from the server. An encrypted account has its data in `sealed_records` and `sealed_files` and in no other table. Everything, file contents included, is in PostgreSQL.

## Fields

"Sealed by the server" means RSAuth encrypts the value with `AUTH_ENCRYPTION_KEY`, which the server has. The database sees ciphertext for those fields, including while a private account is restored. The server opens records as needed and searches chat text and vectors in memory. The database can still see relationships, sizes and times. [Server key rotation](./SELF-HOSTING.md#rotate-the-server-encryption-key) leaves private accounts’ device keys alone.

| Data | Fields | Encryption off | Encryption on |
| --- | --- | --- | --- |
| Settings | Personal instructions | Sealed by the server | Encrypted |
| Settings | Switches and message limit | Readable | Encrypted |
| Chats | Title, instructions and tags | Sealed by the server | Encrypted |
| Chats | Model and assistant IDs, reasoning level, tools, approvals, access to other chats and times | Readable | Encrypted |
| Messages | Text, search text, parts, tool calls and results, provider state, serving details and errors | Sealed by the server | Encrypted |
| Messages | Role, status, finish reason, IDs, context hash, usage numbers and times | Readable | Encrypted |
| Turn contexts | System prompt with memories, summary, tools and file names | Sealed by the server | Encrypted |
| Turn contexts | IDs, context hash, reasoning level and time | Readable | Encrypted |
| Summaries | Text and model name | Sealed by the server | Encrypted |
| Summaries | IDs, token counts and times | Readable | Encrypted |
| Notes | Text, dates and corrections | Readable | Encrypted |
| Search vectors | Embeddings of notes and pieces of documents | Sealed by the server | Each device makes its own |
| Assistants and agents | Name, icon, instructions, purpose | Sealed by the server | Encrypted |
| Assistants and agents | Role, privileges, defaults | Readable | Encrypted |
| Memories | Text | Sealed by the server | Encrypted |
| Memories | Source and chat or assistant IDs | Readable | Encrypted |
| Schedules | Name, prompt, rule, time zone, last error and reason for disabling | Sealed by the server | Encrypted |
| Schedules | IDs, run times, status, review IDs and token limits | Readable | Encrypted |
| Usage numbers of deleted messages | Daily totals by chat, model and tool | Sealed by the server | Encrypted |
| Retention | The rules that remove old messages, and what the last run removed | Readable | Encrypted |
| Files | Name, type, size, checksum | Readable | Encrypted |
| File contents | The bytes | Readable | Encrypted |
| Read documents | Text of pages and pieces for the search | Readable | Not on the server. Each device makes its own. The text of scanned pages is shared, encrypted |
| Tool servers | Name, address, command, arguments, modes, cached list of tools | Readable | Encrypted |
| Tool server secrets | Headers, environment, OAuth client secret and tokens | Sealed by the server | Encrypted |
| Plugins and their sources | Address, name, reviewed text, module | Readable | Encrypted |
| Own AI connections | Address, key, models | Not offered | Encrypted. The device calls the provider itself |

## Fields That Are Never Encrypted

| Field | Why the server needs it | What it tells |
| --- | --- | --- |
| `sealed_records.kind` | Pages through one kind after the other | How many chats, messages, assistants and agents, schedules and so on there are. It is a number, but its meaning is public |
| `id`, `version`, `updated_at` | Sync and conflicts | When somebody writes, and when a schedule runs |
| `kid` and the size | Refuses content under a replaced key | About how long a message is. The size of a file is exact |
| `sealed_accounts.phase` | Turning on and off can be interrupted | Whether the account is encrypted, or on its way |
| `model_grants`, `tool_server_grants` | Administrators decide who may use what | Which shared models and tool servers the person was given |

## Data of the Operator

| Data | Protection |
| --- | --- |
| AI connections with their keys | In the providers file on the server, never in the database |
| Names of models and deployments | Readable |
| Headers and tokens of shared tool servers | Sealed by the server. The server has to send them |

## Where End-to-End Encryption Does Not Apply

| Case | Why |
| --- | --- |
| The web app | The server delivers it and could deliver one that takes the key |
| Accounts without encryption | Prompts, files and tool calls go through the server to the AI provider and to tool servers |
| The AI provider | It reads what it answers. For an encrypted account the device talks to it directly, so the server does not see it |
| Tool servers | They read what they are called with. Shared ones and programs on the server are off for encrypted accounts |
| Schedules on the server | It cannot run what it cannot read. An open app runs them |
| Sign-in and administration | The server does these before anybody unlocks |

## Leftovers and Copies

- Turning encryption on deletes the original rows once each record has an encrypted copy. Turning it off stages records and files in `opening_records` and `opening_files` until all have arrived. Server-sealed fields stay sealed during staging.
- A database backup from before still has the readable data ([self-hosting](./SELF-HOSTING.md#backups)). The same holds for write-ahead logs and unused space in PostgreSQL.
- The request log has the method, path, status and duration of each request, and never a body.

## Keep This Page Current

The test `every_column_is_sealed_or_left_out_on_purpose` fails when a new column is neither sealed nor listed as left out. Change this page together with that list.

## Differences From the Design

None found.
