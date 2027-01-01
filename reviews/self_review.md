## Review: rnair86/issue-27-sync @ 2f4394216da5d74daa2e5fdc7d45d83040d4d8ec vs origin/main (Level: Low, reason: 2 story points; self-review mode single pass because this dispatched worker is operating without helper sub-agents)

Floor guard: clean (exit 0)
Mutation check: not run (Low); separately, two orchestrator mutations on the committed revision were caught (inverted SHA-256 dedup condition: 10 failed, 15 passed; removed `size` comparison: 1 failed, 24 passed), each restored cleanly with 25 sync tests passing.
Reviewers: single pass own review over Spec (SP) and Quality (QA) axes.

## Spec

SP findings: None.

Coverage checked against GitHub issue #27 and `docs/vethal_system_design.md` R25:
- `WalkedFile`, `DiskFile`, `ProjectSource: Send + Sync`, `SyncOptions`, `SyncReport`, `SyncError` variants and conversions match the ticket.
- `sync_project` loads `existing` from `all_files`, fast-skips only when `!force` and both `size` and `mtime_ns` match (never calls `read_candidate`), otherwise re-reads after the lock, validates skip paths/content, hashes raw bytes, re-checks stored SHA-256, splits exact bytes, sets `FileRecord` metadata with `indexed_at = now_unix_secs`, and counts added/updated. Stored paths absent from the walked set are removed, including the old casing in a case-only rename.
- `refresh_paths` deduplicates input paths and applies the same read/skip/hash/remove/replace logic per path.
- `ProjectSource::read_candidate` documents the required matching `rel_path` and consistent metadata/bytes contract; `DiskFile` docs state `size` and `mtime_ns` describe the same state as `bytes`.
- `vethal-core` stays free of SQLite, models, MCP and new dependencies.

Fix-round reconciliation from the previous reviewed revision `ee9c61f`:
- SP1 / QA2 (Optional/Nit): `read_candidate` contract now requires returned `rel_path` to equal the request and return `Ok(None)` when that spelling no longer exists; documented in the public trait docs.
- QA1 (Nit): added `size_change_with_same_mtime_triggers_read_and_update`; the deliberate mutation removing the `size` fast-check now fails that test.
- QA3 (Nit): documented that metadata must describe the same state as returned bytes, captured before or re-checked after reading.
- SP2 / QA4 (FYI): kept ticket-literal R25 behavior (skip rewrite on hash match); recorded as a Milestone 1.5 freshness-check follow-up, not changed without a design decision.
- SP3 (FYI): `generated` remains `false`; populated or dropped in a separate ticket if needed.

Declined to judge:
- Real filesystem walking and `FsProjectSource` behavior belong to issue #31, outside #27.
- SQLite adapter integration and background refresh worker belong to later M1.3/M1.5 tickets, outside #27.
- `DiskFile.rel_path` mismatch behavior is now a documented source contract; no production source exists yet.

## Quality

QA findings: None.

- Tests first: initial two tests failed on `todo!()`; cleanup, path-skip and `refresh_paths` tests failed before the missing behaviors were implemented; all 25 sync tests now pass.
- Tests exercise behavior through public sync seams with independent hardcoded SHA-256 literals; no weakened assertions or skipped tests; floor guard clean.
- Race/edge coverage: post-lock re-read replacing stale walk metadata, peer same/different content before hash recheck, deletion between walk and read, stored file deleted/excluded from walk, >512 KiB growth, binary/UTF-8 rejection, secret/lockfile path rejection, case-only rename, force same-size/mtime content change, size-only change, touch dedup, refresh dedup/deletions/new/unchanged, and store/source errors propagated from every operation.
- Security/performance: trust boundary is repository file paths/bytes entering the local index; path and content skip checks fail closed before indexing, missing paths remove stored data, hashing is local SHA-256 with no new dependencies, unchanged fast path avoids reads/writes, and errors propagate without being swallowed.
- Standards: public items documented, glossary vocabulary used (Main Copy, Piece, Sync Pass), no unrelated refactor, test data kept under Cargo `target/` on D.

Declined to judge: None.

Verdict: Approve
