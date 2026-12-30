use super::*;
use std::fs;
use std::sync::mpsc;
use std::thread;

use rusqlite::{Connection, params};
use vethal_core::domain::{FileRecord, PieceInfo, PieceInput, Scope};
use vethal_core::store::IndexStore;

use crate::schema::SPLITTER_VERSION;
use crate::test_support::TestDir;

fn meta_map(db_path: &Path) -> std::collections::BTreeMap<String, String> {
    let conn = Connection::open(db_path).expect("open raw test connection");
    let mut stmt = conn
        .prepare("SELECT key, value FROM index_meta ORDER BY key")
        .expect("prepare meta query");
    stmt.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
        .expect("query meta")
        .collect::<Result<_, _>>()
        .expect("collect meta")
}

fn set_meta(db_path: &Path, key: &str, value: &str) {
    let conn = Connection::open(db_path).expect("open raw test connection");
    let updated = conn
        .execute(
            "UPDATE index_meta SET value = ?1 WHERE key = ?2",
            params![value, key],
        )
        .expect("update index_meta");
    assert_eq!(updated, 1, "expected to update {key}");
}

fn create_valid_index(dir: &TestDir) {
    let store = SqliteIndexStore::open(dir.db_path(), "/project/vethal").expect("open index");
    drop(store);
}

fn assert_current_meta(db_path: &Path, expected_root: &str) {
    let meta = meta_map(db_path);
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
        Some(expected_root)
    );
}

fn demo_file_and_piece() -> (FileRecord, PieceInput) {
    let file = FileRecord {
        rel_path: "src/lib.rs".to_string(),
        sha256: "a".repeat(64),
        size: 12,
        mtime_ns: 1_700_000_000_000_000_000,
        language: Some("Rust".to_string()),
        generated: false,
        indexed_at: 1_700_000_001,
    };
    let piece = PieceInput {
        info: PieceInfo {
            rel_path: "src/lib.rs".to_string(),
            symbol_name: Some("demo".to_string()),
            symbol_tail: Some("demo".to_string()),
            trait_name: None,
            chunk_kind: "function".to_string(),
            start_line: 1,
            end_line: 1,
            def_line: Some(1),
            part: None,
            part_count: None,
            token_count: 4,
        },
        code: "fn demo() {}\n".to_string(),
        tokenized_code: "fn demo".to_string(),
    };
    (file, piece)
}

fn assert_store_usable(store: &SqliteIndexStore) {
    let (file, piece) = demo_file_and_piece();

    store
        .replace_file(&file, std::slice::from_ref(&piece))
        .expect("write to recovered store");
    assert_eq!(store.file("src/lib.rs").expect("read file"), Some(file));
    assert_eq!(
        store.outline("src/lib.rs").expect("read outline"),
        vec![piece.info]
    );
    let hits = store
        .search_words(&["demo".to_string()], &Scope::default(), 5)
        .expect("search recovered store");
    assert_eq!(hits.len(), 1);
}

fn index_db_names(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(dir)
        .expect("read project dir")
        .map(|entry| {
            entry
                .expect("dir entry")
                .file_name()
                .to_string_lossy()
                .into_owned()
        })
        .filter(|name| name.ends_with(".db"))
        .collect();
    names.sort();
    names
}

