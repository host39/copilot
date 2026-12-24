# Plugin Marketplace

Status: built and reviewed for security. The screens are Settings, Plugins (installed plugins, Browse, and Sources) and the Plugins card of an assistant or agent. The file formats and decisions are in [ADR-006](../adr/006-plugin-marketplace.md).

## Idea

Users install plugins that tell the assistant how to get something done. They find them in marketplaces that anyone can publish, and they can add as many marketplaces as they like.

## Plugins

A plugin is one of five types:

| Type | What it does |
| --- | --- |
| Skill | Instructions for a kind of task that the assistant loads when the task comes up |
| Rule | Instructions that always apply, like personal instructions or an assistant's |
| Workflow | Predefined steps the assistant follows to get something done |
| MCP server | A tool server, which gives the assistant tools |
| WASM | A tool server that runs on the user's own device, so an encrypted app's key stays there. The user allows it on each device ([ADR-014](../adr/014-plugins-on-your-device.md)) |

## How It Works

1. The user adds a marketplace by giving a link to a JSON file.
2. That file lists repositories.
3. Each listed repository has a JSON file at its root that describes the plugins in it. Each record in that file points to one plugin and gives its location in the repository, its type, and a description.
4. Copilot reads the files and shows every plugin in a marketplace view, grouped by marketplace and repository.
5. The user adds more marketplaces, or single repositories, and installs the plugins they want.
