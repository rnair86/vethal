use std::fs;
use std::path::Path;

use super::fixtures::{ContractDir, is_empty_name_result, make_file_record, make_piece_input};
use crate::domain::{FileRecord, MatchTier, NameSearchResult, Piece, PieceInfo, PieceInput, Scope};
use crate::store::IndexStore;

pub fn assert_delete_and_rebuild_equivalence<S, F>(open: F, temp_root: &Path)
where
    S: IndexStore,
    F: Fn(&Path) -> S,
{
    let items = rebuild_fixture();
    let dir = ContractDir::new(temp_root, "delete-rebuild");
    let store = open(dir.path());
    for (file, pieces) in &items {
        store
            .replace_file(file, pieces)
            .expect("seed rebuild fixture");
    }
    let before = capture_rebuild_state(&store);
    assert_eq!(
        before.all_files.len(),
        items.len(),
        "all_files must list every indexed file"
    );
    let listed_rels: Vec<&str> = before
        .all_files
        .iter()
        .map(|record| record.rel_path.as_str())
        .collect();
    assert_eq!(
        listed_rels,
        vec!["nested/helpers.rs", "src/policy.rs", "src/util.rs"],
        "all_files must be sorted by relative path"
    );
    for (file, pieces) in &items {
        let lookup = before
            .file_lookups
            .iter()
            .find(|(rel, _)| rel == &file.rel_path)
            .and_then(|(_, record)| record.as_ref());
        assert_eq!(
            lookup,
            Some(file),
            "file lookup mismatch for {}",
            file.rel_path
        );
        let outline = &before
            .outlines
            .iter()
            .find(|(rel, _)| rel == &file.rel_path)
            .expect("outline captured")
            .1;
        let expected_infos: Vec<PieceInfo> =
            pieces.iter().map(|piece| piece.info.clone()).collect();
        assert_eq!(
            outline, &expected_infos,
            "outline mismatch for {}",
            file.rel_path
        );
    }
    assert_eq!(
        before.file_lookups.last().expect("missing lookup").0,
        "missing.rs"
    );
    assert_eq!(before.file_lookups.last().expect("missing lookup").1, None);
    assert!(
        before
            .outlines
            .last()
            .expect("missing outline")
            .1
            .is_empty()
    );

    assert_eq!(before.name_results[0].tier, MatchTier::ExactFull);
    assert_eq!(before.name_results[0].total_matches, 1);
    assert_eq!(before.name_results[1].tier, MatchTier::ExactShort);
    assert_eq!(before.name_results[1].total_matches, 1);
    assert_eq!(before.name_results[2].tier, MatchTier::PartialName);
    assert_eq!(before.name_results[2].total_matches, 2);
    assert!(is_empty_name_result(&before.name_results[3]));
    assert_eq!(
        before.word_results[0].len(),
        4,
        "shared word search should find all four matching pieces"
    );
    assert_eq!(before.word_results[1].len(), 3);
    assert!(
        before.word_results[1]
            .iter()
            .all(|piece| piece.info.rel_path.starts_with("src/")),
        "scope path_prefix must filter word search hits"
    );
    assert_eq!(before.word_results[2].len(), 1);
    assert!(before.word_results[3].is_empty());
    assert!(before.word_results[4].is_empty());

    drop(store);
    let entries_before_delete = fs::read_dir(dir.path())
        .expect("read index directory")
        .count();
    assert!(
        entries_before_delete > 0,
        "index directory must contain data before deletion"
    );
    dir.reset();
    assert_eq!(
        fs::read_dir(dir.path())
            .expect("read reset directory")
            .count(),
        0,
        "deleted index directory must be empty"
    );

    let rebuilt = open(dir.path());
    for (file, pieces) in &items {
        rebuilt.replace_file(file, pieces).expect("rebuild fixture");
    }
    let after = capture_rebuild_state(&rebuilt);
    assert_eq!(
        before, after,
        "delete-and-rebuild outputs must be identical"
    );
}