#[test]
fn naming_and_discovery_pick_the_highest_sequence_and_ignore_other_files() {
    assert_eq!(index_file_name(0), "index-v1.db");
    assert_eq!(index_file_name(1), "index-v1-1.db");
    assert_eq!(index_file_name(42), "index-v1-42.db");
    assert_eq!(parse_index_file_name("index-v1.db"), Some(0));
    assert_eq!(parse_index_file_name("index-v1-7.db"), Some(7));
    assert_eq!(parse_index_file_name("index-v1-01.db"), Some(1));
    assert_eq!(parse_index_file_name("index-v1-0.db"), None);
    assert_eq!(parse_index_file_name("index-v1-00.db"), None);
    assert_eq!(
        parse_index_file_name("index-v1-18446744073709551616.db"),
        None
    );
    assert_eq!(parse_index_file_name("index-v1-abc.db"), None);
    assert_eq!(parse_index_file_name("index-v2.db"), None);
    assert_eq!(parse_index_file_name("index-v1-2.db-wal"), None);

    let dir = TestDir::new("vethal-sqlite-recovery-unit", "discovery");
    assert_eq!(discover_active_index(dir.path()).unwrap(), None);

    fs::write(dir.path().join("index-v2.db"), b"other version").unwrap();
    fs::write(dir.path().join("index-v1-3.db-wal"), b"sidecar").unwrap();
    fs::write(dir.path().join("index-v1-0.db"), b"zero").unwrap();
    fs::write(dir.path().join("index-v1-00.db"), b"zero padded").unwrap();
    fs::write(
        dir.path().join("index-v1-18446744073709551616.db"),
        b"overflow",
    )
    .unwrap();
    assert_eq!(discover_active_index(dir.path()).unwrap(), None);

    fs::write(dir.path().join("index-v1.db"), b"base").unwrap();
    fs::write(dir.path().join("index-v1-01.db"), b"leading zero").unwrap();
    assert_eq!(
        discover_active_index(dir.path()).unwrap(),
        Some((1, dir.path().join("index-v1-01.db")))
    );
    fs::write(dir.path().join("index-v1-1.db"), b"one").unwrap();
    assert_eq!(
        discover_active_index(dir.path()).unwrap(),
        Some((1, dir.path().join("index-v1-1.db")))
    );
    fs::write(dir.path().join("index-v1-2.db"), b"two").unwrap();
    fs::write(dir.path().join("index-v1-10.db"), b"ten").unwrap();
    fs::create_dir(dir.path().join("index-v1-99.db")).unwrap();

    assert_eq!(
        discover_active_index(dir.path()).unwrap(),
        Some((10, dir.path().join("index-v1-10.db")))
    );
    fs::remove_file(dir.path().join("index-v1-10.db")).unwrap();
    assert_eq!(
        discover_active_index(dir.path()).unwrap(),
        Some((2, dir.path().join("index-v1-2.db")))
    );
    fs::remove_file(dir.path().join("index-v1-2.db")).unwrap();
    assert_eq!(
        discover_active_index(dir.path()).unwrap(),
        Some((1, dir.path().join("index-v1-1.db")))
    );
    fs::remove_file(dir.path().join("index-v1-1.db")).unwrap();
    assert_eq!(
        discover_active_index(dir.path()).unwrap(),
        Some((1, dir.path().join("index-v1-01.db")))
    );
    fs::remove_file(dir.path().join("index-v1-01.db")).unwrap();
    assert_eq!(
        discover_active_index(dir.path()).unwrap(),
        Some((0, dir.path().join("index-v1.db")))
    );
}

#[test]
fn discovery_propagates_directory_read_errors() {
    let dir = TestDir::new("vethal-sqlite-recovery-unit", "discovery-errors");
    let missing = dir.path().join("missing");
    assert!(matches!(
        discover_active_index(&missing),
        Err(StoreError::Io(_))
    ));
    let file = dir.path().join("not-a-directory.txt");
    fs::write(&file, b"content").unwrap();
    assert!(matches!(
        discover_active_index(&file),
        Err(StoreError::Io(_))
    ));
}

#[test]
fn fresh_project_dir_creates_base_index_without_reporting_recovery() {
    let dir = TestDir::new("vethal-sqlite-recovery-unit", "fresh-project");
    let project_dir = dir.path().join("project");

    let outcome = SqliteIndexStore::open_in_dir(
        &project_dir,
        "/project/vethal",
        project_dir.join("sync.lock"),
    )
    .expect("create base index");

    let base_path = project_dir.join("index-v1.db");
    assert!(!outcome.recovered());
    assert_eq!(outcome.index_path(), base_path);
    assert_current_meta(&base_path, "/project/vethal");
    assert_eq!(index_db_names(&project_dir), vec!["index-v1.db"]);
    assert_store_usable(outcome.store());

    let second = SqliteIndexStore::open_in_dir(
        &project_dir,
        "/project/vethal",
        project_dir.join("sync.lock"),
    )
    .expect("reopen base index");
    assert!(!second.recovered());
    assert_eq!(second.index_path(), base_path);
    assert!(!project_dir.join("index-v1-1.db").exists());
}

