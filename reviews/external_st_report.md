ST1 [Optional][regression] crates/vethal-core/src/split/rust.rs:325: Possible Duplicated Code under smells.md. Macro bodies repeat the root traversal and error-recovery dispatch at lines 942ΓÇô947. Why: Future traversal changes must remain consistent across two entry points. Fix: Extract a shared `visit_root(root, macro_depth)` method.

ST2 [Optional][regression] crates/vethal-core/src/split/rust.rs:368: Possible Duplicated Code under smells.md. Rust parser initialization repeats lines 930ΓÇô933. Why: Grammar configuration can drift between file and macro parsing. Fix: Extract a shared Rust parser constructor.

ST3 [Optional][regression] crates/vethal-core/src/split/rust/tests/macros.rs:121: Possible Duplicated Code under smells.md. Three depth-limit cases repeat nested macro source construction. Why: Maintaining the fixture shape requires three edits. Fix: Extract a `nested_macro_source(depth, function_name)` helper.

**Declined to judge**

None.

Verification status: Unproven at runtime. External change reviewed by static inspection only.

Verdict: Approve
