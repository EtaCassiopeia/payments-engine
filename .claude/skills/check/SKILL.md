---
description: Run every check and report what happened
disable-model-invocation: true
context: fork
background: false
model: sonnet
---

Run these. Don't stop at the first failure.

1. `cargo fmt --check`
2. `cargo clippy --all-targets -- -D warnings`
3. `cargo test`
4. If `Cargo.toml` has features: `cargo clippy --all-targets --all-features -- -D warnings` and `cargo test --all-features`
5. The real program on one example file from the tests, if there is one. Compare the output with the expected one
6. `cargo tree -e normal --depth 1`. Is there a dependency that the design doesn't mention?

Then tell me, in a short table, what passed and what failed. Show the real output for failures. Don't fix anything yet.

If no test checks it automatically yet, also list any rule in `docs/design.md` that has no test named after it.
