# Correctness and Security re-review ΓÇö Issue #26

**Verdict ΓÇö Approve**

CS1, CS2 and CS4 are resolved. The rejection of CS3 is supported by the canonical fixture requirements and the owner's decision. No new merge-blocking findings were identified in the reviewed delta.

## 1. Review scope

| Item | Result |
|---|---|
| Axis | Correctness and Security (CS) |
| Original base | `3351316f77123c8d6079e319086db7c95147b8a0` |
| Previous review | `c307f2400bce437bf2dd231b2d43638f00c4f967` |
| Re-review head | `3455ae49f6a3d359158701389ca140f4cf7f4263` |
| Head verification | Passed |
| External change | Yes |
| Review method | Read-only static review in multiple passes |
| Next finding ID | CS5 |
| Mutation check | not run (external change) |

Reviewed the delta against the previous revision, the full pinned change, updated regression tests, relevant implementation paths, canonical fixture requirements and supplied verification evidence.

## 2. Previous findings

| ID | Previous severity | Re-review disposition |
|---|---|---|
| CS1 | Required | Resolved |
| CS2 | Required | Resolved |
| CS3 | Required | Rejection accepted |
| CS4 | Required | Resolved |

### CS1 ΓÇö Oversized shortened-container coordinates

**Resolved. Tested through supplied evidence and independently inspected statically.**

- `crates/vethal-core/src/split/rust.rs:474ΓÇô548` constructs a mapping from shortened lines to their original source-line ranges.
- `crates/vethal-core/src/split/rust.rs:723ΓÇô748` translates oversized part boundaries back to original source coordinates.
- `crates/vethal-core/src/split/rust/tests.rs:1160` exercises a container containing a multiline method followed by 199 additional methods.

The regression test asserts exact source ranges and part numbering.

| Part | Expected source range |
|---|---|
| 1/3 | 1ΓÇô132 |
| 2/3 | 118ΓÇô197 |
| 3/3 | 183ΓÇô254 |

The implementation accounts for removed newlines and preserves the original ending line of an elided method body.

**Disposition:** Close CS1.

### CS2 ΓÇö Duplicate oversized error-window pieces

**Resolved. Tested through supplied evidence and independently inspected statically.**

- `crates/vethal-core/src/split/mod.rs:81ΓÇô141` extracts the existing fallback assembly behavior into `assemble_window_pieces`.
- `crates/vethal-core/src/split/rust.rs:842ΓÇô845` uses the shared implementation when parsing returns no tree.
- `crates/vethal-core/src/split/rust.rs:858ΓÇô862` uses the same implementation for syntax-error windows.
- `crates/vethal-core/src/split/rust/tests.rs:1211` exercises a 20,000-byte payload inside overlapping error windows.

The regression test verifies three surviving chunks for the oversized line, exact surrounding ranges and renumbered parts.

**Disposition:** Close CS2.

### CS3 ΓÇö Whole-line extraction for shared-line definitions

**Rejection accepted. Canonical evidence independently verified.**

I inspected the original fixture archive at:

`D:\Projects\CodeIndex\duet\j4-harness+j5lab\vetaal-chunker-fixtures.zip`

The canonical `ANSWERS-2026-12-26-Q15-Q20.md` explicitly states:

> Q15. Yes, raw_code is whole lines. If two definitions share a line, both chunks include it.

The archive's `tools/verify.py` also checks that ordinary non-elided `raw_code` matches the corresponding source lines, with separate handling for oversized single-line parts.

The new regression test at `crates/vethal-core/src/split/rust/tests.rs:1265` verifies both symbol names and the complete shared source line.

The original proposed byte-boundary extraction would violate Q15. I withdraw that recommendation.

**Residual performance risk ΓÇö unproven at runtime.** Whole-line materialization still permits quadratic aggregate output growth for compact files containing many definitions on one line. The fixture requirement establishes the intended output semantics. It does not establish a resource-consumption bound. Given the explicit owner decision to preserve Q15 and the absence of a new regression in this delta, I accept the rejection without raising a duplicate finding.

**Disposition:** Close CS3 under the documented owner decision.

### CS4 ΓÇö Trailing comments attached to subsequent definitions

**Resolved. Tested through supplied evidence and independently inspected statically.**

- `crates/vethal-core/src/split/rust.rs:206ΓÇô210` rejects comment attachment when non-whitespace content precedes the comment.
- `crates/vethal-core/src/split/rust.rs:212ΓÇô220` checks adjacency and intervening whitespace.
- `crates/vethal-core/src/split/rust/tests.rs:1042` verifies both trailing line comments and trailing block comments.
- `crates/vethal-core/src/split/rust/tests.rs:1130` additionally verifies preservation of a short constant containing a trailing comment.

