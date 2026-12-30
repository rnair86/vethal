//! Mapping from SQLite errors to Vethal's storage error type.

use rusqlite::ErrorCode;
use vethal_core::store::StoreError;

pub(crate) fn map_sqlite(error: rusqlite::Error) -> StoreError {
    match error {
        rusqlite::Error::SqliteFailure(failure, _)
            if matches!(
                failure.code,
                ErrorCode::DatabaseBusy | ErrorCode::DatabaseLocked
            ) =>
        {
            StoreError::Busy
        }
        other => StoreError::Backend(other.to_string()),
    }
}
