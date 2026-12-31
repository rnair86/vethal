//! SQLite white-box tests for changed-piece reuse, metadata, duplicates, and freshness.
use vethal_core::domain::{FileRecord, PieceInput};
use vethal_core::store::{IndexStore, StoreError};
use vethal_sqlite::SqliteIndexStore;

mod common;
mod support;
use common::*;
use support::TestDir;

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

fn index_fresh(store: &SqliteIndexStore, items: &[(FileRecord, Vec<PieceInput>)]) {
    for (file, pieces) in items {
        store
            .replace_file(file, pieces)
            .expect("insert piece into fresh index");
    }
}

#[test]
fn replacing_file_reuses_unchanged_chunk_ids_and_cleans_old_fts() {
    let dir = TestDir::new("vethal-sqlite", "changed-piece");
    let store = open_store(&dir);
    let db_path = dir.path().join("index-v1.db");

    let old_file = file_record("src/lib.rs", "old", 100);
    let old_pieces = vec![
        piece(
            "src/lib.rs",
            Some("mod::alpha"),
            "function",
            1,
            3,
            "fn alpha() {\n    old_alpha();\n}\n",
            "mod alpha fn alpha old_alpha",
        ),
        piece(
            "src/lib.rs",
            Some("mod::beta"),
            "function",
            5,
            7,
            "fn beta() {\n    stable_beta();\n}\n",
            "mod beta fn beta stable_beta",
        ),
        piece(
            "src/lib.rs",
            None,
            "window",
            9,
            10,
            "gamma_window();\n",
            "gamma_window",
        ),
    ];
    store
        .replace_file(&old_file, &old_pieces)
        .expect("initial insert");

    let before = raw_chunks(&db_path);
    assert_eq!(before.len(), 3);
    let old_alpha_id = before[0].chunk_id;

    let new_file = file_record("src/lib.rs", "new", 200);
    let new_pieces = vec![
        piece(
            "src/lib.rs",
            Some("mod::alpha"),
            "function",
            2,
            4,
            "fn alpha() {\n    new_alpha();\n}\n",
            "mod alpha fn alpha new_alpha",
        ),
        piece(
            "src/lib.rs",
            Some("mod::beta"),
            "function",
            7,
            9,
            "fn beta() {\n    stable_beta();\n}\n",
            "mod beta fn beta stable_beta",
        ),
        piece(
            "src/lib.rs",
            None,
            "window",
            11,
            12,
            "gamma_window();\n",
            "gamma_window",
        ),
    ];
    store
        .replace_file(&new_file, &new_pieces)
        .expect("replace with one changed piece and shifted lines");

    assert_eq!(store.file("src/lib.rs").expect("read file"), Some(new_file));
    assert_eq!(
        store.outline("src/lib.rs").expect("read outline"),
        infos(&new_pieces)
    );

    let after = raw_chunks(&db_path);
    assert_eq!(after.len(), 3);
    assert_eq!(after[0].start_line, 2);
    assert_eq!(after[0].end_line, 4);
    assert_eq!(after[1].start_line, 7);
    assert_eq!(after[1].end_line, 9);
    assert_eq!(after[2].start_line, 11);
    assert_eq!(after[2].end_line, 12);

    assert_ne!(
        after[0].chunk_id, before[0].chunk_id,
        "edited alpha piece must get a new chunk_id"
    );
    assert_eq!(
        after[1].chunk_id, before[1].chunk_id,
        "unchanged beta must keep its chunk_id"
    );
    assert_eq!(
        after[2].chunk_id, before[2].chunk_id,
        "unchanged gamma must keep its chunk_id"
    );
    assert_ne!(after[0].fingerprint, before[0].fingerprint);
    assert_eq!(after[1].fingerprint, before[1].fingerprint);
    assert_eq!(after[2].fingerprint, before[2].fingerprint);

    assert_fts_consistent(&db_path);
    assert!(
        chunks_fts_hits(&db_path, "\"old_alpha\"").is_empty(),
        "old FTS row for changed alpha must be deleted"
    );
    assert_eq!(chunks_fts_hits(&db_path, "\"new_alpha\"").len(), 1);
    assert_eq!(chunks_fts_hits(&db_path, "\"stable_beta\"").len(), 1);
    assert_eq!(chunks_fts_hits(&db_path, "\"gamma_window\"").len(), 1);
    assert!(!fts_rowids(&db_path, "chunks_fts").contains(&old_alpha_id));

    let conn = raw_conn(&db_path);
    let body: String = conn
        .query_row(
            "SELECT b.code FROM chunk_bodies b
             JOIN chunks c ON c.chunk_id = b.chunk_id
             WHERE c.symbol_name = 'mod::alpha'",
            [],
            |row| row.get(0),
        )
        .expect("read alpha body");
    assert_eq!(body, new_pieces[0].code);
    drop(conn);
}

