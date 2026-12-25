---
paths:
  - "packages/routes/src/helpers/auth.rs"
  - "packages/routes/src/helpers/bootstrap.rs"
  - "packages/core/src/shared/actor.rs"
  - "**/*auth*"
  - "**/*session*"
  - "**/*password*"
---

# RSAuth Integration

Users, sessions, passwords, roles and user administration come from [RSAuth](https://github.com/atb00ker/rsauth). Never write authentication code from scratch. Follow [DotMCP security](https://github.com/atb00ker/dotmcp/blob/main/development/rules/SECURITY.md) and the [RSAuth integration guide](https://github.com/atb00ker/rsauth/blob/main/docs/integration.md).

`packages/routes/src/helpers/auth.rs` is the only module of the server that names `rsauth`: it mounts the router and guard under `/api` and turns the caller into core's `Actor`. Keep RSAuth types out of `packages/core`, and reference `auth.users (id)` for account relationships.

Passwords use OPAQUE. The web client is `apps/web/src/auth/opaque/`, on `@serenity-kit/opaque` with its default suite, and no request may carry a password. Every client that proves a password sends `serverProof`, made for the origin it talks to, which has to be the server's `AUTH_PUBLIC_URL`. The web app keeps the `device` value of a sign-in for each server and username, also after signing out, and never logs it. Bump the `rsauth` crate and `@rsauth/contracts` to the same commit together. Shell tests get a session from `scripts/tests/e2e/session.mjs`.