#[test]
fn valid_index_opens_directly_without_creating_another_file() {
    let dir = TestDir::new("vethal-sqlite-recovery-unit", "happy-path");
    create_valid_index(&dir);
    let before = fs::read(dir.db_path()).expect("read valid index");

    let outcome = SqliteIndexStore::open_in_dir(dir.path(), "/project/vethal", dir.lock_path())
        .expect("open valid index in dir");

    assert!(!outcome.recovered());
    assert_eq!(outcome.index_path(), dir.db_path());
    assert_eq!(index_db_names(dir.path()), vec!["index-v1.db"]);
    assert!(!dir.path().join("index-v1-1.db").exists());
    assert_eq!(fs::read(dir.db_path()).unwrap(), before);
    assert_store_usable(outcome.store());
}

#[test]
fn open_in_dir_opens_valid_index_with_uncheckpointed_wal_from_another_store() {
    let dir = TestDir::new("vethal-sqlite-recovery-unit", "valid-with-wal");
    let store = SqliteIndexStore::open(dir.db_path(), "/project/vethal").expect("open writer");
    let (file, piece) = demo_file_and_piece();
    store
        .replace_file(&file, std::slice::from_ref(&piece))
        .expect("write through WAL");
    assert!(dir.db_path().with_extension("db-wal").exists());

    let outcome = SqliteIndexStore::open_in_dir(dir.path(), "/project/vethal", dir.lock_path())
        .expect("open valid index with pending WAL");
    assert!(!outcome.recovered());
    assert_eq!(outcome.index_path(), dir.db_path());
    assert_eq!(outcome.store().file("src/lib.rs").unwrap(), Some(file));
    assert!(!dir.path().join("index-v1-1.db").exists());
}

#[test]
fn raw_open_classifies_corrupt_database_as_corrupted() {
    let dir = TestDir::new("vethal-sqlite-recovery-unit", "raw-open-classification");
    fs::write(dir.db_path(), b"this is not a sqlite database").unwrap();

    let result = SqliteIndexStore::open(dir.db_path(), "/project/vethal");
    assert!(
        matches!(&result, Err(StoreError::Corrupted(_))),
        "raw open must report corruption, got {:?}",
        result.err()
    );
}

#[test]
fn validation_classifies_valid_corrupt_missing_and_mismatched_indexes() {
    let dir = TestDir::new("vethal-sqlite-recovery-unit", "validation");
    create_valid_index(&dir);
    assert!(validate_index(&dir.db_path()).is_ok());

    set_meta(&dir.db_path(), "splitter_version", "999");
    assert!(matches!(
        validate_index(&dir.db_path()),
        Err(StoreError::VersionMismatch(_))
    ));
    set_meta(&dir.db_path(), "splitter_version", SPLITTER_VERSION);
    set_meta(&dir.db_path(), "schema_version", "999");
    assert!(matches!(
        validate_index(&dir.db_path()),
        Err(StoreError::VersionMismatch(_))
    ));
    set_meta(&dir.db_path(), "schema_version", SCHEMA_VERSION);

    let conn = Connection::open(dir.db_path()).expect("raw connection");
    conn.execute("DROP TABLE chunk_bodies", [])
        .expect("drop required table");
    drop(conn);
    assert!(matches!(
        validate_index(&dir.db_path()),
        Err(StoreError::Corrupted(_))
    ));

    let garbage_dir = TestDir::new("vethal-sqlite-recovery-unit", "validation-garbage");
    fs::write(garbage_dir.db_path(), b"this is not a sqlite database").unwrap();
    assert!(matches!(
        validate_index(&garbage_dir.db_path()),
        Err(StoreError::Corrupted(_))
    ));

    assert!(matches!(
        validate_index(&garbage_dir.path().join("missing.db")),
        Err(StoreError::Backend(_))
    ));
}

#[test]
fn malformed_index_meta_columns_are_corruption_and_trigger_recovery() {
    let dir = TestDir::new("vethal-sqlite-recovery-unit", "malformed-meta");
    create_valid_index(&dir);
    let conn = Connection::open(dir.db_path()).expect("raw connection");
    conn.execute_batch(
        "DROP TABLE index_meta;
             CREATE TABLE index_meta (key TEXT PRIMARY KEY);",
    )
    .expect("replace index_meta with malformed columns");
    drop(conn);

    assert!(matches!(
        validate_index(&dir.db_path()),
        Err(StoreError::Corrupted(_))
    ));
    assert!(matches!(
        SqliteIndexStore::open(dir.db_path(), "/project/vethal"),
        Err(StoreError::Corrupted(_))
    ));
    let malformed_bytes = fs::read(dir.db_path()).expect("read malformed index bytes");

    let outcome = SqliteIndexStore::open_in_dir(dir.path(), "/project/vethal", dir.lock_path())
        .expect("recover malformed metadata");
    assert!(outcome.recovered());
    assert_eq!(outcome.index_path(), dir.path().join("index-v1-1.db"));
    assert_eq!(fs::read(dir.db_path()).unwrap(), malformed_bytes);
    assert_current_meta(&dir.path().join("index-v1-1.db"), "/project/vethal");
}

