## Correctness and Security (CS) ΓÇö Re-review

**Scope:** `4520adc..a000872`, static inspection only. Floor guard clean. Runtime behavior remains unproven.

**Trust boundaries:** Repository-controlled Rust source enters macro parsing and container reconstruction.

**Assets:** Indexed source, symbol accuracy, memory and CPU availability.

### Previous findings

- **CS1 ΓÇö Partially resolved.** Both original regression cases are covered. A remaining delimiter classification defect is reported as CS3.
- **CS2 ΓÇö Accepted as pre-existing, non-blocking.** Q15 requires whole-line duplication, and the base revision already implements and tests that behavior. The allocation risk remains, but imposing a cap requires a separate design decision.

### Findings

CS3 [Required][regression] crates/vethal-core/src/split/rust.rs:1093: `trimmed.starts_with("/*")` classifies an entire suffix as a comment even when executable or declarative code follows the closing `*/`. Why: In `m! { /* note */ const FLAG: bool = true;` followed by a named function on the next line, the opening line is suppressed and the short constant disappears from the index. Fix: Verify that the entire suffix consists of comments, whitespace and permitted delimiters, and add opening- and closing-brace regression cases with code following a block comment.

### Mutation check

**not run (external change)**

Previous orchestrator results confirmed from the supplied log. M1 and M3 were killed. M2 survived and is equivalent for balanced token trees.

Proposed delta mutations:

- `crates/vethal-core/src/split/rust.rs:397` ΓÇö `delimiter_tail_is_only_delimiters(open_suffix)` ΓåÆ `!delimiter_tail_is_only_delimiters(open_suffix)`
- `crates/vethal-core/src/split/rust.rs:409` ΓÇö `delimiter_tail_is_only_delimiters(close_suffix)` ΓåÆ `!delimiter_tail_is_only_delimiters(close_suffix)`
- `crates/vethal-core/src/split/rust.rs:696` ΓÇö `child.kind() == "macro_invocation"` ΓåÆ `child.kind() != "macro_invocation"`

### Declined to judge

None.

**Verdict: Request changes**
