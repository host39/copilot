# ADR-008: AI Connections from a File

## Status

Accepted, 2026-12-22 (issues #43 and #8). It replaces the personal and shared provider connections of [ADR-005](./005-copilot-architecture.md).

## Context

People added provider connections in the app, and their keys were sealed in the database. An operator could not review, version, or automate that setup, every person entered their own key, and losing the server encryption key made those connections unusable. Answers also showed a cost only when a gateway reported one.

## Decision

- **One TOML file, read at the start.** `PROVIDERS_FILE` names it. The connections serve the whole instance, and the app cannot add, change, or remove one. A change needs a restart: connections are then fixed for the life of the process, and a mistake shows when the operator is looking.
- **Secrets stay in memory.** Keys and header values come from the environment, a file, or the text itself. They are never stored, returned, or logged, and a parse error never repeats a value.
- **The database keeps what others refer to.** A connection's row holds the `id` from the file and its access, and its models hang off it, so chats, projects, and grants keep their foreign keys. A connection that leaves the file is not offered.
- **Access is a grant.** `access = "everyone"` or `"selected"`. An administrator grants the models of a `selected` connection to people, and needs a grant to use them.
- **The operator's network rights.** The file's connections may reach private addresses unless `ALLOW_PRIVATE_NETWORK` is `none`.
- **Reported cost first, else an estimate.** Prices are per model in the same file. The saved answer says whether its cost is an estimate, and a later price change does not rewrite it.

## Consequences

- An instance is set up without opening the app, and its connections can live in version control without their keys.
- A person can no longer bring their own key.
- Copilot ships no price list, so estimates are as current as the operator's file.

## Alternatives Considered

| Alternative | Why rejected |
| --- | --- |
| File and in-app connections side by side | Two owners of one setting, and sealed keys would stay |
| Environment variables only | Lists of models and prices do not fit in them |
| Reloading the file while running | Running answers would hold connections that no longer exist |
| A built-in price list | It goes stale between releases and is wrong for gateways |