#[test]
fn matched_piece_updates_all_changed_metadata_without_replacing_chunk_id() {
    let dir = TestDir::new("vethal-sqlite", "metadata-update");
    let store = open_store(&dir);
    let db_path = dir.path().join("index-v1.db");
    let rel = "src/meta.rs";
    let code = "fn meta() {}\n";
    let tokens = "mod meta fn";
    let old_piece = piece(rel, Some("mod::meta"), "function", 1, 2, code, tokens);

    store
        .replace_file(
            &file_record(rel, "v1", 100),
            std::slice::from_ref(&old_piece),
        )
        .expect("initial metadata piece");
    let old_chunk = raw_chunks(&db_path)
        .into_iter()
        .next()
        .expect("initial chunk");
    let old_word_rows = fts_rowids(&db_path, "chunks_fts");
    let old_name_rows = fts_rowids(&db_path, "names_fts");

    let mut current_piece = old_piece;
    let mut version = 2i64;
    let mut apply = |piece: &PieceInput| {
        store
            .replace_file(
                &file_record(rel, &format!("v{version}"), version * 100),
                std::slice::from_ref(piece),
            )
            .expect("replace metadata while keeping fingerprint");
        version += 1;

        let after = raw_chunks(&db_path);
        assert_eq!(after.len(), 1);
        assert_eq!(
            after[0].chunk_id, old_chunk.chunk_id,
            "unchanged fingerprint must keep chunk_id"
        );
        assert_eq!(after[0].fingerprint, old_chunk.fingerprint);
        assert_eq!(
            store.outline(rel).expect("read outline"),
            vec![piece.info.clone()]
        );
        assert_eq!(fts_rowids(&db_path, "chunks_fts"), old_word_rows);
        assert_eq!(fts_rowids(&db_path, "names_fts"), old_name_rows);
        assert_fts_consistent(&db_path);

        let stored = stored_pieces(&db_path);
        assert_eq!(stored.len(), 1);
        let stored = &stored[0];
        assert_eq!(stored.code, code);
        assert_eq!(stored.symbol_name, piece.info.symbol_name);
        assert_eq!(stored.symbol_tail, piece.info.symbol_tail);
        assert_eq!(stored.trait_name, piece.info.trait_name);
        assert_eq!(stored.chunk_kind, piece.info.chunk_kind);
        assert_eq!(stored.start_line, piece.info.start_line);
        assert_eq!(stored.end_line, piece.info.end_line);
        assert_eq!(stored.def_line, piece.info.def_line);
        assert_eq!(stored.part, piece.info.part);
        assert_eq!(stored.part_count, piece.info.part_count);
        assert_eq!(stored.token_count, piece.info.token_count);
    };

    current_piece.info.symbol_tail = Some("renamed_tail".to_string());
    apply(&current_piece);
    current_piece.info.trait_name = Some("TraitX".to_string());
    apply(&current_piece);
    current_piece.info.chunk_kind = "method".to_string();
    apply(&current_piece);
    current_piece.info.start_line = 10;
    apply(&current_piece);
    current_piece.info.end_line = 12;
    apply(&current_piece);
    current_piece.info.def_line = Some(11);
    apply(&current_piece);
    current_piece.info.part = Some(1);
    apply(&current_piece);
    current_piece.info.part_count = Some(2);
    apply(&current_piece);
    current_piece.info.token_count = 99;
    apply(&current_piece);
}

