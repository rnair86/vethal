# Issue 5 verification evidence

### Run 2026-12-30T19:23:03Z

- Revision: `59f5120512657b4ba69aaf8f99a510a51ccaa371` (clean)
- Environment: Windows, Rust/Cargo 1.101.0, offline mode (`--offline`), bundled SQLite >= 3.54
- Execution: `cargo fmt --all -- --check`; `cargo clippy --offline --all-targets -- -D warnings`; `cargo test --offline`; targeted query and SQLite search tests
- Artifacts: `2026-12-30T192303Z/fmt.log`, `2026-12-30T192303Z/clippy.log`, `2026-12-30T192303Z/full-tests.log`, `2026-12-30T192303Z/ac1-query-escaping.log`, `2026-12-30T192303Z/ac1-sqlite-search.log`

| Criterion | Scenario | Expected | Observed | Evidence | Status |
|---|---|---|---|---|---|
| AC1 | Safe FTS5 terms (`PolicyEngine::evaluate`, `foo"bar`, `NOT`/`-flag`/`a*b`, `A::b`, `*wildcard*`, `NOT` partial) through `search_words` and `find_name` | No FTS5 syntax error; matching pieces returned with code from the single joined statement | All 7 query escaping unit tests passed; `search_words_escapes_punctuation_and_returns_code` and `find_name_handles_quotes_punctuation_and_operators_without_syntax_errors` passed; returned code bodies matched stored pieces | `2026-12-30T192303Z/ac1-query-escaping.log`, `2026-12-30T192303Z/ac1-sqlite-search.log` | pass |
| AC2 | Empty terms, whitespace-only terms, and zero limit in `search_words` | Return `Ok(Vec::new())` without executing an FTS5 `MATCH` query | `search_words_returns_empty_for_empty_terms_whitespace_or_zero_limit` passed; empty/whitespace paths return before opening the reader connection and before any SQL | `2026-12-30T192303Z/ac1-sqlite-search.log` | pass |
| AC3 | Two-character query `ab` and non-matching `et` in `find_name` | Exact tiers still run (`ab` returns `Type::ab` as ExactShort); trigram PartialName skipped cleanly for `et` with no SQLite error | `find_name_tiers_stop_at_first_match_and_skip_short_trigram` passed; `ab` returned ExactShort with code and `et` returned an empty result | `2026-12-30T192303Z/ac1-sqlite-search.log` | pass |
| Verification | Formatting, clippy, full Windows test suite | `cargo fmt --check`, clippy with `-D warnings`, and all tests pass | `fmt.log` exit 0; `clippy.log` exit 0; `full-tests.log` exit 0 with 91 tests passed, 0 failed | `2026-12-30T192303Z/fmt.log`, `2026-12-30T192303Z/clippy.log`, `2026-12-30T192303Z/full-tests.log` | pass |

Verification: Verified
Passed: 4 | Failed: 0 | Not run: 0
