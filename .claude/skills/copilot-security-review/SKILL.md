---
name: copilot-security-review
description: Review Copilot-specific security boundaries when changing or reviewing sensitive behavior.
---

# Copilot Security Review

Use the [DotMCP security review](https://github.com/atb00ker/dotmcp/blob/main/development/skills/security-check/SKILL.md) for scope, tools, common checks, severity and follow-up. Apply these checks to the affected areas.

- Send every outbound request a user can influence (provider base URLs, MCP servers, OAuth endpoints) through the hardened client in `packages/security`. Block loopback, link-local and private ranges unless the operator allows them, and keep timeouts and size limits.
- Keep provider keys and tool server credentials sealed at rest with `SecretCipher`. Never log them or return them to the web app.
- Check that MCP tool calls wait for approval as designed, that only an administrator can start a stdio tool server, and that model output never acts as an instruction to the server.
- Scope every chat, project, schedule, provider and tool server query to the signed-in user, including the run registry (`apps/api/src/helpers/runs.rs`), the scheduler and the per-user stream limits.
- Check the capabilities of `apps/deb` and `apps/apk`, the navigation guard in `packages/shell` and the input of `save_file`.
- Keep the API responses' security headers and the Swagger UI's integrity checks in place (`packages/middleware`, `apps/api/src/routes/docs.rs`).
