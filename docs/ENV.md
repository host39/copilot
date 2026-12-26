# Environment Variables

Every setting is an environment variable. The Rust binaries read the process environment only; nothing reads a file by itself.

| Where | How the variables get there |
| --- | --- |
| Development | `make setup` (through `scripts/env.dev.sh`) copies `apps/api/.env.sample` to `apps/api/.env.local` and `apps/web/.env.example` to `apps/web/.env.local`, and `apps/api/providers.sample.toml` to `apps/api/providers.toml`, when they are missing, and fills in a generated `SECRET_KEY` when the API's is blank. `scripts/with-env.sh <file> <command>` loads a file first (variables already set in the shell win), which is how `make dev`, `make migrate`, `make seed`, and `scripts/tests/integration.sh` use `apps/api/.env.local` |
| Compose | [`deploy/compose.yml`](../deploy/compose.yml) sets most of them and reads the rest from the shell or `deploy/.env` (see [SELF-HOSTING.md](./SELF-HOSTING.md)) |
| Image | The `Dockerfile` sets `HOST=0.0.0.0`, `PORT=3000`, `WEB_DIR=/app/web`, and glibc's `MALLOC_MMAP_THRESHOLD_=1048576` (buffers of 1 MiB and more go back to the system when freed) |

Values are trimmed, and a blank value counts as unset. Invalid or missing variables stop the process with a dotted key and every offending name at once, for example `api.config.env.invalid ENVIRONMENT, PORT, AUTH_SETUP_TOKEN`; the `DB_*` ones are reported as `database.env.invalid DB_HOST, DB_PORT`.

## Who Reads What

