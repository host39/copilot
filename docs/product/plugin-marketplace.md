# Plugin Marketplace

Status: the API is built and reviewed for security. The marketplace view is open in [#46](https://github.com/host39/copilot/issues/46) and [#47](https://github.com/host39/copilot/issues/47). The file formats and decisions are in [ADR-006](../adr/006-plugin-marketplace.md).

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
