# Correctness and Security re-review ΓÇö Round 2, Issue #26

**Verdict ΓÇö Request changes**

The same-line attribute and documentation fix addresses the reported attachment issue. One new performance regression requires correction before approval.

## 1. Review scope

| Item | Result |
|---|---|
| Axis | Correctness and Security (CS) |
| Original base | `3351316f77123c8d6079e319086db7c95147b8a0` |
| Previous review | `3455ae49f6a3d359158701389ca140f4cf7f4263` |
| Re-review head | `aeee017518d6b6027af723ed65e63c72dc7611ee` |
| Head verification | Passed |
| External change | Yes |
| Review method | Read-only static inspection |
| First new finding ID | CS7 |
| Mutation check | not run (external change) |

Reviewed the complete delta, pinned implementation, callers, attachment guards, regression tests and updated verification artifacts.

## 2. New findings

CS7 [Required][regression] crates/vethal-core/src/split/rust.rs:243: `attached_trivia` invokes `only_trivia_before` separately for each same-line comment, repeatedly traversing the preceding sibling chain. Why: A valid Rust file containing N consecutive same-line block comments before one function causes quadratic sibling traversal, with 10,000 comments requiring approximately 50 million preceding-comment inspections despite producing a single structural definition, allowing compact repository input to consume disproportionate indexing CPU. Fix: Validate each contiguous same-line trivia sequence once or cache its validated prefix boundary during attachment, preserve the trailing-code and inner-documentation guards, and add a regression test covering a long same-line comment sequence.

**Evidence ΓÇö static inspection. Runtime impact unproven.**

The relevant call path is:

- `rust.rs:341` calls `start_line_for` for named items.
- `rust.rs:280` calls `attached_trivia`.
- `rust.rs:228` walks preceding named siblings.
- `rust.rs:243` invokes `only_trivia_before` for comments with nonempty prefixes.
- `rust.rs:193ΓÇô220` walks the preceding sibling chain again.

For example, consider this valid Rust input with the comment sequence extended to N entries.

```rust
/* a */ /* b */ /* c */ /* d */
pub fn build() {}
```

Each successive backward attachment check revisits the earlier comments. The resulting number of preceding-comment inspections grows approximately as `N ├ù (N ΓêÆ 1) / 2`.

This finding is independent of CS3's accepted whole-line output requirement. Q15 permits the required output to be produced with a single validation pass over the comment sequence.

## 3. Previous findings and attachment fix

| Finding | Re-review disposition |
|---|---|
| CS1 ΓÇö Shortened-container coordinates | Remains resolved |
| CS2 ΓÇö Overlapping fallback deduplication | Remains resolved |
| CS3 ΓÇö Whole-line extraction | Previous rejection remains accepted |
| CS4 ΓÇö Trailing-comment attachment | Remains resolved for the covered cases |

### Same-line attribute followed by block documentation

**Tested through supplied evidence and independently inspected statically.**

The new helper at `crates/vethal-core/src/split/rust.rs:191ΓÇô223` permits preceding attributes and comments while rejecting intervening code and inner documentation.

The new test at `crates/vethal-core/src/split/rust/tests.rs:1042` verifies:

- One emitted piece.
- Symbol name `build`.
- Original start and end lines.
- Definition line 2.
- Exact preservation of the attribute, documentation and function body.

The existing trailing-comment regression test at `rust/tests.rs:1063` continues to cover both line and block comments following a preceding definition.

The attachment correction is supported by the supplied tests. CS7 concerns its computational cost.

## 4. Test integrity and verification

**Tested ΓÇö supplied evidence.** The following results were inspected under `D:\Projects\orca-workspace\Vethal\proof\26\20261231T191957Z\`.

| Check | Recorded result | Evidence |
|---|---|---|
| Rust splitter tests | 31 passed, 0 failed | `rust_splitter_tests.log` |
| New same-line attribute regression | Passed | `rust_splitter_tests.log` |
| Existing trailing-comment regression | Passed | `rust_splitter_tests.log` |
| Canonical fixture comparison | Passed | `fixture_parity.log` |
| Round-two mutations | 3 killed | `external_mutations_round2.log` |

**Static assessment.** The delta adds one behavioral regression test without removing or weakening existing assertions. No new suppression, skipped test, unfinished implementation, test-specific production branch or checker bypass was identified.

The original floor guard was clean. No separate round-two floor-guard result was supplied.

The new test exercises one attribute and one following comment. It does not exercise the repeated traversal identified in CS7.

## 5. Security and performance assessment

| Trust boundary | Asset | Assessment |
|---|---|---|
| Repository-controlled Rust source | Indexing CPU and availability | CS7 identifies quadratic traversal |
| Tree-sitter sibling relationships | Parser and splitter reliability | Existing structural traversal extended |
| Source byte ranges | Source integrity | No additional unsafe slicing defect identified |
| Attached documentation and attributes | Indexed-content accuracy | Updated regression test passes |

**Static assessment ΓÇö unproven at runtime.**

The delta introduces no new dependencies, network access, credential handling, persistent writes or command execution.

The new sibling traversal operates on repository-controlled content. The number of comments in a physical line is unrestricted by the reviewed attachment path, and oversize splitting occurs after attachment processing. Consequently, the existing piece-size limits do not bound this work.

## 6. Mutation check

**Status ΓÇö not run (external change).**

### Previous mutation results

The supplied `external_mutations_round2.log` records assertion failures in all three expected tests.

| Mutation | Detecting test | Recorded result |
|---|---|---|
| M4 ΓÇö Container line mapping | `split_file_maps_oversized_shortened_container_parts_to_source_lines` | Killed |
| M5 ΓÇö Comment-leading guard | `split_file_does_not_attach_trailing_comments_to_the_next_definition` | Killed |
| M6 ΓÇö Function definition line | `split_file_uses_fn_line_as_def_line_after_modifiers` | Killed |

### New proposed mutations

Apply each independently against `aeee017518d6b6027af723ed65e63c72dc7611ee`.

| ID | Location | Before | After | Expected detecting test |
|---|---|---|---|---|
| M7 | `crates/vethal-core/src/split/rust.rs:206` | `"attribute_item" \| "line_comment" \| "block_comment"` | `"line_comment" \| "block_comment"` | `split_file_attaches_block_doc_after_same_line_attribute` |
| M8 | `crates/vethal-core/src/split/rust.rs:243` | `&& !self.only_trivia_before(prev, line_start)` | `&& self.only_trivia_before(prev, line_start)` | `split_file_attaches_block_doc_after_same_line_attribute` and `split_file_does_not_attach_trailing_comments_to_the_next_definition` |

Detection of M7 and M8 remains **unproven** until executed by the orchestrator.

## 7. Declined to judge

None newly identified in the reviewed delta. The previously documented exclusions remain unchanged.

## 8. Final verdict

**Request changes.**

| Severity | New findings |
|---|---:|
| Critical | 0 |
| Required | 1 |
| Nit | 0 |
| Optional | 0 |
| FYI | 0 |

Resolve CS7 by eliminating repeated same-line prefix traversal and adding regression coverage while retaining the newly corrected attachment behavior. All previous CS dispositions remain unchanged.
