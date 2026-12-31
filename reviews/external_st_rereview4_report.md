ST9 [Optional][regression] crates/vethal-core/src/split/rust/tests/macros.rs:446: Possible Duplicated Code under smells.md. The long-comment and nested-comment cases repeat function-presence checks, anonymous-piece assertions, and diagnostic formatting. Why: Two assertion blocks must stay synchronized. Fix: Extract a shared assertion helper accepting the output and expected code fragment.

ST6 and ST8 remain optional. No new blocking standards violations, ADR conflicts, glossary drift, or dead code identified.

Verification status: Unproven at runtime. Static inspection confirmed the delta changes only tests.

**Declined to judge**

None.

Verdict: Approve
