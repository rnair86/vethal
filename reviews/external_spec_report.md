# External review: Spec (SP)

Pinned diff: origin/main (46ebd35) .. 2f4394216da5d74daa2e5fdc7d45d83040d4d8ec (2 files, +1501). Fresh review in one pass, by reading only. No project code was run.
Reviewer: Claude Code, claude-opus-5-6, low effort. Replaces the report for the earlier revision ee9c61f.

## Findings

No defects found in the diff on this axis.

## Problems with the spec itself (for the user, not defects in this diff)

SP1 [FYI][regression] crates/vethal-core/src/sync.rs:212: a touched file with identical bytes keeps its old stored `mtime_ns`, as the ticket requires, so it never returns to the fast path. Why: every later sync re-reads and re-hashes that file, `--force` does not clear it, and a freshness check based only on `size` + `mtime_ns` would keep treating it as changed after a refresh. Fix: before M1.5, either add a metadata-only update to `IndexStore` or have the freshness check confirm a mismatch by SHA-256. Spec: "then it hashes the file under lock, skips `replace_file`, and counts it as `unchanged`."

SP2 [FYI][regression] crates/vethal-core/src/sync.rs:225: `generated` is always `false`, although `FileRecord` documents it as "Whether the file was generated". Why: files with an `@generated` banner are stored with a wrong flag, and same-hash files are not rewritten, so populating it later needs a re-index; no code that acts on the flag was found. Fix: decide in a separate ticket whether to populate or drop the field. Spec: "construct `FileRecord` with `indexed_at = now_unix_secs`" (the spec omits how to set `generated`).

## Coverage

| Requirement | Result |
|---|---|
| Types, trait, error variants, signatures, `pub mod sync` | Met (sync.rs:12-124, 158-164; lib.rs:13) |
| AC1: fast path never reads, reports unchanged | Met (sync.rs:136-143; tests at 722, 894) |
| AC2: touch or `force` with same hash, no rewrite | Met (sync.rs:206-214; tests at 764, 795) |
| AC3: stored hash and pieces come from the re-read bytes | Met (sync.rs:144, 198-228; test at 924) |
| AC4: deleted, oversized, case-only rename | Met (sync.rs:148-153, 198-205; tests at 1073, 1124, 1206) |
| Peer save re-check after the lock (R25) | Met (sync.rs:207; tests at 961, 994) |
| `refresh_paths` dedup, update, add, remove | Met (sync.rs:165-174; tests at 1234, 1266, 1299) |
| Scope | No scope creep. `skip::check_path` on re-read is supported by the ticket's component list |

The `ProjectSource::read_candidate` contract (sync.rs:43-48) requires the returned path to equal the requested one, or `None`. That covers a refresh of an old casing after a case-only rename.

## Proof evidence

- `revision.txt` matches the pinned SHA. Exit codes for fmt, clippy, floor guard, workspace tests, sync tests and after-restore tests are all 0.
- `workspace-tests.log` totals 264 passed and 0 failed; `sync-tests.log` shows 25 passed. Both match the claims.
- The mutation logs match: hash dedup 10 failed and 15 passed, size check 1 failed and 24 passed, both with exit code 101.
- The tests behind each acceptance criterion assert the claimed behavior.
- The only `not run` row is this external review. No acceptance criterion is unrun.

## Declined to judge

- Outside the spec: sync.rs:148, an incomplete walk returned as `Ok` would remove every unlisted file from the index. The future filesystem walker must return an error instead.
- Outside the spec: sync.rs:145, a failure midway leaves earlier per-file writes in place. `IndexStore` offers only per-file operations, and the next sync continues from there.
- Outside the spec: sync.rs:136, a stored file that a newer path rule would skip stays indexed if the walker still lists it with matching metadata. AC1 forbids the read, and the walker contract excludes skipped files.
- No issues noticed that belong to the Security, Correctness or Standards axes.

Verdict: Approve (0 Critical, 0 Required, 0 Nit, 0 Optional, 2 FYI)
