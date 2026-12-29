# SQLite contention experiment

**Tested on Windows, 2026-12-28. Issue 1 accepted with a known risk.** Vethal uses the 10-20 ms retry (10 ms plus random 0-10 ms) and SQLite's normal checkpoints; the checkpoint-in-parent option remains evidence only. Collisions with the short retry passed 2 of 3 runs with normal checkpoints and 3 of 4 runs with parent checkpoints. The two failures (p99 498 ms, and p99 2,753 ms with a 5.6 s save) are unexplained. All earlier results are kept below. Follow-up [#9](https://github.com/rnair86/vethal/issues/9) repeats the collision test on the real storage code and requires that if a save passes the 5 s wait, the agent gets the location with an out-of-date warning, never old code. The contribution of SQLite alone remains unproven.

From this directory on D, supply one JSON array per line containing relative path, symbol and code as strings. Use at least 50 distinct paths. The recorded input was the 4,343 pre-split ripgrep pieces from the local test archive. To convert the archive with Python in PowerShell and run offline:

```powershell
New-Item -ItemType Directory -Force target
python -c "import json,gzip; a=json.load(gzip.open('<archive-root>/duet/nvidia-test/test-data.json.gz'))['chunks']['ripgrep'];open('target/rg.jsonl','w').writelines(json.dumps([*t.split(chr(10),1)[0][6:].split(' | Symbol:',1),t.split(chr(10),1)[1]])+chr(10) for _,t in a)"
$env:CARGO_NET_OFFLINE='true'
cargo run --release -- --work-dir target --corpus target/rg.jsonl
```

Each run keeps a new run directory with a copy of the code. Use a trusted local folder. The schema follows section 5.3. Metadata such as hashes and line numbers uses placeholders. Every save replaces the same code with a new generation prefix and rebuilds both FTS indexes. A file-specific search token retrieves every piece in one statement. The reader checks count and each body prefix against the file generation. This tests snapshot consistency for word searches. Ranking and symbol search quality are unproven.

## Workload and pass marks set before running

Four writers start together at seconds 0, 5, …, 40. Each takes the same OS lock for 50 individual transactions, cycling through sorted paths in groups of 200. A failed lock attempt adds 200–300 ms before retrying the entire pending burst. Even one retry exceeds or reaches the p99 limit for every affected file. Nearest-rank latencies include all time from scheduled burst to commit. Six readers each open a connection every 100 ms for 45 seconds. Require p99 below 200,000 µs, max below 2,000,000 µs and zero errors or mixed reads.

## Tested output

Windows on D, AMD Threadripper 2970WX, normal background activity, CPU load sampled at 16% during each run. First run used a fixed query total after all readers succeeded. The repeat summed child query counts.

```text
SQLite 3.55.0 WAL files=209 pieces=4343
saves=1800 queries=2700 reader_errors=0 mixed_reads=0 retries=127
microseconds p50=1096183 p95=2284476 p99=2512942 max=2811588
Error: "contention gate failed"
exit=1

SQLite 3.55.0 WAL files=209 pieces=4343
saves=1800 queries=2700 reader_errors=0 mixed_reads=0 retries=125
microseconds p50=1070339 p95=2209020 p99=2382508 max=2430754
Error: "contention gate failed"
exit=1
```

After adding a per-run writer guard and cleanup on launch failure, a third run sampled 62% CPU load. The same gate failed.

```text
SQLite 3.55.0 WAL files=209 pieces=4343
saves=1800 queries=2700 reader_errors=0 mixed_reads=0 retries=126
microseconds p50=1056151 p95=2226002 p99=2319877 max=2565784
Error: "contention gate failed"
exit=1
```

## Instrumented comparison on Windows, 2026-12-28