#[test]
fn validation_runs_quick_check_on_data_pages_while_metadata_stays_intact() {
    let dir = TestDir::new("vethal-sqlite-recovery-unit", "quick-check");
    create_valid_index(&dir);
    let conn = Connection::open(dir.db_path()).expect("raw connection");
    conn.execute_batch(
        "CREATE TABLE bait (data BLOB);
             INSERT INTO bait VALUES (zeroblob(131072));",
    )
    .expect("create pages to corrupt");
    let page_size: i64 = conn
        .query_row("PRAGMA page_size", [], |row| row.get(0))
        .expect("read page size");
    let page_count: i64 = conn
        .query_row("PRAGMA page_count", [], |row| row.get(0))
        .expect("read page count");
    assert!(page_count >= 8, "expected multiple pages, got {page_count}");
    drop(conn);
    let page_size = u64::try_from(page_size).expect("positive page size");
    let page_count = u64::try_from(page_count).expect("positive page count");

    let corrupted_page = page_count / 2;
    let path = dir.db_path();
    let mut bytes = fs::read(&path).expect("read database bytes");
    let offset = usize::try_from(page_size * (corrupted_page - 1)).unwrap();
    assert!(offset + 64 <= bytes.len());
    for byte in &mut bytes[offset..offset + 64] {
        *byte = 0xFF;
    }
    fs::write(&path, bytes).expect("write corrupted database");

    assert!(
        matches!(validate_index(&path), Err(StoreError::Corrupted(_))),
        "quick_check must detect corrupted data pages"
    );
}

#[test]
fn mismatched_splitter_version_recovers_once_and_preserves_old_index() {
    let dir = TestDir::new("vethal-sqlite-recovery-unit", "splitter-mismatch");
    create_valid_index(&dir);
    set_meta(&dir.db_path(), "splitter_version", "999");
    let old_bytes = fs::read(dir.db_path()).expect("read old index bytes");

    let outcome = SqliteIndexStore::open_in_dir(dir.path(), "/project/vethal", dir.lock_path())
        .expect("recover mismatched index");

    assert!(outcome.recovered());
    let new_path = dir.path().join("index-v1-1.db");
    assert_eq!(outcome.index_path(), new_path);
    assert_eq!(fs::read(dir.db_path()).unwrap(), old_bytes);
    assert_eq!(
        meta_map(&dir.db_path())
            .get("splitter_version")
            .map(String::as_str),
        Some("999")
    );
    assert_current_meta(&new_path, "/project/vethal");
    assert_eq!(
        index_db_names(dir.path()),
        vec!["index-v1-1.db", "index-v1.db"]
    );
    assert_store_usable(outcome.store());

    let second = SqliteIndexStore::open_in_dir(dir.path(), "/project/vethal", dir.lock_path())
        .expect("reopen recovered index");
    assert!(!second.recovered());
    assert_eq!(second.index_path(), new_path);
    assert!(!dir.path().join("index-v1-2.db").exists());
    assert_eq!(fs::read(dir.db_path()).unwrap(), old_bytes);
}

#[test]
fn mismatched_schema_version_recovers_to_next_sequence() {
    let dir = TestDir::new("vethal-sqlite-recovery-unit", "schema-mismatch");
    create_valid_index(&dir);
    set_meta(&dir.db_path(), "schema_version", "999");
    let old_bytes = fs::read(dir.db_path()).expect("read old index bytes");

    let outcome = SqliteIndexStore::open_in_dir(dir.path(), "/project/vethal", dir.lock_path())
        .expect("recover schema-mismatched index");

    assert!(outcome.recovered());
    let new_path = dir.path().join("index-v1-1.db");
    assert_eq!(outcome.index_path(), new_path);
    assert_eq!(fs::read(dir.db_path()).unwrap(), old_bytes);
    assert_current_meta(&new_path, "/project/vethal");
}

