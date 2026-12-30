//! SQLite-backed implementation of [`IndexStore`].

use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

use rusqlite::{
    Connection, OpenFlags, OptionalExtension, Transaction, TransactionBehavior, params,
};
use sha2::{Digest, Sha256};
use vethal_core::domain::{FileRecord, NameSearchResult, Piece, PieceInfo, PieceInput, Scope};
use vethal_core::store::{IndexStore, StoreError};

use crate::error::map_sqlite;
use crate::recovery::{self, OpenOutcome};
use crate::schema::{self, MIN_SQLITE_VERSION_NUMBER};

/// SQLite implementation of the engine-agnostic [`IndexStore`] contract.
///
/// Holds one dedicated writer connection behind a mutex and opens a fresh
/// read-only connection for each read operation so searches never wait on the
/// writer lock. SQLite's normal automatic WAL checkpoints bound the WAL; no
/// manual `wal_checkpoint` call is issued.
pub struct SqliteIndexStore {
    db_path: PathBuf,
    writer: Mutex<Connection>,
}

impl SqliteIndexStore {
    /// Opens the active index in `project_dir`, recovering into a new
    /// sequenced file when the active index is damaged or from another version.
    pub fn open_in_dir(
        project_dir: impl AsRef<Path>,
        project_root: &str,
        lock_path: impl AsRef<Path>,
    ) -> Result<OpenOutcome, StoreError> {
        ensure_sqlite_version()?;
        let project_dir = project_dir.as_ref();
        let lock_path = lock_path.as_ref();
        std::fs::create_dir_all(project_dir).map_err(StoreError::Io)?;

        if let recovery::ActiveIndex::Valid(store, path) =
            recovery::inspect_active_index(project_dir)?
        {
            return Ok(OpenOutcome::new(store, false, path));
        }

        recovery::recover_to_next_sequence(project_dir, project_root, lock_path)
    }

    /// Opens or creates an index at `db_path` for `project_root`.
    pub fn open(db_path: impl AsRef<Path>, project_root: &str) -> Result<Self, StoreError> {
        ensure_sqlite_version()?;

        let db_path = db_path.as_ref().to_path_buf();
        let mut connection = Connection::open_with_flags(
            &db_path,
            OpenFlags::default() | OpenFlags::SQLITE_OPEN_NOFOLLOW,
        )
        .map_err(map_sqlite)?;
        schema::configure_busy_timeout(&connection).map_err(map_sqlite)?;
        schema::initialize_or_validate(&mut connection, project_root)?;
        Self::from_writer_connection(db_path, connection)
    }

    pub(crate) fn open_existing_validated(db_path: &Path) -> Result<Self, StoreError> {
        ensure_sqlite_version()?;
        let connection = Connection::open_with_flags(
            db_path,
            OpenFlags::SQLITE_OPEN_READ_WRITE
                | OpenFlags::SQLITE_OPEN_NO_MUTEX
                | OpenFlags::SQLITE_OPEN_NOFOLLOW,
        )
        .map_err(map_sqlite)?;
        schema::configure_busy_timeout(&connection).map_err(map_sqlite)?;
        recovery::validate_connection(&connection)?;
        Self::from_writer_connection(db_path.to_path_buf(), connection)
    }

    pub(crate) fn open_new_connection(db_path: &Path) -> Result<Connection, StoreError> {
        ensure_sqlite_version()?;
        let connection = Connection::open_with_flags(
            db_path,
            OpenFlags::SQLITE_OPEN_READ_WRITE
                | OpenFlags::SQLITE_OPEN_NO_MUTEX
                | OpenFlags::SQLITE_OPEN_NOFOLLOW,
        )
        .map_err(map_sqlite)?;
        schema::configure_busy_timeout(&connection).map_err(map_sqlite)?;
        Ok(connection)
    }

    pub(crate) fn initialize_new(
        db_path: &Path,
        project_root: &str,
        connection: Connection,
    ) -> Result<Self, StoreError> {
        let mut connection = connection;
        schema::initialize_or_validate(&mut connection, project_root)?;
        Self::from_writer_connection(db_path.to_path_buf(), connection)
    }

    fn from_writer_connection(
        db_path: PathBuf,
        connection: Connection,
    ) -> Result<Self, StoreError> {
        schema::configure_writer_pragmas(&connection).map_err(map_sqlite)?;
        Ok(Self {
            db_path,
            writer: Mutex::new(connection),
        })
    }

