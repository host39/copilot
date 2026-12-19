# Plugin Marketplace

Status: planned, not built. The design is open in [#45](https://github.com/host39/copilot/issues/45) (ADR-006); the build is [#46](https://github.com/host39/copilot/issues/46) and [#47](https://github.com/host39/copilot/issues/47), and the security review is [#48](https://github.com/host39/copilot/issues/48).

## Idea

Users install plugins that tell the assistant how to get something done. They find them in marketplaces that anyone can publish, and they can add as many marketplaces as they like.

## Plugins

A plugin is one of four types:

| Type | What it does |
| --- | --- |
| Skill | Instructions for a kind of task that the assistant loads when the task comes up |
| Rule | Instructions that always apply, like personal or project instructions |
| Workflow | Predefined steps the assistant follows to get something done |
| MCP server | A tool server, which gives the assistant tools |

## How It Works

1. The user adds a marketplace by giving a link to a JSON file.
2. That file lists repositories.
3. Each listed repository has a JSON file at its root that describes the plugins in it. Each record in that file points to one plugin and gives its location in the repository, its type, and a description.
4. Copilot reads the files and shows every plugin in a marketplace view, grouped by marketplace and repository.
5. The user adds more marketplaces, or single repositories, and installs the plugins they want.

## Open Questions

These are for the owner and are settled in [#45](https://github.com/host39/copilot/issues/45):

- **File format and schema.** The fields of the marketplace file and of the repository manifest, the manifest's file name, a schema version, and whether to reuse an existing format such as Claude Code's plugin marketplace.
- **Trust and security.** Third-party skills, rules, and workflows reach the model (prompt injection), and MCP servers add tools or even run programs. Review before install, pinned versions, whether stdio servers from a marketplace are allowed, and whether an operator can limit the marketplaces.
- **Where installed plugins live.** Postgres or disk, per user or shared by an administrator, and per chat, project, or account.
- **Updates.** Following a branch or a pinned commit, and how changes are reviewed again.
