import csv
import math
import pathlib
import re
import sys

directory = pathlib.Path(sys.argv[1])
for name, expected_queries in [('bulk', 2700), ('everyday', 72000), ('collisions', 36000)]:
    log = (directory / f'{name}.txt').read_text()
    rows = list(csv.DictReader((directory / f'{name}.csv').open(newline='')))
    totals = []
    retried = 0
    without_retry = [0, 0]
    with_retry = [0, 0]
    for row in rows:
        total = int(row['total_ns'])
        assert total == sum(int(row[key]) for key in ('late_ns','lock_ns','queue_ns','write_ns','commit_ns'))
        attempts = int(row['retry_attempts'])
        retried += attempts > 0
        totals.append(total)
        counts = with_retry if attempts else without_retry
        counts[0] += total >= 200_000_000
        counts[1] += total >= 2_000_000_000
    summary = re.search(r'saves=(\d+) queries=(\d+) reader_errors=(\d+) mixed_reads=(\d+) retries=(\d+)', log)
    saves, queries, errors, mixed, attempts = map(int, summary.groups())
    assert saves == len(rows) and queries == expected_queries
    if name in ('bulk','collisions'):
        assert saves == {'bulk':1800,'collisions':480}[name]
    assert f'saves_retried={retried}\n' in log
    for key in ('late_ns','lock_ns','queue_ns','write_ns','commit_ns','total_ns'):
        ordered = sorted(int(row[key]) for row in rows)
        a,b,c,d = (ordered[math.ceil(p * saves / 100)-1] for p in (50,95,99,100))
        assert f'{key} p50={a} p95={b} p99={c} max={d}\n' in log
    totals.sort()
    rank = math.ceil(.99*saves)
    p99, maximum = totals[rank-1], totals[-1]
    passed = not errors and not mixed and (maximum < 5_000_000_000 if name == 'bulk' else p99 < 200_000_000 and maximum < 2_000_000_000)
    assert f'exit={0 if passed else 1}' in log
    print(f'{name}: {saves} saves, {queries} queries, {retried} saves retried, {attempts} lock retries, {errors} errors, {mixed} mixed; p99 {p99/1e6:.3f} ms, max {maximum/1e6:.3f} ms, {"PASS" if passed else "FAIL"}')
    print(f'  counts >=200 ms and >=2 s: retried {with_retry}, other {without_retry}; p99 allows {saves-rank} saves at or above 200 ms')
