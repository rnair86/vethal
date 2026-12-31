## Correctness and Security (CS)

**Scope:** Pinned diff `fc64720..4520adc`, reviewed in passes by static inspection. Runtime behavior remains unproven. Floor guard clean.

**Trust boundaries:** Repository-controlled Rust source enters the parser and index. Checked-in fixture data enters the test harness. SQLite metadata determines index compatibility.

**Assets:** Indexed source, symbol accuracy, local memory, CPU availability, and index integrity.

### Findings

CS1 [Required][regression] crates/vethal-core/src/split/rust.rs:337: Marking entire delimiter lines as skipped discards unclaimed code sharing either brace line, such as `m! { const FLAG: bool = true;` followed by a named function on the next line. Why: Short constants normally survive through leftover blocks, but this constant disappears from search once the function is recovered. Fix: Suppress only delimiter-only lines and add regression tests for residual code beside both braces.

CS2 [Required][regression] crates/vethal-core/src/split/rust.rs:329: Reparsed macro bodies can produce quadratically large output when many definitions share one physical line. Why: Each recovered definition copies the entire line through `lines_code` at line 403 before oversize splitting, so 10,000 definitions on a 150 KB line can allocate roughly 1.5 GB of draft code alone. Fix: Bound aggregate draft allocation or extract individual byte spans for shared-line definitions, with a regression test covering a densely populated macro body.

### Mutation check

**not run (external change)**

- `crates/vethal-core/src/split/rust.rs:301` ΓÇö `macro_depth >= MAX_MACRO_DEPTH` ΓåÆ `macro_depth > MAX_MACRO_DEPTH`
- `crates/vethal-core/src/split/rust.rs:310` ΓÇö `!token_text.starts_with('{') || !token_text.ends_with('}')` ΓåÆ `!token_text.starts_with('{') && !token_text.ends_with('}')`
- `crates/vethal-core/src/split/rust.rs:334` ΓÇö `if recovered_named` ΓåÆ `if !recovered_named`

### Declined to judge

- `crates/vethal-core/src/split/rust.rs:310` ΓÇö Whether parenthesized and bracket-delimited item macros require extraction belongs to Spec (SP).
- `crates/vethal-core/tests/rust_splitter_fixtures.rs:21` ΓÇö Whether the checked-in fixture subset and supplied archive comparison establish canonical provenance belongs to Spec (SP).

**Verdict: Request changes**
