# Self-Hosting

Copilot runs as one server process next to one Postgres database. The image holds everything: the `server` binary (the API, which also serves the web app), the `migrate` binary (rsauth's `auth` migrations, then Copilot's, plus the database roles), and the web bundle at `/app/web`. File bytes live in Postgres too, so keep a database backup and preserve the matching server secrets separately. Run exactly one server per database ([ADR-005](./adr/005-copilot-architecture.md)): runs, the scheduler, and stream limits live in that process.

What it needs: Docker with Compose v2, a few hundred MB of disk for the image and Postgres (plus the files people upload), and little memory (the server idles at about 31 MB). Each release publishes the image as `ghcr.io/host39/copilot:<version>` (amd64), so an install downloads about 25 MB and builds nothing. Building it from source instead compiles the Rust binaries, which takes a few minutes and a couple of GB of memory once.

## What Runs

[`deploy/compose.yml`](../deploy/compose.yml) starts three services:

| Service | Role |
| --- | --- |
| `postgres` | Postgres 19 with one named volume (`postgres`), reachable only on the compose network |
| `migrate` | The image with `command: migrate`: runs on every `up` and exits; connects as the database owner (`copilot`), applies rsauth's `auth` migrations, then Copilot's, and creates or updates the server's role |
| `copilot` | The server, started only after `migrate` succeeded; connects as `copilot_server` and listens on `127.0.0.1:3000` |

The image is built from the [`Dockerfile`](../apps/api/Dockerfile) of the API in three stages: the web bundle with Node and pnpm (plus `.gz` and `.br` copies the server sends to browsers that accept them), the Rust binaries in the `dist` profile (release with fat LTO, one codegen unit, and no symbols), and a distroless `cc-debian12` runtime (glibc, CA roots, and tzdata; no shell or package manager) that runs as its unprivileged `nonroot` user. Every base image is pinned by digest.

## Install

