# ADR-0006: Auto-Rebuild Corrupted Indexes into New Versioned Files

## Status
Accepted

## Date
2026-12-27

## Context
Vethal indexes are disposable caches that can always be rebuilt from source files. On Windows, however, deleting or overwriting an open SQLite `.db` file while another `vethal serve` process holds a file handle fails with `ERROR_SHARING_VIOLATION`. Because multiple coding agents share one project index concurrently, an in-place delete-and-rebuild on corruption or schema mismatch would fail whenever another agent is running.

## Decision
Version index filenames as `<data-dir>/<project-key>/index-v<N>.db` (initially `index-v1.db`). When Vethal detects a corrupted index or incompatible schema/splitter version, it acquires the OS sync lock and rebuilds into a new sequenced file (`index-v<N>-<seq>.db`) rather than deleting or overwriting the old file in place. Old index files are removed later by `vethal clean` once no process holds them open. No in-place SQLite schema migrations are maintained.

## Alternatives Considered

### Delete and recreate `index-v1.db` in place
- Pros: Single predictable filename, no orphaned files to clean up.
- Cons: Fails on Windows when another Vethal process holds an open handle to the database file.
- Rejected: Unreliable in multi-agent Windows environments.

### Run in-place SQLite schema migrations (`ALTER TABLE`)
- Pros: Preserves indexed data across upgrades.
- Cons: Adds migration testing burden for a disposable cache that is expected to rebuild from source quickly, and does not solve database corruption.
- Rejected: Unnecessary complexity for a rebuildable index.

## Consequences
- Recovery works cleanly on Windows even while peer agents still hold handles to the damaged or outdated file.
- Cross-process discovery of the active versioned file (pointer file vs newest valid file), open-handle checks for `vethal clean`, and a two-process recovery test must be finalized and verified in Milestone 1.1.
- Disk space from superseded index files is reclaimed via `vethal clean` rather than immediately on recovery.
