//! SQLite harness for the shared engine-agnostic `IndexStore` contract cases.

mod contract;

use std::path::Path;

use vethal_core::store::IndexStore;
use vethal_sqlite::SqliteIndexStore;

fn open_sqlite(dir: &Path) -> Box<dyn IndexStore> {
    Box::new(
        SqliteIndexStore::open(dir.join("index-v1.db"), "/project/vethal")
            .expect("open SQLite store"),
    )
}

#[test]
fn first_replace_persists_file_outline_and_lists_files_sorted() {
    contract::first_replace_persists_file_outline_and_lists_files_sorted(&open_sqlite);
}

#[test]
fn replace_updates_outline_and_remove_cleans_file() {
    contract::replace_updates_outline_and_remove_cleans_file(&open_sqlite);
}

#[test]
fn replace_with_empty_pieces_keeps_file_and_clears_outline() {
    contract::replace_with_empty_pieces_keeps_file_and_clears_outline(&open_sqlite);
}

#[test]
fn reopen_preserves_indexed_file_and_outline() {
    contract::reopen_preserves_indexed_file_and_outline(&open_sqlite);
}

#[test]
fn sequence_of_edits_and_deletes_matches_fresh_store_outlines() {
    contract::sequence_of_edits_and_deletes_matches_fresh_store_outlines(&open_sqlite);
}
