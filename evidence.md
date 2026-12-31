# Proof evidence for issue #21

### Run 2026-12-31T17:21:15Z
- Revision: `fe5cfd6d8bd9fabb12e070385d2cf8d94d0836a4` (clean)
- Environment: local Windows, Rust workspace, `cargo test` using `target/` on D:
- Execution: targeted splitter tests, full `vethal-core` tests, full workspace tests, `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, `cargo tree -p vethal-core`
- Artifacts: `2026-12-31T172115Z/`

| Criterion | Scenario | Expected | Observed | Evidence | Status |
|---|---|---|---|---|---|
| AC1 | `split_file` on a UTF-8 BOM + CRLF source (plus lone CR variant) | Every Piece code has no BOM, only `\n`, and accurate 1-based inclusive line ranges | Passed: one piece `1..=3` with `alpha\nbeta\ngamma`, plus lone-CR `fn a() {}\nfn b() {}` `1..=2` | [ac1-bom-crlf.log](2026-12-31T172115Z/ac1-bom-crlf.log) | pass |
| AC2 | `split_file` on empty and whitespace-only sources; fallback windows on empty/whitespace lines and blank windows inside non-blank files | Empty pieces vector, no panic; no whitespace-only window Pieces | Passed: all empty/whitespace/BOM-only cases returned zero pieces; blank-window regression test passed | [ac2-empty-whitespace.log](2026-12-31T172115Z/ac2-empty-whitespace.log), [split-tests.log](2026-12-31T172115Z/split-tests.log) | pass |
| AC3 | `split_file` on a 160-line plain text file | Fallback windows cover `1..=80`, `66..=145`, `131..=160` with `token_count` from `estimate_tokens` | Passed: exact ranges emitted and token counts verified; window boundary suite (79/80/81/145/200/211) also passed | [ac3-160-line-windows.log](2026-12-31T172115Z/ac3-160-line-windows.log), [split-tests.log](2026-12-31T172115Z/split-tests.log) | pass |
| AC4 | Oversize pieces over 200 lines or 7,000 bytes, including a single multibyte line, trailing empty lines, blank-span omission, overlapping-window deduplication, and contiguous renumbering | Numbered parts `part = Some(1..=n)`, `part_count = Some(n)`, each <= limits, metadata preserved, token counts/tokenized text recomputed, no duplicate/contained parts from overlapping windows, numbering contiguous after removal | Passed: 10 oversize tests plus split_file multi-window renumbering/dedup tests (`1..=6` of `6`, `1..=1`, and no blank span after oversized line) | [ac4-oversize.log](2026-12-31T172115Z/ac4-oversize.log), [split-tests.log](2026-12-31T172115Z/split-tests.log) | pass |
| AC5 | `parseAuthHeader`, decomposed `cafe\u{0301}`, underscore-edge identifiers, and digit-containing identifiers | Output is NFC-normalized, preserves whole identifiers, and appends split sub-words (`parse`, `auth`, `header`); `_handler`/`__init__`/`type_` add sub-words; `sha256`/`utf8` stay with words except before uppercase | Passed: 8 tokenizer tests covering exact examples, NFC normalization, path/trait inclusion, deduplication, underscore edges, digit handling, and `symbol_tail` | [ac5-nfc-tokenizer.log](2026-12-31T172115Z/ac5-nfc-tokenizer.log) | pass |
| Verification | `cargo fmt --check` | Exit 0 | Exit 0 | [fmt-check.log](2026-12-31T172115Z/fmt-check.log) | pass |
| Verification | `cargo clippy --all-targets -- -D warnings` | Exit 0 | Exit 0 (`Finished dev profile`) | [clippy.log](2026-12-31T172115Z/clippy.log) | pass |
| Verification | `cargo test -p vethal-core` | All tests pass | Exit 0: 59 passed, 0 failed | [core-tests.log](2026-12-31T172115Z/core-tests.log) | pass |
| Verification | `cargo test` (full workspace) | All tests pass | Exit 0: 167 passed across workspace test binaries/doc-tests, 0 failed | [workspace-tests.log](2026-12-31T172115Z/workspace-tests.log) | pass |
| Verification | `cargo tree -p vethal-core` | No SQLite/MCP/watcher/model dependencies | Only `sha2` and `unicode-normalization` trees | [cargo-tree-core.log](2026-12-31T172115Z/cargo-tree-core.log) | pass |

Verification: Verified
Passed: 10 | Failed: 0 | Not run: 0
