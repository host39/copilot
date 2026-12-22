# syntax=docker/dockerfile:1
#
# The Copilot image: the `server` and `migrate` binaries plus the web bundle at /app/web, which
# the server serves (WEB_DIR). Build from the repository root:
#   docker build -f apps/api/Dockerfile -t copilot .
# deploy/compose.yml runs it with Postgres; see docs/SELF-HOSTING.md.
#
# Each base image is pinned by digest (the tag says what it is, the digest what is used), so a
# rebuild never picks up a new upstream image unseen; Dependabot proposes digest updates.

# Web bundle (Node and pnpm). The client calls the API with relative `/api` URLs.
FROM node:26-trixie-slim@sha256:abe7e5a82b61a8ef67b315b85497c9e65173387ccf2f4a029248184b8e020be5 AS web
WORKDIR /app
COPY package.json pnpm-lock.yaml pnpm-workspace.yaml tsconfig.json biome.json ./
# Node 25 and later ship no corepack: install the pnpm that `packageManager` names.
RUN npm install -g --no-fund --no-audit "$(node -p 'require("./package.json").packageManager')"
COPY apps/web/package.json apps/web/
COPY packages/contracts/package.json packages/contracts/
RUN --mount=type=cache,target=/root/.local/share/pnpm/store \
    pnpm install --frozen-lockfile --ignore-scripts
COPY apps/web apps/web
COPY packages/contracts packages/contracts
COPY scripts/web.compress.mjs scripts/
RUN pnpm --filter @copilot/web build && node scripts/web.compress.mjs apps/web/dist

# Rust binaries (the `dist` profile: release with fat LTO, one codegen unit, and no symbols).
FROM rust:1-slim-trixie@sha256:24516ae4487ab804e3db145c93f7240e58e225587ab9b7c62ea31a218727bf67 AS rust
WORKDIR /app
COPY . .
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/usr/local/cargo/git \
    --mount=type=cache,target=/app/target \
    cargo build --profile dist --locked -p copilot-api -p copilot-database \
    && mkdir -p /out \
    && cp target/dist/server target/dist/migrate /out/

# Runtime: distroless (glibc, libgcc, CA roots for providers and tool servers, tzdata; no shell
# or package manager), as its unprivileged `nonroot` user.
FROM gcr.io/distroless/cc-debian13:nonroot@sha256:29ee70762214fe8190cea04ef1c0a84a8365879e047ce8f911ae5a5ab2355fa2 AS runtime

COPY --from=rust /out/ /usr/local/bin/
COPY --from=web /app/apps/web/dist /app/web

# The source label links the published package (ghcr.io/host39/copilot) to this repository.
LABEL org.opencontainers.image.title="Copilot" \
      org.opencontainers.image.description="Self-hosted chat app: the server, migrate, and the web bundle" \
      org.opencontainers.image.source="https://github.com/host39/copilot" \
      org.opencontainers.image.licenses="PolyForm-Noncommercial-1.0.0"

USER nonroot
# Buffers of 1 MiB and more (an upload's bytes) come from mmap and go back to the system when
# freed, so the server shrinks to its idle size after a burst.
ENV HOST=0.0.0.0 \
    PORT=3000 \
    WEB_DIR=/app/web \
    MALLOC_MMAP_THRESHOLD_=1048576
EXPOSE 3000

# `migrate` (rsauth's `auth` migrations, then Copilot's) runs once before `server`; the compose
# file's `migrate` service does that on every `docker compose up`.
CMD ["server"]
