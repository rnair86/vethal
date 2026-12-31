//! Shared unit-test fixtures for `vethal-sqlite`.

use std::path::PathBuf;

#[path = "../tests/support/mod.rs"]
mod shared;

pub(crate) use shared::TestDir;

impl TestDir {
    pub(crate) fn db_path(&self) -> PathBuf {
        self.path().join("index-v1.db")
    }

    pub(crate) fn lock_path(&self) -> PathBuf {
        self.path().join("sync.lock")
    }
}