| Binary | Variables |
| --- | --- |
| `server` | [Server](#server), [Database](#database), and [Identity](#identity-rsauth) |
| `migrate` | `ENVIRONMENT`, `LOG_LEVEL`, [Database](#database), and the [roles](#migrate-roles) |
| `seed` | `ENVIRONMENT`, `LOG_LEVEL`, [Database](#database), and the [seed settings](#seed) |

## Server

| Variable | Required | Default | Description |
| --- | --- | --- | --- |
| `ENVIRONMENT` | Yes | none | `local`, `development`, `staging`, or `production`. `local` means readable logs, localhost allowed by CORS, and `DB_SSL` off by default; every other value means one JSON object per log line and `DB_SSL` on by default. `seed` refuses to run in `production` |
| `HOST` | No | `127.0.0.1` | Bind address (`0.0.0.0` in the image) |
| `PORT` | No | `3000` | HTTP port, 1 to 65535 |
| `LOG_LEVEL` | No | `info` | `debug`, `info`, `warn`, or `error`, for every crate except rmcp, whose own events never reach the log (they can carry tool server URLs and server text; `copilot-mcp` logs `mcp.*` events instead) |
| `CORS_ALLOWED_ORIGINS` | No | none | Comma-separated origins browsers may call from, exactly as they send them (`https://app.example.com`, `tauri://localhost`): no path, wildcard, or suffix. A wrong entry stops the server at start. Only needed when a web build on another origin calls this server (`PUBLIC_API_URL`); the image serves the web app from its own origin. Localhost is always allowed in `local` |
| `SECRET_KEY` | Yes | none | 32 random bytes in standard base64 (`openssl rand -base64 32`; surrounding whitespace ignored). Seals tool server headers and sign-ins with AES-256-GCM. Keep it with your backups: a different key makes every stored secret unreadable, and the app then asks for each key again ("Key must be re-entered") |
| `PROVIDERS_FILE` | No | none | Path of the TOML file with the connections to model providers ([PROVIDERS.md](./PROVIDERS.md)). Read at the start; a mistake in it stops the server. Unset: Copilot has no AI |
| `ALLOW_PRIVATE_NETWORK` | No | `admins` | `none`, `admins`, or `all`: whose tool servers may reach private and loopback addresses (RFC 1918, loopback, unique local `fc00::/7`, CGNAT `100.64.0.0/10`). `admins`: those an administrator owns. The connections of `PROVIDERS_FILE` may too, unless it is `none`. Plain `http` URLs are allowed only to such addresses. Link-local and cloud metadata addresses are always blocked. See [Private Network](./SELF-HOSTING.md#private-network-and-ollama) |
| `MAX_UPLOAD_MB` | No | `25` | Per-file upload limit, 1 to 1000 (file bytes live in one Postgres value, at most 1 GB) |
| `MAX_STORAGE_MB_PER_USER` | No | `1024` | Storage per user, 1 to 1048576. Files and text read from documents count. For encrypted accounts, sealed files and records share the limit, with 64 KiB reserved above it for record replacements such as deletions |
| `PUBLIC_URL` | No | none | The origin people reach the server at, for tool server sign-in with OAuth (the callbacks `<PUBLIC_URL>/api/oauth/callback` and `<PUBLIC_URL>/api/oauth/callback/<tag>`, one per sign-in server, and the page they return to, `<PUBLIC_URL>/oauth/done`): `https://host[:port]`, or `http://` with a loopback host (`localhost`, `127.0.0.1`, `[::1]`) for development, without a path, query, or credentials. Unset: sign-in is off (`SIGN_IN_UNAVAILABLE`), and the sign-in routes answer `404`. See [Tool Server Sign-In](./SELF-HOSTING.md#tool-server-sign-in-oauth) |
| `OAUTH_CLIENT_METADATA` | No | `true` | `true` or `false`: whether an `https` `PUBLIC_URL` serves `<PUBLIC_URL>/api/oauth/client` as Copilot's client id to authorization servers that accept Client ID Metadata Documents. `false` when they cannot reach this server (an install on a private network): Copilot then registers dynamically, or uses a client id entered for the server |
| `MCP_STDIO_ENABLED` | No | `false` | `true` or `false`: whether administrators may add and run stdio tool servers, programs on this server that speak MCP over stdin and stdout. Each program runs without a shell and with only the environment variables entered for it; the setting and the owner's administrator role are checked again before every start. See [Local (stdio) MCP Servers](./SELF-HOSTING.md#local-stdio-mcp-servers) |
| `MCP_STDIO_DIR` | With `MCP_STDIO_ENABLED=true` | none | Absolute path of the folder under which each stdio server gets its working directory (created owner-only on first use); the server's user must be able to write it. Required when stdio is on, else the server stops at start (`api.config.env.invalid MCP_STDIO_DIR`) |
| `FEATURE_MEMORY`, `FEATURE_RETRIEVAL`, `FEATURE_SPECIALISTS`, `FEATURE_PLUGINS` | No | `true` | `true` or `false`: whether this server has [the optional feature](#optional-features) |
| `FEATURE_RAG` | No | `false` | `true` or `false`: whether this server takes Word files (DOCX) and reads their text and that of PDFs ([optional features](#optional-features)). Needs `FEATURE_RETRIEVAL` |
| `WEB_DIR` | No | none | Directory of the built web bundle (it must hold `index.html`). The server then serves it for every `GET` outside `/api` and `/health`, with `index.html` for client routes and the `.br` or `.gz` copy when one exists and the browser accepts it; the image sets `/app/web` |

### Optional Features

| Feature | Variable | Cargo feature | What it is |
| --- | --- | --- | --- |
| Memories | `FEATURE_MEMORY` | `memory` | Short facts a user keeps for every chat or for the chats of one assistant or agent, and the ones a model proposes |
| Search | `FEATURE_RETRIEVAL` | `retrieval` | Tools that let a model search the chat's text files and the user's other chats, with Postgres full-text search |
| Documents | `FEATURE_RAG` | `rag` (includes `retrieval`) | Reads the text of PDF and Word files (DOCX) in the background, so search finds their pages and headings and answers cite them, and a model gets the text of a file it cannot take itself ([ADR-012](./adr/012-optional-rag.md)) |
| Specialists | `FEATURE_SPECIALISTS` | `specialists` | Assistants without privileges, agents, and handing work to them ([ADR-010](./adr/010-specialists-are-projects.md), [ADR-017](./adr/017-lasting-chats.md)). Assistants with privileges are always there. The user's switch is for handing over work only |
| Plugins | `FEATURE_PLUGINS` | `plugins` | Skills, rules, workflows, and tool servers that users install from marketplaces ([ADR-006](./adr/006-plugin-marketplace.md)) |

All but documents are on by default and light: they run inside the server and Postgres, with no worker, embedding model, or extension, so there is nothing to size the hardware for. A text file is indexed when it is first searched.

Documents are off by default. With `FEATURE_RAG=true` the server reads one file at a time in a process of its own, with at most 1 GiB of address space, 60 seconds of CPU time, and two minutes in all, so leave that much memory free. It stores the text in Postgres, up to 16 MiB per file. A file over 100 MiB or 5,000 pages, an encrypted one, and a damaged one are marked with the reason, and a PDF stays usable as before. Pages without text, such as scans, are counted, and read only by a [vision model of your choice](./PROVIDERS.md#scans). With an [`[embedding]` model](./PROVIDERS.md#embeddings) and a Postgres that has `pgvector`, a search also finds passages that say the same in other words. Word files give their headings, paragraphs, lists, and tables; notes, comments, headers, and images are left out. Without the feature, Word files are refused.

Turning a variable off needs a restart. The feature then adds nothing to a turn, its routes answer `422` (`FEATURE_OFF`), and its rows stay for when it comes back. `cargo build -p copilot-api --no-default-features` leaves the code out, and `--features memory`, `--features retrieval`, `--features rag`, `--features specialists`, or `--features plugins` adds one back. A build without a feature has no such routes, and its variable cannot turn it on. The tables exist in every build, except the vectors of the search by meaning: `migrate` makes those only with `FEATURE_RAG=true` and `pgvector` (0.7 or newer). The web app shows a feature's screens only while the server has it on, and `FEATURE_MEMORY=false pnpm --filter @copilot/web build` leaves them out of the bundle (`FEATURE_RETRIEVAL`, `FEATURE_RAG`, `FEATURE_SPECIALISTS`, and `FEATURE_PLUGINS` work the same way, and a build without search has no documents either; the image has all of them). `GET /api/capabilities` lists the features the server has on.

Within that, each user has their own switches in Settings, Features (`PATCH /api/settings`): `memories` (on), `proposeMemories` (off, in Settings, Memory), `search` (off), `documents` (off), `specialists` (off), and `plugins` (on).

## Database

Read by `server`, `migrate`, and `seed`. Each process opens at most 4 connections (`DB_POOL_MAX`, a constant) and waits up to 30 seconds for one.

| Variable | Required | Default | Description |
| --- | --- | --- | --- |
| `DB_HOST` | Yes | none | Postgres host |
| `DB_PORT` | Yes | none | Postgres port |
| `DB_NAME` | Yes | none | Postgres database name |
| `DB_USER` | Yes | none | Postgres role. The server can connect as `copilot_server`, the role `migrate` creates (see `DB_SERVER_PASSWORD`); `migrate` needs the database owner |
| `DB_PASSWORD` | Yes | none | That role's password (inject it from your secret store outside `local`) |
| `DB_SSL` | No | off for `local`, on elsewhere | `true` or `false`; overrides the default. With SSL on, connections use `verify-full`: the certificate must chain to a trusted root and match `DB_HOST` |
| `DB_SSL_ROOT_CERT` | No | bundled Mozilla roots | PEM file with the CA that signed the server certificate (for example a cloud provider bundle) |

### Migrate Roles

Read by `migrate` only, after it applies the migrations (rsauth's `auth` migrations first, then Copilot's).

| Variable | Required | Default | Description |
| --- | --- | --- | --- |
| `DB_SERVER_PASSWORD` | No | none | Creates or updates the role `copilot_server` with this password and grants it the rows of every table in `public` and `auth` (no DDL, no superuser), for the server to connect as (`DB_USER=copilot_server`). Unset: the role is left alone, and the server uses `DB_USER` as given |
| `DB_READONLY_USER` | No | none | Must be `readonly` when set: creates the role `readonly` for analytics, which may read only the registered columns (no messages, file contents or names, instructions, secrets, or anything in `auth`) |
| `DB_READONLY_PASSWORD` | No | none | Password for the readonly role. Both readonly variables unset: the role is left alone; one without the other is an error |

### Seed

Read by `seed` only (`make seed`, development data).

| Variable | Required | Default | Description |
| --- | --- | --- | --- |
| `SEED_DIR` | No | `packages/database/seed` | Root folder that holds seed folders (`local` by default; pass another folder name as the first argument) |
| `SEED_SKIP_IF_POPULATED` | No | none | `1` enables `SEED_SKIP_QUERY` |
| `SEED_SKIP_QUERY` | No | none | SQL returning one boolean; `true` skips the seed |

## Identity (rsauth)

rsauth reads these itself (`AuthConfig::parse`); one startup error names every invalid one together with the server's. Numbers are whole numbers from 1.

| Variable | Required | Default | Description |
| --- | --- | --- | --- |
| `AUTH_PUBLIC_URL` | Yes | none (`http://localhost:4000` in `.env.sample`) | The address people open Copilot at, such as `https://copilot.example.com`, without a path. `http://` works for `localhost` and other loopback addresses only. Every sign-in is made for it, so with another value nobody can sign in with a password (`rsauth.opaque.server-mismatch` in the log) |
| `AUTH_OPAQUE_SETUP` | Yes | none | The server's side of password sign-in: `opaque-v1:` and base64url, printed by `server opaque-setup`. The same on every instance. Every password depends on it: keep it with your backups |
| `AUTH_OPAQUE_SETUP_PREVIOUS` | No | none | The setup that `AUTH_OPAQUE_SETUP` replaced. Set it while people sign in once more, which moves their password to the new setup, then remove it |
| `AUTH_OPAQUE_ENROLL_HOURS` | No | `72` | How long the link that sets the password of an invited or reset account works, 1 to 720 |
| `AUTH_ENCRYPTION_KEY` | Yes | none | 32 random bytes in base64url (`openssl rand -base64 32 \| tr '+/' '-_' \| tr -d '='`). Seals display names in the database. Keep it with your backups: without it no account opens |
| `AUTH_VAULT` | No | `true` | Holds the keys of [encrypted accounts](./encryption.md), each sealed by its owner. Cannot be turned off: without it the server could not tell who is encrypted and would take their plaintext |
| `AUTH_REGISTRATION` | No | `off` (`open` in `.env.sample`) | Sign-ups after the first account: `off` (an administrator adds people in Settings, Users), `pending` (an administrator approves each one), or `open` |
| `AUTH_SETUP_TOKEN` | No | generated | The token the first registration needs (that account becomes the administrator): 16 or more characters without whitespace. Unset: the server generates one at each start and logs it (`rsauth.setup.token-issued`) while no account exists |
| `AUTH_SESSION_TTL_DAYS` | No | `30` | Sliding session lifetime: a session unused this long ends. 1 to 3650 |
| `AUTH_SESSION_MAX_DAYS` | No | `90` | Absolute session lifetime, 1 to 3650 and at least `AUTH_SESSION_TTL_DAYS` |
| `AUTH_TRUSTED_PROXIES` | No | none | Comma-separated IPs or CIDRs (`10.0.0.0/8, ::1`) whose `X-Forwarded-For` is trusted for the client address. List what connects to the server on behalf of clients (your reverse proxy, or Docker's port proxy, see [Trusted Proxies](./SELF-HOSTING.md#trusted-proxies)); otherwise every client shares one address in the per-IP limits below |
| `AUTH_LOCKOUT_THRESHOLD` | No | `5` | Wrong passwords in a row before the account locks |
| `AUTH_LOCKOUT_MINUTES` | No | `15` | First lockout length, up to 525600; each lockout in a row doubles it |
| `AUTH_LOCKOUT_MAX_MINUTES` | No | `60` | Longest lockout, up to 525600 and at least `AUTH_LOCKOUT_MINUTES` |
| `AUTH_IP_FAILURE_LIMIT` | No | `30` | Failed sign-ins per client address per 15 minutes |
| `AUTH_RATE_LIMIT_PER_MINUTE` | No | `60` | Requests per client address per minute to the public auth routes |

## Authentication

Authentication comes from rsauth and has no bypass setting. Its routes live under `/api/auth/*` and `/api/admin/users*`, and its guard answers `401` on every other `/api` route without a valid `Authorization: Bearer <token>`. Public: `GET /api/auth/setup`, the sign-in, registration, and enrollment steps under `/api/auth/opaque/*`, `/health`, `/health/ready`, the tool server sign-in's `GET /api/oauth/callback`, `GET /api/oauth/callback/{tag}`, and `GET /api/oauth/client` (with `PUBLIC_URL`), and the web bundle outside `/api`.

The server starts only when rsauth's `auth` migrations are applied (`migrate` runs them before Copilot's); otherwise it stops with `api.server.start.failed api.auth.start.failed: Auth schema is out of date: run migrations`. Passwords use OPAQUE ([RFC 9807](https://www.rfc-editor.org/rfc/rfc9807)): the password never leaves the device, and the server keeps a record it cannot open. An administrator invites or resets an account with a link that works once, on which the person sets their own password. While no account exists, the first registration needs the setup token, and that account becomes the administrator.

`scripts/test-bruno.sh` registers three run-unique accounts in the database it tests (the first one becomes the administrator of an empty database), so register your own account first, or create a throwaway database and run `DB_NAME=<name> make migrate test-bruno`. The server it starts gets `AUTH_REGISTRATION=open` and a setup token unless the shell sets them.

## Compose

[`deploy/compose.yml`](../deploy/compose.yml) passes the variables above to the containers and reads these itself:

| Variable | Required | Default | Description |
| --- | --- | --- | --- |
| `SECRET_KEY`, `AUTH_OPAQUE_SETUP`, `AUTH_ENCRYPTION_KEY`, `DB_PASSWORD`, `DB_SERVER_PASSWORD` | Yes | none | The five secrets: `DB_PASSWORD` is the database owner's (Postgres and `migrate`), `DB_SERVER_PASSWORD` the server role's |
| `AUTH_PUBLIC_URL` | Yes | none | The address people open: `http://127.0.0.1:3000`, or the one of your reverse proxy |
| `COPILOT_IMAGE` | No | `copilot:local` | The image to run instead of building one from this checkout: a release's `ghcr.io/host39/copilot:<version>` |
| `COPILOT_SUBNET`, `COPILOT_GATEWAY` | No | `172.31.239.0/24`, `172.31.239.1` | The compose network; change both (and `AUTH_TRUSTED_PROXIES`) when the subnet overlaps one of the host's networks |
| `AUTH_TRUSTED_PROXIES` | No | `172.31.239.1` | The compose network's gateway, which is where Docker's port proxy connects from |
| `PROVIDERS_FILE` | No | the sample (no connections) | The providers file on the host, relative to `deploy/`; mounted read-only. The provider keys it names go in `deploy/providers.env`, which is optional ([PROVIDERS.md](./PROVIDERS.md)) |
| `ALLOW_PRIVATE_NETWORK`, `AUTH_REGISTRATION`, `AUTH_SETUP_TOKEN`, `LOG_LEVEL` | No | `admins`, `off`, generated, `info` | Passed through |
| `PUBLIC_URL`, `OAUTH_CLIENT_METADATA` | No | unset, `true` | Passed through (tool server sign-in) |
| `FEATURE_MEMORY`, `FEATURE_RETRIEVAL`, `FEATURE_SPECIALISTS`, `FEATURE_PLUGINS` | No | `true` | Passed through ([optional features](#optional-features)) |
| `FEATURE_RAG` | No | `false` | Passed through, to `migrate` too ([optional features](#optional-features)) |
| `POSTGRES_IMAGE` | No | Postgres 19 | Another Postgres 19 image, such as one with `pgvector` for the [search by meaning](./SELF-HOSTING.md#search-by-meaning) |
| `MCP_STDIO_ENABLED`, `MCP_STDIO_DIR` | No | `false`, unset | Passed through (stdio tool servers; the default image has no runtimes for them, see [the recipes](./SELF-HOSTING.md#local-stdio-mcp-servers)) |

The compose file fixes `ENVIRONMENT=production`, `DB_SSL=false` (Postgres never leaves the compose network), and the database name and roles.

## Web (`apps/web/.env.local`)

The web client calls the server that served it (`/api` and `/health` on the same origin); the image and `WEB_DIR` serve both from one origin. In development the dev server (port 4000) proxies `/api` and `/health` to the API.

| Variable | Required | Default | Description |
| --- | --- | --- | --- |
| `API_PROXY_TARGET` | No | `http://localhost:3000` | Where the dev server proxies `/api` and `/health` (for example a worktree's API on another port) |
| `PUBLIC_API_URL` | No | none (same origin) | Another server to call directly, inlined at build time: requests go to `<PUBLIC_API_URL>/api/...` and `<PUBLIC_API_URL>/health`, and that server must list this origin in `CORS_ALLOWED_ORIGINS` and have `<PUBLIC_API_URL>` as its `AUTH_PUBLIC_URL` |

Native builds ignore both: they call the server URL stored by the Connect screen. The Tauri CLI sets two more for the dev server it starts (`make dev-desktop`, `make dev-apk`); nobody sets them by hand. `TAURI_ENV_PLATFORM` makes the dev server keep port 4000 (the shell's `devUrl`) instead of moving to a free port, and `TAURI_DEV_HOST` (with `tauri android dev --host`) makes it listen on that address, with live reload connecting there, so a phone on the network can load it. Release signing for Android reads `ANDROID_KEYSTORE_PATH` and its passwords ([apps/apk/README.md](../apps/apk/README.md#release-signing)).

## Development Tools

| Variable | Used by | Description |
| --- | --- | --- |
| `DATABASE_URL` | `scripts/tests/test-db.sh` | Set by `scripts/tests/test-db.sh` to the `postgres` maintenance database on the `DB_*` server, where `#[sqlx::test]` creates one throwaway database per test |
| `BASE_URL` | `scripts/test-bruno.sh` | Test a server that is already running instead of starting this checkout's |
| `SMOKE_API_PORT`, `SMOKE_FAKE_PORT` | `scripts/tests/smoke.sh` | Ports of the API and the fake model server the smoke test starts (`3091`, `4091`) |
| `SMOKE_HOME_ASSISTANT` | `scripts/tests/smoke.sh` | Set to `1` to include the [virtual light test](../scripts/tests/mockllm/README.md#routed-tools) in a disposable Docker container. Off by default |
| `SMOKE_BIN_DIR` | `scripts/tests/smoke.sh` | A folder with prebuilt `server`, `migrate`, and `mockllm` binaries (CI); otherwise the debug builds |
| `MOCKLLM_HOST`, `MOCKLLM_PORT`, `MOCKLLM_KEY`, `MOCKLLM_CHUNK_MS`, `MOCKLLM_SLOW_MS`, `MOCKLLM_MCP_TOKEN` | `make mockllm` | The fake model server's address, key, pacing, and MCP token ([scripts/tests/mockllm/README.md](../scripts/tests/mockllm/README.md)) |
