//! SQLite harness for the shared engine-agnostic `IndexStore` contract suite.

use std::path::Path;
use std::process::Command;

use vethal_core::store_contract;
use vethal_sqlite::SqliteIndexStore;

const HELPER_TEST: &str = "contract_child_worker_entry";

fn open_sqlite(dir: &Path) -> SqliteIndexStore {
    SqliteIndexStore::open(dir.join("index-v1.db"), "/project/vethal").expect("open SQLite store")
}

fn temp_root() -> &'static Path {
    Path::new(env!("CARGO_TARGET_TMPDIR"))
}

fn child_command() -> Command {
    let mut command = Command::new(std::env::current_exe().expect("current test executable"));
    command
        .arg("--exact")
        .arg(HELPER_TEST)
        .arg("--nocapture")
        .arg("--test-threads=1");
    command
}

#[test]
fn atomic_replace_and_remove() {
    store_contract::assert_atomic_replace_and_remove(open_sqlite, temp_root());
}

#[test]
fn delete_and_rebuild_equivalence() {
    store_contract::assert_delete_and_rebuild_equivalence(open_sqlite, temp_root());
}

#[test]
fn name_tie_breaks_and_other_names() {
    store_contract::assert_name_tie_breaks_and_other_names(open_sqlite, temp_root());
}

#[test]
fn concurrent_read_write_consistency() {
    store_contract::assert_concurrent_read_write_consistency(
        open_sqlite,
        temp_root(),
        child_command,
    );
}

#[test]
fn killed_writer_crash_safety() {
    store_contract::assert_killed_writer_crash_safety(open_sqlite, temp_root(), child_command);
}

#[test]
fn contract_child_worker_entry() {
    store_contract::run_child_worker(open_sqlite);
}
