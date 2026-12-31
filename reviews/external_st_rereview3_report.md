ST8 [Optional][regression] crates/vethal-core/src/split/rust/macros.rs:150: Possible Duplicated Code under smells.md. Three branches repeat delimiter-tail scanning and inclusive end-line calculation at lines 150, 165, and 177. Why: Changes to span handling require three coordinated edits. Fix: Extract a shared `mark_delimiter_tail` helper that scans and marks the span.

**Previous findings**

- ST7 resolved. Recursive traversal now calls `collect_macro_scope` directly.
- ST6 remains optional. The additional projection at `crates/vethal-core/src/split/rust/tests/macros.rs:414` brings the total to seven.

No new blocking standards violations, ADR conflicts, glossary drift, or dead code identified.

Verification status: Unproven at runtime. External delta reviewed by static inspection only.

**Declined to judge**

None.

Verdict: Approve
