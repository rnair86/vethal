# Correctness and Security re-review ΓÇö Round 4, Issue #26

**Verdict ΓÇö Approve**

CS8 is resolved. The correction preserves legitimate leading documentation and attributes while retaining the CS7 performance improvement. No new Correctness and Security findings were identified.

## 1. Review scope

| Item | Result |
|---|---|
| Axis | Correctness and Security (CS) |
| Original base | `3351316f77123c8d6079e319086db7c95147b8a0` |
| Previous review | `71637cc24891c03de4db847b353c959581265509` |
| Re-review head | `eb8678e4f9a511f4eeba76cb1a73775f0abe47d3` |
| Head verification | Passed |
| External change | Yes |
| Review method | Read-only static inspection |
| Next finding ID | CS9 |
| Mutation check | not run (external change) |

Reviewed the complete delta, pinned implementation, callers, attachment guards, regression tests and updated verification artifacts.

## 2. Previous finding ΓÇö CS8

**Resolved. Static inspection and supplied regression evidence support closure.**

The previous implementation cleared all collected trivia when the earliest comment followed code on its physical line.

The revised implementation at `crates/vethal-core/src/split/rust.rs:241ΓÇô249` removes collected comments only while both conditions hold:

- The collected node is a line or block comment.
- Its starting row matches the invalid trailing comment's starting row.

Removal stops when either condition fails. The remaining documentation and attributes retain their original attachment order after reversal.

### Regression coverage

The new test at `crates/vethal-core/src/split/rust/tests.rs:1078ΓÇô1109` covers both trailing-comment forms:

```rust
fn a() {} // explains a
/// Builds a value.
#[inline]
pub fn build() -> u32 {
    1
}
```

```rust
fn a() {} /* explains a */
/// Builds a value.
#[inline]
pub fn build() -> u32 {
    1
}
```

The test asserts the exact piece metadata and source content.

| Symbol | Start line | End line | Definition line |
|---|---:|---:|---:|
| `a` | 1 | 1 | 1 |
| `build` | 2 | 6 | 4 |

It also verifies that the `build` piece contains its documentation, attribute and complete function body.

**Tested ΓÇö supplied evidence.** `rust_splitter_tests.log` records that the new regression test passed.

**Disposition:** Close CS8.

## 3. CS7 performance preservation

**Remains resolved.**

Static inspection of `crates/vethal-core/src/split/rust.rs:191ΓÇô253` confirms that:

- The implementation retains one backward sibling collection traversal.
- The earliest comment's source prefix is validated once.
- The additional removal loop operates on the already collected vector.
- Each removal reduces the vector length.
- No repeated backward sibling traversal was reintroduced.

The existing 1,000-comment regression test remains present and passes according to the supplied evidence.

**Unproven ΓÇö measured runtime complexity.** No independent benchmark was executed. Static inspection confirms that the specific quadratic traversal reported in CS7 remains eliminated.

## 4. New findings

**None.** No CS9 or subsequent finding is raised.

| Severity | New findings |
|---|---:|
| Critical | 0 |
| Required | 0 |
| Nit | 0 |
| Optional | 0 |
| FYI | 0 |

## 5. Test integrity and verification

**Tested ΓÇö supplied evidence.** The artifacts under `D:\Projects\orca-workspace\Vethal\proof\26\20261231T193046Z\` report the following results.

| Check | Recorded result | Evidence |
|---|---|---|
| Rust splitter tests | 33 passed, 0 failed | `rust_splitter_tests.log` |
| CS8 mixed trailing-comment and documentation regression | Passed | `rust_splitter_tests.log` |
| CS7 long same-line comment sequence | Passed | `rust_splitter_tests.log` |
| Existing trailing-comment rejection | Passed | `rust_splitter_tests.log` |
| Same-line attribute and documentation attachment | Passed | `rust_splitter_tests.log` |
| Canonical fixture comparison | Passed | `fixture_parity.log` |
| Mutations M1ΓÇôM11 | All killed | `mutations_final.log` |

**Static assessment.** The delta adds one behavioral regression test with exact metadata and source-content assertions. No existing tests or assertions were removed or weakened.

No new suppression, skipped test, unfinished implementation, test-specific production branch or checker bypass was identified.

The original floor-guard result was clean. No separate round-four floor-guard result was supplied.

## 6. Security and performance assessment

| Trust boundary | Asset | Assessment |
|---|---|---|
| Repository-controlled comment sequences | Indexing CPU and availability | CS7 correction preserved |
| Tree-sitter sibling relationships | Splitter reliability | Existing collection traversal retained |
| Source offsets and attached trivia | Indexed-content integrity | CS8 resolved |
| Source byte ranges | UTF-8 slicing safety | No new slicing operation introduced |

**Static assessment ΓÇö unproven at runtime.**

The delta introduces no new dependencies, network access, credential handling, persistent writes or command execution.

The removal loop is bounded by the collected trivia vector. It introduces no additional sibling-chain rescans or unbounded allocation path.

No new security or performance finding was identified.

## 7. Mutation check

**Status ΓÇö not run (external change).**

### Previous mutation results

The supplied `mutations_final.log` records all eleven mutation checks failing through assertions on the pinned revision.

| Mutation | Target | Recorded result |
|---|---|---|
| M1 | Attachment adjacency | Killed |
| M2 | Long-constant threshold | Killed |
| M3 | Error-gap condition | Killed |
| M4 | Container line mapping | Killed |
| M5 | Comment-leading guard | Killed |
| M6 | Function definition line | Killed |
| M7 | Attribute trivia recognition | Killed |
| M8 | Earliest-trivia validation | Killed |
| M9 | Earliest versus latest collected trivia | Killed |
| M10 | Trailing-comment removal condition | Killed |
| M11 | Same-line adjacency | Killed |

M9 was detected by `split_file_keeps_leading_docs_after_a_previous_definitions_trailing_comment`, confirming that the newly added regression test detects the recorded mutation.

### New proposed mutations

Apply independently against `eb8678e4f9a511f4eeba76cb1a73775f0abe47d3`.

| ID | Location | Before | After | Expected detecting test |
|---|---|---|---|---|
| M12 | `crates/vethal-core/src/split/rust.rs:243` | `last.start_position().row == start_row` | `last.start_position().row >= start_row` | `split_file_keeps_leading_docs_after_a_previous_definitions_trailing_comment` |
| M13 | `crates/vethal-core/src/split/rust.rs:242` | `matches!(last.kind(), "line_comment" \| "block_comment")` | `matches!(last.kind(), "line_comment")` | `split_file_does_not_attach_trailing_comments_to_the_next_definition` |

Detection of M12 and M13 remains **unproven** until executed by the orchestrator.

## 8. Declined to judge

None newly identified in the reviewed delta. Previously documented scope exclusions remain unchanged.

## 9. Final verdict

**Approve.**

CS8 is resolved, the CS7 performance correction remains intact, and no new Correctness and Security findings remain open. All previous finding dispositions stand.

The external-review restriction was respected throughout. No product code was built, executed or modified during this re-review.
