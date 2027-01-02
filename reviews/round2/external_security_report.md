# Security and Performance review (SE), issue #25, round 2

Pinned diff: `4733ce23e9fee6a9192f634587f19ba6278e5f7d`..`f2f9c28098c88b23be1189e028488c669132912d`. Reviewed in one pass. The range holds one commit (`f2f9c28`), not two as the brief says.

**Verdict: approve.** SE1 is fixed. SE2 stays open as Optional. No new findings (next free ID: SE3).

## Threat model

- Trust boundary: `name`, `path_prefix` and limits come from an AI agent (LLM output). This diff does not change how they are handled.
- Assets: the local copy of source code, and the responsiveness of the local server. The diff touches no credentials, network, auth or destructive paths.

## Previous findings

- **SE1 [Critical]: fixed.** All four statements now use `AS MATERIALIZED` (crates/vethal-sqlite/src/search.rs:29, 65, 101, 141). The query plans show one full-text scan, then an automatic index lookup per row. The new plan test (line 481) covers all four statements, and the saved mutation log shows it fails when `MATERIALIZED` is removed.
- **SE2 [Optional]: still open, recorded by the author as a follow-up.** Restated below with new numbers.

## Findings

SE2 [Optional][regression] crates/vethal-sqlite/src/search.rs:326: `attach_other_names` recomputes the scores and trigram match the winning tier already computed, then steps through every distinct matching name to count them. Why: at 50,000 synthetic pieces `find_name("new")` takes 130 to 145 ms against 27 to 30 ms on the base revision, and `Type` takes 756 to 833 ms against 309 to 390 ms; both exceed the design's 50 ms engine-reconsideration line, though `Type` already did on base. Fix: measure on a real repository at the M1.4 latency gate; if it misses the target, share one scored set between the tier and other names, or cap the count.

## Measurements

Real crate, release build, SQLite 3.55.0, limits 5/5, median of 3 calls, in ms. Base and fixed were alternated over two runs; both runs are shown. The round 1 column is quoted, not rerun.

| Pieces | Query | Base `e56150a` | `4733ce2` (round 1) | `f2f9c28` |
|---|---|---|---|---|
| 10,000 | `new` | 7.4 / 7.9 | 365.8 | 30.0 / 31.5 |
| 10,000 | `get` | 17.7 / 16.5 | 194.8 | 33.6 / 28.6 |
| 10,000 | `Type` | 61.0 / 47.0 | 828.7 | 134.4 / 99.0 |
| 50,000 | `new` | 29.5 / 26.5 | 5,411.0 | 145.1 / 129.5 |
| 50,000 | `get` | 71.1 / 68.9 | 1,622.7 | 142.9 / 128.1 |
| 50,000 | `Type` | 390.3 / 309.0 | 7,628.5 | 832.7 / 755.7 |

Raw SQL at 50,000 pieces (Python, SQLite 3.50.4): old and fixed SQL returned identical rows in the same order for the three statements that had matches. ExactShort `new` went from 3,015.8 to 75.4 ms.

Limits of this evidence:

- The data is synthetic, and machine load was not recorded.
- Base does not compute `other_names`, so part of the extra cost is the new feature.
- The "fixed" binary was built in round 1. Its production SQL matches `f2f9c28`; the source differs only by a comment and the test module.
- EXACT_FULL was only timed with zero matches. Its plan has the same shape as EXACT_SHORT.

Scripts and logs are in this folder: `se_round2.py`, `se_round2.log`, `se_round2_crate.log`.

## Checked, no finding

- Missed tiers: materializing adds no repeated scoring cost. A tier with no match takes about 0.1 ms, before and after the fix.
- Memory: the scored set holds one id and one score per full-text hit, and lives only for one statement.
- SQL and FTS5 injection: still bound parameters and constant SQL. The `format!` at line 527 is test-only and uses constants.
- Scope, limits and the single read snapshot are unchanged.
- Secrets, logging, dependencies: none added. `vethal-core` changes are doc comments only.
- Proof: the author's benchmark (3,000 and 10,000 pieces) agrees in direction with these results.

Not run: the cargo test suite. Test results above come from the author's logs.

## Declined to judge

- crates/vethal-sqlite/src/search.rs:341: winning-tier names cut off by the limits are listed or counted again in `other_names`. Already recorded as a spec decision. Owner: Spec.
