//! SQLite schema constants, pragma setup, and idempotent DDL creation.

use std::time::Duration;

use rusqlite::{Connection, params};

/// Current index schema version stored in `index_meta`.
pub const SCHEMA_VERSION: &str = "1";

/// Current splitting/normalization/search-word rules version stored in `index_meta`.
pub const SPLITTER_VERSION: &str = "1";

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

/// Applies the writer connection pragmas required by the index.
pub(crate) fn configure_writer(conn: &Connection) -> rusqlite::Result<()> {
    conn.busy_timeout(Duration::from_millis(5_000))?;
    conn.pragma_update(None, "journal_mode", "WAL")?;
    conn.pragma_update(None, "synchronous", "NORMAL")?;
    conn.pragma_update(None, "foreign_keys", "ON")?;
    Ok(())
}

/// Creates the schema idempotently.
pub(crate) fn create_schema(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch(SCHEMA_SQL)
}

/// Stores the schema, splitter, and project metadata keys.
pub(crate) fn write_meta(conn: &Connection, project_root: &str) -> rusqlite::Result<()> {
    let mut stmt = conn.prepare(
        "INSERT INTO index_meta (key, value) VALUES (?1, ?2)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
    )?;
    stmt.execute(params!["schema_version", SCHEMA_VERSION])?;
    stmt.execute(params!["splitter_version", SPLITTER_VERSION])?;
    stmt.execute(params!["project_root", project_root])?;
    Ok(())
}
