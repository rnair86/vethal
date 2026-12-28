# SQLite contention experiment

**Tested on Windows, 2026-12-28. Gate failed.** Stop before milestone 1.1 for a storage and retry decision. The synchronized workload missed both latency limits. The contribution of SQLite alone is unproven.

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

**Tested. Both runs failed.** The measured source is in commit `c3bb47f`. With the same input and working directory as above, run these in order. Each exits 1 on a missed gate. Omitting the writer option still selects four.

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

The limits changed after the original gate failed. The baseline used the 200–300 ms retry in commit `9674a8c`. The repeat changed only the retry to 10–20 ms and the corresponding test assertions. The commands were run one workload at a time from this directory on Windows on D with the 4,343-piece corpus:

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

**Stopped at step d.** Changing the retry from 200–300 ms to 10–20 ms did not fix collisions: 75% of its saves still retried, and the repeated retries accumulated to p99 498.358 ms against the 200 ms limit. No further tuning was done and the limits were unchanged. The design and issue 1 keep the 200 ms + 0–100 ms retry because step c applies only if all three pass. Milestone 1.1 stays blocked.

**Unproven.** These runs did not sample background CPU load, did not isolate SQLite's cost from lock scheduling, and cover only this PC and these seeded arrival patterns. The 10–20 ms configuration failed collisions on one run; no second sample was taken.
