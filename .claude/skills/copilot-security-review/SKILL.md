---
name: copilot-security-review
description: Review Copilot-specific security boundaries when changing or reviewing sensitive behavior.
---

# Copilot Security Review

Use the [DotMCP security review](https://github.com/atb00ker/dotmcp/blob/main/development/skills/security-check/SKILL.md) for scope, tools, common checks, severity and follow-up. Apply these checks to the affected areas.

- Send every outbound request a user can influence (MCP servers, OAuth endpoints) and every request to a connection of the providers file through the hardened client in `packages/security`. Block loopback, link-local and private ranges unless the operator allows them, and keep timeouts and size limits.
- Keep provider keys and headers in the server's memory only (`packages/routes/src/config/providers.rs`), and tool server credentials sealed at rest with `SecretCipher`. Never log them or return them to the web app.
- Check that MCP tool calls wait for approval as designed, that only an administrator can start a stdio tool server on the server, that a tool server on a user's computer (`device`, [ADR-011](../../../docs/adr/011-tools-on-your-computer.md)) is reached only by its owner and never gets its program from the server, and that model output never acts as an instruction to the server.
- Keep every route with a person's own data behind `plaintext_only` (`packages/routes/src/helpers/gate.rs`), and background work away from an account that is being sealed ([encrypted accounts](../../../docs/encryption.md)). Never log what a plaintext record holds, database errors included.
- Check that a device signs the end of its key only when the person turns encryption off there and the server said that it would accept it, and that it believes a signed end without a question only then. A server can refuse an end, keep it and show it later (`a_refused_end_proves_nothing_later` in `packages/device/tests/account/lies.rs`).
- Check that a route which reads its body itself is mounted in `streamed()` and calls `Sessions::check` after the body and before it changes anything.
- Scope every chat, assistant, agent, schedule and tool server query to the signed-in user, and check a person's access to a model on every use, including the run registry (`packages/routes/src/helpers/runs.rs`), the scheduler and the per-user stream limits.
- Parse an uploaded document, and draw its scanned pages, only in the child process of `packages/documents`, with its empty environment and its memory, CPU, and time limits, never in the server ([ADR-012](../../../docs/adr/012-optional-rag.md)). A page's picture leaves the server only with `[scans]` in the providers file and the user's documents switch on. Never log a document's text or name.
- Check the capabilities of `apps/dca` and `apps/apk`, the navigation guard in `packages/native` and the input of `save_file`.
- Keep the API responses' security headers and the Swagger UI's integrity checks in place (`packages/middleware`, `packages/routes/src/routes/docs.rs`).
