# Spec re-review ΓÇö Issue #26

**Verdict: Request changes**

**Pinned revision:** `3455ae49f6a3d359158701389ca140f4cf7f4263`  
**Previous revision:** `c307f2400bce437bf2dd231b2d43638f00c4f967`  
**Base revision:** `3351316f77123c8d6079e319086db7c95147b8a0`

Read-only static re-review of the delta in multiple passes, with the full pinned diff for context. No external code was built, installed, or executed.

## Previous findings

| ID | Status | Verification |
|---|---|---|
| SP1 | Resolved | Same-line attributes now permit traversal to preceding documentation. The original regression scenario passes in the supplied test log. |
| SP2 | Resolved | `function_def_line` locates the `fn` token for both free functions and methods. The multiline modifier regression test passes. |
| SP3 | Resolved | Reference and generic wrappers are traversed structurally. The original `Wrapper<other::Item>` regression test passes. |
| SP4 | Resolved | Rust error gaps and complete parse failures now use the shared `assemble_window_pieces` implementation. The oversized overlap regression test passes. |
| SP5 | Resolved | Comment classification checks for substantive source outside comment spans. The short constant with a trailing comment regression test passes. |

All five original reproduction cases are resolved by inspection and supported by recorded passing tests.

## New findings

SP6 [Required][regression] crates/vethal-core/src/split/rust.rs:208: The new trailing-comment guard rejects a leading documentation comment whenever an attribute precedes it on the same line. Why: For valid Rust containing `#[inline] /** Builds a value. */` followed by `pub fn build() {}`, the prefix before the block documentation contains `#[inline]`, so attachment stops immediately. The function starts on line 2 and loses both its attribute and documentation, which become a separate leftover block. The previous implementation included that whole line through the adjacent block comment. Fix: Allow prefixes consisting entirely of leading attributes, attachable comments and whitespace while continuing to reject comments following substantive code from a previous definition. Spec: "Attach contiguous leading doc comments (`///`, `/** */`) and attributes (`#[...]`) into `start_line..=end_line` while setting `def_line` to the definition line itself."

**Evidence status:** SP6 is unproven at runtime. Static inspection establishes the guard and resulting attachment failure. The supplied same-line attribute and trailing-comment tests exercise different arrangements.

## Updated proof evidence

The current evidence identifies the correct pinned revision and supersedes the previous runs.

| Criterion | Assessment | Recorded evidence |
|---|---|---|
| AC1 ΓÇö Structural extraction and metadata | **Partial** | Original regression cases pass. SP6 remains outstanding. |
| AC2 ΓÇö Syntax-error recovery | **Tested ΓÇö pass** | Recovery, long error gaps, and oversized overlap deduplication tests pass. |
| AC3 ΓÇö Oversized pieces | **Tested ΓÇö pass** | Function metadata preservation, byte limits, and shortened-container source coordinates pass. |
| AC4 ΓÇö Dependency isolation | **Tested ΓÇö pass** | Dependency tree and forbidden-dependency check confirm isolation. |
| Formatting and Clippy | **Recorded pass** | `fmt_check.log` and `clippy.log` |
| Workspace tests | **Tested ΓÇö pass** | 197 passed, including 89 core tests, with zero failures. |
| Rust splitter tests | **Tested ΓÇö pass** | 30 passed, zero failed. |
| Canonical fixture parity | **Tested ΓÇö pass** | 50/50 in-scope pieces across 11 Rust fixture files for the compared fields. |

The updated fixture comparison script, probe, dependency checker, and dependency tree are byte-identical to the previously inspected artifacts. The mutation log records all three mutations being detected.

No stale revision, missing acceptance-criterion evidence, or unapproved skipped criterion was identified.

## Spec issues

None newly identified. Canonical Q15 supports retaining whole-line source text when definitions share a line.

## Declined to judge

- `crates/vethal-core/src/split/rust.rs:375` ΓÇö Macro invocation body re-parsing remains explicitly outside issue #26 and deferred to issue #29.
- `crates/vethal-core/src/split/mod.rs:73` ΓÇö Non-Rust structural splitting remains outside this ticket.
- `crates/vethal-core/src/split/rust.rs:866` ΓÇö Regression-test coverage for the additional attribute/documentation arrangement belongs to Correctness.

**Final Spec verdict: Request changes.** SP1ΓÇôSP5 are resolved. SP6 is the sole new required finding.
