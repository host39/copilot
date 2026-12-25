---
name: version-bump
description: Changes the version of Copilot (server, image, Linux and Android apps, changelog). Use ONLY when the owner explicitly asks for a new version, for example "bump Copilot to 0.2.0" or "release 0.1.1". Never on your own initiative, never because a change looks breaking, and never as part of other work. Moving the rsauth pin is a different task.
---

# Version Bump

The owner decides every version. Until `1.0.0`, the version changes **only when the owner says so**, to the number the owner names; a breaking change does not bump it by itself, and agents never propose a bump as part of other work. From `1.0.0` on, versions follow [Semantic Versioning](https://semver.org/spec/v2.0.0.html) (breaking changes bump the major, additions the minor, fixes the patch), and the owner still says when a release happens.

Until the owner asks, every change goes under `## [Unreleased]` in `CHANGELOG.md` and the version stays as it is.

## Where the Version Lives

One version covers the server image, the Linux and Android apps, and the web app they bundle. `scripts/release.sh version` fails when its two sources differ. Change all of these together, in one commit:

| File | What to change |
| --- | --- |
| `Cargo.toml` | `[workspace.package] version` (every workspace crate inherits it) |
| `Cargo.lock` | Refreshed by `cargo check --workspace` after the change above; commit it |
| `apps/dca/package.json`, `apps/apk/package.json` | `"version"`; each app's `tauri.conf.json` reads it from there, and Android's version code is derived from it |
| `apps/dca/Cargo.toml`, `apps/apk/Cargo.toml`, `packages/native/Cargo.toml` | `version` of `copilot-dca`, `copilot-apk`, and `copilot-native` (outside the workspace) |
| `apps/dca/Cargo.lock`, `apps/apk/Cargo.lock`, `packages/native/Cargo.lock` | Refreshed for those crates; commit them |
| `CHANGELOG.md` | Rename `## [Unreleased]` to `## [X.Y.Z] - YYYY-MM-DD` and add a fresh empty `## [Unreleased]` above it |
| `README.md`, `docs/SELF-HOSTING.md`, `deploy/compose.yml` | The example image tag `ghcr.io/host39/copilot:X.Y.Z` |

The other `package.json` files stay at `0.0.0` (private workspace packages). Do not change versions inside released changelog entries, migrations, or the examples in `scripts/release.sh` and the upgrade section of `docs/SELF-HOSTING.md`, which only illustrate the procedure.

When the target is `1.0.0`, enable the migration edit guard in the same commit. Add a `PreToolUse` entry to `.claude/settings.json` with matcher `Write|Edit|MultiEdit|NotebookEdit|Bash` and command `python3 "$CLAUDE_PROJECT_DIR"/.claude/hooks/deny-migration-edits.py`. Drop the "Before 1.0" section of the `migrations` rule and the pre-1.0 compatibility line in `CLAUDE.md`, and update the Hooks row to show the guard is active. Committed migrations are immutable from this release. Add a CI check that upgrades a database written by the previous release tag.

At `1.0.0`, also turn the release wait for dependencies back on in the same change, as [dependency updates](../../../docs/dependency-updates.md#turning-the-wait-back-on) describes.

## Steps

1. Confirm the target version is the one the owner named, and that the repository is on the branch the owner wants released.
2. Edit the files in the table. Make sure the release's upgrade notes say what an operator must do (migrations, new or changed environment variables, changed defaults, whether it may be skipped).
3. Run `cargo check --workspace` (refreshes `Cargo.lock`), `bash scripts/release.sh version` (must print the new version), then `make check`.
4. Commit as `chore(release): vX.Y.Z` and push.
5. Tag `vX.Y.Z` on that commit locally (`git tag vX.Y.Z`); `bash scripts/release.sh check vX.Y.Z` must pass. Cloud sessions usually cannot push tags: try `git push origin vX.Y.Z`, and if it is refused, ask the owner to push the tag (the tag run publishes the image and the app release).
