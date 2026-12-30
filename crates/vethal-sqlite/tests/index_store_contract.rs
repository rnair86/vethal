//! Storage contract tests for `SqliteIndexStore`.
//!
//! These tests live apart from the SQLite implementation per the project
//! rules in `AGENTS.local.md`. Raw SQL is only used to inspect promises that
//! the `IndexStore` interface intentionally hides: FTS5 row cleanup, BM25
//! totals, WAL growth, and rollback state.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use rusqlite::{Connection, params};
use vethal_core::domain::{FileRecord, MatchTier, NameSearchResult, PieceInfo, PieceInput, Scope};
use vethal_core::store::{IndexStore, StoreError};
use vethal_sqlite::{SCHEMA_VERSION, SPLITTER_VERSION, SqliteIndexStore};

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

fn infos(pieces: &[PieceInput]) -> Vec<PieceInfo> {
    pieces.iter().map(|piece| piece.info.clone()).collect()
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

fn names_fts_hits(db_path: &Path, query: &str) -> Vec<String> {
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

fn meta_map(db_path: &Path) -> BTreeMap<String, String> {
    let conn = raw_conn(db_path);
    let mut stmt = conn
        .prepare("SELECT key, value FROM index_meta ORDER BY key")
        .expect("prepare meta query");
    stmt.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
        .expect("query meta")
        .collect::<Result<BTreeMap<_, _>, _>>()
        .expect("collect meta")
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

fn comparable_files(
    store: &dyn IndexStore,
) -> Vec<(String, String, u64, i64, Option<String>, bool)> {
    store
        .all_files()
        .expect("list files")
        .into_iter()
        .map(|file| {
            (
                file.rel_path,
                file.sha256,
                file.size,
                file.mtime_ns,
                file.language,
                file.generated,
            )
        })
        .collect()
}

fn index_fresh(store: &SqliteIndexStore, items: &[(FileRecord, Vec<PieceInput>)]) {
    for (file, pieces) in items {
        store
            .replace_file(file, pieces)
            .expect("insert piece into fresh index");
    }
}

// ---------------------------------------------------------------------------
// Independent tests: these do not touch the changed-piece matching gap.
// ---------------------------------------------------------------------------

#[test]
fn schema_and_metadata_match_the_design() {
    let dir = TestDir::new("schema");
    let store = open_store(&dir);
    let db_path = dir.db_path();

    let conn = raw_conn(&db_path);
    let tables: BTreeSet<String> = conn
        .prepare("SELECT name FROM sqlite_master WHERE type = 'table'")
        .expect("prepare table query")
        .query_map([], |row| row.get(0))
        .expect("query tables")
        .collect::<Result<_, _>>()
        .expect("collect tables");
    for expected in [
        "index_meta",
        "files",
        "chunks",
        "chunk_bodies",
        "chunks_fts",
        "names_fts",
    ] {
        assert!(tables.contains(expected), "missing table {expected}");
    }

    let indexes: BTreeSet<String> = conn
        .prepare("SELECT name FROM sqlite_master WHERE type = 'index'")
        .expect("prepare index query")
        .query_map([], |row| row.get(0))
        .expect("query indexes")
        .collect::<Result<_, _>>()
        .expect("collect indexes");
    for expected in ["idx_chunks_file", "idx_chunks_symbol", "idx_chunks_tail"] {
        assert!(indexes.contains(expected), "missing index {expected}");
    }

    let journal_mode: String = conn
        .query_row("PRAGMA journal_mode", [], |row| row.get(0))
        .expect("read journal mode");
    assert_eq!(journal_mode.to_ascii_lowercase(), "wal");

    let columns: Vec<(String, String, i64)> = conn
        .prepare("PRAGMA table_info(chunks)")
        .expect("prepare table info")
        .query_map([], |row| {
            Ok((
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, i64>(3)?,
            ))
        })
        .expect("query chunks columns")
        .collect::<Result<_, _>>()
        .expect("collect chunks columns");
    let (_, fingerprint_type, fingerprint_not_null) = columns
        .iter()
        .find(|(name, _, _)| name == "fingerprint")
        .expect("chunks.fingerprint column");
    assert_eq!(fingerprint_type.to_ascii_uppercase(), "BLOB");
    assert_eq!(*fingerprint_not_null, 1);

    let meta = meta_map(&db_path);
    assert_eq!(
        meta.get("schema_version").map(String::as_str),
        Some(SCHEMA_VERSION)
    );
    assert_eq!(
        meta.get("splitter_version").map(String::as_str),
        Some(SPLITTER_VERSION)
    );
    assert_eq!(
        meta.get("project_root").map(String::as_str),
        Some("/project/vethal")
    );

    drop(store);
}

#[test]
fn reopen_preserves_existing_index_and_metadata() {
    let dir = TestDir::new("reopen");
    let file = file_record("src/lib.rs", "reopen", 10);
    let pieces = vec![piece(
        "src/lib.rs",
        Some("mod::keep"),
        "function",
        1,
        2,
        "fn keep() {}\n",
        "mod keep fn keep",
    )];

    {
        let store = open_store(&dir);
        store.replace_file(&file, &pieces).expect("first insert");
    }

    let reopened = open_store(&dir);
    assert_eq!(reopened.file("src/lib.rs").expect("read file"), Some(file));
    assert_eq!(
        reopened.outline("src/lib.rs").expect("read outline"),
        infos(&pieces)
    );
    assert_eq!(
        meta_map(&dir.db_path())
            .get("project_root")
            .map(String::as_str),
        Some("/project/vethal")
    );
}

#[test]
fn first_replace_persists_file_outline_bodies_and_search_rows() {
    let dir = TestDir::new("first-insert");
    let store = open_store(&dir);
    let db_path = dir.db_path();

    let file = file_record("src/lib.rs", "one", 100);
    let pieces = vec![
        piece(
            "src/lib.rs",
            Some("Widget::new"),
            "method",
            1,
            3,
            "fn new() { widget_new(); }\n",
            "Widget new fn widget_new",
        ),
        piece(
            "src/lib.rs",
            None,
            "window",
            5,
            6,
            "fn helper() { helper_body(); }\n",
            "fn helper helper_body",
        ),
    ];
    let other = file_record("a.rs", "alpha", 200);
    let other_pieces = vec![piece(
        "a.rs",
        Some("first_file"),
        "function",
        1,
        2,
        "fn first_file() {}\n",
        "first_file fn",
    )];

    store.replace_file(&file, &pieces).expect("insert file");
    store
        .replace_file(&other, &other_pieces)
        .expect("insert second file");

    assert_eq!(
        store.file("src/lib.rs").expect("read file"),
        Some(file.clone())
    );
    assert_eq!(store.file("missing.rs").expect("read missing"), None);
    assert_eq!(
        store.all_files().expect("list files"),
        vec![other, file.clone()],
        "all_files is ordered by relative path"
    );
    assert_eq!(
        store.outline("src/lib.rs").expect("read outline"),
        infos(&pieces)
    );
    assert_eq!(
        store.outline("missing.rs").expect("read missing"),
        Vec::new()
    );

    let chunks = raw_chunks(&db_path);
    assert_eq!(chunks.len(), 3);
    assert!(
        chunks.iter().all(|chunk| chunk.fingerprint.len() == 32),
        "every stored piece has a 32-byte SHA-256 fingerprint"
    );
    assert_eq!(
        chunks
            .iter()
            .filter(|chunk| chunk.symbol_name.is_none())
            .count(),
        1
    );

    let conn = raw_conn(&db_path);
    let bodies: Vec<String> = conn
        .prepare("SELECT code FROM chunk_bodies ORDER BY chunk_id")
        .expect("prepare body query")
        .query_map([], |row| row.get(0))
        .expect("query bodies")
        .collect::<Result<_, _>>()
        .expect("collect bodies");
    assert_eq!(bodies.len(), 3);
    assert!(bodies.contains(&pieces[0].code));
    assert!(bodies.contains(&pieces[1].code));
    assert!(bodies.contains(&other_pieces[0].code));
    drop(conn);

    assert_fts_consistent(&db_path);
    let hits = chunks_fts_hits(&db_path, "\"widget_new\"");
    assert_eq!(
        hits,
        vec![FtsHit {
            rel_path: "src/lib.rs".to_string(),
            symbol_name: Some("Widget::new".to_string()),
            start_line: 1,
            code: pieces[0].code.clone(),
        }]
    );
    assert_eq!(
        names_fts_hits(&db_path, "\"Widget\""),
        vec!["Widget::new".to_string()]
    );
    assert!(chunks_fts_hits(&db_path, "\"helper_body\"").len() == 1);

    let empty_names = store
        .find_name("Widget::new", &Scope::default(), 5, 5)
        .expect("placeholder find_name");
    assert_eq!(
        empty_names,
        NameSearchResult {
            tier: MatchTier::ExactFull,
            total_matches: 0,
            top_pieces: Vec::new(),
            overflow: Vec::new(),
            other_names: Vec::new(),
            other_names_more: 0,
        }
    );
    assert!(
        store
            .search_words(&["widget".to_string()], &Scope::default(), 10)
            .expect("placeholder search_words")
            .is_empty()
    );
    assert!(
        store
            .search_words(&[], &Scope::default(), 10)
            .expect("empty placeholder search_words")
            .is_empty()
    );
}

#[test]
fn remove_file_cleans_rows_and_missing_path_is_noop() {
    let dir = TestDir::new("remove");
    let store = open_store(&dir);
    let db_path = dir.db_path();

    let file = file_record("src/lib.rs", "remove", 100);
    let pieces = vec![
        piece(
            "src/lib.rs",
            Some("mod::remove_me"),
            "function",
            1,
            2,
            "fn remove_me() {}\n",
            "mod remove_me fn",
        ),
        piece(
            "src/lib.rs",
            None,
            "window",
            4,
            5,
            "window_body();\n",
            "window_body",
        ),
    ];
    store.replace_file(&file, &pieces).expect("insert file");
    assert_eq!(table_count(&db_path, "chunks_fts"), 2);
    assert_eq!(table_count(&db_path, "names_fts"), 1);

    store.remove_file("src/lib.rs").expect("remove file");
    assert_eq!(store.file("src/lib.rs").expect("read file"), None);
    assert!(
        store
            .outline("src/lib.rs")
            .expect("read outline")
            .is_empty()
    );
    assert!(store.all_files().expect("list files").is_empty());
    for table in ["files", "chunks", "chunk_bodies", "chunks_fts", "names_fts"] {
        assert_eq!(table_count(&db_path, table), 0, "rows left in {table}");
    }
    assert_fts_consistent(&db_path);

    store
        .remove_file("missing.rs")
        .expect("removing a missing path is a no-op");
}

#[test]
fn failed_first_insert_rolls_back_everything() {
    let dir = TestDir::new("rollback-insert");
    let store = open_store(&dir);
    let db_path = dir.db_path();

    let conn = raw_conn(&db_path);
    conn.execute_batch(
        "CREATE TRIGGER fail_bad_body
         BEFORE INSERT ON chunk_bodies
         WHEN NEW.code = 'FAIL_INSERT'
         BEGIN
           SELECT RAISE(ABORT, 'simulated insert failure');
         END;",
    )
    .expect("create failure trigger");
    drop(conn);

    let file = file_record("src/fail.rs", "fail", 100);
    let pieces = vec![
        piece(
            "src/fail.rs",
            Some("mod::good"),
            "function",
            1,
            2,
            "fn good() {}\n",
            "mod good fn",
        ),
        piece(
            "src/fail.rs",
            Some("mod::bad"),
            "function",
            4,
            5,
            "FAIL_INSERT",
            "mod bad fn",
        ),
    ];
    let result = store.replace_file(&file, &pieces);
    assert!(
        matches!(result, Err(StoreError::Backend(_))),
        "expected backend failure, got {result:?}"
    );

    assert_eq!(store.file("src/fail.rs").expect("read file"), None);
    assert!(
        store
            .outline("src/fail.rs")
            .expect("read outline")
            .is_empty()
    );
    assert!(store.all_files().expect("list files").is_empty());
    for table in ["files", "chunks", "chunk_bodies", "chunks_fts", "names_fts"] {
        assert_eq!(table_count(&db_path, table), 0, "rows left in {table}");
    }
    assert_fts_consistent(&db_path);
}

// ---------------------------------------------------------------------------
// Changed-piece saving tests.
// ---------------------------------------------------------------------------

#[test]
fn replacing_file_reuses_unchanged_chunk_ids_and_cleans_old_fts() {
    let dir = TestDir::new("changed-piece");
    let store = open_store(&dir);
    let db_path = dir.db_path();

    let old_file = file_record("src/lib.rs", "old", 100);
    let old_pieces = vec![
        piece(
            "src/lib.rs",
            Some("mod::alpha"),
            "function",
            1,
            3,
            "fn alpha() {\n    old_alpha();\n}\n",
            "mod alpha fn alpha old_alpha",
        ),
        piece(
            "src/lib.rs",
            Some("mod::beta"),
            "function",
            5,
            7,
            "fn beta() {\n    stable_beta();\n}\n",
            "mod beta fn beta stable_beta",
        ),
        piece(
            "src/lib.rs",
            None,
            "window",
            9,
            10,
            "gamma_window();\n",
            "gamma_window",
        ),
    ];
    store
        .replace_file(&old_file, &old_pieces)
        .expect("initial insert");

    let before = raw_chunks(&db_path);
    assert_eq!(before.len(), 3);
    let old_alpha_id = before[0].chunk_id;

    let new_file = file_record("src/lib.rs", "new", 200);
    let new_pieces = vec![
        piece(
            "src/lib.rs",
            Some("mod::alpha"),
            "function",
            2,
            4,
            "fn alpha() {\n    new_alpha();\n}\n",
            "mod alpha fn alpha new_alpha",
        ),
        piece(
            "src/lib.rs",
            Some("mod::beta"),
            "function",
            7,
            9,
            "fn beta() {\n    stable_beta();\n}\n",
            "mod beta fn beta stable_beta",
        ),
        piece(
            "src/lib.rs",
            None,
            "window",
            11,
            12,
            "gamma_window();\n",
            "gamma_window",
        ),
    ];
    store
        .replace_file(&new_file, &new_pieces)
        .expect("replace with one changed piece and shifted lines");

    assert_eq!(store.file("src/lib.rs").expect("read file"), Some(new_file));
    assert_eq!(
        store.outline("src/lib.rs").expect("read outline"),
        infos(&new_pieces)
    );

    let after = raw_chunks(&db_path);
    assert_eq!(after.len(), 3);
    assert_eq!(after[0].start_line, 2);
    assert_eq!(after[0].end_line, 4);
    assert_eq!(after[1].start_line, 7);
    assert_eq!(after[1].end_line, 9);
    assert_eq!(after[2].start_line, 11);
    assert_eq!(after[2].end_line, 12);

    assert_ne!(
        after[0].chunk_id, before[0].chunk_id,
        "edited alpha piece must get a new chunk_id"
    );
    assert_eq!(
        after[1].chunk_id, before[1].chunk_id,
        "unchanged beta must keep its chunk_id"
    );
    assert_eq!(
        after[2].chunk_id, before[2].chunk_id,
        "unchanged gamma must keep its chunk_id"
    );
    assert_ne!(after[0].fingerprint, before[0].fingerprint);
    assert_eq!(after[1].fingerprint, before[1].fingerprint);
    assert_eq!(after[2].fingerprint, before[2].fingerprint);

    assert_fts_consistent(&db_path);
    assert!(
        chunks_fts_hits(&db_path, "\"old_alpha\"").is_empty(),
        "old FTS row for changed alpha must be deleted"
    );
    assert_eq!(chunks_fts_hits(&db_path, "\"new_alpha\"").len(), 1);
    assert_eq!(chunks_fts_hits(&db_path, "\"stable_beta\"").len(), 1);
    assert_eq!(chunks_fts_hits(&db_path, "\"gamma_window\"").len(), 1);
    assert!(!fts_rowids(&db_path, "chunks_fts").contains(&old_alpha_id));

    let conn = raw_conn(&db_path);
    let body: String = conn
        .query_row(
            "SELECT b.code FROM chunk_bodies b
             JOIN chunks c ON c.chunk_id = b.chunk_id
             WHERE c.symbol_name = 'mod::alpha'",
            [],
            |row| row.get(0),
        )
        .expect("read alpha body");
    assert_eq!(body, new_pieces[0].code);
    drop(conn);
}

#[test]
fn identical_fingerprints_pair_in_order_when_copies_are_added_or_removed() {
    let dir = TestDir::new("duplicate-pieces");
    let store = open_store(&dir);
    let db_path = dir.db_path();

    fn duplicate(rel_path: &str, start_line: u32) -> PieceInput {
        piece(
            rel_path,
            Some("dup::same"),
            "function",
            start_line,
            start_line + 1,
            "fn same() {\n    repeated();\n}\n",
            "dup same fn same repeated",
        )
    }

    let rel = "src/dup.rs";
    store
        .replace_file(
            &file_record(rel, "v1", 100),
            &[duplicate(rel, 1), duplicate(rel, 4)],
        )
        .expect("initial duplicate pieces");
    let initial = raw_chunks(&db_path);
    assert_eq!(initial.len(), 2);
    let (id1, id2) = (initial[0].chunk_id, initial[1].chunk_id);

    let three = vec![duplicate(rel, 1), duplicate(rel, 4), duplicate(rel, 7)];
    store
        .replace_file(&file_record(rel, "v2", 200), &three)
        .expect("add a duplicate copy");
    assert_eq!(
        store.outline(rel).expect("outline after add"),
        infos(&three)
    );
    let after_add = raw_chunks(&db_path);
    assert_eq!(after_add.len(), 3);
    assert_eq!(after_add[0].chunk_id, id1);
    assert_eq!(after_add[1].chunk_id, id2);
    assert_ne!(after_add[2].chunk_id, id1);
    assert_ne!(after_add[2].chunk_id, id2);
    assert_eq!(
        after_add
            .iter()
            .map(|chunk| (chunk.start_line, chunk.end_line))
            .collect::<Vec<_>>(),
        vec![(1, 2), (4, 5), (7, 8)]
    );
    assert_fts_consistent(&db_path);
    assert_eq!(table_count(&db_path, "chunks_fts"), 3);
    assert_eq!(table_count(&db_path, "names_fts"), 3);

    let one = vec![duplicate(rel, 2)];
    store
        .replace_file(&file_record(rel, "v3", 300), &one)
        .expect("remove duplicate copies");
    assert_eq!(
        store.outline(rel).expect("outline after remove"),
        infos(&one)
    );
    let after_remove = raw_chunks(&db_path);
    assert_eq!(after_remove.len(), 1);
    assert_eq!(
        after_remove[0].chunk_id, id1,
        "first remaining copy pairs with first stored identical piece"
    );
    assert_eq!(
        (after_remove[0].start_line, after_remove[0].end_line),
        (2, 3)
    );
    assert_fts_consistent(&db_path);
    assert_eq!(table_count(&db_path, "chunks_fts"), 1);
    assert_eq!(table_count(&db_path, "names_fts"), 1);

    let two = vec![duplicate(rel, 5), duplicate(rel, 8)];
    store
        .replace_file(&file_record(rel, "v4", 400), &two)
        .expect("add another copy");
    let after_add_again = raw_chunks(&db_path);
    assert_eq!(after_add_again.len(), 2);
    assert_eq!(after_add_again[0].chunk_id, id1);
    assert_ne!(after_add_again[1].chunk_id, id1);
    assert_eq!(store.outline(rel).expect("outline final"), infos(&two));
    assert_fts_consistent(&db_path);
}

#[test]
fn reordered_duplicate_fingerprints_pair_by_start_line_order() {
    let dir = TestDir::new("reorder-pieces");
    let store = open_store(&dir);
    let db_path = dir.db_path();
    let rel = "src/order.rs";

    fn make(rel: &str, label: &str, start_line: u32) -> PieceInput {
        let symbol = format!("order::{label}");
        let code = format!("fn {label}() {{\n    body_{label}();\n}}\n");
        let tokens = format!("order {label} fn body_{label}");
        piece(
            rel,
            Some(&symbol),
            "function",
            start_line,
            start_line + 1,
            &code,
            &tokens,
        )
    }

    store
        .replace_file(
            &file_record(rel, "v1", 100),
            &[make(rel, "a", 1), make(rel, "b", 4), make(rel, "a", 7)],
        )
        .expect("initial ordered pieces");
    let before = raw_chunks(&db_path);
    assert_eq!(before.len(), 3);
    let a1 = before[0].chunk_id;
    let b1 = before[1].chunk_id;
    let a2 = before[2].chunk_id;

    let reordered = vec![make(rel, "b", 1), make(rel, "a", 5), make(rel, "a", 9)];
    store
        .replace_file(&file_record(rel, "v2", 200), &reordered)
        .expect("reorder pieces");
    assert_eq!(
        store.outline(rel).expect("outline after reorder"),
        infos(&reordered)
    );
    let after = raw_chunks(&db_path);
    assert_eq!(after.len(), 3);
    assert_eq!(after[0].chunk_id, b1);
    assert_eq!(after[1].chunk_id, a1);
    assert_eq!(after[2].chunk_id, a2);
    assert_eq!(
        after
            .iter()
            .map(|chunk| (chunk.start_line, chunk.end_line))
            .collect::<Vec<_>>(),
        vec![(1, 2), (5, 6), (9, 10)]
    );
    assert_fts_consistent(&db_path);
    assert_eq!(table_count(&db_path, "chunks_fts"), 3);
    assert_eq!(table_count(&db_path, "names_fts"), 3);
}

#[test]
fn sequence_of_edits_moves_renames_and_deletes_matches_fresh_index() {
    let edited_dir = TestDir::new("sequence-edited");
    let fresh_dir = TestDir::new("sequence-fresh");
    let edited = open_store(&edited_dir);
    let fresh = open_store(&fresh_dir);
    let edited_db = edited_dir.db_path();
    let fresh_db = fresh_dir.db_path();

    let one_rel = "src/one.rs";
    let two_rel = "src/two.rs";
    let moved_two_rel = "src/moved/two.rs";
    let old_rel = "src/old.rs";

    let one_initial = file_record(one_rel, "one-v1", 100);
    let one_initial_pieces = vec![
        piece(
            one_rel,
            Some("mod::alpha"),
            "function",
            1,
            3,
            "fn alpha() {\n    alpha_v1();\n}\n",
            "mod alpha fn alpha alpha_v1",
        ),
        piece(
            one_rel,
            Some("mod::beta"),
            "function",
            6,
            8,
            "fn beta() {\n    beta_v1();\n}\n",
            "mod beta fn beta beta_v1",
        ),
    ];
    let two_initial = file_record(two_rel, "two-v1", 110);
    let two_initial_pieces = vec![piece(
        two_rel,
        Some("mod::gamma"),
        "function",
        1,
        3,
        "fn gamma() {\n    gamma_body();\n}\n",
        "mod gamma fn gamma gamma_body",
    )];
    let old_initial = file_record(old_rel, "old-v1", 120);
    let old_pieces = vec![piece(
        old_rel,
        Some("mod::delta"),
        "function",
        1,
        2,
        "fn delta() { delta_body(); }\n",
        "mod delta fn delta delta_body",
    )];

    index_fresh(
        &edited,
        &[
            (one_initial.clone(), one_initial_pieces),
            (two_initial.clone(), two_initial_pieces.clone()),
            (old_initial, old_pieces),
        ],
    );

    // Edit one piece and shift the other in src/one.rs.
    let one_v2 = file_record(one_rel, "one-v2", 200);
    let one_v2_pieces = vec![
        piece(
            one_rel,
            Some("mod::alpha"),
            "function",
            2,
            4,
            "fn alpha() {\n    alpha_v2();\n}\n",
            "mod alpha fn alpha alpha_v2",
        ),
        piece(
            one_rel,
            Some("mod::beta"),
            "function",
            7,
            9,
            "fn beta() {\n    beta_v1();\n}\n",
            "mod beta fn beta beta_v1",
        ),
    ];
    edited
        .replace_file(&one_v2, &one_v2_pieces)
        .expect("edit one file");

    // Move src/two.rs to src/moved/two.rs (remove old path, insert new path).
    edited.remove_file(two_rel).expect("remove old two path");
    let two_moved = file_record(moved_two_rel, "two-moved", 250);
    let two_moved_pieces = vec![piece(
        moved_two_rel,
        Some("mod::gamma"),
        "function",
        1,
        3,
        "fn gamma() {\n    gamma_body();\n}\n",
        "mod gamma fn gamma gamma_body",
    )];
    edited
        .replace_file(&two_moved, &two_moved_pieces)
        .expect("insert moved two path");

    // Delete src/old.rs and replace src/one.rs with only a changed beta.
    edited.remove_file(old_rel).expect("delete old file");
    let one_final = file_record(one_rel, "one-v3", 300);
    let one_final_pieces = vec![piece(
        one_rel,
        Some("mod::beta"),
        "function",
        1,
        3,
        "fn beta() {\n    beta_final();\n}\n",
        "mod beta fn beta beta_final",
    )];
    edited
        .replace_file(&one_final, &one_final_pieces)
        .expect("final one file replacement");

    // Fresh index built directly from the final files.
    let mut fresh_one = one_final;
    fresh_one.indexed_at += 1_000;
    let mut fresh_two = two_moved;
    fresh_two.indexed_at += 1_000;
    index_fresh(
        &fresh,
        &[(fresh_one, one_final_pieces), (fresh_two, two_moved_pieces)],
    );

    assert_eq!(
        comparable_files(&edited),
        comparable_files(&fresh),
        "files must match a fresh index ignoring indexed_at and internal ids"
    );

    for rel_path in [one_rel, moved_two_rel] {
        assert_eq!(
            edited.outline(rel_path).expect("edited outline"),
            fresh.outline(rel_path).expect("fresh outline"),
            "outline mismatch for {rel_path}"
        );
    }
    assert_eq!(
        stored_pieces(&edited_db),
        stored_pieces(&fresh_db),
        "metadata, code, and fingerprints must match freshly stored pieces"
    );

    for term in ["alpha", "beta", "gamma", "delta", "final", "gamma_body"] {
        let query = format!("\"{term}\"");
        assert_eq!(
            chunks_fts_hits(&edited_db, &query),
            chunks_fts_hits(&fresh_db, &query),
            "word-search matches differ for {term}"
        );
    }
    for query in ["\"mod\"", "\"beta\"", "\"gamma\""] {
        assert_eq!(
            names_fts_hits(&edited_db, query),
            names_fts_hits(&fresh_db, query),
            "name-search matches differ for {query}"
        );
    }
    assert_fts_consistent(&edited_db);
    assert_fts_consistent(&fresh_db);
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

#[test]
fn many_replacements_match_fresh_index_in_bm25_scores() {
    let edited_dir = TestDir::new("bm25-edited");
    let fresh_dir = TestDir::new("bm25-fresh");
    let edited = open_store(&edited_dir);
    let fresh = open_store(&fresh_dir);
    let edited_db = edited_dir.db_path();
    let fresh_db = fresh_dir.db_path();
    let rel = "src/ranking.rs";

    edited
        .replace_file(&file_record(rel, "v0", 0), &ranking_pieces("draft0"))
        .expect("initial ranking index");

    for round in 1..=60 {
        let version = format!("draft{round}");
        edited
            .replace_file(
                &file_record(rel, &version, round as i64),
                &ranking_pieces(&version),
            )
            .expect("intermediate changed-piece replacement");
    }

    let final_file = file_record(rel, "final", 1_000);
    let final_pieces = ranking_pieces("final");
    edited
        .replace_file(&final_file, &final_pieces)
        .expect("final ranking replacement");

    index_fresh(&fresh, &[(final_file, final_pieces)]);

    for term in ["shared", "final", "ranking", "draft0", "draft60"] {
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
    assert_eq!(shared_scores.len(), 12);
    assert!(
        shared_scores
            .iter()
            .any(|row| row.symbol_name.as_deref() == Some("rank::item_00"))
    );
    assert!(chunks_fts_hits(&edited_db, "\"draft0\"").is_empty());
    assert!(!chunks_fts_hits(&edited_db, "\"final\"").is_empty());
    assert_eq!(stored_pieces(&edited_db), stored_pieces(&fresh_db));
    assert_fts_consistent(&edited_db);
    assert_fts_consistent(&fresh_db);
}

#[test]
fn failed_replacement_rolls_back_preserving_previous_file_pieces_and_fts() {
    let dir = TestDir::new("rollback-replace");
    let store = open_store(&dir);
    let db_path = dir.db_path();
    let rel = "src/stable.rs";

    let old_file = file_record(rel, "stable", 100);
    let old_pieces = vec![
        piece(
            rel,
            Some("mod::alpha"),
            "function",
            1,
            3,
            "fn alpha() {\n    stable_alpha();\n}\n",
            "mod alpha fn alpha stable_alpha",
        ),
        piece(
            rel,
            Some("mod::beta"),
            "function",
            5,
            7,
            "fn beta() {\n    stable_beta();\n}\n",
            "mod beta fn beta stable_beta",
        ),
    ];
    store
        .replace_file(&old_file, &old_pieces)
        .expect("initial stable index");

    let before_file = store.file(rel).expect("read old file");
    let before_outline = store.outline(rel).expect("read old outline");
    let before_chunks = raw_chunks(&db_path);
    let before_stored = stored_pieces(&db_path);
    let before_word_rows = fts_rowids(&db_path, "chunks_fts");
    let before_name_rows = fts_rowids(&db_path, "names_fts");

    let conn = raw_conn(&db_path);
    conn.execute_batch(
        "CREATE TRIGGER fail_replace_body
         BEFORE INSERT ON chunk_bodies
         WHEN NEW.code = 'FAIL_REPLACE'
         BEGIN
           SELECT RAISE(ABORT, 'simulated replace failure');
         END;",
    )
    .expect("create replace failure trigger");
    drop(conn);

    let attempted_file = file_record(rel, "attempt", 200);
    let attempted_pieces = vec![
        piece(
            rel,
            Some("mod::alpha"),
            "function",
            1,
            4,
            "fn alpha() {\n    changed_alpha();\n}\n",
            "mod alpha fn alpha changed_alpha",
        ),
        piece(
            rel,
            Some("mod::beta"),
            "function",
            8,
            10,
            "fn beta() {\n    stable_beta();\n}\n",
            "mod beta fn beta stable_beta",
        ),
        piece(
            rel,
            Some("mod::gamma"),
            "function",
            12,
            13,
            "FAIL_REPLACE",
            "mod gamma fn gamma",
        ),
    ];
    let result = store.replace_file(&attempted_file, &attempted_pieces);
    assert!(
        matches!(result, Err(StoreError::Backend(_))),
        "expected backend failure, got {result:?}"
    );

    assert_eq!(store.file(rel).expect("read file"), before_file);
    assert_eq!(store.outline(rel).expect("read outline"), before_outline);
    assert_eq!(raw_chunks(&db_path), before_chunks);
    assert_eq!(stored_pieces(&db_path), before_stored);
    assert_eq!(fts_rowids(&db_path, "chunks_fts"), before_word_rows);
    assert_eq!(fts_rowids(&db_path, "names_fts"), before_name_rows);
    assert!(chunks_fts_hits(&db_path, "\"changed_alpha\"").is_empty());
    assert_eq!(chunks_fts_hits(&db_path, "\"stable_alpha\"").len(), 1);
    assert_eq!(chunks_fts_hits(&db_path, "\"stable_beta\"").len(), 1);
    assert_fts_consistent(&db_path);
}

#[test]
fn fingerprint_encoding_separates_missing_empty_and_field_boundaries() {
    let dir = TestDir::new("fingerprint-encoding");
    let store = open_store(&dir);
    let db_path = dir.db_path();
    let rel = "src/fingerprint.rs";

    let first = vec![piece(rel, Some("mod::same"), "function", 1, 2, "ab", "c")];
    store
        .replace_file(&file_record(rel, "v1", 100), &first)
        .expect("initial fingerprint piece");
    let first_id = raw_chunks(&db_path)[0].chunk_id;

    // Same concatenated bytes as code="ab", tokenized="c" if field lengths
    // were omitted, but a different split across fields.
    let split = vec![piece(rel, Some("mod::same"), "function", 1, 2, "a", "bc")];
    store
        .replace_file(&file_record(rel, "v2", 200), &split)
        .expect("replace with different field boundary");
    let split_id = raw_chunks(&db_path)[0].chunk_id;
    assert_ne!(
        split_id, first_id,
        "field lengths must be part of the fingerprint"
    );

    let missing_name = vec![piece(rel, None, "window", 1, 2, "body", "tokens")];
    store
        .replace_file(&file_record(rel, "v3", 300), &missing_name)
        .expect("replace with missing symbol name");
    let missing_id = raw_chunks(&db_path)[0].chunk_id;
    assert_ne!(missing_id, split_id);

    let empty_name = vec![piece(rel, Some(""), "window", 1, 2, "body", "tokens")];
    store
        .replace_file(&file_record(rel, "v4", 400), &empty_name)
        .expect("replace with empty symbol string");
    let empty_id = raw_chunks(&db_path)[0].chunk_id;
    assert_ne!(
        empty_id, missing_id,
        "missing symbol_name and empty symbol_name must fingerprint differently"
    );
    assert_eq!(store.outline(rel).expect("outline"), infos(&empty_name));
    assert_fts_consistent(&db_path);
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
    assert_fts_consistent(&db_path);
}