#[test]
fn corrupt_index_recovers_into_new_sequence_and_keeps_original_file() {
    let dir = TestDir::new("vethal-sqlite-recovery-unit", "corrupt-recovery");
    create_valid_index(&dir);
    let corrupt = vec![0xAB; 4096];
    fs::write(dir.db_path(), &corrupt).expect("damage index-v1.db");

    let outcome = SqliteIndexStore::open_in_dir(dir.path(), "/project/vethal", dir.lock_path())
        .expect("recover corrupt index");

    assert!(outcome.recovered());
    let new_path = dir.path().join("index-v1-1.db");
    assert_eq!(outcome.index_path(), new_path);
    assert_eq!(fs::read(dir.db_path()).unwrap(), corrupt);
    assert_current_meta(&new_path, "/project/vethal");
    assert_eq!(
        index_db_names(dir.path()),
        vec!["index-v1-1.db", "index-v1.db"]
    );
    assert_store_usable(outcome.store());

    let second = SqliteIndexStore::open_in_dir(dir.path(), "/project/vethal", dir.lock_path())
        .expect("reopen recovered index");
    assert!(!second.recovered());
    assert_eq!(second.index_path(), new_path);
    assert_eq!(fs::read(dir.db_path()).unwrap(), corrupt);
}

#[test]
fn corrupt_newest_sequence_creates_the_next_sequence_and_leaves_old_files() {
    let dir = TestDir::new("vethal-sqlite-recovery-unit", "corrupt-newest");
    create_valid_index(&dir);
    drop(SqliteIndexStore::open(dir.path().join("index-v1-1.db"), "/project/vethal").unwrap());
    fs::write(dir.path().join("index-v1-2.db"), b"newest is corrupt").unwrap();
    let oldest = fs::read(dir.db_path()).unwrap();

    let outcome = SqliteIndexStore::open_in_dir(dir.path(), "/project/vethal", dir.lock_path())
        .expect("recover corrupt newest index");

    assert!(outcome.recovered());
    assert_eq!(outcome.index_path(), dir.path().join("index-v1-3.db"));
    assert_eq!(fs::read(dir.db_path()).unwrap(), oldest);
    assert_eq!(
        fs::read(dir.path().join("index-v1-2.db")).unwrap(),
        b"newest is corrupt"
    );
    assert!(dir.path().join("index-v1-1.db").is_file());
    assert_eq!(
        index_db_names(dir.path()),
        vec![
            "index-v1-1.db",
            "index-v1-2.db",
            "index-v1-3.db",
            "index-v1.db"
        ]
    );
}

#[test]
fn failed_recovery_creation_keeps_the_corrupt_index_unchanged_and_reports_error() {
    let dir = TestDir::new("vethal-sqlite-recovery-unit", "failed-recovery");
    let corrupt = b"corrupt index bytes".to_vec();
    fs::write(dir.db_path(), &corrupt).unwrap();
    fs::create_dir(dir.path().join("index-v1-1.db")).unwrap();

    let result = SqliteIndexStore::open_in_dir(dir.path(), "/project/vethal", dir.lock_path());
    assert!(
        result.is_err(),
        "blocked creation of next sequence must report an error"
    );
    assert_eq!(fs::read(dir.db_path()).unwrap(), corrupt);
    assert!(dir.path().join("index-v1-1.db").is_dir());
    assert_eq!(
        index_db_names(dir.path()),
        vec!["index-v1-1.db", "index-v1.db"]
    );

    let second = SqliteIndexStore::open_in_dir(dir.path(), "/project/vethal", dir.lock_path());
    assert!(second.is_err());
    assert_eq!(fs::read(dir.db_path()).unwrap(), corrupt);
    assert!(!dir.path().join("index-v1-2.db").exists());
}

#[test]
fn failed_creation_preserves_existing_index_and_sidecars() {
    let dir = TestDir::new("vethal-sqlite-recovery-unit", "sidecar-preserved");
    let corrupt = b"corrupt base index".to_vec();
    fs::write(dir.db_path(), &corrupt).unwrap();
    let new_path = dir.path().join("index-v1-1.db");
    let wal_path = sidecar_path(&new_path, "-wal");
    fs::write(&wal_path, b"pre-existing sidecar").unwrap();

    for attempt in 0..2 {
        let result = SqliteIndexStore::open_in_dir(dir.path(), "/project/vethal", dir.lock_path());
        assert!(
            matches!(&result, Err(StoreError::Backend(_))),
            "attempt {attempt}: expected existing sidecar error, got {:?}",
            result.err()
        );
        assert_eq!(fs::read(dir.db_path()).unwrap(), corrupt);
        assert_eq!(fs::read(&wal_path).unwrap(), b"pre-existing sidecar");
        assert!(!new_path.exists());
        assert!(!dir.path().join("index-v1-2.db").exists());
    }
}

