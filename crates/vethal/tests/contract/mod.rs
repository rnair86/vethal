//! Shared engine-agnostic storage contract cases for `IndexStore`.
//!
//! These tests live apart from the SQLite crate and use only the public
//! `IndexStore` interface. SQLite white-box checks (raw schema, FTS5 row
//! cleanup, BM25 scores, rollback triggers, WAL) stay under
//! `crates/vethal-sqlite/tests/`.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use vethal_core::domain::{FileRecord, PieceInfo, PieceInput};
use vethal_core::store::IndexStore;

static NEXT_ID: AtomicU64 = AtomicU64::new(0);

struct TestDir {
    path: PathBuf,
}

impl TestDir {
    fn new(name: &str) -> Self {
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        let path = target_test_root(&format!("{name}-{}-{id}", std::process::id()));
        fs::create_dir_all(&path).expect("create test directory under target");
        Self { path }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TestDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn target_test_root(name: &str) -> PathBuf {
    let target = match std::env::var_os("CARGO_TARGET_DIR") {
        Some(dir) => PathBuf::from(dir),
        None => Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("target"),
    };
    let path = target.join("test-data").join("vethal-contract").join(name);
    std::path::absolute(path).expect("test directory path is absolute")
}

fn file_record(rel_path: &str, marker: &str, indexed_at: i64) -> FileRecord {
    FileRecord {
        rel_path: rel_path.to_string(),
        sha256: format!("sha256-{marker}"),
        size: marker.len() as u64,
        mtime_ns: 1_700_000_000_000_000_000 + indexed_at,
        language: Some("Rust".to_string()),
        generated: false,
        indexed_at,
    }
}

fn piece(
    rel_path: &str,
    symbol_name: Option<&str>,
    start_line: u32,
    end_line: u32,
    code: &str,
    tokenized_code: &str,
) -> PieceInput {
    let symbol_tail = symbol_name
        .and_then(|name| name.rsplit("::").next())
        .map(str::to_string);
    PieceInput {
        info: PieceInfo {
            rel_path: rel_path.to_string(),
            symbol_name: symbol_name.map(str::to_string),
            symbol_tail,
            trait_name: None,
            chunk_kind: "function".to_string(),
            start_line,
            end_line,
            def_line: Some(start_line),
            part: None,
            part_count: None,
            token_count: (code.len() as f64 / 3.5).ceil() as u32,
        },
        code: code.to_string(),
        tokenized_code: tokenized_code.to_string(),
    }
}

fn infos(pieces: &[PieceInput]) -> Vec<PieceInfo> {
    pieces.iter().map(|piece| piece.info.clone()).collect()
}

fn comparable_files(
    store: &dyn IndexStore,
) -> Vec<(String, String, u64, i64, Option<String>, bool)> {
    store
        .all_files()
        .expect("list files")
        .into_iter()
        .map(|file| {
            (
                file.rel_path,
                file.sha256,
                file.size,
                file.mtime_ns,
                file.language,
                file.generated,
            )
        })
        .collect()
}

fn index_fresh(store: &dyn IndexStore, items: &[(FileRecord, Vec<PieceInput>)]) {
    for (file, pieces) in items {
        store.replace_file(file, pieces).expect("insert into store");
    }
}

pub fn first_replace_persists_file_outline_and_lists_files_sorted(
    open: &dyn Fn(&Path) -> Box<dyn IndexStore>,
) {
    let dir = TestDir::new("first-insert");
    let store = open(dir.path());
    let file = file_record("src/lib.rs", "one", 100);
    let pieces = vec![
        piece(
            "src/lib.rs",
            Some("Widget::new"),
            1,
            3,
            "fn new() { widget_new(); }\n",
            "Widget new fn widget_new",
        ),
        piece(
            "src/lib.rs",
            None,
            5,
            6,
            "fn helper() { helper_body(); }\n",
            "fn helper helper_body",
        ),
    ];
    let other = file_record("a.rs", "alpha", 200);
    let other_pieces = vec![piece(
        "a.rs",
        Some("first_file"),
        1,
        2,
        "fn first_file() {}\n",
        "first_file fn",
    )];

    store.replace_file(&file, &pieces).expect("insert file");
    store
        .replace_file(&other, &other_pieces)
        .expect("insert second file");

    assert_eq!(store.file("src/lib.rs").expect("read file"), Some(file));
    assert_eq!(store.file("missing.rs").expect("read missing"), None);
    assert_eq!(
        store.all_files().expect("list files"),
        vec![other, file_record("src/lib.rs", "one", 100)],
        "all_files is ordered by relative path"
    );
    assert_eq!(
        store.outline("src/lib.rs").expect("read outline"),
        infos(&pieces)
    );
    assert_eq!(
        store.outline("missing.rs").expect("read missing"),
        Vec::new()
    );
}

pub fn replace_updates_outline_and_remove_cleans_file(open: &dyn Fn(&Path) -> Box<dyn IndexStore>) {
    let dir = TestDir::new("replace-remove");
    let store = open(dir.path());
    let rel = "src/lib.rs";
    let pieces = vec![
        piece(
            rel,
            Some("mod::alpha"),
            1,
            2,
            "fn alpha() {}\n",
            "mod alpha fn",
        ),
        piece(
            rel,
            Some("mod::beta"),
            4,
            5,
            "fn beta() {}\n",
            "mod beta fn",
        ),
    ];
    store
        .replace_file(&file_record(rel, "v1", 100), &pieces)
        .expect("insert file");

    let updated = vec![
        piece(
            rel,
            Some("mod::alpha"),
            2,
            3,
            "fn alpha_new() {}\n",
            "mod alpha_new fn",
        ),
        piece(
            rel,
            Some("mod::beta"),
            5,
            6,
            "fn beta() {}\n",
            "mod beta fn",
        ),
    ];
    store
        .replace_file(&file_record(rel, "v2", 200), &updated)
        .expect("replace file");
    assert_eq!(store.outline(rel).expect("outline"), infos(&updated));

    store.remove_file(rel).expect("remove file");
    assert_eq!(store.file(rel).expect("read removed file"), None);
    assert!(store.outline(rel).expect("outline removed").is_empty());
    assert!(store.all_files().expect("list files").is_empty());
    store
        .remove_file("missing.rs")
        .expect("removing a missing path is a no-op");
}

pub fn replace_with_empty_pieces_keeps_file_and_clears_outline(
    open: &dyn Fn(&Path) -> Box<dyn IndexStore>,
) {
    let dir = TestDir::new("empty-pieces");
    let store = open(dir.path());
    let rel = "src/empty.rs";
    let file = file_record(rel, "v1", 100);
    store
        .replace_file(
            &file,
            &[piece(
                rel,
                Some("mod::gone"),
                1,
                2,
                "fn gone() {}\n",
                "mod gone fn",
            )],
        )
        .expect("insert file");

    let empty_file = file_record(rel, "v2", 200);
    store
        .replace_file(&empty_file, &[])
        .expect("replace with no pieces");
    assert_eq!(store.file(rel).expect("read file"), Some(empty_file));
    assert!(store.outline(rel).expect("outline").is_empty());
}

pub fn reopen_preserves_indexed_file_and_outline(open: &dyn Fn(&Path) -> Box<dyn IndexStore>) {
    let dir = TestDir::new("reopen");
    let rel = "src/lib.rs";
    let file = file_record(rel, "reopen", 10);
    let pieces = vec![piece(
        rel,
        Some("mod::keep"),
        1,
        2,
        "fn keep() {}\n",
        "mod keep fn keep",
    )];
    {
        let store = open(dir.path());
        store.replace_file(&file, &pieces).expect("first insert");
    }

    let reopened = open(dir.path());
    assert_eq!(reopened.file(rel).expect("read file"), Some(file));
    assert_eq!(reopened.outline(rel).expect("read outline"), infos(&pieces));
}

pub fn sequence_of_edits_and_deletes_matches_fresh_store_outlines(
    open: &dyn Fn(&Path) -> Box<dyn IndexStore>,
) {
    let edited_dir = TestDir::new("sequence-edited");
    let fresh_dir = TestDir::new("sequence-fresh");
    let edited = open(edited_dir.path());
    let fresh = open(fresh_dir.path());

    let one_rel = "src/one.rs";
    let two_rel = "src/two.rs";
    let moved_two_rel = "src/moved/two.rs";
    let old_rel = "src/old.rs";

    let one_initial_pieces = vec![
        piece(
            one_rel,
            Some("mod::alpha"),
            1,
            3,
            "fn alpha() {}\n",
            "mod alpha fn",
        ),
        piece(
            one_rel,
            Some("mod::beta"),
            6,
            8,
            "fn beta() {}\n",
            "mod beta fn",
        ),
    ];
    let two_initial_pieces = vec![piece(
        two_rel,
        Some("mod::gamma"),
        1,
        3,
        "fn gamma() {}\n",
        "mod gamma fn",
    )];
    let old_pieces = vec![piece(
        old_rel,
        Some("mod::delta"),
        1,
        2,
        "fn delta() {}\n",
        "mod delta fn",
    )];
    index_fresh(
        edited.as_ref(),
        &[
            (file_record(one_rel, "one-v1", 100), one_initial_pieces),
            (file_record(two_rel, "two-v1", 110), two_initial_pieces),
            (file_record(old_rel, "old-v1", 120), old_pieces),
        ],
    );

    let one_v2_pieces = vec![
        piece(
            one_rel,
            Some("mod::alpha"),
            2,
            4,
            "fn alpha() {\n    v2();\n}\n",
            "mod alpha fn alpha v2",
        ),
        piece(
            one_rel,
            Some("mod::beta"),
            7,
            9,
            "fn beta() {}\n",
            "mod beta fn",
        ),
    ];
    edited
        .replace_file(&file_record(one_rel, "one-v2", 200), &one_v2_pieces)
        .expect("edit one file");

    edited.remove_file(two_rel).expect("remove moved source");
    let two_moved_pieces = vec![piece(
        moved_two_rel,
        Some("mod::gamma"),
        1,
        3,
        "fn gamma() {}\n",
        "mod gamma fn",
    )];
    edited
        .replace_file(
            &file_record(moved_two_rel, "two-moved", 250),
            &two_moved_pieces,
        )
        .expect("insert moved file");

    edited.remove_file(old_rel).expect("delete old file");
    let one_final_pieces = vec![piece(
        one_rel,
        Some("mod::beta"),
        1,
        3,
        "fn beta_final() {}\n",
        "mod beta final fn",
    )];
    edited
        .replace_file(&file_record(one_rel, "one-v3", 300), &one_final_pieces)
        .expect("replace one file finally");

    let mut fresh_one = file_record(one_rel, "one-v3", 300);
    fresh_one.indexed_at += 1_000;
    let mut fresh_two = file_record(moved_two_rel, "two-moved", 250);
    fresh_two.indexed_at += 1_000;
    index_fresh(
        fresh.as_ref(),
        &[(fresh_one, one_final_pieces), (fresh_two, two_moved_pieces)],
    );

    assert_eq!(
        comparable_files(edited.as_ref()),
        comparable_files(fresh.as_ref()),
        "files match a fresh index ignoring indexed_at"
    );
    for rel_path in [one_rel, moved_two_rel] {
        assert_eq!(
            edited.outline(rel_path).expect("edited outline"),
            fresh.outline(rel_path).expect("fresh outline"),
            "outline differs for {rel_path}"
        );
    }
}
