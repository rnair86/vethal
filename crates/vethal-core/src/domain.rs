//! Canonical domain types shared by every Vethal crate.

/// Kind of a [`Piece`], such as a function, method, or container.
///
/// The fixed set of allowed kinds is finalized with the splitters.
pub type ChunkKind = String;

/// Indexed metadata for one source file in a Project's Main Copy.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileRecord {
    /// Project-relative path using forward slashes.
    pub rel_path: String,
    /// SHA-256 of the original file bytes.
    pub sha256: String,
    /// Original file size in bytes.
    pub size: u64,
    /// Modification time in nanoseconds since the Unix epoch.
    pub mtime_ns: i64,
    /// Detected programming language, if known.
    pub language: Option<String>,
    /// Whether the file was generated.
    pub generated: bool,
    /// When the file was indexed.
    pub indexed_at: i64,
}

/// Metadata for one Piece without its code body.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PieceInfo {
    /// Project-relative path using forward slashes.
    pub rel_path: String,
    /// Canonical Symbol Name (`Type::member`), if the Piece is named.
    pub symbol_name: Option<String>,
    /// Final segment of the Symbol Name, if the Piece is named.
    pub symbol_tail: Option<String>,
    /// Trait name associated with the Piece, if any.
    pub trait_name: Option<String>,
    /// Kind of Piece, such as a function, method, or container.
    pub chunk_kind: String,
    /// First line covered by the Piece (1-based, inclusive).
    pub start_line: u32,
    /// Last line covered by the Piece (1-based, inclusive).
    pub end_line: u32,
    /// Line of the definition itself, if the Piece has one.
    pub def_line: Option<u32>,
    /// Part number when an oversized Piece is split, if applicable.
    pub part: Option<u32>,
    /// Total number of parts when an oversized Piece is split, if applicable.
    pub part_count: Option<u32>,
    /// Token Estimate for the Piece.
    pub token_count: u32,
}

/// One indexed unit of source code with its metadata and normalized text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Piece {
    /// Metadata for the Piece.
    pub info: PieceInfo,
    /// Normalized UTF-8 code without a BOM and with `\n` line endings.
    pub code: String,
}

/// Input for indexing one Piece, including the search words needed on write.
///
/// Search words build the word index and are not returned by read operations,
/// which return [`Piece`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PieceInput {
    /// Metadata for the Piece.
    pub info: PieceInfo,
    /// Normalized UTF-8 code without a BOM and with `\n` line endings.
    pub code: String,
    /// Search words tokenized from the Piece for word search.
    pub tokenized_code: String,
}

/// Optional narrowing constraints applied inside every Match Tier of a search.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Scope {
    /// Restricts matches to files under this relative path prefix.
    pub path_prefix: Option<String>,
    /// Restricts matches to this programming language.
    pub language: Option<String>,
    /// Restricts matches to this Piece kind.
    pub kind: Option<String>,
}

/// Ordered search stages; Vethal stops at the first stage that produces matches.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MatchTier {
    /// Exact full Symbol Name match.
    ExactFull,
    /// Exact Symbol Tail match.
    ExactShort,
    /// Partial Symbol Name match.
    PartialName,
    /// Lexical word search fallback.
    WordSearch,
}

/// Structured result of an `IndexStore::find_name` lookup.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NameSearchResult {
    /// Winning Match Tier.
    pub tier: MatchTier,
    /// Total number of matches in the winning tier.
    pub total_matches: u64,
    /// Top matches with code, up to `code_limit`.
    pub top_pieces: Vec<Piece>,
    /// Additional matches without code, up to `list_limit`.
    pub overflow: Vec<PieceInfo>,
    /// Other matching names containing the query text, up to `list_limit`.
    pub other_names: Vec<PieceInfo>,
    /// Count of additional matching names beyond `other_names`.
    pub other_names_more: u64,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scope_default_has_all_filters_unset() {
        let scope = Scope::default();

        assert_eq!(scope.path_prefix, None);
        assert_eq!(scope.language, None);
        assert_eq!(scope.kind, None);
    }

    #[test]
    fn piece_input_carries_search_words_but_piece_does_not() {
        let info = PieceInfo {
            rel_path: "src/policy.rs".into(),
            symbol_name: Some("PolicyEngine::evaluate".into()),
            symbol_tail: Some("evaluate".into()),
            trait_name: None,
            chunk_kind: "method".into(),
            start_line: 10,
            end_line: 14,
            def_line: Some(10),
            part: None,
            part_count: None,
            token_count: 18,
        };
        let input = PieceInput {
            info: info.clone(),
            code: "fn evaluate(&self) {}\n".into(),
            tokenized_code: "PolicyEngine evaluate fn evaluate self".into(),
        };
        let piece = Piece {
            info: input.info.clone(),
            code: input.code.clone(),
        };

        assert_eq!(
            input.tokenized_code,
            "PolicyEngine evaluate fn evaluate self"
        );
        assert_eq!(piece.info, info);
        assert_eq!(piece.code, "fn evaluate(&self) {}\n");
    }
}