#[test]
fn disk_full_during_new_index_initialization_preserves_old_index_and_retry_recovers() {
    let dir = TestDir::new("vethal-sqlite-recovery-unit", "disk-full-initialize");
    let corrupt = b"corrupt base index for disk full".to_vec();
    fs::write(dir.db_path(), &corrupt).unwrap();
    let next_path = dir.path().join("index-v1-1.db");
    let reservation = reserve_new_index_file(&next_path).expect("reserve next index");
    let connection = SqliteIndexStore::open_new_connection(&next_path)
        .expect("open reserved connection before initialization");
    let max_pages: i64 = connection
        .query_row("PRAGMA max_page_count = 1", [], |row| row.get(0))
        .expect("limit new index pages");
    assert_eq!(max_pages, 1);

    let result = SqliteIndexStore::initialize_new(&next_path, "/project/vethal", connection);
    let error = match result {
        Err(error) => error,
        Ok(_) => panic!("expected storage-full failure during initialization"),
    };
    assert!(
        matches!(&error, StoreError::Io(io_error) if io_error.kind() == std::io::ErrorKind::StorageFull),
        "unexpected initialization error: {error:?}"
    );
    drop(reservation);
    assert_eq!(
        fs::read(dir.db_path()).unwrap(),
        corrupt,
        "old index must stay byte-for-byte unchanged after failed initialization"
    );

    let outcome = SqliteIndexStore::open_in_dir(dir.path(), "/project/vethal", dir.lock_path())
        .expect("retry recovers past failed partial sequence");
    assert!(outcome.recovered());
    assert_eq!(
        outcome.index_path(),
        dir.path().join("index-v1-2.db"),
        "retry must skip the failed sequence file"
    );
    assert_store_usable(outcome.store());
    assert_eq!(fs::read(dir.db_path()).unwrap(), corrupt);

    let reopened = SqliteIndexStore::open_in_dir(dir.path(), "/project/vethal", dir.lock_path())
        .expect("reopen recovered index after retry");
    assert!(!reopened.recovered());
    assert_eq!(reopened.index_path(), dir.path().join("index-v1-2.db"));
}

#[test]
fn reserve_new_index_file_rejects_existing_entries_and_sidecars() {
    let dir = TestDir::new("vethal-sqlite-recovery-unit", "reserve-existing");
    let existing = dir.path().join("existing-index.db");
    fs::write(&existing, b"keep existing bytes").unwrap();
    let result = reserve_new_index_file(&existing);
    assert!(matches!(result, Err(StoreError::Backend(_))));
    assert_eq!(fs::read(&existing).unwrap(), b"keep existing bytes");

    let directory = dir.path().join("directory-index.db");
    fs::create_dir(&directory).unwrap();
    let result = reserve_new_index_file(&directory);
    assert!(matches!(result, Err(StoreError::Backend(_))));
    assert!(directory.is_dir());

    for (index, suffix) in ["-wal", "-shm", "-journal"].into_iter().enumerate() {
        let path = dir.path().join(format!("candidate-{index}.db"));
        let sidecar = sidecar_path(&path, suffix);
        fs::write(&sidecar, b"keep existing sidecar").unwrap();
        let result = reserve_new_index_file(&path);
        assert!(matches!(result, Err(StoreError::Backend(_))));
        assert_eq!(fs::read(&sidecar).unwrap(), b"keep existing sidecar");
        assert!(!path.exists());
    }
}

