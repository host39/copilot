---
paths:
  - "**/*.rs"
  - "**/Cargo.toml"
---

# Rust Build Habits

Pick models and delegate fix loops with [DotMCP models and tokens](https://github.com/atb00ker/dotmcp/blob/main/shared/MODELS.md) and [Claude model routing](https://github.com/atb00ker/dotmcp/blob/main/shared/skills/claude-model-routing/SKILL.md). These Cargo habits keep each round of the loop cheap.

1. Run the free fixes first: `cargo fmt --all`, then `cargo clippy --fix --allow-dirty -p <crate> --all-targets --all-features`.
2. Read what remains in short form: `cargo clippy -p <crate> --all-targets --all-features --message-format short -- -D warnings 2>&1 | tail -n 40`.
3. Iterate on one crate (`cargo clippy -p <crate>`, `cargo test -p <crate> <filter>`) and run the workspace-wide gate once at the end.
4. Keep one feature set while iterating: switching between `--all-features` and the defaults rebuilds every crate whose features change.
5. Never iterate with `--release`, which compiles every dependency again with optimizations; only the scripts that need release binaries build them.
6. Never run `cargo clean` to get past an error: it throws away every cached dependency.
7. Start one Cargo command at a time, since two wait on the same build lock; pair a Cargo task with one that needs no Cargo.
8. Never pass the gate by adding `#[allow(...)]`, silencing an error with `unwrap()` or `clone()`, or skipping a test.
