# Vethal

Vethal is a planned local code search server for AI coding agents, written in Rust and used over MCP. It keeps all code and data on the user's machine.

## Before you start

Read `AGENTS.local.md` and the files in `private/` if they exist. They hold the full project rules and are not in Git. A Git worktree does not get a copy, so read them in the main copy (the first entry of `git worktree list`). Where they differ from this file, they win.

## Rules

- Write product code only after the project owner says to start building.
- `vethal-core` depends on no storage engine, model runtime or MCP library.
- Vethal makes no cloud calls.
- Label every claim as tested or unproven.
- Never commit `private/` or `AGENTS.local.md`.
- Before a commit that touches code, run `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings` and `cargo test`.

## Documents

- [System design](docs/vethal_system_design.md)
- [Glossary](GLOSSARY.md)
- [Architecture decision records](docs/adr/)
