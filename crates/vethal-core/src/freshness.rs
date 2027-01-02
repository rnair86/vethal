//! Freshness seam checked before search results are packed.

use crate::domain::FileRecord;

/// Freshness of one indexed file relative to the Main Copy and caller's Worktree.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileFreshness {
    /// Main Copy matches the indexed [`FileRecord`] and the Worktree matches or is absent.
    Fresh,
    /// Main Copy changed on disk since indexing; omit code, mark `stale: true`.
    Stale,
    /// Main Copy matches the index, but the caller's Worktree copy differs.
    WorktreeModified,
    /// Main Copy file no longer exists on disk; drop the result.
    Deleted,
}

/// Seam checked on the small set of returned files before packing the Token Budget.
pub trait FreshnessChecker: Send + Sync {
    /// Checks one indexed file's freshness against the Main Copy and Worktree.
    fn check(&self, rel_path: &str, indexed: &FileRecord) -> FileFreshness;
}

/// Freshness checker that always treats indexed files as fresh.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct NoopFreshnessChecker;

impl FreshnessChecker for NoopFreshnessChecker {
    fn check(&self, _rel_path: &str, _indexed: &FileRecord) -> FileFreshness {
        FileFreshness::Fresh
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::FileRecord;

    fn sample_record() -> FileRecord {
        FileRecord {
            rel_path: "src/policy.rs".into(),
            sha256: "a".repeat(64),
            size: 64,
            mtime_ns: 1_700_000_000_000_000_000,
            language: Some("Rust".into()),
            generated: false,
            indexed_at: 1_700_000_001,
        }
    }

    #[test]
    fn noop_freshness_checker_always_reports_fresh() {
        let checker = NoopFreshnessChecker;
        assert_eq!(
            checker.check("src/policy.rs", &sample_record()),
            FileFreshness::Fresh
        );
    }

    #[test]
    fn freshness_checker_is_object_safe_and_send_sync() {
        fn assert_send_sync<T: Send + Sync + ?Sized>() {}
        assert_send_sync::<dyn FreshnessChecker>();
        let checker: &dyn FreshnessChecker = &NoopFreshnessChecker;
        assert_eq!(
            checker.check("src/policy.rs", &sample_record()),
            FileFreshness::Fresh
        );
    }
}
