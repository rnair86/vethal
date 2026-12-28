use rand::{Rng, SeedableRng, rngs::StdRng};
use rusqlite::{Connection, params};
use std::{
    collections::BTreeMap,
    env,
    fs::{self, File},
    io::{BufWriter, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    thread::sleep,
    time::{Duration, Instant, SystemTime},
};
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
fn paths(args: &[String]) -> Result<(PathBuf, PathBuf)> {
    let [flag, dir, input, file] = args else {
        return Err("expected --work-dir DIR --corpus JSONL".into());
    };
    if flag != "--work-dir" || !Path::new(dir).is_dir() {
        return Err("expected existing --work-dir directory".into());
    }
    if input != "--corpus" || !Path::new(file).is_file() {
        return Err("expected existing --corpus file".into());
    }
    Ok((dir.into(), file.into()))
}
fn percentile(sorted: &[u64], p: usize) -> u64 {
    sorted[(sorted.len() * p).div_ceil(100) - 1]
}
fn delay() -> u64 {
    rand::random_range(10..=20)
}

type Source = (String, Vec<(String, String)>);
fn corpus(path: &Path) -> Result<Vec<Source>> {
    let mut files = BTreeMap::new();
    for line in fs::read_to_string(path)?.lines() {
        let [name, symbol, code]: [String; 3] = serde_json::from_str(line)?;
        files
            .entry(name)
            .or_insert_with(Vec::new)
            .push((symbol.trim().to_owned(), code));
    }
    if files.len() < 50 {
        return Err("need at least 50 files".into());
    }
    Ok(files.into_iter().collect())
}
fn connect(dir: &Path) -> Result<Connection> {
    let db = Connection::open_with_flags(
        dir.join("index.db"),
        rusqlite::OpenFlags::SQLITE_OPEN_READ_WRITE,
    )?;
    db.execute_batch(
        "PRAGMA busy_timeout=5000; PRAGMA synchronous=NORMAL; PRAGMA foreign_keys=ON;",
    )?;
    Ok(db)
}
fn save(
    db: &mut Connection,
    id: usize,
    (path, pieces): &Source,
    generation: usize,
) -> Result<(Instant, Instant, Instant)> {
    let writing = Instant::now();
    let tx = db.transaction()?;
    for table in ["chunks_fts", "names_fts"] {
        tx.execute(
            &format!(
                "DELETE FROM {table} WHERE rowid IN (SELECT chunk_id FROM chunks WHERE file_id=?)"
            ),
            [id as i64],
        )?;
    }
    tx.execute("DELETE FROM files WHERE file_id=?", [id as i64])?;
    tx.execute(
        "INSERT INTO files(file_id,rel_path,sha256,size,mtime_ns,indexed_at) VALUES(?,?,'',0,0,?)",
        params![id as i64, path, generation as i64],
    )?;
    for (sym, code) in pieces {
        tx.execute("INSERT INTO chunks(file_id,symbol_name,symbol_tail,chunk_kind,start_line,end_line,token_count) VALUES(?,?,?,'piece',1,1,0)",params![id as i64,sym,sym.rsplit("::").next()])?;
        let key = tx.last_insert_rowid();
        tx.execute(
            "INSERT INTO chunk_bodies VALUES(?,?)",
            params![key, format!("{generation}:{code}")],
        )?;
        tx.execute(
            "INSERT INTO chunks_fts(rowid,rel_path,symbol_name,tokenized_code) VALUES(?,?,?,?)",
            params![key, path, sym, format!("benchfile{id} {code}")],
        )?;
        tx.execute(
            "INSERT INTO names_fts(rowid,symbol_name) VALUES(?,?)",
            params![key, sym],
        )?;
    }
    let committing = Instant::now();
    tx.commit()?;
    Ok((writing, committing, Instant::now()))
}
fn consistent(db: &Connection, id: usize, count: usize) -> Result<bool> {
    Ok(db.query_row(
        "SELECT count(*)=?1 AND min(substr(code,1,length(indexed_at)+1)=indexed_at||':')
FROM chunks_fts JOIN chunks c ON c.chunk_id=chunks_fts.rowid
JOIN chunk_bodies USING(chunk_id) JOIN files f USING(file_id)
WHERE chunks_fts MATCH ?2 AND c.file_id=?3",
        params![
            count as i64,
            format!("tokenized_code:benchfile{id}"),
            id as i64
        ],
        |r| r.get(0),
    )?)
}

#[test]
fn thresholds() {
    assert!(passes(199999, 1999999, 0, 0));
    assert!(!passes(200000, 500000, 0, 0));
    assert!(!passes(100000, 2000000, 0, 0));
    assert!(!passes(1, 2, 1, 0));
    assert!(!passes(1, 2, 0, 1));
}
#[test]
fn held() -> Result<()> {
    fs::create_dir_all("target")?;
    let path = "target/held.lock";
    let guard = File::create(path)?;
    guard.lock()?;
    let second = File::options().write(true).open(path)?;
    let mut db = Connection::open_in_memory()?;
    db.execute_batch(include_str!("../schema.sql"))?;
    let files: Vec<Source> = (0..50)
        .map(|i| (i.to_string(), vec![("abc".into(), "code".into())]))
        .collect();
    let start = Instant::now();
    let release = std::thread::spawn(move || {
        sleep(Duration::from_millis(80));
        drop(guard)
    });
    let (retries, times) = save_files(&mut db, &second, &files, (0, 1, 50), start)?;
    assert!(retries > 0);
    assert_eq!(times.len(), 50);
    for [late, lock, queue, write, commit, total, attempts] in &times {
        assert!(*attempts > 0);
        assert!(*lock >= 10_000_000);
        assert_eq!(late + lock + queue + write + commit, *total);
        assert!(*write > 0 && *commit > 0);
    }
    assert!(times[49][2] >= times[0][3] + times[0][4]);
    assert!(start.elapsed() >= Duration::from_millis(80));
    release.join().unwrap();
    Ok(())
}
fn passes(p99: u64, max: u64, errors: u64, mixed: u64) -> bool {
    p99 < 200000 && max < 2000000 && errors == 0 && mixed == 0
}
fn acquire(file: &File) -> Result<u64> {
    let mut retries = 0;
    loop {
        match file.try_lock() {
            Ok(()) => return Ok(retries),
            Err(fs::TryLockError::WouldBlock) => {
                sleep(Duration::from_millis(delay()));
                retries += 1;
            }
            Err(e) => return Err(e.into()),
        }
    }
}
fn wait(start: Instant, ms: u64) {
    sleep((start + Duration::from_millis(ms)).saturating_duration_since(Instant::now()));
}
#[derive(Clone, Copy, PartialEq)]
enum Workload {
    Legacy,
    Bulk,
    Everyday,
    Collisions,
}
impl Workload {
    fn parse(name: &str) -> Result<Self> {
        match name {
            "legacy" => Ok(Self::Legacy),
            "bulk" => Ok(Self::Bulk),
            "everyday" => Ok(Self::Everyday),
            "collisions" => Ok(Self::Collisions),
            _ => Err("expected workload bulk, everyday or collisions".into()),
        }
    }
    fn duration_ms(self) -> u64 {
        match self {
            Self::Everyday => 1_200_000,
            Self::Collisions => 600_000,
            _ => 45_000,
        }
    }
    fn files_per_save(self) -> usize {
        match self {
            Self::Legacy | Self::Bulk => 50,
            _ => 1,
        }
    }
    fn schedule(self, slot: usize, file_count: usize) -> Vec<(u64, usize)> {
        const SEED: u64 = 20261228;
        match self {
            Self::Legacy | Self::Bulk => (0..9)
                .map(|round| (round as u64 * 5000, ((round * 4 + slot) * 50) % file_count))
                .collect(),
            Self::Collisions => {
                let mut rng = StdRng::seed_from_u64(SEED);
                (0..120)
                    .map(|round| {
                        let files = rand::seq::index::sample(&mut rng, file_count, 4);
                        (round * 5000, files.index(slot))
                    })
                    .collect()
            }
            Self::Everyday => {
                let mut rng = StdRng::seed_from_u64(SEED + slot as u64);
                let mut due = 0;
                let mut schedule = Vec::new();
                loop {
                    due += rng.random_range(2000..=8000);
                    if due >= self.duration_ms() {
                        break;
                    }
                    schedule.push((due, rng.random_range(0..file_count)));
                }
                schedule
            }
        }
    }
    fn passes(self, p99: u64, max: u64, errors: u64, mixed: u64) -> bool {
        if self == Self::Bulk {
            max < 5_000_000 && errors == 0 && mixed == 0
        } else {
            passes(p99, max, errors, mixed)
        }
    }
}

fn worker(
    role: &str,
    dir: &Path,
    files: &[Source],
    slot: usize,
    epoch: u64,
    workload: Workload,
) -> Result<()> {
    let remaining =
        (SystemTime::UNIX_EPOCH + Duration::from_millis(epoch)).duration_since(SystemTime::now())?;
    let start = Instant::now() + remaining;
    let mut times = vec![];
    let (mut errors, mut mixed, mut retries, mut queries) = (0u64, 0u64, 0u64, 0u64);
    if role == "writer" {
        let mut db = writer_db(dir, &env::var("VETHAL_BENCH_RUN")?)?;
        if env::var("VETHAL_BENCH_CHECKPOINT")
            .map(|v| v == "1")
            .unwrap_or(false)
        {
            db.execute_batch("PRAGMA wal_autocheckpoint=0;")?;
        }
        let lock = File::options().write(true).open(dir.join("sync.lock"))?;
        for (round, (ms, file)) in workload.schedule(slot, files.len()).into_iter().enumerate() {
            wait(start, ms);
            let (attempts, samples) = save_files(
                &mut db,
                &lock,
                files,
                (file, round * 4 + slot + 1, workload.files_per_save()),
                start + Duration::from_millis(ms),
            )?;
            retries += attempts;
            times.extend(samples);
        }
    } else {
        for i in 0..(workload.duration_ms() / 100) as usize {
            wait(start, i as u64 * 100);
            queries += 1;
            let index = (i * 6 + slot) % files.len();
            match connect(dir).and_then(|db| consistent(&db, index + 1, files[index].1.len())) {
                Ok(true) => (),
                Ok(false) => mixed += 1,
                Err(e) => {
                    eprintln!("reader {slot} query {i}: {e}");
                    errors += 1;
                }
            }
        }
        wait(start, workload.duration_ms());
    }
    println!(
        "{}",
        serde_json::to_string(&(times, errors, mixed, retries, queries))?
    );
    Ok(())
}

fn writer_count(args: &[String]) -> Result<(usize, &[String])> {
    if let [flag, count, rest @ ..] = args
        && flag == "--writers"
    {
        return match count.as_str() {
            "1" => Ok((1, rest)),
            "4" => Ok((4, rest)),
            _ => Err("--writers must be 1 or 4".into()),
        };
    }
    Ok((4, args))
}
fn checkpoint_option(args: &[String]) -> (bool, &[String]) {
    match args.split_first() {
        Some((flag, rest)) if flag == "--passive-checkpoint" => (true, rest),
        _ => (false, args),
    }
}
const CHECKPOINT_INTERVAL_MS: u64 = 700;
fn checkpoint_loop(dir: &Path, start: Instant, duration_ms: u64) -> Result<(u64, u64, u64)> {
    let db = Connection::open_with_flags(
        dir.join("index.db"),
        rusqlite::OpenFlags::SQLITE_OPEN_READ_WRITE,
    )?;
    db.execute_batch("PRAGMA busy_timeout=0;")?;
    let page_size: u64 = db.query_row("PRAGMA page_size", [], |r| r.get::<_, i64>(0))? as u64;
    let mut csv = BufWriter::new(File::create(dir.join("checkpoints.csv"))?);
    writeln!(
        csv,
        "call,start_ms,duration_ns,busy,log,checkpointed,log_bytes,largest_log_bytes"
    )?;
    csv.flush()?;
    let mut calls = 0u64;
    let mut largest_pages = 0u64;
    let mut due = 0u64;
    while due < duration_ms {
        wait(start, due);
        let call_start = Instant::now();
        let start_ms = call_start.saturating_duration_since(start).as_millis() as u64;
        let (busy, log, checkpointed): (i64, i64, i64) =
            db.query_row("PRAGMA wal_checkpoint(PASSIVE)", [], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?))
            })?;
        let duration_ns = call_start.elapsed().as_nanos() as u64;
        let pages = log.max(0) as u64;
        largest_pages = largest_pages.max(pages);
        writeln!(
            csv,
            "{calls},{start_ms},{duration_ns},{busy},{log},{checkpointed},{},{}",
            pages * page_size,
            largest_pages * page_size
        )?;
        csv.flush()?;
        calls += 1;
        due += CHECKPOINT_INTERVAL_MS;
    }
    csv.flush()?;
    Ok((calls, largest_pages, largest_pages * page_size))
}
fn main() -> Result<()> {
    let args: Vec<_> = env::args().skip(1).collect();
    if let [role, dir, input, slot, epoch, workload] = args.as_slice()
        && matches!(role.as_str(), "writer" | "reader")
    {
        return worker(
            role,
            Path::new(dir),
            &corpus(Path::new(input))?,
            slot.parse()?,
            epoch.parse()?,
            Workload::parse(workload)?,
        );
    }
    let (name, args) = if let [flag, name, rest @ ..] = args.as_slice()
        && flag == "--workload"
    {
        (name.as_str(), rest)
    } else {
        ("legacy", args.as_slice())
    };
    let workload = Workload::parse(name)?;
    let (writers, args) = writer_count(args)?;
    let (passive_checkpoint, args) = checkpoint_option(args);
    if workload != Workload::Legacy && writers != 4 {
        return Err("revised workloads require four writers".into());
    }
    let (root, input) = paths(args)?;
    let files = corpus(&input)?;
    let dir = root.join(format!(
        "run-{}",
        SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)?
            .as_nanos()
    ));
    fs::create_dir(&dir)?;
    File::create_new(dir.join("sync.lock"))?;
    File::create_new(dir.join("index.db"))?;
    let mut db = connect(&dir)?;
    let mode: String = db.query_row("PRAGMA journal_mode=WAL", [], |r| r.get(0))?;
    if mode != "wal" {
        return Err("WAL unavailable".into());
    }
    db.execute_batch(include_str!("../schema.sql"))?;
    let run = rand::random::<u128>().to_string();
    db.execute("INSERT INTO index_meta VALUES('benchmark',?)", [&run])?;
    for (i, file) in files.iter().enumerate() {
        save(&mut db, i + 1, file, 0)?;
    }
    println!(
        "SQLite {} WAL files={} pieces={}",
        rusqlite::version(),
        files.len(),
        files.iter().map(|f| f.1.len()).sum::<usize>()
    );
    let epoch = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)?
        .as_millis()
        + 3000;
    println!("epoch_unix_ms={epoch}");
    let start = Instant::now()
        + (SystemTime::UNIX_EPOCH + Duration::from_millis(u64::try_from(epoch)?))
            .duration_since(SystemTime::now())?;
    let mut children = vec![];
    for (role, n) in [("writer", writers), ("reader", 6)] {
        for slot in 0..n {
            let mut command = Command::new(env::current_exe()?);
            command
                .env("VETHAL_BENCH_RUN", &run)
                .arg(role)
                .arg(&dir)
                .arg(&input)
                .arg(slot.to_string())
                .arg(epoch.to_string())
                .arg(name)
                .stdout(Stdio::piped());
            if passive_checkpoint {
                command.env("VETHAL_BENCH_CHECKPOINT", "1");
            }
            launch(&mut children, &mut command)?;
        }
    }
    let checkpoints = if passive_checkpoint {
        let dir = dir.clone();
        let duration_ms = workload.duration_ms();
        Some(std::thread::spawn(move || {
            checkpoint_loop(&dir, start, duration_ms).map_err(|e| e.to_string())
        }))
    } else {
        None
    };
    let results: Vec<_> = children
        .into_iter()
        .map(|child| child.wait_with_output())
        .collect();
    if let Some(handle) = checkpoints {
        let (calls, max_pages, max_bytes) =
            handle.join().map_err(|_| "checkpoint thread panicked")??;
        println!(
            "passive_checkpoints={calls} max_log_frames={max_pages} max_log_bytes={max_bytes}"
        );
    }
    db.execute("DELETE FROM index_meta WHERE key='benchmark'", [])?;
    let path = dir.join("saves.csv");
    println!("workload={name} writers={writers} raw={}", path.display());
    let saves = (0..writers)
        .map(|slot| workload.schedule(slot, files.len()).len() * workload.files_per_save())
        .sum();
    let queries = workload.duration_ms() / 100 * 6;
    report_workload(results, workload, saves, queries, File::create_new(path)?)
}
#[cfg(test)]
fn report(
    results: Vec<std::io::Result<std::process::Output>>,
    writers: usize,
    csv: impl std::io::Write,
) -> Result<()> {
    report_workload(results, Workload::Legacy, writers * 450, 2700, csv)
}
fn report_workload(
    results: Vec<std::io::Result<std::process::Output>>,
    workload: Workload,
    expected_saves: usize,
    expected_queries: u64,
    mut csv: impl std::io::Write,
) -> Result<()> {
    let mut all = Vec::new();
    let (mut errors, mut mixed, mut retries, mut queries) = (0, 0, 0, 0);
    writeln!(
        csv,
        "writer,round,position,late_ns,lock_ns,queue_ns,write_ns,commit_ns,total_ns,retry_attempts"
    )?;
    for (slot, result) in results.into_iter().enumerate() {
        let output = result?;
        if !output.status.success() {
            return Err("child failed".into());
        }
        let (times, e, m, r, q): (Vec<Sample>, u64, u64, u64, u64) =
            serde_json::from_slice(&output.stdout)?;
        for (i, [late, lock, queue, write, commit, total, attempts]) in times.iter().enumerate() {
            writeln!(
                csv,
                "{slot},{},{},{late},{lock},{queue},{write},{commit},{total},{attempts}",
                i / workload.files_per_save(),
                i % workload.files_per_save()
            )?;
        }
        all.extend(times);
        errors += e;
        mixed += m;
        retries += r;
        queries += q;
    }
    if all.len() != expected_saves || queries != expected_queries {
        return Err("incomplete workload".into());
    }
    csv.flush()?;
    println!(
        "saves_retried={}",
        all.iter().filter(|row| row[6] > 0).count()
    );
    println!(
        "saves={} queries={queries} reader_errors={errors} mixed_reads={mixed} retries={retries}",
        all.len()
    );
    for (column, name) in ["late", "lock", "queue", "write", "commit", "total"]
        .iter()
        .enumerate()
    {
        let mut values: Vec<_> = all.iter().map(|row| row[column]).collect();
        values.sort_unstable();
        let [p50, p95, p99, max] = [50, 95, 99, 100].map(|p| percentile(&values, p));
        println!("{name}_ns p50={p50} p95={p95} p99={p99} max={max}");
        if *name == "total" && !workload.passes(p99 / 1000, max / 1000, errors, mixed) {
            return Err("contention gate failed".into());
        }
    }
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn missing_paths() {
        assert!(paths(&[]).is_err());
        for (a, b) in [("--wrong", "--corpus"), ("--work-dir", "--wrong")] {
            assert!(paths(&[a.into(), ".".into(), b.into(), "Cargo.toml".into()]).is_err());
        }
        for (dir, file) in [("target/missing", "Cargo.toml"), ("target", "missing")] {
            assert!(
                paths(&[
                    "--work-dir".into(),
                    dir.into(),
                    "--corpus".into(),
                    file.into()
                ])
                .is_err()
            );
        }
    }
    #[test]
    fn ranks() {
        let a: Vec<_> = (1..=101).collect();
        assert_eq!(percentile(&a, 99), 100);
        assert_eq!(percentile(&a, 50), 51);
    }
    #[test]
    fn bounds() {
        for _ in 0..1000 {
            assert!((10..=20).contains(&delay()));
        }
    }
    #[test]
    fn checkpoint_flag() {
        let on = vec!["--passive-checkpoint".to_string(), "--work-dir".to_string()];
        let (enabled, rest) = checkpoint_option(&on);
        assert!(enabled);
        assert_eq!(rest, ["--work-dir"]);
        let off = vec!["--work-dir".to_string()];
        assert!(!checkpoint_option(&off).0);
        assert_eq!(checkpoint_option(&off).1, ["--work-dir"]);
    }
}
#[test]
fn passive_checkpoint_log() -> Result<()> {
    fs::create_dir_all("target")?;
    let dir = Path::new("target").join(format!("checkpoint-{}", rand::random::<u64>()));
    fs::create_dir(&dir)?;
    File::create_new(dir.join("index.db"))?;
    let db = connect(&dir)?;
    db.query_row("PRAGMA journal_mode=WAL", [], |r| r.get::<_, String>(0))?;
    db.execute_batch("CREATE TABLE t(x); INSERT INTO t VALUES(1);")?;
    let (calls, max_pages, max_bytes) = checkpoint_loop(&dir, Instant::now(), 1)?;
    drop(db);
    assert_eq!(calls, 1);
    assert!(max_pages > 0);
    assert!(max_bytes > 0);
    let text = fs::read_to_string(dir.join("checkpoints.csv"))?;
    assert_eq!(
        text.lines().next(),
        Some("call,start_ms,duration_ns,busy,log,checkpointed,log_bytes,largest_log_bytes")
    );
    assert_eq!(text.lines().count(), 2);
    assert!(text.lines().last().unwrap().split(',').count() == 8);
    Ok(())
}
#[test]
fn replacement() -> Result<()> {
    let mut db = Connection::open_in_memory()?;
    db.execute_batch("PRAGMA foreign_keys=ON;")?;
    db.execute_batch(include_str!("../schema.sql"))?;
    let file = ("a".into(), vec![("abc".into(), "old".into()); 2]);
    save(&mut db, 1, &file, 0)?;
    save(&mut db, 1, &file, 1)?;
    assert!(consistent(&db, 1, 2)?);
    assert!(!consistent(&db, 1, 1)?);
    for table in ["chunks_fts", "names_fts"] {
        assert_eq!(
            db.query_row(&format!("SELECT count(*) FROM {table}"), [], |r| r
                .get::<_, i64>(0))?,
            2
        );
    }
    db.execute("UPDATE chunk_bodies SET code='0:old' WHERE chunk_id=3", [])?;
    assert!(!consistent(&db, 1, 2)?);
    Ok(())
}
#[test]
fn rejects_unrelated_database() -> Result<()> {
    fs::create_dir_all("target")?;
    let dir = Path::new("target").join(format!("guard-{}", rand::random::<u64>()));
    fs::create_dir(&dir)?;
    File::create_new(dir.join("sync.lock"))?;
    assert!(writer_db(&dir, "new").is_err());
    assert!(!dir.join("index.db").exists());
    File::create_new(dir.join("index.db"))?;
    let db = connect(&dir)?;
    db.execute_batch(include_str!("../schema.sql"))?;
    assert!(writer_db(&dir, "new").is_err());
    db.execute("INSERT INTO index_meta VALUES('benchmark','new')", [])?;
    assert!(writer_db(&dir, "old").is_err());
    writer_db(&dir, "new")?;
    Ok(())
}

