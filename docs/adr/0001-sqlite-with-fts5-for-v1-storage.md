# ADR-0001: Use SQLite with FTS5 and Trigram Indexing for v1 Storage

## Status
Accepted (issue 1 accepted with known risk)

## Date
2026-12-26

## Context
Each AI coding agent spawns its own Vethal MCP server process, so multiple Vethal processes routinely read and write the same project index concurrently on Windows. Vethal v1 needs an embedded storage engine that supports atomic per-file replacement, crash safety, fast exact and partial symbol lookup, lexical word search, and multi-process access without an external daemon.

Internal multi-process benchmarks on a local Windows data drive compared SQLite, Tantivy 0.27, Turso 0.9.0 preview, and LanceDB 0.42.1 under normal and heavy CPU load.

## Decision
Use SQLite (bundled via `rusqlite` 0.41 or newer, SQLite version 3.54 or newer) in WAL mode as the v1 storage engine, sitting behind an engine-agnostic `IndexStore` trait in `vethal-core`. Use FTS5 (`unicode61`) for word search and a separate FTS5 `trigram` index over symbol names for partial-name lookup. Use one dedicated writer connection per process for sync/watcher writes and short-lived reader connections for searches.

## Alternatives Considered

### Tantivy 0.27
- Pros: Fastest worst-case common-word search (0.06 to 0.07 ms in synthetic tests) and smallest disk footprint after 400 saves (3 MB vs 8 MB).
- Cons: Shared saves took 154 to 174 ms with 98 to 120 retries per round. Required custom external file locking, manual `garbage_collect_files()` recovery after killed processes, and Windows "Access is denied" retry logic. One of three main shared rounds returned wrong results, and waiting for merges after a failed save mixed old and new code in 4 of 8 runs.
- Rejected: Too much custom concurrency and crash-recovery machinery for worse shared-write latency.

### Turso 0.9.0 preview
- Pros: SQLite-compatible embedded model.
- Cons: Locked out a second process on Windows; stable 0.8.4 failed to build with search enabled.
- Rejected: Cannot support concurrent multi-agent processes on Windows.

### LanceDB 0.42.1
- Pros: Supports concurrent access and native vector search.
- Cons: 293 MB test binary (vs 2 MB for SQLite), 106 to 117 ms shared saves with 18 to 39 retries, 4.2 to 4.4 ms single-file lookup, and 88 MB across 1,801 files after 400 saves.
- Rejected: Excessive binary size, file clutter, and latency for v1.

## Consequences
- Typical shared saves are 2 ms (p95 17 to 19 ms) with 0 retries; single-file name lookup is 0.3 ms; test binary stays around 2 MB.
- Issue 1 is accepted with a known risk. Use the 10-20 ms retry (10 ms plus random 0-10 ms) and SQLite's normal automatic checkpoints; Vethal never issues manual `wal_checkpoint` calls (decided 2026-12-30). The benchmark's checkpoint-in-parent option remains evidence only. Collisions with the short retry passed 2 of 3 runs with normal checkpoints and 3 of 4 runs with parent checkpoints. The two failures (p99 498 ms, and p99 2,753 ms with a 5.6 s save) are unexplained. All original and revised results remain recorded in [PR #8](https://github.com/rnair86/vethal/pull/8) and [experiments/sqlite-contention/README.md](../../experiments/sqlite-contention/README.md).
- Follow-up issue [#9](https://github.com/rnair86/vethal/issues/9) repeats the collision test on the real storage code. If a save passes the 5 s wait, the agent gets the location with an out-of-date warning, never old code.
- SQLite `ON DELETE CASCADE` does not propagate to contentless FTS5 tables (`chunks_fts`, `names_fts`), so callers must delete FTS rows explicitly in the same transaction.
- SQLite 3.54 or newer is required because earlier versions (observed on 3.50.4) do not lower FTS5 BM25 totals when rows are deleted from a `contentless_delete` table, which skews scores and ranking after repeated replacements and removals.
- All storage contract tests will live apart from `vethal-sqlite`, so the engine can be swapped and re-indexed without data migration if typical searches on real repositories ever exceed 50 ms.

## Phase 0 validation

- **Bulk:** Four synchronized writers save 50 files each every 5 seconds for 45 seconds (1,800 saves). Require max < 5 s.
- **Everyday:** Four writers run for 20 minutes, one file per save, with independently seeded random gaps of 2–8 seconds. Require p99 < 200 ms and max < 2 s.
- **Collisions:** Four synchronized writers each save one different file every 5 seconds for 10 minutes (480 saves). Require p99 < 200 ms and max < 2 s, judged separately from everyday.
- All three run on Windows on D with six readers at 10 queries/s each. Everyday and collisions select across the full corpus using a fixed seed. Require zero reader errors and zero mixed reads for each workload. Measure scheduled due time through commit, including lock waits. Count saves retried and preserve per-save CSVs.

The original gate used 200 ms plus random 0-100 ms retry and failed. The revised runs used the 10-20 ms retry and SQLite normal automatic checkpoints; the parent passive-checkpoint option is evidence only. Bulk and everyday passed. Collisions with the short retry passed 2 of 3 runs with normal checkpoints and 3 of 4 runs with parent checkpoints. The two failures (p99 498 ms, and p99 2,753 ms with a 5.6 s save) are unexplained. Rohit accepted issue 1 with this known risk; no further benchmark runs are planned. Follow-up issue [#9](https://github.com/rnair86/vethal/issues/9) repeats the collision test on real storage code and covers the 5 s wait behavior: the agent gets the location with an out-of-date warning, never old code.
