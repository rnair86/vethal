# Spec re-review ΓÇö Issue #26, round 4

**Verdict: Approve**

**Pinned revision:** `eb8678e4f9a511f4eeba76cb1a73775f0abe47d3`  
**Previous revision:** `71637cc24891c03de4db847b353c959581265509`

Read-only static review of the delta. No external code was built, installed, or executed.

## Previous finding

**SP8 ΓÇö Resolved.**

The amended logic at `crates/vethal-core/src/split/rust.rs:241ΓÇô249` removes trailing comments from the previous definition's line while preserving subsequent leading documentation and attributes.

The regression test at `crates/vethal-core/src/split/rust/tests.rs:1078` covers both trailing line comments and trailing block comments. It verifies that the following function retains its documentation, attribute, complete source text, `start_line = 2`, and `def_line = 4`.

The supplied test logs record a pass. Mutation M9 also demonstrates that the regression test detects incorrect validation of the collected sequence.

## New findings

None. No SP9 finding raised.

## Updated proof evidence

The evidence identifies the correct pinned revision. The refreshed mutation results and test counts are consistent with the pinned source.

| Criterion | Assessment |
|---|---|
| AC1 ΓÇö Structural extraction and metadata | Tested ΓÇö pass, including SP8 |
| AC2 ΓÇö Syntax-error recovery | Tested ΓÇö pass |
| AC3 ΓÇö Oversized pieces | Tested ΓÇö pass |
| AC4 ΓÇö Dependency isolation | Tested ΓÇö pass |
| Formatting and Clippy | Recorded pass |
| Workspace tests | 200 passed, zero failed |
| Core tests | 92 passed, zero failed |
| Rust splitter tests | 33 passed, zero failed |
| Canonical Rust fixtures | 50/50 in-scope pieces across 11 files passed for compared fields |
| Mutation checks M1ΓÇôM11 | All eleven recorded as detected |

Each mutation reports one failed test and 91 filtered tests, consistent with the current 92-test core suite. The recorded assertion locations match the pinned test source.

No stale evidence, missing acceptance-criterion evidence, or unapproved skipped criterion was identified.

## Spec issues

None newly identified.

## Declined to judge

None.

**Final Spec verdict: Approve.** SP8 is resolved, and no new Spec findings remain.
