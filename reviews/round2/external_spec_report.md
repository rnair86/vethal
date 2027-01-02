# External Spec re-review: issue #25, 4733ce23e9fee6a9192f634587f19ba6278e5f7d..f2f9c28098c88b23be1189e028488c669132912d

Reviewer: Claude Code, `claude-opus-5-6`, low effort. Axis: Spec (SP). Whole delta read in one pass. The range holds one commit (`f2f9c28`), not two.

**Verdict: Approve.** No Critical or Required findings. One new Nit, about proof wording only.

## Previous findings

| ID | Status | Check |
|---|---|---|
| SP1 [Nit] | Fixed | Commit `f2f9c28` was created at 19:48:52. The fmt, clippy, test and targeted logs were written from 19:49:00 to 19:49:34, `revision.txt` holds the full SHA, `git-status-before.txt` is empty, and `fmt-check.log` is empty with exit 0. The red logs are older and are disclosed as pre-commit. |
| SP2 [FYI] | Open, owner decision | Exclusion still covers shown names only, as the spec says. evidence.md records it for the owner. No code change was requested. |
| SP3 [FYI] | Open, owner decision | The 0/0 limits case is unchanged and recorded the same way. No code change was requested. |

## New findings

SP4 [Nit][regression] D:\tmp\vethal-proof\25\evidence.md:34: the "Performance measurement" row says the fixed query returns "identical rows" and "same 10 rows", but `materialized-benchmark.py` compares only row counts (`same_rows={old_rows == new_rows}`, where both are `len(...)`); also, the summary (line 42) says "Passed: 20" while the table has 18 pass rows. Why: the artifact does not prove the equality it is cited for, and the total does not match the table. Behavior is not in doubt: `MATERIALIZED` is an evaluation hint and every ordering ends in the unique `chunk_id`. Fix: compare the fetched rows, or say "same row count", and correct the total. Spec: silent on benchmarks; this is a proof claim beyond the acceptance criteria.

## Delta against the spec

- Plan 1: the only production SQL change is `AS` to `AS MATERIALIZED` in the four `fts_scores` CTEs (search.rs:29, 65, 101, 141). The MATCH, weights, `LEFT JOIN`, `NULLS LAST` order and tie-breakers are unchanged. The spec text omits the keyword, but it does not change results, so it is not a contradiction.
- Plan 2 to 4: unchanged and still met (body gate at search.rs:53, 89, 126; escaped query at 275; same snapshot at 259-263; under-3-character skip at 325).
- AC2: scored and unscored order is now tested in all three tiers. The PartialName test gets its unscored row through the public API; the two exact-tier tests delete one `chunks_fts` row, which evidence.md discloses.
- AC1, AC3, AC4: their tests are unchanged and pass.
- Out of scope: respected. No trait, schema, `language` or `kind` change.
- Scope creep: none. The query-plan test and the contract header wording answer round 1 findings.

## Checks run at the pinned SHA (HEAD = SHA, tree clean)

- `cargo fmt --all --check`: exit 0.
- `cargo clippy --all-targets --offline -- -D warnings`: finished with no warnings.
- `cargo test --offline`: 294 passed, 0 failed, which matches evidence.md.
- All six mutation logs show the claimed test failing on a behavior or plan assertion. I did not repeat the mutations or the benchmark.

## Declined to judge

- crates/vethal-sqlite/src/search.rs:140: `OTHER_NAMES_SQL` still ranks and returns every distinct name to get the count (round 1 SE2, recorded as a follow-up). Owner: Security (performance).
- crates/vethal-sqlite/src/search.rs:29, 65, 101, 141: the repeated CTE text remains (recorded as a follow-up). Owner: Standards.
- crates/vethal-sqlite/src/search.rs:538: the plan test matches SQLite's exact `EXPLAIN QUERY PLAN` wording, which may change between SQLite versions. Owner: Correctness (tests).
