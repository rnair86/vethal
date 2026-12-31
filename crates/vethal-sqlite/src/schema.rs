//! SQLite schema constants, pragma setup, and idempotent DDL creation.

use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use rusqlite::{Connection, Transaction, TransactionBehavior, params};
use vethal_core::store::StoreError;

use crate::error::map_sqlite;

/// Current index schema version stored in `index_meta`.
pub const SCHEMA_VERSION: &str = "1";

/// Current splitting/normalization/search-word rules version stored in `index_meta`.
///
/// Bumped to `"2"` when Rust macro invocation body re-parsing changed the
/// splitting rules and pieces produced for macro-wrapped definitions (#29).
pub const SPLITTER_VERSION: &str = "2";

/// Minimum SQLite runtime version (3.54.0) required for correct FTS5 BM25
/// totals after deletes from `contentless_delete` tables.
pub const MIN_SQLITE_VERSION_NUMBER: i32 = 3_054_000;

const SCHEMA_SQL: &str = r#"
CREATE TABLE IF NOT EXISTS index_meta (
  key   TEXT PRIMARY KEY,
  value TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS files (
  file_id    INTEGER PRIMARY KEY,
  rel_path   TEXT NOT NULL UNIQUE,
  sha256     TEXT NOT NULL,
  size       INTEGER NOT NULL,
  mtime_ns   INTEGER NOT NULL,
  language   TEXT,
  generated  INTEGER NOT NULL DEFAULT 0,
  indexed_at INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS chunks (
  chunk_id    INTEGER PRIMARY KEY AUTOINCREMENT,
  file_id     INTEGER NOT NULL REFERENCES files(file_id) ON DELETE CASCADE,
  symbol_name TEXT,
  symbol_tail TEXT,
  trait_name  TEXT,
  chunk_kind  TEXT NOT NULL,
  start_line  INTEGER NOT NULL,
  end_line    INTEGER NOT NULL,
  def_line    INTEGER,
  part        INTEGER,
  part_count  INTEGER,
  token_count INTEGER NOT NULL,
  fingerprint BLOB NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_chunks_file   ON chunks(file_id);
CREATE INDEX IF NOT EXISTS idx_chunks_symbol ON chunks(symbol_name);
CREATE INDEX IF NOT EXISTS idx_chunks_tail   ON chunks(symbol_tail);

CREATE TABLE IF NOT EXISTS chunk_bodies (
  chunk_id INTEGER PRIMARY KEY REFERENCES chunks(chunk_id) ON DELETE CASCADE,
  code     TEXT NOT NULL
);

CREATE VIRTUAL TABLE IF NOT EXISTS chunks_fts USING fts5(
  rel_path, symbol_name, tokenized_code,
  content='', contentless_delete=1,
  tokenize="unicode61 remove_diacritics 2 tokenchars '_'"
);

CREATE VIRTUAL TABLE IF NOT EXISTS names_fts USING fts5(
  symbol_name,
  content='', contentless_delete=1,
  tokenize='trigram'
);
"#;

/// Sets the connection-local busy timeout used for lock waits.
pub(crate) fn configure_busy_timeout(conn: &Connection) -> rusqlite::Result<()> {
    conn.busy_timeout(Duration::from_millis(5_000))
}

/// Applies the writer connection pragmas required by the index.
pub(crate) fn configure_writer_pragmas(conn: &Connection) -> rusqlite::Result<()> {
    conn.pragma_update(None, "journal_mode", "WAL")?;
    conn.pragma_update(None, "synchronous", "NORMAL")?;
    conn.pragma_update(None, "foreign_keys", "ON")?;
    Ok(())
}

fn read_meta(conn: &Connection) -> rusqlite::Result<BTreeMap<String, String>> {
    let mut stmt = conn.prepare("SELECT key, value FROM index_meta ORDER BY key")?;
    let rows = stmt.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;
    rows.collect()
}

fn map_metadata_error(error: rusqlite::Error) -> StoreError {
    match &error {
        rusqlite::Error::InvalidColumnType(..)
        | rusqlite::Error::FromSqlConversionFailure(..)
        | rusqlite::Error::Utf8Error(..) => {
            StoreError::Corrupted(format!("malformed index_meta: {error}"))
        }
        _ => map_sqlite(error),
    }
}

fn table_columns(conn: &Connection, table: &str) -> Result<BTreeSet<String>, StoreError> {
    let mut stmt = conn
        .prepare(&format!("PRAGMA table_info({table})"))
        .map_err(map_sqlite)?;
    let rows = stmt
        .query_map([], |row| row.get::<_, String>(1))
        .map_err(map_sqlite)?;
    rows.collect::<Result<BTreeSet<_>, _>>().map_err(map_sqlite)
}

fn validate_index_meta_columns(conn: &Connection) -> Result<(), StoreError> {
    let columns = table_columns(conn, "index_meta")?;
    for required in ["key", "value"] {
        if !columns.contains(required) {
            return Err(StoreError::Corrupted(format!(
                "index_meta is missing required column {required}"
            )));
        }
    }
    Ok(())
}

fn validate_meta(meta: &BTreeMap<String, String>) -> Result<(), StoreError> {
    match meta.get("schema_version") {
        Some(version) if version == SCHEMA_VERSION => {}
        Some(version) => {
            return Err(StoreError::VersionMismatch(format!(
                "expected schema version {SCHEMA_VERSION}, found {version}"
            )));
        }
        None => {
            return Err(StoreError::Corrupted(
                "index_meta is missing schema_version".to_string(),
            ));
        }
    }
    match meta.get("splitter_version") {
        Some(version) if version == SPLITTER_VERSION => {}
        Some(version) => {
            return Err(StoreError::VersionMismatch(format!(
                "expected splitter version {SPLITTER_VERSION}, found {version}"
            )));
        }
        None => {
            return Err(StoreError::Corrupted(
                "index_meta is missing splitter_version".to_string(),
            ));
        }
    }
    if !meta.contains_key("project_root") {
        return Err(StoreError::Corrupted(
            "index_meta is missing project_root".to_string(),
        ));
    }
    Ok(())
}

fn insert_meta(tx: &Transaction<'_>, project_root: &str) -> Result<(), StoreError> {
    let mut stmt = tx
        .prepare("INSERT INTO index_meta (key, value) VALUES (?1, ?2)")
        .map_err(map_sqlite)?;
    stmt.execute(params!["schema_version", SCHEMA_VERSION])
        .map_err(map_sqlite)?;
    stmt.execute(params!["splitter_version", SPLITTER_VERSION])
        .map_err(map_sqlite)?;
    stmt.execute(params!["project_root", project_root])
        .map_err(map_sqlite)?;
    Ok(())
}

const REQUIRED_TABLES: [&str; 6] = [
    "index_meta",
    "files",
    "chunks",
    "chunk_bodies",
    "chunks_fts",
    "names_fts",
];

fn table_names(conn: &Connection) -> rusqlite::Result<BTreeSet<String>> {
    let mut stmt = conn.prepare("SELECT name FROM sqlite_master WHERE type = 'table'")?;
    let rows = stmt.query_map([], |row| row.get(0))?;
    rows.collect()
}

fn validate_loaded_index(
    tables: &BTreeSet<String>,
    meta: &BTreeMap<String, String>,
) -> Result<(), StoreError> {
    validate_meta(meta)?;
    for required in REQUIRED_TABLES {
        if !tables.contains(required) {
            return Err(StoreError::Corrupted(format!(
                "index is missing required table {required}"
            )));
        }
    }
    Ok(())
}

/// Strictly validates an existing index without creating or modifying anything.
///
/// Missing tables or metadata are corruption; schema or splitter version
/// mismatches are version mismatches.
pub(crate) fn validate_existing(conn: &Connection) -> Result<(), StoreError> {
    let tables = table_names(conn).map_err(map_sqlite)?;
    if !tables.contains("index_meta") {
        return Err(StoreError::Corrupted(
            "index is missing required table index_meta".to_string(),
        ));
    }
    validate_index_meta_columns(conn)?;
    let meta = read_meta(conn).map_err(map_metadata_error)?;
    validate_loaded_index(&tables, &meta)
}

/// Creates and initializes a fresh index, or validates an existing index
/// without modifying its metadata or schema. The check and inserts share one
/// `BEGIN IMMEDIATE` transaction so concurrent openers cannot race or leave
/// partial metadata behind.
pub(crate) fn initialize_or_validate(
    conn: &mut Connection,
    project_root: &str,
) -> Result<(), StoreError> {
    let tx = conn
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(map_sqlite)?;

    let tables = table_names(&tx).map_err(map_sqlite)?;
    let has_meta_table = tables.contains("index_meta");
    let has_other_index_tables = REQUIRED_TABLES
        .iter()
        .filter(|table| **table != "index_meta")
        .any(|table| tables.contains(*table));

    if has_meta_table {
        validate_index_meta_columns(&tx)?;
        let meta = read_meta(&tx).map_err(map_metadata_error)?;
        if !meta.is_empty() {
            validate_loaded_index(&tables, &meta)?;
            tx.commit().map_err(map_sqlite)?;
            return Ok(());
        }
        if has_other_index_tables {
            return Err(StoreError::Corrupted(
                "index_meta is empty but other index tables exist".to_string(),
            ));
        }
    } else if has_other_index_tables {
        return Err(StoreError::Corrupted(
            "index_meta table is missing while other index tables exist".to_string(),
        ));
    }

    tx.execute_batch(SCHEMA_SQL).map_err(map_sqlite)?;
    insert_meta(&tx, project_root)?;
    tx.commit().map_err(map_sqlite)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use rusqlite::ffi;

    fn sqlite_failure(code: i32) -> rusqlite::Error {
        rusqlite::Error::SqliteFailure(ffi::Error::new(code), Some("simulated".to_string()))
    }

    #[test]
    fn metadata_operational_errors_are_not_classified_as_corruption() {
        for code in [
            ffi::SQLITE_NOMEM,
            ffi::SQLITE_INTERRUPT,
            ffi::SQLITE_IOERR,
            ffi::SQLITE_ERROR,
        ] {
            let mapped = map_metadata_error(sqlite_failure(code));
            assert!(
                matches!(mapped, StoreError::Backend(_)),
                "code {code} must stay an operational backend error"
            );
        }
        assert!(matches!(
            map_metadata_error(sqlite_failure(ffi::SQLITE_BUSY)),
            StoreError::Busy
        ));
        assert!(matches!(
            map_metadata_error(sqlite_failure(ffi::SQLITE_FULL)),
            StoreError::Io(error) if error.kind() == std::io::ErrorKind::StorageFull
        ));
        assert!(matches!(
            map_metadata_error(sqlite_failure(ffi::SQLITE_CORRUPT)),
            StoreError::Corrupted(_)
        ));
    }

    #[test]
    fn metadata_type_conversion_errors_are_classified_as_corruption() {
        let wrong_type = rusqlite::Error::InvalidColumnType(
            1,
            "value".to_string(),
            rusqlite::types::Type::Integer,
        );
        assert!(matches!(
            map_metadata_error(wrong_type),
            StoreError::Corrupted(_)
        ));
    }
}
