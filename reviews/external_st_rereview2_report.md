ST7 [Optional][regression] crates/vethal-core/src/split/rust/macros.rs:51: Possible Middle Man under smells.md. `collect_macro_members` only delegates to `collect_macro_scope` with `true`. Why: Its single caller adds an unnecessary layer to recursive traversal. Fix: Call `collect_macro_scope` directly at line 82.

**Previous findings**

- ST4 resolved. The extraction reduces `rust.rs` to 928 lines.
- ST5 resolved. `collect_macro_scope` consolidates recursive traversal.
- ST6 remains optional. The delta adds two more identical `Row` projections at lines 335 and 362, bringing the total to six.

No new blocking standards violations, ADR conflicts, glossary drift, or dead code identified.

Verification status: Unproven at runtime. External delta reviewed by static inspection only.

**Declined to judge**

None.

Verdict: Approve