The regression tests establish that the following function retains its own starting line.

**Disposition:** Close CS4.

## 3. New findings

**None.** No CS5 or subsequent finding is raised.

| Severity | New findings |
|---|---:|
| Critical | 0 |
| Required | 0 |
| Nit | 0 |
| Optional | 0 |
| FYI | 0 |

## 4. Test integrity and verification

**Tested ΓÇö supplied evidence.** The artifacts under `D:\Projects\orca-workspace\Vethal\proof\26\20261231T191510Z\` report the following results.

| Check | Result | Evidence |
|---|---|---|
| Rust splitter tests | 30 passed, 0 failed | `rust_splitter_tests.log` |
| Canonical fixture comparison | Passed | `fixture_parity.log` |
| Core dependency exclusions | Passed | `core_deps_check.log` |
| Previous mutation proposals | All three killed | `external_mutations.log` |

**Static assessment.** The previous splitter tests were moved into `rust/tests.rs`. Comparing their contents against the previous revision revealed no removed assertion content. Eight additional regression tests cover the revised behavior.

No new skipped tests, weakened assertions, test-only production branches, unfinished implementations or checker suppressions were identified.

The original floor-guard result was clean. A separate updated floor-guard result was not supplied in the re-review brief.

## 5. Security and performance assessment

| Trust boundary | Assets | Re-review assessment |
|---|---|---|
| Repository source entering the splitter | CPU, memory and indexed-content integrity | Q15 resource amplification remains an acknowledged residual risk |
| Tree-sitter nodes and normalized source offsets | UTF-8 integrity and parser reliability | No new unsafe operation identified |
| Shortened containers and source coordinates | Search-result accuracy | CS1 resolved |
| Overlapping fallback windows | Index size and result integrity | CS2 resolved |
| Parser dependencies | Build integrity and architecture isolation | Existing dependency versions are now pinned exactly |

**Static assessment ΓÇö unproven at runtime.**

The delta adds no new network access, credential handling, persistent writes, shell execution or authorization boundaries. Dependency changes constrain the existing parser versions without introducing additional packages in the delta.

The source-line mapping and shared fallback assembly address the previously reported correctness and duplication problems. Independent performance measurements and package provenance verification remain unproven.

## 6. Mutation check

**Status ΓÇö not run (external change).**

### Previous mutations

The orchestrator's `external_mutations.log` records the expected assertion failures.

| Mutation | Detecting test | Recorded result |
|---|---|---|
| M1 ΓÇö Attachment adjacency | `split_file_attaches_docs_and_attributes_with_def_line` | Killed |
| M2 ΓÇö Long-constant threshold | `split_file_long_const_threshold_is_ten_lines_versus_eleven_lines` | Killed |
| M3 ΓÇö Error-gap condition | `split_file_covers_long_syntax_error_gap_with_80_line_windows` | Killed |

### New proposed mutations

Apply each independently against `3455ae49f6a3d359158701389ca140f4cf7f4263`.

| ID | Location | Before | After | Expected detecting test |
|---|---|---|---|---|
| M4 | `crates/vethal-core/src/split/rust.rs:732` | `if part.info.part.is_some() {` | `if part.info.part.is_none() {` | `split_file_maps_oversized_shortened_container_parts_to_source_lines` |
| M5 | `crates/vethal-core/src/split/rust.rs:208` | `if !self.source[line_start..prev.start_byte()].trim().is_empty() {` | `if self.source[line_start..prev.start_byte()].trim().is_empty() {` | `split_file_does_not_attach_trailing_comments_to_the_next_definition` |
| M6 | `crates/vethal-core/src/split/rust.rs:755` | `if child.kind() == "fn" {` | `if child.kind() != "fn" {` | `split_file_uses_fn_line_as_def_line_after_modifiers` |

Detection of M4ΓÇôM6 remains **unproven** until the orchestrator executes them.

## 7. Declined to judge

- `crates/vethal-core/src/split/rust.rs:450` ΓÇö Whether qualified or generic trait paths require further normalization under the naming specification. Owner ΓÇö Spec (SP).
- `crates/vethal-core/src/split/rust.rs:375` ΓÇö Re-parsing Rust declarations inside macro invocations remains outside issue #26 and is deferred to issue #29.
- `crates/vethal-core/src/split/mod.rs:73` ΓÇö Non-Rust structural splitting remains outside issue #26.
- `crates/vethal-core/src/split/rust.rs:59` ΓÇö File walking, persistent index writes and downstream SQLite behavior remain outside issue #26.

## 8. Final verdict

**Approve.**

Three previous findings are resolved, one rejection is accepted against independently verified canonical requirements, and no new Correctness and Security findings remain open. The external-review restriction was respected throughout.
