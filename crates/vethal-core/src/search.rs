//! Four-tier symbol search orchestration and Short Reply packing.

use std::collections::HashMap;

use unicode_normalization::UnicodeNormalization;

use crate::domain::{FileRecord, MatchTier, NameSearchResult, Piece, PieceInfo, Scope};
use crate::freshness::{FileFreshness, FreshnessChecker};
use crate::split::{Language, estimate_tokens};
use crate::store::{IndexStore, StoreError};

/// Default Token Budget ceiling applied by callers such as the MCP boundary.
pub const DEFAULT_MAX_TOKENS: u32 = 3_000;
/// Largest Token Budget ceiling allowed by the tool contract.
pub const MAX_ALLOWED_TOKENS: u32 = 50_000;
/// Maximum number of code-bearing matches from a named tier.
pub const DEFAULT_CODE_LIMIT: usize = 5;
/// Maximum number of metadata-only overflow or other-name entries.
pub const DEFAULT_LIST_LIMIT: usize = 5;
/// Maximum number of candidates requested from the word-search fallback.
pub const WORD_SEARCH_CANDIDATE_LIMIT: usize = 30;

/// Flat metadata token charge for a stale match (unproven estimate).
const STALE_METADATA_TOKENS: u32 = 20;
const NARROW_HINT: &str = "Narrow with a full Type::member name or pathPrefix.";

/// Input for one `symbol_search` request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchQuery {
    /// Symbol name or plain words to search for.
    pub symbol: String,
    /// Optional narrowing constraints applied inside every tier.
    pub scope: Scope,
    /// Token Budget ceiling for the reply.
    pub max_tokens: u32,
}

/// One code-bearing (or stale metadata-only) match in a Short Reply.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchMatch {
    /// Metadata for the matched Piece.
    pub info: PieceInfo,
    /// Normalized code, or `None` when `stale` is true.
    pub code: Option<String>,
    /// Whether `code` was cut at a line boundary to fit the Token Budget.
    pub truncated: bool,
    /// Whether the Main Copy file changed since indexing.
    pub stale: bool,
    /// Whether the caller's Worktree copy differs from the indexed Main Copy.
    pub worktree_modified: bool,
}

/// One metadata-only overflow or other-name match in a Short Reply.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OverflowItem {
    /// Metadata for the matched Piece.
    pub info: PieceInfo,
    /// Whether the Main Copy file changed since indexing.
    pub stale: bool,
    /// Whether the caller's Worktree copy differs from the indexed Main Copy.
    pub worktree_modified: bool,
}

/// Compact search response capped by the Token Budget ceiling.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShortReply {
    /// Winning Match Tier.
    pub tier: MatchTier,
    /// Total surviving matches in the winning tier.
    ///
    /// Named tiers subtract only deleted entries among the returned 5+5 rows;
    /// WordSearch counts survivors among at most [`WORD_SEARCH_CANDIDATE_LIMIT`]
    /// fetched candidates.
    pub total_matches: u64,
    /// Estimated tokens charged for returned matches.
    pub estimated_tokens: u32,
    /// Top code-bearing or stale matches, in rank order.
    pub matches: Vec<SearchMatch>,
    /// Metadata-only overflow and demoted matches, in rank order.
    pub overflow: Vec<OverflowItem>,
    /// Other matching symbol names for named tiers, with freshness flags.
    pub other_names: Vec<OverflowItem>,
    /// Count of additional other matching names beyond `other_names`.
    pub other_names_more: u64,
    /// Narrowing suggestion when not every match is shown with code.
    pub hint: Option<String>,
}

#[derive(Debug, Clone, Copy)]
struct CachedFile {
    state: FileFreshness,
    language: Option<Language>,
}

struct FreshnessCache<'a> {
    store: &'a dyn IndexStore,
    freshness: &'a dyn FreshnessChecker,
    entries: HashMap<String, CachedFile>,
}

impl<'a> FreshnessCache<'a> {
    fn new(store: &'a dyn IndexStore, freshness: &'a dyn FreshnessChecker) -> Self {
        Self {
            store,
            freshness,
            entries: HashMap::new(),
        }
    }

    fn get(&mut self, rel_path: &str) -> Result<CachedFile, StoreError> {
        if let Some(cached) = self.entries.get(rel_path) {
            return Ok(*cached);
        }
        let cached = match self.store.file(rel_path)? {
            Some(record) => CachedFile {
                state: self.freshness.check(rel_path, &record),
                language: language_for_record(&record),
            },
            None => CachedFile {
                state: FileFreshness::Deleted,
                language: None,
            },
        };
        self.entries.insert(rel_path.to_string(), cached);
        Ok(cached)
    }
}

fn language_for_record(record: &FileRecord) -> Option<Language> {
    if record
        .language
        .as_deref()
        .is_some_and(|language| language.eq_ignore_ascii_case(Language::Rust.as_str()))
    {
        Some(Language::Rust)
    } else {
        None
    }
}

/// Executes four-tier search, applies freshness checks, and packs a Short Reply within `max_tokens`.
pub fn execute_symbol_search(
    store: &dyn IndexStore,
    freshness: &dyn FreshnessChecker,
    query: &SearchQuery,
) -> Result<ShortReply, StoreError> {
    let name_result = store.find_name(
        &query.symbol,
        &query.scope,
        DEFAULT_CODE_LIMIT,
        DEFAULT_LIST_LIMIT,
    )?;
    let mut cache = FreshnessCache::new(store, freshness);
    if name_result.total_matches > 0 {
        let reply = pack_name_result(name_result, query, &mut cache)?;
        if reply.total_matches > 0 && (!reply.matches.is_empty() || !reply.overflow.is_empty()) {
            return Ok(reply);
        }
    }
    pack_word_search(store, query, &mut cache)
}

fn pack_name_result(
    result: NameSearchResult,
    query: &SearchQuery,
    cache: &mut FreshnessCache<'_>,
) -> Result<ShortReply, StoreError> {
    let mut total_matches = result.total_matches;
    let mut used_tokens = 0u32;
    let mut first_code_seen = false;
    let mut matches = Vec::new();
    let mut demoted = Vec::new();

    for piece in result.top_pieces {
        let cached = cache.get(&piece.info.rel_path)?;
        match cached.state {
            FileFreshness::Deleted => {
                total_matches = total_matches.saturating_sub(1);
            }
            FileFreshness::Stale => {
                push_stale_match(
                    piece.info,
                    query.max_tokens,
                    &mut used_tokens,
                    &mut matches,
                    &mut demoted,
                );
            }
            FileFreshness::Fresh | FileFreshness::WorktreeModified => {
                pack_code_piece(
                    piece,
                    cached,
                    query.max_tokens,
                    &mut used_tokens,
                    &mut first_code_seen,
                    &mut matches,
                    &mut demoted,
                );
            }
        }
    }

    let mut store_overflow = Vec::new();
    for info in result.overflow {
        let cached = cache.get(&info.rel_path)?;
        match cached.state {
            FileFreshness::Deleted => {
                total_matches = total_matches.saturating_sub(1);
            }
            FileFreshness::Stale => store_overflow.push(OverflowItem {
                info,
                stale: true,
                worktree_modified: false,
            }),
            FileFreshness::Fresh | FileFreshness::WorktreeModified => {
                store_overflow.push(OverflowItem {
                    info,
                    stale: false,
                    worktree_modified: cached.state == FileFreshness::WorktreeModified,
                });
            }
        }
    }
    let overflow: Vec<OverflowItem> = demoted
        .into_iter()
        .chain(store_overflow)
        .take(DEFAULT_LIST_LIMIT)
        .collect();

    let mut other_names = Vec::new();
    for info in result.other_names {
        let cached = cache.get(&info.rel_path)?;
        match cached.state {
            FileFreshness::Deleted => {}
            FileFreshness::Stale => other_names.push(OverflowItem {
                info,
                stale: true,
                worktree_modified: false,
            }),
            FileFreshness::Fresh | FileFreshness::WorktreeModified => {
                other_names.push(OverflowItem {
                    info,
                    stale: false,
                    worktree_modified: cached.state == FileFreshness::WorktreeModified,
                });
            }
        }
    }

    let hint = hint_for(total_matches, matches.len());
    Ok(ShortReply {
        tier: result.tier,
        total_matches,
        estimated_tokens: used_tokens,
        matches,
        overflow,
        other_names,
        other_names_more: result.other_names_more,
        hint,
    })
}

