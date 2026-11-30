# Run Copilot on Your Desktop

How to try Copilot on your own computer, from this checkout. These steps assume a Linux desktop (Ubuntu 24.04 or similar); macOS works the same way for the server and the web app.

## 1. Install the Prerequisites

| Tool | Version | Notes |
| --- | --- | --- |
| Git | any | With access to `host39/copilot` and `host39/rsauth` (private) |
| Rust | stable | Install [rustup](https://rustup.rs); `rust-toolchain.toml` picks the toolchain on the first build |
| Node.js | 22 (`.nvmrc`) | For example `nvm install 22` |
| pnpm | 10 | `corepack enable` (the version comes from `package.json`) |
| Docker | with Compose | Runs the local Postgres |
| Make | any | |
| `jq`, `psql` | optional | Only for `make smoke`, `make e2e`, and the other test scripts |

Both pnpm and Cargo download `host39/rsauth` from GitHub, so Git on your desktop must be able to read that private repository. Check with:

```bash
git ls-remote https://github.com/host39/rsauth HEAD
```

If that asks for a password or fails, sign in with the GitHub CLI and let it set up Git:

```bash
gh auth login
```

```bash
gh auth setup-git
```

## 2. Get the Code

```bash
git clone https://github.com/host39/copilot.git
```

```bash
cd copilot
```

## 3. Set Up Once

This installs the dependencies, writes `apps/api/.env.local` (with a fresh `SECRET_KEY`), starts Postgres in Docker, applies the migrations, and loads the local seed:

```bash
make setup
```

## 4. Start the App

```bash
make dev
```

This starts Postgres, the API on <http://localhost:3000>, and the web dev server on <http://localhost:4000>. Leave it running.

## 5. Create the First Account

While no account exists, the API prints a setup token in its log (look for `rsauth.setup.token-issued` in the `make dev` output; it changes at every start). Open <http://localhost:4000>, create the administrator account with that token, and follow the setup.

## 6. Try It without an API Key

In a second terminal, start the fake model and tool server on port 4010:

```bash
make mockllm
```

Then, in the app's setup or in Settings:

- Add an **OpenAI-compatible** connection with the base URL `http://127.0.0.1:4010/v1` and the key `fake-key` (or an **Anthropic-compatible** one with `http://127.0.0.1:4010`).
- Optionally add a tool server at `http://127.0.0.1:4010/mcp` (tools `echo` and `add`).

Send `hello` for a streamed echo, `think` for reasoning, `tool echo {"text": "hi"}` for a tool call to approve, or `failed 429` for a provider error. Every keyword is in [scripts/tests/mockllm/README.md](./scripts/tests/mockllm/README.md).

To use a real model instead, add a connection with your provider's key (OpenAI, Anthropic, Gemini, OpenRouter) or an Ollama address.

## 7. Try the Linux App (Optional)

The desktop app wraps the same web app with Tauri and needs WebKitGTK:

```bash
sudo apt-get install -y libwebkit2gtk-4.1-dev libxdo-dev libssl-dev librsvg2-dev patchelf file xdg-utils
```

Keep the API running (`make dev`, or `make dev-api` for the API alone), then open the app on the web dev server:

```bash
make deb-dev
```

When it asks for the server, enter `http://localhost:3000`. To build an installable package instead, run `make deb-build`; the `.deb` lands in `target/tauri/release/bundle/deb/`. More in [apps/deb/README.md](./apps/deb/README.md); the Android app is in [apps/apk/README.md](./apps/apk/README.md).

## Stopping and Cleaning Up

- Stop `make dev` and `make mockllm` with `Ctrl+C`.
- `pnpm db:stop` stops Postgres and keeps its data.
- `make clean` removes build output, dependencies, and the database volume (all local data).

## Troubleshooting

- **`pnpm install` fails with 403 on `host39/rsauth`:** Git cannot read the private repository; see step 1.
- **Port 3000 or 4000 is taken:** stop whatever uses it; the web dev server insists on port 4000.
- **The setup token scrolled away:** restart `make dev`; a new token is issued at each start while no account exists.
- **Something else:** every environment variable is in [docs/env.md](./docs/env.md), and the full command list is in [README.md](./README.md#development).

## Running It as a Server Instead

To run the released image with Docker Compose instead of a development setup, follow [Quick Start](./README.md#quick-start) in the README and [docs/self-hosting.md](./docs/self-hosting.md).
