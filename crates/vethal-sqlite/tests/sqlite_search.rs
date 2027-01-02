//! SQLite integration tests for safe FTS5 search queries.

use std::sync::{Arc, Barrier};

use vethal_core::domain::{FileRecord, MatchTier, Piece, PieceInfo, PieceInput, Scope};
use vethal_core::store::IndexStore;
use vethal_sqlite::SqliteIndexStore;

mod support;
use support::TestDir;

fn open_store(dir: &TestDir) -> SqliteIndexStore {
    SqliteIndexStore::open(dir.path().join("index-v1.db"), "/project/vethal")
        .expect("open SQLite store")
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
    kind: &str,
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
            chunk_kind: kind.to_string(),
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

fn as_piece(input: &PieceInput) -> Piece {
    Piece {
        info: input.info.clone(),
        code: input.code.clone(),
    }
}

fn insert_file(store: &SqliteIndexStore, rel_path: &str, pieces: &[PieceInput], marker: &str) {
    store
        .replace_file(&file_record(rel_path, marker, 1), pieces)
        .expect("insert indexed test file");
}

struct CoreFixture {
    evaluate: PieceInput,
    foo_bar: PieceInput,
    flags: PieceInput,
}

fn seed_core_fixture(store: &SqliteIndexStore) -> CoreFixture {
    let policy_rel = "src/policy.rs";
    let evaluate = piece(
        policy_rel,
        Some("PolicyEngine::evaluate"),
        "method",
        10,
        14,
        "fn evaluate(&self) -> bool {\n    self.allowed()\n}\n",
        "PolicyEngine evaluate fn evaluate self allowed policy",
    );
    let policy_new = piece(
        policy_rel,
        Some("PolicyEngine::new"),
        "method",
        1,
        4,
        "fn new() -> Self {\n    Self\n}\n",
        "PolicyEngine new fn policy",
    );
    let a_b = piece(
        policy_rel,
        Some("A::b"),
        "function",
        20,
        22,
        "fn b() {}\n",
        "A b fn",
    );
    let foo_bar = piece(
        policy_rel,
        Some("foo\"bar"),
        "function",
        25,
        27,
        "fn foo_bar() {}\n",
        "foo bar fn",
    );
    let cafe_run = piece(
        policy_rel,
        Some("caf\u{00e9}::run"),
        "function",
        30,
        32,
        "fn run() {}\n",
        "caf\u{00e9} run fn",
    );
    let type_ab = piece(
        policy_rel,
        Some("Type::ab"),
        "method",
        40,
        42,
        "fn ab() {}\n",
        "Type ab fn",
    );
    let alphabet_go = piece(
        policy_rel,
        Some("Alphabet::go"),
        "method",
        45,
        47,
        "fn go() {}\n",
        "Alphabet go fn",
    );
    insert_file(
        store,
        policy_rel,
        &[
            evaluate.clone(),
            policy_new,
            a_b,
            foo_bar.clone(),
            cafe_run,
            type_ab,
            alphabet_go,
        ],
        "policy-v1",
    );

    let operators_rel = "src/operators.rs";
    let flags = piece(
        operators_rel,
        Some("Operator::flags"),
        "function",
        1,
        3,
        "fn flags() {}\n",
        "NOT -flag a*b operator flags",
    );
    let wildcard = piece(
        operators_rel,
        Some("Operator::wildcard"),
        "function",
        5,
        7,
        "fn wildcard() {}\n",
        "*wildcard* operator wildcard",
    );
    let not_thing = piece(
        operators_rel,
        Some("NOT::thing"),
        "function",
        10,
        12,
        "fn thing() {}\n",
        "NOT thing fn",
    );
    insert_file(
        store,
        operators_rel,
        &[flags.clone(), wildcard, not_thing],
        "operators-v1",
    );

    CoreFixture {
        evaluate,
        foo_bar,
        flags,
    }
}

#[test]
fn search_words_escapes_punctuation_and_returns_code() {
    let dir = TestDir::new("vethal-sqlite", "search-words-escape");
    let store = open_store(&dir);
    let fixture = seed_core_fixture(&store);
    let scope = Scope::default();

    let results = store
        .search_words(&["PolicyEngine::evaluate".to_string()], &scope, 10)
        .expect("search words with :: path");
    assert_eq!(results, vec![as_piece(&fixture.evaluate)]);

    let results = store
        .search_words(&["foo\"bar".to_string()], &scope, 10)
        .expect("search words with internal quote");
    assert_eq!(results, vec![as_piece(&fixture.foo_bar)]);

    let results = store
        .search_words(
            &["NOT".to_string(), "-flag".to_string(), "a*b".to_string()],
            &scope,
            10,
        )
        .expect("search words with FTS operators and punctuation");
    assert_eq!(results, vec![as_piece(&fixture.flags)]);

    let policy_scope = Scope {
        path_prefix: Some("src/policy.rs".to_string()),
        ..Scope::default()
    };
    let results = store
        .search_words(&["A::b".to_string()], &policy_scope, 10)
        .expect("search words with A::b");
    assert_eq!(results.len(), 1);
    assert_eq!(results[0].info.symbol_name.as_deref(), Some("A::b"));
    assert_eq!(results[0].code, "fn b() {}\n");

    let results = store
        .search_words(&["*wildcard*".to_string()], &scope, 10)
        .expect("search words with wildcard punctuation");
    assert_eq!(results.len(), 1);
    assert_eq!(
        results[0].info.symbol_name.as_deref(),
        Some("Operator::wildcard")
    );
    assert_eq!(results[0].code, "fn wildcard() {}\n");
}

#[test]
fn search_words_returns_empty_for_empty_terms_whitespace_or_zero_limit() {
    let dir = TestDir::new("vethal-sqlite", "search-words-empty");
    let store = open_store(&dir);
    seed_core_fixture(&store);
    let scope = Scope::default();

    assert_eq!(
        store.search_words(&[], &scope, 10).expect("empty terms"),
        Vec::new()
    );
    assert_eq!(
        store
            .search_words(&["   ".to_string()], &scope, 10)
            .expect("whitespace-only terms"),
        Vec::new()
    );
    assert_eq!(
        store
            .search_words(&["PolicyEngine::evaluate".to_string()], &scope, 0)
            .expect("zero limit"),
        Vec::new()
    );
}

#[test]
fn search_words_orders_by_bm25_weights_then_path_and_line() {
    let dir = TestDir::new("vethal-sqlite", "search-words-order");
    let store = open_store(&dir);

    let path_rel = "src/needle.rs";
    let path_piece = piece(
        path_rel,
        Some("PathPiece::run"),
        "function",
        1,
        2,
        "fn run() {}\n",
        "PathPiece run",
    );
    let name_rel = "src/name.rs";
    let name_piece = piece(
        name_rel,
        Some("Needle::run"),
        "function",
        1,
        2,
        "fn run() {}\n",
        "NamePiece run",
    );
    let code_rel = "src/code.rs";
    let code_piece = piece(
        code_rel,
        Some("CodePiece::run"),
        "function",
        1,
        2,
        "fn run() { need() }\n",
        "CodePiece run needle",
    );
    insert_file(&store, path_rel, &[path_piece], "path");
    insert_file(&store, name_rel, &[name_piece], "name");
    insert_file(&store, code_rel, &[code_piece], "code");

    let order: Vec<String> = store
        .search_words(&["needle".to_string()], &Scope::default(), 10)
        .expect("weighted search")
        .into_iter()
        .map(|piece| piece.info.rel_path)
        .collect();
    assert_eq!(order, vec!["src/name.rs", "src/needle.rs", "src/code.rs"]);

    let shared_right = "src/shared_b.rs";
    let shared_left = "src/shared_a.rs";
    let shared_piece = |rel: &str, line: u32, body: &str| {
        piece(
            rel,
            Some("Shared::share"),
            "function",
            line,
            line + 1,
            body,
            "shared share",
        )
    };
    let shared_a = shared_piece(shared_left, 5, "fn share_a() {}\n");
    let shared_b_first = shared_piece(shared_right, 10, "fn share_b() {}\n");
    let shared_b_second = shared_piece(shared_right, 30, "fn share_c() {}\n");
    insert_file(
        &store,
        shared_right,
        &[shared_b_first, shared_b_second],
        "shared-b",
    );
    insert_file(&store, shared_left, &[shared_a], "shared-a");

    let order: Vec<(String, u32)> = store
        .search_words(&["shared".to_string()], &Scope::default(), 10)
        .expect("tie-break search")
        .into_iter()
        .map(|piece| (piece.info.rel_path, piece.info.start_line))
        .collect();
    assert_eq!(
        order,
        vec![
            ("src/shared_a.rs".to_string(), 5),
            ("src/shared_b.rs".to_string(), 10),
            ("src/shared_b.rs".to_string(), 30),
        ]
    );
}

#[test]
fn search_words_applies_limit_path_prefix_and_nfc_normalization() {
    let dir = TestDir::new("vethal-sqlite", "search-words-scope");
    let store = open_store(&dir);
    seed_core_fixture(&store);

    let shared_right = "src/shared_b.rs";
    let shared_left = "src/shared_a.rs";
    let shared_a = piece(
        shared_left,
        Some("Shared::share"),
        "function",
        1,
        2,
        "fn share_a() {}\n",
        "shared share",
    );
    let shared_b_one = piece(
        shared_right,
        Some("Shared::share"),
        "function",
        10,
        11,
        "fn share_b() {}\n",
        "shared share",
    );
    let shared_b_two = piece(
        shared_right,
        Some("Shared::share"),
        "function",
        30,
        31,
        "fn share_c() {}\n",
        "shared share",
    );
    insert_file(
        &store,
        shared_right,
        &[shared_b_one, shared_b_two],
        "shared-b",
    );
    insert_file(&store, shared_left, &[shared_a], "shared-a");

    let scoped = Scope {
        path_prefix: Some("src/shared_b.rs".to_string()),
        ..Scope::default()
    };
    let results = store
        .search_words(&["shared".to_string()], &scoped, 10)
        .expect("scoped search");
    assert_eq!(results.len(), 2);
    assert!(
        results
            .iter()
            .all(|piece| piece.info.rel_path == shared_right)
    );

    let limited = store
        .search_words(&["shared".to_string()], &Scope::default(), 2)
        .expect("limited search");
    assert_eq!(limited.len(), 2);
    assert_eq!(limited[0].info.rel_path, shared_left);

    let decomposed = "cafe\u{0301}";
    let results = store
        .search_words(&[decomposed.to_string()], &Scope::default(), 10)
        .expect("NFC query search");
    assert_eq!(results.len(), 1);
    assert_eq!(
        results[0].info.symbol_name.as_deref(),
        Some("caf\u{00e9}::run")
    );
    assert_eq!(results[0].code, "fn run() {}\n");
}

#[test]
fn find_name_tiers_stop_at_first_match_and_skip_short_trigram() {
    let dir = TestDir::new("vethal-sqlite", "find-name-tiers");
    let store = open_store(&dir);
    let fixture = seed_core_fixture(&store);
    let scope = Scope::default();

    let exact_full = store
        .find_name("PolicyEngine::evaluate", &scope, 5, 5)
        .expect("exact full");
    assert_eq!(exact_full.tier, MatchTier::ExactFull);
    assert_eq!(exact_full.total_matches, 1);
    assert_eq!(exact_full.top_pieces, vec![as_piece(&fixture.evaluate)]);
    assert!(exact_full.overflow.is_empty());
    assert!(exact_full.other_names.is_empty());
    assert_eq!(exact_full.other_names_more, 0);

    let exact_short = store
        .find_name("evaluate", &scope, 5, 5)
        .expect("exact short");
    assert_eq!(exact_short.tier, MatchTier::ExactShort);
    assert_eq!(exact_short.total_matches, 1);
    assert_eq!(exact_short.top_pieces, vec![as_piece(&fixture.evaluate)]);

    let partial = store.find_name("evalu", &scope, 5, 5).expect("partial");
    assert_eq!(partial.tier, MatchTier::PartialName);
    assert_eq!(partial.total_matches, 1);
    assert_eq!(partial.top_pieces, vec![as_piece(&fixture.evaluate)]);

    let missing = store
        .find_name("PolicyEngine::missing", &scope, 5, 5)
        .expect("missing");
    assert_eq!(missing.total_matches, 0);
    assert!(missing.top_pieces.is_empty());
    assert!(missing.overflow.is_empty());

    for blank in ["", "   \t"] {
        let empty = store.find_name(blank, &scope, 5, 5).expect("blank name");
        assert_eq!(empty.total_matches, 0);
        assert!(empty.top_pieces.is_empty());
        assert!(empty.overflow.is_empty());
    }

    let two_chars = store.find_name("ab", &scope, 5, 5).expect("two-char exact");
    assert_eq!(two_chars.tier, MatchTier::ExactShort);
    assert_eq!(two_chars.total_matches, 1);
    assert_eq!(
        two_chars.top_pieces[0].info.symbol_name.as_deref(),
        Some("Type::ab")
    );
    assert_eq!(two_chars.top_pieces[0].code, "fn ab() {}\n");

    let two_chars_partial_skipped = store
        .find_name("et", &scope, 5, 5)
        .expect("two-char skips trigram without error");
    assert_eq!(two_chars_partial_skipped.total_matches, 0);
    assert!(two_chars_partial_skipped.top_pieces.is_empty());

    let three_chars_partial = store
        .find_name("Alp", &scope, 5, 5)
        .expect("three-char trigram");
    assert_eq!(three_chars_partial.tier, MatchTier::PartialName);
    assert_eq!(three_chars_partial.total_matches, 1);
    assert_eq!(
        three_chars_partial.top_pieces[0]
            .info
            .symbol_name
            .as_deref(),
        Some("Alphabet::go")
    );
}

#[test]
fn find_name_handles_quotes_punctuation_and_operators_without_syntax_errors() {
    let dir = TestDir::new("vethal-sqlite", "find-name-punctuation");
    let store = open_store(&dir);
    let fixture = seed_core_fixture(&store);
    let scope = Scope::default();

    let a_b = store.find_name("A::b", &scope, 5, 5).expect("A::b");
    assert_eq!(a_b.tier, MatchTier::ExactFull);
    assert_eq!(a_b.total_matches, 1);
    assert_eq!(a_b.top_pieces[0].code, "fn b() {}\n");

    let quoted = store
        .find_name("  foo\"bar  ", &scope, 5, 5)
        .expect("quoted symbol");
    assert_eq!(quoted.tier, MatchTier::ExactFull);
    assert_eq!(quoted.total_matches, 1);
    assert_eq!(quoted.top_pieces, vec![as_piece(&fixture.foo_bar)]);

    let partial_not = store.find_name("NOT", &scope, 5, 5).expect("partial NOT");
    assert_eq!(partial_not.tier, MatchTier::PartialName);
    assert_eq!(partial_not.total_matches, 1);
    assert_eq!(
        partial_not.top_pieces[0].info.symbol_name.as_deref(),
        Some("NOT::thing")
    );

    for query in ["-flag", "*wildcard*", "a*b", "OR", "AND"] {
        store
            .find_name(query, &scope, 5, 5)
            .unwrap_or_else(|error| panic!("find_name({query:?}) failed: {error}"));
    }
}

#[test]
fn find_name_reports_total_overflow_and_applies_limits() {
    let dir = TestDir::new("vethal-sqlite", "find-name-overflow");
    let store = open_store(&dir);
    let scope = Scope::default();

    let shared_right = "src/shared_b.rs";
    let shared_left = "src/shared_a.rs";
    let shared_a = piece(
        shared_left,
        Some("Shared::share"),
        "function",
        1,
        2,
        "fn share_a() {}\n",
        "shared share",
    );
    let shared_b_one = piece(
        shared_right,
        Some("Shared::share"),
        "function",
        10,
        11,
        "fn share_b() {}\n",
        "shared share",
    );
    let shared_b_two = piece(
        shared_right,
        Some("Shared::share"),
        "function",
        30,
        31,
        "fn share_c() {}\n",
        "shared share",
    );
    insert_file(
        &store,
        shared_right,
        &[shared_b_one.clone(), shared_b_two.clone()],
        "shared-b",
    );
    insert_file(
        &store,
        shared_left,
        std::slice::from_ref(&shared_a),
        "shared-a",
    );

    let result = store
        .find_name("share", &scope, 1, 1)
        .expect("limited find_name");
    assert_eq!(result.tier, MatchTier::ExactShort);
    assert_eq!(result.total_matches, 3);
    assert_eq!(result.top_pieces, vec![as_piece(&shared_a)]);
    assert_eq!(result.overflow, vec![shared_b_one.info.clone()]);

    let no_code = store
        .find_name("share", &scope, 0, 2)
        .expect("overflow only");
    assert_eq!(no_code.total_matches, 3);
    assert!(no_code.top_pieces.is_empty());
    assert_eq!(
        no_code.overflow,
        vec![shared_a.info.clone(), shared_b_one.info.clone()]
    );

    let no_overflow = store.find_name("share", &scope, 2, 0).expect("code only");
    assert_eq!(no_overflow.total_matches, 3);
    assert_eq!(
        no_overflow.top_pieces,
        vec![as_piece(&shared_a), as_piece(&shared_b_one)]
    );
    assert!(no_overflow.overflow.is_empty());

    let no_lists = store.find_name("share", &scope, 0, 0).expect("count only");
    assert_eq!(no_lists.tier, MatchTier::ExactShort);
    assert_eq!(no_lists.total_matches, 3);
    assert!(no_lists.top_pieces.is_empty());
    assert!(no_lists.overflow.is_empty());
}

#[test]
fn find_name_applies_path_prefix_scope_inside_each_tier() {
    let dir = TestDir::new("vethal-sqlite", "find-name-scope");
    let store = open_store(&dir);
    seed_core_fixture(&store);

    let scoped = Scope {
        path_prefix: Some("src/operators".to_string()),
        ..Scope::default()
    };
    let excluded = store
        .find_name("PolicyEngine::evaluate", &scoped, 5, 5)
        .expect("scoped exact full");
    assert_eq!(excluded.total_matches, 0);
    assert!(excluded.top_pieces.is_empty());

    let partial_scope = Scope {
        path_prefix: Some("src/pol".to_string()),
        ..Scope::default()
    };
    let included = store
        .find_name("evalu", &partial_scope, 5, 5)
        .expect("scoped partial");
    assert_eq!(included.tier, MatchTier::PartialName);
    assert_eq!(included.total_matches, 1);
    assert_eq!(included.top_pieces[0].info.rel_path, "src/policy.rs");
}

#[test]
fn find_name_normalizes_query_to_nfc_for_exact_matching() {
    let dir = TestDir::new("vethal-sqlite", "find-name-nfc");
    let store = open_store(&dir);
    seed_core_fixture(&store);

    let decomposed = "cafe\u{0301}::run";
    let result = store
        .find_name(decomposed, &Scope::default(), 5, 5)
        .expect("NFC exact full");
    assert_eq!(result.tier, MatchTier::ExactFull);
    assert_eq!(result.total_matches, 1);
    assert_eq!(
        result.top_pieces[0].info.symbol_name.as_deref(),
        Some("caf\u{00e9}::run")
    );
    assert_eq!(result.top_pieces[0].code, "fn run() {}\n");
}

#[test]
fn nul_bytes_return_no_matches_without_sqlite_errors() {
    let dir = TestDir::new("vethal-sqlite", "search-nul");
    let store = open_store(&dir);
    seed_core_fixture(&store);
    let scope = Scope::default();

    assert!(
        store
            .search_words(&["foo\0bar".to_string()], &scope, 10)
            .expect("NUL in words")
            .is_empty()
    );
    assert!(
        store
            .search_words(
                &["PolicyEngine".to_string(), "foo\0bar".to_string()],
                &scope,
                10,
            )
            .expect("NUL mixed with valid word")
            .is_empty()
    );

    let exact = store.find_name("foo\0bar", &scope, 5, 5).expect("NUL name");
    assert_eq!(exact.total_matches, 0);
    assert!(exact.top_pieces.is_empty());

    let partial = store
        .find_name("PolicyEngine::\0evaluate", &scope, 5, 5)
        .expect("NUL partial name");
    assert_eq!(partial.total_matches, 0);
    assert!(partial.top_pieces.is_empty());
}

#[test]
fn find_name_reads_all_tiers_from_one_consistent_snapshot() {
    let dir = TestDir::new("vethal-sqlite", "find-name-snapshot");
    let store = Arc::new(open_store(&dir));
    let rel = "src/race.rs";
    let old_piece = piece(
        rel,
        Some("Race::target"),
        "function",
        1,
        2,
        "fn old_target() {}\n",
        "Race target fn",
    );
    let new_piece = piece(
        rel,
        Some("target"),
        "function",
        1,
        2,
        "fn new_target() {}\n",
        "target fn",
    );
    let old_code = old_piece.code.clone();
    let new_code = new_piece.code.clone();
    store
        .replace_file(
            &file_record(rel, "old", 1),
            std::slice::from_ref(&old_piece),
        )
        .expect("seed old generation");

    let barrier = Arc::new(Barrier::new(2));
    let writer_store = Arc::clone(&store);
    let writer_barrier = Arc::clone(&barrier);
    let old_file = file_record(rel, "old", 1);
    let new_file = file_record(rel, "new", 2);
    let writer = std::thread::spawn(move || {
        writer_barrier.wait();
        for round in 0..600u32 {
            let (file, input) = if round % 2 == 0 {
                (&new_file, &new_piece)
            } else {
                (&old_file, &old_piece)
            };
            writer_store
                .replace_file(file, std::slice::from_ref(input))
                .expect("replace during concurrent find_name");
        }
    });

    barrier.wait();
    let mut checks = 0usize;
    while !writer.is_finished() || checks < 50 {
        let result = store
            .find_name("target", &Scope::default(), 1, 0)
            .expect("concurrent find_name");
        assert_eq!(result.total_matches, 1, "one piece per generation");
        assert_eq!(result.top_pieces.len(), 1);
        let code = result.top_pieces[0].code.as_str();
        match result.tier {
            MatchTier::ExactFull => {
                assert_eq!(code, new_code, "ExactFull must return the new generation")
            }
            MatchTier::ExactShort => {
                assert_eq!(code, old_code, "ExactShort must return the old generation")
            }
            other => panic!("unexpected tier {other:?}"),
        }
        checks += 1;
    }
    writer.join().expect("writer thread finished");
    assert!(checks >= 50);
}

#[test]
fn find_name_overflow_does_not_require_code_bodies() {
    let dir = TestDir::new("vethal-sqlite", "find-name-overflow-bodies");
    let store = open_store(&dir);
    let scope = Scope::default();
    let shared_right = "src/shared_b.rs";
    let shared_left = "src/shared_a.rs";
    let shared_a = piece(
        shared_left,
        Some("Shared::share"),
        "function",
        1,
        2,
        "fn share_a() {}\n",
        "shared share",
    );
    let shared_b_one = piece(
        shared_right,
        Some("Shared::share"),
        "function",
        10,
        11,
        "fn share_b() {}\n",
        "shared share",
    );
    let shared_b_two = piece(
        shared_right,
        Some("Shared::share"),
        "function",
        30,
        31,
        "fn share_c() {}\n",
        "shared share",
    );
    insert_file(
        &store,
        shared_right,
        &[shared_b_one.clone(), shared_b_two.clone()],
        "shared-b",
    );
    insert_file(
        &store,
        shared_left,
        std::slice::from_ref(&shared_a),
        "shared-a",
    );

    let conn = rusqlite::Connection::open(dir.path().join("index-v1.db"))
        .expect("open raw test connection");
    let delete_body = |start_line: u32| {
        let deleted = conn
            .execute(
                "DELETE FROM chunk_bodies
                 WHERE chunk_id IN (
                     SELECT c.chunk_id
                     FROM chunks c
                     JOIN files f ON f.file_id = c.file_id
                     WHERE f.rel_path IN (?1, ?2) AND c.start_line = ?3
                 )",
                rusqlite::params![shared_left, shared_right, start_line],
            )
            .expect("delete code body");
        assert_eq!(deleted, 1, "deleted body at line {start_line}");
    };
    delete_body(10);
    delete_body(30);

    let result = store
        .find_name("share", &scope, 1, 2)
        .expect("overflow without bodies");
    assert_eq!(result.total_matches, 3);
    assert_eq!(result.overflow.len(), 2);
    assert_eq!(
        result
            .overflow
            .iter()
            .map(|info| info.start_line)
            .collect::<Vec<_>>(),
        vec![10, 30]
    );
    assert_eq!(
        result.top_pieces[0].info.symbol_name.as_deref(),
        Some("Shared::share")
    );
    assert_eq!(result.top_pieces[0].info.rel_path, shared_left);
    assert_eq!(result.top_pieces[0].info.start_line, 1);

    delete_body(1);
    let no_code = store
        .find_name("share", &scope, 0, 5)
        .expect("metadata-only list without any bodies");
    assert_eq!(no_code.total_matches, 3);
    assert!(no_code.top_pieces.is_empty());
    assert_eq!(no_code.overflow.len(), 3);
}

#[test]
fn find_name_exact_full_ranks_by_bm25_before_path() {
    let dir = TestDir::new("vethal-sqlite", "find-name-exact-full-bm25");
    let store = open_store(&dir);
    let early_rel = "src/a.rs";
    let late_rel = "src/z/needle.rs";
    let early = piece(
        early_rel,
        Some("needle"),
        "function",
        1,
        2,
        "fn needle() {}\n",
        "needle fn",
    );
    let late = piece(
        late_rel,
        Some("needle"),
        "function",
        1,
        2,
        "fn needle() {}\n",
        "needle fn",
    );
    insert_file(&store, early_rel, &[early], "early");
    insert_file(&store, late_rel, &[late], "late");

    let result = store
        .find_name("needle", &Scope::default(), 5, 5)
        .expect("exact full bm25");
    assert_eq!(result.tier, MatchTier::ExactFull);
    assert_eq!(result.total_matches, 2);
    let paths: Vec<&str> = result
        .top_pieces
        .iter()
        .map(|piece| piece.info.rel_path.as_str())
        .collect();
    assert_eq!(
        paths,
        vec![late_rel, early_rel],
        "higher BM25 match must rank before alphabetically earlier path"
    );
}

#[test]
fn find_name_exact_short_ranks_by_bm25_before_path() {
    let dir = TestDir::new("vethal-sqlite", "find-name-exact-short-bm25");
    let store = open_store(&dir);
    let early_rel = "src/a.rs";
    let late_rel = "src/z/new.rs";
    let early = piece(
        early_rel,
        Some("Alpha::new"),
        "method",
        1,
        2,
        "fn new() {}\n",
        "Alpha new fn",
    );
    let late = piece(
        late_rel,
        Some("Zeta::new"),
        "method",
        1,
        2,
        "fn new() {}\n",
        "Zeta new fn",
    );
    insert_file(&store, early_rel, &[early], "early");
    insert_file(&store, late_rel, &[late], "late");

    let result = store
        .find_name("new", &Scope::default(), 5, 5)
        .expect("exact short bm25");
    assert_eq!(result.tier, MatchTier::ExactShort);
    assert_eq!(result.total_matches, 2);
    let paths: Vec<&str> = result
        .top_pieces
        .iter()
        .map(|piece| piece.info.rel_path.as_str())
        .collect();
    assert_eq!(
        paths,
        vec![late_rel, early_rel],
        "higher BM25 match must rank before alphabetically earlier path"
    );
}

#[test]
fn find_name_partial_name_ranks_by_bm25_before_path() {
    let dir = TestDir::new("vethal-sqlite", "find-name-partial-bm25");
    let store = open_store(&dir);
    let early_rel = "src/a.rs";
    let late_rel = "src/z/parse.rs";
    let early = piece(
        early_rel,
        Some("parse_one"),
        "function",
        1,
        2,
        "fn parse_one() {}\n",
        "parse_one parse one fn",
    );
    let late = piece(
        late_rel,
        Some("parse_two"),
        "function",
        1,
        2,
        "fn parse_two() {}\n",
        "parse_two parse two fn",
    );
    insert_file(&store, early_rel, &[early], "early");
    insert_file(&store, late_rel, &[late], "late");

    let result = store
        .find_name("parse", &Scope::default(), 5, 5)
        .expect("partial name bm25");
    assert_eq!(result.tier, MatchTier::PartialName);
    assert_eq!(result.total_matches, 2);
    let paths: Vec<&str> = result
        .top_pieces
        .iter()
        .map(|piece| piece.info.rel_path.as_str())
        .collect();
    assert_eq!(
        paths,
        vec![late_rel, early_rel],
        "higher BM25 partial match must rank before alphabetically earlier path"
    );
}

#[test]
fn find_name_preserves_unscored_exact_matches_after_scored_matches() {
    let dir = TestDir::new("vethal-sqlite", "find-name-unscored");
    let store = open_store(&dir);
    let early_rel = "src/a.rs";
    let late_rel = "src/z.rs";
    let early = piece(
        early_rel,
        Some("Alpha::new"),
        "method",
        1,
        2,
        "fn new() {}\n",
        "Alpha new fn",
    );
    let late = piece(
        late_rel,
        Some("Zeta::new"),
        "method",
        1,
        2,
        "fn new() {}\n",
        "Zeta new fn",
    );
    insert_file(&store, early_rel, &[early], "early");
    insert_file(&store, late_rel, &[late], "late");
    let conn = rusqlite::Connection::open(dir.path().join("index-v1.db"))
        .expect("open raw test connection");
    let deleted = conn
        .execute(
            "DELETE FROM chunks_fts
             WHERE rowid = (
                 SELECT c.chunk_id
                 FROM chunks c
                 JOIN files f ON f.file_id = c.file_id
                 WHERE f.rel_path = ?1
                 LIMIT 1
             )",
            rusqlite::params![early_rel],
        )
        .expect("remove one chunks_fts hit");
    assert_eq!(deleted, 1);

    let result = store
        .find_name("new", &Scope::default(), 5, 5)
        .expect("unscored exact short");
    assert_eq!(result.tier, MatchTier::ExactShort);
    assert_eq!(result.total_matches, 2);
    assert_eq!(result.top_pieces.len(), 2);
    let paths: Vec<&str> = result
        .top_pieces
        .iter()
        .map(|piece| piece.info.rel_path.as_str())
        .collect();
    assert_eq!(
        paths,
        vec![late_rel, early_rel],
        "FTS-scored exact match ranks first and the unscored exact match is preserved (NULLS LAST)"
    );
}

#[test]
fn find_name_lists_distinct_other_names_with_bm25_representative_and_counts() {
    let dir = TestDir::new("vethal-sqlite", "find-name-other-names");
    let store = open_store(&dir);
    let main_rel = "src/main.rs";
    let parse_low = piece(
        main_rel,
        Some("parse_low"),
        "function",
        1,
        2,
        "fn parse_low() {}\n",
        "parse_low parse low fn",
    );
    let parse_low_a_main = piece(
        main_rel,
        Some("parse_low_a"),
        "function",
        10,
        11,
        "fn parse_low_a() { parse_low(); }\n",
        "parse_low_a parse low a parse_low call",
    );
    let parse_low_a_aaa = piece(
        "src/aaa.rs",
        Some("parse_low_a"),
        "function",
        1,
        2,
        "fn parse_low_a() {}\n",
        "parse_low_a parse low a fn",
    );
    let mut main_pieces = vec![parse_low, parse_low_a_main];
    for (index, suffix) in ['b', 'c', 'd', 'e', 'f', 'g'].into_iter().enumerate() {
        let symbol = format!("parse_low_{suffix}");
        let start_line = 20 + (index as u32) * 10;
        let code = format!("fn {symbol}() {{}}\n");
        let tokenized = format!("parse_low_{suffix} parse low {suffix} fn");
        main_pieces.push(piece(
            main_rel,
            Some(&symbol),
            "function",
            start_line,
            start_line + 1,
            &code,
            &tokenized,
        ));
    }
    insert_file(&store, main_rel, &main_pieces, "main");
    insert_file(&store, "src/aaa.rs", &[parse_low_a_aaa], "aaa");

    let result = store
        .find_name("parse_low", &Scope::default(), 5, 5)
        .expect("other names with duplicate");
    assert_eq!(result.tier, MatchTier::ExactFull);
    assert_eq!(result.total_matches, 1);
    assert_eq!(result.top_pieces.len(), 1);
    assert_eq!(
        result.top_pieces[0].info.symbol_name.as_deref(),
        Some("parse_low")
    );
    assert_eq!(result.other_names.len(), 5);
    assert_eq!(result.other_names_more, 2);
    let names: Vec<&str> = result
        .other_names
        .iter()
        .map(|info| info.symbol_name.as_deref().expect("named other piece"))
        .collect();
    assert_eq!(
        names,
        vec![
            "parse_low_a",
            "parse_low_b",
            "parse_low_c",
            "parse_low_d",
            "parse_low_e"
        ]
    );
    assert_eq!(
        result.other_names[0].rel_path, main_rel,
        "higher-BM25 duplicate must represent parse_low_a"
    );
    assert_eq!(result.other_names[0].start_line, 10);
    assert!(
        result
            .other_names
            .iter()
            .all(|info| info.symbol_name.as_deref() != Some("parse_low")),
        "the winning exact symbol must not appear in other_names"
    );
}

#[test]
fn find_name_other_names_respects_scope_and_list_limit() {
    let dir = TestDir::new("vethal-sqlite", "find-name-other-names-scope");
    let store = open_store(&dir);
    let main_rel = "src/main/parse.rs";
    let other_rel = "src/other/parse.rs";
    let main_pieces = vec![
        piece(
            main_rel,
            Some("parse_low"),
            "function",
            1,
            2,
            "fn parse_low() {}\n",
            "parse_low parse low fn",
        ),
        piece(
            main_rel,
            Some("parse_low_a"),
            "function",
            10,
            11,
            "fn parse_low_a() {}\n",
            "parse_low_a parse low a fn",
        ),
        piece(
            main_rel,
            Some("parse_low_b"),
            "function",
            20,
            21,
            "fn parse_low_b() {}\n",
            "parse_low_b parse low b fn",
        ),
        piece(
            main_rel,
            Some("parse_low_c"),
            "function",
            30,
            31,
            "fn parse_low_c() {}\n",
            "parse_low_c parse low c fn",
        ),
    ];
    let other_pieces = vec![
        piece(
            other_rel,
            Some("parse_low"),
            "function",
            1,
            2,
            "fn parse_low_other() {}\n",
            "parse_low parse low other fn",
        ),
        piece(
            other_rel,
            Some("parse_low_d"),
            "function",
            10,
            11,
            "fn parse_low_d() {}\n",
            "parse_low_d parse low d fn",
        ),
        piece(
            other_rel,
            Some("parse_low_e"),
            "function",
            20,
            21,
            "fn parse_low_e() {}\n",
            "parse_low_e parse low e fn",
        ),
    ];
    insert_file(&store, main_rel, &main_pieces, "main");
    insert_file(&store, other_rel, &other_pieces, "other");

    let scoped = Scope {
        path_prefix: Some("src/main".to_string()),
        ..Scope::default()
    };
    let limited = store
        .find_name("parse_low", &scoped, 5, 1)
        .expect("scoped limited other names");
    assert_eq!(limited.tier, MatchTier::ExactFull);
    assert_eq!(limited.total_matches, 1);
    assert_eq!(limited.top_pieces[0].info.rel_path, main_rel);
    assert_eq!(limited.other_names.len(), 1);
    assert_eq!(
        limited.other_names[0].symbol_name.as_deref(),
        Some("parse_low_a")
    );
    assert_eq!(limited.other_names[0].rel_path, main_rel);
    assert_eq!(limited.other_names_more, 2);

    let all_scoped = store
        .find_name("parse_low", &scoped, 5, 5)
        .expect("scoped all other names");
    let names: Vec<&str> = all_scoped
        .other_names
        .iter()
        .map(|info| info.symbol_name.as_deref().expect("named other"))
        .collect();
    assert_eq!(names, vec!["parse_low_a", "parse_low_b", "parse_low_c"]);
    assert!(all_scoped.other_names_more == 0);
    assert!(
        all_scoped
            .other_names
            .iter()
            .all(|info| info.rel_path == main_rel),
        "other_names must respect path_prefix scope"
    );

    let count_only_list = store
        .find_name("parse_low", &scoped, 5, 0)
        .expect("list_limit zero still counts other names");
    assert!(count_only_list.other_names.is_empty());
    assert_eq!(count_only_list.other_names_more, 3);

    let unscoped = store
        .find_name("parse_low", &Scope::default(), 5, 5)
        .expect("unscoped other names");
    assert_eq!(unscoped.total_matches, 2);
    let names: Vec<&str> = unscoped
        .other_names
        .iter()
        .map(|info| info.symbol_name.as_deref().expect("named other"))
        .collect();
    assert_eq!(
        names,
        vec![
            "parse_low_a",
            "parse_low_b",
            "parse_low_c",
            "parse_low_d",
            "parse_low_e"
        ]
    );
    assert_eq!(unscoped.other_names_more, 0);
}

#[test]
fn find_name_other_names_safely_escapes_punctuation_quotes_and_operators() {
    let dir = TestDir::new("vethal-sqlite", "find-name-other-names-escaping");
    let store = open_store(&dir);
    let rel = "src/punct.rs";
    let pieces = vec![
        piece(rel, Some("A::b"), "function", 1, 2, "fn b() {}\n", "A b fn"),
        piece(
            rel,
            Some("A::b_extra"),
            "function",
            5,
            6,
            "fn b_extra() {}\n",
            "A b extra fn",
        ),
        piece(
            rel,
            Some("foo\"bar"),
            "function",
            10,
            11,
            "fn foo_bar() {}\n",
            "foo bar fn",
        ),
        piece(
            rel,
            Some("foo\"bar_extra"),
            "function",
            15,
            16,
            "fn foo_bar_extra() {}\n",
            "foo bar extra fn",
        ),
        piece(rel, Some(":::"), "function", 20, 21, "fn p() {}\n", "p fn"),
        piece(
            rel,
            Some("Type::ab"),
            "method",
            25,
            26,
            "fn ab() {}\n",
            "Type ab fn",
        ),
        piece(
            rel,
            Some("Alphabet::go"),
            "method",
            30,
            31,
            "fn go() {}\n",
            "Alphabet go fn",
        ),
        piece(
            rel,
            Some("NOT::thing"),
            "function",
            35,
            36,
            "fn thing() {}\n",
            "NOT thing fn",
        ),
    ];
    insert_file(&store, rel, &pieces, "punct");

    let a_b = store
        .find_name("A::b", &Scope::default(), 5, 5)
        .expect("A::b exact with other names");
    assert_eq!(a_b.tier, MatchTier::ExactFull);
    assert_eq!(a_b.total_matches, 1);
    assert_eq!(a_b.other_names.len(), 1);
    assert_eq!(
        a_b.other_names[0].symbol_name.as_deref(),
        Some("A::b_extra")
    );
    assert_eq!(a_b.other_names_more, 0);

    let quoted = store
        .find_name("foo\"bar", &Scope::default(), 5, 5)
        .expect("quoted exact with other names");
    assert_eq!(quoted.tier, MatchTier::ExactFull);
    assert_eq!(quoted.total_matches, 1);
    assert_eq!(quoted.other_names.len(), 1);
    assert_eq!(
        quoted.other_names[0].symbol_name.as_deref(),
        Some("foo\"bar_extra")
    );
    assert_eq!(quoted.other_names_more, 0);

    let punctuation_only = store
        .find_name(":::", &Scope::default(), 5, 5)
        .expect("punctuation-only unscored exact");
    assert_eq!(punctuation_only.tier, MatchTier::ExactFull);
    assert_eq!(punctuation_only.total_matches, 1);
    assert_eq!(punctuation_only.top_pieces.len(), 1);
    assert_eq!(
        punctuation_only.top_pieces[0].info.symbol_name.as_deref(),
        Some(":::")
    );
    assert!(punctuation_only.other_names.is_empty());
    assert_eq!(punctuation_only.other_names_more, 0);

    let two_chars = store
        .find_name("ab", &Scope::default(), 5, 5)
        .expect("two-char query skips trigram other names");
    assert_eq!(two_chars.tier, MatchTier::ExactShort);
    assert_eq!(
        two_chars.top_pieces[0].info.symbol_name.as_deref(),
        Some("Type::ab")
    );
    assert!(
        two_chars.other_names.is_empty(),
        "queries shorter than 3 chars must skip trigram other_names even when names contain the query"
    );
    assert_eq!(two_chars.other_names_more, 0);

    let operator = store
        .find_name("NOT", &Scope::default(), 5, 5)
        .expect("operator query with other names");
    assert_eq!(operator.tier, MatchTier::PartialName);
    assert_eq!(operator.total_matches, 1);
    assert_eq!(operator.other_names_more, 0);
}

#[test]
fn find_name_reads_other_names_from_same_snapshot() {
    let dir = TestDir::new("vethal-sqlite", "find-name-other-names-snapshot");
    let store = Arc::new(open_store(&dir));
    let rel = "src/race.rs";
    let old_target = piece(
        rel,
        Some("target"),
        "function",
        1,
        2,
        "fn old_target() {}\n",
        "target fn",
    );
    let old_other = piece(
        rel,
        Some("target_alpha"),
        "function",
        10,
        11,
        "fn old_other() {}\n",
        "target alpha fn",
    );
    let new_target = piece(
        rel,
        Some("target"),
        "function",
        1,
        2,
        "fn new_target() {}\n",
        "target fn",
    );
    let new_other = piece(
        rel,
        Some("target_beta"),
        "function",
        10,
        11,
        "fn new_other() {}\n",
        "target beta fn",
    );
    let old_code = old_target.code.clone();
    let new_code = new_target.code.clone();
    store
        .replace_file(
            &file_record(rel, "old", 1),
            &[old_target.clone(), old_other.clone()],
        )
        .expect("seed old generation");

    let barrier = Arc::new(Barrier::new(2));
    let writer_store = Arc::clone(&store);
    let writer_barrier = Arc::clone(&barrier);
    let old_file = file_record(rel, "old", 1);
    let new_file = file_record(rel, "new", 2);
    let writer = std::thread::spawn(move || {
        writer_barrier.wait();
        for round in 0..600u32 {
            if round % 2 == 0 {
                writer_store
                    .replace_file(&new_file, &[new_target.clone(), new_other.clone()])
                    .expect("replace with new generation");
            } else {
                writer_store
                    .replace_file(&old_file, &[old_target.clone(), old_other.clone()])
                    .expect("replace with old generation");
            }
        }
    });

    barrier.wait();
    let mut checks = 0usize;
    while !writer.is_finished() || checks < 50 {
        let result = store
            .find_name("target", &Scope::default(), 1, 5)
            .expect("concurrent find_name with other names");
        assert_eq!(result.tier, MatchTier::ExactFull);
        assert_eq!(result.total_matches, 1);
        assert_eq!(result.top_pieces.len(), 1);
        let code = result.top_pieces[0].code.as_str();
        let other_names: Vec<&str> = result
            .other_names
            .iter()
            .map(|info| info.symbol_name.as_deref().expect("named other"))
            .collect();
        if code == old_code {
            assert_eq!(
                other_names,
                vec!["target_alpha"],
                "old code must come from the same snapshot as old other_names"
            );
        } else if code == new_code {
            assert_eq!(
                other_names,
                vec!["target_beta"],
                "new code must come from the same snapshot as new other_names"
            );
        } else {
            panic!("unexpected code body {code:?}");
        }
        assert_eq!(result.other_names_more, 0);
        checks += 1;
    }
    writer.join().expect("writer thread finished");
    assert!(checks >= 50);
}

#[test]
fn find_name_preserves_unscored_exact_full_matches_after_scored_matches() {
    let dir = TestDir::new("vethal-sqlite", "find-name-unscored-exact-full");
    let store = open_store(&dir);
    let early_rel = "src/a.rs";
    let late_rel = "src/z/needle.rs";
    let early = piece(
        early_rel,
        Some("needle"),
        "function",
        1,
        2,
        "fn needle() {}\n",
        "needle fn",
    );
    let late = piece(
        late_rel,
        Some("needle"),
        "function",
        1,
        2,
        "fn needle() {}\n",
        "needle fn",
    );
    insert_file(&store, early_rel, &[early], "early");
    insert_file(&store, late_rel, &[late], "late");
    let conn = rusqlite::Connection::open(dir.path().join("index-v1.db"))
        .expect("open raw test connection");
    let deleted = conn
        .execute(
            "DELETE FROM chunks_fts
             WHERE rowid = (
                 SELECT c.chunk_id
                 FROM chunks c
                 JOIN files f ON f.file_id = c.file_id
                 WHERE f.rel_path = ?1
                 LIMIT 1
             )",
            rusqlite::params![early_rel],
        )
        .expect("remove one chunks_fts hit");
    assert_eq!(deleted, 1);

    let result = store
        .find_name("needle", &Scope::default(), 5, 5)
        .expect("unscored exact full");
    assert_eq!(result.tier, MatchTier::ExactFull);
    assert_eq!(result.total_matches, 2);
    let paths: Vec<&str> = result
        .top_pieces
        .iter()
        .map(|piece| piece.info.rel_path.as_str())
        .collect();
    assert_eq!(
        paths,
        vec![late_rel, early_rel],
        "FTS-scored exact full match ranks first and the unscored match is preserved (NULLS LAST)"
    );
}

#[test]
fn find_name_partial_name_preserves_unscored_matches_after_scored_matches() {
    let dir = TestDir::new("vethal-sqlite", "find-name-unscored-partial");
    let store = open_store(&dir);
    let unscored_rel = "src/a.rs";
    let scored_rel = "src/z.rs";
    let unscored = piece(
        unscored_rel,
        Some("parser_new"),
        "function",
        1,
        2,
        "fn parser_new() {}\n",
        "parser_new parser new fn",
    );
    let scored = piece(
        scored_rel,
        Some("parse_one"),
        "function",
        1,
        2,
        "fn parse_one() {}\n",
        "parse_one parse one fn",
    );
    insert_file(&store, unscored_rel, &[unscored], "unscored");
    insert_file(&store, scored_rel, &[scored], "scored");

    let result = store
        .find_name("parse", &Scope::default(), 5, 5)
        .expect("partial tier scored and unscored matches");
    assert_eq!(result.tier, MatchTier::PartialName);
    assert_eq!(result.total_matches, 2);
    let paths: Vec<&str> = result
        .top_pieces
        .iter()
        .map(|piece| piece.info.rel_path.as_str())
        .collect();
    assert_eq!(
        paths,
        vec![scored_rel, unscored_rel],
        "FTS-scored partial match ranks first and the unscored trigram match is preserved (NULLS LAST)"
    );
}
