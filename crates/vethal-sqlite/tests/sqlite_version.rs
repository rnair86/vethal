//! Runtime SQLite version guard for `vethal-sqlite`.
//!
//! SQLite before 3.54 does not lower FTS5 BM25 totals when rows are deleted
//! from a `contentless_delete` table, which skews scores and ranking after
//! repeated file replacements.

#[test]
fn runtime_sqlite_is_at_least_3_54() {
    let version = rusqlite::version();
    let number = rusqlite::version_number();
    println!("runtime SQLite version: {version} ({number})");

    assert!(
        number >= 3_054_000,
        "Vethal requires SQLite 3.54 or newer so FTS5 BM25 totals stay correct \
         after contentless_delete deletes; runtime is {version} ({number})"
    );
}
