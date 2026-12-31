# Correctness and Security review ΓÇö Issue #26

**Verdict ΓÇö Request changes**

Four required findings. The most significant risks are incorrect source locations for oversized shortened containers, duplicated fallback pieces, and quadratic memory consumption on compact Rust input.

## Review scope

| Item | Result |
|---|---|
| Axis | Correctness and Security (CS) |
| Base | `3351316f77123c8d6079e319086db7c95147b8a0` |
| Head | `c307f2400bce437bf2dd231b2d43638f00c4f967` |
| Head verification | Passed |
| External change | Yes |
| Review method | Read-only static review in multiple passes |
| Floor guard | Clean, no findings to adjudicate |
| Mutation check | not run (external change) |

Reviewed the pinned diff, commit history, issue #26, tests, implementation, relevant callers, shared splitting helpers, dependency changes and supplied verification evidence.

## Findings

All four findings are supported by static inspection. Runtime reproduction remains **unproven** because the external-review brief prohibits executing the change.

CS1 [Required][regression] crates/vethal-core/src/split/rust.rs:635: Oversized shortened containers lose their original source-line coordinates because `container_code` removes method-body newlines before `split_oversize` calculates part offsets. Why: A container with a 100-line first method and enough subsequent signatures to trigger splitting can report later parts approximately 99 lines before their actual source locations, directing search consumers to unrelated code. Fix: Preserve a mapping from shortened lines to original source lines and translate each resulting part's bounds through it, with a regression test covering a large shortened container.

CS2 [Required][regression] crates/vethal-core/src/split/rust.rs:730: Rust syntax-error windows bypass the overlapping-window deduplication and part-renumbering logic in `split_file`. Why: A 20,000-byte line in the overlap between two error windows is split independently in both windows, producing six chunks for that line instead of three and duplicating indexed content. Fix: Share the existing window deduplication and renumbering implementation between ordinary fallback, Rust error gaps and parser-failure fallback, and add a Rust recovery test with an oversized overlap line.

CS3 [Required][regression] crates/vethal-core/src/split/rust.rs:264: Every named item copies its complete physical lines instead of respecting its syntax-node byte boundaries, with the same behavior in method emission at line 290. Why: `fn a() {} fn b() {}` indexes both functions under each symbol, and N declarations on one line cause quadratic copying and tokenization because every declaration retains the entire line before oversize splitting. Fix: Extract code using node byte boundaries while preserving applicable indentation and attached trivia, and test multiple same-line declarations plus a large compact input.

CS4 [Required][regression] crates/vethal-core/src/split/rust.rs:175: Trivia attachment accepts a trailing comment belonging to the preceding declaration as leading trivia for the next declaration. Why: For `fn a() {} // explains a` followed immediately by `fn b() {}`, the second piece starts on line 1 and includes the first function because adjacency is checked without checking the code preceding the comment. Fix: Require an attachable leading comment to have only whitespace before its opening delimiter on that line, and test trailing line and block comments between consecutive declarations.

## Test review

**Tested ΓÇö supplied evidence.** `20261231T190213Z/rust_splitter_tests.log` records 22 passing Rust splitter tests. `fixture_parity.log` records successful fixture comparisons, and `core_deps_check.log` records the absence of prohibited dependencies. These results were supplied by the author and were not independently rerun.

| Area | Assessment |
|---|---|
| Free functions and typed methods | Exact metadata and content assertions |
| Trait implementations and shortened containers | Covered for ordinary-sized containers |
| Documentation and attributes | Covered for leading comments and attributes |
| Syntax-error recovery | Covered for short and overlapping 80-line windows |
| Oversized functions | Line and byte splitting covered |
| Deep nesting | Iterative traversal exercised at depth 5,000 |
| Oversized shortened containers | Missing original-coordinate regression coverage |
| Oversized error-window overlap | Missing Rust-specific deduplication coverage |
| Same-line declarations | Missing content isolation and resource-growth coverage |
| Trailing comments | Missing attachment-boundary coverage |

**Static assessment ΓÇö unproven at runtime.** The changed normalization expectations reflect the new structural splitting behavior and retain exact content assertions. The renamed fallback test continues to exercise error windows. I found no additional assertion weakening, skipped tests, test-specific production branches, suppression changes or verification shortcuts in the pinned diff.

## Security and performance

### Trust boundaries and assets

| Boundary | Assets and risks |
|---|---|
| Repository source supplied to `split_file` | Local source confidentiality, indexed-content integrity, CPU and memory availability |
| Normalized UTF-8 passed to Tree-sitter | Parser reliability, byte-range validity and malformed-input handling |
| Syntax-tree output converted to pieces | Symbol identity, source coordinates, search-result accuracy and index size |
| New parser dependencies | Local build integrity and dependency supply chain |

**Static assessment ΓÇö unproven at runtime.**

- **Input and availability.** CS3 identifies an input-dependent quadratic allocation and processing path. The iterative traversal addresses recursive stack growth but does not bound this amplification.
- **Data integrity.** CS1, CS2 and CS4 identify incorrect coordinates, duplicate indexed data and cross-declaration content.
- **Secrets and data handling.** No new network calls, credential access, logging of source content, shell execution or persistent writes were identified in the reviewed change.
- **Error handling.** The splitter provides fallback paths for parser failure and syntax errors. CS2 affects their consistency with the existing windowing behavior.
- **Dependencies.** The manifest and lockfile introduce `tree-sitter` 0.27.3, `tree-sitter-rust` 0.24.2 and their transitive dependencies. The supplied dependency evidence supports the architecture invariant. Independent package provenance, licensing and vulnerability verification remain unproven.

No additional security finding is raised for authentication, authorization, destructive filesystem operations or LLM execution because the reviewed change introduces none of those paths.

## Mutation check

**Status ΓÇö not run (external change)**

The following three mutations are proposed for the orchestrator. Apply each independently against the pinned head.

| ID | Location | Before | After | Expected detecting test |
|---|---|---|---|---|
| M1 | `crates/vethal-core/src/split/rust.rs:175` | `prev_end + 1 != current_start` | `prev_end + 1 == current_start` | `split_file_attaches_docs_and_attributes_with_def_line` |
| M2 | `crates/vethal-core/src/split/rust.rs:304` | `node_end.saturating_sub(node_start) < LONG_CONST_LINES` | `node_end.saturating_sub(node_start) <= LONG_CONST_LINES` | `split_file_long_const_threshold_is_ten_lines_versus_eleven_lines` |
| M3 | `crates/vethal-core/src/split/rust.rs:503` | `!self.error_lines[line] \|\| self.covered_lines[line]` | `!self.error_lines[line] && self.covered_lines[line]` | `split_file_covers_long_syntax_error_gap_with_80_line_windows` |

Expected mutation detection is **unproven** until executed.

## Verdict

**Request changes.** Resolve CS1ΓÇôCS4 and add regression tests for each. The supplied passing tests establish useful coverage of the intended structural splitting behavior, but they do not exercise these failure cases.

## Declined to judge

- `crates/vethal-core/src/split/rust.rs:374` ΓÇö Whether qualified or generic trait paths must be reduced to a bare `trait_name` under issue #26's naming rules. Owner ΓÇö Spec (SP).
- `crates/vethal-core/src/split/rust.rs:328` ΓÇö Re-parsing Rust declarations inside macro invocations is explicitly outside issue #26 and deferred to issue #29.
- `crates/vethal-core/src/split/mod.rs:73` ΓÇö Non-Rust structural splitting is outside issue #26.
- `crates/vethal-core/src/split/rust.rs:56` ΓÇö File walking, persistent index writes and downstream SQLite behavior are outside issue #26.