fn writer_db(dir: &Path, run: &str) -> Result<Connection> {
    let db = connect(dir)?;
    db.query_row(
        "SELECT 1 FROM index_meta WHERE key='benchmark' AND value=?",
        [run],
        |_| Ok(()),
    )?;
    Ok(db)
}
#[test]
fn minimum_corpus() -> Result<()> {
    fs::create_dir_all("target")?;
    let path = Path::new("target/min.jsonl");
    let rows = (0..49)
        .map(|i| format!("[\"{i}\",\"s\",\"c\"]\n"))
        .collect::<String>();
    fs::write(path, format!("{rows}[\"0\",\"s\",\"c\"]"))?;
    assert!(corpus(path).is_err());
    fs::write(path, format!("{rows}[\"49\",\"s\",\"c\"]"))?;
    assert_eq!(corpus(path)?.len(), 50);
    Ok(())
}
#[test]
fn launch_failure() -> Result<()> {
    let mut children = vec![];
    launch(
        &mut children,
        Command::new(env::current_exe()?)
            .arg("--list")
            .stdout(Stdio::null()),
    )?;
    assert!(launch(&mut children, &mut Command::new("target/nonexistent.exe")).is_err());
    assert!(children[0].try_wait()?.is_some());
    Ok(())
}

fn launch(children: &mut Vec<std::process::Child>, command: &mut Command) -> Result<()> {
    match command.spawn() {
        Ok(child) => children.push(child),
        Err(error) => {
            for child in children {
                let _ = child.kill();
                let _ = child.wait();
            }
            return Err(error.into());
        }
    }
    Ok(())
}
// Nanoseconds, in CSV order after writer, round and position.
type Sample = [u64; 7];
fn sample(
    scheduled: Instant,
    attempt: Instant,
    acquired: Instant,
    writing: Instant,
    committing: Instant,
    done: Instant,
    retries: u64,
) -> Sample {
    let [late, lock, queue, write, commit, total] = [
        attempt - scheduled,
        acquired - attempt,
        writing - acquired,
        committing - writing,
        done - committing,
        done - scheduled,
    ]
    .map(|d| d.as_nanos() as u64);
    [late, lock, queue, write, commit, total, retries]
}
fn save_files(
    db: &mut Connection,
    lock: &File,
    files: &[Source],
    batch: (usize, usize, usize),
    scheduled: Instant,
) -> Result<(u64, Vec<Sample>)> {
    let (first_file, generation, count) = batch;
    let attempt = Instant::now();
    let retries = acquire(lock)?;
    let acquired = Instant::now();
    let mut times = Vec::with_capacity(count);
    for i in 0..count {
        let index = (first_file + i) % files.len();
        let (writing, committing, done) = save(db, index + 1, &files[index], generation)?;
        times.push(sample(
            scheduled, attempt, acquired, writing, committing, done, retries,
        ));
    }
    lock.unlock()?;
    Ok((retries, times))
}
#[test]
fn incomplete_or_failed_child() -> Result<()> {
    let mut failed = Command::new(env::current_exe()?)
        .arg("--invalid-test-option")
        .output()?;
    assert!(!failed.status.success());
    let sample = |n: usize, q: u64| serde_json::to_vec(&(vec![[1u64; 7]; n], 0, 0, 0, q)).unwrap();
    failed.stdout = sample(1800, 2700);
    assert_eq!(
        report(vec![Ok(failed)], 4, std::io::sink())
            .unwrap_err()
            .to_string(),
        "child failed"
    );
    for (n, q) in [
        (1799, 2700),
        (1800, 2699),
        (1800, 2700),
        (1801, 2700),
        (1800, 2701),
    ] {
        let output = std::process::Output {
            status: Default::default(),
            stdout: sample(n, q),
            stderr: vec![],
        };
        assert_eq!(
            report(vec![Ok(output)], 4, std::io::sink()).is_ok(),
            (n, q) == (1800, 2700)
        );
    }
    Ok(())
}