#[test]
fn reservation_protects_new_file_from_replacement_before_open() {
    let dir = TestDir::new("vethal-sqlite-recovery-unit", "reservation-replacement");
    let path = dir.path().join("index-v1-1.db");
    let reservation = reserve_new_index_file(&path).expect("reserve new index");
    let foreign_path = dir.path().join("foreign.db");
    let foreign_store =
        SqliteIndexStore::open(&foreign_path, "/foreign/project").expect("open foreign index");
    drop(foreign_store);
    let foreign_bytes = fs::read(&foreign_path).expect("read foreign bytes");
    let foreign_identity = FileIdentity::from_path(&foreign_path).expect("foreign file identity");
    assert_ne!(foreign_identity, reservation.identity);
    assert!(verify_path_identity(&path, reservation.identity).is_ok());
    assert!(matches!(
        verify_path_identity(&path, foreign_identity),
        Err(StoreError::Backend(_))
    ));

    let replace_result = fs::rename(&foreign_path, &path);
    #[cfg(windows)]
    {
        let error =
            replace_result.expect_err("reservation handle must block replacement on Windows");
        assert!(
            matches!(error.raw_os_error(), Some(5) | Some(32)),
            "expected access denied or sharing violation, got {error:?}"
        );
        assert_eq!(fs::read(&foreign_path).unwrap(), foreign_bytes);
        assert_eq!(fs::symlink_metadata(&path).unwrap().len(), 0);
        let store = open_reserved_index(&path, "/project/vethal", &reservation)
            .expect("open reserved index after blocked replacement");
        assert_store_usable(&store);
        assert_eq!(fs::read(&foreign_path).unwrap(), foreign_bytes);
    }
    #[cfg(not(windows))]
    {
        replace_result.expect("replace reserved file on Unix");
        let result = open_reserved_index(&path, "/project/vethal", &reservation);
        assert!(
            matches!(&result, Err(StoreError::Backend(_))),
            "identity mismatch must reject replacement, got {:?}",
            result.err()
        );
        assert_eq!(fs::read(&path).unwrap(), foreign_bytes);
    }
}

#[cfg(unix)]
#[test]
fn sqlite_open_verification_rejects_swapped_then_restored_path() {
    let dir = TestDir::new("vethal-sqlite-recovery-unit", "swap-restore");
    let path = dir.path().join("index-v1-1.db");
    let reservation = reserve_new_index_file(&path).expect("reserve new index");
    let hidden_reserved = dir.path().join("hidden-reserved.db");
    let foreign_path = dir.path().join("foreign.db");
    let foreign_store =
        SqliteIndexStore::open(&foreign_path, "/foreign/project").expect("open foreign index");
    drop(foreign_store);
    let foreign_bytes = fs::read(&foreign_path).expect("read foreign bytes");
    let _second_reserved_handle = std::fs::File::open(&path).expect("open reserved handle twice");

    fs::rename(&path, &hidden_reserved).expect("move reserved file aside");
    fs::rename(&foreign_path, &path).expect("move foreign file onto index path");
    let connection =
        SqliteIndexStore::open_new_connection(&path).expect("open connection to swapped path");
    fs::rename(&path, &foreign_path).expect("move foreign file back");
    fs::rename(&hidden_reserved, &path).expect("restore reserved file at index path");

    let result = verify_opened_reserved(&path, &reservation, &connection);
    assert!(
        matches!(&result, Err(StoreError::Backend(_))),
        "swap that restores the reserved path must be rejected: {:?}",
        result.err()
    );
    drop(connection);
    assert_eq!(
        fs::read(&foreign_path).unwrap(),
        foreign_bytes,
        "foreign database must stay byte-for-byte unchanged"
    );
    assert_eq!(fs::symlink_metadata(&path).unwrap().len(), 0);

    let reserved_connection =
        SqliteIndexStore::open_new_connection(&path).expect("open reserved connection");
    verify_opened_reserved(&path, &reservation, &reserved_connection)
        .expect("reserved connection verifies");
    drop(reserved_connection);
    drop(_second_reserved_handle);
    assert_eq!(fs::symlink_metadata(&path).unwrap().len(), 0);
    assert_eq!(fs::read(&foreign_path).unwrap(), foreign_bytes);
}

#[cfg(windows)]
#[test]
fn repeated_operational_open_errors_do_not_create_new_sequences() {
    use std::os::windows::fs::OpenOptionsExt;

    let dir = TestDir::new("vethal-sqlite-recovery-unit", "operational-open-errors");
    create_valid_index(&dir);
    let before = fs::read(dir.db_path()).expect("read valid index");
    let blocker = OpenOptions::new()
        .read(true)
        .share_mode(0)
        .open(dir.db_path())
        .expect("hold database handle without sharing");

    for attempt in 0..2 {
        let result = SqliteIndexStore::open_in_dir(dir.path(), "/project/vethal", dir.lock_path());
        assert!(
            matches!(&result, Err(StoreError::Backend(_))),
            "attempt {attempt}: expected operational Backend error, got {:?}",
            result.err()
        );
        assert!(!dir.path().join("index-v1-1.db").exists());
        assert!(!dir.path().join("index-v1-2.db").exists());
    }
    drop(blocker);
    assert_eq!(fs::read(dir.db_path()).unwrap(), before);
    assert_eq!(index_db_names(dir.path()), vec!["index-v1.db"]);
}

