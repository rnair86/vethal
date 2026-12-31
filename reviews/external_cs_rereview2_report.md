## Correctness and Security (CS) ΓÇö Re-review

**Scope:** `a000872..b7ccb6f`, static inspection only. Floor guard confirmed clean.

**Trust boundary:** Repository-controlled Rust source enters the macro parser and delimiter scanner.

**Assets:** Indexed source, piece accuracy, memory and CPU availability.

### Previous findings

- **CS1 and CS3 ΓÇö Resolved** for the reported cases. The new regression tests verify code preservation after block comments on both delimiter lines.
- **CS2 ΓÇö Accepted** as pre-existing and non-blocking under Q15.

### Findings

CS4 [Required][regression] crates/vethal-core/src/split/rust/macros.rs:253: A valid multiline block comment following a closing macro brace is classified as executable content because the scanner receives only the first physical line. Why: `m! {\n fn f() {}\n} /* note\n continued */\n` leaves the closing brace unmarked and produces a spurious leftover block, whereas the equivalent single-line comment produces only the function. Fix: Recognize comments spanning physical lines using parser comment ranges or equivalent state, and add a regression test preserving code after the eventual comment terminator.

### Mutation check

**not run (external change)**

Confirmed the orchestratorΓÇÖs supplied log records a green baseline and M4, M5 and M6 killed with four, four and one failing tests respectively.

Proposed delta mutations:

- `crates/vethal-core/src/split/rust/macros.rs:242` ΓÇö `depth > 0` ΓåÆ `depth >= 1` is equivalent, so excluded.
- `crates/vethal-core/src/split/rust/macros.rs:243` ΓÇö `bytes[index] == b'/' && bytes[index + 1] == b'*'` ΓåÆ `bytes[index] != b'/' && bytes[index + 1] == b'*'`
- `crates/vethal-core/src/split/rust/macros.rs:253` ΓÇö `depth != 0` ΓåÆ `depth == 0`

### Declined to judge

None.

**Verdict: Request changes**