#[test]
fn identical_fingerprints_pair_in_order_when_copies_are_added_or_removed() {
    let dir = TestDir::new("vethal-sqlite", "duplicate-pieces");
    let store = open_store(&dir);
    let db_path = dir.path().join("index-v1.db");

    fn duplicate(rel_path: &str, start_line: u32) -> PieceInput {
        piece(
            rel_path,
            Some("dup::same"),
            "function",
            start_line,
            start_line + 1,
            "fn same() {\n    repeated();\n}\n",
            "dup same fn same repeated",
        )
    }

    let rel = "src/dup.rs";
    store
        .replace_file(
            &file_record(rel, "v1", 100),
            &[duplicate(rel, 1), duplicate(rel, 4)],
        )
        .expect("initial duplicate pieces");
    let initial = raw_chunks(&db_path);
    assert_eq!(initial.len(), 2);
    let (id1, id2) = (initial[0].chunk_id, initial[1].chunk_id);

    let three = vec![duplicate(rel, 1), duplicate(rel, 4), duplicate(rel, 7)];
    store
        .replace_file(&file_record(rel, "v2", 200), &three)
        .expect("add a duplicate copy");
    assert_eq!(
        store.outline(rel).expect("outline after add"),
        infos(&three)
    );
    let after_add = raw_chunks(&db_path);
    assert_eq!(after_add.len(), 3);
    assert_eq!(after_add[0].chunk_id, id1);
    assert_eq!(after_add[1].chunk_id, id2);
    assert_ne!(after_add[2].chunk_id, id1);
    assert_ne!(after_add[2].chunk_id, id2);
    assert_eq!(
        after_add
            .iter()
            .map(|chunk| (chunk.start_line, chunk.end_line))
            .collect::<Vec<_>>(),
        vec![(1, 2), (4, 5), (7, 8)]
    );
    assert_fts_consistent(&db_path);
    assert_eq!(table_count(&db_path, "chunks_fts"), 3);
    assert_eq!(table_count(&db_path, "names_fts"), 3);

    let one = vec![duplicate(rel, 2)];
    store
        .replace_file(&file_record(rel, "v3", 300), &one)
        .expect("remove duplicate copies");
    assert_eq!(
        store.outline(rel).expect("outline after remove"),
        infos(&one)
    );
    let after_remove = raw_chunks(&db_path);
    assert_eq!(after_remove.len(), 1);
    assert_eq!(
        after_remove[0].chunk_id, id1,
        "first remaining copy pairs with first stored identical piece"
    );
    assert_eq!(
        (after_remove[0].start_line, after_remove[0].end_line),
        (2, 3)
    );
    assert_fts_consistent(&db_path);
    assert_eq!(table_count(&db_path, "chunks_fts"), 1);
    assert_eq!(table_count(&db_path, "names_fts"), 1);

    let two = vec![duplicate(rel, 5), duplicate(rel, 8)];
    store
        .replace_file(&file_record(rel, "v4", 400), &two)
        .expect("add another copy");
    let after_add_again = raw_chunks(&db_path);
    assert_eq!(after_add_again.len(), 2);
    assert_eq!(after_add_again[0].chunk_id, id1);
    assert_ne!(after_add_again[1].chunk_id, id1);
    assert_eq!(store.outline(rel).expect("outline final"), infos(&two));
    assert_fts_consistent(&db_path);
}

