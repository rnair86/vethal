use std::path::Path;

use super::fixtures::{ContractDir, make_file_record, make_piece_input};
use crate::domain::{MatchTier, Scope};
use crate::store::IndexStore;

/// Asserts deterministic name ordering and in-snapshot `other_names` behavior
/// through only the public [`IndexStore`] interface.
pub fn assert_name_tie_breaks_and_other_names<S, F>(open: F, temp_root: &Path)
where
    S: IndexStore,
    F: Fn(&Path) -> S,
{
    let dir = ContractDir::new(temp_root, "name-other-names");
    let store = open(dir.path());

    let main_rel = "src/main.rs";
    let aaa_rel = "src/aaa.rs";
    let main_pieces = vec![
        make_piece_input(
            main_rel,
            Some("parse_low"),
            1,
            2,
            "fn parse_low() {}\n".to_string(),
            "parse_low parse low fn".to_string(),
        ),
        make_piece_input(
            main_rel,
            Some("parse_low_a"),
            10,
            11,
            "fn parse_low_a() {}\n".to_string(),
            "parse_low_a parse low a fn".to_string(),
        ),
        make_piece_input(
            main_rel,
            Some("parse_low_b"),
            20,
            21,
            "fn parse_low_b() {}\n".to_string(),
            "parse_low_b parse low b fn".to_string(),
        ),
        make_piece_input(
            main_rel,
            Some("parse_low_c"),
            30,
            31,
            "fn parse_low_c() {}\n".to_string(),
            "parse_low_c parse low c fn".to_string(),
        ),
        make_piece_input(
            main_rel,
            Some("parse_low_d"),
            40,
            41,
            "fn parse_low_d() {}\n".to_string(),
            "parse_low_d parse low d fn".to_string(),
        ),
        make_piece_input(
            main_rel,
            Some("parse_low_e"),
            50,
            51,
            "fn parse_low_e() {}\n".to_string(),
            "parse_low_e parse low e fn".to_string(),
        ),
    ];
    let aaa_piece = make_piece_input(
        aaa_rel,
        Some("parse_low_a"),
        1,
        2,
        "fn parse_low_a() {}\n".to_string(),
        "parse_low_a parse low a fn".to_string(),
    );
    let z_rel = "src/z.rs";
    let b_rel = "src/b.rs";
    let a_rel = "src/a.rs";
    let m_rel = "src/m.rs";
    let z_piece = make_piece_input(
        z_rel,
        Some("Tie::run"),
        1,
        2,
        "fn run() {}\n".to_string(),
        "Tie run fn".to_string(),
    );
    let b_piece = make_piece_input(
        b_rel,
        Some("Different::run"),
        1,
        2,
        "fn run() {}\n".to_string(),
        "Different run fn".to_string(),
    );
    let a_piece = make_piece_input(
        a_rel,
        Some("Tie::run"),
        1,
        2,
        "fn run() {}\n".to_string(),
        "Tie run fn".to_string(),
    );
    let run_fast = make_piece_input(
        m_rel,
        Some("Tie::run_fast"),
        1,
        2,
        "fn run_fast() {}\n".to_string(),
        "Tie run fast fn".to_string(),
    );

    store
        .replace_file(&make_file_record(main_rel, "main", 1), &main_pieces)
        .expect("seed main name fixture");
    store
        .replace_file(
            &make_file_record(aaa_rel, "aaa", 2),
            std::slice::from_ref(&aaa_piece),
        )
        .expect("seed duplicate name fixture");
    for (rel, piece, marker, indexed_at) in [
        (z_rel, &z_piece, "z", 3),
        (b_rel, &b_piece, "b", 4),
        (a_rel, &a_piece, "a", 5),
        (m_rel, &run_fast, "m", 6),
    ] {
        store
            .replace_file(
                &make_file_record(rel, marker, indexed_at),
                std::slice::from_ref(piece),
            )
            .expect("seed tie-break name fixture");
    }

    let exact = store
        .find_name("parse_low", &Scope::default(), 5, 2)
        .expect("exact name other_names");
    assert_eq!(exact.tier, MatchTier::ExactFull);
    assert_eq!(exact.total_matches, 1);
    assert_eq!(exact.top_pieces.len(), 1);
    assert_eq!(
        exact.top_pieces[0].info.symbol_name.as_deref(),
        Some("parse_low")
    );
    let names: Vec<&str> = exact
        .other_names
        .iter()
        .map(|info| info.symbol_name.as_deref().expect("named other piece"))
        .collect();
    assert_eq!(names, vec!["parse_low_a", "parse_low_b"]);
    assert_eq!(exact.other_names_more, 3);
    assert_eq!(
        exact.other_names[0].rel_path, aaa_rel,
        "duplicate symbol_name representative must use deterministic path tie-break"
    );
    assert_eq!(exact.other_names[0].start_line, 1);

    let repeated = store
        .find_name("parse_low", &Scope::default(), 5, 2)
        .expect("repeated exact name other_names");
    assert_eq!(repeated, exact, "find_name must be deterministic");

    let metadata_only = store
        .find_name("parse_low", &Scope::default(), 5, 0)
        .expect("list_limit zero other_names count");
    assert!(metadata_only.other_names.is_empty());
    assert_eq!(metadata_only.other_names_more, 5);

    let scoped = Scope {
        path_prefix: Some(main_rel.to_string()),
        language: None,
        kind: None,
    };
    let scoped_result = store
        .find_name("parse_low", &scoped, 5, 5)
        .expect("scoped exact name other_names");
    assert_eq!(scoped_result.tier, MatchTier::ExactFull);
    assert_eq!(scoped_result.total_matches, 1);
    assert_eq!(scoped_result.other_names.len(), 5);
    assert_eq!(scoped_result.other_names_more, 0);
    assert_eq!(scoped_result.other_names[0].rel_path, main_rel);
    assert_eq!(scoped_result.other_names[0].start_line, 10);
    assert!(
        scoped_result
            .other_names
            .iter()
            .all(|info| info.rel_path == main_rel),
        "other_names must stay inside path_prefix scope"
    );

    let tied = store
        .find_name("run", &Scope::default(), 5, 5)
        .expect("tie-break exact short names");
    assert_eq!(tied.tier, MatchTier::ExactShort);
    assert_eq!(tied.total_matches, 3);
    let tied_paths: Vec<&str> = tied
        .top_pieces
        .iter()
        .map(|piece| piece.info.rel_path.as_str())
        .collect();
    assert_eq!(
        tied_paths,
        vec![a_rel, b_rel, z_rel],
        "equal-rank matches must break ties by path then start line"
    );

    let limited = store
        .find_name("run", &Scope::default(), 1, 1)
        .expect("limited exact short with overflow");
    assert_eq!(limited.tier, MatchTier::ExactShort);
    assert_eq!(limited.total_matches, 3);
    assert_eq!(limited.top_pieces.len(), 1);
    assert_eq!(limited.top_pieces[0].info.rel_path, a_rel);
    assert_eq!(limited.overflow.len(), 1);
    assert_eq!(limited.overflow[0].rel_path, b_rel);
    let other_names: Vec<&str> = limited
        .other_names
        .iter()
        .map(|info| info.symbol_name.as_deref().expect("named other piece"))
        .collect();
    assert_eq!(
        other_names,
        vec!["Tie::run_fast"],
        "other_names must exclude symbol_names already shown in top_pieces or overflow"
    );
    assert_eq!(limited.other_names_more, 0);
}
