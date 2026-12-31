//! Source normalization and splitting into indexable pieces.

use std::collections::HashSet;

use crate::domain::PieceInput;

mod normalize;
mod oversize;
mod tokens;
mod window;

pub use tokens::{estimate_tokens, symbol_tail, tokenize_search_words};

/// Languages with dedicated structural splitters (extensible in Milestone 2.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Language {
    /// Rust source files (`.rs`).
    Rust,
}

impl Language {
    /// Detects a language from a project-relative path extension (case-insensitive).
    pub fn from_path(rel_path: &str) -> Option<Self> {
        let file_name = rel_path.rsplit(['/', '\\']).next().unwrap_or(rel_path);
        let (stem, extension) = file_name.rsplit_once('.')?;
        if !stem.is_empty() && extension.eq_ignore_ascii_case("rs") {
            Some(Self::Rust)
        } else {
            None
        }
    }

    /// Canonical display string stored in `FileRecord.language`.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Rust => "Rust",
        }
    }
}

/// Output of splitting one normalized UTF-8 source file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SplitOutput {
    /// Detected language, or `None` for fallback-windowed files.
    pub language: Option<Language>,
    /// Pieces ready for `IndexStore::replace_file`.
    pub pieces: Vec<PieceInput>,
}

/// Splits one source file into indexed Pieces ready for `IndexStore::replace_file`.
///
/// Strips a leading UTF-8 BOM and normalizes `\r\n` and `\r` to `\n`. Fallback
/// 80-line/15-line-overlap windows are emitted until structural Rust parsing
/// lands, and oversized Pieces are split into numbered parts. Empty and
/// whitespace-only files return no Pieces.
pub fn split_file(rel_path: &str, source: &str) -> SplitOutput {
    let language = Language::from_path(rel_path);
    let normalized = normalize::normalize_source(source);
    let line_index = normalize::LineIndex::new(&normalized);
    let lines = line_index.lines(&normalized);
    let mut pieces = Vec::new();
    let mut pending: Vec<PieceInput> = Vec::new();
    let mut seen_in_earlier_windows = HashSet::new();
    for window_piece in window::split_windows(rel_path, &lines, 1, language) {
        let mut current = Vec::new();
        let mut window_keys = Vec::new();
        for piece in oversize::split_oversize(window_piece, language) {
            let key = (
                piece.info.start_line,
                piece.info.end_line,
                piece.code.clone(),
            );
            if seen_in_earlier_windows.contains(&key) {
                continue;
            }
            window_keys.push(key);
            current.push(piece);
        }

        current.retain(|piece| {
            !pending
                .iter()
                .any(|earlier| strictly_contains(earlier, piece))
        });
        pending.retain(|piece| !current.iter().any(|later| strictly_contains(later, piece)));
        pieces.append(&mut pending);
        pending = current;
        seen_in_earlier_windows.extend(window_keys);
    }
    pieces.append(&mut pending);
    SplitOutput { language, pieces }
}

fn strictly_contains(outer: &PieceInput, inner: &PieceInput) -> bool {
    let outer_start = outer.info.start_line;
    let outer_end = outer.info.end_line;
    let inner_start = inner.info.start_line;
    let inner_end = inner.info.end_line;
    if inner_start < outer_start || inner_end > outer_end {
        return false;
    }
    if inner_start == outer_start && inner_end == outer_end {
        return false;
    }

    let outer_lines: Vec<&str> = outer.code.split('\n').collect();
    let first = (inner_start - outer_start) as usize;
    let last = (inner_end - outer_start) as usize;
    if last >= outer_lines.len() {
        return false;
    }
    outer_lines[first..=last].join("\n") == inner.code
}

#[cfg(test)]
mod tests {
    use super::*;

    fn numbered_lines(count: usize) -> Vec<String> {
        (1..=count).map(|line| format!("line {line}")).collect()
    }

    #[test]
    fn language_from_path_detects_rust_case_insensitively() {
        assert_eq!(Language::from_path("src/lib.rs"), Some(Language::Rust));
        assert_eq!(Language::from_path("SRC/LIB.RS"), Some(Language::Rust));
        assert_eq!(Language::from_path(r"src\main.Rs"), Some(Language::Rust));
        assert_eq!(Language::from_path("src/lib.ts"), None);
        assert_eq!(Language::from_path("src/rs"), None);
        assert_eq!(Language::from_path(".rs"), None);
        assert_eq!(Language::from_path("src/lib.rs.bak"), None);
        assert_eq!(Language::from_path(""), None);
        assert_eq!(Language::Rust.as_str(), "Rust");
    }

