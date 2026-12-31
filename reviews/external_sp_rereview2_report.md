# Spec re-review ΓÇö Issue #26, round 2

**Verdict: Request changes ΓÇö proof evidence only**

**Pinned revision:** `aeee017518d6b6027af723ed65e63c72dc7611ee`  
**Previous revision:** `3455ae49f6a3d359158701389ca140f4cf7f4263`

Read-only static review of the delta. No external code was built, installed, or executed.

## Previous finding

**SP6 ΓÇö Resolved.** The new `only_trivia_before` helper at `crates/vethal-core/src/split/rust.rs:191` permits leading attributes and attachable comments while rejecting substantive preceding code.

The regression test at `crates/vethal-core/src/split/rust/tests.rs:1042` verifies the original reproduction, including the complete attached source, `start_line = 1`, and `def_line = 2`. The supplied logs record a pass. The existing trailing-comment rejection test also passes.

## New findings

SP7 [Required][regression] proof/26/evidence.md:7: The current verification record incorrectly attributes mutation checks M1ΓÇôM3 to `aeee017`. Why: `20261231T191957Z/external_mutations.log` is byte-identical to the previous revision's `20261231T191510Z/external_mutations.log` and reports 88 filtered tests for each mutation. The current revision contains 90 core tests, and M4ΓÇôM6 correctly report 89 filtered tests. The supplied artifact therefore does not demonstrate M1ΓÇôM3 against the current revision. Fix: Replace the stale artifact with M1ΓÇôM3 results from the pinned revision, or explicitly attribute those results to `3455ae4` and remove the current-revision execution claim. Spec: "flag missing or unapproved `not run` criteria, stale revisions, or artifacts (screenshots/logs) that do not actually demonstrate the expected behavior."

**Verification:** Both M1ΓÇôM3 artifacts have SHA-256 `61EAFF2A513127929027F1188439378BC28A4B0C289407F28347BAFC3E447FBC`.

No new product-code Spec findings.

## Updated proof evidence

| Criterion | Assessment |
|---|---|
| AC1 ΓÇö Structural extraction and metadata | Tested ΓÇö pass, including SP6 |
| AC2 ΓÇö Syntax-error recovery | Tested ΓÇö pass |
| AC3 ΓÇö Oversized pieces | Tested ΓÇö pass |
| AC4 ΓÇö Dependency isolation | Tested ΓÇö pass |
| Formatting and Clippy | Recorded pass |
| Workspace tests | 198 passed, zero failed |
| Rust splitter tests | 31 passed, zero failed |
| Canonical Rust fixtures | 50/50 in-scope pieces across 11 files passed for compared fields |
| Mutation checks M1ΓÇôM3 | **Stale evidence ΓÇö SP7** |
| Mutation checks M4ΓÇôM6 | Recorded mutation detection |

The recorded test results support all four ticket acceptance criteria. SP7 concerns the additional verification claim and does not invalidate the SP6 regression result.

## Spec issues

None newly identified.

## Declined to judge

- `crates/vethal-core/src/split/rust.rs:411` ΓÇö Macro invocation body re-parsing remains outside issue #26 and deferred to issue #29.

**Final Spec verdict: Request changes.** SP6 is resolved. SP7 is the sole remaining finding and requires an evidence correction.
