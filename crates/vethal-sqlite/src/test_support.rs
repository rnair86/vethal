//! Shared unit-test fixtures for `vethal-sqlite`.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT_ID: AtomicU64 = AtomicU64::new(0);

pub(crate) struct TestDir {
    path: PathBuf,
}

impl TestDir {
    pub(crate) fn new(namespace: &str, name: &str) -> Self {
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        let path = target_test_root(namespace, &format!("{name}-{}-{id}", std::process::id()));
        fs::create_dir_all(&path).expect("create test directory under target");
        Self { path }
    }

    pub(crate) fn path(&self) -> &Path {
        &self.path
    }

    pub(crate) fn db_path(&self) -> PathBuf {
        self.path.join("index-v1.db")
    }

    pub(crate) fn lock_path(&self) -> PathBuf {
        self.path.join("sync.lock")
    }
}

impl Drop for TestDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn target_test_root(namespace: &str, name: &str) -> PathBuf {
    let target = match std::env::var_os("CARGO_TARGET_DIR") {
        Some(dir) => PathBuf::from(dir),
        None => Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("target"),
    };
    let path = target.join("test-data").join(namespace).join(name);
    std::path::absolute(path).expect("test directory path is absolute")
}
