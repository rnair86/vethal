//! Engine-agnostic storage contract for Vethal indexes.

use std::fmt;

/// Errors returned by an [`IndexStore`] implementation.
#[derive(Debug)]
pub enum StoreError {
    /// Wraps an underlying I/O failure.
    Io(std::io::Error),
    /// The stored index is damaged or unreadable.
    Corrupted(String),
    /// The stored index uses an incompatible version.
    VersionMismatch(String),
    /// The index is locked or busy.
    Busy,
    /// The caller supplied an invalid value.
    InvalidInput(String),
    /// The storage backend reported an error.
    Backend(String),
}

impl fmt::Display for StoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(error) => write!(f, "I/O error: {error}"),
            Self::Corrupted(detail) => write!(f, "index corrupted: {detail}"),
            Self::VersionMismatch(detail) => write!(f, "index version mismatch: {detail}"),
            Self::Busy => f.write_str("index is busy"),
            Self::InvalidInput(detail) => write!(f, "invalid input: {detail}"),
            Self::Backend(detail) => write!(f, "storage backend error: {detail}"),
        }
    }
}

impl std::error::Error for StoreError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(error) => Some(error),
            _ => None,
        }
    }
}

impl From<std::io::Error> for StoreError {
    fn from(error: std::io::Error) -> Self {
        Self::Io(error)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io;

    #[test]
    fn store_error_display_formats_each_variant() {
        let cases = [
            (
                StoreError::Io(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    "access denied",
                )),
                "I/O error: access denied",
            ),
            (
                StoreError::Corrupted("checksum mismatch".into()),
                "index corrupted: checksum mismatch",
            ),
            (
                StoreError::VersionMismatch("expected schema 1, found 2".into()),
                "index version mismatch: expected schema 1, found 2",
            ),
            (StoreError::Busy, "index is busy"),
            (
                StoreError::InvalidInput("unknown language".into()),
                "invalid input: unknown language",
            ),
            (
                StoreError::Backend("disk full".into()),
                "storage backend error: disk full",
            ),
        ];

        for (error, expected) in cases {
            assert_eq!(error.to_string(), expected);
        }
    }
}