#[test]
fn reordered_duplicate_fingerprints_pair_by_start_line_order() {
    let dir = TestDir::new("vethal-sqlite", "reorder-pieces");
    let store = open_store(&dir);
    let db_path = dir.path().join("index-v1.db");
    let rel = "src/order.rs";

    fn make(rel: &str, label: &str, start_line: u32) -> PieceInput {
        let symbol = format!("order::{label}");
        let code = format!("fn {label}() {{\n    body_{label}();\n}}\n");
        let tokens = format!("order {label} fn body_{label}");
        piece(
            rel,
            Some(&symbol),
            "function",
            start_line,
            start_line + 1,
            &code,
            &tokens,
        )
    }

    store
        .replace_file(
            &file_record(rel, "v1", 100),
            &[make(rel, "a", 1), make(rel, "b", 4), make(rel, "a", 7)],
        )
        .expect("initial ordered pieces");
    let before = raw_chunks(&db_path);
    assert_eq!(before.len(), 3);
    let a1 = before[0].chunk_id;
    let b1 = before[1].chunk_id;
    let a2 = before[2].chunk_id;

    let reordered = vec![make(rel, "b", 1), make(rel, "a", 5), make(rel, "a", 9)];
    store
        .replace_file(&file_record(rel, "v2", 200), &reordered)
        .expect("reorder pieces");
    assert_eq!(
        store.outline(rel).expect("outline after reorder"),
        infos(&reordered)
    );
    let after = raw_chunks(&db_path);
    assert_eq!(after.len(), 3);
    assert_eq!(after[0].chunk_id, b1);
    assert_eq!(after[1].chunk_id, a1);
    assert_eq!(after[2].chunk_id, a2);
    assert_eq!(
        after
            .iter()
            .map(|chunk| (chunk.start_line, chunk.end_line))
            .collect::<Vec<_>>(),
        vec![(1, 2), (5, 6), (9, 10)]
    );
    assert_fts_consistent(&db_path);
    assert_eq!(table_count(&db_path, "chunks_fts"), 3);
    assert_eq!(table_count(&db_path, "names_fts"), 3);
}

