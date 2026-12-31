# Spec review ΓÇö Issue #26

**Verdict: Request changes**

**Pinned revision:** `c307f2400bce437bf2dd231b2d43638f00c4f967`  
**Base revision:** `3351316f77123c8d6079e319086db7c95147b8a0`  
**Review method:** Read-only static review in multiple passes. The external change was never built, installed, or executed.

## Findings

SP1 [Required][regression] crates/vethal-core/src/split/rust.rs:175: The attachment check rejects attributes sharing a line with the following definition or another attribute. Why: With `/// Builds a value.` followed by `#[inline] pub fn build() {}`, the attribute ends on the definition line, so traversal stops before reaching the doc comment. The function loses its documentation and receives the wrong `start_line`. Fix: Accept same-line and immediately preceding trivia when the intervening source contains only whitespace, while excluding trailing comments belonging to an earlier definition. Spec: "Attach contiguous leading doc comments (`///`, `/** */`) and attributes (`#[...]`) into `start_line..=end_line` while setting `def_line` to the definition line itself."

SP2 [Required][regression] crates/vethal-core/src/split/rust.rs:294: Method `def_line` uses the start of the entire function node, including visibility and modifiers. Why: A valid declaration with `pub async` on one line and `fn run()` on the next reports the modifier line, violating AC1 and propagating the incorrect location into every oversized part. Free functions have the same problem at line 268. Fix: Obtain the definition line from the function's `fn` token while retaining the full declaration and attached trivia in the piece. Spec: "`def_line` pointing to the `fn` line while `start_line` includes the attached docs/attributes."

SP3 [Required][regression] crates/vethal-core/src/split/rust.rs:651: The fallback type-name extractor splits on the last `::` before removing generic arguments. Why: For `impl Trait for &crate::Wrapper<other::Item>`, the reference type reaches this fallback and produces `Item>::method` instead of `Wrapper::method`. Both the impl symbol and method symbol identify the wrong type. Fix: Traverse reference and other wrapper type nodes structurally before extracting the outer type identifier, excluding paths inside generic arguments. Spec: "Normalize `symbol_name` to `Type::member` without module or crate prefixes; populate `symbol_tail` and `trait_name` (when inside `impl Trait for Type`)."

SP4 [Required][regression] crates/vethal-core/src/split/rust.rs:635: Rust fallback windows bypass the existing removal and renumbering of overlapping oversized parts. Why: An error gap spanning 100 lines with a 20,000-byte line at relative line 70 places that line in both windows. Each window independently emits three byte parts for it, indexing the same source twice. The non-Rust path already handles this case, and its existing test at `mod.rs:256` establishes the expected behavior. Fix: Share the existing window-part deduplication and renumbering logic between ordinary fallback, Rust error gaps, and complete Rust parse failure, keeping structural pieces separate. Spec: "On `tree-sitter` syntax errors (`has_error()` / `ERROR` nodes), retain every named item the parser recovers and cover unparsed/gap line ranges with `window::split_windows` (80 lines, 15 overlap)." The ticket omits duplicate handling, but the public `split_file` contract explicitly promises it.

SP5 [Required][regression] crates/vethal-core/src/split/rust.rs:583: A line containing both a short constant and a trailing comment is classified as entirely comment text. Why: `const LIMIT: usize = 10; // Maximum size` is too short for `emit_long_const`, then `collect_comment_lines` marks its line as a comment. The standalone-comment threshold subsequently discards the entire declaration, leaving searchable Rust code unindexed. Fix: Distinguish comment-only lines from lines containing substantive source outside comment spans before applying the standalone-comment threshold. Spec: "Extract functions, impl methods, trait methods, structs, enums, traits, type aliases, consts/statics, and module items per fixture rules." Canonical Q6: "Merge adjacent leftover lines into one chunk, but give a top-level constant or static over 10 lines its own block, with its name as the symbol."

## Acceptance criteria and proof evidence

| Criterion | Assessment | Evidence |
|---|---|---|
| AC1 ΓÇö Structural extraction and metadata | **Partial** | Recorded happy-path tests pass. SP1ΓÇôSP3 identify additional valid Rust inputs that violate the required metadata behavior. |
| AC2 ΓÇö Syntax-error recovery | **Partial** | Recorded recovery tests and `broken.rs` pass. SP4 identifies an overlapping oversized-window regression. |
| AC3 ΓÇö Oversized functions | **Tested ΓÇö pass** | `rust_splitter_tests.log` records successful line-limit, byte-limit, and metadata-preservation tests. `fixture_parity.log` records 7/7 matching `long_function.rs` pieces. |
| AC4 ΓÇö Dependency isolation | **Tested ΓÇö pass** | `cargo_tree_vethal_core.log` and `core_deps_check.log` show no prohibited dependencies. |
| Formatting | **Tested ΓÇö pass** | `fmt_check.log` records exit code 0. |
| Clippy | **Reported pass** | `clippy.log` records successful completion. The exact invocation is recorded in `evidence.md`. |
| Workspace tests | **Tested ΓÇö pass** | `cargo_test.log` records 189 passing tests, including 81 core tests, with zero failures. |
| Canonical Rust fixtures | **Tested ΓÇö pass for compared fields** | `fixture_parity.log` records 50/50 in-scope pieces across 11 files. The comparison script excludes the deferred macro invocation bodies. |

The current evidence identifies the correct pinned revision. The earlier runs are clearly marked superseded. I found no stale revision or unapproved skipped acceptance criterion.

The five findings are **unproven at runtime** and supported by static inspection of the pinned implementation and its callers. The recorded passing tests establish the scenarios they exercise.

## Spec issues

None requiring a separate FYI. The canonical fixture answers resolve the apparent ambiguities around trait signatures, qualified trait names, short constants, module delimiters, and nested functions.

## Declined to judge

- `crates/vethal-core/src/split/rust.rs:328` ΓÇö Re-parsing Rust definitions inside macro invocations is explicitly outside issue #26 and deferred to issue #29.
- `crates/vethal-core/src/split/mod.rs:75` ΓÇö Structural splitting of non-Rust languages is explicitly outside this ticket.
- `crates/vethal-core/src/split/rust.rs:133` ΓÇö Performance and resource consumption of repeated syntax-tree traversals belong to Security.
- `crates/vethal-core/src/split/rust.rs:735` ΓÇö Additional regression-test coverage for the reported input combinations belongs to Correctness.
