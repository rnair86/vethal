//! SQLite white-box tests for schema, metadata, reads, writes, and rollback.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::{Arc, Barrier};

use rusqlite::params;
use vethal_core::domain::Scope;
use vethal_core::store::{IndexStore, StoreError};
use vethal_sqlite::{SCHEMA_VERSION, SPLITTER_VERSION, SqliteIndexStore};

mod common;
mod support;
use common::*;
use support::TestDir;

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

#[test]
fn schema_and_metadata_match_the_design() {
    let dir = TestDir::new("vethal-sqlite", "schema");
    let store = open_store(&dir);
    let db_path = dir.path().join("index-v1.db");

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
    let dir = TestDir::new("vethal-sqlite", "reopen");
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
        meta_map(&dir.path().join("index-v1.db"))
            .get("project_root")
            .map(String::as_str),
        Some("/project/vethal")
    );
}

#[test]
fn reopen_with_different_project_root_preserves_existing_meta() {
    let dir = TestDir::new("vethal-sqlite", "meta-preserve-root");
    let db_path = dir.path().join("index-v1.db");
    {
        let _store = SqliteIndexStore::open(&db_path, "/project/vethal").expect("open new store");
    }

    let reopened =
        SqliteIndexStore::open(&db_path, "/different/root").expect("reopen existing store");
    drop(reopened);

    let meta = meta_map(&db_path);
    assert_eq!(
        meta.get("project_root").map(String::as_str),
        Some("/project/vethal"),
        "existing metadata must not be rewritten on reopen"
    );
    assert_eq!(
        meta.get("schema_version").map(String::as_str),
        Some(SCHEMA_VERSION)
    );
    assert_eq!(
        meta.get("splitter_version").map(String::as_str),
        Some(SPLITTER_VERSION)
    );
}

#[test]
fn open_rejects_incompatible_schema_or_splitter_version_without_rewriting_meta() {
    let dir = TestDir::new("vethal-sqlite", "meta-version-mismatch");
    let db_path = dir.path().join("index-v1.db");
    {
        let _store = open_store(&dir);
    }

    let table_exists = |db_path: &Path, table: &str| -> bool {
        let conn = raw_conn(db_path);
        conn.query_row(
            "SELECT EXISTS(
                SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = ?1
             )",
            params![table],
            |row| row.get(0),
        )
        .expect("check table existence")
    };

    let conn = raw_conn(&db_path);
    conn.execute_batch(
        "DROP TABLE chunk_bodies;
         UPDATE index_meta SET value = '999' WHERE key = 'schema_version';",
    )
    .expect("set incompatible schema version and remove a v1 table");
    drop(conn);

    let result = SqliteIndexStore::open(&db_path, "/project/vethal");
    assert!(
        matches!(result, Err(StoreError::VersionMismatch(_))),
        "expected schema version mismatch"
    );
    let meta = meta_map(&db_path);
    assert_eq!(meta.get("schema_version").map(String::as_str), Some("999"));
    assert_eq!(
        meta.get("splitter_version").map(String::as_str),
        Some(SPLITTER_VERSION)
    );
    assert_eq!(
        meta.get("project_root").map(String::as_str),
        Some("/project/vethal")
    );
    assert!(
        !table_exists(&db_path, "chunk_bodies"),
        "incompatible index schema must be left untouched"
    );

    let conn = raw_conn(&db_path);
    conn.execute(
        "UPDATE index_meta SET value = ?1 WHERE key = 'schema_version'",
        params![SCHEMA_VERSION],
    )
    .expect("restore schema version");
    conn.execute(
        "UPDATE index_meta SET value = '999' WHERE key = 'splitter_version'",
        [],
    )
    .expect("set incompatible splitter version");
    drop(conn);

    let result = SqliteIndexStore::open(&db_path, "/project/vethal");
    assert!(
        matches!(result, Err(StoreError::VersionMismatch(_))),
        "expected splitter version mismatch"
    );
    let meta = meta_map(&db_path);
    assert_eq!(
        meta.get("splitter_version").map(String::as_str),
        Some("999")
    );
    assert_eq!(
        meta.get("project_root").map(String::as_str),
        Some("/project/vethal")
    );
    assert!(
        !table_exists(&db_path, "chunk_bodies"),
        "incompatible index schema must stay untouched"
    );
}