#[test]
fn sequence_of_edits_moves_renames_and_deletes_matches_fresh_index() {
    let edited_dir = TestDir::new("vethal-sqlite", "sequence-edited");
    let fresh_dir = TestDir::new("vethal-sqlite", "sequence-fresh");
    let edited = open_store(&edited_dir);
    let fresh = open_store(&fresh_dir);
    let edited_db = edited_dir.path().join("index-v1.db");
    let fresh_db = fresh_dir.path().join("index-v1.db");

    let one_rel = "src/one.rs";
    let two_rel = "src/two.rs";
    let moved_two_rel = "src/moved/two.rs";
    let old_rel = "src/old.rs";

    let one_initial = file_record(one_rel, "one-v1", 100);
    let one_initial_pieces = vec![
        piece(
            one_rel,
            Some("mod::alpha"),
            "function",
            1,
            3,
            "fn alpha() {\n    alpha_v1();\n}\n",
            "mod alpha fn alpha alpha_v1",
        ),
        piece(
            one_rel,
            Some("mod::beta"),
            "function",
            6,
            8,
            "fn beta() {\n    beta_v1();\n}\n",
            "mod beta fn beta beta_v1",
        ),
    ];
    let two_initial = file_record(two_rel, "two-v1", 110);
    let two_initial_pieces = vec![piece(
        two_rel,
        Some("mod::gamma"),
        "function",
        1,
        3,
        "fn gamma() {\n    gamma_body();\n}\n",
        "mod gamma fn gamma gamma_body",
    )];
    let old_initial = file_record(old_rel, "old-v1", 120);
    let old_pieces = vec![piece(
        old_rel,
        Some("mod::delta"),
        "function",
        1,
        2,
        "fn delta() { delta_body(); }\n",
        "mod delta fn delta delta_body",
    )];

    index_fresh(
        &edited,
        &[
            (one_initial.clone(), one_initial_pieces),
            (two_initial.clone(), two_initial_pieces.clone()),
            (old_initial, old_pieces),
        ],
    );

    // Edit one piece and shift the other in src/one.rs.
    let one_v2 = file_record(one_rel, "one-v2", 200);
    let one_v2_pieces = vec![
        piece(
            one_rel,
            Some("mod::alpha"),
            "function",
            2,
            4,
            "fn alpha() {\n    alpha_v2();\n}\n",
            "mod alpha fn alpha alpha_v2",
        ),
        piece(
            one_rel,
            Some("mod::beta"),
            "function",
            7,
            9,
            "fn beta() {\n    beta_v1();\n}\n",
            "mod beta fn beta beta_v1",
        ),
    ];
    edited
        .replace_file(&one_v2, &one_v2_pieces)
        .expect("edit one file");

    // Move src/two.rs to src/moved/two.rs (remove old path, insert new path).
    edited.remove_file(two_rel).expect("remove old two path");
    let two_moved = file_record(moved_two_rel, "two-moved", 250);
    let two_moved_pieces = vec![piece(
        moved_two_rel,
        Some("mod::gamma"),
        "function",
        1,
        3,
        "fn gamma() {\n    gamma_body();\n}\n",
        "mod gamma fn gamma gamma_body",
    )];
    edited
        .replace_file(&two_moved, &two_moved_pieces)
        .expect("insert moved two path");

    // Delete src/old.rs and replace src/one.rs with only a changed beta.
    edited.remove_file(old_rel).expect("delete old file");
    let one_final = file_record(one_rel, "one-v3", 300);
    let one_final_pieces = vec![piece(
        one_rel,
        Some("mod::beta"),
        "function",
        1,
        3,
        "fn beta() {\n    beta_final();\n}\n",
        "mod beta fn beta beta_final",
    )];
    edited
        .replace_file(&one_final, &one_final_pieces)
        .expect("final one file replacement");

    // Fresh index built directly from the final files.
    let mut fresh_one = one_final;
    fresh_one.indexed_at += 1_000;
    let mut fresh_two = two_moved;
    fresh_two.indexed_at += 1_000;
    index_fresh(
        &fresh,
        &[(fresh_one, one_final_pieces), (fresh_two, two_moved_pieces)],
    );

    assert_eq!(
        comparable_files(&edited),
        comparable_files(&fresh),
        "files must match a fresh index ignoring indexed_at and internal ids"
    );

    for rel_path in [one_rel, moved_two_rel] {
        assert_eq!(
            edited.outline(rel_path).expect("edited outline"),
            fresh.outline(rel_path).expect("fresh outline"),
            "outline mismatch for {rel_path}"
        );
    }
    assert_eq!(
        stored_pieces(&edited_db),
        stored_pieces(&fresh_db),
        "metadata, code, and fingerprints must match freshly stored pieces"
    );

    for term in ["alpha", "beta", "gamma", "delta", "final", "gamma_body"] {
        let query = format!("\"{term}\"");
        assert_eq!(
            chunks_fts_hits(&edited_db, &query),
            chunks_fts_hits(&fresh_db, &query),
            "word-search matches differ for {term}"
        );
    }
    for query in ["\"mod\"", "\"beta\"", "\"gamma\""] {
        assert_eq!(
            names_fts_hits(&edited_db, query),
            names_fts_hits(&fresh_db, query),
            "name-search matches differ for {query}"
        );
    }
    assert_fts_consistent(&edited_db);
    assert_fts_consistent(&fresh_db);
}

