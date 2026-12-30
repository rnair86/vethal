//! Shared SQLite white-box test helpers.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use rusqlite::{Connection, params};
use vethal_core::domain::{FileRecord, PieceInfo, PieceInput};
use vethal_sqlite::SqliteIndexStore;

static NEXT_ID: AtomicU64 = AtomicU64::new(0);

pub struct TestDir {
    path: PathBuf,
}

impl TestDir {
    pub fn new(name: &str) -> Self {
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        let path = target_test_root(&format!("{name}-{}-{id}", std::process::id()));
        fs::create_dir_all(&path).expect("create test directory under target");
        Self { path }
    }

    pub fn db_path(&self) -> PathBuf {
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

pub fn open_store(dir: &TestDir) -> SqliteIndexStore {
    SqliteIndexStore::open(dir.db_path(), "/project/vethal").expect("open SQLite store")
}

pub fn raw_conn(db_path: &Path) -> Connection {
    let conn = Connection::open(db_path).expect("open raw SQLite test connection");
    conn.busy_timeout(Duration::from_millis(5_000))
        .expect("set busy timeout on raw test connection");
    conn
}

pub fn file_record(rel_path: &str, marker: &str, indexed_at: i64) -> FileRecord {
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

pub fn piece(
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

pub fn infos(pieces: &[PieceInput]) -> Vec<PieceInfo> {
    pieces.iter().map(|piece| piece.info.clone()).collect()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RawChunk {
    pub chunk_id: i64,
    pub symbol_name: Option<String>,
    pub start_line: u32,
    pub end_line: u32,
    pub fingerprint: Vec<u8>,
}

pub fn raw_chunks(db_path: &Path) -> Vec<RawChunk> {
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

pub fn fts_rowids(db_path: &Path, table: &str) -> Vec<i64> {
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

pub fn assert_fts_consistent(db_path: &Path) {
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

pub fn table_count(db_path: &Path, table: &str) -> i64 {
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
pub struct FtsHit {
    pub rel_path: String,
    pub symbol_name: Option<String>,
    pub start_line: u32,
    pub code: String,
}

pub fn chunks_fts_hits(db_path: &Path, query: &str) -> Vec<FtsHit> {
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

pub fn names_fts_hits(db_path: &Path, query: &str) -> Vec<String> {
    let conn = raw_conn(db_path);
    let mut stmt = conn
        .prepare(
            "SELECT c.symbol_name
             FROM names_fts
             JOIN chunks c ON c.chunk_id = names_fts.rowid
             WHERE names_fts MATCH ?1 AND c.symbol_name IS NOT NULL
             ORDER BY c.symbol_name, c.chunk_id",
        )
        .expect("prepare names_fts hit query");
    stmt.query_map(params![query], |row| row.get(0))
        .expect("query names_fts hits")
        .collect::<Result<Vec<_>, _>>()
        .expect("collect names_fts hits")
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredPiece {
    pub rel_path: String,
    pub symbol_name: Option<String>,
    pub symbol_tail: Option<String>,
    pub trait_name: Option<String>,
    pub chunk_kind: String,
    pub start_line: u32,
    pub end_line: u32,
    pub def_line: Option<u32>,
    pub part: Option<u32>,
    pub part_count: Option<u32>,
    pub token_count: u32,
    pub code: String,
    pub fingerprint: Vec<u8>,
}

pub fn stored_pieces(db_path: &Path) -> Vec<StoredPiece> {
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
