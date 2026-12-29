# Collision diagnostic round: analysis

Tested from Rohit's four runs of `run_diagnostic.py`, Windows on D, 10-20 ms retry, 4 writers, 6 readers, 480 saves and 36,000 reader queries per run, zero reader errors and zero mixed reads in all four runs. Runs 1 (normal checkpoints) and 3 (normal checkpoints) bracket runs 2 and 4 (checkpoints in the parent via `--passive-checkpoint`). Run 1 ran separately at 17:42:48-17:52:52 local; runs 2-4 ran together from 18:04:15 to 18:34:29 local. No limits, schema, lock, retry or corpus were changed.

**Probe-slow threshold.** A probe cycle is called slow when its total write plus flush time is over **20 ms**. Normal probe total was p99 1.9-2.0 ms in runs 1 and 3, so 20 ms is about ten times the normal p99. Write itself never exceeded 20 ms in any run (max 8.027 ms in run 2); every slow cycle was driven by flush. Counts at >50 ms and >100 ms are shown for comparison.

All timestamps below use the shared UTC clock: `epoch_unix_ms` from each console is test start, save time is `epoch + round*5000 ms + total_ns`, and probe intervals are `start_unix_ns` through `start_unix_ns + total_ns`. The "then" window for each slow save is its latency window from scheduled due time through commit; the ±1 s check covers neighbouring probe cycles.

## Run summary

| Run | Mode | Local time | Saves | Saves >200 ms | p99 ms | Max ms | Gate |
|---:|---|---|---:|---:|---:|---:|---|
| 1 | normal checkpoints | 17:42:48-17:52:52 | 480 | 2 | 166.350 | 309.225 | Pass |
| 2 | parent passive checkpoints | 18:04:15-18:14:19 | 480 | 0 | 106.979 | 184.936 | Pass |
| 3 | normal checkpoints | 18:14:21-18:24:24 | 480 | 2 | 137.949 | 213.524 | Pass |
| 4 | parent passive checkpoints | 18:24:26-18:34:29 | 480 | 0 | 127.082 | 178.598 | Pass |

Every gate limit was met: p99 under 200 ms, max under 2,000 ms, zero reader errors and zero mixed reads. These are diagnostic runs; Issue 1 is accepted with a known risk (follow-up #9).

## Collisions with a save over 200 ms

Strictly over 200 ms total latency. Each overlapping probe cycle is shown as its time after test start, total time and flush time.

| Run | Writer | Round | Due s | File | Pieces | Total ms | Lock / write / commit ms | Overlapping probe cycle | Probe slow then? | Top I/O programs during the save (bytes/s) |
|---:|---:|---:|---:|---|---:|---:|---|---|---|---|
| 1 | 3 | 30 | 150 | `crates/core/flags/defs.rs` | 1,129 | 309.225 | 53.882 / 149.588 / 105.483 | cycle 621 at +150,082.6 ms: 1.007 ms total, 0.971 ms flush | No | `BackgroundDownload` 37.31 and 37.32 MB/s in the two overlapping 1 s samples (then `other` 16.50, `sqlite-contention` 18.42) |
| 1 | 0 | 85 | 425 | `crates/cli/src/pattern.rs` | 15 | 214.767 | 197.827 / 2.365 / 14.106 | cycle 1721 at +425,082.8 ms: 1.048 ms total, 0.967 ms flush | No | `BackgroundDownload` 35.68 and 34.19 MB/s in the two overlapping 1 s samples (then `sqlite-contention` 10.03 and 17.34) |
| 3 | 0 | 30 | 150 | `crates/globset/src/glob.rs` | 110 | 210.394 | 197.778 / 9.378 / 2.914 | cycle 620 at +150,025.9 ms: 0.920 ms total, 0.869 ms flush | No | `sqlite-contention` 22.36 MB/s (then `other` 10.01) |
| 3 | 1 | 30 | 150 | `crates/core/haystack.rs` | 13 | 213.524 | 210.197 / 1.961 / 1.034 | cycle 620 at +150,025.9 ms: 0.920 ms total, 0.869 ms flush | No | `sqlite-contention` 22.36 MB/s (then `other` 10.01) |

Runs 2 and 4 had no save over 200 ms. For every slow save the largest probe total within ±1 s was 1.401 ms (run 1 round 85), 1.136 ms (run 1 round 30), or 1.129 ms (run 3 round 30). **None of the four slow saves had a slow probe; the probe was at normal speed in every case.**

## Probe slow at other times

Probe cycles in each 600 s test window: 2,400. "Slow-save windows" are the slow-save latency windows above (two disjoint windows in run 1 and one window shared by two saves in run 3); probe cycles overlapping them are 2 in run 1 and 1 in run 3, and none were slow.

| Run | >20 ms slow cycles | >50 ms | >100 ms | Probe max total ms | Slow episodes | Slow during slow-save windows | Slow elsewhere | Main top-I/O program that second |
|---:|---:|---:|---:|---:|---|---:|---:|---|
| 1 | 1 / 2,400 (0.04%) | 0 | 0 | 48.809 | one cycle at +315.6 s | 0 | 1 (0.04%) | `BackgroundDownload` (450 of 601 one-second samples; `sqlite-contention` 108) |
| 2 | 24 / 2,400 (1.00%) | 14 | 4 | 184.645 | 24 cycles clustered +561.7 to +570.2 s | 0 | 24 (1.00%) | `sqlite-contention` (517 of 600; `MsMpEng` 31, `other` 21) |
| 3 | 1 / 2,400 (0.04%) | 0 | 0 | 24.975 | one cycle at +231.5 s | 0 | 1 (0.04%) | `sqlite-contention` (558 of 600) |
| 4 | 9 / 2,400 (0.38%) | 1 | 1 | 106.295 | 9 cycles clustered +249.7 to +260.4 s | 0 | 9 (0.38%) | `sqlite-contention` (505 of 600; `MsMpEng` 32, `other` 24) |

Probe normal distributions (test window): total p50 0.915-0.985 ms, p95 1.276-1.414 ms, p99 1.904-19.481 ms across runs; write p99 0.063-0.093 ms; flush p99 1.845-19.428 ms. All slow-probe episodes occurred outside slow-save windows and mostly in the two parent-checkpoint runs (33 of 35 slow cycles), where there were zero saves over 200 ms. During the run-2 slow episode, `sqlite-contention` was the top-I/O program in all 25 overlapping sample matches; in run 4 it was top in 8 of 9, with `System` top in one. In run 1, `BackgroundDownload` dominated I/O for three quarters of the whole run, including both slow saves, yet the probe was slow only once (at +315.6 s, where `BackgroundDownload` was also top I/O).

**Unproven.** These four runs show no coincidence between probe slowness and saves over 200 ms; the probe and the save path can stall or run slowly at different times. The probe measures one synchronous 4 KB overwrite/flush every 250 ms on D, not every disk operation, and these runs cannot isolate SQLite or drive-cache behaviour. Run 1 was separate from runs 2-4 and had a different background I/O mix (`BackgroundDownload`), so cross-run comparisons are only descriptive.
