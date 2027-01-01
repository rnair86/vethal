# Proof Evidence: Issue #22

## Verification Context

### Run 2027-01-01T09:55:00Z
- Revision: `df48be5961665f2344a8e5cbd4bba98fa1c748ab` (clean)
- Environment: local Windows (Rust edition 2024, workspace on `D:\Projects\orca-workspace\Vethal\issue-22-sync-lock`, test data under Cargo `target/test-data/`)
- Execution:
  - `cargo test -p vethal-core --lib lock::tests -- --nocapture`
  - `cargo test -p vethal-sqlite --test recovery_windows`
  - `cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test`
  - `cargo tree -p vethal-core`
- Artifacts:
  - `C:\Users\rohit\AppData\Roaming\orca\chat-scratch\4e7ee133c62c5bc1de1f57adde0df55a\proof\22\2027-01-01T095500Z\vethal-core-lock-tests.log`
  - `C:\Users\rohit\AppData\Roaming\orca\chat-scratch\4e7ee133c62c5bc1de1f57adde0df55a\proof\22\2027-01-01T095500Z\vethal-sqlite-recovery-windows.log`
  - `C:\Users\rohit\AppData\Roaming\orca\chat-scratch\4e7ee133c62c5bc1de1f57adde0df55a\proof\22\2027-01-01T095500Z\workspace-gates.log`
  - `C:\Users\rohit\AppData\Roaming\orca\chat-scratch\4e7ee133c62c5bc1de1f57adde0df55a\proof\22\2027-01-01T095500Z\cargo-tree-vethal-core.log`

## Evidence Table

| Criterion | Scenario | Expected | Observed | Evidence | Status |
|---|---|---|---|---|---|
| AC1 | Lock held by another handle or child process; call `SyncLock::try_acquire` | Returns `Err(LockError::Busy)` immediately without blocking | Both in-process handle contention and child-process contention returned `Err(LockError::Busy)` in <50 ms (9/9 `lock::tests` passed) | `2027-01-01T095500Z/vethal-core-lock-tests.log` (Run 2027-01-01T09:55:00Z) | pass |
| AC2 | Lock held past timeout (`120 ms`); call `SyncLock::acquire` and check jittered retry schedule + 5 ms remaining-budget clamp | Retries with 10-20 ms jittered intervals, clamps sleep to remaining budget (<=5 ms on 5 ms timeout with 20 ms delay), and returns `Err(LockError::Busy)` after >=120 ms | Contended loop verified varying 10-20 ms sleeps, remaining-budget clamp <=5 ms, and >=120 ms timeout in both handle and child-process tests | `2027-01-01T095500Z/vethal-core-lock-tests.log` (Run 2027-01-01T09:55:00Z) | pass |
| AC3 | Lock held in one scope/process and dropped; second caller invokes `SyncLock::acquire` | Succeeds cleanly and promptly after release on `Drop` | Reacquired cleanly after `Drop` in single-thread, concurrent-thread (<1 s), and child-process (<2 s) release tests | `2027-01-01T095500Z/vethal-core-lock-tests.log` (Run 2027-01-01T09:55:00Z) | pass |
| AC4 | `vethal-sqlite/src/recovery.rs` uses `vethal_core::lock::SyncLock`; run all `vethal-sqlite` tests including `recovery_windows.rs` and full workspace gates | Every `vethal-sqlite` test (including `recovery_windows.rs`), `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, and `cargo test` pass on Windows | All 4 `recovery_windows.rs` tests and full workspace `fmt`/`clippy`/`test` exited 0 | `2027-01-01T095500Z/vethal-sqlite-recovery-windows.log`, `2027-01-01T095500Z/workspace-gates.log` (Run 2027-01-01T09:55:00Z) | pass |
| AC5 | Check `cargo tree -p vethal-core` against baseline | Zero new external dependencies added to `vethal-core` | Direct deps remain `sha2`, `tree-sitter`, `tree-sitter-rust`, `unicode-normalization` (dev: `serde_json`); zero new deps | `2027-01-01T095500Z/cargo-tree-vethal-core.log` (Run 2027-01-01T09:55:00Z) | pass |

## Verification Verdict

Verification: Verified
Passed: 5 | Failed: 0 | Not run: 0
