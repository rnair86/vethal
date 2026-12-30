//! SQLite white-box tests for BM25 freshness after edits/removals and WAL bounds.
use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use rusqlite::{Connection, params};
use vethal_core::domain::{FileRecord, PieceInfo, PieceInput};
use vethal_core::store::IndexStore;
use vethal_sqlite::SqliteIndexStore;

static NEXT_ID: AtomicU64 = AtomicU64::new(0);

struct TestDir {
    path: PathBuf,
}

impl TestDir {
    fn new(name: &str) -> Self {
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        let path = target_test_root(&format!("{name}-{}-{id}", std::process::id()));
        fs::create_dir_all(&path).expect("create test directory under target");
        Self { path }
    }

    fn db_path(&self) -> PathBuf {
        self.path.join("index-v1.db")
    }
}

impl Drop for TestDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn target_test_root(name: &str) -> PathBuf {
    let target = match std::env::var_os("CARGO_TARGET_DIR") {
        Some(dir) => PathBuf::from(dir),
        None => Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("target"),
    };
    let path = target.join("test-data").join("vethal-sqlite").join(name);
    std::path::absolute(path).expect("test directory path is absolute")
}

fn wal_path(db_path: &Path) -> PathBuf {
    let mut path = db_path.as_os_str().to_os_string();
    path.push("-wal");
    PathBuf::from(path)
}

fn open_store(dir: &TestDir) -> SqliteIndexStore {
    SqliteIndexStore::open(dir.db_path(), "/project/vethal").expect("open SQLite store")
}

fn raw_conn(db_path: &Path) -> Connection {
    let conn = Connection::open(db_path).expect("open raw SQLite test connection");
    conn.busy_timeout(Duration::from_millis(5_000))
        .expect("set busy timeout on raw test connection");
    conn
}

fn file_record(rel_path: &str, marker: &str, indexed_at: i64) -> FileRecord {
    FileRecord {
        rel_path: rel_path.to_string(),
        sha256: format!("sha256-{marker}"),
        size: marker.len() as u64,
        mtime_ns: 1_700_000_000_000_000_000 + indexed_at,
        language: Some("Rust".to_string()),
        generated: false,
        indexed_at,
    }
}