#[cfg(windows)]
#[test]
fn recovery_rejects_dangling_next_index_symlink_without_creating_target() {
    let dir = TestDir::new("vethal-sqlite-recovery-unit", "dangling-symlink");
    let corrupt = b"corrupt base index".to_vec();
    fs::write(dir.db_path(), &corrupt).unwrap();
    let target = dir.path().join("outside-target.db");
    let link = dir.path().join("index-v1-1.db");
    match std::os::windows::fs::symlink_file(&target, &link) {
        Ok(()) => {
            eprintln!("created dangling file symlink for recovery test");
        }
        Err(error)
            if error.kind() == std::io::ErrorKind::PermissionDenied
                || error.raw_os_error() == Some(1314) =>
        {
            eprintln!("skipping symlink test: Windows denied file symlink creation: {error}");
            return;
        }
        Err(error) => panic!("failed to create file symlink: {error}"),
    }

    let result = SqliteIndexStore::open_in_dir(dir.path(), "/project/vethal", dir.lock_path());
    assert!(
        result.is_err(),
        "existing symlink at the next index path must be rejected"
    );
    assert!(
        !target.exists(),
        "recovery must not create the symlink target outside the project dir"
    );
    assert!(
        fs::symlink_metadata(&link).is_ok(),
        "the symlink entry must remain untouched"
    );
    assert_eq!(fs::read(dir.db_path()).unwrap(), corrupt);
}

#[test]
fn sync_lock_times_out_as_busy_and_retries_after_release() {
    let dir = TestDir::new("vethal-sqlite-recovery-unit", "lock");
    let lock_path = dir.lock_path();
    let held =
        SyncLock::acquire_with_timeout(&lock_path, Duration::from_secs(1)).expect("first lock");
    let started = Instant::now();
    let result = SyncLock::acquire_with_timeout(&lock_path, Duration::from_millis(40));
    assert!(matches!(result, Err(StoreError::Busy)), "got {result:?}");
    assert!(started.elapsed() >= Duration::from_millis(30));

    let releaser = thread::spawn(move || {
        thread::sleep(Duration::from_millis(60));
        drop(held);
    });
    let second = SyncLock::acquire_with_timeout(&lock_path, Duration::from_secs(2))
        .expect("acquire after release");
    drop(second);
    releaser.join().expect("releaser thread");
}

#[test]
fn recovery_waits_for_the_sync_lock_before_creating_a_sequence() {
    let dir = TestDir::new("vethal-sqlite-recovery-unit", "recovery-waits-for-lock");
    let corrupt = b"corrupt while locked".to_vec();
    fs::write(dir.db_path(), &corrupt).unwrap();
    let lock_path = dir.lock_path();
    let held =
        SyncLock::acquire_with_timeout(&lock_path, Duration::from_secs(1)).expect("hold sync lock");
    let project_dir = dir.path().to_path_buf();
    let lock_for_thread = lock_path.clone();
    let (sender, receiver) = mpsc::channel();

    let worker = thread::spawn(move || {
        let result = recover_to_next_sequence(&project_dir, "/project/vethal", &lock_for_thread);
        sender.send(result).expect("send recovery result");
    });

    assert!(
        receiver.recv_timeout(Duration::from_millis(80)).is_err(),
        "recovery must wait while the sync lock is held"
    );
    assert_eq!(fs::read(dir.db_path()).unwrap(), corrupt);
    assert!(!dir.path().join("index-v1-1.db").exists());

    drop(held);
    let outcome = receiver
        .recv_timeout(Duration::from_secs(2))
        .expect("recovery completes after lock release")
        .expect("recovery succeeds");
    worker.join().expect("recovery worker");
    assert!(outcome.recovered());
    assert_eq!(outcome.index_path(), dir.path().join("index-v1-1.db"));
    assert_eq!(fs::read(dir.db_path()).unwrap(), corrupt);
}
