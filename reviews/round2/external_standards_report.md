# Standards and Design (ST) re-review: issue #25, round 2

Range: `4733ce23e9fee6a9192f634587f19ba6278e5f7d..f2f9c28098c88b23be1189e028488c669132912d` (3 files, +185/-6). Reviewed by reading only; no build, test or lint was run. The task brief says 2 commits, but `git log` shows one (`f2f9c28`).

**Verdict: Approve on the ST axis.** No Critical or Required findings. ST4 is fixed; ST1, ST2, ST3 and ST5 remain open and non-blocking; one new Nit (ST6).

## Previous findings

| ID | Status | Evidence at `f2f9c28` |
|---|---|---|
| ST1 [Optional] | Open | `crates/vethal-sqlite/src/search.rs`: the `fts_scores` CTE is still written four times (29, 65, 101, 141), and the BM25 weights five times (23, 30, 66, 102, 142). This delta had to make the same `MATERIALIZED` edit in all four copies, which is the cost ST1 describes. |
| ST2 [Optional] | Open | `crates/vethal-core/src/store_contract/names.rs` is not in the delta; the tie check still expects `a_rel, b_rel, z_rel` for differently named symbols. |
| ST3 [Optional] | Open, larger | `crates/vethal-sqlite/tests/sqlite_search.rs` grew from 1,530 to 1,634 lines with no split. |
| ST4 [Nit] | Fixed | `crates/vethal-core/src/store_contract.rs:4-6` restores "four mandatory" and describes the name-search assertion as an additional check, matching the four promises in `docs/vethal_system_design.md`. |
| ST5 [Nit] | Open | `crates/vethal-sqlite/src/search.rs:361`: the unreachable `else { continue }` remains, because `OTHER_NAMES_SQL` still filters `c.symbol_name IS NOT NULL`. |

`evidence.md:50` records ST1, ST2, ST3 and ST5 as deliberate follow-ups, so their open status is expected.

## New findings

ST6 [Nit][regression] crates/vethal-sqlite/src/search.rs:486: possible Duplicated Code: the `ExactFull`, `ExactShort` and `PartialName` cases repeat the same five-element `vec![Value...]` parameter list. Why: about 20 lines of repetition hide that only the SQL differs, and a change to the tier parameters needs three matching edits. Fix: build the tier parameters once before the loop and clone them for each of the three tier cases.

## Checked, no finding

- Boundaries: no `Cargo.toml`, trait, domain type or schema change. `vethal-core` changes only a doc comment; `MATERIALIZED` stays inside `vethal-sqlite`.
- Comment quality: the new `MATERIALIZED` comment (search.rs:26-27) explains non-obvious intent, as the repo style asks.
- Test placement: the query-plan test needs private SQL constants and `open_reader`, so an inline `mod tests` is appropriate; it reuses the crate's existing `test_support::TestDir`.
- Design doc: the ranking description (`LEFT JOIN`, `NULLS LAST`, path/line ties) still matches the code.
- ADRs and glossary: no conflict or new term drift found in the delta.
- Dead code: none added by the delta; ST5 is the only item listed.

## Declined to judge

- crates/vethal-sqlite/src/search.rs:26: whether materializing removes the slow per-row scan in practice, and its cost for common names, was not measured here. Owner: Security (performance).
- crates/vethal-sqlite/src/search.rs:538: the test matches the exact `EXPLAIN QUERY PLAN` text `MATERIALIZE fts_scores`, so a bundled SQLite upgrade that rewords plans could fail it without a behavior change. Owner: Correctness (tests).
- Set aside as outside the spec: None new in this delta.