#[test]
fn open_rejects_previous_splitter_version_one_after_macro_rule_change() {
    let dir = TestDir::new("vethal-sqlite", "previous-splitter-version");
    let db_path = dir.path().join("index-v1.db");
    {
        let _store = open_store(&dir);
    }
    let conn = raw_conn(&db_path);
    conn.execute(
        "UPDATE index_meta SET value = '1' WHERE key = 'splitter_version'",
        [],
    )
    .expect("set previous splitter version");
    drop(conn);

    let result = SqliteIndexStore::open(&db_path, "/project/vethal");
    assert!(
        matches!(result, Err(StoreError::VersionMismatch(_))),
        "expected previous splitter version mismatch"
    );
    let meta = meta_map(&db_path);
    assert_eq!(meta.get("splitter_version").map(String::as_str), Some("1"));
}

#[test]
fn open_rejects_valid_metadata_when_a_required_table_is_missing() {
    let dir = TestDir::new("vethal-sqlite", "meta-missing-table");
    let db_path = dir.path().join("index-v1.db");
    {
        let _store = open_store(&dir);
    }
    let conn = raw_conn(&db_path);
    conn.execute("DROP TABLE chunk_bodies", [])
        .expect("remove required table");
    drop(conn);

    let result = SqliteIndexStore::open(&db_path, "/project/vethal");
    assert!(
        matches!(result, Err(StoreError::Corrupted(_))),
        "expected corruption error for missing required table"
    );

    let conn = raw_conn(&db_path);
    let exists: bool = conn
        .query_row(
            "SELECT EXISTS(
                SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'chunk_bodies'
             )",
            [],
            |row| row.get(0),
        )
        .expect("check missing table");
    assert!(!exists, "open must not recreate missing tables");
}

#[test]
fn open_rejects_missing_or_empty_meta_when_any_index_table_exists() {
    let dir_missing = TestDir::new("vethal-sqlite", "meta-missing-partial-tables");
    let conn = raw_conn(&dir_missing.path().join("index-v1.db"));
    conn.execute("CREATE TABLE files (file_id INTEGER PRIMARY KEY)", [])
        .expect("create partial files table");
    drop(conn);
    let result = SqliteIndexStore::open(dir_missing.path().join("index-v1.db"), "/project/vethal");
    assert!(
        matches!(result, Err(StoreError::Corrupted(_))),
        "missing index_meta with only files table must be corruption"
    );
    let conn = raw_conn(&dir_missing.path().join("index-v1.db"));
    let tables: BTreeSet<String> = conn
        .prepare("SELECT name FROM sqlite_master WHERE type = 'table'")
        .expect("prepare table query")
        .query_map([], |row| row.get(0))
        .expect("query tables")
        .collect::<Result<_, _>>()
        .expect("collect tables");
    assert!(tables.contains("files"));
    assert!(!tables.contains("chunks"));
    drop(conn);

    let dir_empty = TestDir::new("vethal-sqlite", "meta-empty-partial-tables");
    let conn = raw_conn(&dir_empty.path().join("index-v1.db"));
    conn.execute_batch(
        "CREATE TABLE index_meta (key TEXT PRIMARY KEY, value TEXT NOT NULL);
         CREATE TABLE files (file_id INTEGER PRIMARY KEY);",
    )
    .expect("create empty meta and partial files table");
    drop(conn);
    let result = SqliteIndexStore::open(dir_empty.path().join("index-v1.db"), "/project/vethal");
    assert!(
        matches!(result, Err(StoreError::Corrupted(_))),
        "empty index_meta with files table must be corruption"
    );
    let conn = raw_conn(&dir_empty.path().join("index-v1.db"));
    let tables: BTreeSet<String> = conn
        .prepare("SELECT name FROM sqlite_master WHERE type = 'table'")
        .expect("prepare table query")
        .query_map([], |row| row.get(0))
        .expect("query tables")
        .collect::<Result<_, _>>()
        .expect("collect tables");
    assert!(tables.contains("files"));
    assert!(!tables.contains("chunks"));
    let meta_count: i64 = conn
        .query_row("SELECT count(*) FROM index_meta", [], |row| row.get(0))
        .expect("count meta rows");
    assert_eq!(meta_count, 0);
}

#[test]
fn concurrent_open_of_fresh_database_creates_one_complete_metadata_set() {
    let dir = TestDir::new("vethal-sqlite", "concurrent-open");
    let db_path = dir.path().join("index-v1.db");
    let barrier = Arc::new(Barrier::new(2));
    let mut handles = Vec::new();
    for _ in 0..2 {
        let path = db_path.clone();
        let barrier = Arc::clone(&barrier);
        handles.push(std::thread::spawn(move || {
            barrier.wait();
            SqliteIndexStore::open(&path, "/project/vethal").map(|_| ())
        }));
    }
    for handle in handles {
        let result = handle.join().expect("concurrent open thread");
        assert!(result.is_ok(), "concurrent open failed: {result:?}");
    }

    let meta = meta_map(&db_path);
    assert_eq!(meta.len(), 3);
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
}

