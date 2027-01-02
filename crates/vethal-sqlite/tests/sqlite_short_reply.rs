//! Integration checks for Short Reply search and outline over the SQLite store.

use std::collections::HashMap;
use std::io;

use vethal_core::domain::{FileRecord, MatchTier, PieceInfo, PieceInput, Scope};
use vethal_core::freshness::{FileFreshness, FreshnessChecker, NoopFreshnessChecker};
use vethal_core::outline::{OutlineResult, SkipInspector, UnindexedState, execute_file_outline};
use vethal_core::search::{SearchQuery, execute_symbol_search};
use vethal_core::skip::SkipReason;
use vethal_core::store::IndexStore;
use vethal_sqlite::SqliteIndexStore;

mod support;
use support::TestDir;

fn open_store(dir: &TestDir) -> SqliteIndexStore {
    SqliteIndexStore::open(dir.path().join("index-v1.db"), "/project/vethal")
        .expect("open SQLite store")
}

fn file_record(rel_path: &str, marker: &str) -> FileRecord {
    FileRecord {
        rel_path: rel_path.to_string(),
        sha256: format!("sha256-{marker}"),
        size: marker.len() as u64,
        mtime_ns: 1_700_000_000_000_000_000,
        language: Some("Rust".to_string()),
        generated: false,
        indexed_at: 1,
    }
}

fn piece(
    rel_path: &str,
    symbol_name: Option<&str>,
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
            chunk_kind: if symbol_name.is_some() {
                "method".to_string()
            } else {
                "block".to_string()
            },
            start_line: 1,
            end_line: 2,
            def_line: symbol_name.map(|_| 1),
            part: None,
            part_count: None,
            token_count: (code.len() as f64 / 3.5).ceil() as u32,
        },
        code: code.to_string(),
        tokenized_code: tokenized_code.to_string(),
    }
}

struct MapFreshness(HashMap<String, FileFreshness>);

impl FreshnessChecker for MapFreshness {
    fn check(&self, rel_path: &str, _indexed: &FileRecord) -> FileFreshness {
        self.0
            .get(rel_path)
            .copied()
            .unwrap_or(FileFreshness::Fresh)
    }
}

struct UnindexedInspector;

impl SkipInspector for UnindexedInspector {
    fn inspect_unindexed(&self, rel_path: &str) -> Result<UnindexedState, io::Error> {
        if rel_path == ".env" {
            Ok(UnindexedState::Skipped(SkipReason::Secret))
        } else {
            Ok(UnindexedState::NotFound)
        }
    }
}