#[test]
fn one_writer() -> Result<()> {
    for (args, n) in [
        (vec![], 4),
        (vec!["--writers", "1"], 1),
        (vec!["--writers", "4"], 4),
    ] {
        let args: Vec<String> = args.into_iter().map(String::from).collect();
        assert_eq!(writer_count(&args)?.0, n);
    }
    assert!(writer_count(&["--writers".into(), "2".into()]).is_err());
    let mut csv = vec![];
    let output = std::process::Output {
        status: Default::default(),
        stdout: serde_json::to_vec(&(vec![[1u64, 2, 3, 4, 5, 15, 0]; 450], 0, 0, 0, 2700))?,
        stderr: vec![],
    };
    report(vec![Ok(output)], 1, &mut csv)?;
    let text = String::from_utf8(csv)?;
    assert_eq!(text.lines().count(), 451);
    assert_eq!(text.lines().last(), Some("0,8,49,1,2,3,4,5,15,0"));
    Ok(())
}
#[test]
fn gate_uses_total_nanoseconds() -> Result<()> {
    for total in [199_999_999u64, 200_000_000] {
        let row = [0, 100_000_000, 0, 90_000_000, total - 190_000_000, total, 0];
        let output = std::process::Output {
            status: Default::default(),
            stdout: serde_json::to_vec(&(vec![row; 450], 0, 0, 0, 2700))?,
            stderr: vec![],
        };
        let result = report(vec![Ok(output)], 1, std::io::sink());
        if total == 200_000_000 {
            assert_eq!(result.unwrap_err().to_string(), "contention gate failed");
        } else {
            result?;
        }
    }
    Ok(())
}
#[test]
fn phase_columns_and_writer_ids() -> Result<()> {
    let start = Instant::now();
    let at = |ns| start + Duration::from_nanos(ns);
    let row = sample(start, at(1), at(3), at(6), at(10), at(15), 7);
    assert_eq!(row, [1, 2, 3, 4, 5, 15, 7]);
    let mut csv = vec![];
    let outputs = (0..4)
        .map(|_| {
            Ok(std::process::Output {
                status: Default::default(),
                stdout: serde_json::to_vec(&(vec![row; 450], 0, 0, 0, 675)).unwrap(),
                stderr: vec![],
            })
        })
        .collect();
    report(outputs, 4, &mut csv)?;
    let text = String::from_utf8(csv)?;
    assert_eq!(
        text.lines().next(),
        Some(
            "writer,round,position,late_ns,lock_ns,queue_ns,write_ns,commit_ns,total_ns,retry_attempts"
        )
    );
    assert_eq!(text.lines().last(), Some("3,8,49,1,2,3,4,5,15,7"));
    Ok(())
}
#[test]
fn report_rejects_outlier_and_reader_failures() -> Result<()> {
    for (max, errors, mixed) in [(2_000_000_000u64, 0, 0), (1, 1, 0), (1, 0, 1)] {
        let mut rows = vec![[0u64, 0, 0, 0, 1, 1, 0]; 450];
        rows[0] = [0, 0, 0, 0, max, max, 0];
        let output = std::process::Output {
            status: Default::default(),
            stdout: serde_json::to_vec(&(rows, errors, mixed, 0, 2700))?,
            stderr: vec![],
        };
        assert_eq!(
            report(vec![Ok(output)], 1, std::io::sink())
                .unwrap_err()
                .to_string(),
            "contention gate failed"
        );
    }
    Ok(())
}
#[test]
fn revised_workloads() {
    let collision = Workload::Collisions;
    let schedules: Vec<_> = (0..4).map(|slot| collision.schedule(slot, 209)).collect();
    for round in 0..120 {
        let files: std::collections::BTreeSet<_> = schedules.iter().map(|s| s[round].1).collect();
        assert_eq!(files.len(), 4);
        assert!(schedules.iter().all(|s| s[round].0 == round as u64 * 5000));
    }
    for slot in 0..4 {
        let everyday = Workload::Everyday.schedule(slot, 209);
        assert_eq!(everyday, Workload::Everyday.schedule(slot, 209));
        let mut previous = 0;
        for (due, file) in everyday {
            assert!((2000..=8000).contains(&(due - previous)));
            assert!(due < 1_200_000 && file < 209);
            previous = due;
        }
    }
    assert!(Workload::Bulk.passes(400000, 4_999_999, 0, 0));
    assert!(!Workload::Bulk.passes(400000, 5_000_000, 0, 0));
    assert!(!Workload::Bulk.passes(1, 2, 1, 0));
    assert!(!collision.passes(200_000, 201_000, 0, 0));
}
