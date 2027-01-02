import re
import sqlite3
import random
import subprocess
import time

repo = r"D:\Projects\Vethal\.worktrees\Vethal\issue-25-ranking"
old_src = subprocess.check_output(
    ["git", "-C", repo, "show", "4733ce2:crates/vethal-sqlite/src/search.rs"],
    text=True,
)
new_src = open(
    repo + r"\crates\vethal-sqlite\src\search.rs", encoding="utf8"
).read()
schema_src = open(
    repo + r"\crates\vethal-sqlite\src\schema.rs", encoding="utf8"
).read()
old_q = dict(re.findall(r'const (\w+_SQL): &str = "(.*?)";', old_src, re.S))
new_q = dict(re.findall(r'const (\w+_SQL): &str = "(.*?)";', new_src, re.S))
ddl = re.search(r'SCHEMA_SQL: &str = r#"(.*?)"#', schema_src, re.S).group(1)


def median_ms(conn, sql, params):
    times = []
    rows = []
    for _ in range(5):
        start = time.perf_counter()
        rows = conn.execute(sql, params).fetchall()
        times.append((time.perf_counter() - start) * 1000)
    return sorted(times)[2], rows


for n in (3000, 10000):
    random.seed(1)
    conn = sqlite3.connect(":memory:")
    conn.executescript(ddl)
    words = [f"w{i}" for i in range(5000)]
    for i in range(n):
        file_id = i // 20 + 1
        rel = f"src/m{file_id % 50}/f{file_id}.rs"
        if i % 20 == 0:
            conn.execute(
                "insert into files values(?,?,?,?,?,?,?,?)",
                (file_id, rel, "x", 1, 1, "rust", 0, 1),
            )
        roll = random.random()
        tail = "new" if roll < 0.05 else (f"get_{i}" if roll < 0.25 else f"fn_{i}")
        name = f"Type{i // 5}::{tail}"
        code = " ".join(random.choices(words, k=80)) + (
            " new" if random.random() < 0.4 else ""
        ) + " self fn"
        conn.execute(
            "insert into chunks values(?,?,?,?,?,?,?,?,?,?,?,?,?)",
            (
                i + 1,
                file_id,
                name,
                tail,
                None,
                "method",
                i % 20 * 10 + 1,
                i % 20 * 10 + 9,
                None,
                None,
                None,
                80,
                b"",
            ),
        )
        conn.execute("insert into chunk_bodies values(?,?)", (i + 1, code))
        conn.execute(
            "insert into chunks_fts(rowid,rel_path,symbol_name,tokenized_code) values(?,?,?,?)",
            (i + 1, rel, name, code),
        )
        conn.execute(
            "insert into names_fts(rowid,symbol_name) values(?,?)", (i + 1, name)
        )
    conn.commit()
    for label, key, params in [
        ("ExactShort new", "EXACT_SHORT_ROWS_SQL", ("new", None, 5, 10, '"new"')),
        ("PartialName Typ", "PARTIAL_ROWS_SQL", ('"Typ"', None, 5, 10, '"Typ"')),
        ("OtherNames Typ", "OTHER_NAMES_SQL", ('"Typ"', None)),
    ]:
        old_ms, old_rows = median_ms(conn, old_q[key], params)
        new_ms, new_rows = median_ms(conn, new_q[key], params)
        print(
            f"N={n} {label}: old={old_ms:.1f}ms rows={len(old_rows)} "
            f"fixed={new_ms:.1f}ms rows={len(new_rows)} "
            f"identical_rows={old_rows == new_rows}"
        )
