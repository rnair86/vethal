# Issue 27 verification evidence

### Run 2027-01-01T20:18:43Z

- Revision: `2f4394216da5d74daa2e5fdc7d45d83040d4d8ec` (clean; `git status --porcelain` empty before and after the run, except each deliberate mutation was restored before the clean check)
- Environment: local Windows, Rust 1.101.0 / Cargo 1.101.0, build and test artifacts under the D-drive worktree `target/`; all Cargo commands ran with `--offline` (no downloads).
- Execution: `cargo fmt --all --check`; `cargo clippy --all-targets --offline -- -D warnings`; `cargo test --offline`; `cargo test -p vethal-core --offline sync::`; two deliberate mutations (inverting the post-lock SHA-256 dedup condition, and dropping the `size` fast-check comparison) with restore; `node C:\Users\rohit\.agents\skills\review-diff\scripts\floor-guard.mjs --base origin/main --head 2f4394216da5d74daa2e5fdc7d45d83040d4d8ec`.
- Artifacts: [20270101T201843Z](20270101T201843Z/), [reviews](reviews/)

## Verification Context

- Expected behavior source: GitHub issue #27 "Implement incremental post-lock sync orchestration" acceptance criteria, implementation plan, and `docs/vethal_system_design.md` R25.
- Scope: pure `vethal_core::sync` module and its `lib.rs` export. Out of scope per ticket: filesystem walker, Git worktree resolution, CLI, background refresh worker, SQLite adapter changes.
- Test seams: `vethal_core::sync::sync_project` and `refresh_paths` against in-memory `IndexStore` and `ProjectSource` implementations; real `SyncLock` acquired under the D-drive worktree `target/` folder.
- Expected hashes in tests are hardcoded SHA-256 literals computed independently of the implementation; pieces are compared with the existing splitter output.

## Evidence Table

