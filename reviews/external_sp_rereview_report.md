SP1 resolved. The pinned implementation preserves member qualification, trait context, attached documentation, shortened containers, and the shared recursion budget. The updated proof records passing regression and fixture tests at `a000872`.

No new Spec findings.

**Declined to judge**

crates/vethal-core/src/split/rust.rs:1093: A block comment followed by code on a macro delimiter line can still cause that code to be discarded because `starts_with("/*")` accepts the entire suffix. Owner: Correctness (CS).

Verdict: Approve