fn rebuild_fixture() -> Vec<(FileRecord, Vec<PieceInput>)> {
    let policy_rel = "src/policy.rs";
    let util_rel = "src/util.rs";
    let helper_rel = "nested/helpers.rs";
    let policy_pieces = vec![
        make_piece_input(
            policy_rel,
            Some("PolicyEngine::evaluate"),
            1,
            8,
            "fn evaluate(&self) -> bool {\n    self.check_policy()\n}\n".to_string(),
            "PolicyEngine evaluate fn self check_policy sharedtoken".to_string(),
        ),
        make_piece_input(
            policy_rel,
            Some("PolicyEngine::allow"),
            10,
            14,
            "fn allow(&self) -> bool {\n    true\n}\n".to_string(),
            "PolicyEngine allow fn self sharedtoken".to_string(),
        ),
    ];
    let util_pieces = vec![
        make_piece_input(
            util_rel,
            Some("Parser::parse_header"),
            1,
            5,
            "fn parse_header(input: &str) -> String {\n    input.to_string()\n}\n".to_string(),
            "Parser parse_header fn input String sharedtoken".to_string(),
        ),
        make_piece_input(
            util_rel,
            None,
            7,
            9,
            "// module constants\nconst LIMIT: usize = 8;\n".to_string(),
            "module constants const LIMIT usize".to_string(),
        ),
        make_piece_input(
            util_rel,
            Some("render_output"),
            11,
            15,
            "fn render_output() -> String {\n    String::new()\n}\n".to_string(),
            "render_output fn String format".to_string(),
        ),
    ];
    let helper_pieces = vec![
        make_piece_input(
            helper_rel,
            Some("helper_parse"),
            1,
            6,
            "fn helper_parse(text: &str) -> bool {\n    !text.is_empty()\n}\n".to_string(),
            "helper_parse fn text bool sharedtoken".to_string(),
        ),
        make_piece_input(
            helper_rel,
            Some("helper_format"),
            8,
            12,
            "fn helper_format() -> String {\n    String::new()\n}\n".to_string(),
            "helper_format fn String format".to_string(),
        ),
    ];
    vec![
        (make_file_record(policy_rel, "policy", 100), policy_pieces),
        (make_file_record(util_rel, "util", 200), util_pieces),
        (make_file_record(helper_rel, "helper", 300), helper_pieces),
    ]
}

#[derive(Debug, PartialEq, Eq)]
struct RebuildState {
    all_files: Vec<FileRecord>,
    file_lookups: Vec<(String, Option<FileRecord>)>,
    outlines: Vec<(String, Vec<PieceInfo>)>,
    name_results: Vec<NameSearchResult>,
    word_results: Vec<Vec<Piece>>,
}

fn capture_rebuild_state<S: IndexStore>(store: &S) -> RebuildState {
    let all_files = store.all_files().expect("all_files");
    let rels = [
        "src/policy.rs",
        "src/util.rs",
        "nested/helpers.rs",
        "missing.rs",
    ];
    let file_lookups = rels
        .iter()
        .map(|rel| ((*rel).to_string(), store.file(rel).expect("file lookup")))
        .collect();
    let outlines = rels
        .iter()
        .map(|rel| {
            (
                (*rel).to_string(),
                store.outline(rel).expect("outline lookup"),
            )
        })
        .collect();
    let default = Scope::default();
    let name_results = vec![
        store
            .find_name("PolicyEngine::evaluate", &default, 5, 5)
            .expect("exact full name lookup"),
        store
            .find_name("parse_header", &default, 5, 5)
            .expect("exact short name lookup"),
        store
            .find_name("parse", &default, 5, 5)
            .expect("partial name lookup"),
        store
            .find_name(
                "policy",
                &Scope {
                    path_prefix: Some("nested/".to_string()),
                    language: None,
                    kind: None,
                },
                5,
                5,
            )
            .expect("scoped missing name lookup"),
    ];
    let src_scope = Scope {
        path_prefix: Some("src/".to_string()),
        language: None,
        kind: None,
    };
    let word_results = vec![
        store
            .search_words(&["sharedtoken".to_string()], &default, 10)
            .expect("shared word search"),
        store
            .search_words(&["sharedtoken".to_string()], &src_scope, 10)
            .expect("scoped word search"),
        store
            .search_words(
                &["module".to_string(), "constants".to_string()],
                &default,
                10,
            )
            .expect("two-term word search"),
        store
            .search_words(&["nonexistentterm".to_string()], &default, 10)
            .expect("missing word search"),
        store
            .search_words(&[], &default, 10)
            .expect("empty word search"),
    ];
    RebuildState {
        all_files,
        file_lookups,
        outlines,
        name_results,
        word_results,
    }
}
