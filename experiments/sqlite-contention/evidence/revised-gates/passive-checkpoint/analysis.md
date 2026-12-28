# Passive-checkpoint collision experiment: analysis
Tested on Windows on D, 2026-12-28, with the 4,343-piece corpus (209 files), 4 writers, 6 readers, 10-20 ms retry, and the `--passive-checkpoint` option. Both runs used `saves.csv` and `checkpoints.csv` copied from the run directory. Percentiles use the same nearest-rank method as the harness (`ceil(p*n/100)-1`, zero-based).
File size context: median file 3 pieces and 3405 bytes; p90 51 pieces and 50922 bytes. "Large" below means top-decile by either pieces or bytes (>= 51 pieces or >= 50922 bytes).

## run1
- Saves: 480; saves retried: 358; lock retry attempts: 2148; reader errors: 0; mixed reads: 0.
- Total latency p99: **2752.537 ms**; max: **5586.333 ms**. Gate: FAIL.
- Commits over 20 ms: **16**; commit max: **494.206 ms**; commit p99: 131.852 ms.
- Checkpoint calls: 858 (every 700 ms, start 0 to 599900 ms); busy calls: 0; largest log: **1192 frames / 4,882,432 bytes**; max checkpoint duration: 1654.733 ms.

### Collisions with a save over 200 ms

| Writer | Round | File | Pieces | Bytes | Large | Late ms | Lock ms | Write ms | Commit ms | Total ms | Retries | Checkpoint >=1 ms overlapping write/commit |
|---:|---:|---|---:|---:|---|---:|---:|---:|---:|---:|---:|---|
| 2 | 84 | `crates/matcher/src/lib.rs` | 112 | 73659 | yes | 0.7 | 5545.5 | 29.5 | 10.6 | 5586.3 | 365 | none |
| 1 | 84 | `crates/ignore/tests/gitignore_skip_bom.gitignore` | 1 | 57 | no | 0.8 | 5236.7 | 1.4 | 1.2 | 5240.1 | 339 | none |
| 0 | 84 | `crates/ignore/src/walk.rs` | 211 | 129005 | yes | 0.7 | 538.5 | 4570.2 | 74.7 | 5184.2 | 36 | call 602 at 421400 ms, 1654.7 ms, log 49/49, write 1654.7, commit 0.0 |
| 3 | 86 | `benchsuite/runs/2020-10-14-archlinux-frink/README.md` | 1 | 1043 | no | 0.6 | 2765.9 | 1.7 | 0.9 | 2769.1 | 178 | none |
| 0 | 86 | `benchsuite/runs/2016-12-24-archlinux-cheetah/raw.csv` | 3 | 17893 | no | 0.6 | 2746.0 | 4.6 | 1.3 | 2752.5 | 181 | none |
| 2 | 86 | `crates/globset/src/lib.rs` | 127 | 50922 | yes | 0.6 | 1286.9 | 1438.9 | 12.8 | 2739.2 | 84 | call 617 at 431900 ms, 131.0 ms, log 182/182, write 131.0, commit 0.0 |
| 1 | 86 | `crates/ignore/src/lib.rs` | 43 | 20381 | no | 0.5 | 0.0 | 1093.2 | 191.8 | 1285.5 | 0 | none |
| 2 | 89 | `crates/ignore/tests/gitignore_matched_path_or_any_parents_tests.gitignore` | 4 | 2861 | no | 0.3 | 1115.3 | 2.0 | 8.2 | 1125.7 | 71 | none |
| 1 | 89 | `crates/searcher/src/searcher/mod.rs` | 72 | 63284 | yes | 0.2 | 540.1 | 365.4 | 203.0 | 1108.8 | 35 | call 637 at 445900 ms, 94.1 ms, log 82/82, write 5.7, commit 88.4 |
| 2 | 85 | `crates/core/flags/doc/mod.rs` | 1 | 1122 | no | 586.4 | 0.0 | 0.9 | 1.3 | 588.6 | 0 | none |
| 3 | 27 | `crates/pcre2/LICENSE-MIT` | 1 | 1081 | no | 5.1 | 538.0 | 1.4 | 0.8 | 545.3 | 35 | none |
| 3 | 84 | `tests/json.rs` | 20 | 3790 | no | 0.7 | 0.1 | 503.8 | 34.5 | 539.1 | 0 | none |
| 1 | 85 | `crates/core/flags/defs.rs` | 1129 | 286017 | yes | 240.2 | 0.0 | 166.6 | 131.5 | 538.2 | 0 | none |
| 0 | 89 | `tests/macros.rs` | 3 | 1578 | no | 0.3 | 340.6 | 193.1 | 1.0 | 534.9 | 21 | none |
| 1 | 27 | `crates/core/logger.rs` | 8 | 2236 | no | 2.2 | 518.3 | 2.9 | 1.3 | 524.7 | 34 | none |
| 2 | 27 | `crates/cli/src/wtr.rs` | 15 | 5365 | no | 1.4 | 511.1 | 3.8 | 2.0 | 518.3 | 32 | none |
| 0 | 27 | `benchsuite/runs/2018-01-08-archlinux-cheetah/raw.csv` | 13 | 85302 | yes | 1.4 | 0.0 | 15.5 | 494.2 | 511.1 | 0 | none |
| 3 | 89 | `crates/regex/src/error.rs` | 10 | 3537 | no | 0.2 | 0.0 | 2.5 | 333.9 | 336.7 | 0 | none |
| 1 | 30 | `crates/core/haystack.rs` | 13 | 7832 | no | 0.6 | 260.1 | 2.8 | 2.4 | 266.0 | 17 | none |
| 3 | 30 | `crates/core/flags/defs.rs` | 1129 | 286017 | yes | 0.6 | 29.6 | 158.6 | 68.7 | 257.6 | 2 | none |
| 3 | 85 | `crates/ignore/tests/gitignore_skip_bom.rs` | 2 | 523 | no | 0.4 | 217.1 | 9.5 | 4.1 | 231.1 | 13 | none |
| 0 | 85 | `crates/cli/src/pattern.rs` | 15 | 5853 | no | 184.3 | 0.0 | 24.2 | 1.5 | 209.9 | 0 | none |