    fn lock_writer(&self) -> Result<MutexGuard<'_, Connection>, StoreError> {
        self.writer
            .lock()
            .map_err(|_| StoreError::Backend("writer connection lock poisoned".to_string()))
    }

    pub(crate) fn open_reader(&self) -> Result<Connection, StoreError> {
        let connection = Connection::open_with_flags(
            &self.db_path,
            OpenFlags::SQLITE_OPEN_READ_ONLY
                | OpenFlags::SQLITE_OPEN_NO_MUTEX
                | OpenFlags::SQLITE_OPEN_NOFOLLOW,
        )
        .map_err(map_sqlite)?;
        schema::configure_busy_timeout(&connection).map_err(map_sqlite)?;
        Ok(connection)
    }
}

fn ensure_sqlite_version() -> Result<(), StoreError> {
    if rusqlite::version_number() < MIN_SQLITE_VERSION_NUMBER {
        return Err(StoreError::VersionMismatch(format!(
            "SQLite 3.54 or newer is required (runtime reports {})",
            rusqlite::version()
        )));
    }
    Ok(())
}

fn hash_field(hasher: &mut Sha256, bytes: &[u8]) {
    hasher.update((bytes.len() as u64).to_le_bytes());
    hasher.update(bytes);
}

fn piece_fingerprint(piece: &PieceInput) -> [u8; 32] {
    let mut hasher = Sha256::new();
    match &piece.info.symbol_name {
        Some(name) => hash_field(&mut hasher, name.as_bytes()),
        // A missing name is encoded as a length that no real field can have,
        // so it differs from Some("") (length 0).
        None => hasher.update(u64::MAX.to_le_bytes()),
    }
    hash_field(&mut hasher, piece.code.as_bytes());
    hash_field(&mut hasher, piece.tokenized_code.as_bytes());
    hasher.finalize().into()
}

struct PreparedPiece<'a> {
    piece: &'a PieceInput,
    fingerprint: [u8; 32],
}

struct StoredPiece {
    chunk_id: i64,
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
    fingerprint: Vec<u8>,
}

impl StoredPiece {
    fn metadata_matches(&self, info: &PieceInfo) -> bool {
        self.symbol_name == info.symbol_name
            && self.symbol_tail == info.symbol_tail
            && self.trait_name == info.trait_name
            && self.chunk_kind == info.chunk_kind
            && self.start_line == info.start_line
            && self.end_line == info.end_line
            && self.def_line == info.def_line
            && self.part == info.part
            && self.part_count == info.part_count
            && self.token_count == info.token_count
    }
}

fn upsert_file(tx: &Transaction<'_>, file: &FileRecord) -> Result<i64, StoreError> {
    let size = i64::try_from(file.size).map_err(|_| {
        StoreError::InvalidInput(format!(
            "file size {} does not fit SQLite INTEGER",
            file.size
        ))
    })?;

    tx.query_row(
        "INSERT INTO files (
            rel_path, sha256, size, mtime_ns, language, generated, indexed_at
         ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
         ON CONFLICT(rel_path) DO UPDATE SET
            sha256 = excluded.sha256,
            size = excluded.size,
            mtime_ns = excluded.mtime_ns,
            language = excluded.language,
            generated = excluded.generated,
            indexed_at = excluded.indexed_at
         RETURNING file_id",
        params![
            file.rel_path.as_str(),
            file.sha256.as_str(),
            size,
            file.mtime_ns,
            file.language.as_deref(),
            file.generated,
            file.indexed_at,
        ],
        |row| row.get(0),
    )
    .map_err(map_sqlite)
}

fn load_stored_pieces(tx: &Transaction<'_>, file_id: i64) -> Result<Vec<StoredPiece>, StoreError> {
    let mut stmt = tx
        .prepare(
            "SELECT chunk_id, symbol_name, symbol_tail, trait_name, chunk_kind,
                    start_line, end_line, def_line, part, part_count, token_count,
                    fingerprint
             FROM chunks
             WHERE file_id = ?1
             ORDER BY start_line, chunk_id",
        )
        .map_err(map_sqlite)?;
    let rows = stmt
        .query_map(params![file_id], |row| {
            Ok(StoredPiece {
                chunk_id: row.get(0)?,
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
                fingerprint: row.get(11)?,
            })
        })
        .map_err(map_sqlite)?;
    let stored: Vec<StoredPiece> = rows.collect::<Result<Vec<_>, _>>().map_err(map_sqlite)?;
    if let Some(piece) = stored.iter().find(|piece| piece.fingerprint.len() != 32) {
        return Err(StoreError::Corrupted(format!(
            "invalid fingerprint length {} for stored piece {}",
            piece.fingerprint.len(),
            piece.chunk_id
        )));
    }
    Ok(stored)
}

