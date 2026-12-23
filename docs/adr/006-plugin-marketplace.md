# ADR-006: Plugin Marketplace

## Status

Accepted, 2026-12-22 (issues #45 to #48).

## Context

Users install plugins that tell the assistant how to get something done: skills, rules, workflows, and MCP servers. They find them in marketplaces that anyone can publish ([the idea](../product/plugin-marketplace.md)). A plugin is third-party text that reaches a model, or a third-party server that gives it tools.

## Decision

### Files

- **Two small JSON files.** A marketplace, at any HTTPS link, lists repositories ([schema](../schemas/marketplace.schema.json), [example](../schemas/examples/marketplace.json)). `copilot-plugins.json` at a repository's root lists its plugins ([schema](../schemas/copilot-plugins.schema.json), [example](../schemas/examples/copilot-plugins.json)).
- **What they point to is not ours.** A skill is a plain text file, so an existing `SKILL.md` works as it is. An MCP plugin is the address of a remote server. A WASM plugin is a WebAssembly file ([ADR-014](./014-plugins-on-your-device.md)).
- **Versions.** Unknown fields are ignored. An unknown `schemaVersion` is refused. One bad entry is reported and leaves the others usable.
- **Hosts.** A GitHub link is read from `raw.githubusercontent.com`, at its `ref` or the default branch. Any other link is a folder. Files are single HTTPS requests without credentials or redirects: no git, no archives, no private repositories.

### What a Plugin Becomes

| Type | In Copilot |
| --- | --- |
| Rule | Part of the system text of every turn |
| Skill | Its name and description are offered to the model, which reads the text with `use_plugin` when the task comes up |
| Workflow | As a skill, and the model is told to follow the steps in order |
| MCP server | A tool server of the user, whose tools ask first. Keys, sign-in, and tool review are the tool server's |
| WASM | A tool server that runs on the user's devices, whose tools ask first |

### Trust

- **Users decide for themselves.** Everyone adds their own marketplaces and plugins. A plugin does nothing its user could not do by pasting the text or adding the tool server, so there is no operator allow list. The operator can turn the feature off (`FEATURE_PLUGINS`).
- **Installed is what was reviewed.** The review shows the full text and a digest of it. Installing sends the digest back, and the server refuses when the source has something else by then. Characters that do not show are removed first.
- **The copy stays.** Installed text is in Postgres and changes only when the user reviews and accepts an upgrade. Nothing is refreshed on its own, and a marketplace that disappears takes nothing with it.
- **No stdio servers.** A plugin never starts a program. A WASM plugin runs in the page's sandbox.
- **A public marketplace stays public.** The repositories it lists are read from public addresses only, also for a user who may use the private network. Links the user typed follow `ALLOW_PRIVATE_NETWORK`.
- **No default marketplace.** Shipping one would vouch for its content.

### Scope

An installed plugin applies to all of the user's chats. A project can turn one on or off for itself. MCP and WASM plugins have the switches of a tool server.

## Security Review

Done on 2026-12-22 with the `copilot-security-review` skill, before the first release. Checked: request forgery and redirects, path traversal, size and time limits, malformed files, prompt injection and approvals, digest checks on install and upgrade, and isolation between users.

| Finding | Severity | Result |
| --- | --- | --- |
| An upgrade read a public marketplace's repository with the user's private network rights | Medium | Fixed: an upgrade has the rights of the source that still lists the plugin, and public addresses without one |
| Variation selectors and fillers could hide text from the review | Medium | Fixed: removed with the other characters that do not show |
| One marketplace could store 20,000 plugin descriptions | Low | Fixed: a marketplace shows at most 1,000 plugins |

What remains is accepted: a plugin the user approves can still mislead a model. Tools that change something ask first, whatever a plugin says.

## Consequences

- A publisher writes one more file for Copilot, next to what they have.
- Upgrades are the user's work. The API says when there is something new only when asked.
- The review of an MCP plugin shows its address. Its tools can be listed only after a sign-in, so they are reviewed on the tool server.
- Skills are one file. Scripts and other files next to a `SKILL.md` are not read.

## Alternatives Considered

| Alternative | Why rejected |
| --- | --- |
| Claude Code's `marketplace.json` and `plugin.json` | Tied to one product's folders, and most of what it lists (hooks, programs, language servers) cannot run here |
| The Agent Plugins format | New, and without rules, workflows, or a marketplace. It can be read as a second format later |
| git clone or archives | Needs git or unpacking, disk space, and more limits, for a few small files |
| Following a branch automatically | Unreviewed text would reach the model |
| Administrators install for everyone | Shared tool servers and shared projects already cover this |
| Workflows that Copilot runs step by step | A second engine next to the chat, for what a model can follow |
