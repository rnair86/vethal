## Review: rnair86/issue-25-ranking @ 4733ce23e9fee6a9192f634587f19ba6278e5f7d vs origin/main (Level: High, reason: 3 story points plus read-snapshot concurrency behavior/tests; self-review mode single pass across SP/CR/SE/ST axes)

Floor guard: clean (exit 0)
Mutation check: done by orchestrator (three deliberate mutations in `crates/vethal-sqlite/src/search.rs`: inner JOIN drops unscored exact match, inverted BM25 score order, disabled per-symbol `other_names` dedupe; all three were caught by the new tests and source was restored clean).
Reviewers: single pass own review over Spec (SP), Correctness and Security (CR/SE), and Standards and Design (ST) axes in this dispatched worker.

## Spec

SP findings: None.

Coverage checked against GitHub issue #25 and `docs/vethal_system_design.md` Section 7.2 / R12-R15, `docs/adr/0005-short-tiered-replies-and-stale-marking.md`, and phase-1 plan Section 7.1:
- `EXACT_FULL_ROWS_SQL`, `EXACT_SHORT_ROWS_SQL`, and `PARTIAL_ROWS_SQL` now each define `fts_scores` from `chunks_fts MATCH ?5` with `bm25(chunks_fts, 2.0, 10.0, 1.0)`, `LEFT JOIN fts_scores` onto `chunks`, and `ROW_NUMBER()` ordered by `(s.score IS NULL) ASC, s.score ASC, f.rel_path ASC, c.start_line ASC, c.chunk_id ASC`. Exact/partial matches without an FTS hit are preserved after scored rows.
- `?5` is built once with `escape_fts5_term(normalized)` after `normalize_query_term`; never raw user text. `chunk_bodies` remains gated by `m.rn <= ?3` so overflow rows never load code.
- Inside the same `TransactionBehavior::Deferred` transaction, after a winning tier matches and the normalized query has >= 3 chars, `attach_other_names` runs `OTHER_NAMES_SQL` against `names_fts MATCH ?1` with the same `path_prefix` predicate, `c.symbol_name IS NOT NULL`, per-symbol `ROW_NUMBER() PARTITION BY c.symbol_name` ordered by BM25 `NULLS LAST`/path/start line/chunk id, and excludes symbol names present in `top_pieces` or `overflow`; `other_names` is capped at `list_limit`, `other_names_more` counts remaining distinct names. Query length < 3 skips the trigram query and returns empty/0.
- Existing `IndexStore` trait signatures and schema DDL are untouched; no crates/dependencies added.
- AC1-AC4 each have dedicated integration tests; scopes, list_limit=0 counts, quote/operator escaping, punctuation-only unscored exact match and concurrent snapshot consistency are also covered. Contract assertion `assert_name_tie_breaks_and_other_names` is exported from `vethal-core::store_contract` and wired to `SqliteIndexStore` in `tests/contract.rs`.

## Correctness

CR findings: None.

- SQL parameter ordering and reuse are correct (`?1` reused for both `fts_scores` and `names_fts MATCH` in `OTHER_NAMES_SQL`; `?5` bound in all three ranked tier row statements; count SQL still binds two params on `row_cap == 0`).
- `attach_other_names` runs after `query_name_tier` has finished borrowing its statement, on the same transaction, so all query stages share one snapshot; the concurrent test alternates generations 600 times and asserts code body and `other_names` always belong to the same generation.
- Exclusion uses both `top_pieces` and `overflow`; dedupe partitions by exact `c.symbol_name`; total count increments once per distinct non-excluded `symbol_name`; saturating subtraction gives `other_names_more >= 0`.
- Tests are behavior assertions against public `IndexStore::find_name` (plus raw SQLite only for deleting one `chunks_fts` row to construct the no-FTS-hit edge case and existing body-deletion test); mutation checks confirm the tests fail when `LEFT JOIN` becomes inner `JOIN`, BM25 order is inverted, or dedupe is disabled.
- Red-first evidence captured (8 sqlite search failures + 1 contract failure before implementation); full workspace 291 tests pass after.

## Security and Performance

SE findings: None blocking.
- All user text reaching FTS5 is routed through `escape_fts5_term`; all SQL values are bound parameters; no string interpolation of query or scope into SQL. Existing NUL/empty query rejection remains before any reader transaction.
- No trust-boundary or file-system change; no secret output/logging added; no new dependency supply chain.
- `fts_scores` materializes only rows matching the query once per statement; `OTHER_NAMES_SQL` scans `names_fts` matches and all distinct names to compute the exact remaining count. Performance on large corpora with very common trigram queries is unproven here and remains for the M1.4 rust-analyzer latency gate; no regression was observed in the local suite (fast test times).

## Standards and Design

ST findings: None.
- `vethal-core` contract module still uses only std + crate domain/store types; `cargo tree`/source inspection confirms no SQLite/model/MCP dependency added.
- Module doc updated to "Search queries backed by SQLite FTS5" and comment documents `OTHER_NAMES_SQL` ranking; function names and domain vocabulary (`PieceInfo`, `symbol_name`, `Scope.path_prefix`, `NameSearchResult`) follow GLOSSARY/design conventions; no unrelated refactor; `AGENTS.local.md` and `private/` remain ignored and untracked.
- Implementation decision (documented in evidence): `other_names` ranking reuses `chunks_fts` BM25 with `NULLS LAST`; the ticket/plan specify BM25 `NULLS LAST` without naming another FTS table. This is consistent with the wording and makes unscored trigram matches deterministic by path/line/chunk.

Declined to judge: None.

Verdict: Approve

## Fix round 1 addendum (self-check before external re-review)

- CR1 fixed by adding `find_name_preserves_unscored_exact_full_matches_after_scored_matches` and `find_name_partial_name_preserves_unscored_matches_after_scored_matches` in `crates/vethal-sqlite/tests/sqlite_search.rs`; both fail when the corresponding `NULLS LAST` ordering is inverted.
- SE1 fixed by `WITH fts_scores AS MATERIALIZED (` in all four name-search statements in `crates/vethal-sqlite/src/search.rs`, with unit test `ranked_name_queries_materialize_fts_scores_once` asserting the query plan includes `MATERIALIZE fts_scores`; benchmark log shows identical rows and faster timings.
- SP1 fixed by re-running all gates at clean revision `f2f9c28098c88b23be1189e028488c669132912d` and replacing stale logs in `D:\tmp\vethal-proof\25\evidence.md`.
- ST4 fixed by restoring the "four mandatory" header wording and adding a sentence describing the additional name-search assertion in `crates/vethal-core/src/store_contract.rs`.
- Remaining non-blocking follow-ups: ST1/ST2/ST3/ST5, SE2, SP2/SP3 recorded in evidence and for PR Review Notes.
- Self-check result: fmt/clippy/full workspace tests (294) pass; six deliberate mutations (three correctness, three NULLS LAST/materialization) all fail their targeted tests; working tree restored clean.
Verdict: Approve
