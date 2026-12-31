# Standards and Design review ΓÇö Issue #26

**Verdict: Request changes**

Reviewed `3351316f77123c8d6079e319086db7c95147b8a0..c307f2400bce437bf2dd231b2d43638f00c4f967` in multiple passes.

**Evidence status:** Static inspection of the pinned revision. Runtime behavior is independently unproven. No code was installed, built, executed, or modified.

## Findings

ST1 [Required][regression] crates/vethal-core/Cargo.toml:13: The `tree-sitter-rust = "0.24.2"` requirement permits compatible updates despite `private/phase-1/phase-1-plan.md:203` requiring an exact ABI-compatible version pin. Why: The lockfile currently selects 0.24.2, but dependency resolution can subsequently select another grammar version without an explicit manifest change. Fix: Use `tree-sitter-rust = "=0.24.2"`.

ST2 [Required][regression] crates/vethal-core/src/split/rust.rs:102: Possible Duplicated Code under `smells.md`'s canonical-helper rule. `RustSplitter::new` reconstructs the line-start offsets already calculated by `normalize::LineIndex::new` before Rust dispatch. Why: Two implementations now maintain the same normalized-source offset invariant, and container shortening depends on their agreement. Fix: Expose a line-start accessor on `LineIndex` and pass the existing index into the Rust splitter.

ST3 [Required][regression] crates/vethal-core/src/split/rust.rs:735: Possible oversized module under `smells.md`'s file-size boundary. The new file contains 1,754 lines, including 1,020 lines of inline tests. Why: Production parsing, recovery, leftover handling, and a substantial fixture-style test suite occupy a single file well beyond the baseline's approximate 1,000-line boundary. Fix: Move the test module into `split/rust/tests.rs` using `#[cfg(test)] mod tests;`, leaving the 734-line implementation together.

ST4 [Optional][regression] crates/vethal-core/src/split/rust.rs:393: Possible Duplicated Code under `smells.md`. `process_trait` repeats the member collection, container shortening, draft creation, and method emission sequence in `process_impl` at line 367. Why: Changes to Shortened Container construction must stay synchronized across two implementations. Fix: Extract a shared container-emission helper that accepts the resolved name, optional trait name, container kind, and attachment policy.

ST5 [Optional][regression] crates/vethal-core/src/split/rust.rs:145: Possible Duplicated Code under `smells.md`. `collect_error_lines` repeats the complete iterative tree traversal in `collect_comment_lines` at line 133. Why: The two collectors independently maintain the same traversal logic and are always called consecutively at lines 722ΓÇô723. Fix: Combine them into one traversal that marks the two masks independently.

ST6 [Optional][regression] crates/vethal-core/src/split/rust.rs:36: Possible Primitive Obsession under `smells.md`. `PieceDraft::new` takes seven positional arguments, including three adjacent optional metadata values and a string-valued kind. Why: Calls such as those at lines 332 and 604 obscure which metadata is intentionally absent. Fix: Prefer named struct initialization or focused constructors for named Pieces and anonymous blocks.

## Dead code

ST7 [Nit][regression] crates/vethal-core/src/split/rust.rs:175: The `prev_start == 0` condition is unreachable because `node_lines` at line 694 always constructs a one-based start line. Why: The guard suggests that zero is a valid parser result and obscures the actual adjacency rule. Fix: Remove the impossible condition and retain the adjacency check.

ST8 [Nit][regression] crates/vethal-core/src/split/rust.rs:498: The empty-input return in `error_gap_pieces` is unreachable through its only caller because `split_rust` returns immediately for empty input at line 707. Why: The duplicate guard obscures the splitter initialization invariant. Fix: Remove the redundant early return.

ST9 [Nit][regression] crates/vethal-core/src/split/rust.rs:662: The empty-input branch in `compute_banner_lines` is unreachable through `RustSplitter::new` because its caller rejects empty input at line 707. Why: The helper duplicates an invariant already established at the entry point. Fix: Remove the redundant branch or explicitly document an independent empty-input contract for the helper.

## Standards assessment

| Check | Assessment |
|---|---|
| Core dependency isolation | Static inspection passed. The supplied `core_deps_check.log` reports a passing dependency check. |
| Local-only architecture | No cloud calls identified in the changed implementation. |
| Glossary | No new terminology drift identified. |
| ADR-0004, normalized code storage | No direct design conflict identified in the Piece construction path. |
| ADR-0006, versioned recovery | Splitter-version concern referred to Spec below. |
| Fixture evidence | Supplied `fixture_parity.log` reports success for the in-scope fixtures. Independently unproven. |

## Summary

| Severity | Count |
|---|---:|
| Critical | 0 |
| Required | 3 |
| Optional | 3 |
| Nit | 3 |
| **Total** | **9** |

## Declined to judge

- `crates/vethal-sqlite/src/schema.rs:15` ΓÇö `SPLITTER_VERSION` remains `"1"` despite changed splitting rules. `docs/vethal_system_design.md:329` explicitly requires a version bump for any splitting-rule change, and the existing version check at `schema.rs:142` will accept that same version. Owner: Spec (SP).
- `crates/vethal-core/src/split/mod.rs:66` ΓÇö Rust dispatch bypasses the existing overlapping-window deduplication and part-renumbering logic. Both Rust fallback paths at `rust.rs:523` and `rust.rs:715` use window splitting without that shared cleanup. Owner: Correctness (CR).
- `crates/vethal-core/src/split/rust.rs:525` ΓÇö Error-gap processing converts completed window Pieces back into drafts before rebuilding their token metadata in `finish`. Potential redundant processing cost. Owner: Security/performance (SE).
- `crates/vethal-core/src/split/rust.rs:328` ΓÇö Macro invocation bodies remain anonymous blocks without structural re-parsing. Explicitly outside issue #26 and deferred to issue #29 according to `evidence.md`. Owner: Spec (SP).