/// Decides which stored pieces can be kept for the new file contents.
///
/// `stored` is ordered by `start_line, chunk_id`; `new_fingerprints` is ordered
/// by `start_line` with ties kept in input order. Returns one entry per new
/// piece: `Some(index)` of the stored piece to reuse, or `None` when the piece
/// is new or changed.
fn match_changed_pieces(
    stored: &[StoredPiece],
    new_fingerprints: &[[u8; 32]],
) -> Vec<Option<usize>> {
    // Bucket stored pieces by fingerprint in start_line order, then consume
    // one matching old index per new piece.
    let mut available: HashMap<Vec<u8>, VecDeque<usize>> = HashMap::new();
    for (index, piece) in stored.iter().enumerate() {
        available
            .entry(piece.fingerprint.clone())
            .or_default()
            .push_back(index);
    }
    new_fingerprints
        .iter()
        .map(|fingerprint| {
            available
                .get_mut(fingerprint.as_slice())
                .and_then(|bucket| bucket.pop_front())
        })
        .collect()
}

fn update_piece_metadata(
    tx: &Transaction<'_>,
    chunk_id: i64,
    info: &PieceInfo,
) -> Result<(), StoreError> {
    tx.execute(
        "UPDATE chunks
         SET symbol_name = ?2, symbol_tail = ?3, trait_name = ?4, chunk_kind = ?5,
             start_line = ?6, end_line = ?7, def_line = ?8, part = ?9,
             part_count = ?10, token_count = ?11
         WHERE chunk_id = ?1",
        params![
            chunk_id,
            info.symbol_name.as_deref(),
            info.symbol_tail.as_deref(),
            info.trait_name.as_deref(),
            info.chunk_kind.as_str(),
            info.start_line,
            info.end_line,
            info.def_line,
            info.part,
            info.part_count,
            info.token_count,
        ],
    )
    .map_err(map_sqlite)?;
    Ok(())
}

fn delete_piece_rows(tx: &Transaction<'_>, chunk_id: i64) -> Result<(), StoreError> {
    // FTS5 ignores ON DELETE CASCADE, so remove its rows explicitly before
    // deleting the chunk row (which cascades to chunk_bodies).
    tx.execute("DELETE FROM chunks_fts WHERE rowid = ?1", params![chunk_id])
        .map_err(map_sqlite)?;
    tx.execute("DELETE FROM names_fts WHERE rowid = ?1", params![chunk_id])
        .map_err(map_sqlite)?;
    tx.execute("DELETE FROM chunks WHERE chunk_id = ?1", params![chunk_id])
        .map_err(map_sqlite)?;
    Ok(())
}

fn insert_piece(
    tx: &Transaction<'_>,
    file_id: i64,
    rel_path: &str,
    prepared: &PreparedPiece<'_>,
) -> Result<(), StoreError> {
    let piece = prepared.piece;
    let info = &piece.info;
    let chunk_id: i64 = tx
        .query_row(
            "INSERT INTO chunks (
                file_id, symbol_name, symbol_tail, trait_name, chunk_kind,
                start_line, end_line, def_line, part, part_count, token_count,
                fingerprint
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)
             RETURNING chunk_id",
            params![
                file_id,
                info.symbol_name.as_deref(),
                info.symbol_tail.as_deref(),
                info.trait_name.as_deref(),
                info.chunk_kind.as_str(),
                info.start_line,
                info.end_line,
                info.def_line,
                info.part,
                info.part_count,
                info.token_count,
                &prepared.fingerprint[..],
            ],
            |row| row.get(0),
        )
        .map_err(map_sqlite)?;

    tx.execute(
        "INSERT INTO chunk_bodies (chunk_id, code) VALUES (?1, ?2)",
        params![chunk_id, piece.code.as_str()],
    )
    .map_err(map_sqlite)?;

    tx.execute(
        "INSERT INTO chunks_fts (rowid, rel_path, symbol_name, tokenized_code)
         VALUES (?1, ?2, ?3, ?4)",
        params![
            chunk_id,
            rel_path,
            info.symbol_name.as_deref(),
            piece.tokenized_code.as_str(),
        ],
    )
    .map_err(map_sqlite)?;

    if let Some(symbol_name) = &info.symbol_name {
        tx.execute(
            "INSERT INTO names_fts (rowid, symbol_name) VALUES (?1, ?2)",
            params![chunk_id, symbol_name.as_str()],
        )
        .map_err(map_sqlite)?;
    }
    Ok(())
}