For an earlier development installation, read [Upgrades](#upgrades) first. Use a separate deployment, for example on another host, to avoid reusing its Compose project, volume or secrets.

Pick a release from the [releases page](https://github.com/host39/copilot/releases) (the commands use `v0.1.0`) and check out its tag, which holds the matching `deploy/compose.yml`:

```bash
git clone --branch v0.1.0 https://github.com/host39/copilot.git
cd copilot

umask 077
cat >deploy/.env <<EOF
COPILOT_IMAGE=ghcr.io/host39/copilot:0.1.0
AUTH_PUBLIC_URL=http://127.0.0.1:3000
AUTH_OPAQUE_SETUP=$(docker run --rm ghcr.io/host39/copilot:0.1.0 server opaque-setup)
AUTH_ENCRYPTION_KEY=$(openssl rand -base64 32 | tr '+/' '-_' | tr -d '=')
DB_PASSWORD=$(openssl rand -hex 24)
DB_SERVER_PASSWORD=$(openssl rand -hex 24)
EOF

docker compose -f deploy/compose.yml pull
docker compose -f deploy/compose.yml up -d --no-build
docker compose -f deploy/compose.yml logs copilot | grep rsauth.setup.token-issued
```

`--no-build` makes a mistyped `COPILOT_IMAGE` fail instead of quietly building that name from the checkout. To build from source instead (any commit, or a machine the image does not support), run `docker build -f apps/api/Dockerfile -t copilot:local .` first, use that image for `AUTH_OPAQUE_SETUP`, leave `COPILOT_IMAGE` out of `deploy/.env`, and run `docker compose -f deploy/compose.yml up -d --build`.

Open <http://127.0.0.1:3000> on the same machine: the setup screen creates the administrator account with the setup token from the log. Copilot has no AI until you add a connection:

1. Copy `apps/api/providers.sample.toml` to `deploy/providers.toml` and enable the connections you want ([AI Connections](./PROVIDERS.md)). The server reads it as the image's nonroot user, so make it readable (`chmod 644 deploy/providers.toml`) and keep keys out of it.
2. Put the keys it names in `deploy/providers.env`, one `NAME=value` per line, readable by its owner only.
3. Add `PROVIDERS_FILE=./providers.toml` to `deploy/.env` (the path is relative to `deploy/`) and run `up -d` again.

After a later change to `providers.toml`, run `docker compose -f deploy/compose.yml restart copilot`; after a change to `providers.env`, run `up -d`.

For access from other machines, put a [reverse proxy with TLS](#reverse-proxy-with-tls) in front; the server publishes its port on the host's loopback only. Browsers allow the microphone only on `https` origins (and `localhost`), so voice input needs the proxy too.

## Configuration

Compose reads `deploy/.env` (and the shell, which wins) for the variables it passes on. The ones you may want to change:

| Variable | Default | When to change it |
| --- | --- | --- |
| `AUTH_PUBLIC_URL` | none, required | The address people open Copilot at. Change it when you add a [reverse proxy](#reverse-proxy-with-tls) or move to another name |
| `AUTH_SETUP_TOKEN` | generated at each start while no account exists | Set your own (16 or more characters) instead of reading the log |
| `AUTH_REGISTRATION` | `off` | `open` lets anyone who reaches the server sign up, `pending` lets them ask for an account that an administrator approves. With `off` the administrator adds people in Settings, Users, and gives each a link that sets their password |
| `ALLOW_PRIVATE_NETWORK` | `admins` | See [Private Network and Ollama](#private-network-and-ollama) |
| `AUTH_TRUSTED_PROXIES` | the compose gateway | See [Trusted Proxies](#trusted-proxies) |
| `COPILOT_SUBNET`, `COPILOT_GATEWAY` | `172.31.239.0/24`, `172.31.239.1` | When the subnet overlaps one of the host's networks |
| `LOG_LEVEL` | `info` | `debug` while chasing a problem |
| `PUBLIC_URL` | unset (sign-in off) | The address people open Copilot at (`https://copilot.example.com`), for [tool server sign-in](#tool-server-sign-in-oauth) |
| `OAUTH_CLIENT_METADATA` | `true` | `false` when authorization servers cannot reach your server (see [Tool Server Sign-In](#tool-server-sign-in-oauth)) |
| `COPILOT_IMAGE` | `copilot:local` (built from the checkout) | The published image of a release, `ghcr.io/host39/copilot:<version>` |

The compose file fixes `ENVIRONMENT=production` (JSON logs) and `DB_SSL=false` (Postgres never leaves the compose network). Upload limits (`MAX_UPLOAD_MB`, `MAX_STORAGE_MB_PER_USER`) and every other variable are in [ENV.md](./ENV.md); to set one the compose file does not pass, add it to the `copilot` service's `environment` in a `deploy/compose.override.yml` and start with `-f deploy/compose.yml -f deploy/compose.override.yml`.

## Secrets

| Secret | Used by | If it is lost or changed |
| --- | --- | --- |
| `AUTH_OPAQUE_SETUP` | The server: password sign-in (OPAQUE, so the server never sees a password) | Every password stops working, and people need a new link from an administrator. Keep this value with your backups. To replace it, set the old value as `AUTH_OPAQUE_SETUP_PREVIOUS` until everyone has signed in once |
| `AUTH_ENCRYPTION_KEY` | The server seals display names, [account content](./server-data.md#fields), tool credentials and pending OAuth secrets | Existing values need their original key. Follow the [rotation procedure](#rotate-the-server-encryption-key) before removing it |
| `DB_PASSWORD` | Postgres and `migrate`: the database owner, which owns the schema | Postgres sets it only when it creates the volume. To change it later, run `ALTER ROLE copilot PASSWORD '...'` in `psql` first, then update `deploy/.env` |
| `DB_SERVER_PASSWORD` | The server's role `copilot_server`: reads and writes rows only (no DDL, no superuser, no roles) | `migrate` sets the role's password on every `up`, so changing it in `deploy/.env` and running `up -d` rotates it |
| Provider keys (`deploy/providers.env`) | The server: requests to the model providers | Change the key there and run `up -d` |
| `AUTH_SETUP_TOKEN` | The first registration only | Irrelevant once an account exists |

Keep `deploy/.env` and `deploy/providers.env` readable by their owner only (`umask 077` above), out of version control (`.gitignore` covers both), and in your password manager or secret store. The server never holds the owner's password, and it never logs keys, tokens, or passwords (the one exception is a generated setup token, logged while no account exists so you can create the first one).

### Rotate the Server Encryption Key

1. Finish or cancel pending private account restores. Stop the server with `docker compose -f deploy/compose.yml stop copilot`. Leave Postgres running and take a [backup](#backups). Keep a separate copy of the matching keys for as long as you keep that backup.
2. In `deploy/.env`, move the current value to `AUTH_ENCRYPTION_KEY_PREVIOUS`. Set `AUTH_ENCRYPTION_KEY` to a fresh value from `openssl rand -base64 32 | tr '+/' '-_' | tr -d '='`. Leave `AUTH_OPAQUE_SETUP` unchanged.
3. Run `docker compose -f deploy/compose.yml run --rm --no-deps copilot server reseal`. The command uses the server database role. It refuses to proceed while records are staged for restore or while another process is staging them. It rewrites [server-sealed fields](./server-data.md#fields) in batches, then counts values still marked with another key. It skips values already marked with the current key.
4. If the command fails, keep both keys. Check the key values and resolve any row locks. If a restore still has staged records, run the server with both keys so its owner can complete or cancel the restore, then stop it again. Repeat step 3. A partial rotation can leave values under both keys. Never start an old writer during the transition.
5. After a successful run with zero unreadable and zero remaining values, remove `AUTH_ENCRYPTION_KEY_PREVIOUS` and run `docker compose -f deploy/compose.yml up -d --no-deps copilot`. Verify sign-in, display names, settings, assistants and tool connections. Take a new backup.

## First Start

The first registration creates the administrator and needs the setup token. Either set `AUTH_SETUP_TOKEN`, or read the one the server logs while no account exists (a new one at each start, so use the latest):

```bash
docker compose -f deploy/compose.yml logs copilot | grep rsauth.setup.token-issued
```

The administrator manages people in Settings, Users (add, disable, reset a password, unlock, change the role) decides who may use a connection with `access = "selected"`, and is the only one whose tool servers may reach private addresses by default. Every person has their own assistants, chats, files, tool servers, and schedules; nobody sees another person's data.

## Reverse Proxy with TLS

Terminate TLS at a reverse proxy in front of `127.0.0.1:3000` that adds the client's address to `X-Forwarded-For`. The web app, the API, and the streams share that one origin (no CORS). Set `AUTH_PUBLIC_URL` in `deploy/.env` to it, such as `AUTH_PUBLIC_URL=https://copilot.example.com`, and run `up -d`: every sign-in is made for this address, and the server refuses one made for another. Answers stream as server-sent events, which must reach the browser unbuffered; uploads need a body limit a little above `MAX_UPLOAD_MB` (25 by default).

### Caddy

[Caddy](https://caddyserver.com/) gets and renews the certificate itself. With Caddy on the same host and DNS for `copilot.example.com` pointing at it, the whole `Caddyfile` is:

```caddyfile
copilot.example.com {
    request_body {
        max_size 26MB
    }
    reverse_proxy 127.0.0.1:3000 {
        flush_interval -1
    }
}
```

Caddy sets `X-Forwarded-For` to the client's address and already flushes `text/event-stream` responses as they arrive; `flush_interval -1` makes that explicit for every response. It streams request bodies to the server unbuffered: Copilot refuses an upload that falls behind its pace (30 seconds of grace, then 16 KiB per second) and drops a connection whose headers take longer than 30 seconds, so a slow client cannot hold an upload slot for long.

### nginx

```nginx
server {
    listen 443 ssl;
    http2 on;
    server_name copilot.example.com;
    ssl_certificate     /etc/letsencrypt/live/copilot.example.com/fullchain.pem;
    ssl_certificate_key /etc/letsencrypt/live/copilot.example.com/privkey.pem;

    location / {
        proxy_pass http://127.0.0.1:3000;
        proxy_http_version 1.1;
        proxy_set_header Host $host;
        proxy_set_header X-Forwarded-For $proxy_add_x_forwarded_for;
        proxy_set_header X-Forwarded-Proto $scheme;
        proxy_buffering off;
        proxy_read_timeout 1h;
        client_max_body_size 26m;
        proxy_request_buffering on;
        client_header_timeout 30s;
        client_body_timeout 30s;
    }
}
```

Copilot sends `X-Accel-Buffering: no` and `Cache-Control: no-cache` on its streams, and a keep-alive comment every 15 seconds; `proxy_buffering off` covers everything else. nginx refuses bodies over 1 MB by default, hence `client_max_body_size`. Keep request buffering on, so a slow client uploads to nginx and holds no Copilot upload slot meanwhile.

## Trusted Proxies

rsauth limits sign-in attempts per client address (`AUTH_IP_FAILURE_LIMIT`, `AUTH_RATE_LIMIT_PER_MINUTE`). It reads the address from `X-Forwarded-For` only when the connection comes from an address in `AUTH_TRUSTED_PROXIES`; otherwise it uses the connection's own address. Without the right entry, every client shares the proxy's address, so one person's failed sign-ins can lock everyone out for 15 minutes.

- **Proxy on the host (the default).** The server never sees the proxy's address: Docker's port proxy connects to the container from the compose network's gateway, so the gateway is what `AUTH_TRUSTED_PROXIES` lists. The compose file pins the network (`COPILOT_SUBNET`, `COPILOT_GATEWAY`) and trusts its gateway by default. This is safe because the port is published on the host's loopback only, so only processes on this host connect through it. If you change the subnet, set all three variables to match.
- **Proxy in a container on the compose network.** Give it a fixed address (`ipv4_address` in an override file) and list that address instead.
- **Publishing the port on another interface.** Do not, unless you list exactly the proxies that connect through it: a trusted address lets whoever connects from it choose the client address.

CI checks that the limits key on the forwarded address through the compose stack (`.github/workflows/image.yml`).

## Private Network and Ollama

Provider connections and tool servers make outbound requests from the server, so Copilot decides who may point them at private addresses (RFC 1918 ranges, loopback, unique local IPv6, CGNAT) with `ALLOW_PRIVATE_NETWORK`:

| Value | Who may connect to private addresses |
| --- | --- |
| `none` | Nobody, the providers file included: only public `https` endpoints |
| `admins` (default) | The connections of the providers file, and tool servers an administrator owns |
| `all` | Everyone. Only when you trust every account: any of them can then make the server send requests into your network |

Plain `http` is allowed only to private addresses (a name that resolves to a public address fails instead of sending a key in the clear). Link-local and cloud metadata addresses (`169.254.0.0/16`, `fe80::/10`, `100.100.100.200`, and the like) are always blocked, redirects are never followed, and failed requests never echo the response body or the resolved address. Checks run on the resolved address of every connection, so DNS rebinding does not get around them.

An Ollama connection (the `ollama` preset) needs a URL the server container can reach, which is not `localhost` (that is the container itself):

- **Ollama in the same compose project.** Add it with an override file, then use the base URL `http://ollama:11434/v1`:

  ```yaml
  # deploy/compose.override.yml
  services:
    ollama:
      image: ollama/ollama
      volumes:
        - ollama:/root/.ollama
      restart: unless-stopped
  volumes:
    ollama:
  ```

  ```bash
  docker compose -f deploy/compose.yml -f deploy/compose.override.yml up -d
  docker compose -f deploy/compose.yml -f deploy/compose.override.yml exec ollama ollama pull llama3.2
  ```

- **Ollama on another machine of your network.** Use its address, for example `http://192.168.1.20:11434/v1`, and make Ollama listen there (`OLLAMA_HOST=0.0.0.0`) behind your firewall.
- **Ollama on the Docker host.** The host is the compose gateway as seen from the server: `http://172.31.239.1:11434/v1`. Ollama listens on the host's loopback by default, so set `OLLAMA_HOST` to an address the containers can reach and keep it closed to other machines with your firewall.

Ollama needs no API key. Tool servers on your network (for example an MCP server at `http://mcp.lan:8000/mcp`) follow the table above.

## Local (stdio) MCP Servers

Many MCP servers (most of those started with `npx` or `uvx`) speak stdio rather than Streamable HTTP. There are three ways to use them:

- **Built in** (since P7.3, off by default): an administrator registers the program itself, and Copilot starts it for each chat that uses it and ends it afterwards. The program runs on the Copilot server, as the server's user, so this is for programs you trust as much as Copilot itself.
- **Behind a bridge**: the program runs in a container of its own behind a bridge that turns stdio into Streamable HTTP, and you register the bridge's URL like any remote server. This keeps the program away from Copilot's process, environment, and files, and needs no setting.
- **On a person's own computer**: the Linux app starts the program there, for that person's chats only. It needs nothing on the server ([below](#on-your-own-computer)).

### Built-In stdio Servers

1. Make the program available where the server runs (see the two recipes below: the default image has no Node.js or Python).
2. Set `MCP_STDIO_ENABLED=true` and `MCP_STDIO_DIR` to an absolute path the server's user may write, such as `/data/mcp`, and restart. Without `MCP_STDIO_DIR` the server refuses to start (`api.config.env.invalid MCP_STDIO_DIR`).
3. As an administrator, open Settings, Tool servers, Add, choose **Program on this server**, and enter the program's absolute path, its arguments (one per line, passed exactly as written), the environment variables it needs (its API keys, for example), and optionally a working directory under `MCP_STDIO_DIR`. The whole command shows as you type and once more before Copilot saves it and starts it for the first test.

What Copilot guarantees:

- **No shell, no inherited environment.** The program runs as `Command::new(path).args(args).env_clear().envs(yours).current_dir(dir)`: arguments are never expanded or split, and the program gets only the variables you entered (stored encrypted under `AUTH_ENCRYPTION_KEY`, never shown again), not `AUTH_ENCRYPTION_KEY`, the database password, or `PATH`. That is why the path must be absolute.
- **The server's environment stays hidden.** The program runs as the server's user, which could otherwise read the server's environment from `/proc/<pid>/environ` or attach a debugger to it. With `MCP_STDIO_ENABLED` on, the server marks itself non-dumpable when it starts: its `/proc` files then belong to root and processes of its user may not trace it. This holds only while nothing else of that user holds the secrets: do not add an init process (Docker's `init: true`, `tini`) to the Copilot container, because it starts with the same environment and user and the programs could read it there; outside Docker, keep the environment file readable by root only (systemd reads it before it switches users).
- **Its own directory.** Each server works in `<MCP_STDIO_DIR>/<working directory>` (its id when you leave it empty), created owner-only on first use; a path that leaves `MCP_STDIO_DIR`, also through a symbolic link, is refused.
- **Administrators only, checked every time.** Only administrators add stdio servers or change their programs, and only while `MCP_STDIO_ENABLED` is on. Before every start of a program Copilot reads both again: turning the setting off, or demoting or disabling the administrator who owns the server, stops it from starting at once, even in a chat that is already running. A stdio server belongs to its administrator, so it is only ever offered in that administrator's own assistants, chats, and schedules.
- **Lifetime.** One process per server per chat turn (or test), started on the first call. It must finish the MCP handshake within 30 seconds or it is killed. When the turn ends, its stdin closes, then it gets `SIGTERM`, then `SIGKILL`, 2 seconds apart, and the rest of its process group is killed too, so helpers it started end with it; Copilot also reaps them, as PID 1 of its container. A helper that leaves the process group (a daemon that calls `setsid`) is neither killed nor reaped: `pids_limit` bounds such leftovers, and programs that start daemons belong behind a bridge.
- **Logs.** The program's stderr goes to the server log as `mcp.stdio.stderr` at `debug` level (it may contain what the program was asked), at most 200 lines of 1 KiB per process; `mcp.stdio.started` and `mcp.stdio.stopped` are logged at `info`. Set `LOG_LEVEL=debug` while you set a program up.

**Resource limits.** Copilot bounds how many programs run: one per stdio server per turn, turns are limited per user (`MAX_ACTIVE_RUNS_PER_USER`, 3) and scheduled runs overall (`MAX_SCHEDULED_RUNS`, 2), a scheduled run stops after 30 minutes, each tool call after 60 seconds, and each MCP message is capped at 4 MiB. It does not limit a program's CPU, memory, or child processes: the programs share the server's container or service. Limit that, for example in `deploy/compose.override.yml`:

```yaml
services:
  copilot:
    mem_limit: 1g
    pids_limit: 256
    cpus: 2
```

or, outside Docker, with `MemoryMax=`, `TasksMax=`, and `CPUQuota=` in the systemd unit below.

#### Recipe: A Derived Image

The Copilot image is distroless: it has no shell, package manager, Node.js, or Python. Build an image on top of it that adds the runtime and the server you need. This example adds Node.js and the reference memory server; pin the versions you have tested:

```dockerfile
# deploy/Dockerfile.mcp
FROM node:26-trixie-slim AS tools
RUN npm install --global --prefix /opt/mcp @modelcontextprotocol/server-memory \
    && mkdir -p /out/mcp-data

# The Copilot image (Debian 13 glibc, like the stage above, so node runs unchanged).
FROM ghcr.io/host39/copilot:0.1.0
COPY --from=tools /usr/local/bin/node /usr/local/bin/node
COPY --from=tools /opt/mcp /opt/mcp
# MCP_STDIO_DIR, owned by the image's nonroot user (a new volume copies this ownership).
COPY --from=tools --chown=65532:65532 /out/mcp-data /data/mcp
ENV MCP_STDIO_ENABLED=true \
    MCP_STDIO_DIR=/data/mcp
```

```yaml
# deploy/compose.override.yml
services:
  copilot:
    image: copilot-mcp:local
    build:
      context: ..
      dockerfile: deploy/Dockerfile.mcp
    volumes:
      - mcp-data:/data/mcp
volumes:
  mcp-data:
```

Then add the server with the program `/usr/local/bin/node` and the argument `/opt/mcp/lib/node_modules/@modelcontextprotocol/server-memory/dist/index.js`, and the variable `MEMORY_FILE_PATH=/data/mcp/memory.json` so its file outlives the container. npm's own launchers (`/opt/mcp/bin/...`) start with `#!/usr/bin/env node`, which does not exist in the image, so name the runtime and the script instead. Check that the runtime starts with `docker run --rm --entrypoint /usr/local/bin/node copilot-mcp:local --version`. A server that ships as one static binary needs only that binary copied in. Python servers need their interpreter and its standard library, so a bridge container is usually simpler for them.

#### Recipe: The Server Outside Docker

Run the `server` binary directly on a host where the programs are installed, as a user of its own. Copy the binaries out of the image (`docker create --name copilot-bin ghcr.io/host39/copilot:0.1.0`, then `docker cp copilot-bin:/usr/local/bin/server .`, the same for `migrate`, and `docker rm copilot-bin`) or build them with `cargo build --profile dist -p copilot-api -p copilot-database`, and serve the web bundle from `WEB_DIR` (`docker cp copilot-bin:/app/web ./web`). A systemd unit with the limits above:

```ini
# /etc/systemd/system/copilot.service
[Service]
User=copilot
EnvironmentFile=/etc/copilot/copilot.env
Environment=MCP_STDIO_ENABLED=true MCP_STDIO_DIR=/var/lib/copilot/mcp WEB_DIR=/opt/copilot/web
StateDirectory=copilot
ExecStart=/opt/copilot/server
NoNewPrivileges=true
ProtectSystem=strict
ProtectHome=true
PrivateTmp=true
ReadWritePaths=/var/lib/copilot
MemoryMax=1G
TasksMax=256
CPUQuota=200%
Restart=on-failure

[Install]
WantedBy=multi-user.target
```

Programs then run as `copilot` with what that user may read; `ProtectSystem=strict` leaves them only `/var/lib/copilot` to write. Keep `/etc/copilot/copilot.env` owned by root with mode `600`: systemd reads it before it switches to `copilot`, and the programs could read it otherwise.

### Behind a Bridge

The server runs as the bridge's child process in its own container, away from Copilot's process, its environment (`AUTH_ENCRYPTION_KEY`, the database password), and its files. This example runs the reference memory server behind [supergateway](https://github.com/supercorp-ai/supergateway), whose `streamableHttp` output serves the MCP endpoint at `/mcp`:

```yaml
# deploy/compose.override.yml
services:
  mcp-memory:
    # Pin a tag or digest you have tested; `:uvx` adds uv for Python servers (`uvx mcp-server-time`).
    image: supercorp/supergateway:latest
    command:
      - --stdio
      - npx -y @modelcontextprotocol/server-memory
      - --outputTransport
      - streamableHttp
      - --stateful
      - --port
      - "8000"
    environment:
      # Secrets the stdio server needs go here, never into Copilot's environment.
      MEMORY_FILE_PATH: /data/memory.json
    volumes:
      - mcp-memory:/data
    restart: unless-stopped
volumes:
  mcp-memory:
```

```bash
docker compose -f deploy/compose.yml -f deploy/compose.override.yml up -d
```

Then, as the administrator, add a tool server in Settings, Tool servers with the URL `http://mcp-memory:8000/mcp` and no token, and press Test: the server's tools appear with their approval modes like any other tool server's.

- **Reach.** Publish no port for the bridge: the compose network is enough, and the bridge has no authentication of its own. Its address on that network is private, so [`ALLOW_PRIVATE_NETWORK`](#private-network-and-ollama) decides who may register it (the administrator by default).
- **Sessions.** Copilot opens one MCP session per turn and closes it when the turn ends, and `--stateful` keeps the bridge's state per session. Keep anything a server must remember between turns in a volume, as the memory server's file above.
- **Start-up.** `npx -y` and `uvx` download the server when the bridge starts, so the container needs internet access then. For an offline or pinned setup, build a small image that installs the server and runs the bridge.
- **Other bridges.** Any stdio to Streamable HTTP bridge works the same way, for example [mcp-proxy](https://github.com/sparfenyuk/mcp-proxy) (`--host 0.0.0.0 --port 8000 --allowed-host mcp-memory:8000`, followed by the server's command; its log lists the Streamable HTTP endpoint to register). The flags above follow each project's README; check them against the version you pin.

### On Your Own Computer

In the Linux app, open Settings, Tool Servers, Add Tool Server, choose **Program on This Computer**, and enter the program (a name such as `npx`, or a path), its arguments, and the variables it needs. The app shows the whole command and its variables in a dialog and saves it once you allow it. Only the values of variables that hold a secret by their name (such as `API_KEY` or `GITHUB_TOKEN`) are left out. A command too long to show whole is refused: put it in a script. Any user may do this, with or without `MCP_STDIO_ENABLED`.

- **Where it works.** In all your chats, from any device, while the Linux app is open and signed in on that computer. Otherwise the tool server reads Not Connected and chats go on without its tools. Android cannot run such programs itself, but a phone can use those of your computer.
- **What the server knows.** The computer's name and the tools. The command and the variables stay on the computer, in `~/.config/com.host39.copilot/programs.json`, which only you can read. Nobody else can use the program, and it cannot be shared.
- **What the program may do.** Everything you may: it runs as you, in your home folder, with your environment. Add only programs you trust, on a Copilot server you trust, and leave its tools on Ask.
- **Reverse proxy.** The app keeps one more event stream open (`/api/devices/link`), which needs the same unbuffered, long-lived responses as chats.

The design is in [ADR-011](./adr/011-tools-on-your-computer.md).

### Plugins on Your Devices

A plugin of the type **On Your Device** opens an app's data on your own device, for example an account that is encrypted end to end. After you install it (Settings, Plugins, Browse), its tool server's page opens. Allow it there on each device that should run it, enter what it asks for, and turn its tools on in a chat.

- **Where it works.** In the Linux app, the Android app, and a browser. Its tools work in all your chats while Copilot is open on a device where you allowed it. Android may stop the app in the background.
- **What the server knows.** The plugin's file, its tools, and what they return. The address and the secrets you enter stay on the device. A browser gets its page from the server, so use an app where you do not trust the server with a secret.
- **HTTPS.** A browser runs plugins only over HTTPS or on `localhost`. The app that a plugin opens has to be on HTTPS as well then, and its server has to allow Copilot's origin with CORS. The Linux and Android apps need neither.
- **Reverse proxy.** Pass on the `Content-Security-Policy` header that Copilot sends. The file `plugin-worker.*.js` under `/static/` has one of its own, and a proxy that sets one policy for every file stops the plugins from calling their hosts.

The design and its limits are in [ADR-014](./adr/014-plugins-on-your-device.md).

## Tool Server Sign-In (OAuth)

Some remote MCP servers take no static token: they ask you to sign in at their sign-in page (OAuth). Copilot handles that sign-in on the server, so it needs to know the address you reach it at:

1. Set `PUBLIC_URL` in `deploy/.env` to the address of your reverse proxy, without a path: `PUBLIC_URL=https://copilot.example.com`. It must be `https`, or plain `http` on `localhost` for development; anything else stops the server at start (`api.config.env.invalid PUBLIC_URL`). Restart with `docker compose -f deploy/compose.yml up -d`.
2. In Settings, Tool servers, add the server with **Sign in** as its authentication, open it, and press **Sign in**. The sign-in page opens (in the system browser from the Linux and Android apps). After you allow access there, it comes back to Copilot (`<PUBLIC_URL>/api/oauth/callback/...`), which takes the tokens, holds them for 10 minutes, and shows a page with a short code. In the web app that page finishes the sign-in by itself (it is your signed-in tab) and says "Signed in". From the Linux and Android apps the system browser opens Copilot by itself (or offers **Open Copilot**), and the app finishes the sign-in; the page also shows the code with **Copy code**, for when the browser cannot open the app: type or paste it into the app, where the server's page asks for the "Code from the browser" (for 20 minutes after Sign in, also after the app was closed). A system browser signed in to this Copilot with another account says "Sign-in not finished" instead, without the code: sign out there (or sign in with your own account) and reload the page. The link needs nothing from the server or the proxy (`packages/native/README.md`, "Sign-In Links").

What travels where:

- The browser goes to the authorization server and back to `PUBLIC_URL`, so `PUBLIC_URL` must be reachable from the device you sign in on. The callback needs no session and works once, for 10 minutes; the tokens it gets are stored on the tool server only when its owner sends the code that browser was shown (five tries, 10 minutes). So a sign-in link someone sends you never signs their server in with your account: their server waits for a code only your browser saw. If someone sent you such a link, close the page with the code.
- Copilot itself fetches the MCP server's metadata, registers itself, and exchanges and refreshes tokens, through the same outbound rules as the MCP server's URL ([Private Network](#private-network-and-ollama)): a sign-in server on a private address needs an account that may reach one.
- **Client ids.** Copilot uses, in this order: a client id you entered for the server (for sign-in servers that want you to register an app with them first, with its secret when they gave you one); its own client document at `<PUBLIC_URL>/api/oauth/client`, when the sign-in server accepts such documents, says it sends `iss` back, and `PUBLIC_URL` is `https`; dynamic registration, when the sign-in server offers it. A sign-in server that fetches the client document must reach `PUBLIC_URL`: for an install only your own devices can reach (a home network, a VPN), set `OAUTH_CLIENT_METADATA=false` so Copilot registers instead, or enter a client id.
- **Redirect URIs.** Each sign-in server gets its own: `<PUBLIC_URL>/api/oauth/callback/<tag>`, where the tag is derived from the sign-in server's address, so a code one sign-in server sends can never pass for another's. Only sign-ins with the client document come back to `<PUBLIC_URL>/api/oauth/callback` itself. When you register an app yourself, use the redirect URI Copilot names: the error that asks for a client id names it, and the server's page shows it under the client once the client's first sign-in ran. A client id you entered belongs to the sign-in server of its first sign-in: if the MCP server later names another one, sign-in stops with "moved to another authorization server" and the secret is not sent there; save the client again if the move is right. Changing the server's URL to another host forgets the client and its secret.
- Tokens are refreshed before they expire and when the MCP server refuses one. When the sign-in server refuses the refresh, the server shows **Needs sign-in**; sign in again there.
- The proxy needs nothing new: `/api/oauth/callback`, `/api/oauth/callback/<tag>`, and `/oauth/done` are ordinary routes on the same origin. The code travels in the done page's URL fragment, which browsers never send to a server or proxy.

## Upgrades

**This build needs a fresh database for installations from before RSAuth server sealing.** The account and tool formats changed. Migration, server startup and `server reseal` refuse incompatible histories. Keep the old deployment, database and matching keys together with the old client, profile and system keyring. Start a separate installation with a new volume and URL. Register again, sign in on the new client and set up account encryption again where needed. [Device storage](./encryption.md#moving-to-this-build) has changed. Switching servers clears only an open, verified account of this generation and leaves unreadable and earlier stores in place. Never edit migration history to force an upgrade. The steps below apply only to compatible releases.

Before `1.0.0` a new version may need an empty database: the release's upgrade notes say so. From `1.0.0` on, every version upgrades the one before it.

Install and upgrade are the same `up`: `migrate` runs first and the server starts only after it succeeded. Migrations go forward only, each in its own transaction, rsauth's (schema `auth`, history `auth._sqlx_migrations`) before Copilot's (history `public._sqlx_migrations`). The order:

First read the "Upgrade Notes" in [CHANGELOG.md](../CHANGELOG.md) (also on each release's page) for every release you skip. Then, with `v0.2.0` as the new version:

```bash
cd copilot
# 1. Back up (see below) and keep the dump until the new version has run for a while.
docker compose -f deploy/compose.yml exec -T postgres pg_dump -U copilot -Fc copilot >copilot-$(date +%F).dump
# 2. Get the new version while the old one keeps running.
git fetch --tags && git checkout v0.2.0
sed -i 's|^COPILOT_IMAGE=.*|COPILOT_IMAGE=ghcr.io/host39/copilot:0.2.0|' deploy/.env
docker compose -f deploy/compose.yml pull
# 3. Stop the old server, so it never runs against the new schema.
docker compose -f deploy/compose.yml stop copilot
# 4. Migrate, then start the new server.
docker compose -f deploy/compose.yml up -d --no-build
docker compose -f deploy/compose.yml logs migrate copilot
```

Built from source, step 2 is `git pull` (or the checkout) followed by `docker compose -f deploy/compose.yml build`, and step 4 is `up -d`.

Stopping lets answers being written finish or save what they have (the compose file gives the server 20 seconds). When a migration fails, `up` reports the error and the server stays stopped: that migration rolls back, the ones before it stay applied, and `docker compose logs migrate` says which one failed (`database.migrate.auth.failed` or `database.migrate.copilot.failed`). The new server also refuses to start while rsauth's migrations are missing (`Auth schema is out of date: run migrations`). `migrate` never reverts anything; to go back to an older version, restore the dump taken before the upgrade and start the older image (or build the older tag). Running `up` again with nothing new to apply is safe: CI starts the stack twice and checks that the second `migrate` changes nothing.

## Search by Meaning

With `FEATURE_RAG=true`, documents are read and searched by word on the default Postgres. To also find passages that say the same in other words, Copilot needs an embedding model and a Postgres with `pgvector`:

1. Back up ([below](#backups)).
2. Add to `deploy/.env` (Postgres 19 again, so the data stays as it is):

   ```bash
   FEATURE_RAG=true
   POSTGRES_IMAGE=pgvector/pgvector:1.0.0-pg19-trixie@sha256:982950097fbc56a7e66f3e2a064d767c7421bd58cf879d9ea1e4be403e2bb837
   ```

3. Add `[embedding]` to the providers file ([PROVIDERS.md](./PROVIDERS.md#embeddings)).
4. Run `docker compose -f deploy/compose.yml up -d`. `docker compose -f deploy/compose.yml logs migrate` then says `database.migrate.vectors.applied`.

If files are waiting, nothing is sent until an administrator confirms ([PROVIDERS.md](./PROVIDERS.md#embeddings)). When the server stops at start and says that the database has no vector tables, step 2 is missing or `migrate` ran before it.

Both images are Debian 13. If Postgres ever warns about a collation version mismatch after a change of image, run `REINDEX DATABASE copilot;` and then `ALTER DATABASE copilot REFRESH COLLATION VERSION;` as `copilot` in `psql`.

With a Postgres of your own, install `pgvector` 0.7 or newer. `migrate` creates the extension, which takes a superuser, so run `CREATE EXTENSION vector;` yourself first when its role is none.

A backup then holds the vectors too, and restores only onto a Postgres that has `pgvector`: keep `POSTGRES_IMAGE` with it.

## Backups

One `pg_dump` of the `copilot` database is the whole backup, because file bytes live in Postgres. Preserve the matching server keys separately, including the previous encryption key for backups taken during rotation. Keep `deploy/providers.toml` and `deploy/providers.env`, which hold the AI connections. A dump is consistent without stopping the server.

A backup from before a person turned on [end-to-end encryption](./encryption.md) still has their data in plaintext, until it is deleted. The same goes for chats that a person deleted or had removed in Settings, Retention.

[`deploy/backup.sh`](../deploy/backup.sh) writes one dump (`copilot-<UTC time>.dump`, readable by its owner only) into `backups/` next to `deploy/`, or into the directory you pass, checks it with `pg_restore --list` before keeping it, and deletes dumps older than `BACKUP_KEEP_DAYS` (14) days, never the newest one:

```bash
deploy/backup.sh                      # or: deploy/backup.sh /srv/backups/copilot
```

The same by hand: `docker compose -f deploy/compose.yml exec -T postgres pg_dump -U copilot -Fc copilot >copilot-$(date +%F).dump`. Run the script every night and copy the directory off the machine (rsync, restic, or your backup tool), for example from root's crontab:

```cron
17 3 * * * cd /srv/copilot && deploy/backup.sh >>backups/backup.log 2>&1
```

or with a systemd timer:

```ini
# /etc/systemd/system/copilot-backup.service
[Unit]
Description=Copilot database backup

[Service]
Type=oneshot
WorkingDirectory=/srv/copilot
ExecStart=/srv/copilot/deploy/backup.sh

# /etc/systemd/system/copilot-backup.timer
[Unit]
Description=Nightly Copilot database backup

[Timer]
OnCalendar=*-*-* 03:17
RandomizedDelaySec=15m
Persistent=true

[Install]
WantedBy=timers.target
```

Then `systemctl daemon-reload && systemctl enable --now copilot-backup.timer`; `journalctl -u copilot-backup` shows each run.

Restore into this install or a fresh one with the same `deploy/.env`.

```bash
docker compose -f deploy/compose.yml stop copilot
docker compose -f deploy/compose.yml up -d --wait postgres
docker compose -f deploy/compose.yml exec -T postgres \
  pg_restore -U copilot -d copilot --clean --if-exists --no-owner --no-privileges <backups/copilot-20261127T031700Z.dump
```

Restoring also brings back sessions, access tokens, and unfinished sign-ins or enrollment links that existed at backup time. Keep Copilot stopped and revoke those credentials before bringing the instance back online. Users will need to sign in again, and integrations will need new access tokens.

```bash
docker compose -f deploy/compose.yml exec -T postgres \
  psql -U copilot -d copilot -v ON_ERROR_STOP=1 <<'SQL'
BEGIN;
DELETE FROM auth.sessions;
DELETE FROM auth.access_tokens;
DELETE FROM auth.oidc_exchanges;
DELETE FROM auth.email_challenges;
DELETE FROM auth.mfa_challenges;
DELETE FROM auth.webauthn_challenges;
DELETE FROM auth.passkey_challenges;
DELETE FROM auth.opaque_states;
DELETE FROM auth.opaque_enrollments;
COMMIT;
SQL
docker compose -f deploy/compose.yml up -d
```

Keep user traffic paused after starting Copilot while you review the restored accounts, roles, and shared access. Reapply account removals and suspensions, reset passwords changed after the backup, and reissue pending enrollments. Check sign-in methods, second factors, and recovery codes changed after the backup. A restored password or factor remains valid until you replace or revoke it.

The dump's grants are skipped (`--no-privileges`) because `up` runs `migrate`, which creates the server's role if it is missing and grants it the restored tables again. CI tests backup and restore on every image build, then signs in and reads the restored data. Try a restore of your own once before you need it.

## Logs

The server writes one JSON object per line to standard output, which Docker collects:

```bash
docker compose -f deploy/compose.yml logs -f copilot
docker compose -f deploy/compose.yml logs copilot | grep '"level":"ERROR"'
```

Each line's `message` is a stable dotted key (`api.server.listening`, `middleware.http.client-error`, `provider.http.failed`, `api.scheduler.fired`) with the details in fields, so you can filter on the key. Every request gets an id that the response returns in `X-Request-Id` and the log carries as `request_id`; a person reporting an error can quote it. Requests are logged with method, path, status, and duration (query parameter names only, never their values). Logs never contain message text, file contents, API keys, passwords, or session tokens, and rmcp's own events are silenced because they can carry tool server URLs and server text (Copilot logs `mcp.*` keys instead).

`LOG_LEVEL` (`debug`, `info`, `warn`, `error`) sets how much is written. Docker's default `json-file` driver keeps logs forever; cap them with `logging: { driver: local }` on the services in an override file, or set `log-opts` with `max-size` and `max-file` in `/etc/docker/daemon.json`.

## Routes and Probes

| Path | Purpose |
| --- | --- |
| `GET /health` | Liveness |
| `GET /health/ready` | Readiness (`503` while Postgres is unreachable) |
| `/api/*` | The API: rsauth's `/api/auth/*` and `/api/admin/users*`, and Copilot's routes; public besides the sign-in routes: `/api/oauth/callback`, `/api/oauth/callback/<tag>`, and `/api/oauth/client` (with `PUBLIC_URL`) |
| Any other `GET` | The web app (`WEB_DIR`), with `index.html` for client routes, the web Content-Security-Policy (one of its own for the worker that runs plugins), and a year-long cache on the hashed files under `/static/` |

On `SIGTERM` the server stops accepting connections, gives answers being written 5 seconds to finish and up to 10 more to save what they have, ends open streams, finishes in-flight requests, then closes the pool. A run cut off by a crash is marked interrupted at the next start, so Retry can answer it.

## Without Compose

```bash
docker pull ghcr.io/host39/copilot:0.1.0
docker run --rm --env-file copilot.env ghcr.io/host39/copilot:0.1.0 migrate
docker run -d --env-file copilot.env -p 127.0.0.1:3000:3000 ghcr.io/host39/copilot:0.1.0
```

`copilot.env` holds `ENVIRONMENT`, the `DB_*` variables, `AUTH_PUBLIC_URL`, `AUTH_OPAQUE_SETUP`, `AUTH_ENCRYPTION_KEY`, and whatever else you set ([ENV.md](./ENV.md)); run `migrate` as the database owner with `DB_SERVER_PASSWORD`, and the server as `copilot_server`. The image sets `HOST=0.0.0.0`, `PORT=3000`, and `WEB_DIR=/app/web`. With no shell in the image, inspect a container with `docker logs` rather than `exec`. To build the image yourself, run `docker build -f apps/api/Dockerfile -t copilot .` at the repository root. CI builds it and starts the compose stack whenever the image's inputs change, and on a version tag pushes the image it tested to `ghcr.io/host39/copilot` (`.github/workflows/image.yml`).
