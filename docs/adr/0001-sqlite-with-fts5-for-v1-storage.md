# ADR-0001: Use SQLite with FTS5 and Trigram Indexing for v1 Storage

## Status
Accepted

## Date
2026-12-26

## Context
Each AI coding agent spawns its own Vethal MCP server process, so multiple Vethal processes routinely read and write the same project index concurrently on Windows. Vethal v1 needs an embedded storage engine that supports atomic per-file replacement, crash safety, fast exact and partial symbol lookup, lexical word search, and multi-process access without an external daemon.

Internal multi-process benchmarks on a local Windows data drive compared SQLite, Tantivy 0.27, Turso 0.9.0 preview, and LanceDB 0.42.1 under normal and heavy CPU load.

## Decision
Use SQLite (bundled via `rusqlite`, version 3.43 or newer) in WAL mode as the v1 storage engine, sitting behind an engine-agnostic `IndexStore` trait in `vethal-core`. Use FTS5 (`unicode61`) for word search and a separate FTS5 `trigram` index over symbol names for partial-name lookup. Use one dedicated writer connection per process for sync/watcher writes and short-lived reader connections for searches.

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
- Worst-case SQLite contention under bursty multi-process load must still be validated in Phase 0 (`p99 < 200 ms`, `max < 2,000 ms`) before building the store.
- SQLite `ON DELETE CASCADE` does not propagate to contentless FTS5 tables (`chunks_fts`, `names_fts`), so callers must delete FTS rows explicitly in the same transaction.
- All storage contract tests will live apart from `vethal-sqlite`, so the engine can be swapped and re-indexed without data migration if typical searches on real repositories ever exceed 50 ms.
