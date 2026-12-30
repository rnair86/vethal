//! Mapping from SQLite errors to Vethal's storage error type.

use std::io;

use rusqlite::ErrorCode;
use vethal_core::store::StoreError;

pub(crate) fn map_sqlite(error: rusqlite::Error) -> StoreError {
    match error.sqlite_error_code() {
        Some(ErrorCode::DatabaseBusy | ErrorCode::DatabaseLocked) => StoreError::Busy,
        Some(ErrorCode::DatabaseCorrupt | ErrorCode::NotADatabase) => {
            StoreError::Corrupted(error.to_string())
        }
        Some(ErrorCode::DiskFull) => StoreError::Io(io::Error::new(
            io::ErrorKind::StorageFull,
            error.to_string(),
        )),
        _ => StoreError::Backend(error.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rusqlite::ffi;

    fn sqlite_failure(code: i32) -> rusqlite::Error {
        rusqlite::Error::SqliteFailure(ffi::Error::new(code), Some("simulated".to_string()))
    }

    #[test]
    fn busy_and_locked_map_to_busy() {
        for code in [ffi::SQLITE_BUSY, ffi::SQLITE_LOCKED] {
            assert!(
                matches!(map_sqlite(sqlite_failure(code)), StoreError::Busy),
                "code {code} must classify as Busy"
            );
        }
    }

    #[test]
    fn corrupt_and_not_a_database_map_to_corrupted() {
        for code in [ffi::SQLITE_CORRUPT, ffi::SQLITE_NOTADB] {
            assert!(
                matches!(map_sqlite(sqlite_failure(code)), StoreError::Corrupted(_)),
                "code {code} must classify as Corrupted"
            );
        }
    }

    #[test]
    fn disk_full_maps_to_io_storage_full() {
        let error = map_sqlite(sqlite_failure(ffi::SQLITE_FULL));
        match error {
            StoreError::Io(error) => assert_eq!(error.kind(), std::io::ErrorKind::StorageFull),
            other => panic!("expected storage-full I/O error, got {other:?}"),
        }
    }

    #[test]
    fn other_sqlite_failures_map_to_backend() {
        let error = map_sqlite(sqlite_failure(ffi::SQLITE_CONSTRAINT));
        assert!(matches!(error, StoreError::Backend(_)));
    }
}