Slow saves: 22; large files: 7; checkpoint overlap >=1 ms during write/commit: 3.

### Commits over 20 ms

| Writer | Round | File | Pieces | Bytes | Large | Write ms | Commit ms | Total ms | Retries | Checkpoint >=1 ms overlapping write/commit |
|---:|---:|---|---:|---:|---|---:|---:|---:|---:|---|
| 0 | 27 | `benchsuite/runs/2018-01-08-archlinux-cheetah/raw.csv` | 13 | 85302 | yes | 15.5 | 494.2 | 511.1 | 0 | none |
| 3 | 89 | `crates/regex/src/error.rs` | 10 | 3537 | no | 2.5 | 333.9 | 336.7 | 0 | none |
| 1 | 89 | `crates/searcher/src/searcher/mod.rs` | 72 | 63284 | yes | 365.4 | 203.0 | 1108.8 | 35 | call 637 at 445900 ms, 94.1 ms, log 82/82, write 5.7, commit 88.4 |
| 1 | 86 | `crates/ignore/src/lib.rs` | 43 | 20381 | no | 1093.2 | 191.8 | 1285.5 | 0 | none |
| 3 | 82 | `fuzz/Cargo.toml` | 1 | 412 | no | 7.4 | 131.9 | 139.9 | 0 | none |
| 1 | 85 | `crates/core/flags/defs.rs` | 1129 | 286017 | yes | 166.6 | 131.5 | 538.2 | 0 | none |
| 0 | 84 | `crates/ignore/src/walk.rs` | 211 | 129005 | yes | 4570.2 | 74.7 | 5184.2 | 36 | call 602 at 421400 ms, 1654.7 ms, log 49/49, write 1654.7, commit 0.0 |
| 3 | 30 | `crates/core/flags/defs.rs` | 1129 | 286017 | yes | 158.6 | 68.7 | 257.6 | 2 | none |
| 2 | 97 | `benchsuite/runs/2016-09-20-ubuntu1604-ec2/README.SETUP` | 2 | 2452 | no | 1.9 | 46.0 | 48.5 | 0 | none |
| 2 | 7 | `crates/ignore/src/walk.rs` | 211 | 129005 | yes | 103.2 | 43.7 | 147.4 | 0 | none |
| 3 | 81 | `crates/ignore/src/types.rs` | 36 | 19759 | no | 39.9 | 39.3 | 80.0 | 0 | none |
| 3 | 57 | `crates/printer/src/standard.rs` | 191 | 163608 | yes | 57.4 | 34.6 | 109.4 | 1 | none |
| 3 | 84 | `tests/json.rs` | 20 | 3790 | no | 503.8 | 34.5 | 539.1 | 0 | none |
| 3 | 113 | `crates/regex/src/matcher.rs` | 56 | 40225 | yes | 8.8 | 24.3 | 33.6 | 0 | none |
| 3 | 87 | `benchsuite/runs/2016-09-22-archlinux-cheetah/summary` | 4 | 12624 | no | 34.0 | 22.4 | 56.9 | 0 | none |
| 1 | 24 | `crates/printer/src/standard.rs` | 191 | 163608 | yes | 51.0 | 22.3 | 93.5 | 1 | none |

### CPU and disk samples (once per second)

- Samples: 591 over 601.3 s; sample gap min 1.002 s, mean 1.019 s, max 1.583 s.
- CPU %: avg 34.9, p95 96.2, max 100.0.
- D: disk % time: avg 157.7, p95 1017.1, max 3174.0.
- D: read bytes/s: avg 23100050.5, p95 158226966.6, max 437660210.9.
- D: write bytes/s: avg 24021451.8, p95 116098217.8, max 385510533.6.
- D: current disk queue length: avg 1.3, p95 8.0, max 33.0.