fn pack_word_search(
    store: &dyn IndexStore,
    query: &SearchQuery,
    cache: &mut FreshnessCache<'_>,
) -> Result<ShortReply, StoreError> {
    let terms = word_search_terms(&query.symbol);
    let candidates = store.search_words(&terms, &query.scope, WORD_SEARCH_CANDIDATE_LIMIT)?;
    let mut total_matches = 0u64;
    let mut used_tokens = 0u32;
    let mut first_code_seen = false;
    let mut matches = Vec::new();
    let mut demoted = Vec::new();

    for piece in candidates {
        let cached = cache.get(&piece.info.rel_path)?;
        match cached.state {
            FileFreshness::Deleted => {}
            FileFreshness::Stale => {
                total_matches = total_matches.saturating_add(1);
                push_stale_match(
                    piece.info,
                    query.max_tokens,
                    &mut used_tokens,
                    &mut matches,
                    &mut demoted,
                );
            }
            FileFreshness::Fresh | FileFreshness::WorktreeModified => {
                total_matches = total_matches.saturating_add(1);
                pack_code_piece(
                    piece,
                    cached,
                    query.max_tokens,
                    &mut used_tokens,
                    &mut first_code_seen,
                    &mut matches,
                    &mut demoted,
                );
            }
        }
    }

    let overflow: Vec<OverflowItem> = demoted.into_iter().take(DEFAULT_LIST_LIMIT).collect();
    let hint = hint_for(total_matches, matches.len());
    Ok(ShortReply {
        tier: MatchTier::WordSearch,
        total_matches,
        estimated_tokens: used_tokens,
        matches,
        overflow,
        other_names: Vec::new(),
        other_names_more: 0,
        hint,
    })
}

fn push_stale_match(
    info: PieceInfo,
    max_tokens: u32,
    used_tokens: &mut u32,
    matches: &mut Vec<SearchMatch>,
    demoted: &mut Vec<OverflowItem>,
) {
    if used_tokens
        .checked_add(STALE_METADATA_TOKENS)
        .is_some_and(|total| total <= max_tokens)
    {
        *used_tokens = used_tokens.saturating_add(STALE_METADATA_TOKENS);
        matches.push(SearchMatch {
            info,
            code: None,
            truncated: false,
            stale: true,
            worktree_modified: false,
        });
    } else {
        demoted.push(OverflowItem {
            info,
            stale: true,
            worktree_modified: false,
        });
    }
}

fn pack_code_piece(
    piece: Piece,
    cached: CachedFile,
    max_tokens: u32,
    used_tokens: &mut u32,
    first_code_seen: &mut bool,
    matches: &mut Vec<SearchMatch>,
    demoted: &mut Vec<OverflowItem>,
) {
    let worktree_modified = cached.state == FileFreshness::WorktreeModified;
    let is_first_code = !*first_code_seen;
    *first_code_seen = true;
    if is_first_code && piece.info.token_count > max_tokens {
        let remaining = max_tokens.saturating_sub(*used_tokens);
        let truncated = truncate_code_to_budget(&piece.code, remaining, cached.language);
        let tokens = estimate_tokens(truncated.len(), cached.language);
        if *used_tokens == 0 || tokens <= remaining {
            *used_tokens = used_tokens.saturating_add(tokens);
            matches.push(SearchMatch {
                info: piece.info,
                code: Some(truncated),
                truncated: true,
                stale: false,
                worktree_modified,
            });
        } else {
            demoted.push(OverflowItem {
                info: piece.info,
                stale: false,
                worktree_modified,
            });
        }
    } else if used_tokens
        .checked_add(piece.info.token_count)
        .is_some_and(|total| total <= max_tokens)
    {
        *used_tokens = used_tokens.saturating_add(piece.info.token_count);
        matches.push(SearchMatch {
            info: piece.info,
            code: Some(piece.code),
            truncated: false,
            stale: false,
            worktree_modified,
        });
    } else {
        demoted.push(OverflowItem {
            info: piece.info,
            stale: false,
            worktree_modified,
        });
    }
}

fn truncate_code_to_budget(code: &str, max_tokens: u32, language: Option<Language>) -> String {
    let mut prefix_len = 0usize;
    let mut best = None;
    for (index, line) in code.split('\n').enumerate() {
        if index == 0 {
            prefix_len = line.len();
        } else {
            prefix_len += 1 + line.len();
        }
        if estimate_tokens(prefix_len, language) <= max_tokens {
            best = Some(prefix_len);
        }
    }
    let first_line_len = code.split('\n').next().map_or(0, str::len);
    let cut = best.unwrap_or(first_line_len);
    code[..cut].to_string()
}

fn word_search_terms(symbol: &str) -> Vec<String> {
    let normalized: String = symbol.nfc().collect();
    let mut terms = Vec::new();
    let mut current = String::new();
    for ch in normalized.chars() {
        if ch.is_alphanumeric() || ch == '_' {
            current.push(ch);
        } else if !current.is_empty() {
            terms.push(std::mem::take(&mut current));
        }
    }
    if !current.is_empty() {
        terms.push(current);
    }
    terms
}

