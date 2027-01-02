//! File outline orchestration with on-demand skip inspection.

use std::io;

use crate::domain::PieceInfo;
use crate::freshness::{FileFreshness, FreshnessChecker};
use crate::skip::SkipReason;
use crate::store::{IndexStore, StoreError};

/// Seam for checking whether an unindexed relative path exists on disk and why it was skipped.
pub trait SkipInspector: Send + Sync {
    /// Classifies one project-relative path that has no record in the index.
    fn inspect_unindexed(&self, rel_path: &str) -> Result<UnindexedState, io::Error>;
}

/// Result of inspecting one unindexed project-relative path.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnindexedState {
    /// The file exists but matched a Skip Rule.
    Skipped(SkipReason),
    /// The file does not exist on disk.
    NotFound,
    /// The file exists on disk but has not been indexed yet.
    NotYetIndexed,
}

/// Outcome of a `file_outline` request for one project-relative path.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OutlineResult {
    /// The file is indexed; metadata-only pieces are returned.
    Indexed {
        pieces: Vec<PieceInfo>,
        stale: bool,
        worktree_modified: bool,
    },
    /// The file exists on disk but was excluded by a Skip Rule.
    Skipped { reason: SkipReason },
    /// The file has no indexed outline.
    NotIndexed { exists_on_disk: bool },
}

