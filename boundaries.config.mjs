// Dependency boundaries between workspace crates, checked by `pnpm boundaries`
// (scripts/boundaries.mjs). Cargo already limits a crate to what its Cargo.toml lists; these
// rules stop the wrong entries from being added there.
//
// `forbidden`: `from` is a crate name; `to` lists crates it must not depend on directly (normal or
// build dependencies; dev-dependencies are only compiled for tests and are not checked). A `to`
// entry may name a crate that is not a dependency of anything yet.
//
// `only` lists everything a crate may depend on, so a new dependency fails until it is approved.
//
// `limited`: `from` may depend on `to` only with default features off and no features beyond
// `features`.
//
// Identity comes from rsauth, through its `rsauth` facade only (the inner crates may
// change in any release). Only `copilot-routes` and `copilot-database` may depend on it:
// `copilot-routes` with the `axum` and `postgres` features (and only in `helpers/auth.rs`, which a test checks),
// `copilot-database` only with the `migrate` feature, for the `auth` migrations.

const RSAUTH = [
  "rsauth",
  "rsauth-axum",
  "rsauth-contracts",
  "rsauth-core",
  "rsauth-crypto",
  "rsauth-postgres",
];

const ADAPTERS = ["copilot-documents", "copilot-mcp", "copilot-providers", "copilot-security"];

/** Every crate that is part of the product (the image builds from these). */
const PRODUCT = [
  "copilot-api",
  "copilot-contracts",
  "copilot-core",
  "copilot-database",
  "copilot-device",
  "copilot-logger",
  "copilot-middleware",
  "copilot-records",
  "copilot-routes",
  ...ADAPTERS,
];

/** Dev-only test binaries under `scripts/tests/` (never in the image). */
const TOOLS = ["mockllm"];

/** Outbound adapters implement core ports only: no HTTP server, database, or identity crates. */
function adapterRule(crate) {
  return {
    name: `${crate.replace("copilot-", "")}-adapter-only`,
    severity: "error",
    comment: `${crate} implements core ports only: no apps, database, contracts, middleware, other adapters, rsauth, axum, sqlx, or utoipa`,
    from: crate,
    to: [
      "copilot-api",
      "copilot-contracts",
      "copilot-database",
      "copilot-middleware",
      "copilot-routes",
      ...ADAPTERS.filter((adapter) => adapter !== crate),
      ...RSAUTH,
      "axum",
      "sqlx",
      "utoipa",
    ],
  };
}

/**
 * @typedef {{ name: string, severity: "error" | "warn", comment: string, from: string, to?: string[], only?: string[] }} Forbidden
 * @typedef {{ name: string, severity: "error" | "warn", comment: string, from: string, to: string, features: string[] }} Limited
 * @type {{ forbidden: Forbidden[], limited: Limited[] }}
 */