fn hint_for(total_matches: u64, shown_matches: usize) -> Option<String> {
    (total_matches > shown_matches as u64).then(|| NARROW_HINT.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::{FileRecord, MatchTier, NameSearchResult, Piece, PieceInfo, Scope};
    use crate::freshness::{FileFreshness, FreshnessChecker};
    use crate::split::{Language, estimate_tokens};
    use crate::store::{IndexStore, StoreError};
    use std::collections::HashMap;
    use std::sync::Mutex;

    fn sample_file(rel_path: &str) -> FileRecord {
        FileRecord {
            rel_path: rel_path.into(),
            sha256: "a".repeat(64),
            size: 64,
            mtime_ns: 1_700_000_000_000_000_000,
            language: Some("Rust".into()),
            generated: false,
            indexed_at: 1_700_000_001,
        }
    }

    fn piece_info(
        rel_path: &str,
        symbol: &str,
        start: u32,
        end: u32,
        token_count: u32,
    ) -> PieceInfo {
        PieceInfo {
            rel_path: rel_path.into(),
            symbol_name: Some(symbol.into()),
            symbol_tail: Some(symbol.rsplit("::").next().unwrap_or(symbol).into()),
            trait_name: None,
            chunk_kind: "function".into(),
            start_line: start,
            end_line: end,
            def_line: Some(start),
            part: None,
            part_count: None,
            token_count,
        }
    }

    fn piece(
        rel_path: &str,
        symbol: &str,
        start: u32,
        end: u32,
        code: &str,
        token_count: u32,
    ) -> Piece {
        Piece {
            info: piece_info(rel_path, symbol, start, end, token_count),
            code: code.into(),
        }
    }

    fn empty_name_result() -> NameSearchResult {
        NameSearchResult {
            tier: MatchTier::ExactFull,
            total_matches: 0,
            top_pieces: Vec::new(),
            overflow: Vec::new(),
            other_names: Vec::new(),
            other_names_more: 0,
        }
    }

    struct SearchStore {
        files: HashMap<String, FileRecord>,
        name_result: NameSearchResult,
        word_results: Vec<Piece>,
        fail_find_name: bool,
        fail_search_words: bool,
        fail_file: bool,
        file_calls: Mutex<Vec<String>>,
        find_name_calls: Mutex<Vec<(String, Scope, usize, usize)>>,
        search_words_calls: Mutex<Vec<(Vec<String>, Scope, usize)>>,
    }

    impl SearchStore {
        fn new(files: &[&str], name_result: NameSearchResult) -> Self {
            Self {
                files: files
                    .iter()
                    .map(|path| (path.to_string(), sample_file(path)))
                    .collect(),
                name_result,
                word_results: Vec::new(),
                fail_find_name: false,
                fail_search_words: false,
                fail_file: false,
                file_calls: Mutex::new(Vec::new()),
                find_name_calls: Mutex::new(Vec::new()),
                search_words_calls: Mutex::new(Vec::new()),
            }
        }

        fn with_words(mut self, word_results: Vec<Piece>) -> Self {
            self.word_results = word_results;
            self
        }
    }

    impl IndexStore for SearchStore {
        fn replace_file(
            &self,
            _file: &FileRecord,
            _pieces: &[crate::domain::PieceInput],
        ) -> Result<(), StoreError> {
            Ok(())
        }

        fn remove_file(&self, _path: &str) -> Result<(), StoreError> {
            Ok(())
        }

        fn file(&self, path: &str) -> Result<Option<FileRecord>, StoreError> {
            self.file_calls.lock().unwrap().push(path.to_string());
            if self.fail_file {
                return Err(StoreError::Backend("file lookup failed".into()));
            }
            Ok(self.files.get(path).cloned())
        }

        fn all_files(&self) -> Result<Vec<FileRecord>, StoreError> {
            Ok(self.files.values().cloned().collect())
        }

        fn outline(&self, _path: &str) -> Result<Vec<PieceInfo>, StoreError> {
            Ok(Vec::new())
        }

        fn find_name(
            &self,
            name: &str,
            scope: &Scope,
            code_limit: usize,
            list_limit: usize,
        ) -> Result<NameSearchResult, StoreError> {
            self.find_name_calls.lock().unwrap().push((
                name.to_string(),
                scope.clone(),
                code_limit,
                list_limit,
            ));
            if self.fail_find_name {
                return Err(StoreError::Corrupted("find_name failed".into()));
            }
            Ok(self.name_result.clone())
        }

        fn search_words(
            &self,
            terms: &[String],
            scope: &Scope,
            limit: usize,
        ) -> Result<Vec<Piece>, StoreError> {
            self.search_words_calls
                .lock()
                .unwrap()
                .push((terms.to_vec(), scope.clone(), limit));
            if self.fail_search_words {
                return Err(StoreError::Backend("word search failed".into()));
            }
            Ok(self.word_results.clone())
        }
    }

    struct FakeFreshness {
        states: HashMap<String, FileFreshness>,
        calls: Mutex<Vec<(String, FileRecord)>>,
    }

    impl FakeFreshness {
        fn new(states: &[(&str, FileFreshness)]) -> Self {
            Self {
                states: states
                    .iter()
                    .map(|(path, state)| (path.to_string(), *state))
                    .collect(),
                calls: Mutex::new(Vec::new()),
            }
        }
    }

    impl FreshnessChecker for FakeFreshness {
        fn check(&self, rel_path: &str, indexed: &FileRecord) -> FileFreshness {
            self.calls
                .lock()
                .unwrap()
                .push((rel_path.to_string(), indexed.clone()));
            self.states
                .get(rel_path)
                .copied()
                .unwrap_or(FileFreshness::Fresh)
        }
    }

    fn query(symbol: &str, max_tokens: u32) -> SearchQuery {
        SearchQuery {
            symbol: symbol.into(),
            scope: Scope::default(),
            max_tokens,
        }
    }

    #[test]
    fn constants_match_the_short_reply_policy() {
        assert_eq!(DEFAULT_MAX_TOKENS, 3_000);
        assert_eq!(MAX_ALLOWED_TOKENS, 50_000);
        assert_eq!(DEFAULT_CODE_LIMIT, 5);
        assert_eq!(DEFAULT_LIST_LIMIT, 5);
        assert_eq!(WORD_SEARCH_CANDIDATE_LIMIT, 30);
    }

    #[test]
    fn twelve_hits_return_short_reply_at_winning_tier() {
        let top = vec![
            piece("src/a.rs", "A::parse0", 1, 10, "fn parse0() {}", 10),
            piece("src/a.rs", "A::parse1", 12, 20, "fn parse1() {}", 10),
            piece("src/b.rs", "B::parse2", 1, 5, "fn parse2() {}", 10),
            piece("src/c.rs", "C::parse3", 30, 40, "fn parse3() {}", 10),
            piece("src/c.rs", "C::parse4", 42, 50, "fn parse4() {}", 10),
        ];
        let overflow = vec![
            piece_info("src/d.rs", "D::parse5", 1, 3, 8),
            piece_info("src/e.rs", "E::parse6", 4, 8, 8),
            piece_info("src/a.rs", "A::parse7", 22, 25, 8),
            piece_info("src/b.rs", "B::parse8", 8, 9, 8),
            piece_info("src/c.rs", "C::parse9", 52, 60, 8),
        ];
        let other_names = vec![
            piece_info("src/a.rs", "A::parse_low_raw", 70, 80, 12),
            piece_info("src/f.rs", "F::parse_extra", 1, 4, 9),
        ];
        let name_result = NameSearchResult {
            tier: MatchTier::ExactShort,
            total_matches: 12,
            top_pieces: top.clone(),
            overflow: overflow.clone(),
            other_names: other_names.clone(),
            other_names_more: 3,
        };
        let store = SearchStore::new(
            &[
                "src/a.rs", "src/b.rs", "src/c.rs", "src/d.rs", "src/e.rs", "src/f.rs",
            ],
            name_result,
        );
        let freshness = FakeFreshness::new(&[]);
        let scope = Scope {
            path_prefix: Some("src".into()),
            language: None,
            kind: None,
        };
        let query = SearchQuery {
            symbol: "parse".into(),
            scope: scope.clone(),
            max_tokens: DEFAULT_MAX_TOKENS,
        };

        let reply = execute_symbol_search(&store, &freshness, &query).unwrap();

        assert_eq!(reply.tier, MatchTier::ExactShort);
        assert_eq!(reply.total_matches, 12);
        assert_eq!(reply.estimated_tokens, 50);
        assert_eq!(reply.matches.len(), 5);
        for (index, piece) in top.iter().enumerate() {
            assert_eq!(reply.matches[index].info, piece.info);
            assert_eq!(
                reply.matches[index].code.as_deref(),
                Some(piece.code.as_str())
            );
            assert!(!reply.matches[index].truncated);
            assert!(!reply.matches[index].stale);
            assert!(!reply.matches[index].worktree_modified);
        }
        assert_eq!(reply.overflow.len(), 5);
        for (index, info) in overflow.iter().enumerate() {
            assert_eq!(reply.overflow[index].info, *info);
            assert!(!reply.overflow[index].stale);
            assert!(!reply.overflow[index].worktree_modified);
        }
        let expected_other_names: Vec<OverflowItem> = other_names
            .into_iter()
            .map(|info| OverflowItem {
                info,
                stale: false,
                worktree_modified: false,
            })
            .collect();
        assert_eq!(reply.other_names, expected_other_names);
        assert_eq!(reply.other_names_more, 3);
        assert_eq!(
            reply.hint.as_deref(),
            Some("Narrow with a full Type::member name or pathPrefix.")
        );
        assert_eq!(
            store.find_name_calls.lock().unwrap().as_slice(),
            &[(
                "parse".to_string(),
                scope,
                DEFAULT_CODE_LIMIT,
                DEFAULT_LIST_LIMIT
            )]
        );
        let mut file_calls = store.file_calls.lock().unwrap().clone();
        file_calls.sort();
        assert_eq!(
            file_calls,
            vec![
                "src/a.rs".to_string(),
                "src/b.rs".to_string(),
                "src/c.rs".to_string(),
                "src/d.rs".to_string(),
                "src/e.rs".to_string(),
                "src/f.rs".to_string(),
            ]
        );
        let freshness_calls = freshness.calls.lock().unwrap();
        assert_eq!(freshness_calls.len(), 6);
        let mut fresh_paths: Vec<String> = freshness_calls
            .iter()
            .map(|(path, _)| path.clone())
            .collect();
        fresh_paths.sort();
        fresh_paths.dedup();
        assert_eq!(fresh_paths.len(), 6);
        assert!(store.search_words_calls.lock().unwrap().is_empty());
    }

    #[test]
    fn oversized_first_match_truncates_at_line_boundary_and_keeps_full_range() {
        let code = "0123456789\n0123456789\n0123456789\n0123456789\n0123456789";
        let first = piece("src/a.rs", "A::huge", 10, 14, code, 16);
        let second = piece("src/b.rs", "B::small", 1, 2, "x", 2);
        let third = piece("src/c.rs", "C::next", 1, 2, "y", 1);
        let name_result = NameSearchResult {
            tier: MatchTier::ExactFull,
            total_matches: 3,
            top_pieces: vec![first.clone(), second.clone(), third.clone()],
            overflow: Vec::new(),
            other_names: Vec::new(),
            other_names_more: 0,
        };
        let store = SearchStore::new(&["src/a.rs", "src/b.rs", "src/c.rs"], name_result);
        let freshness = FakeFreshness::new(&[]);
        let max_tokens = 5;

        let reply = execute_symbol_search(&store, &freshness, &query("huge", max_tokens)).unwrap();

        assert_eq!(reply.matches.len(), 2);
        let truncated = &reply.matches[0];
        assert!(truncated.truncated);
        assert_eq!(truncated.code.as_deref(), Some("0123456789"));
        assert!(
            estimate_tokens(truncated.code.as_ref().unwrap().len(), Some(Language::Rust))
                <= max_tokens
        );
        assert_eq!(truncated.info.start_line, 10);
        assert_eq!(truncated.info.end_line, 14);
        assert_eq!(reply.matches[1].info, second.info);
        assert!(!reply.matches[1].truncated);
        assert_eq!(reply.overflow.len(), 1);
        assert_eq!(reply.overflow[0].info, third.info);
        let prefix_tokens =
            estimate_tokens(truncated.code.as_ref().unwrap().len(), Some(Language::Rust));
        assert_eq!(reply.estimated_tokens, prefix_tokens + 2);
        assert_eq!(reply.total_matches, 3);
        assert!(reply.hint.is_some());
    }

    #[test]
    fn oversized_first_line_alone_still_returns_at_least_line_one() {
        let first_line = "0123456789012345678901234567";
        let code = format!("{first_line}\nshort");
        let first = piece("src/a.rs", "A::huge", 1, 2, &code, 12);
        let name_result = NameSearchResult {
            tier: MatchTier::ExactFull,
            total_matches: 1,
            top_pieces: vec![first],
            overflow: Vec::new(),
            other_names: Vec::new(),
            other_names_more: 0,
        };
        let store = SearchStore::new(&["src/a.rs"], name_result);
        let freshness = FakeFreshness::new(&[]);

        let reply = execute_symbol_search(&store, &freshness, &query("huge", 2)).unwrap();

        assert_eq!(reply.matches.len(), 1);
        assert!(reply.matches[0].truncated);
        assert_eq!(reply.matches[0].code.as_deref(), Some(first_line));
        assert!(estimate_tokens(first_line.len(), Some(Language::Rust)) > 2);
        assert_eq!(
            reply.estimated_tokens,
            estimate_tokens(first_line.len(), Some(Language::Rust))
        );
        assert_eq!(reply.matches[0].info.start_line, 1);
        assert_eq!(reply.matches[0].info.end_line, 2);
    }

    #[test]
    fn budget_packing_adds_fitting_matches_and_demotes_overflow_capped_at_five() {
        let top = vec![
            piece("src/a.rs", "A::hit0", 1, 2, "a", 20),
            piece("src/b.rs", "B::hit1", 1, 2, "b", 15),
            piece("src/c.rs", "C::hit2", 1, 2, "c", 10),
        ];
        let existing_overflow = vec![
            piece_info("src/d.rs", "D::hit3", 1, 2, 1),
            piece_info("src/e.rs", "E::hit4", 1, 2, 1),
            piece_info("src/f.rs", "F::hit5", 1, 2, 1),
            piece_info("src/g.rs", "G::hit6", 1, 2, 1),
            piece_info("src/h.rs", "H::hit7", 1, 2, 1),
        ];
        let name_result = NameSearchResult {
            tier: MatchTier::PartialName,
            total_matches: 8,
            top_pieces: top.clone(),
            overflow: existing_overflow.clone(),
            other_names: Vec::new(),
            other_names_more: 0,
        };
        let store = SearchStore::new(
            &[
                "src/a.rs", "src/b.rs", "src/c.rs", "src/d.rs", "src/e.rs", "src/f.rs", "src/g.rs",
                "src/h.rs",
            ],
            name_result,
        );
        let freshness = FakeFreshness::new(&[]);

        let reply = execute_symbol_search(&store, &freshness, &query("hit", 30)).unwrap();

        assert_eq!(reply.matches.len(), 2);
        assert_eq!(reply.matches[0].info, top[0].info);
        assert_eq!(reply.matches[1].info, top[2].info);
        assert_eq!(reply.estimated_tokens, 30);
        assert_eq!(reply.overflow.len(), 5);
        assert_eq!(reply.overflow[0].info, top[1].info);
        for (index, info) in existing_overflow.iter().take(4).enumerate() {
            assert_eq!(reply.overflow[index + 1].info, *info);
        }
        assert_eq!(reply.total_matches, 8);
        assert!(reply.hint.is_some());
    }

    #[test]
    fn mixed_freshness_filters_deleted_stale_and_worktree_modified() {
        let top = vec![
            piece("src/deleted.rs", "D::hit", 1, 2, "deleted code", 10),
            piece("src/stale.rs", "S::hit", 3, 5, "outdated code", 50),
            piece("src/worktree.rs", "W::hit", 6, 8, "main copy code", 10),
            piece("src/fresh.rs", "F::hit", 9, 10, "fresh code", 12),
        ];
        let overflow = vec![
            piece_info("src/deleted.rs", "D::other", 2, 3, 7),
            piece_info("src/stale.rs", "S::other", 5, 6, 7),
            piece_info("src/worktree.rs", "W::other", 8, 9, 7),
            piece_info("src/fresh.rs", "F::other", 10, 11, 7),
        ];
        let other_names = vec![
            piece_info("src/deleted.rs", "D::hit_more", 4, 6, 8),
            piece_info("src/stale.rs", "S::hit_more", 7, 8, 8),
            piece_info("src/worktree.rs", "W::hit_more", 10, 11, 8),
            piece_info("src/fresh.rs", "F::hit_more", 12, 15, 8),
        ];
        let name_result = NameSearchResult {
            tier: MatchTier::ExactShort,
            total_matches: 10,
            top_pieces: top,
            overflow,
            other_names,
            other_names_more: 4,
        };
        let store = SearchStore::new(
            &[
                "src/deleted.rs",
                "src/stale.rs",
                "src/worktree.rs",
                "src/fresh.rs",
            ],
            name_result,
        );
        let freshness = FakeFreshness::new(&[
            ("src/deleted.rs", FileFreshness::Deleted),
            ("src/stale.rs", FileFreshness::Stale),
            ("src/worktree.rs", FileFreshness::WorktreeModified),
        ]);

        let reply = execute_symbol_search(&store, &freshness, &query("hit", 1_000)).unwrap();

        assert_eq!(reply.tier, MatchTier::ExactShort);
        assert_eq!(reply.total_matches, 8);
        assert_eq!(reply.matches.len(), 3);
        assert_eq!(reply.matches[0].info.rel_path, "src/stale.rs");
        assert!(reply.matches[0].stale);
        assert_eq!(reply.matches[0].code, None);
        assert!(!reply.matches[0].truncated);
        assert!(!reply.matches[0].worktree_modified);
        assert_eq!(reply.matches[1].info.rel_path, "src/worktree.rs");
        assert!(reply.matches[1].worktree_modified);
        assert!(!reply.matches[1].stale);
        assert_eq!(reply.matches[1].code.as_deref(), Some("main copy code"));
        assert_eq!(reply.matches[2].info.rel_path, "src/fresh.rs");
        assert_eq!(reply.matches[2].code.as_deref(), Some("fresh code"));
        assert!(!reply.matches[2].stale);
        assert!(!reply.matches[2].worktree_modified);
        assert_eq!(reply.estimated_tokens, 20 + 10 + 12);
        assert_eq!(reply.overflow.len(), 3);
        assert_eq!(reply.overflow[0].info.rel_path, "src/stale.rs");
        assert!(reply.overflow[0].stale);
        assert_eq!(reply.overflow[1].info.rel_path, "src/worktree.rs");
        assert!(reply.overflow[1].worktree_modified);
        assert_eq!(reply.overflow[2].info.rel_path, "src/fresh.rs");
        assert_eq!(reply.other_names.len(), 3);
        assert_eq!(reply.other_names[0].info.rel_path, "src/stale.rs");
        assert!(reply.other_names[0].stale);
        assert!(!reply.other_names[0].worktree_modified);
        assert_eq!(reply.other_names[1].info.rel_path, "src/worktree.rs");
        assert!(!reply.other_names[1].stale);
        assert!(reply.other_names[1].worktree_modified);
        assert_eq!(reply.other_names[2].info.rel_path, "src/fresh.rs");
        assert!(!reply.other_names[2].stale);
        assert!(!reply.other_names[2].worktree_modified);
        assert_eq!(reply.other_names_more, 4);
        assert_eq!(freshness.calls.lock().unwrap().len(), 4);
    }

    #[test]
    fn all_deleted_name_matches_fall_through_to_word_search() {
        let name_result = NameSearchResult {
            tier: MatchTier::ExactFull,
            total_matches: 2,
            top_pieces: vec![
                piece("src/gone.rs", "Gone::hit", 1, 2, "gone", 5),
                piece("src/gone.rs", "Gone::hit2", 3, 4, "gone", 5),
            ],
            overflow: Vec::new(),
            other_names: vec![piece_info("src/gone.rs", "Gone::hit_more", 5, 6, 5)],
            other_names_more: 1,
        };
        let word = piece("src/word.rs", "Word::found", 1, 2, "found words", 8);
        let store = SearchStore::new(&["src/gone.rs", "src/word.rs"], name_result)
            .with_words(vec![word.clone()]);
        let freshness = FakeFreshness::new(&[("src/gone.rs", FileFreshness::Deleted)]);

        let reply = execute_symbol_search(&store, &freshness, &query("hit", 1_000)).unwrap();

        assert_eq!(reply.tier, MatchTier::WordSearch);
        assert_eq!(reply.total_matches, 1);
        assert_eq!(reply.matches.len(), 1);
        assert_eq!(reply.matches[0].info, word.info);
        assert!(reply.other_names.is_empty());
        assert_eq!(reply.other_names_more, 0);
        assert_eq!(store.search_words_calls.lock().unwrap().len(), 1);
    }

    #[test]
    fn deleted_fetched_rows_with_more_or_live_tail_hits_fall_through_to_word_search() {
        let name_result = NameSearchResult {
            tier: MatchTier::ExactShort,
            total_matches: 12,
            top_pieces: (0..5)
                .map(|index| {
                    piece(
                        &format!("src/gone{index}.rs"),
                        "Gone::parse",
                        index + 1,
                        index + 2,
                        "gone",
                        5,
                    )
                })
                .collect(),
            overflow: (5..10)
                .map(|index| {
                    piece_info(
                        &format!("src/gone{index}.rs"),
                        "Gone::parse",
                        index + 1,
                        index + 2,
                        5,
                    )
                })
                .collect(),
            other_names: vec![piece_info("src/gone0.rs", "Gone::parse_more", 1, 2, 5)],
            other_names_more: 2,
        };
        let word = piece("src/live.rs", "Live::parse", 1, 2, "live code", 8);
        let files: Vec<String> = (0..10)
            .map(|index| format!("src/gone{index}.rs"))
            .chain(std::iter::once("src/live.rs".to_string()))
            .collect();
        let file_refs: Vec<&str> = files.iter().map(String::as_str).collect();
        let store = SearchStore::new(&file_refs, name_result).with_words(vec![word.clone()]);
        let states: Vec<(&str, FileFreshness)> = files
            .iter()
            .filter(|path| path.ends_with(".rs") && *path != "src/live.rs")
            .map(|path| (path.as_str(), FileFreshness::Deleted))
            .collect();
        let freshness = FakeFreshness::new(&states);

        let reply = execute_symbol_search(&store, &freshness, &query("parse", 1_000)).unwrap();

        assert_eq!(reply.tier, MatchTier::WordSearch);
        assert_eq!(reply.total_matches, 1);
        assert_eq!(reply.matches.len(), 1);
        assert_eq!(reply.matches[0].info, word.info);
        assert!(reply.other_names.is_empty());
        assert_eq!(reply.other_names_more, 0);
        assert_eq!(store.search_words_calls.lock().unwrap().len(), 1);
    }

    #[test]
    fn all_deleted_fetched_rows_without_word_matches_return_empty_word_search_reply() {
        let name_result = NameSearchResult {
            tier: MatchTier::ExactShort,
            total_matches: 12,
            top_pieces: (0..5)
                .map(|index| {
                    piece(
                        &format!("src/gone{index}.rs"),
                        "Gone::parse",
                        index + 1,
                        index + 2,
                        "gone",
                        5,
                    )
                })
                .collect(),
            overflow: (5..10)
                .map(|index| {
                    piece_info(
                        &format!("src/gone{index}.rs"),
                        "Gone::parse",
                        index + 1,
                        index + 2,
                        5,
                    )
                })
                .collect(),
            other_names: Vec::new(),
            other_names_more: 0,
        };
        let files: Vec<String> = (0..10).map(|index| format!("src/gone{index}.rs")).collect();
        let file_refs: Vec<&str> = files.iter().map(String::as_str).collect();
        let store = SearchStore::new(&file_refs, name_result);
        let states: Vec<(&str, FileFreshness)> = files
            .iter()
            .map(|path| (path.as_str(), FileFreshness::Deleted))
            .collect();
        let freshness = FakeFreshness::new(&states);

        let reply = execute_symbol_search(&store, &freshness, &query("parse", 1_000)).unwrap();

        assert_eq!(reply.tier, MatchTier::WordSearch);
        assert_eq!(reply.total_matches, 0);
        assert!(reply.matches.is_empty());
        assert!(reply.overflow.is_empty());
        assert_eq!(reply.hint, None);
    }

    #[test]
    fn first_match_exactly_filling_budget_is_not_truncated() {
        let code = "x".repeat(32);
        let name_result = NameSearchResult {
            tier: MatchTier::ExactFull,
            total_matches: 1,
            top_pieces: vec![piece("src/exact.rs", "Exact::hit", 1, 1, &code, 10)],
            overflow: Vec::new(),
            other_names: Vec::new(),
            other_names_more: 0,
        };
        let store = SearchStore::new(&["src/exact.rs"], name_result);
        let freshness = FakeFreshness::new(&[]);

        let reply = execute_symbol_search(&store, &freshness, &query("hit", 10)).unwrap();

        assert_eq!(reply.matches.len(), 1);
        assert_eq!(reply.matches[0].code.as_deref(), Some(code.as_str()));
        assert!(!reply.matches[0].truncated);
        assert_eq!(reply.estimated_tokens, 10);
        assert!(reply.overflow.is_empty());
    }

    #[test]
    fn stale_name_match_does_not_fall_through_to_word_search() {
        let name_result = NameSearchResult {
            tier: MatchTier::ExactFull,
            total_matches: 1,
            top_pieces: vec![piece("src/stale.rs", "S::hit", 1, 2, "old", 5)],
            overflow: Vec::new(),
            other_names: Vec::new(),
            other_names_more: 0,
        };
        let store = SearchStore::new(&["src/stale.rs"], name_result);
        let freshness = FakeFreshness::new(&[("src/stale.rs", FileFreshness::Stale)]);

        let reply = execute_symbol_search(&store, &freshness, &query("hit", 1_000)).unwrap();

        assert_eq!(reply.tier, MatchTier::ExactFull);
        assert_eq!(reply.total_matches, 1);
        assert_eq!(reply.matches.len(), 1);
        assert!(reply.matches[0].stale);
        assert_eq!(reply.matches[0].code, None);
        assert!(store.search_words_calls.lock().unwrap().is_empty());
    }

    #[test]
    fn word_search_terms_split_punctuation_keep_whole_tokens_and_stop_words() {
        assert_eq!(
            word_search_terms(" the, of: PolicyEngine::evaluate cafe\u{0301} foo_bar "),
            vec![
                "the".to_string(),
                "of".to_string(),
                "PolicyEngine".to_string(),
                "evaluate".to_string(),
                "caf\u{00e9}".to_string(),
                "foo_bar".to_string(),
            ]
        );
        assert!(word_search_terms(":: -- \t").is_empty());
    }

    #[test]
    fn word_search_fallback_fills_budget_without_five_code_cap_and_keeps_stop_words() {
        let words: Vec<Piece> = (0..10)
            .map(|index| {
                piece(
                    &format!("src/w{index}.rs"),
                    &format!("W::found{index}"),
                    1,
                    2,
                    "fn found() {}",
                    10,
                )
            })
            .collect();
        let files: Vec<String> = (0..10).map(|index| format!("src/w{index}.rs")).collect();
        let file_refs: Vec<&str> = files.iter().map(String::as_str).collect();
        let store = SearchStore::new(&file_refs, empty_name_result()).with_words(words.clone());
        let freshness = FakeFreshness::new(&[]);
        let scope = Scope {
            path_prefix: Some("src".into()),
            language: None,
            kind: None,
        };
        let query = SearchQuery {
            symbol: "the of cafe\u{0301}::found".into(),
            scope: scope.clone(),
            max_tokens: 60,
        };

        let reply = execute_symbol_search(&store, &freshness, &query).unwrap();

        assert_eq!(reply.tier, MatchTier::WordSearch);
        assert_eq!(reply.total_matches, 10);
        assert_eq!(reply.matches.len(), 6);
        assert!(reply.matches.len() > DEFAULT_CODE_LIMIT);
        for (index, expected) in words.iter().take(6).enumerate() {
            assert_eq!(reply.matches[index].info, expected.info);
            assert_eq!(reply.matches[index].code.as_deref(), Some("fn found() {}"));
        }
        assert_eq!(reply.overflow.len(), 4);
        for (index, expected) in words[6..].iter().enumerate() {
            assert_eq!(reply.overflow[index].info, expected.info);
        }
        assert_eq!(reply.estimated_tokens, 60);
        assert!(reply.other_names.is_empty());
        assert_eq!(reply.other_names_more, 0);
        assert!(reply.hint.is_some());
        assert_eq!(
            store.search_words_calls.lock().unwrap().as_slice(),
            &[(
                vec![
                    "the".to_string(),
                    "of".to_string(),
                    "caf\u{00e9}".to_string(),
                    "found".to_string(),
                ],
                scope,
                WORD_SEARCH_CANDIDATE_LIMIT,
            )]
        );
    }

    #[test]
    fn word_search_applies_freshness_and_truncates_only_first_oversized_match() {
        let oversized_code = format!("0123456789\n{}", "x".repeat(100));
        let words = vec![
            piece("src/deleted.rs", "D::w", 1, 1, "gone", 5),
            piece("src/oversized.rs", "O::w", 5, 7, &oversized_code, 50),
            piece("src/stale.rs", "S::w", 1, 2, "old code", 40),
            piece("src/worktree.rs", "W::w", 1, 2, "main code", 2),
            piece("src/late.rs", "L::w", 1, 2, "too big", 99),
            piece("src/fit.rs", "F::w", 1, 2, "fit", 1),
        ];
        let files = [
            "src/deleted.rs",
            "src/oversized.rs",
            "src/stale.rs",
            "src/worktree.rs",
            "src/late.rs",
            "src/fit.rs",
        ];
        let store = SearchStore::new(&files, empty_name_result()).with_words(words);
        let freshness = FakeFreshness::new(&[
            ("src/deleted.rs", FileFreshness::Deleted),
            ("src/stale.rs", FileFreshness::Stale),
            ("src/worktree.rs", FileFreshness::WorktreeModified),
        ]);

        let reply = execute_symbol_search(&store, &freshness, &query("w", 26)).unwrap();

        assert_eq!(reply.tier, MatchTier::WordSearch);
        assert_eq!(reply.total_matches, 5);
        assert_eq!(reply.matches.len(), 4);
        let truncated = &reply.matches[0];
        assert_eq!(truncated.info.rel_path, "src/oversized.rs");
        assert!(truncated.truncated);
        assert_eq!(truncated.code.as_deref(), Some("0123456789"));
        assert_eq!(truncated.info.start_line, 5);
        assert_eq!(truncated.info.end_line, 7);
        let truncated_tokens = estimate_tokens(10, Some(Language::Rust));
        assert!(reply.matches[1].stale);
        assert_eq!(reply.matches[1].code, None);
        assert!(!reply.matches[1].truncated);
        assert!(reply.matches[2].worktree_modified);
        assert_eq!(reply.matches[2].code.as_deref(), Some("main code"));
        assert_eq!(reply.matches[3].info.rel_path, "src/fit.rs");
        assert_eq!(reply.matches[3].code.as_deref(), Some("fit"));
        assert_eq!(reply.overflow.len(), 1);
        assert_eq!(reply.overflow[0].info.rel_path, "src/late.rs");
        assert_eq!(reply.estimated_tokens, truncated_tokens + 20 + 2 + 1);
        assert!(reply.other_names.is_empty());
    }

    #[test]
    fn word_search_all_deleted_returns_empty_reply() {
        let store = SearchStore::new(&["src/gone.rs"], empty_name_result())
            .with_words(vec![piece("src/gone.rs", "G::w", 1, 2, "gone", 5)]);
        let freshness = FakeFreshness::new(&[("src/gone.rs", FileFreshness::Deleted)]);

        let reply = execute_symbol_search(&store, &freshness, &query("gone", 1_000)).unwrap();

        assert_eq!(reply.tier, MatchTier::WordSearch);
        assert_eq!(reply.total_matches, 0);
        assert!(reply.matches.is_empty());
        assert!(reply.overflow.is_empty());
        assert!(reply.other_names.is_empty());
        assert_eq!(reply.estimated_tokens, 0);
        assert_eq!(reply.hint, None);
    }

    #[test]
    fn missing_file_record_is_treated_as_deleted() {
        let name_result = NameSearchResult {
            tier: MatchTier::ExactFull,
            total_matches: 1,
            top_pieces: vec![piece("src/missing.rs", "M::hit", 1, 2, "code", 5)],
            overflow: Vec::new(),
            other_names: Vec::new(),
            other_names_more: 0,
        };
        let store = SearchStore::new(&[], name_result);
        let freshness = FakeFreshness::new(&[]);

        let reply = execute_symbol_search(&store, &freshness, &query("hit", 1_000)).unwrap();

        assert_eq!(reply.tier, MatchTier::WordSearch);
        assert_eq!(reply.total_matches, 0);
        assert!(reply.matches.is_empty());
        assert!(freshness.calls.lock().unwrap().is_empty());
    }

    #[test]
    fn stale_matches_are_budgeted_and_demoted_to_overflow() {
        let top = vec![
            piece("src/s0.rs", "S::hit0", 1, 2, "old0", 5),
            piece("src/s1.rs", "S::hit1", 3, 4, "old1", 5),
            piece("src/s2.rs", "S::hit2", 5, 6, "old2", 5),
            piece("src/s3.rs", "S::hit3", 7, 8, "old3", 5),
        ];
        let name_result = NameSearchResult {
            tier: MatchTier::ExactShort,
            total_matches: 4,
            top_pieces: top,
            overflow: Vec::new(),
            other_names: Vec::new(),
            other_names_more: 0,
        };
        let store = SearchStore::new(
            &["src/s0.rs", "src/s1.rs", "src/s2.rs", "src/s3.rs"],
            name_result,
        );
        let freshness = FakeFreshness::new(&[
            ("src/s0.rs", FileFreshness::Stale),
            ("src/s1.rs", FileFreshness::Stale),
            ("src/s2.rs", FileFreshness::Stale),
            ("src/s3.rs", FileFreshness::Stale),
        ]);

        let reply = execute_symbol_search(&store, &freshness, &query("hit", 30)).unwrap();

        assert_eq!(reply.matches.len(), 1);
        assert!(reply.matches[0].stale);
        assert_eq!(reply.matches[0].code, None);
        assert_eq!(reply.estimated_tokens, 20);
        assert!(reply.estimated_tokens <= 30);
        assert_eq!(reply.overflow.len(), 3);
        assert!(reply.overflow.iter().all(|item| item.stale));
        assert_eq!(reply.total_matches, 4);
        assert!(reply.hint.is_some());

        let name_result = NameSearchResult {
            tier: MatchTier::ExactShort,
            total_matches: 1,
            top_pieces: vec![piece("src/s0.rs", "S::hit0", 1, 2, "old0", 5)],
            overflow: Vec::new(),
            other_names: Vec::new(),
            other_names_more: 0,
        };
        let store = SearchStore::new(&["src/s0.rs"], name_result);
        let reply = execute_symbol_search(&store, &freshness, &query("hit", 5)).unwrap();
        assert!(reply.matches.is_empty());
        assert_eq!(reply.estimated_tokens, 0);
        assert_eq!(reply.overflow.len(), 1);
        assert!(reply.overflow[0].stale);
        assert_eq!(reply.total_matches, 1);
        assert!(reply.hint.is_some());
    }

    #[test]
    fn stale_match_before_oversized_fresh_match_uses_remaining_budget() {
        let code = format!("{}\n{}", "0123456789\n".repeat(7), "x".repeat(100));
        let name_result = NameSearchResult {
            tier: MatchTier::ExactFull,
            total_matches: 2,
            top_pieces: vec![
                piece("src/stale.rs", "S::hit", 1, 2, "old", 5),
                piece("src/fresh.rs", "F::hit", 5, 13, &code, 50),
            ],
            overflow: Vec::new(),
            other_names: Vec::new(),
            other_names_more: 0,
        };
        let store = SearchStore::new(&["src/stale.rs", "src/fresh.rs"], name_result);
        let freshness = FakeFreshness::new(&[("src/stale.rs", FileFreshness::Stale)]);

        let reply = execute_symbol_search(&store, &freshness, &query("hit", 25)).unwrap();

        assert_eq!(reply.matches.len(), 2);
        assert!(reply.matches[0].stale);
        assert_eq!(reply.matches[0].code, None);
        assert!(reply.matches[1].truncated);
        assert_eq!(reply.matches[1].code.as_deref(), Some("0123456789"));
        assert_eq!(reply.matches[1].info.start_line, 5);
        assert_eq!(reply.matches[1].info.end_line, 13);
        assert_eq!(reply.estimated_tokens, 23);
        assert!(reply.estimated_tokens <= 25);
    }

    #[test]
    fn word_search_budgets_stale_matches_and_caps_overflow_at_five() {
        let stale_words: Vec<Piece> = (0..10)
            .map(|index| {
                piece(
                    &format!("src/s{index}.rs"),
                    &format!("S::w{index}"),
                    1,
                    2,
                    "old code",
                    5,
                )
            })
            .collect();
        let stale_files: Vec<String> = (0..10).map(|index| format!("src/s{index}.rs")).collect();
        let stale_refs: Vec<&str> = stale_files.iter().map(String::as_str).collect();
        let store = SearchStore::new(&stale_refs, empty_name_result()).with_words(stale_words);
        let states: Vec<(&str, FileFreshness)> = stale_files
            .iter()
            .map(|path| (path.as_str(), FileFreshness::Stale))
            .collect();
        let freshness = FakeFreshness::new(&states);

        let reply = execute_symbol_search(&store, &freshness, &query("w", 50)).unwrap();

        assert_eq!(reply.tier, MatchTier::WordSearch);
        assert_eq!(reply.total_matches, 10);
        assert_eq!(reply.matches.len(), 2);
        assert!(
            reply
                .matches
                .iter()
                .all(|item| item.stale && item.code.is_none())
        );
        assert_eq!(reply.estimated_tokens, 40);
        assert!(reply.estimated_tokens <= 50);
        assert_eq!(reply.overflow.len(), DEFAULT_LIST_LIMIT);
        assert!(reply.overflow.iter().all(|item| item.stale));
        assert!(reply.hint.is_some());

        let fresh_words: Vec<Piece> = (0..8)
            .map(|index| {
                piece(
                    &format!("src/f{index}.rs"),
                    &format!("F::w{index}"),
                    1,
                    2,
                    "fn fit() {}",
                    10,
                )
            })
            .collect();
        let fresh_files: Vec<String> = (0..8).map(|index| format!("src/f{index}.rs")).collect();
        let fresh_refs: Vec<&str> = fresh_files.iter().map(String::as_str).collect();
        let store = SearchStore::new(&fresh_refs, empty_name_result()).with_words(fresh_words);
        let freshness = FakeFreshness::new(&[]);
        let reply = execute_symbol_search(&store, &freshness, &query("w", 20)).unwrap();
        assert_eq!(reply.matches.len(), 2);
        assert_eq!(reply.estimated_tokens, 20);
        assert_eq!(reply.overflow.len(), DEFAULT_LIST_LIMIT);
        assert_eq!(reply.total_matches, 8);
        assert!(reply.hint.is_some());
    }

    #[test]
    fn truncated_first_match_exactly_filling_remaining_budget_stays_in_matches() {
        let code = format!("0123456789\n{}", "x".repeat(100));
        let name_result = NameSearchResult {
            tier: MatchTier::ExactFull,
            total_matches: 2,
            top_pieces: vec![
                piece("src/stale.rs", "S::hit", 1, 2, "old", 5),
                piece("src/fresh.rs", "F::hit", 5, 6, &code, 50),
            ],
            overflow: Vec::new(),
            other_names: Vec::new(),
            other_names_more: 0,
        };
        let store = SearchStore::new(&["src/stale.rs", "src/fresh.rs"], name_result);
        let freshness = FakeFreshness::new(&[("src/stale.rs", FileFreshness::Stale)]);

        let reply = execute_symbol_search(&store, &freshness, &query("hit", 23)).unwrap();

        assert_eq!(reply.matches.len(), 2);
        assert!(reply.matches[0].stale);
        assert!(reply.matches[1].truncated);
        assert_eq!(reply.matches[1].code.as_deref(), Some("0123456789"));
        assert_eq!(reply.estimated_tokens, 23);
        assert!(reply.estimated_tokens <= 23);
        assert!(reply.overflow.is_empty());
        assert_eq!(reply.total_matches, 2);
        assert_eq!(reply.hint, None);
    }

    #[test]
    fn stale_match_exactly_filling_budget_stays_in_matches() {
        let name_result = NameSearchResult {
            tier: MatchTier::ExactShort,
            total_matches: 1,
            top_pieces: vec![piece("src/s0.rs", "S::hit", 1, 2, "old", 5)],
            overflow: Vec::new(),
            other_names: Vec::new(),
            other_names_more: 0,
        };
        let store = SearchStore::new(&["src/s0.rs"], name_result);
        let freshness = FakeFreshness::new(&[("src/s0.rs", FileFreshness::Stale)]);

        let reply = execute_symbol_search(&store, &freshness, &query("hit", 20)).unwrap();

        assert_eq!(reply.matches.len(), 1);
        assert!(reply.matches[0].stale);
        assert_eq!(reply.matches[0].code, None);
        assert_eq!(reply.estimated_tokens, 20);
        assert!(reply.overflow.is_empty());
        assert_eq!(reply.total_matches, 1);
        assert_eq!(reply.hint, None);
    }

    #[test]
    fn oversized_first_match_is_demoted_when_remaining_budget_cannot_fit_line_one() {
        let first_line = "0123456789012345678901234567";
        let code = format!("{first_line}\nshort");
        let name_result = NameSearchResult {
            tier: MatchTier::ExactFull,
            total_matches: 2,
            top_pieces: vec![
                piece("src/stale.rs", "S::hit", 1, 2, "old", 5),
                piece("src/fresh.rs", "F::hit", 5, 6, &code, 50),
            ],
            overflow: Vec::new(),
            other_names: Vec::new(),
            other_names_more: 0,
        };
        let store = SearchStore::new(&["src/stale.rs", "src/fresh.rs"], name_result);
        let freshness = FakeFreshness::new(&[("src/stale.rs", FileFreshness::Stale)]);

        let reply = execute_symbol_search(&store, &freshness, &query("hit", 25)).unwrap();

        assert_eq!(reply.matches.len(), 1);
        assert!(reply.matches[0].stale);
        assert_eq!(reply.estimated_tokens, 20);
        assert!(reply.estimated_tokens <= 25);
        assert_eq!(reply.overflow.len(), 1);
        assert_eq!(reply.overflow[0].info.rel_path, "src/fresh.rs");
        assert!(!reply.overflow[0].stale);
        assert_eq!(reply.total_matches, 2);
        assert!(reply.hint.is_some());
    }

    #[test]
    fn store_errors_propagate_from_search() {
        let mut store = SearchStore::new(&[], empty_name_result());
        store.fail_find_name = true;
        let freshness = FakeFreshness::new(&[]);
        let err = execute_symbol_search(&store, &freshness, &query("hit", 100)).unwrap_err();
        assert!(matches!(err, StoreError::Corrupted(_)));

        let mut store = SearchStore::new(&[], empty_name_result());
        store.fail_search_words = true;
        let err = execute_symbol_search(&store, &freshness, &query("hit", 100)).unwrap_err();
        assert!(matches!(err, StoreError::Backend(_)));

        let name_result = NameSearchResult {
            tier: MatchTier::ExactFull,
            total_matches: 1,
            top_pieces: vec![piece("src/a.rs", "A::hit", 1, 2, "code", 5)],
            overflow: Vec::new(),
            other_names: Vec::new(),
            other_names_more: 0,
        };
        let mut store = SearchStore::new(&["src/a.rs"], name_result);
        store.fail_file = true;
        let err = execute_symbol_search(&store, &freshness, &query("hit", 1_000)).unwrap_err();
        assert!(matches!(err, StoreError::Backend(_)));
    }
}
