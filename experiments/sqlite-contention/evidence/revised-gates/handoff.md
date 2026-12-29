# Revised gates handoff

Main commit d240f09 and issue 1 specify the revised gates before the runs. The limits changed after the first gate failed. Earlier failures are preserved above and in PR 8.

- A. Done. Updated design, ADR and issue 1 before any run.
- B. Done. Implemented and verified the schedules, revised gates and per-save retry counts. Windows formatting, Clippy with warnings denied, and all 15 tests passed. Measured code is commit 29b6e5d.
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

## Completion

Baseline (200–300 ms) everyday passed with p99 125.339 ms and max 270.090 ms; collisions failed with p99 577.666 ms and max 783.803 ms, with 360 of 480 saves retried. The repeated 10–20 ms configuration passed bulk (max 2,011.982 ms) and everyday (p99 111.319 ms, max 239.798 ms) but collisions still failed p99 at 498.358 ms with 360 retried saves. Step b did not fix collisions, so the work stopped at step d. Step c was not applied. Baseline evidence is in this directory; repeat evidence is in `retry-10ms/`.
