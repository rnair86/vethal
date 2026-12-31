//! Engine-agnostic storage contract for Vethal indexes.

use std::fmt;

use crate::domain::{FileRecord, NameSearchResult, Piece, PieceInfo, PieceInput, Scope};

/// Engine-agnostic storage interface for a Project's Index.
///
/// Implementations speak in domain types only and expose no SQL, transactions,
/// or row identifiers.
pub trait IndexStore: Send + Sync {
    /// Atomically replace all Pieces for one file.
    fn replace_file(&self, file: &FileRecord, pieces: &[PieceInput]) -> Result<(), StoreError>;

    /// Remove one file and all of its Pieces from the Index.
    fn remove_file(&self, path: &str) -> Result<(), StoreError>;

    /// Look up one indexed file by its project-relative path.
    fn file(&self, path: &str) -> Result<Option<FileRecord>, StoreError>;

    /// List every indexed file, ordered by project-relative path.
    fn all_files(&self) -> Result<Vec<FileRecord>, StoreError>;

    /// List metadata for every Piece in one file, without code bodies.
    ///
    /// Ordered by start line, with deterministic metadata tie-breakers.
    fn outline(&self, path: &str) -> Result<Vec<PieceInfo>, StoreError>;

    /// Exact full names, then exact short names, then partial names (ranked).
    ///
    /// Within each tier, matches are ordered by relative path and start line,
    /// with deterministic metadata tie-breakers.
    fn find_name(
        &self,
        name: &str,
        scope: &Scope,
        code_limit: usize,
        list_limit: usize,
    ) -> Result<NameSearchResult, StoreError>;

    /// Best lexical word matches first. Terms are plain words, never engine syntax.
    ///
    /// Tied matches are ordered by relative path and start line.
    fn search_words(
        &self,
        terms: &[String],
        scope: &Scope,
        limit: usize,
    ) -> Result<Vec<Piece>, StoreError>;
}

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
    use crate::domain::{
        FileRecord, MatchTier, NameSearchResult, Piece, PieceInfo, PieceInput, Scope,
    };
    use std::collections::HashMap;
    use std::io;
    use std::sync::{Arc, Mutex};

    #[derive(Default)]
    struct MemoryStore {
        state: Mutex<MemoryState>,
    }

    #[derive(Default)]
    struct MemoryState {
        files: HashMap<String, FileRecord>,
        pieces: HashMap<String, Vec<Piece>>,
    }

    impl MemoryStore {
        fn state(&self) -> std::sync::MutexGuard<'_, MemoryState> {
            self.state.lock().expect("memory store lock poisoned")
        }
    }

    impl IndexStore for MemoryStore {
        fn replace_file(&self, file: &FileRecord, pieces: &[PieceInput]) -> Result<(), StoreError> {
            let mut state = self.state();
            state.files.insert(file.rel_path.clone(), file.clone());
            let pieces = pieces
                .iter()
                .map(|piece| Piece {
                    info: piece.info.clone(),
                    code: piece.code.clone(),
                })
                .collect();
            state.pieces.insert(file.rel_path.clone(), pieces);
            Ok(())
        }

        fn remove_file(&self, path: &str) -> Result<(), StoreError> {
            let mut state = self.state();
            state.files.remove(path);
            state.pieces.remove(path);
            Ok(())
        }

        fn file(&self, path: &str) -> Result<Option<FileRecord>, StoreError> {
            Ok(self.state().files.get(path).cloned())
        }

        fn all_files(&self) -> Result<Vec<FileRecord>, StoreError> {
            let mut files: Vec<_> = self.state().files.values().cloned().collect();
            files.sort_by(|a, b| a.rel_path.cmp(&b.rel_path));
            Ok(files)
        }

        fn outline(&self, path: &str) -> Result<Vec<PieceInfo>, StoreError> {
            let state = self.state();
            let Some(pieces) = state.pieces.get(path) else {
                return Ok(Vec::new());
            };
            Ok(pieces.iter().map(|piece| piece.info.clone()).collect())
        }

        fn find_name(
            &self,
            _name: &str,
            _scope: &Scope,
            _code_limit: usize,
            _list_limit: usize,
        ) -> Result<NameSearchResult, StoreError> {
            Ok(NameSearchResult {
                tier: MatchTier::ExactFull,
                total_matches: 0,
                top_pieces: Vec::new(),
                overflow: Vec::new(),
                other_names: Vec::new(),
                other_names_more: 0,
            })
        }

        fn search_words(
            &self,
            _terms: &[String],
            _scope: &Scope,
            _limit: usize,
        ) -> Result<Vec<Piece>, StoreError> {
            Ok(Vec::new())
        }
    }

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

    #[test]
    fn index_store_is_object_safe_and_exercises_all_methods() {
        let store: Arc<dyn IndexStore> = Arc::new(MemoryStore::default());
        let scope = Scope::default();
        let piece_input = PieceInput {
            info: PieceInfo {
                rel_path: "src/policy.rs".into(),
                symbol_name: Some("PolicyEngine::evaluate".into()),
                symbol_tail: Some("evaluate".into()),
                trait_name: None,
                chunk_kind: "method".into(),
                start_line: 10,
                end_line: 14,
                def_line: Some(10),
                part: None,
                part_count: None,
                token_count: 18,
            },
            code: "fn evaluate(&self) {\n    self.allowed()\n}\n".into(),
            tokenized_code: "PolicyEngine evaluate fn evaluate self allowed".into(),
        };
        let file = FileRecord {
            rel_path: "src/policy.rs".into(),
            sha256: "a".repeat(64),
            size: 64,
            mtime_ns: 1_700_000_000_000_000_000,
            language: Some("Rust".into()),
            generated: false,
            indexed_at: 1_700_000_001,
        };

        store
            .replace_file(&file, std::slice::from_ref(&piece_input))
            .unwrap();
        assert_eq!(store.file("src/policy.rs").unwrap(), Some(file.clone()));
        assert_eq!(store.all_files().unwrap(), vec![file.clone()]);
        assert_eq!(
            store.outline("src/policy.rs").unwrap(),
            vec![piece_input.info.clone()]
        );

        let name_result = store.find_name("evaluate", &scope, 5, 5).unwrap();
        assert_eq!(name_result.tier, MatchTier::ExactFull);
        assert_eq!(name_result.total_matches, 0);

        let words = store
            .search_words(&["evaluate".to_string()], &scope, 10)
            .unwrap();
        assert!(words.is_empty());

        store.remove_file("src/policy.rs").unwrap();
        assert_eq!(store.file("src/policy.rs").unwrap(), None);
        assert!(store.outline("src/policy.rs").unwrap().is_empty());
        assert!(store.all_files().unwrap().is_empty());
    }
}
