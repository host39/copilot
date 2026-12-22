---
paths:
  - "apps/api/src/helpers/auth.rs"
  - "apps/api/src/helpers/bootstrap.rs"
  - "packages/core/src/shared/actor.rs"
  - "**/*auth*"
  - "**/*session*"
  - "**/*password*"
---

# RSAuth Integration

Users, sessions, passwords, roles and user administration come from [RSAuth](https://github.com/atb00ker/rsauth). Never write authentication code from scratch. Follow [DotMCP security](https://github.com/atb00ker/dotmcp/blob/main/development/rules/SECURITY.md) and the [RSAuth integration guide](https://github.com/atb00ker/rsauth/blob/main/docs/integration.md).

`apps/api/src/helpers/auth.rs` is the only module that names `rsauth`: it mounts the router and guard under `/api` and turns the caller into core's `Actor`. Keep RSAuth types out of `packages/core`, and reference `auth.users (id)` for account relationships.
