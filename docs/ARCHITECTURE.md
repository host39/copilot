# Copilot Architecture

## Components

The Rust API serves the web application and mediates accounts, persistence, provider access, long-running work and optional plugins. Linux and Android shells connect to that service. RSAuth supplies identity, sessions and supported recovery. PostgreSQL holds durable records and uploaded file bytes. Run one server process per database because the run coordinator, scheduler and stream limits share process-local state. External MCP services own their own data and availability.

- Provider adapters load connections from operator configuration. The conversation coordinator combines selected assistant settings, approved tools and eligible context, streams results and keeps the conversation recoverable across reconnects.
- Specialist delegation is bounded by the parent conversation's user and the specialist's tool and instruction scope. Cross-chat search checks per-chat scope before retrieval. Indexing and scan workers respect storage, size, retention and cancellation limits.
- A plugin host validates version identity, digest and declared permissions and installs only with the applicable authority. Local and remote MCP connections enforce ownership and sharing when listing capabilities and when executing each call.
- Plain and encrypted record paths remain distinct at their storage boundaries. Devices that open protected material provide authorized data for the current model operation. External providers receive the material explicitly sent with their request. A hosted tool must never rely on knowing a private record identifier as authorization.

## Failure and Recovery

Check scope again when executing delayed work. Return usable partial results when possible and surface unsuccessful tools separately from conversation text. Canceling a stream must leave a durable conversation in a state the client can reconcile. Back up the database, server secret and necessary deployment settings together. Preserve account-side recovery secrets separately from operator backups.

## Verification

Use separate accounts and devices to verify sharing, revocation, provider absence, optional features, history recovery and encrypted storage. Confirm that a routed specialist cannot retrieve excluded conversations. Check approval, plugin digest mismatch, streaming interruption and backup restoration without live provider secrets.

See [Features](FEATURE.md) for precise behavior and [the companion document](IDEA.md) for its context.
