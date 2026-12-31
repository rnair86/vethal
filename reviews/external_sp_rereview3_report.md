# Spec re-review ΓÇö Issue #26, round 3

**Verdict: Request changes**

**Pinned revision:** `71637cc24891c03de4db847b353c959581265509`  
**Previous revision:** `aeee017518d6b6027af723ed65e63c72dc7611ee`

Read-only static review of the delta. No external code was built, installed, or executed.

## Previous finding

**SP7 ΓÇö Resolved.** The refreshed `20261231T192512Z/mutations_final.log` records all eight mutations with exit code 101, one failed test and 90 filtered tests each. These counts agree with the current revision's 91 core tests. The recorded assertion locations also match the pinned test source.

The stale M1ΓÇôM3 evidence has been replaced.

## New findings

SP8 [Required][regression] crates/vethal-core/src/split/rust.rs:241: The new earliest-comment validation clears every collected comment and attribute when the earliest comment trails a previous definition. Why: For `fn a() {} // explains a` followed immediately on successive lines by `/// Builds b.`, `#[inline]`, and `fn b() {}`, traversal collects all three preceding nodes. Detecting the trailing comment then clears the entire collection, causing `b` to start on line 4 instead of line 2 and lose its attached documentation and attribute. The previous implementation stopped at the trailing comment while retaining the valid leading documentation. Fix: Discard only the invalid trailing-comment prefix of the collected sequence, preserving the subsequent contiguous leading documentation and attributes without reintroducing repeated sibling scans. Spec: "Attach contiguous leading doc comments (`///`, `/** */`) and attributes (`#[...]`) into `start_line..=end_line` while setting `def_line` to the definition line itself."

**Evidence status:** Unproven at runtime. Static inspection establishes the regression through `attached_trivia`, `start_line_for`, and `emit_named`. The existing trailing-comment test at `rust/tests.rs:1078` places the next function immediately after the trailing comment, with no intervening documentation or attributes to preserve.

## Updated proof evidence

| Criterion | Assessment |
|---|---|
| AC1 ΓÇö Structural extraction and metadata | Partial ΓÇö SP8 outstanding |
| AC2 ΓÇö Syntax-error recovery | Tested ΓÇö pass |
| AC3 ΓÇö Oversized pieces | Tested ΓÇö pass |
| AC4 ΓÇö Dependency isolation | Tested ΓÇö pass |
| Formatting and Clippy | Recorded pass |
| Workspace tests | 199 passed, zero failed |
| Core tests | 91 passed, zero failed |
| Rust splitter tests | 32 passed, zero failed |
| Canonical Rust fixtures | 50/50 in-scope pieces across 11 files passed for compared fields |
| Mutation checks M1ΓÇôM8 | All eight recorded as detected |

No additional stale evidence, missing acceptance-criterion evidence, or unapproved skipped criterion was identified.

## Spec issues

None newly identified.

## Declined to judge

- `crates/vethal-core/src/split/rust/tests.rs:1078` ΓÇö Regression-test coverage for trailing comments followed by legitimate leading documentation and attributes belongs to Correctness.
- `crates/vethal-core/src/split/rust.rs:191` ΓÇö Computational complexity of the revised trivia traversal belongs to Security.

**Final Spec verdict: Request changes.** SP7 is resolved. SP8 is the sole new required finding.