fn piece(
    rel_path: &str,
    symbol_name: Option<&str>,
    kind: &str,
    start_line: u32,
    end_line: u32,
    code: &str,
    tokenized_code: &str,
) -> PieceInput {
    let symbol_tail = symbol_name
        .and_then(|name| name.rsplit("::").next())
        .map(str::to_string);
    PieceInput {
        info: PieceInfo {
            rel_path: rel_path.to_string(),
            symbol_name: symbol_name.map(str::to_string),
            symbol_tail,
            trait_name: None,
            chunk_kind: kind.to_string(),
            start_line,
            end_line,
            def_line: Some(start_line),
            part: None,
            part_count: None,
            token_count: (code.len() as f64 / 3.5).ceil() as u32,
        },
        code: code.to_string(),
        tokenized_code: tokenized_code.to_string(),
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct RawChunk {
    chunk_id: i64,
    symbol_name: Option<String>,
    start_line: u32,
    end_line: u32,
    fingerprint: Vec<u8>,
}

fn raw_chunks(db_path: &Path) -> Vec<RawChunk> {
    let conn = raw_conn(db_path);
    let mut stmt = conn
        .prepare(
            "SELECT chunk_id, symbol_name, start_line, end_line, fingerprint
             FROM chunks
             ORDER BY start_line, chunk_id",
        )
        .expect("prepare chunk query");
    stmt.query_map([], |row| {
        Ok(RawChunk {
            chunk_id: row.get(0)?,
            symbol_name: row.get(1)?,
            start_line: row.get(2)?,
            end_line: row.get(3)?,
            fingerprint: row.get(4)?,
        })
    })
    .expect("query chunks")
    .collect::<Result<Vec<_>, _>>()
    .expect("collect chunks")
}

fn chunk_ids(db_path: &Path) -> Vec<i64> {
    let conn = raw_conn(db_path);
    let mut stmt = conn
        .prepare("SELECT chunk_id FROM chunks ORDER BY chunk_id")
        .expect("prepare chunk id query");
    stmt.query_map([], |row| row.get(0))
        .expect("query chunk ids")
        .collect::<Result<Vec<_>, _>>()
        .expect("collect chunk ids")
}

fn fts_rowids(db_path: &Path, table: &str) -> Vec<i64> {
    assert!(matches!(table, "chunks_fts" | "names_fts"));
    let conn = raw_conn(db_path);
    let mut stmt = conn
        .prepare(&format!("SELECT rowid FROM {table} ORDER BY rowid"))
        .expect("prepare FTS rowid query");
    stmt.query_map([], |row| row.get(0))
        .expect("query FTS rowids")
        .collect::<Result<Vec<_>, _>>()
        .expect("collect FTS rowids")
}

fn named_chunk_ids(db_path: &Path) -> Vec<i64> {
    let conn = raw_conn(db_path);
    let mut stmt = conn
        .prepare("SELECT chunk_id FROM chunks WHERE symbol_name IS NOT NULL ORDER BY chunk_id")
        .expect("prepare named chunk query");
    stmt.query_map([], |row| row.get(0))
        .expect("query named chunk ids")
        .collect::<Result<Vec<_>, _>>()
        .expect("collect named chunk ids")
}

fn assert_fts_consistent(db_path: &Path) {
    let live: BTreeSet<i64> = chunk_ids(db_path).into_iter().collect();
    let named: BTreeSet<i64> = named_chunk_ids(db_path).into_iter().collect();
    let word_rows = fts_rowids(db_path, "chunks_fts");
    let name_rows = fts_rowids(db_path, "names_fts");

    assert_eq!(
        word_rows.iter().copied().collect::<BTreeSet<_>>(),
        live,
        "chunks_fts rowids must equal live chunks"
    );
    assert_eq!(
        name_rows.iter().copied().collect::<BTreeSet<_>>(),
        named,
        "names_fts rowids must equal live named chunks"
    );
    assert_eq!(word_rows.len(), live.len());
    assert_eq!(name_rows.len(), named.len());
}

fn table_count(db_path: &Path, table: &str) -> i64 {
    assert!(matches!(
        table,
        "index_meta" | "files" | "chunks" | "chunk_bodies" | "chunks_fts" | "names_fts"
    ));
    let conn = raw_conn(db_path);
    conn.query_row(&format!("SELECT count(*) FROM {table}"), [], |row| {
        row.get(0)
    })
    .expect("count rows")
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct FtsHit {
    rel_path: String,
    symbol_name: Option<String>,
    start_line: u32,
    code: String,
}

fn chunks_fts_hits(db_path: &Path, query: &str) -> Vec<FtsHit> {
    let conn = raw_conn(db_path);
    let mut stmt = conn
        .prepare(
            "SELECT f.rel_path, c.symbol_name, c.start_line, b.code
             FROM chunks_fts
             JOIN chunks c ON c.chunk_id = chunks_fts.rowid
             JOIN files f ON f.file_id = c.file_id
             JOIN chunk_bodies b ON b.chunk_id = c.chunk_id
             WHERE chunks_fts MATCH ?1
             ORDER BY f.rel_path, c.start_line, c.symbol_name",
        )
        .expect("prepare FTS hit query");
    stmt.query_map(params![query], |row| {
        Ok(FtsHit {
            rel_path: row.get(0)?,
            symbol_name: row.get(1)?,
            start_line: row.get(2)?,
            code: row.get(3)?,
        })
    })
    .expect("query FTS hits")
    .collect::<Result<Vec<_>, _>>()
    .expect("collect FTS hits")
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct StoredPiece {
    rel_path: String,
    symbol_name: Option<String>,
    symbol_tail: Option<String>,
    trait_name: Option<String>,
    chunk_kind: String,
    start_line: u32,
    end_line: u32,
    def_line: Option<u32>,
    part: Option<u32>,
    part_count: Option<u32>,
    token_count: u32,
    code: String,
    fingerprint: Vec<u8>,
}

fn stored_pieces(db_path: &Path) -> Vec<StoredPiece> {
    let conn = raw_conn(db_path);
    let mut stmt = conn
        .prepare(
            "SELECT f.rel_path, c.symbol_name, c.symbol_tail, c.trait_name,
                    c.chunk_kind, c.start_line, c.end_line, c.def_line,
                    c.part, c.part_count, c.token_count, b.code, c.fingerprint
             FROM chunks c
             JOIN files f ON f.file_id = c.file_id
             JOIN chunk_bodies b ON b.chunk_id = c.chunk_id
             ORDER BY f.rel_path, c.start_line, COALESCE(c.symbol_name, ''),
                      c.end_line, c.chunk_kind, b.code",
        )
        .expect("prepare stored piece query");
    stmt.query_map([], |row| {
        Ok(StoredPiece {
            rel_path: row.get(0)?,
            symbol_name: row.get(1)?,
            symbol_tail: row.get(2)?,
            trait_name: row.get(3)?,
            chunk_kind: row.get(4)?,
            start_line: row.get(5)?,
            end_line: row.get(6)?,
            def_line: row.get(7)?,
            part: row.get(8)?,
            part_count: row.get(9)?,
            token_count: row.get(10)?,
            code: row.get(11)?,
            fingerprint: row.get(12)?,
        })
    })
    .expect("query stored pieces")
    .collect::<Result<Vec<_>, _>>()
    .expect("collect stored pieces")
}

#[derive(Debug, Clone, PartialEq)]
struct ScoreRow {
    rel_path: String,
    symbol_name: Option<String>,
    start_line: u32,
    score: f64,
}

fn bm25_scores(db_path: &Path, term: &str) -> Vec<ScoreRow> {
    let conn = raw_conn(db_path);
    let quoted = format!("\"{}\"", term.replace('"', "\"\""));
    let mut stmt = conn
        .prepare(
            "SELECT f.rel_path, c.symbol_name, c.start_line,
                    bm25(chunks_fts, 2.0, 10.0, 1.0) AS score
             FROM chunks_fts
             JOIN chunks c ON c.chunk_id = chunks_fts.rowid
             JOIN files f ON f.file_id = c.file_id
             WHERE chunks_fts MATCH ?1
             ORDER BY score, f.rel_path, c.start_line, c.symbol_name",
        )
        .expect("prepare BM25 query");
    stmt.query_map(params![quoted], |row| {
        Ok(ScoreRow {
            rel_path: row.get(0)?,
            symbol_name: row.get(1)?,
            start_line: row.get(2)?,
            score: row.get(3)?,
        })
    })
    .expect("query BM25 scores")
    .collect::<Result<Vec<_>, _>>()
    .expect("collect BM25 scores")
}

fn index_fresh(store: &SqliteIndexStore, items: &[(FileRecord, Vec<PieceInput>)]) {
    for (file, pieces) in items {
        store
            .replace_file(file, pieces)
            .expect("insert piece into fresh index");
    }
}

fn ranking_pieces(version: &str) -> Vec<PieceInput> {
    let rel = "src/ranking.rs";
    (0..12u32)
        .map(|index| {
            let symbol = format!("rank::item_{index:02}");
            let repetitions = usize::try_from(index + 1).expect("small index");
            let code = format!(
                "fn item_{index:02}() {{\n    {}\n}}\n",
                "shared(); ".repeat(repetitions)
            );
            let mut tokenized = format!("rank item_{index:02} {version}");
            for repeat in 0..repetitions {
                tokenized.push_str(&format!(" shared shared_{repeat}"));
            }
            piece(
                rel,
                Some(&symbol),
                "function",
                index * 4 + 1,
                index * 4 + 3,
                &code,
                &tokenized,
            )
        })
        .collect()
}

fn extra_pieces(version: &str) -> Vec<PieceInput> {
    let rel = "src/extra.rs";
    (0..3u32)
        .map(|index| {
            let symbol = format!("extra::item_{index:02}");
            let repetitions = usize::try_from(index + 1).expect("small index");
            let code = format!(
                "fn extra_{index:02}() {{\n    {}\n}}\n",
                "shared(); ".repeat(repetitions)
            );
            let mut tokenized = format!("extra item_{index:02} {version}");
            for repeat in 0..repetitions {
                tokenized.push_str(&format!(" shared extra_shared_{repeat}"));
            }
            piece(
                rel,
                Some(&symbol),
                "function",
                index * 4 + 1,
                index * 4 + 3,
                &code,
                &tokenized,
            )
        })
        .collect()
}

fn transient_pieces(version: &str) -> Vec<PieceInput> {
    let rel = "src/transient.rs";
    vec![
        piece(
            rel,
            Some("transient::kept"),
            "function",
            1,
            2,
            "fn kept() { shared(); final(); }\n",
            &format!("transient kept {version} shared final"),
        ),
        piece(
            rel,
            Some("transient::temp"),
            "function",
            4,
            5,
            "fn temp() { shared(); }\n",
            &format!("transient temp {version} shared temp_marker"),
        ),
    ]
}

fn disappearing_pieces(version: &str) -> Vec<PieceInput> {
    let rel = "src/disappearing.rs";
    vec![piece(
        rel,
        Some("gone::item"),
        "function",
        1,
        2,
        "fn item() { shared(); }\n",
        &format!("gone item {version} shared gone_marker"),
    )]
}

#[test]
fn many_replacements_and_removals_match_fresh_index_in_bm25_scores() {
    let edited_dir = TestDir::new("bm25-edited");
    let fresh_dir = TestDir::new("bm25-fresh");
    let edited = open_store(&edited_dir);
    let fresh = open_store(&fresh_dir);
    let edited_db = edited_dir.db_path();
    let fresh_db = fresh_dir.db_path();
    let ranking_rel = "src/ranking.rs";
    let extra_rel = "src/extra.rs";
    let transient_rel = "src/transient.rs";
    let disappearing_rel = "src/disappearing.rs";

    index_fresh(
        &edited,
        &[
            (file_record(ranking_rel, "v0", 0), ranking_pieces("draft0")),
            (file_record(extra_rel, "v0", 0), extra_pieces("draft0")),
            (
                file_record(transient_rel, "v0", 0),
                transient_pieces("draft0"),
            ),
            (
                file_record(disappearing_rel, "v0", 0),
                disappearing_pieces("draft0"),
            ),
        ],
    );

    for round in 1..=60 {
        let version = format!("draft{round}");
        edited
            .replace_file(
                &file_record(ranking_rel, &version, round as i64),
                &ranking_pieces(&version),
            )
            .expect("intermediate ranking replacement");
        edited
            .replace_file(
                &file_record(extra_rel, &version, round as i64),
                &extra_pieces(&version),
            )
            .expect("intermediate extra replacement");
    }

    let final_ranking_file = file_record(ranking_rel, "final", 1_000);
    let final_ranking_pieces = ranking_pieces("final");
    edited
        .replace_file(&final_ranking_file, &final_ranking_pieces)
        .expect("final ranking replacement");
    let final_extra_file = file_record(extra_rel, "final", 1_001);
    let final_extra_pieces = extra_pieces("final");
    edited
        .replace_file(&final_extra_file, &final_extra_pieces)
        .expect("final extra replacement");
    edited
        .remove_file(transient_rel)
        .expect("remove transient file");
    edited
        .remove_file(disappearing_rel)
        .expect("remove disappearing file");

    index_fresh(
        &fresh,
        &[
            (final_ranking_file, final_ranking_pieces),
            (final_extra_file, final_extra_pieces),
        ],
    );

    for term in ["shared", "final", "ranking", "extra", "draft0", "draft60"] {
        let edited_scores = bm25_scores(&edited_db, term);
        let fresh_scores = bm25_scores(&fresh_db, term);
        assert_eq!(
            edited_scores.len(),
            fresh_scores.len(),
            "match count differs for {term}"
        );
        for (edited_row, fresh_row) in edited_scores.iter().zip(&fresh_scores) {
            assert_eq!(edited_row.rel_path, fresh_row.rel_path);
            assert_eq!(edited_row.symbol_name, fresh_row.symbol_name);
            assert_eq!(edited_row.start_line, fresh_row.start_line);
            assert!(
                (edited_row.score - fresh_row.score).abs() < 1e-9,
                "BM25 score differs for {term} at {:?}: {} vs {}",
                edited_row.symbol_name,
                edited_row.score,
                fresh_row.score
            );
        }
    }

    let shared_scores = bm25_scores(&edited_db, "shared");
    assert_eq!(shared_scores.len(), 15);
    assert!(
        shared_scores
            .iter()
            .any(|row| row.symbol_name.as_deref() == Some("rank::item_00"))
    );
    assert!(
        shared_scores
            .iter()
            .any(|row| row.symbol_name.as_deref() == Some("extra::item_00"))
    );
    assert!(
        shared_scores
            .iter()
            .all(|row| row.symbol_name.as_deref() != Some("transient::kept"))
    );
    assert!(chunks_fts_hits(&edited_db, "\"draft0\"").is_empty());
    assert!(chunks_fts_hits(&edited_db, "\"temp_marker\"").is_empty());
    assert!(chunks_fts_hits(&edited_db, "\"gone_marker\"").is_empty());
    assert!(!chunks_fts_hits(&edited_db, "\"final\"").is_empty());
    assert_eq!(stored_pieces(&edited_db), stored_pieces(&fresh_db));
    assert_fts_consistent(&edited_db);
    assert_fts_consistent(&fresh_db);
}

#[test]
fn wal_stays_bounded_over_250_replacements_that_change_every_piece() {
    let dir = TestDir::new("wal-growth");
    let store = open_store(&dir);
    let db_path = dir.db_path();
    let rel = "src/wal.rs";

    fn wal_pieces(rel: &str, version: usize) -> Vec<PieceInput> {
        (0..4)
            .map(|index| {
                let words: Vec<String> = (0..120)
                    .map(|word| format!("word_{version}_{index}_{word}"))
                    .collect();
                let code = format!("fn piece_{index}() {{\n    {}\n}}\n", words.join(" "));
                let tokenized = format!("wal piece_{index} {}", words.join(" "));
                piece(
                    rel,
                    Some(&format!("wal::piece_{index}")),
                    "function",
                    index * 10 + 1,
                    index * 10 + 8,
                    &code,
                    &tokenized,
                )
            })
            .collect()
    }

    store
        .replace_file(&file_record(rel, "v0", 0), &wal_pieces(rel, 0))
        .expect("initial WAL index");
    let wal_file = wal_path(&db_path);
    let mut sizes = Vec::with_capacity(250);

    for version in 1..=250 {
        store
            .replace_file(
                &file_record(rel, &format!("v{version}"), version as i64),
                &wal_pieces(rel, version),
            )
            .expect("replacement that changes every piece");
        sizes.push(fs::metadata(&wal_file).map(|meta| meta.len()).unwrap_or(0));
    }

    let max_wal = *sizes.iter().max().expect("WAL size samples");
    assert!(
        max_wal <= 8 * 1024 * 1024,
        "WAL grew past 8 MiB under normal automatic checkpoints: max={max_wal} final={}",
        sizes.last().copied().unwrap_or(0)
    );
    assert!(chunks_fts_hits(&db_path, "\"word_0_0_0\"").is_empty());
    assert!(chunks_fts_hits(&db_path, "\"word_1_0_0\"").is_empty());
    assert_eq!(chunks_fts_hits(&db_path, "\"word_250_0_0\"").len(), 1);
    assert_eq!(raw_chunks(&db_path).len(), 4);
    assert_eq!(table_count(&db_path, "chunks_fts"), 4);
    assert_fts_consistent(&db_path);
}
