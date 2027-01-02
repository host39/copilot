# Copilot Idea

## The Product

Copilot is a self-hosted assistant for work and the homelab. People use it to carry conversations across devices, organize project context and invoke optional specialist assistants and tools within the same service.

## Users and Goals

1. Account owners must be able to choose an available assistant, maintain conversations, manage notes or memory and decide how much cross-chat context can help a particular conversation.
2. People must be able to attach files, inspect answers and tool effects, remove inappropriate context and manage access to shared material.
3. An operator must be able to set up model connections, tools and optional integrations through configuration. When no usable provider exists, AI surfaces stay hidden.
4. An account holder must be able to understand the privacy and access consequences before connecting models, plugins or other MCP tools.

## Boundaries

A provider or plugin connection never enlarges account scope. A specialist receives only the data and tools allowed by the caller and its configuration. Ordinary capabilities must remain attributable to the acting person. The browser, Linux and Android clients use the same service. Private data controls and limitations apply even when an external model participates in a conversation.

See [Features](FEATURE.md) for precise behavior and [the companion document](ARCHITECTURE.md) for its context.