| Criterion | Scenario | Expected | Observed | Evidence | Status |
|---|---|---|---|---|---|
| AC1 | Already-indexed file with matching `size` and `mtime_ns`, `force: false` | `read_candidate` never called; `added: 0, updated: 0, removed: 0, unchanged: N` | Passed; read calls empty, zero replace/remove/file reads, unchanged 1 | [sync-tests.log](20270101T201843Z/sync-tests.log) | pass |
| AC1 | Same `mtime_ns` but changed `size`, `force: false` | Size mismatch forces re-read and update | Passed; one read, updated 1, new record stored with same mtime and new size/hash | [sync-tests.log](20270101T201843Z/sync-tests.log) | pass |
| AC2 | `mtime_ns` changed or `force: true` while bytes/SHA-256 match stored record | Hash under lock; skip `replace_file`; count unchanged | Passed; read called, replace/remove 0, original record preserved for touch and force cases | [sync-tests.log](20270101T201843Z/sync-tests.log) | pass |
| AC2 | `force: true` with same size/mtime but changed bytes | Re-hash and replace content; count updated | Passed; record/pieces updated to new content | [sync-tests.log](20270101T201843Z/sync-tests.log) | pass |
| AC3 | File modified between `walk_candidates` and `read_candidate` | Stored SHA-256, size, mtime and pieces match `read_candidate` bytes, never walk metadata | Passed; stored v3 bytes/metadata and pieces replaced stale walk metadata | [sync-tests.log](20270101T201843Z/sync-tests.log) | pass |
| AC3 (race) | Peer saved same content before post-lock hash check | Detect matching stored hash; count unchanged; no rewrite | Passed; zero replace calls, peer record preserved, hash recheck read occurred | [sync-tests.log](20270101T201843Z/sync-tests.log) | pass |
| AC3 (race) | Peer saved different content before post-lock hash check | Replace with read bytes and count updated | Passed; updated 1, replace 1, new record stored | [sync-tests.log](20270101T201843Z/sync-tests.log) | pass |
| AC3 (race) | File deleted between walk and read | Remove stored record if present, count removed; unindexed vanished path counts skipped | Passed; indexed path removed once with skipped 0; unindexed path skipped 1 without remove | [sync-tests.log](20270101T201843Z/sync-tests.log) | pass |
| AC4 | Stored file deleted from walk; stored file excluded from walk; file grown past 512 KiB; newly oversized file | Deleted/oversized removed from store; oversized increments skipped; excluded file removed | Passed; cleanup removes 1/1, oversized removes 1 and skips 2, excluded removes without skipped count | [sync-tests.log](20270101T201843Z/sync-tests.log) | pass |
| AC4 | Case-only rename (`Foo.rs` to `foo.rs`) | Old casing removed; only new casing indexed | Passed; added 1, removed 1, `foo.rs` only, new hash stored | [sync-tests.log](20270101T201843Z/sync-tests.log) | pass |
| Skip policy | Secret/lockfile path existing and new; binary and invalid UTF-8 content | Reject/remove skipped files, no replace | Passed; `Cargo.lock` removed and `.env` rejected; content skip tests passed | [sync-tests.log](20270101T201843Z/sync-tests.log) | pass |
| Refresh | `refresh_paths` deduplicates input, updates changed file, adds new file, keeps untouched file, skips same-hash rewrite, removes deleted/oversized/path-skipped paths, handles empty list | Deduplicated reads; same hash unchanged; removals/skips and counters match sync logic | Passed across four refresh scenarios | [sync-tests.log](20270101T201843Z/sync-tests.log) | pass |
| Failures | Store and source errors from `all_files`, walk, read, file recheck, replace, remove in `sync_project` and `refresh_paths` | Return matching `SyncError` variant and stop without claiming success | Passed; no replace/remove after injected failures except failed call itself | [sync-tests.log](20270101T201843Z/sync-tests.log) | pass |
| Hashing | Raw BOM + CRLF file bytes | Lowercase SHA-256 of raw bytes; pieces normalized from exact bytes | Passed; hardcoded raw-byte hash matched; pieces contain no BOM or CR | [sync-tests.log](20270101T201843Z/sync-tests.log) | pass |
| Verification | `cargo fmt --all --check` | Exit 0, no diff | Exit 0 | [fmt-check.log](20270101T201843Z/fmt-check.log), [fmt-exit.txt](20270101T201843Z/fmt-exit.txt) | pass |
| Verification | `cargo clippy --all-targets --offline -- -D warnings` | Exit 0, no warnings | Exit 0, finished clean | [clippy.log](20270101T201843Z/clippy.log), [clippy-exit.txt](20270101T201843Z/clippy-exit.txt) | pass |
| Verification | `cargo test --offline` (full workspace on Windows) | All tests pass | Exit 0; 264 passed, 0 failed across all suites/doc-tests (including 25 new `sync` tests) | [workspace-tests.log](20270101T201843Z/workspace-tests.log), [test-exit.txt](20270101T201843Z/test-exit.txt) | pass |
| Verification | `cargo test -p vethal-core --offline sync::` | All 25 sync tests pass | Exit 0; 25 passed, 0 failed, 129 filtered out | [sync-tests.log](20270101T201843Z/sync-tests.log), [sync-test-exit.txt](20270101T201843Z/sync-test-exit.txt) | pass |
| Mutation | Deliberately invert post-lock SHA-256 dedup condition (`==` to `!=`) on committed code, then restore | Sync tests fail; restored tree passes | Failed as expected (10 failed, 15 passed); restored tree 25 passed and clean status | [mutation-hash-dedup-fail.log](20270101T201843Z/mutation-hash-dedup-fail.log), [sync-tests-after-restore.log](20270101T201843Z/sync-tests-after-restore.log) | pass |
| Mutation | Deliberately remove `size` equality from fast-check condition on committed code, then restore | Sync tests fail; restored tree passes | Failed as expected (1 failed: `size_change_with_same_mtime_triggers_read_and_update`; 24 passed); restored tree 25 passed and clean status | [mutation-size-check-fail.log](20270101T201843Z/mutation-size-check-fail.log), [sync-tests-after-restore.log](20270101T201843Z/sync-tests-after-restore.log) | pass |
| Review | Stage 1 floor guard on `2f439421` | Clean | `floor-guard: clean` (exit 0) | [floor-guard.log](20270101T201843Z/floor-guard.log), [floor-guard-exit.txt](20270101T201843Z/floor-guard-exit.txt) | pass |
| Review | Stage 1 self-review (SP + QA) on `2f439421` | Approve, no blocking findings | Approve, no findings | [self_review.md](reviews/self_review.md) | pass |
| Review | External cross-family review: Claude Code `claude-opus-5-6`, low effort, Spec and Quality axes fresh on `2f439421` | Both axes Approve | Spec: Approve, 0 findings (2 FYI). Quality: Approve, 0 Critical/Required (2 Optional, 1 FYI). Both reviewer panes closed. | [external_spec_report.md](reviews/external_spec_report.md), [external_quality_report.md](reviews/external_quality_report.md) | pass |

Verification Verdict: Verified
Passed: 23 | Failed: 0 | Not run: 0

## Limitations and notes

- External review is read-only static inspection by rule and does not execute tests; local commands above ran on the pinned revision.
- `sync` module tests use in-memory store/source fakes; real filesystem walking, Git resolution, SQLite storage, CLI, and background refresh worker are outside issue #27.
- Per R25 literal wording, a same-hash file whose metadata changed is not rewritten, so its stored `mtime_ns` remains old until content changes; this is exercised by tests and is a known follow-up decision for Milestone 1.5 freshness checks.
- `DiskFile.generated` input does not exist in the ticket; `FileRecord.generated` is set to `false` because the splitter detects no generated flag.
- `skip::check_path` is applied defensively on re-read so a source that fails to filter newly skipped paths cannot inject secrets or lockfiles into the index.
- Failure propagation stops the pass at the failing operation; sync is not a single store transaction, so earlier per-file store writes remain. This matches the `IndexStore` contract, which exposes per-file operations only.
- Final external review findings not blocking merge (all listed in the PR Review Notes): SP1/SP2 and QA3 are FYI follow-ups for M1.5 freshness/`generated` decisions; QA1 (validate path/size before reading large or skipped files) and QA2 (sharpen `read_candidate` contract that read errors return `Err`, only vanished/skipped paths return `None`) are Optional and deferred with the production `ProjectSource` work in issue #31; no production source exists yet.
- Earlier round on `ee9c61f` produced Optional/Nit findings whose fixes are included in `2f439421`: added size-only fast-check test and documented the `read_candidate`/`DiskFile` metadata contract.