#[test]
fn outline_same_line_ties_do_not_depend_on_chunk_id_history() {
    let dir = TestDir::new("vethal-sqlite", "same-line-outline");
    let store = open_store(&dir);
    let fresh_dir = TestDir::new("vethal-sqlite", "same-line-outline-fresh");
    let fresh = open_store(&fresh_dir);
    let rel = "src/same_line.rs";
    let b = piece(
        rel,
        Some("mod::b"),
        "function",
        1,
        1,
        "fn b() { b_v1(); }\n",
        "mod b fn b_v1",
    );
    let a_v1 = piece(
        rel,
        Some("mod::a"),
        "function",
        1,
        1,
        "fn a() { a_v1(); }\n",
        "mod a fn a_v1",
    );
    store
        .replace_file(&file_record(rel, "v1", 100), &[a_v1, b.clone()])
        .expect("initial same-line pieces");

    let a_v2 = piece(
        rel,
        Some("mod::a"),
        "function",
        1,
        1,
        "fn a() { a_v2(); }\n",
        "mod a fn a_v2",
    );
    let final_file = file_record(rel, "v2", 200);
    store
        .replace_file(&final_file, &[a_v2.clone(), b.clone()])
        .expect("edit first same-line piece");
    fresh
        .replace_file(&final_file, &[a_v2.clone(), b.clone()])
        .expect("fresh index of final same-line pieces");

    let edited_outline = store.outline(rel).expect("edited outline");
    assert_eq!(edited_outline, fresh.outline(rel).expect("fresh outline"));
    assert_eq!(edited_outline, vec![a_v2.info.clone(), b.info.clone()]);
}

#[test]
fn outline_same_line_missing_and_empty_symbol_ties_match_fresh() {
    let dir = TestDir::new("vethal-sqlite", "same-line-nullable-outline");
    let store = open_store(&dir);
    let fresh_dir = TestDir::new("vethal-sqlite", "same-line-nullable-outline-fresh");
    let fresh = open_store(&fresh_dir);
    let rel = "src/same_line_nullable.rs";
    let mut missing_v1 = piece(
        rel,
        None,
        "function",
        1,
        1,
        "fn anonymous() { v1(); }\n",
        "fn anonymous v1",
    );
    missing_v1.info.def_line = None;
    let mut empty = piece(
        rel,
        Some(""),
        "function",
        1,
        1,
        "fn empty_name() { v1(); }\n",
        "fn empty_name v1",
    );
    empty.info.def_line = None;
    store
        .replace_file(&file_record(rel, "v1", 100), &[missing_v1, empty.clone()])
        .expect("initial same-line nullable pieces");

    let mut missing_v2 = piece(
        rel,
        None,
        "function",
        1,
        1,
        "fn anonymous() { v2(); }\n",
        "fn anonymous v2",
    );
    missing_v2.info.def_line = None;
    let final_file = file_record(rel, "v2", 200);
    store
        .replace_file(&final_file, &[missing_v2.clone(), empty.clone()])
        .expect("edit missing-name same-line piece");
    fresh
        .replace_file(&final_file, &[missing_v2.clone(), empty.clone()])
        .expect("fresh index of nullable same-line pieces");

    let edited_outline = store.outline(rel).expect("edited outline");
    assert_eq!(edited_outline, fresh.outline(rel).expect("fresh outline"));
    assert_eq!(
        edited_outline,
        vec![missing_v2.info.clone(), empty.info.clone()]
    );
}

