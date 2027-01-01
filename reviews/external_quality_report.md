# External review: Quality (QA), issue #27

Diff: origin/main..2f4394216da5d74daa2e5fdc7d45d83040d4d8ec (2 files, +1501). Reviewed in one pass, by reading only. No code was built or run.
Reviewer: Claude Code, configured model=claude-opus-5-6 effort=low.

**Verdict: Approve** (0 Critical, 0 Required, 2 Optional, 1 FYI)

## Findings

QA1 [Optional][regression] crates/vethal-core/src/sync.rs:144: every walked file that misses the fast check is read in full before `check_path` (line 192) and the 512 KiB limit (line 198) are applied, and the `ProjectSource` docs do not ask implementers to bound the read. Why: skipped files are never stored, so they miss the fast check on every pass; if the walker emits a 2 GiB asset, each sync allocates about 2 GiB only to discard it, and a walked `.env` is loaded into memory (though never stored). No production `ProjectSource` exists yet, so nothing is hit today. Fix: check the path and `candidate.size` before calling `read_candidate`, or document on `read_candidate` that it must read at most `MAX_INDEXABLE_BYTES + 1` bytes; keep the post-read checks for races.

QA2 [Optional][regression] crates/vethal-core/src/sync.rs:43: the contract says to return `Ok(None)` when a file "is no longer readable as a candidate", and `None` deletes the stored record (line 185). Why: an implementer can reasonably map a temporary Windows sharing violation or permission error to `None`, which silently drops a still-existing file from search until a later sync. Fix: say that `None` means only vanished or skipped, and that read failures must return `Err(SyncError::Io)`.

QA3 [FYI][regression] crates/vethal-core/src/sync.rs:212: when the hash matches, the stored `size` and `mtime_ns` are left old, so the fast check misses that file on every later pass. Why: after a checkout or tool rewrites timestamps on N files, every normal sync re-reads and hashes all N until their contents change. The results stay correct, and the ticket explicitly requires skipping `replace_file`. Fix: none in this PR; consider a metadata-only `IndexStore` update as a follow-up (the evidence notes already list this as a follow-up decision).

## Checks made

- Tests: 25 tests cover all four acceptance criteria, both peer-save races, vanish between walk and read, refresh, and store/source failures. Content hashes are compared with literals, and reports are compared in full. Piece expectations use the real splitter, which has its own tests.
- Error paths: a failed `all_files` or walk returns before any removal, so a failed walk cannot empty the index. A later failure leaves only complete per-file writes, and a rerun continues from there.
- Case-only rename: the old key is absent from the walked set and is removed. `files.rel_path` in the SQLite schema uses the default case-sensitive comparison, so both spellings can exist until that removal.
- Floor guard: clean, confirmed. I read the diff for the patterns it cannot see and found none. No mutation check was run (Low review).
- Security: the boundary crossed is file paths and bytes from `ProjectSource`; the asset is indexed source code. Path and content skip rules run before every store write. No new dependency, network call, or SQL. SHA-256 is used for change detection.
- Standards: `vethal-core` gains no storage, model or MCP dependency. Glossary terms are used correctly.

## Declined to judge

- crates/vethal-core/src/sync.rs:225: `generated` is always `false` although the schema has the column and the Rust splitter recognises generated banners. Owner: Spec (the ticket does not define it).
- crates/vethal-core/src/sync.rs:185 and 193: a vanished indexed file counts only as `removed`, while a path- or content-skipped indexed file counts as both `removed` and `skipped`. This follows the ticket for content skips; the path-skip case is an addition. Owner: Spec.
- crates/vethal-core/src/sync.rs:192: `check_path` inside sync is not in the ticket's `sync_project` steps, though the ticket lists it as a used component. Owner: Spec.
- crates/vethal-core/src/sync.rs:136: the fast check does not run `check_path`, so an already-indexed path that later becomes skipped stays if the source still walks it. Set aside because `walk_candidates` must return only non-skipped files. Owner: Spec.
- crates/vethal-core/src/sync.rs:144: a returned `DiskFile.rel_path` that differs from the requested path is not detected. Set aside because the trait contract (lines 44-46) forbids it. Owner: Correctness (this axis, ruled out).
- crates/vethal-core/src/sync.rs:647: the test module repeats the production `sha256_hex`. Owner: Standards (design smell, outside QA scope).
- An edit that keeps both `size` and `mtime_ns` is missed without `force`. Set aside as a documented known gap (docs/vethal_system_design.md:464).
