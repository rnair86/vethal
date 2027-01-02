# Correctness (CR) review, issue #25, round 1

- Reviewer: Claude Code, `claude-opus-5-6`, low effort
- Commit: `4733ce23e9fee6a9192f634587f19ba6278e5f7d` (verified), against the merge base with `origin/main`
- Verdict: **changes requested** (1 Required finding, a missing test; no production bug found)

## Findings

CR1 [Required][regression] crates/vethal-sqlite/src/search.rs:109: No test covers `NULLS LAST` in the `PartialName` tier: changing `(s.score IS NULL) ASC` to `DESC` leaves the whole `vethal-sqlite` suite green. Why: this mix occurs with normal data (query `parse` scores `parse_one` through the token `parse`, but `parser_new` has no `chunks_fts` hit), so a regression could fill the 5 code slots with unscored names unnoticed. Fix: add a `PartialName` test to `crates/vethal-sqlite/tests/sqlite_search.rs` with unscored `parser_new` in `src/a.rs` and scored `parse_one` in `src/z.rs`, asserting the order `src/z.rs`, `src/a.rs`.

The shipped code is correct here. A temporary probe test with exactly that data passed on the original code and failed under the mutation.

Related, not mutated: the same ordering in `ExactFull` (search.rs:37) also has no test mixing scored and unscored rows. The only `NULLS LAST` exact test (`find_name_preserves_unscored_exact_matches_after_scored_matches`) uses `ExactShort`.

## Mutation check

Run in a detached worktree at the pinned commit with `--offline`, on D:. Baseline `cargo test --offline -p vethal-sqlite`: no failures in the output viewed (last 70 lines). Each mutation ran against all eight `vethal-sqlite` test binaries.

| # | Mutation | Result |
|---|---|---|
| M1 | search.rs:109, `PartialName` `(s.score IS NULL) ASC` to `DESC` | **Survived**: all 8 binaries passed (CR1) |
| M2 | search.rs:150 and 165 together, `other_names` `IS NULL ASC` to `DESC` | Killed by `find_name_lists_distinct_other_names_with_bm25_representative_and_counts` |
| M3 | search.rs:256-261, read transaction removed (not a condition inversion; chosen to test the snapshot claim) | Killed by `find_name_reads_other_names_from_same_snapshot`, `find_name_reads_all_tiers_from_one_consistent_snapshot`, and two contract tests |

M2 changed both lines at once, so it does not show that each line is covered separately. The worktree was restored to clean and removed without force.

## Tests against the acceptance criteria

- AC1: covered by the `ExactShort` test on `new`, with matching `ExactFull` and `PartialName` tests. Each has a better-scoring later path.
- AC2: covered for `ExactShort`. The unscored row is made by deleting its `chunks_fts` row. See CR1 for the other tiers.
- AC3: covered, including exact names, `other_names_more == 2`, exclusion of `parse_low`, and the duplicate's representative.
- AC4: covered for `ab`, `NOT`, `A::b`, quotes and `:::`.
- `assert_name_tie_breaks_and_other_names`: uses only the public `IndexStore` interface. Checks path ties, scope, `list_limit` 0, overflow exclusion and repeatability. It does not exercise the `start_line` or `chunk_id` tie-breaks.
- Concurrent snapshot test: effective, since it failed when the transaction was removed (M3).

## Code checks with no finding

- All name SQL runs inside one deferred read transaction.
- `?5` and the `names_fts` query use `escape_fts5_term`; NUL and empty input return early.
- Bodies load only for rows within `code_limit`; a missing body still reports corruption.
- NULL symbol names are filtered, multi-part names are deduplicated, and limits of 0 are handled.

## Floor guard and cheat patterns

Floor guard was clean, so there was nothing to confirm or dismiss. Reading the diff showed no removed or weakened assertions, skipped tests, loosened config or test-only branches.

## Declined to judge

- crates/vethal-sqlite/src/search.rs:138: `OTHER_NAMES_SQL` has no `LIMIT`, and `attach_other_names` reads every distinct matching name to count them, so cost grows with the number of matches. Not measured. Owner: Security (performance).
- crates/vethal-sqlite/src/search.rs:339: names in the winning tier that fall beyond `code_limit + list_limit` can appear in `other_names` and its count, including the queried name when both limits are 0. This matches the ticket's literal wording (exclude only names in `top_pieces` or `overflow`). Owner: Spec.