[Four-writer CSV](https://github.com/rnair86/vethal/blob/8ad2ac90b2b42bbd1a414f28cff5e3f65e044ae6/timing/4.csv) and [console output](https://github.com/rnair86/vethal/blob/8ad2ac90b2b42bbd1a414f28cff5e3f65e044ae6/timing/4.txt) · [One-writer CSV](https://github.com/rnair86/vethal/blob/8ad2ac90b2b42bbd1a414f28cff5e3f65e044ae6/timing/1.csv) and [console output](https://github.com/rnair86/vethal/blob/8ad2ac90b2b42bbd1a414f28cff5e3f65e044ae6/timing/1.txt) · [Verification script](https://github.com/rnair86/vethal/blob/8ad2ac90b2b42bbd1a414f28cff5e3f65e044ae6/timing/check.py)

**Tested. Both runs failed.** The measured source is in commit `7c1e111`. With the same input and working directory as above, run these in order. Each exits 1 on a missed gate. Omitting the writer option still selects four.

```powershell
cargo build --release
target/release/sqlite-contention.exe --writers 4 --work-dir target --corpus target/rg.jsonl
target/release/sqlite-contention.exe --writers 1 --work-dir target --corpus target/rg.jsonl
```

The parent writes a separate saves.csv under each new run directory after the children finish. Writer, round and position start at zero. File index in the sorted corpus is `((round * 4 + writer) * 50 + position) % files.len()`. The single writer replays writer zero's exact nine bursts. Total writes therefore drop from 1,800 to 450. Six readers still attempt 2,700 queries over 45 seconds. Input SHA-256 was `4acb65cad8579566022c2532c81450b7eb6cbc6dfb45970abd5c81e8cf63fe12`.

Each row measures elapsed wall time with a monotonic clock in nanoseconds. The first five durations sum to total.

| Column | Start | End |
|---|---|---|
| late_ns | Scheduled burst | Enter lock acquisition |
| lock_ns | Enter lock acquisition | Return with lock, including retries and sleeps |
| queue_ns | Return with lock | Immediately before this file's transaction begins, including earlier files in the burst |
| write_ns | Before beginning transaction | Before calling commit, including statement preparation, formatting and both FTS updates |
| commit_ns | Before calling commit | Immediately after successful return |
| total_ns | Scheduled burst | Immediately after successful commit |

All 50 files share the first two durations. Queue includes loop overhead. Write and commit include any scheduling delays. Commit time can include automatic WAL checkpoint work. It does not measure physical disk durability. Percentiles are independent and cannot be added.

### Tested results in milliseconds

| Writers | Phase | p50 | p95 | p99 | Max |
|---:|---|---:|---:|---:|---:|
| 4 | late | 0.5272 | 0.8704 | 0.8712 | 0.8712 |
| 4 | lock | 936.8178 | 1939.5994 | 2041.8474 | 2041.8474 |
| 4 | queue | 206.2372 | 526.6104 | 639.2415 | 867.3699 |
| 4 | write | 0.6556 | 16.0778 | 56.9068 | 179.1327 |
| 4 | commit | 0.9051 | 43.7304 | 73.4914 | 134.9933 |
| 4 | total | 1080.7989 | 2097.7443 | 2268.2736 | 2499.4113 |
| 1 | late | 0.4260 | 0.6328 | 0.6328 | 0.6328 |
| 1 | lock | 0.0190 | 0.0262 | 0.0262 | 0.0262 |
| 1 | queue | 214.4850 | 455.6837 | 557.1001 | 578.5693 |
| 1 | write | 0.6527 | 18.0163 | 38.0535 | 54.1600 |
| 1 | commit | 0.9275 | 36.8159 | 64.1217 | 88.8665 |
| 1 | total | 220.1864 | 481.2256 | 558.5184 | 580.3085 |

Four writers retried 123 times and missed both limits. One writer never retried and missed p99 only. Both completed every save and query with zero reader errors and zero mixed reads. The four-writer maximum included 2,041.8474 ms acquiring the lock and 454.7067 ms queued. The one-writer maximum included 0.0190 ms acquiring the lock and 578.5693 ms queued.

**Unproven.** These two runs cannot isolate the effect of writer count or establish SQLite's standalone cost. Windows processor load sampled roughly every ten seconds was 29%, 46%, 14%, 57% with four writers and 40%, 100%, 99%, 66% with one. Each configuration ran once, in fixed order, with different total write volume and file mix.

## Revised gate runs

The limits changed after the original gate failed. The baseline used the 200–300 ms retry in commit `29b6e5d`. The repeat changed only the retry to 10–20 ms and the corresponding test assertions. The commands were run one workload at a time from this directory on Windows on D with the 4,343-piece corpus:

```powershell
$env:CARGO_NET_OFFLINE='true'
cargo build --release
target/release/sqlite-contention.exe --workload bulk --work-dir target --corpus target/rg.jsonl
target/release/sqlite-contention.exe --workload everyday --work-dir target --corpus target/rg.jsonl
target/release/sqlite-contention.exe --workload collisions --work-dir target --corpus target/rg.jsonl
```

**Tested. All three workloads completed. Everyday passed both limits; collisions failed p99 in both retry configurations.** Bulk and collisions use the revised max <5 s and p99 <200 ms / max <2 s gates respectively. Reader errors and mixed reads were zero everywhere. Each result has its console log, its per-save CSV, and `saves_retried` counts saves with at least one lock retry:

| Retry | Workload | Saves | Saves retried | Lock retries | p99 ms | Max ms | Result |
|---|---|---:|---:|---:|---:|---:|---|
| 200–300 ms | bulk | 1,800 | 1,350 | 108 | 2,343.147 | 2,526.100 | Pass |
| 200–300 ms | everyday | 954 | 4 | 4 | 125.339 | 270.090 | Pass |
| 200–300 ms | collisions | 480 | 360 | 405 | 577.666 | 783.803 | Fail p99 |
| 10–20 ms | bulk | 1,800 | 1,350 | 1,503 | 1,986.416 | 2,011.982 | Pass |
| 10–20 ms | everyday | 954 | 4 | 6 | 111.319 | 239.798 | Pass |
| 10–20 ms | collisions | 480 | 360 | 1,025 | 498.358 | 870.985 | Fail p99 |

In the 200–300 ms collision run all 360 retried saves took at least 200 ms, while p99 allows 4 saves above the limit. In the 10–20 ms collision run 17 retried saves and 1 save that did not retry took at least 200 ms.

Baseline evidence: [bulk log](evidence/revised-gates/bulk.txt), [bulk CSV](evidence/revised-gates/bulk.csv), [everyday log](evidence/revised-gates/everyday.txt), [everyday CSV](evidence/revised-gates/everyday.csv), [collisions log](evidence/revised-gates/collisions.txt), [collisions CSV](evidence/revised-gates/collisions.csv).

Repeat evidence: [bulk log](evidence/revised-gates/retry-10ms/bulk.txt), [bulk CSV](evidence/revised-gates/retry-10ms/bulk.csv), [everyday log](evidence/revised-gates/retry-10ms/everyday.txt), [everyday CSV](evidence/revised-gates/retry-10ms/everyday.csv), [collisions log](evidence/revised-gates/retry-10ms/collisions.txt), [collisions CSV](evidence/revised-gates/retry-10ms/collisions.csv). [check.py](evidence/revised-gates/check.py) reproduced every save count, retry count, percentile and gate verdict from the logs and CSVs.

**Stopped at step d.** Changing the retry from 200–300 ms to 10–20 ms did not fix collisions: 75% of its saves still retried, and the repeated retries accumulated to p99 498.358 ms against the 200 ms limit. No further tuning was done and the limits were unchanged. At that step the design and issue 1 still had the 200 ms retry; the later acceptance decision at the top of this file uses the 10–20 ms retry with a known risk and keeps this failure recorded.

**Unproven.** These runs did not sample background CPU load, did not isolate SQLite's cost from lock scheduling, and cover only this PC and these seeded arrival patterns. The 10–20 ms configuration failed collisions on one run; no second sample was taken.

## Passive-checkpoint collision experiment

Rohit approved one follow-up experiment on collisions only. A new `--passive-checkpoint` option keeps the 10–20 ms retry, makes each writer set `PRAGMA wal_autocheckpoint=0`, and makes the parent open its own connection to run `PRAGMA wal_checkpoint(PASSIVE)` every 700 ms during the test without taking `sync.lock`. Each call is logged in `checkpoints.csv` with its call number, start time in ms from the test epoch, duration, and `busy`, `log` and `checkpointed` results; the file also records the running largest log in bytes, and the console prints the largest log in frames and bytes. Limits, schema, sync lock, corpus and earlier results were not changed.

```powershell
$env:CARGO_NET_OFFLINE='true'
cargo build --release
target/release/sqlite-contention.exe --workload collisions --passive-checkpoint --work-dir target --corpus target/rg.jsonl
```

**Tested. Run 1 failed both limits; run 2 passed. Because either run failed, the experiment stopped here.** Bulk and everyday were not rerun with this option. The checkpoint-in-parent option remains evidence only; Vethal uses SQLite's normal checkpoints.

| Run | Saves | Saves retried | Lock retries | Reader errors | Mixed reads | p99 ms | Max ms | Commits >20 ms | Max commit ms | Largest log | Busy checkpoints | Max checkpoint ms | Result |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---|---:|---:|---|
| 1 | 480 | 358 | 2,148 | 0 | 0 | 2,752.537 | 5,586.333 | 16 | 494.206 | 1,192 frames / 4,882,432 bytes | 0 | 1,654.733 | Fail p99 and max |
| 2 | 480 | 359 | 763 | 0 | 0 | 179.002 | 220.429 | 10 | 101.421 | 781 frames / 3,198,976 bytes | 0 | 1,565.096 | Pass |

Both runs completed 480 saves and 36,000 reader queries with 858 checkpoint calls from 0 to 599,900 ms. Every checkpoint returned `busy=0`. Full metrics, every slow save and every slow commit are in [analysis.md](evidence/revised-gates/passive-checkpoint/analysis.md).

Evidence: run 1 [console](evidence/revised-gates/passive-checkpoint/run1/console.txt), [saves CSV](evidence/revised-gates/passive-checkpoint/run1/saves.csv), [checkpoints CSV](evidence/revised-gates/passive-checkpoint/run1/checkpoints.csv), [CPU/disk CSV](evidence/revised-gates/passive-checkpoint/run1/cpu-disk.csv); run 2 [console](evidence/revised-gates/passive-checkpoint/run2/console.txt), [saves CSV](evidence/revised-gates/passive-checkpoint/run2/saves.csv), [checkpoints CSV](evidence/revised-gates/passive-checkpoint/run2/checkpoints.csv), [CPU/disk CSV](evidence/revised-gates/passive-checkpoint/run2/cpu-disk.csv). CPU and disk on the D physical disk were sampled once per second with `typeperf`: 591 samples over 601.3 s in run 1 (mean gap 1.019 s, max 1.583 s) and 606 samples over 615.7 s in run 2 (mean gap 1.018 s, max 1.440 s). Run 1 averaged 34.9% CPU and 157.7% disk time (p95 1,017.1%, max 3,174.0%); run 2 averaged 34.7% CPU and 67.7% disk time (p95 234.2%, max 2,591.8%).

### What the slow collisions matched

"Large" means top-decile file by pieces or bytes (at least 51 pieces or 50,922 bytes; corpus median 3 pieces / 3,405 bytes, p90 51 pieces / 50,922 bytes). A checkpoint match means a checkpoint call lasting at least 1 ms overlapped the save's write or commit phase.

- **Run 1:** 22 saves over 200 ms across 6 of 120 collision rounds. Slow commits remain (16 commits over 20 ms, max 494.206 ms). Three slow saves overlapped a checkpoint call and all three were also large files: `crates/ignore/src/walk.rs` (211 pieces) overlapped a 1,654.733 ms checkpoint during its 4,570.2 ms write; `crates/globset/src/lib.rs` (127 pieces) overlapped a 131.0 ms checkpoint; `crates/searcher/src/searcher/mod.rs` (72 pieces) overlapped a 94.1 ms checkpoint across write and commit. Three more slow holders were large files with no checkpoint overlap (`raw.csv` 85,302 bytes, `defs.rs` twice at 1,129 pieces), and one large waiter was behind them (`matcher/lib.rs`). The other 15 slow saves were neither large nor overlapping a checkpoint: most were lock waiters behind a slow holder or woke late (late 184.3–586.4 ms), while three small or medium holders (`tests/json.rs` 20 pieces, `ignore/src/lib.rs` 43 pieces, `regex/src/error.rs` 10 pieces) had slow writes or commits with no checkpoint overlap.
- **Run 2:** one save over 200 ms: `crates/core/flags/defs.rs` (1,129 pieces, 286,017 bytes, large), 220.429 ms total (write 139.3 ms, commit 30.3 ms), with no checkpoint overlap. Slow commits still remain (10 over 20 ms, max 101.421 ms); none overlapped a checkpoint call, 5 were large files and 5 were not large.

**Unproven.** The checkpoint calls do not explain most slow commits or slow saves. Run 1's much heavier disk load (p95 disk time 1,017% versus 234%) and multi-second checkpoint/write stalls point to storage or system interference, but the cause is not isolated. Each configuration ran once; background CPU load from other processes was not measured separately from the logged system CPU total.

## Collision diagnostic round (complete)

A separate probe process `probe.py` runs without SQLite. Every 250 ms it writes 4,096 bytes at offset 0 of its own file on D (`target/diag-probe.bin`) and flushes with `os.fsync`, logging due time, start time, write duration and flush duration. A second thread samples the D physical disk's `% Disk Time`, queue length, read/write bytes per second and transfers per second, plus the five programs with the highest `IO Data Bytes/sec`, once per second. All probe timestamps and durations use the UTC `time.time_ns` clock. The benchmark console now also prints `epoch_unix_ms=`, so `saves.csv` and `checkpoints.csv` map onto that same UTC clock. Limits, schema, sync lock, retry and corpus were not changed.

`run_diagnostic.py` runs four 10-minute collisions in the approved order — normal checkpoints, checkpoints in the parent (`--passive-checkpoint`), normal checkpoints, parent checkpoints — and writes `console.txt`, `saves.csv`, `checkpoints.csv` (parent runs), `probe.csv`, `io.csv` and `meta.txt` to `evidence/diagnostic-round/run1..run4`. From the repository root:

```powershell
python experiments/sqlite-contention/run_diagnostic.py
```

The script skips a run directory whose `meta.txt` contains `status=complete`, so it resumes after a completed run without touching it. It refuses other non-empty run directories. When the harness exits nonzero without a completed gate result (for example `Error: "contention gate failed"` with 480 saved rows), it fails with the exit code and the last lines of the console. A completed run whose gate failed is kept as a completed diagnostic result. The 30-second trial mode runs both modes, stops both processes and writes to `evidence/diagnostic-round/trial-normal` and `evidence/diagnostic-round/trial-parent`:

```powershell
python experiments/sqlite-contention/run_diagnostic.py --trial-seconds 30
```

**Tested. Rohit's run1 completed and is kept untouched; run2 failed before the fix and is kept as `run2-failed`. The script was fixed and both 30-second trial modes passed.** The original run2 console showed `Error: "expected workload bulk, everyday or collisions"` because the script had placed `--passive-checkpoint` between `--workload` and `collisions`; the script now places it after `collisions`. The failed run is kept in [run2-failed](evidence/diagnostic-round/run2-failed/console.txt), and completed run1 is in [run1](evidence/diagnostic-round/run1/console.txt).

New trials: [trial-normal](evidence/diagnostic-round/trial-normal/console.txt) and [trial-parent](evidence/diagnostic-round/trial-parent/console.txt). Each has `probe.csv` (136 cycles), `io.csv` (32 one-second samples), `meta.txt` and `console.txt` with `epoch_unix_ms`; parent also has [checkpoints.csv](evidence/diagnostic-round/trial-parent/checkpoints.csv) (41 rows). The killed harness left no `sqlite-contention` processes alive, and the committed logs contain no private paths or window titles. `checkpoints.csv` now flushes each row so an interrupted parent run keeps its checkpoint log; that is the only benchmark code change and it does not change limits, schema, lock, retry or corpus. The older [trial](evidence/diagnostic-round/trial/console.txt) is kept for history.

**Tested. All four diagnostic runs completed; logs are committed in `evidence/diagnostic-round/run1..run4` and full details are in [analysis.md](evidence/diagnostic-round/analysis.md).** Run 1 ran separately from runs 2-4. Probe slow is defined as total write plus flush over 20 ms (about ten times normal p99). Saves over 200 ms and probe-slow counts:

| Run | Mode | Local time | p99 ms | Max ms | Saves >200 ms | Probe slow >20 ms | Probe max ms |
|---:|---|---|---:|---:|---:|---:|---:|
| 1 | normal | 17:42:48-17:52:52 | 166.350 | 309.225 | 2 | 1 / 2,400 | 48.809 |
| 2 | parent | 18:04:15-18:14:19 | 106.979 | 184.936 | 0 | 24 / 2,400 | 184.645 |
| 3 | normal | 18:14:21-18:24:24 | 137.949 | 213.524 | 2 | 1 / 2,400 | 24.975 |
| 4 | parent | 18:24:26-18:34:29 | 127.082 | 178.598 | 0 | 9 / 2,400 | 106.295 |

All four runs met the collision gate with zero reader errors and zero mixed reads. None of the four slow saves had a slow probe then: the probe cycle overlapping each was 0.92-1.05 ms total, and the largest probe total within ±1 s was 1.401 ms. During run 1's two slow saves the top I/O program was `BackgroundDownload` (about 34-37 MB/s); during run 3's two slow saves it was `sqlite-contention` (22.36 MB/s). Probe-slow cycles occurred only outside slow-save windows, mostly in parent runs 2 and 4 (33 of 35 slow cycles), when `sqlite-contention` was usually the top I/O program; runs 2 and 4 had no saves over 200 ms. Run 1 also had `BackgroundDownload` as top I/O in 450 of 601 seconds. Together with the earlier revised-gates and passive-checkpoint collision runs, the short-retry collisions passed 2 of 3 runs with normal checkpoints and 3 of 4 runs with parent checkpoints; the two unexplained failures remain in this file and are accepted as a known risk (follow-up [#9](https://github.com/rnair86/vethal/issues/9)).
