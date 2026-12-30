# Issue 4 verification evidence

## Verification Context

### Run 2026-12-30T171244Z (current)
- Revision: `85e691f07c36c58e2e0e67bfa162cc639d19ea3e` (clean after external review fix round 2; proof artifacts kept outside repo)
- Environment: local Windows, worktree `<worktree>`, cargo/rustc 1.101.0, offline cached dependencies, bundled SQLite 3.55.0 (rusqlite 0.44.0 / libsqlite3-sys 0.41.0), test data under `target/test-data` on D.
- Execution: all commands and exit codes recorded in `2026-12-30T171244Z/checks.log` (fmt check, clippy -D warnings, full workspace tests, SQLite version test, SQLite white-box tests, engine-agnostic contract tests, manual-checkpoint grep, deliberate fingerprint/metadata/outline/nullable-order/partial-meta mutations and restore).
- Artifacts: `proof/4 branch: 2026-12-30T171244Z\`

### Historical runs (superseded)
- `2026-12-30T163505Z`: `5669125e4e53b96eb4d38d4899798af90961d49f` (first implementation; pre-fix red log)
- `2026-12-30T165056Z`: `82db6ded3a1e52ffc0d85dad6dfab9fec732ea90` (self-review round 1)
- `2026-12-30T165849Z`: `489509db40fe0cb27f3c3717a53587b4fe5c0e04` (self-review round 2 / external review target)
- `2026-12-30T170814Z`: `f08a68396a0bfcef4b79a4ef06ff4a212a19fdbf` (external review fix round 1)

## Evidence Table

| Criterion | Scenario | Expected | Observed | Evidence | Status |
|---|---|---|---|---|---|
| AC1 changed piece | Edit one piece and add lines above others | Only edited piece gets new `chunk_id`; unchanged pieces keep ids with updated lines; old FTS rows gone | Test passed: alpha new id/fingerprint, beta/gamma kept ids with shifted lines, `old_alpha` absent, FTS/names consistent | `2026-12-30T171244Z/sqlite-tests.log` (`replacing_file_reuses_unchanged_chunk_ids_and_cleans_old_fts`) | pass |
| AC2 remove file | Remove indexed file and missing path | File/outline empty; files/chunks/bodies/FTS/names rows 0; missing path no-op | Tests passed: engine-agnostic contract and SQLite white-box removal both empty/cleaned; missing removal Ok | `2026-12-30T171244Z/contract-tests.log`, `2026-12-30T171244Z/sqlite-tests.log` (`remove_file_cleans_rows_and_missing_path_is_noop`) | pass |
| AC3 rollback | Fail first insert and fail replacement mid-transaction | Previous file, pieces, bodies, FTS intact; failed first insert leaves nothing | Tests passed: trigger failures returned Backend errors; snapshots and FTS rowids equal before/after replace; first insert left tables empty | `2026-12-30T171244Z/sqlite-tests.log` (`failed_first_insert_rolls_back_everything`, `failed_replacement_rolls_back_preserving_previous_file_pieces_and_fts`) | pass |
| AC4 WAL bounded | 250 replacements changing every piece with automatic checkpoints only | WAL max <= 8 MiB; final FTS rows exact; no manual checkpoint pragma | Test passed (max bound asserted <= 8 MiB, final chunks/FTS/names consistent, metadata errors propagate); `rg` found no code calls | `2026-12-30T171244Z/sqlite-tests.log`, `2026-12-30T171244Z/no-manual-checkpoint.log`, `checks.log` | pass |
| AC5 duplicates/reorder | Add/remove identical pieces and reorder duplicate fingerprints | Stored pieces and FTS rows exact; identical fingerprints pair in start_line order | Tests passed for 2->3->1->2 copies and [A,B,A]->[B,A,A] id mapping; fingerprint buckets preserve order | `2026-12-30T171244Z/sqlite-tests.log` (`identical_fingerprints_pair_in_order_when_copies_are_added_or_removed`, `reordered_duplicate_fingerprints_pair_by_start_line_order`) | pass |
| AC6 sequence vs fresh | Edits/moves/renames/deletes and same-line ties including missing vs empty names vs fresh index | Files, outlines, code, fingerprints, FTS/name matches equal ignoring internal ids/indexed_at | Tests passed: public outlines/files and raw stored pieces/matches equal; same-line distinct and nullable outline ties equal fresh index (direct nullable order); both FTS states consistent | `2026-12-30T171244Z/contract-tests.log`, `2026-12-30T171244Z/sqlite-tests.log` (`sequence_of_edits_moves_renames_and_deletes_matches_fresh_index`, `outline_same_line_ties_do_not_depend_on_chunk_id_history`, `outline_same_line_missing_and_empty_symbol_ties_match_fresh`) | pass |
| AC7 scores vs fresh | 61 replacements on two files, then removals of two files; BM25 vs fresh index | BM25 scores and order equal fresh index; runtime SQLite >= 3.54 | Test passed: scores equal within 1e-9 and same order for shared/final/ranking/extra/draft0/draft60, 15 shared matches, removed rows gone; version test printed 3.55.0 | `2026-12-30T171244Z/sqlite-tests.log`, `runtime-sqlite-version.log` | pass |
| AC8 fingerprint encoding | Different field boundaries, missing vs empty symbol name | Distinct fingerprints/chunk ids; metadata and line shifts ignored | Test passed across field split `ab`/`c` vs `a`/`bc`, missing vs empty name; line shifts in AC1 reused unchanged fingerprints | `2026-12-30T171244Z/sqlite-tests.log` (`fingerprint_encoding_separates_missing_empty_and_field_boundaries`) | pass |
| AC9 metadata/init integrity | New/reopened schema, concurrent opens, failed metadata insert, incompatible version, missing table/partial meta | Complete metadata under concurrency; failed init rolls back; incompatible version, missing required table, missing/empty meta with any index table rejected without mutation | Tests passed: all six cases in `sqlite_store` suite, including only `files` present with missing/empty meta and no schema creation | `2026-12-30T171244Z/sqlite-tests.log` (`sqlite_store` 12 tests) | pass |
| Metadata update | Reuse unchanged fingerprint while changing each metadata column separately | Same `chunk_id`/FTS rows; every outline/chunks column updated per step | Test passed per-field sequential metadata updates; metadata mutation failed | `2026-12-30T171244Z/sqlite-tests.log`, `mutation-metadata.log` | pass |
| Checks | fmt, clippy, full workspace tests offline with recorded commands/exits | All exit 0 with all new and existing tests passing | `checks.log` records pinned revision and exit 0 for fmt, clippy, full workspace test (vethal 26+8+5, core 12, sqlite 12+9+2+1); all logs attached | `2026-12-30T171244Z/checks.log`, `fmt-check.log`, `clippy.log`, `after-fix-full-test.log` | pass |
| Before/after and mutations | Historical pre-fix gap failures; current fingerprint/metadata/outline/partial-meta mutations | Pre-fix 8 failures at todo; current all pass; all mutations fail; restore passes | Historical red log has 8 failures at todo; current suite all pass; mutations fingerprint-bucket, metadata, COALESCE nullable outline order, and `.any`->`.all` all exited 101; restored suite passed | historical `2026-12-30T163505Z/before-fix-red.log`, current `2026-12-30T171244Z/mutation-*.log`, `checks.log` | pass |

Verification: Verified
Passed: 13 | Failed: 0 | Not run: 0
