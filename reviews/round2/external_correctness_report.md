# Correctness (CR) re-review, issue #25, round 2

- Reviewer: Claude Code, `claude-opus-5-6`, low effort
- Delta: `4733ce23e9fee6a9192f634587f19ba6278e5f7d..f2f9c28098c88b23be1189e028488c669132912d` (commit verified). The task says 2 commits; `git log` shows 1, `f2f9c28`.
- Verdict: **approve** on the Correctness axis. CR1 is fixed and there are no new findings.

## Previous findings

- CR1 (no test for `NULLS LAST` in `PartialName`): **fixed**. `find_name_partial_name_preserves_unscored_matches_after_scored_matches` (`crates/vethal-sqlite/tests/sqlite_search.rs:1593`) uses the suggested data and fails under the mutation that survived in round 1.
- The related `ExactFull` gap noted under CR1: **fixed** by `find_name_preserves_unscored_exact_full_matches_after_scored_matches` (`sqlite_search.rs:1533`).

## Findings

None.

## Mutation check

Run in a detached worktree at the pinned commit, with `--offline`, on D:. Baseline `cargo test --offline -p vethal-sqlite` passed: 87 tests, 0 failed, 0 ignored. Each mutation ran against all eight test binaries, in parallel.

| # | Mutation in `crates/vethal-sqlite/src/search.rs` | Result |
|---|---|---|
| M1 | line 39, `ExactFull` `(s.score IS NULL) ASC` to `DESC` | Killed by the new exact-full test only |
| M2 | line 111, `PartialName` `(s.score IS NULL) ASC` to `DESC` | Killed by the new partial test only |
| M3 | line 141, `MATERIALIZED` removed from `OTHER_NAMES_SQL` | Killed by `ranked_name_queries_materialize_fts_scores_once` only |

M3 removes a keyword rather than inverting a condition, because the delta adds no Rust conditions. It was applied only to `OTHER_NAMES_SQL`; the other three queries go through the same test loop but were not mutated. The worktree was restored to clean and removed without force.

## Checks with no finding

- `MATERIALIZED` changes how the scores are evaluated, not which rows or order the SQL defines. The CTE's `MATCH` parameter and the `LEFT JOIN` are unchanged.
- The query-plan test uses the real SQL constants and the store's own reader. It matches SQLite's exact plan text, so a SQLite upgrade that rewords the plan would fail it loudly, not pass silently.
- The new exact-full test asserts that its raw `DELETE` removed one row, so it cannot pass with the setup silently missing.
- Both new ordering tests put the unscored row on the alphabetically earlier path, so path order alone cannot satisfy them.
- `assert_name_tie_breaks_and_other_names` and the concurrent snapshot test are unchanged in this delta and pass. Round 1 showed that the snapshot test fails when the transaction is removed; that was not repeated.

## Floor guard and cheat patterns

Floor guard was clean, so there was nothing to confirm or dismiss. The delta removes no assertions and adds no skips, suppressions, loosened config or test-only branches in production code.

## Declined to judge

- `crates/vethal-sqlite/src/search.rs:26`: the performance claim in the comment and the benefit of `MATERIALIZED` were not measured here. Owner: Security (performance).
- `crates/vethal-sqlite/src/search.rs:140`: `OTHER_NAMES_SQL` still has no `LIMIT`, so every distinct matching name is read to count them (carried over from round 1, unchanged). Owner: Security (performance).
- `crates/vethal-sqlite/src/search.rs:341`: names in the winning tier beyond both limits can still appear in `other_names` (carried over from round 1, unchanged). Owner: Spec.