#[test]
fn failed_metadata_insert_rolls_back_schema_creation() {
    let dir = TestDir::new("vethal-sqlite", "meta-insert-rollback");
    let db_path = dir.path().join("index-v1.db");
    let conn = raw_conn(&db_path);
    conn.execute_batch(
        "CREATE TABLE index_meta (key TEXT PRIMARY KEY, value TEXT NOT NULL);
         CREATE TRIGGER fail_project_root
         BEFORE INSERT ON index_meta
         WHEN NEW.key = 'project_root'
         BEGIN
           SELECT RAISE(ABORT, 'simulated meta failure');
         END;",
    )
    .expect("create partial index_meta and failure trigger");
    drop(conn);

    let result = SqliteIndexStore::open(&db_path, "/project/vethal");
    assert!(
        matches!(result, Err(StoreError::Backend(_))),
        "expected backend failure from aborted metadata insert"
    );

    let conn = raw_conn(&db_path);
    let tables: BTreeSet<String> = conn
        .prepare("SELECT name FROM sqlite_master WHERE type = 'table'")
        .expect("prepare table query")
        .query_map([], |row| row.get(0))
        .expect("query tables")
        .collect::<Result<_, _>>()
        .expect("collect tables");
    let expected: BTreeSet<String> = ["index_meta".to_string()].into_iter().collect();
    assert_eq!(
        tables, expected,
        "failed metadata insert must roll back schema creation"
    );
    drop(conn);
    assert!(meta_map(&db_path).is_empty());
}

#[test]
fn first_replace_persists_file_outline_bodies_and_search_rows() {
    let dir = TestDir::new("vethal-sqlite", "first-insert");
    let store = open_store(&dir);
    let db_path = dir.path().join("index-v1.db");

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
    assert_eq!(stored_pieces(&db_path).len(), 3);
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

    let exact_names = store
        .find_name("Widget::new", &Scope::default(), 5, 5)
        .expect("find_name");
    assert_eq!(exact_names.total_matches, 1);
    assert_eq!(
        exact_names.top_pieces[0].info.symbol_name.as_deref(),
        Some("Widget::new")
    );
    assert_eq!(exact_names.top_pieces[0].code, pieces[0].code);
    let word_matches = store
        .search_words(&["widget".to_string()], &Scope::default(), 10)
        .expect("search_words");
    assert_eq!(word_matches.len(), 1);
    assert_eq!(
        word_matches[0].info.symbol_name.as_deref(),
        Some("Widget::new")
    );
    assert!(
        store
            .search_words(&[], &Scope::default(), 10)
            .expect("empty search_words")
            .is_empty()
    );
}

#[test]
fn remove_file_cleans_rows_and_missing_path_is_noop() {
    let dir = TestDir::new("vethal-sqlite", "remove");
    let store = open_store(&dir);
    let db_path = dir.path().join("index-v1.db");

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
fn replace_with_empty_pieces_clears_piece_and_fts_rows() {
    let dir = TestDir::new("vethal-sqlite", "empty-pieces");
    let store = open_store(&dir);
    let db_path = dir.path().join("index-v1.db");
    let rel = "src/empty.rs";
    let pieces = vec![
        piece(
            rel,
            Some("mod::gone"),
            "function",
            1,
            2,
            "fn gone() {}\n",
            "mod gone fn",
        ),
        piece(rel, None, "window", 4, 5, "window_only();\n", "window_only"),
    ];
    store
        .replace_file(&file_record(rel, "v1", 100), &pieces)
        .expect("insert file");
    assert_eq!(table_count(&db_path, "chunks"), 2);

    let empty_file = file_record(rel, "v2", 200);
    store
        .replace_file(&empty_file, &[])
        .expect("replace with empty pieces");
    assert_eq!(store.file(rel).expect("read file"), Some(empty_file));
    assert!(store.outline(rel).expect("outline").is_empty());
    assert_eq!(table_count(&db_path, "files"), 1);
    for table in ["chunks", "chunk_bodies", "chunks_fts", "names_fts"] {
        assert_eq!(table_count(&db_path, table), 0, "rows left in {table}");
    }
    assert_fts_consistent(&db_path);
}

#[test]
fn failed_first_insert_rolls_back_everything() {
    let dir = TestDir::new("vethal-sqlite", "rollback-insert");
    let store = open_store(&dir);
    let db_path = dir.path().join("index-v1.db");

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