fn map_file_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<FileRecord> {
    let size: i64 = row.get(2)?;
    let size =
        u64::try_from(size).map_err(|_| rusqlite::Error::IntegralValueOutOfRange(2, size))?;
    Ok(FileRecord {
        rel_path: row.get(0)?,
        sha256: row.get(1)?,
        size,
        mtime_ns: row.get(3)?,
        language: row.get(4)?,
        generated: row.get(5)?,
        indexed_at: row.get(6)?,
    })
}

impl IndexStore for SqliteIndexStore {
    fn replace_file(&self, file: &FileRecord, pieces: &[PieceInput]) -> Result<(), StoreError> {
        let prepared: Vec<PreparedPiece<'_>> = pieces
            .iter()
            .map(|piece| PreparedPiece {
                piece,
                fingerprint: piece_fingerprint(piece),
            })
            .collect();

        let mut guard = self.lock_writer()?;
        let tx = guard
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(map_sqlite)?;

        let file_id = upsert_file(&tx, file)?;
        let stored = load_stored_pieces(&tx, file_id)?;

        let mut new_order: Vec<usize> = (0..prepared.len()).collect();
        new_order.sort_by_key(|&index| (prepared[index].piece.info.start_line, index));
        let ordered_fingerprints: Vec<[u8; 32]> = new_order
            .iter()
            .map(|&index| prepared[index].fingerprint)
            .collect();

        let ordered_matches = if stored.is_empty() {
            vec![None; prepared.len()]
        } else {
            match_changed_pieces(&stored, &ordered_fingerprints)
        };
        let mut matches = vec![None; prepared.len()];
        for (ordered_position, &original_index) in new_order.iter().enumerate() {
            matches[original_index] = ordered_matches[ordered_position];
        }

        let mut reused = vec![false; stored.len()];
        for (piece_index, prepared_piece) in prepared.iter().enumerate() {
            if let Some(stored_index) = matches[piece_index] {
                reused[stored_index] = true;
                let old = &stored[stored_index];
                if !old.metadata_matches(&prepared_piece.piece.info) {
                    update_piece_metadata(&tx, old.chunk_id, &prepared_piece.piece.info)?;
                }
            }
        }

        for (stored_index, old) in stored.iter().enumerate() {
            if !reused[stored_index] {
                delete_piece_rows(&tx, old.chunk_id)?;
            }
        }

        for (piece_index, prepared_piece) in prepared.iter().enumerate() {
            if matches[piece_index].is_none() {
                insert_piece(&tx, file_id, &file.rel_path, prepared_piece)?;
            }
        }

        tx.commit().map_err(map_sqlite)?;
        Ok(())
    }

    fn remove_file(&self, path: &str) -> Result<(), StoreError> {
        let mut guard = self.lock_writer()?;
        let tx = guard
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(map_sqlite)?;

        let file_id: Option<i64> = tx
            .query_row(
                "SELECT file_id FROM files WHERE rel_path = ?1",
                params![path],
                |row| row.get(0),
            )
            .optional()
            .map_err(map_sqlite)?;

        if let Some(file_id) = file_id {
            tx.execute(
                "DELETE FROM chunks_fts
                 WHERE rowid IN (SELECT chunk_id FROM chunks WHERE file_id = ?1)",
                params![file_id],
            )
            .map_err(map_sqlite)?;
            tx.execute(
                "DELETE FROM names_fts
                 WHERE rowid IN (SELECT chunk_id FROM chunks WHERE file_id = ?1)",
                params![file_id],
            )
            .map_err(map_sqlite)?;
            tx.execute("DELETE FROM files WHERE file_id = ?1", params![file_id])
                .map_err(map_sqlite)?;
        }

        tx.commit().map_err(map_sqlite)?;
        Ok(())
    }

    fn file(&self, path: &str) -> Result<Option<FileRecord>, StoreError> {
        let connection = self.open_reader()?;
        connection
            .query_row(
                "SELECT rel_path, sha256, size, mtime_ns, language, generated, indexed_at
                 FROM files WHERE rel_path = ?1",
                params![path],
                map_file_row,
            )
            .optional()
            .map_err(map_sqlite)
    }

    fn all_files(&self) -> Result<Vec<FileRecord>, StoreError> {
        let connection = self.open_reader()?;
        let mut stmt = connection
            .prepare(
                "SELECT rel_path, sha256, size, mtime_ns, language, generated, indexed_at
                 FROM files ORDER BY rel_path",
            )
            .map_err(map_sqlite)?;
        let rows = stmt.query_map([], map_file_row).map_err(map_sqlite)?;
        rows.collect::<Result<Vec<_>, _>>().map_err(map_sqlite)
    }