    #[test]
    fn split_file_emits_160_line_plain_text_fallback_windows() {
        let source = numbered_lines(160).join("\n") + "\n";
        let output = split_file("docs/notes.txt", &source);

        assert_eq!(output.language, None);
        let ranges: Vec<(u32, u32)> = output
            .pieces
            .iter()
            .map(|piece| (piece.info.start_line, piece.info.end_line))
            .collect();
        assert_eq!(ranges, vec![(1, 80), (66, 145), (131, 160)]);
        for piece in &output.pieces {
            assert_eq!(piece.info.chunk_kind, "block");
            assert_eq!(
                piece.info.token_count,
                estimate_tokens(piece.code.len(), None)
            );
        }
    }

    #[test]
    fn split_file_detects_rust_and_still_uses_fallback_windows_temporarily() {
        let source = numbered_lines(90).join("\n") + "\n";
        let output = split_file("src/lib.rs", &source);

        assert_eq!(output.language, Some(Language::Rust));
        let ranges: Vec<(u32, u32)> = output
            .pieces
            .iter()
            .map(|piece| (piece.info.start_line, piece.info.end_line))
            .collect();
        assert_eq!(ranges, vec![(1, 80), (66, 90)]);
        for piece in &output.pieces {
            assert_eq!(
                piece.info.token_count,
                estimate_tokens(piece.code.len(), Some(Language::Rust))
            );
        }
    }

    #[test]
    fn split_file_returns_no_pieces_for_empty_or_whitespace_only_sources() {
        for (rel_path, source) in [
            ("empty.rs", ""),
            ("empty.txt", ""),
            ("blank.txt", " \r\n\t\r\n"),
            ("bom_only.rs", "\u{FEFF}"),
            ("bom_ws.txt", "\u{FEFF}\r\n  "),
        ] {
            let output = split_file(rel_path, source);
            assert!(
                output.pieces.is_empty(),
                "expected no pieces for {rel_path:?} {source:?}"
            );
        }
        assert_eq!(split_file("empty.rs", "").language, Some(Language::Rust));
        assert_eq!(split_file("empty.txt", "").language, None);
    }

    #[test]
    fn split_file_applies_oversize_splitting_to_fallback_windows() {
        let line = "a".repeat(7_001);
        let output = split_file("big.txt", &line);

        assert_eq!(output.pieces.len(), 2);
        assert_eq!(output.pieces[0].info.start_line, 1);
        assert_eq!(output.pieces[0].info.end_line, 1);
        assert_eq!(output.pieces[1].info.start_line, 1);
        assert_eq!(output.pieces[1].info.end_line, 1);
        assert_eq!(output.pieces[0].info.part, Some(1));
        assert_eq!(output.pieces[0].info.part_count, Some(2));
        assert_eq!(output.pieces[1].info.part, Some(2));
        assert_eq!(output.pieces[1].info.part_count, Some(2));
        assert_eq!(output.pieces[0].code.len(), 7_000);
        assert_eq!(output.pieces[1].code.len(), 1);
        assert_eq!(
            output.pieces[0].code.len() + output.pieces[1].code.len(),
            line.len()
        );
    }

    #[test]
    fn split_file_deduplicates_oversize_parts_from_overlapping_windows() {
        let mut lines: Vec<String> = (0..100).map(|index| format!("line {index}")).collect();
        lines[69] = "x".repeat(20_000);
        let source = lines.join("\n");
        let output = split_file("big.txt", &source);

        let ranges: Vec<(u32, u32)> = output
            .pieces
            .iter()
            .map(|piece| (piece.info.start_line, piece.info.end_line))
            .collect();
        assert_eq!(
            ranges,
            vec![(1, 69), (70, 70), (70, 70), (70, 70), (71, 100)]
        );

        let long_chunks: Vec<&PieceInput> = output
            .pieces
            .iter()
            .filter(|piece| piece.info.start_line == 70 && piece.info.end_line == 70)
            .collect();
        assert_eq!(long_chunks.len(), 3);
        assert_eq!(
            long_chunks
                .iter()
                .map(|piece| piece.code.len())
                .collect::<Vec<_>>(),
            vec![7_000, 7_000, 6_000]
        );
    }
}
