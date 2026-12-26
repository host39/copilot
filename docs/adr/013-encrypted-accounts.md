# ADR-013: Encrypted Accounts

## Status

Accepted

## Context

Copilot knows a lot about a person: their chats, memories, agents and instructions, projects, files, and the passwords of their tools. The server stores all of it, so whoever runs the server or takes it over can read it.

Encrypting only what is stored would not change that, because the server reads a chat while it answers. The server must therefore not take part in the answer at all. The Linux and Android apps can: they are Rust programs around the web app, and everything a turn needs is Rust already.

The server's disks are expected to be encrypted (LUKS). That covers a stolen disk. RSAuth also seals selected fields [on the server](../server-data.md#fields). Account encryption separately protects private records and files from the server.

## Decision

### A Switch for the Whole Account

- Encryption is off by default and covers the whole account. A person never has to remember which chat is safe.
- The operator cannot turn the feature off: a server without it could not tell who is encrypted, and would take their plaintext.
- All cryptography is [RSAuth's](https://github.com/atb00ker/rsauth/blob/main/docs/adr/023-shared-record-encryption.md). One random key per account seals every record and file, and each way to unlock holds a wrapped copy of it.
- A recovery key is required. The sign-in password and a passphrase can be added.
- The key stays in the secret store of the system (Secret Service on Linux, Keystore on Android). Without one, the person unlocks at every start.

### The Apps Do the Server's Work

- For an encrypted account, the app runs Copilot's own routes, services and engine inside itself, over a SQLCipher database on the device. The screens call the same API and do not know who answers.
- The web app shows an encrypted account a page that links to the apps.
- Requests go from the app straight to the AI provider and the tool servers. Nothing is passed through the Copilot server.

### What Is Sealed

| Sealed | Where the app reads it |
| --- | --- |
| Settings, with the instructions for every chat | Local database |
| Connections to AI providers, with their keys | Local database |
| Projects, and their role as an agent or expert | Local database |
| Chats, with their tools, tags, approvals and reach | Local database |
| Messages, the context of each turn, and summaries | Local database |
| Memories, and the chats they are off for | Local database |
| Schedules | Local database |
| Tool servers, with their addresses, tool lists, passwords and sign-in tokens | Local database |
| Plugin sources and installed plugins | Local database |
| Files: names, types and hashes | Local database |
| Files: content | Sealed on its own, fetched when needed |
| The text of scanned pages, which costs money to read again | Local database |

The other text of documents, the search pieces and the vectors stay on each device, which makes them itself.

The server keeps the id, kind, version, size and time of a record, and the id of its key. The names of models and tools, token counts, and which chat belongs to which project or agent are sealed. The account, kind and id are authenticated with the content, so a record does not open in another place.

### Providers and Tools

- **An encrypted account has its own connections.** The operator's keys stay on the server, and sending a request through it would show it the content. A person enters a key in the app, or the address of a model at home such as Ollama.
- **Remote tool servers are called from the app**, which also signs in and refreshes tokens.
- **Programs on the Linux computer** run in the app without the detour through the server. They work only on the computer they were added on.
- **What the server runs is off**: tool servers that an administrator shares, and programs on the server.

### Schedules and Agents

- Agents and experts are chats, so they run in the app like any other.
- A schedule runs while an app is open. Taking a run is a change of the schedule's record, and the server accepts only one change of a version. So one device runs it, and the server does not learn what it was.
- A run that was missed because no app was open runs once at the next start, or is only marked as missed, as the person chooses for the schedule.
- The Linux app can stay open without a window. The Android app does not work in the background ([why](../encryption.md#schedules)).

### Sync

- The app downloads all records once, then only changes, and sends each change with the version it was made from. The later change of a record wins, and a deletion wins over any change.
- Turning encryption on and off runs in phases. One side, plaintext or sealed, is complete at every moment, so any device can finish or undo what another one left.
- An end of encryption that a device signed cannot be taken back, and the server can keep it. A device signs one only when the person turns encryption off and the server says that it would accept it. It believes one without a question only while the person turns encryption off on that device. Otherwise the person decides.
- The server refuses plaintext for an encrypted account on every route, access tokens included, and its background workers find nothing of it.

## Consequences

### Positive

- The server, its operator and its backups cannot read an encrypted account, and neither prompts nor answers pass through it.
- One implementation of chats, tools, agents, memories and search serves both kinds of account.
- Chats, files and search answer without the server.

### Negative

- Losing every way to unlock loses everything. Nobody can reset it.
- Nothing happens while no app is open: no schedule, no agent, no summary. Android may stop an app in the background, and the answer it was writing ends there.
- A browser cannot use an encrypted account, and neither can a phone or computer without an app.
- Each person needs an AI provider of their own.
- The app is larger, because it holds what the server does.

### Limits

- The AI provider, and every tool server that is called, sees what it is sent.
- The server sees the kind and size of each record, how many there are, and when they change ([in full](../encryption.md#what-the-server-can-see-and-do)).
- A server that withholds records can hide changes. It cannot invent or change any, and a device notices a record that goes back to an older version.
- Backups of the database from before the switch still have the plaintext, until they expire.
- Whoever controls an unlocked device can read everything on it.
- A device that has never seen the account believes the server about whether it is encrypted.
- Text from a file, a page or a tool can talk a model into calling another tool with private data. A tool therefore asks first, unless the person set it to run without asking.

### Security Review

Reviewed on 2026-12-22 against a server that lies, a lost device with a replaced key, and a tool server that means harm. The device tests in `packages/device/tests/account/lies.rs` play the lying server. The first finding was added on 2026-12-25. All findings are fixed:

| Severity | Finding |
| --- | --- |
| High | A server could refuse an end of encryption that a device had signed, and show it later, which made the device write in plaintext. Turning encryption on signed such an end by itself when the server refused to start |
| High | A server could make a device turn encryption off, or replace its data with plaintext of the server's choice, by naming another phase |
| High | When the server refused the session, the device sent it the request with its plaintext |
| Medium | A server could name another person for a known session, which opened an account without encryption |
| Medium | After signing out, a device forgot that the account was encrypted |
| Medium | Records sealed with a replaced key were accepted for ever |
| Medium | A device did not notice a server that was restored from a backup, and stopped sending |
| Medium | A server could confirm a new key or the end of encryption, and go on with the vault from before |
| Low | A connection to an AI provider kept its key when its address changed |
| Low | A tool server on the internet could name sign-in addresses in the person's own network |
| Low | Errors in the app's log could repeat a value that could not be read |

## Alternatives Considered

| Alternative | Why rejected |
| --- | --- |
| Sealing records on the server | The server holds the key and reads every chat it answers |
| Encrypting only the chats | Memories, instructions, projects and files say as much about a person |
| Running the engine in the browser | The server delivers the page, so it could send one that takes the key. Many providers and tool servers refuse requests from a page, and it could not run programs or read documents as the apps do |
| Sending requests through the server to the operator's providers | The server would see every prompt and answer while it passes them on |
| Sharing the operator's provider keys with the apps | Everybody with an encrypted account would hold the operator's key |
| Writing the engine again for the apps | Two versions would drift apart |
| Synchronizing search pieces and vectors | They can be made again from the files, and a vector gives away parts of its text |

## References

- [ADR-005: Copilot Architecture](./005-copilot-architecture.md)
- [ADR-008: Connections From a File](./008-connections-from-a-file.md)
- [ADR-010: Specialists Are Projects](./010-specialists-are-projects.md)
- [ADR-011: Tools on Your Computer](./011-tools-on-your-computer.md)
- [ADR-012: Optional RAG](./012-optional-rag.md)
- [RSAuth: End-to-End Encryption Key Vault](https://github.com/atb00ker/rsauth/blob/main/docs/adr/007-e2ee-vault.md)