    fn outline(&self, path: &str) -> Result<Vec<PieceInfo>, StoreError> {
        let connection = self.open_reader()?;
        let mut stmt = connection
            .prepare(
                "SELECT f.rel_path, c.symbol_name, c.symbol_tail, c.trait_name,
                        c.chunk_kind, c.start_line, c.end_line, c.def_line,
                        c.part, c.part_count, c.token_count
                 FROM chunks c
                 JOIN files f ON f.file_id = c.file_id
                 WHERE f.rel_path = ?1
                 ORDER BY c.start_line, c.end_line,
                          c.symbol_name, c.symbol_tail, c.trait_name, c.chunk_kind,
                          c.def_line, c.part, c.part_count, c.token_count",
            )
            .map_err(map_sqlite)?;
        let rows = stmt
            .query_map(params![path], |row| {
                Ok(PieceInfo {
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
                })
            })
            .map_err(map_sqlite)?;
        rows.collect::<Result<Vec<_>, _>>().map_err(map_sqlite)
    }

    fn find_name(
        &self,
        name: &str,
        scope: &Scope,
        code_limit: usize,
        list_limit: usize,
    ) -> Result<NameSearchResult, StoreError> {
        crate::search::find_name(self, name, scope, code_limit, list_limit)
    }

    fn search_words(
        &self,
        terms: &[String],
        scope: &Scope,
        limit: usize,
    ) -> Result<Vec<Piece>, StoreError> {
        crate::search::search_words(self, terms, scope, limit)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::TestDir;

    fn file_record(rel_path: &str, marker: &str) -> FileRecord {
        FileRecord {
            rel_path: rel_path.to_string(),
            sha256: format!("sha256-{marker}"),
            size: marker.len() as u64,
            mtime_ns: 1_700_000_000_000_000_000,
            language: Some("Rust".to_string()),
            generated: false,
            indexed_at: 100,
        }
    }

    fn piece(rel_path: &str, symbol_name: &str, code: &str, tokenized_code: &str) -> PieceInput {
        PieceInput {
            info: PieceInfo {
                rel_path: rel_path.to_string(),
                symbol_name: Some(symbol_name.to_string()),
                symbol_tail: Some(symbol_name.to_string()),
                trait_name: None,
                chunk_kind: "function".to_string(),
                start_line: 1,
                end_line: 2,
                def_line: Some(1),
                part: None,
                part_count: None,
                token_count: (code.len() as f64 / 3.5).ceil() as u32,
            },
            code: code.to_string(),
            tokenized_code: tokenized_code.to_string(),
        }
    }

    #[test]
    fn replace_file_disk_full_rolls_back_and_reports_storage_full() {
        let dir = TestDir::new("vethal-sqlite-store-unit", "disk-full");
        let db_path = dir.path().join("index-v1.db");
        let store = SqliteIndexStore::open(&db_path, "/project/vethal").expect("open store");

        let base_file = file_record("src/base.rs", "base");
        let base_piece = piece("src/base.rs", "base", "fn base() {}\n", "base fn");
        store
            .replace_file(&base_file, std::slice::from_ref(&base_piece))
            .expect("insert baseline file");

        {
            let guard = store.lock_writer().expect("writer lock");
            let page_count: i64 = guard
                .query_row("PRAGMA page_count", [], |row| row.get(0))
                .expect("read page count");
            let max_pages: i64 = guard
                .query_row(
                    &format!("PRAGMA max_page_count = {page_count}"),
                    [],
                    |row| row.get(0),
                )
                .expect("limit page count");
            assert!(max_pages >= page_count);
        }

        let big_file = file_record("src/big.rs", "big");
        let big_code = "x".repeat(256 * 1024);
        let big_piece = piece("src/big.rs", "big", &big_code, "big fn");
        let result = store.replace_file(&big_file, std::slice::from_ref(&big_piece));

        let error = match result {
            Err(error) => error,
            Ok(()) => panic!("expected disk-full failure"),
        };
        assert!(
            matches!(&error, StoreError::Io(io_error) if io_error.kind() == std::io::ErrorKind::StorageFull),
            "unexpected error: {error:?}"
        );

        assert_eq!(
            store.file("src/base.rs").expect("read base file"),
            Some(base_file)
        );
        assert_eq!(
            store.outline("src/base.rs").expect("read base outline"),
            vec![base_piece.info]
        );
        assert_eq!(store.file("src/big.rs").expect("read big file"), None);
        assert!(
            store
                .search_words(&["big".to_string()], &Scope::default(), 5)
                .expect("search big")
                .is_empty(),
            "failed disk-full write must roll back search rows"
        );
    }
}