#[test]
fn failed_replacement_rolls_back_preserving_previous_file_pieces_and_fts() {
    let dir = TestDir::new("vethal-sqlite", "rollback-replace");
    let store = open_store(&dir);
    let db_path = dir.path().join("index-v1.db");
    let rel = "src/stable.rs";

    let old_file = file_record(rel, "stable", 100);
    let old_pieces = vec![
        piece(
            rel,
            Some("mod::alpha"),
            "function",
            1,
            3,
            "fn alpha() {\n    stable_alpha();\n}\n",
            "mod alpha fn alpha stable_alpha",
        ),
        piece(
            rel,
            Some("mod::beta"),
            "function",
            5,
            7,
            "fn beta() {\n    stable_beta();\n}\n",
            "mod beta fn beta stable_beta",
        ),
    ];
    store
        .replace_file(&old_file, &old_pieces)
        .expect("initial stable index");

    let before_file = store.file(rel).expect("read old file");
    let before_outline = store.outline(rel).expect("read old outline");
    let before_chunks = raw_chunks(&db_path);
    let before_stored = stored_pieces(&db_path);
    let before_word_rows = fts_rowids(&db_path, "chunks_fts");
    let before_name_rows = fts_rowids(&db_path, "names_fts");

    let conn = raw_conn(&db_path);
    conn.execute_batch(
        "CREATE TRIGGER fail_replace_body
         BEFORE INSERT ON chunk_bodies
         WHEN NEW.code = 'FAIL_REPLACE'
         BEGIN
           SELECT RAISE(ABORT, 'simulated replace failure');
         END;",
    )
    .expect("create replace failure trigger");
    drop(conn);

    let attempted_file = file_record(rel, "attempt", 200);
    let attempted_pieces = vec![
        piece(
            rel,
            Some("mod::alpha"),
            "function",
            1,
            4,
            "fn alpha() {\n    changed_alpha();\n}\n",
            "mod alpha fn alpha changed_alpha",
        ),
        piece(
            rel,
            Some("mod::beta"),
            "function",
            8,
            10,
            "fn beta() {\n    stable_beta();\n}\n",
            "mod beta fn beta stable_beta",
        ),
        piece(
            rel,
            Some("mod::gamma"),
            "function",
            12,
            13,
            "FAIL_REPLACE",
            "mod gamma fn gamma",
        ),
    ];
    let result = store.replace_file(&attempted_file, &attempted_pieces);
    assert!(
        matches!(result, Err(StoreError::Backend(_))),
        "expected backend failure, got {result:?}"
    );

    assert_eq!(store.file(rel).expect("read file"), before_file);
    assert_eq!(store.outline(rel).expect("read outline"), before_outline);
    assert_eq!(raw_chunks(&db_path), before_chunks);
    assert_eq!(stored_pieces(&db_path), before_stored);
    assert_eq!(fts_rowids(&db_path, "chunks_fts"), before_word_rows);
    assert_eq!(fts_rowids(&db_path, "names_fts"), before_name_rows);
    assert!(chunks_fts_hits(&db_path, "\"changed_alpha\"").is_empty());
    assert_eq!(chunks_fts_hits(&db_path, "\"stable_alpha\"").len(), 1);
    assert_eq!(chunks_fts_hits(&db_path, "\"stable_beta\"").len(), 1);
    assert_fts_consistent(&db_path);
}

#[test]
fn fingerprint_encoding_separates_missing_empty_and_field_boundaries() {
    let dir = TestDir::new("vethal-sqlite", "fingerprint-encoding");
    let store = open_store(&dir);
    let db_path = dir.path().join("index-v1.db");
    let rel = "src/fingerprint.rs";

    let first = vec![piece(rel, Some("mod::same"), "function", 1, 2, "ab", "c")];
    store
        .replace_file(&file_record(rel, "v1", 100), &first)
        .expect("initial fingerprint piece");
    let first_id = raw_chunks(&db_path)[0].chunk_id;

    // Same concatenated bytes as code="ab", tokenized="c" if field lengths
    // were omitted, but a different split across fields.
    let split = vec![piece(rel, Some("mod::same"), "function", 1, 2, "a", "bc")];
    store
        .replace_file(&file_record(rel, "v2", 200), &split)
        .expect("replace with different field boundary");
    let split_id = raw_chunks(&db_path)[0].chunk_id;
    assert_ne!(
        split_id, first_id,
        "field lengths must be part of the fingerprint"
    );

    let missing_name = vec![piece(rel, None, "window", 1, 2, "body", "tokens")];
    store
        .replace_file(&file_record(rel, "v3", 300), &missing_name)
        .expect("replace with missing symbol name");
    let missing_id = raw_chunks(&db_path)[0].chunk_id;
    assert_ne!(missing_id, split_id);

    let empty_name = vec![piece(rel, Some(""), "window", 1, 2, "body", "tokens")];
    store
        .replace_file(&file_record(rel, "v4", 400), &empty_name)
        .expect("replace with empty symbol string");
    let empty_id = raw_chunks(&db_path)[0].chunk_id;
    assert_ne!(
        empty_id, missing_id,
        "missing symbol_name and empty symbol_name must fingerprint differently"
    );
    assert_eq!(store.outline(rel).expect("outline"), infos(&empty_name));
    assert_fts_consistent(&db_path);
}
