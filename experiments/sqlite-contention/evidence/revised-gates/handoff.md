# Revised gates handoff

Main commit d240f09 and issue 1 specify the revised gates before the runs. The limits changed after the first gate failed. Earlier failures are preserved above and in PR 8.

- A. Done. Updated design, ADR and issue 1 before any run.
- B. Done. Implemented and verified the schedules, revised gates and per-save retry counts. Windows formatting, Clippy with warnings denied, and all 15 tests passed. Measured code is commit 9674a8c.
- C. Partial. The baseline used 200–300 ms retry. Bulk passed the revised max <5 s gate with 1,800 saves, 2,700 queries, 1,350 saves retried, 108 lock retry attempts, and zero reader errors or mixed reads. Latency was p50 935.907 ms, p95 2,101.074 ms, p99 2,343.147 ms and max 2,526.100 ms. Raw output is in bulk.csv and bulk.txt. Everyday was stopped by PID during handoff. The runner advanced briefly to collisions and that process was also stopped by PID. Both attempts are incomplete and have no result or finalized CSV.
- D. Pending. Complete everyday and collisions with the baseline retry. Repeat all three with 10–20 ms retry only if the condition in issue 1 is met. Otherwise stop. Issue 4 and Milestone 1.1 remain blocked until all three pass.

From experiments/sqlite-contention on D with the existing 4,343-piece target/rg.jsonl (recreation command above), run each command separately. A failed gate exits 1 and still leaves the CSV in the printed run directory. Preserve the CSV and console output for each workload.

```powershell
$env:CARGO_NET_OFFLINE = 'true'
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
cargo build --release
target/release/sqlite-contention.exe --workload everyday --work-dir target --corpus target/rg.jsonl
target/release/sqlite-contention.exe --workload collisions --work-dir target --corpus target/rg.jsonl
```

For a full retry-only repeat, run `target/release/sqlite-contention.exe --workload bulk --work-dir target --corpus target/rg.jsonl` first, then the everyday and collisions commands above. Keep each retry configuration's evidence separate. Set the retry tests' expected range and minimum to match the selected retry when making the authorized change.
