ST4 [Required][regression] crates/vethal-core/src/split/rust.rs:362: Possible Divergent Change under smells.mdΓÇÖs file-size rule. The delta grows the splitter from 959 to 1,149 lines without splitting it. Why: Macro parsing, delimiter classification, and recursive member collection now share an already oversized module. Fix: Extract macro-specific traversal and delimiter handling into `rust/macros.rs`.

ST5 [Optional][regression] crates/vethal-core/src/split/rust.rs:687: Possible Duplicated Code under smells.md. `collect_member_macros` and `collect_macro_members` repeat macro eligibility, line-mask collection, and recursive descent at lines 696ΓÇô701 and 721ΓÇô727. Why: Changes to nested macro traversal require maintaining two branches. Fix: Extract a shared helper that processes an eligible member macro.

ST6 [Optional][regression] crates/vethal-core/src/split/rust/tests/macros.rs:228: Possible Duplicated Code under smells.md. The delta adds three copies of the existing five-field `Row` projection. Why: Four identical projections now require coordinated maintenance in this file. Fix: Extract a shared `piece_rows` test helper.

**Declined to judge**

crates/vethal-core/src/split/rust.rs:1091: `trimmed.starts_with("/*")` accepts a closed block comment followed by executable code, potentially suppressing that code as a delimiter line. Owner: Correctness (CS).

Verification status: Unproven at runtime. External delta reviewed by static inspection only.

Verdict: Request changes
