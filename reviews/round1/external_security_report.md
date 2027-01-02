# Security and Performance review (SE), issue #25, round 1

Pinned diff: `origin/main` (merge base `e56150a`) .. `4733ce23e9fee6a9192f634587f19ba6278e5f7d`. Reviewed in one pass.

**Verdict: changes required.** 1 Critical, 1 Optional. No security vulnerability found.

## Threat model

- Trust boundary: the `name`, `path_prefix` and limits passed to `find_name` come from an AI agent (LLM output). The indexed symbol names and code come from the user's repositories.
- Assets: a local copy of source code, and responsiveness of the local server. No credentials, auth, network or destructive paths are touched.

## Findings

SE1 [Critical][regression] crates/vethal-sqlite/src/search.rs:27: the `fts_scores` CTE is not materialized, so SQLite runs the full-text `MATCH` again for every matched chunk; the same defect is at lines 63, 99 and 139. Why: cost grows with matched names times full-text hits, so in release builds on a synthetic 50,000-piece index `find_name("new")` went from 33.9 ms to 5,411 ms (about 160x), against the design's 5 ms typical target and 50 ms engine-reconsideration line; any agent asking for a common name such as `new` or `get` triggers it. Fix: write `WITH fts_scores AS MATERIALIZED (` in all four statements (measured 125 ms for the same query, identical rows), and add a query-plan or scaling check, since the current proof has no timing evidence.

SE2 [Optional][regression] crates/vethal-sqlite/src/search.rs:324: `attach_other_names` always recomputes BM25 scores and the trigram match that the winning tier already computed, then ranks and steps through every distinct matching name in Rust just to count them. Why: even with SE1 fixed, broad names cost about 2x to 4x the base revision (`new` 125 ms vs 34 ms, `Type` 861 ms vs 372 ms, both at 50,000 pieces). Fix: after SE1, measure on a real repository; if it misses the target, compute the tier and other names from one shared scored set, or cap the count.

## Measurements

Real crate, release build, bundled SQLite 3.55.0, `code_limit=5`, `list_limit=5`, median of 3 calls, in ms. "Fixed" is the reviewed commit with only `AS MATERIALIZED` added.

| Pieces | Query | Matches | Base `e56150a` | Reviewed `4733ce2` | Fixed |
|---|---|---|---|---|---|
| 3,000 | `new` | 146 | 4.7 | 59.3 | 12.6 |
| 3,000 | `get` | 621 | 8.5 | 62.3 | 13.3 |
| 3,000 | `Type` | 3,000 | 23.0 | 295.5 | 49.1 |
| 10,000 | `new` | 497 | 8.6 | 365.8 | 33.8 |
| 10,000 | `get` | 1,972 | 16.5 | 194.8 | 34.3 |
| 10,000 | `Type` | 10,000 | 63.2 | 828.7 | 114.1 |
| 50,000 | `new` | 2,464 | 33.9 | 5,411.0 | 125.3 |
| 50,000 | `get` | 10,059 | 68.4 | 1,622.7 | 150.3 |
| 50,000 | `Type` | 50,000 | 372.4 | 7,628.5 | 861.4 |

Limits of this evidence:

- The data is synthetic: 5% of pieces have the short name `new`, and about 40% of all bodies contain that word. Real repositories will differ.
- Base does not compute `other_names`, so part of the "Fixed" cost is the new feature, not waste.
- The three versions ran one after another, not interleaved, and machine load was not recorded. The gap is far larger than plausible noise.
- Identical rows with and without `MATERIALIZED` were checked on the raw SQL for `EXACT_SHORT`, `PARTIAL` and `OTHER_NAMES` (Python, SQLite 3.50.4), not for `EXACT_FULL`.
- The query plan was captured on SQLite 3.50.4. It shows `SCAN chunks_fts VIRTUAL TABLE INDEX 0:=M3 LEFT-JOIN` inside the outer row loop, with no materialize step. The timings above confirm the effect on 3.55.0.

Scripts, logs and databases: `D:\tmp\vethal-proof\25\reviews\round1\se_bench\` (source was exported there; nothing was built or edited in the repository).

## Checked, no finding

- SQL injection: every value is a bound parameter; the SQL text is constant.
- FTS5 syntax injection: `escape_fts5_term` quotes the term, doubles internal quotes and rejects NUL. Operators, quotes and punctuation are tested.
- Scope: `path_prefix` is applied inside the ranked set in all tiers and in `OTHER_NAMES_SQL`, before deduplication, so neither names nor counts leak from outside the prefix.
- Limits: list sizes are capped by `list_limit`, and integer conversions saturate.
- Snapshot: tier and other names are read in one deferred read transaction.
- Secrets, logging, dependencies: no new logging, secrets, packages or lockfile change. `vethal-core` stays free of SQLite, models and MCP.

## Declined to judge

- crates/vethal-core/src/domain.rs: `Scope` has `language` and `kind`, but `find_name` filters only by `path_prefix`; already so before this diff. Owner: Spec.
- crates/vethal-sqlite/src/search.rs:339: when more pieces match than the limits show, names from the winning tier that were cut off are listed again in `other_names` and counted in both `total_matches` and `other_names_more`. This matches the brief's "shown-name exclusion" wording. Owner: Spec.
