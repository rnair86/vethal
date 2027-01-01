# Issue 23 verification evidence

### Run 2027-01-01T16:20:16Z

- Revision: `139b5038742f68c0f64a193b023ac550ea0f2af7` (clean; `git status --porcelain` empty before and after the run)
- Environment: local Windows, Rust 1.101.0 / Cargo 1.101.0, build and test artifacts under the D-drive worktree `target/`; all Cargo commands ran with `--offline` (no downloads).
- Execution: `cargo fmt --all --check`; `cargo clippy --all-targets --offline -- -D warnings`; `cargo test --offline`; `cargo test -p vethal-core --offline skip::`; `node C:\Users\rohit\.agents\skills\review-diff\scripts\floor-guard.mjs --base origin/main --head 139b5038742f68c0f64a193b023ac550ea0f2af7`.
- Reviewers: Stage 1 self-review ran as a single pass over Spec (SP) and Quality (QA) because a dispatched worker may not spawn sub-agents; floor guard clean. External cross-family review ran on this revision with Codex Chat `gpt-6.3-astra` at low effort, one fresh pane per Low axis (Spec and Quality); both panes were closed after the reports were captured.
- Artifacts: [20270101T162016Z](20270101T162016Z/), [reviews](reviews/)

## Verification Context

- Expected behavior source: GitHub issue #23 "Implement file skip policy in vethal-core" acceptance criteria and implementation plan; policy limits and patterns match the ticket.
- Scope: pure `vethal_core::skip` module and its `lib.rs` export. Out of scope per ticket: `.gitignore` parsing, nested-worktree filesystem inspection, SQLite skipped-file storage.
- Failure precedence for content checks is explicit and tested: size (>512 KiB) before NUL probe (first 8 KiB) before UTF-8 validity.

## Evidence Table

| Criterion | Scenario | Expected | Observed | Evidence | Status |
|---|---|---|---|---|---|
| AC1 | Secret path rules: ticket examples plus every listed secret pattern, case-insensitive names, both `/` and `\` separators, basename-only matching | `Some(SkipReason::Secret)` for every secret path | All assertions passed | [skip-tests.log](20270101T162016Z/skip-tests.log) | pass |
| AC2 | Allowlisted template paths (`.env.example`, `.env.sample`, `.env.template`, `appsettings.Example.json`, `src/main.rs`), exact allowlist boundaries, non-secret paths | `None` for allowlisted paths; variants such as `.env.example.local` and `appsettings.Example.Production.json` still `Secret` | All assertions passed | [skip-tests.log](20270101T162016Z/skip-tests.log) | pass |
| AC3 | All 14 lockfiles, all 6 minified/map suffixes, case-insensitive names and both separators; negative boundary names (`Cargo.lock.bak`, `app.min.jsx`, `min.js`, etc.) | `Lockfile` or `Minified` respectively; no overmatch on boundary names | All assertions passed | [skip-tests.log](20270101T162016Z/skip-tests.log) | pass |
| AC4 | Content validation: 524,288 bytes allowed (ASCII and UTF-8 multibyte) vs 524,289 rejected; NUL at 0 and 8191 rejected, NUL at 8192 accepted; invalid UTF-8 (`[0xFF, 0xFE]`, truncated, overlong, surrogate, lone continuation) rejected; precedence size > NUL > UTF-8 | `Ok`, `TooLarge`, `Binary`, `InvalidUtf8` as specified | All assertions passed | [skip-tests.log](20270101T162016Z/skip-tests.log) | pass |
| Codes and messages | Every `SkipReason::code()` is the stable snake_case value and every `message()` is non-empty and distinct from its code; constants equal 524,288 and 8,192 | All 8 codes exact; all 8 messages non-empty | All assertions passed | [skip-tests.log](20270101T162016Z/skip-tests.log) | pass |
| Verification | `cargo fmt --all --check` | Exit 0, no diff | Exit 0 | [fmt-check.log](20270101T162016Z/fmt-check.log), [fmt-exit.txt](20270101T162016Z/fmt-exit.txt) | pass |
| Verification | `cargo clippy --all-targets --offline -- -D warnings` | Exit 0, no warnings | Exit 0, finished clean | [clippy.log](20270101T162016Z/clippy.log), [clippy-exit.txt](20270101T162016Z/clippy-exit.txt) | pass |
| Verification | `cargo test --offline` (full workspace on Windows) | All tests pass | Exit 0; 239 passed, 0 failed across all binaries/integration suites/doc-tests (including 20 new `skip` tests in `vethal-core`) | [workspace-tests.log](20270101T162016Z/workspace-tests.log), [test-exit.txt](20270101T162016Z/test-exit.txt) | pass |
| Verification | `cargo test -p vethal-core --offline skip::` | All 20 skip tests pass | Exit 0; 20 passed, 0 failed, 109 filtered out | [skip-tests.log](20270101T162016Z/skip-tests.log), [skip-test-exit.txt](20270101T162016Z/skip-test-exit.txt) | pass |
| Review | Stage 1 self-review (SP + QA single pass) and floor guard | Clean floor guard, no blocking findings | Floor guard clean; self-review Approve with no Critical/Required findings | [floor-guard.log](20270101T162016Z/floor-guard.log), [floor-guard-exit.txt](20270101T162016Z/floor-guard-exit.txt) | pass |
| Review | External cross-family review: Codex Chat `gpt-6.3-astra`, low effort, Spec and Quality axes fresh on `139b503` | Both axes Approve | Spec: Approve, no findings. Quality: Approve, no findings. Reviewer panes closed. | [external_spec_report.md](reviews/external_spec_report.md), [external_quality_report.md](reviews/external_quality_report.md) | pass |

Verification Verdict: Verified
Passed: 11 | Failed: 0 | Not run: 0

## Limitations and notes

- External review was read-only static inspection and could not execute tests by rule; the commands above were executed locally on the same pinned revision with captured logs.
- `appsettings.json` without a profile segment does not match the ticket's literal `appsettings.*.json` rule; pinned by test `appsettings_without_a_profile_segment_does_not_match_the_wildcard`. This matches the ticket/plan wording and is noted as a possible future policy expansion.
- Secret path matching is exact per ticket patterns on the ASCII-lowercased basename; public keys matched by `id_rsa.*`, `id_ed25519.*`, and `id_ecdsa.*` are skipped as specified, and patterns not listed in the ticket (for example `.envrc`) are not matched.
- `validate_content` validates and returns valid bytes unchanged; BOM stripping and CRLF normalization remain the splitter's responsibility.
- Out of scope and not exercised here: walker `.gitignore` handling, nested `.git/worktrees/` detection, sync/skip integration, and SQLite storage (all assigned to other tickets).