export default {
  forbidden: [
    {
      name: "core-approved-only",
      severity: "error",
      comment:
        "packages/core may depend on these crates only. Put IO, frameworks and SDKs behind a port in an adapter crate; only the owner approves a new one (DotMCP domain-driven-design skill)",
      from: "copilot-core",
      only: [
        "async-trait",
        "base64",
        "bytes",
        "chrono",
        "croner",
        "futures-util",
        "getrandom",
        "idna_adapter",
        "jiff",
        "miniz_oxide",
        "serde_json",
        "sha2",
        "thiserror",
        "tokio-util",
        "tracing",
        "url",
        "uuid",
      ],
    },
    {
      name: "core-no-infrastructure",
      severity: "error",
      comment:
        "packages/core must not depend on adapters, apps, contracts, identity, or HTTP/database/crypto/logging implementations",
      from: "copilot-core",
      to: [
        "copilot-api",
        "copilot-contracts",
        "copilot-database",
        "copilot-logger",
        "copilot-middleware",
        "copilot-routes",
        ...ADAPTERS,
        ...RSAUTH,
        "aes-gcm",
        "argon2",
        "axum",
        "hyper",
        "reqwest",
        "rmcp",
        "sqlx",
        "sse-stream",
        "tokio",
        "tower",
        "tower-http",
        "tracing-subscriber",
        "utoipa",
      ],
    },
    ...ADAPTERS.map(adapterRule),
    {
      name: "database-no-apps",
      severity: "error",
      comment:
        "packages/database must not depend on apps, adapters, HTTP crates, or rsauth's inner crates (the rsauth facade runs the auth migrations)",
      from: "copilot-database",
      to: [
        "copilot-api",
        "copilot-middleware",
        "copilot-routes",
        ...ADAPTERS,
        ...RSAUTH.filter((crate) => crate !== "rsauth"),
        "axum",
        "tower-http",
        "utoipa",
      ],
    },
    {
      name: "records-core-only",
      severity: "error",
      comment:
        "packages/records maps rows to core entities for any database: no repositories, apps, adapters, or rsauth",
      from: "copilot-records",
      to: [
        "copilot-api",
        "copilot-contracts",
        "copilot-database",
        "copilot-middleware",
        "copilot-routes",
        ...ADAPTERS,
        ...RSAUTH,
        "axum",
        "utoipa",
      ],
    },
    {
      name: "device-no-server",
      severity: "error",
      comment:
        "packages/device runs an encrypted account on its own device: no apps, Postgres, or accounts of the server. Its keys and all cryptography are the rsauth facade's",
      from: "copilot-device",
      to: [
        "copilot-api",
        "copilot-database",
        ...RSAUTH.filter((name) => name !== "rsauth"),
        "sqlx",
      ],
    },
    {
      name: "middleware-no-database",
      severity: "error",
      comment: "packages/middleware must not depend on packages/database, adapters, or rsauth",
      from: "copilot-middleware",
      to: ["copilot-database", "copilot-routes", ...ADAPTERS, ...RSAUTH, "sqlx"],
    },
    {
      name: "logger-no-database",
      severity: "error",
      comment: "packages/logger must not depend on packages/database",
      from: "copilot-logger",
      to: ["copilot-database", "copilot-routes", "sqlx"],
    },
    {
      name: "api-entrypoint-only",
      severity: "error",
      comment: "apps/api only starts copilot-routes: no HTTP, database, or identity of its own",
      from: "copilot-api",
      to: ["copilot-database", ...RSAUTH, "axum", "sqlx"],
    },
    {
      name: "routes-rsauth-facade-only",
      severity: "error",
      comment:
        "packages/routes depends on no app, and uses rsauth through its facade crate only, never the inner crates",
      from: "copilot-routes",
      to: ["copilot-api", ...RSAUTH.filter((crate) => crate !== "rsauth"), "sqlx"],
    },
    {
      name: "contracts-no-infrastructure",
      severity: "error",
      comment:
        "packages/contracts must stay transport-agnostic (no core, database, adapters, apps, rsauth, axum, or sqlx)",
      from: "copilot-contracts",
      to: [
        "copilot-api",
        "copilot-core",
        "copilot-database",
        "copilot-routes",
        ...ADAPTERS,
        ...RSAUTH,
        "axum",
        "sqlx",
      ],
    },
    {
      name: "mockllm-standalone",
      severity: "error",
      comment:
        "scripts/tests/mockllm is a dev-only fake of the providers and an MCP server: axum, tokio, serde, rmcp and the like only, never a Copilot crate, rsauth, or sqlx",
      from: "mockllm",
      to: [...PRODUCT, ...RSAUTH, "sqlx"],
    },
    ...PRODUCT.map((crate) => ({
      name: `${crate.replace("copilot-", "")}-no-dev-tools`,
      severity: "error",
      comment: `${crate} must not depend on the dev-only test crates under scripts/tests/, so they stay out of the release build and the image`,
      from: crate,
      to: TOOLS,
    })),
  ],
  limited: [
    {
      name: "routes-rsauth-axum-postgres",
      severity: "error",
      comment:
        'packages/routes uses the rsauth facade for its router, guard, Postgres storage, and the password sign-in: default-features = false, features = ["axum", "password", "postgres"] (dev-dependencies may add "testing")',
      from: "copilot-routes",
      to: "rsauth",
      features: ["axum", "password", "postgres"],
    },
    {
      name: "database-rsauth-migrate-only",
      severity: "error",
      comment:
        'packages/database uses the rsauth facade for the auth migrations only: default-features = false, features = ["migrate"]',
      from: "copilot-database",
      to: "rsauth",
      features: ["migrate"],
    },
  ],
};