/// Executes a `file_outline` lookup, applying freshness and on-demand skip inspection.
pub fn execute_file_outline(
    store: &dyn IndexStore,
    freshness: &dyn FreshnessChecker,
    skip_inspector: &dyn SkipInspector,
    rel_path: &str,
) -> Result<OutlineResult, StoreError> {
    let Some(file_record) = store.file(rel_path)? else {
        return Ok(
            match skip_inspector
                .inspect_unindexed(rel_path)
                .map_err(StoreError::Io)?
            {
                UnindexedState::Skipped(reason) => OutlineResult::Skipped { reason },
                UnindexedState::NotFound => OutlineResult::NotIndexed {
                    exists_on_disk: false,
                },
                UnindexedState::NotYetIndexed => OutlineResult::NotIndexed {
                    exists_on_disk: true,
                },
            },
        );
    };

    match freshness.check(rel_path, &file_record) {
        FileFreshness::Deleted => Ok(OutlineResult::NotIndexed {
            exists_on_disk: false,
        }),
        FileFreshness::Stale => Ok(OutlineResult::Indexed {
            pieces: store.outline(rel_path)?,
            stale: true,
            worktree_modified: false,
        }),
        FileFreshness::WorktreeModified => Ok(OutlineResult::Indexed {
            pieces: store.outline(rel_path)?,
            stale: false,
            worktree_modified: true,
        }),
        FileFreshness::Fresh => Ok(OutlineResult::Indexed {
            pieces: store.outline(rel_path)?,
            stale: false,
            worktree_modified: false,
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::{FileRecord, MatchTier, NameSearchResult, PieceInfo, Scope};
    use crate::freshness::{FileFreshness, FreshnessChecker};
    use crate::skip::SkipReason;
    use crate::store::{IndexStore, StoreError};
    use std::io;
    use std::sync::Mutex;

    fn sample_file(rel_path: &str) -> FileRecord {
        FileRecord {
            rel_path: rel_path.into(),
            sha256: "a".repeat(64),
            size: 64,
            mtime_ns: 1_700_000_000_000_000_000,
            language: Some("Rust".into()),
            generated: false,
            indexed_at: 1_700_000_001,
        }
    }

    fn sample_piece(rel_path: &str, symbol: &str) -> PieceInfo {
        PieceInfo {
            rel_path: rel_path.into(),
            symbol_name: Some(symbol.into()),
            symbol_tail: Some(symbol.rsplit("::").next().unwrap_or(symbol).into()),
            trait_name: None,
            chunk_kind: "function".into(),
            start_line: 1,
            end_line: 4,
            def_line: Some(1),
            part: None,
            part_count: None,
            token_count: 12,
        }
    }

    #[derive(Default)]
    struct OutlineStore {
        file: Option<FileRecord>,
        pieces: Vec<PieceInfo>,
        fail_file: bool,
        fail_outline: bool,
        outline_calls: Mutex<Vec<String>>,
    }

    impl IndexStore for OutlineStore {
        fn replace_file(
            &self,
            _file: &FileRecord,
            _pieces: &[crate::domain::PieceInput],
        ) -> Result<(), StoreError> {
            Ok(())
        }

        fn remove_file(&self, _path: &str) -> Result<(), StoreError> {
            Ok(())
        }

        fn file(&self, path: &str) -> Result<Option<FileRecord>, StoreError> {
            if self.fail_file {
                return Err(StoreError::Backend("file lookup failed".into()));
            }
            Ok(self.file.clone().filter(|record| record.rel_path == path))
        }

        fn all_files(&self) -> Result<Vec<FileRecord>, StoreError> {
            Ok(self.file.iter().cloned().collect())
        }

        fn outline(&self, path: &str) -> Result<Vec<PieceInfo>, StoreError> {
            self.outline_calls.lock().unwrap().push(path.to_string());
            if self.fail_outline {
                return Err(StoreError::Corrupted("outline failed".into()));
            }
            Ok(self.pieces.clone())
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
        ) -> Result<Vec<crate::domain::Piece>, StoreError> {
            Ok(Vec::new())
        }
    }

    struct FakeFreshness {
        state: FileFreshness,
        calls: Mutex<Vec<(String, FileRecord)>>,
    }

    impl FakeFreshness {
        fn new(state: FileFreshness) -> Self {
            Self {
                state,
                calls: Mutex::new(Vec::new()),
            }
        }
    }

    impl FreshnessChecker for FakeFreshness {
        fn check(&self, rel_path: &str, indexed: &FileRecord) -> FileFreshness {
            self.calls
                .lock()
                .unwrap()
                .push((rel_path.to_string(), indexed.clone()));
            self.state
        }
    }

    enum InspectorReply {
        State(UnindexedState),
        Io(io::ErrorKind),
    }

    struct FakeSkipInspector {
        reply: InspectorReply,
        calls: Mutex<Vec<String>>,
    }

    impl FakeSkipInspector {
        fn state(state: UnindexedState) -> Self {
            Self {
                reply: InspectorReply::State(state),
                calls: Mutex::new(Vec::new()),
            }
        }

        fn io(kind: io::ErrorKind) -> Self {
            Self {
                reply: InspectorReply::Io(kind),
                calls: Mutex::new(Vec::new()),
            }
        }
    }

    impl SkipInspector for FakeSkipInspector {
        fn inspect_unindexed(&self, rel_path: &str) -> Result<UnindexedState, io::Error> {
            self.calls.lock().unwrap().push(rel_path.to_string());
            match self.reply {
                InspectorReply::State(state) => Ok(state),
                InspectorReply::Io(kind) => Err(io::Error::new(kind, "inspect failed")),
            }
        }
    }

    #[test]
    fn indexed_fresh_file_returns_outline_without_skip_inspection() {
        let store = OutlineStore {
            file: Some(sample_file("src/policy.rs")),
            pieces: vec![sample_piece("src/policy.rs", "PolicyEngine::evaluate")],
            ..Default::default()
        };
        let freshness = FakeFreshness::new(FileFreshness::Fresh);
        let inspector = FakeSkipInspector::state(UnindexedState::NotFound);

        let result = execute_file_outline(&store, &freshness, &inspector, "src/policy.rs").unwrap();

        assert_eq!(
            result,
            OutlineResult::Indexed {
                pieces: vec![sample_piece("src/policy.rs", "PolicyEngine::evaluate")],
                stale: false,
                worktree_modified: false,
            }
        );
        assert_eq!(
            freshness.calls.lock().unwrap().as_slice(),
            &[("src/policy.rs".to_string(), sample_file("src/policy.rs"))]
        );
        assert_eq!(
            store.outline_calls.lock().unwrap().as_slice(),
            ["src/policy.rs"]
        );
        assert!(inspector.calls.lock().unwrap().is_empty());
    }

    #[test]
    fn indexed_stale_file_returns_metadata_marked_stale() {
        let store = OutlineStore {
            file: Some(sample_file("src/policy.rs")),
            pieces: vec![sample_piece("src/policy.rs", "PolicyEngine::evaluate")],
            ..Default::default()
        };
        let freshness = FakeFreshness::new(FileFreshness::Stale);
        let inspector = FakeSkipInspector::state(UnindexedState::NotFound);

        let result = execute_file_outline(&store, &freshness, &inspector, "src/policy.rs").unwrap();

        assert_eq!(
            result,
            OutlineResult::Indexed {
                pieces: vec![sample_piece("src/policy.rs", "PolicyEngine::evaluate")],
                stale: true,
                worktree_modified: false,
            }
        );
        assert!(inspector.calls.lock().unwrap().is_empty());
    }

    #[test]
    fn indexed_worktree_modified_file_returns_flag() {
        let store = OutlineStore {
            file: Some(sample_file("src/policy.rs")),
            pieces: vec![sample_piece("src/policy.rs", "PolicyEngine::evaluate")],
            ..Default::default()
        };
        let freshness = FakeFreshness::new(FileFreshness::WorktreeModified);
        let inspector = FakeSkipInspector::state(UnindexedState::NotFound);

        let result = execute_file_outline(&store, &freshness, &inspector, "src/policy.rs").unwrap();

        assert_eq!(
            result,
            OutlineResult::Indexed {
                pieces: vec![sample_piece("src/policy.rs", "PolicyEngine::evaluate")],
                stale: false,
                worktree_modified: true,
            }
        );
    }

    #[test]
    fn indexed_deleted_file_returns_not_indexed_without_loading_outline() {
        let store = OutlineStore {
            file: Some(sample_file("src/policy.rs")),
            pieces: vec![sample_piece("src/policy.rs", "PolicyEngine::evaluate")],
            ..Default::default()
        };
        let freshness = FakeFreshness::new(FileFreshness::Deleted);
        let inspector = FakeSkipInspector::state(UnindexedState::NotFound);

        let result = execute_file_outline(&store, &freshness, &inspector, "src/policy.rs").unwrap();

        assert_eq!(
            result,
            OutlineResult::NotIndexed {
                exists_on_disk: false
            }
        );
        assert!(store.outline_calls.lock().unwrap().is_empty());
        assert!(inspector.calls.lock().unwrap().is_empty());
    }

    #[test]
    fn unindexed_secret_file_reports_skip_reason() {
        let store = OutlineStore::default();
        let freshness = FakeFreshness::new(FileFreshness::Fresh);
        let inspector = FakeSkipInspector::state(UnindexedState::Skipped(SkipReason::Secret));

        let result = execute_file_outline(&store, &freshness, &inspector, ".env").unwrap();

        assert_eq!(
            result,
            OutlineResult::Skipped {
                reason: SkipReason::Secret
            }
        );
        assert_eq!(inspector.calls.lock().unwrap().as_slice(), [".env"]);
        assert!(freshness.calls.lock().unwrap().is_empty());
        assert!(store.outline_calls.lock().unwrap().is_empty());
    }

    #[test]
    fn unindexed_not_found_and_not_yet_indexed_map_to_existence_flag() {
        let store = OutlineStore::default();
        let freshness = FakeFreshness::new(FileFreshness::Fresh);

        let missing = FakeSkipInspector::state(UnindexedState::NotFound);
        assert_eq!(
            execute_file_outline(&store, &freshness, &missing, "missing.rs").unwrap(),
            OutlineResult::NotIndexed {
                exists_on_disk: false
            }
        );

        let pending = FakeSkipInspector::state(UnindexedState::NotYetIndexed);
        assert_eq!(
            execute_file_outline(&store, &freshness, &pending, "pending.rs").unwrap(),
            OutlineResult::NotIndexed {
                exists_on_disk: true
            }
        );
    }

    #[test]
    fn store_and_inspector_errors_propagate() {
        let store = OutlineStore {
            file: Some(sample_file("src/policy.rs")),
            fail_file: true,
            ..Default::default()
        };
        let freshness = FakeFreshness::new(FileFreshness::Fresh);
        let inspector = FakeSkipInspector::state(UnindexedState::NotFound);
        let err =
            execute_file_outline(&store, &freshness, &inspector, "src/policy.rs").unwrap_err();
        assert!(matches!(err, StoreError::Backend(_)));

        let store = OutlineStore {
            file: Some(sample_file("src/policy.rs")),
            fail_outline: true,
            ..Default::default()
        };
        let err =
            execute_file_outline(&store, &freshness, &inspector, "src/policy.rs").unwrap_err();
        assert!(matches!(err, StoreError::Corrupted(_)));

        let store = OutlineStore::default();
        let inspector = FakeSkipInspector::io(io::ErrorKind::PermissionDenied);
        let err =
            execute_file_outline(&store, &freshness, &inspector, "src/policy.rs").unwrap_err();
        assert!(matches!(err, StoreError::Io(_)));
    }
}