#[test]
fn short_reply_search_and_outline_use_sqlite_results_with_freshness() {
    let dir = TestDir::new("vethal-sqlite", "short-reply-search");
    let store = open_store(&dir);
    for index in 0..7 {
        let rel_path = format!("src/f{index}.rs");
        let mut inputs = vec![piece(
            &rel_path,
            Some("Engine::parse"),
            &format!("fn parse{index}() {{\n    {index}\n}}"),
            "Engine parse fn",
        )];
        if index == 1 {
            inputs.push(piece(
                &rel_path,
                Some("Engine::parse_stale_extra"),
                "fn parse_stale_extra() {}",
                "Engine parse stale extra fn",
            ));
        }
        if index == 2 {
            inputs.push(piece(
                &rel_path,
                Some("Engine::parse_worktree_extra"),
                "fn parse_worktree_extra() {}",
                "Engine parse worktree extra fn",
            ));
        }
        store
            .replace_file(&file_record(&rel_path, "marker"), &inputs)
            .expect("seed indexed file");
    }

    let freshness = MapFreshness(HashMap::from([
        ("src/f0.rs".to_string(), FileFreshness::Deleted),
        ("src/f1.rs".to_string(), FileFreshness::Stale),
        ("src/f2.rs".to_string(), FileFreshness::WorktreeModified),
    ]));
    let query = SearchQuery {
        symbol: "parse".to_string(),
        scope: Scope::default(),
        max_tokens: 3_000,
    };

    let reply = execute_symbol_search(&store, &freshness, &query).expect("run search");

    assert_eq!(reply.tier, MatchTier::ExactShort);
    assert_eq!(reply.total_matches, 6);
    assert_eq!(reply.matches.len(), 4);
    assert_eq!(reply.overflow.len(), 2);
    assert!(reply.hint.is_some());
    assert_eq!(reply.matches[0].info.rel_path, "src/f1.rs");
    assert!(reply.matches[0].stale);
    assert_eq!(reply.matches[0].code, None);
    assert_eq!(reply.matches[1].info.rel_path, "src/f2.rs");
    assert!(reply.matches[1].worktree_modified);
    assert!(reply.matches[1].code.is_some());
    assert_eq!(reply.matches[2].info.rel_path, "src/f3.rs");
    assert!(reply.matches[2].code.is_some());
    assert_eq!(reply.matches[3].info.rel_path, "src/f4.rs");
    assert!(reply.matches[3].code.is_some());
    assert!(
        reply
            .matches
            .iter()
            .all(|item| item.info.rel_path != "src/f0.rs")
    );
    assert_eq!(reply.overflow[0].info.rel_path, "src/f5.rs");
    assert_eq!(reply.overflow[1].info.rel_path, "src/f6.rs");
    let stale_other = reply
        .other_names
        .iter()
        .find(|item| item.info.symbol_name.as_deref() == Some("Engine::parse_stale_extra"))
        .expect("stale other name present");
    assert_eq!(stale_other.info.rel_path, "src/f1.rs");
    assert!(stale_other.stale);
    assert!(!stale_other.worktree_modified);
    let worktree_other = reply
        .other_names
        .iter()
        .find(|item| item.info.symbol_name.as_deref() == Some("Engine::parse_worktree_extra"))
        .expect("worktree other name present");
    assert_eq!(worktree_other.info.rel_path, "src/f2.rs");
    assert!(!worktree_other.stale);
    assert!(worktree_other.worktree_modified);

    let indexed = execute_file_outline(&store, &freshness, &UnindexedInspector, "src/f3.rs")
        .expect("outline indexed file");
    let OutlineResult::Indexed {
        pieces,
        stale,
        worktree_modified,
    } = indexed
    else {
        panic!("expected indexed outline");
    };
    assert_eq!(pieces.len(), 1);
    assert_eq!(pieces[0].symbol_name.as_deref(), Some("Engine::parse"));
    assert!(!stale);
    assert!(!worktree_modified);

    let deleted = execute_file_outline(&store, &freshness, &UnindexedInspector, "src/f0.rs")
        .expect("outline deleted file");
    assert_eq!(
        deleted,
        OutlineResult::NotIndexed {
            exists_on_disk: false
        }
    );

    let skipped = execute_file_outline(&store, &NoopFreshnessChecker, &UnindexedInspector, ".env")
        .expect("outline skipped file");
    assert_eq!(
        skipped,
        OutlineResult::Skipped {
            reason: SkipReason::Secret
        }
    );
}

#[test]
fn deleted_fetched_rows_with_more_than_ten_hits_fall_through_to_empty_word_search() {
    let dir = TestDir::new("vethal-sqlite", "short-reply-deleted-window");
    let store = open_store(&dir);
    let pieces: Vec<PieceInput> = (0..12)
        .map(|index| {
            piece(
                "src/gone.rs",
                Some("Gone::parse"),
                &format!("fn parse{index}() {{}}"),
                "Gone parse fn",
            )
        })
        .collect();
    store
        .replace_file(&file_record("src/gone.rs", "marker"), &pieces)
        .expect("seed deleted-window file");
    let freshness = MapFreshness(HashMap::from([(
        "src/gone.rs".to_string(),
        FileFreshness::Deleted,
    )]));
    let query = SearchQuery {
        symbol: "parse".to_string(),
        scope: Scope::default(),
        max_tokens: 3_000,
    };

    let reply =
        execute_symbol_search(&store, &freshness, &query).expect("run search after deleted window");

    assert_eq!(reply.tier, MatchTier::WordSearch);
    assert_eq!(reply.total_matches, 0);
    assert!(reply.matches.is_empty());
    assert!(reply.overflow.is_empty());
    assert!(reply.other_names.is_empty());
    assert_eq!(reply.hint, None);
}

#[test]
fn word_search_fallback_returns_sqlite_matches_when_no_name_matches() {
    let dir = TestDir::new("vethal-sqlite", "short-reply-words");
    let store = open_store(&dir);
    let input = piece(
        "src/notes.txt",
        None,
        "let shared = needle_haystack;",
        "src/notes.txt shared needle haystack",
    );
    store
        .replace_file(&file_record("src/notes.txt", "marker"), &[input])
        .expect("seed word-search file");
    let query = SearchQuery {
        symbol: "shared needle".to_string(),
        scope: Scope::default(),
        max_tokens: 3_000,
    };

    let reply = execute_symbol_search(&store, &NoopFreshnessChecker, &query)
        .expect("run word-search fallback");

    assert_eq!(reply.tier, MatchTier::WordSearch);
    assert_eq!(reply.total_matches, 1);
    assert_eq!(reply.matches.len(), 1);
    assert_eq!(reply.matches[0].info.rel_path, "src/notes.txt");
    assert_eq!(
        reply.matches[0].code.as_deref(),
        Some("let shared = needle_haystack;")
    );
    assert!(reply.overflow.is_empty());
    assert!(reply.other_names.is_empty());
}
