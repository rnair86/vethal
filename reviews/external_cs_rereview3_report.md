# Correctness and Security re-review ΓÇö Round 3, Issue #26

**Verdict ΓÇö Request changes**

CS7 is resolved. The replacement implementation introduces one new correctness regression when a trailing comment precedes legitimate documentation for the next definition.

## 1. Review scope

| Item | Result |
|---|---|
| Axis | Correctness and Security (CS) |
| Original base | `3351316f77123c8d6079e319086db7c95147b8a0` |
| Previous review | `aeee017518d6b6027af723ed65e63c72dc7611ee` |
| Re-review head | `71637cc24891c03de4db847b353c959581265509` |
| Head verification | Passed |
| External change | Yes |
| Review method | Read-only static inspection |
| First new finding ID | CS8 |
| Mutation check | not run (external change) |

Reviewed the complete delta, pinned implementation, attachment callers and guards, regression tests and updated verification artifacts.

## 2. Previous finding ΓÇö CS7

**Resolved. Static inspection and supplied regression evidence support closure.**

The implementation removes `only_trivia_before` and its repeated backward traversal.

- `crates/vethal-core/src/split/rust.rs:194ΓÇô231` collects contiguous trivia through one backward traversal.
- `crates/vethal-core/src/split/rust.rs:232ΓÇô243` validates the earliest collected comment's prefix once.
- `crates/vethal-core/src/split/rust/tests.rs:1063` exercises 1,000 consecutive same-line block comments.

The regression test checks the exact attached source, symbol name, source range, definition line and absence of unnecessary part splitting.

**Tested ΓÇö supplied evidence.** `rust_splitter_tests.log` records that the new regression test passed.

**Unproven ΓÇö measured complexity.** The regression test verifies functional behavior on a long sequence. It does not measure asymptotic runtime. Static inspection confirms removal of the specific repeated traversal identified in CS7.

**Disposition:** Close CS7.

## 3. New findings

CS8 [Required][regression] crates/vethal-core/src/split/rust.rs:241: `attached.clear()` discards every collected leading comment and attribute when the earliest collected comment follows code on its physical line. Why: A trailing comment on one definition followed immediately by legitimate documentation and attributes for the next definition causes the latter to lose its attached source and receive an incorrect `start_line`. Fix: Discard only the invalid trailing-comment portion of the collected sequence while preserving valid subsequent documentation and attributes, retain single-pass traversal, and add regression tests combining trailing line and block comments with following documentation.

### CS8 supporting evidence

**Static inspection ΓÇö runtime reproduction unproven.**

Consider the following valid Rust source.

```rust
fn a() {} // explains a
/// Builds a value.
#[inline]
pub fn build() {}
```

The current traversal collects the attribute, the documentation comment and the trailing comment belonging to `a`.

The earliest collected comment has a non-whitespace prefix, so line 241 clears the entire collection. The previously valid documentation and attribute are discarded along with the trailing comment.

| Field for `build` | Expected | Statically predicted |
|---|---:|---:|
| `start_line` | 2 | 4 |
| `end_line` | 4 | 4 |
| `def_line` | 4 | 4 |
| Attached documentation | Yes | No |
| Attached attribute | Yes | No |

The affected call path is:

- `rust.rs:284` dispatches named items with attachment enabled.
- `rust.rs:312` obtains the starting line through `start_line_for`.
- `rust.rs:251ΓÇô254` falls back to the definition's starting line when the attachment collection is empty.
- `rust.rs:241` unconditionally clears the collection after detecting the invalid earliest prefix.

The previous implementation stopped traversal when it encountered the trailing comment, preserving previously collected valid trivia. The new implementation changes that behavior.

The existing test at `rust/tests.rs:1078` covers a trailing comment immediately followed by a bare definition. It does not cover intervening valid documentation or attributes.

## 4. Test integrity and verification

**Tested ΓÇö supplied evidence.** The artifacts under `D:\Projects\orca-workspace\Vethal\proof\26\20261231T192512Z\` report the following results.

| Check | Recorded result | Evidence |
|---|---|---|
| Rust splitter tests | 32 passed, 0 failed | `rust_splitter_tests.log` |
| Long same-line comment sequence | Passed | `rust_splitter_tests.log` |
| Same-line attribute and documentation | Passed | `rust_splitter_tests.log` |
| Trailing-comment rejection | Passed | `rust_splitter_tests.log` |
| Canonical fixture comparison | Passed | `fixture_parity.log` |
| Mutations M1ΓÇôM8 | All killed | `mutations_final.log` |

**Static assessment.** The delta adds one behavioral regression test. No existing assertions were removed or weakened. No new suppressions, skipped tests, unfinished implementations, test-specific production branches or checker bypasses were identified.

The original floor guard was clean. No separate round-three floor-guard result was supplied.

## 5. Security and performance assessment

| Trust boundary | Asset | Assessment |
|---|---|---|
| Repository-controlled comment sequences | Indexing CPU and availability | CS7's repeated traversal removed |
| Tree-sitter sibling relationships | Splitter reliability | Single backward collection pass |
| Source offsets and attached trivia | Indexed-content integrity | CS8 identified |
| Source byte ranges | UTF-8 slicing safety | No additional unsafe slicing defect identified |

**Static assessment ΓÇö unproven at runtime.**

The delta introduces no new dependencies, network access, credential handling, persistent writes or command execution.

The performance correction removes the redundant sibling traversal. No new security or resource-amplification finding was identified in this delta.

## 6. Mutation check

**Status ΓÇö not run (external change).**

### Previous mutation results

The supplied `mutations_final.log` records failures in the expected tests for all eight mutation checks.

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

The mutation evidence establishes detection of the recorded changes. It does not establish coverage of CS8's mixed trailing-comment and leading-documentation sequence.

### New proposed mutations

Apply each independently against `71637cc24891c03de4db847b353c959581265509`.

| ID | Location | Before | After | Expected detecting test |
|---|---|---|---|---|
| M9 | `crates/vethal-core/src/split/rust.rs:232` | `attached.last()` | `attached.first()` | `split_file_attaches_block_doc_after_same_line_attribute` |
| M10 | `crates/vethal-core/src/split/rust.rs:241` | `attached.clear();` | `attached.truncate(attached.len());` | `split_file_does_not_attach_trailing_comments_to_the_next_definition` |
| M11 | `crates/vethal-core/src/split/rust.rs:209` | `next_start < prev_end` | `next_start <= prev_end` | `split_file_attaches_block_doc_after_same_line_attribute` |

Detection of M9ΓÇôM11 remains **unproven** until executed by the orchestrator.

## 7. Declined to judge

None newly identified in the reviewed delta. Previously documented scope exclusions remain unchanged.

## 8. Final verdict

**Request changes.**

| Severity | New findings |
|---|---:|
| Critical | 0 |
| Required | 1 |
| Nit | 0 |
| Optional | 0 |
| FYI | 0 |

CS7 is resolved. CS8 requires correction before approval. Preserve the single-pass performance improvement while retaining valid leading documentation and attributes encountered after a preceding definition's trailing comment.