## run2
- Saves: 480; saves retried: 359; lock retry attempts: 763; reader errors: 0; mixed reads: 0.
- Total latency p99: **179.002 ms**; max: **220.429 ms**. Gate: PASS.
- Commits over 20 ms: **10**; commit max: **101.421 ms**; commit p99: 33.699 ms.
- Checkpoint calls: 858 (every 700 ms, start 0 to 599900 ms); busy calls: 0; largest log: **781 frames / 3,198,976 bytes**; max checkpoint duration: 1565.096 ms.

### Collisions with a save over 200 ms

| Writer | Round | File | Pieces | Bytes | Large | Late ms | Lock ms | Write ms | Commit ms | Total ms | Retries | Checkpoint >=1 ms overlapping write/commit |
|---:|---:|---|---:|---:|---|---:|---:|---:|---:|---:|---:|---|
| 3 | 30 | `crates/core/flags/defs.rs` | 1129 | 286017 | yes | 0.3 | 50.5 | 139.3 | 30.3 | 220.4 | 3 | none |

Slow saves: 1; large files: 1; checkpoint overlap >=1 ms during write/commit: 0.

### Commits over 20 ms

| Writer | Round | File | Pieces | Bytes | Large | Write ms | Commit ms | Total ms | Retries | Checkpoint >=1 ms overlapping write/commit |
|---:|---:|---|---:|---:|---|---:|---:|---:|---:|---|
| 3 | 2 | `crates/ignore/src/pathutil.rs` | 11 | 6939 | no | 2.8 | 101.4 | 104.8 | 0 | none |
| 2 | 87 | `crates/printer/src/counter.rs` | 19 | 3434 | no | 6.0 | 65.7 | 72.0 | 0 | none |
| 2 | 25 | `crates/ignore/src/incremental.rs` | 72 | 56845 | yes | 12.5 | 40.1 | 52.9 | 0 | none |
| 1 | 46 | `crates/cli/src/decompress.rs` | 48 | 36864 | no | 5.8 | 35.6 | 41.8 | 0 | none |
| 0 | 86 | `benchsuite/runs/2016-12-24-archlinux-cheetah/raw.csv` | 3 | 17893 | no | 3.3 | 33.7 | 39.0 | 0 | none |
| 3 | 30 | `crates/core/flags/defs.rs` | 1129 | 286017 | yes | 139.3 | 30.3 | 220.4 | 3 | none |
| 3 | 75 | `Cargo.toml` | 2 | 3405 | no | 3.1 | 29.0 | 57.3 | 2 | none |
| 1 | 85 | `crates/core/flags/defs.rs` | 1129 | 286017 | yes | 130.7 | 25.9 | 167.4 | 1 | none |
| 1 | 29 | `crates/core/flags/lowargs.rs` | 63 | 31737 | yes | 59.1 | 23.9 | 98.8 | 1 | none |
| 1 | 112 | `crates/printer/src/standard.rs` | 191 | 163608 | yes | 57.3 | 22.5 | 80.0 | 0 | none |

### CPU and disk samples (once per second)

- Samples: 606 over 615.7 s; sample gap min 1.001 s, mean 1.018 s, max 1.440 s.
- CPU %: avg 34.7, p95 95.7, max 100.0.
- D: disk % time: avg 67.7, p95 234.2, max 2591.8.
- D: read bytes/s: avg 6699061.2, p95 21770231.3, max 418590238.9.
- D: write bytes/s: avg 17836289.8, p95 66172545.6, max 406274044.1.
- D: current disk queue length: avg 0.5, p95 1.0, max 32.0.

## Matching summary

- run1: slow commits remain (16 over 20 ms, max 494.206 ms). Slow save collisions fall in 6 of 120 rounds (22 saves over 200 ms). Three slow saves overlapped a checkpoint call of at least 1 ms during write or commit, and all three were also large files: walk.rs (1,654.7 ms checkpoint overlap in write), globset/lib.rs (131.0 ms), and searcher/mod.rs (94.1 ms across write and commit). Four more slow saves were large files with no checkpoint overlap (matcher/lib.rs as a lock waiter, raw.csv, and defs.rs in two rounds). The other 15 were neither large nor overlapping a checkpoint during their own write/commit: most were lock waiters behind a slow holder or late wakeups (late 184.3-586.4 ms), while three slow holders had no checkpoint overlap and were not large (tests/json.rs, ignore/src/lib.rs, regex/src/error.rs).
- run2: the only slow save was crates/core/flags/defs.rs (1,129 pieces, 286,017 bytes, large), 220.429 ms total with no checkpoint overlap; it matches a large file rather than a checkpoint. Slow commits remain (10 over 20 ms, max 101.421 ms), and none overlapped a checkpoint call; 5 were large files and 5 were not large.
- Both runs: 858 checkpoint calls, zero busy results, largest logs 1,192 and 781 frames. The idle/second checkpoint calls were usually fast, but a few checkpoint calls stalled for up to 1.65 s, and run1 had much heavier disk load than run2 (p95 disk time 1,017% vs 234%). The cause of those stalls is unproven.
