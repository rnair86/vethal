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
