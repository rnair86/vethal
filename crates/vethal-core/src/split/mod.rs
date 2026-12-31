//! Source normalization and splitting into indexable pieces.

use std::collections::HashSet;

use crate::domain::PieceInput;

mod normalize;
mod oversize;
mod rust;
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
/// Strips a leading UTF-8 BOM and normalizes `\r\n` and `\r` to `\n`. Rust files
/// use the structural `tree-sitter-rust` splitter, falling back to 80-line
/// windows for syntax-error gaps or unparseable input; other files use fallback
/// 80-line/15-line-overlap windows. Oversized Pieces are split into numbered
/// parts. Duplicate or contained parts from adjacent overlapping windows are
/// removed, then each window's surviving parts are renumbered `1..=m` with
/// `part_count = m`. Empty and whitespace-only files return no Pieces.
pub fn split_file(rel_path: &str, source: &str) -> SplitOutput {
    let language = Language::from_path(rel_path);
    let normalized = normalize::normalize_source(source);
    let line_index = normalize::LineIndex::new(&normalized);
    let lines = line_index.lines(&normalized);

    if language == Some(Language::Rust) {
        return SplitOutput {
            language,
            pieces: rust::split_rust(rel_path, &normalized, &lines, line_index.line_starts()),
        };
    }

    let window_pieces = window::split_windows(rel_path, &lines, 1, language);
    SplitOutput {
        language,
        pieces: assemble_window_pieces(window_pieces, language),
    }
}

/// Oversizes and de-duplicates overlapping fallback-window Pieces, then
/// renumbers surviving parts per window.
pub(crate) fn assemble_window_pieces(
    window_pieces: Vec<PieceInput>,
    language: Option<Language>,
) -> Vec<PieceInput> {
    let mut kept_by_window: Vec<Vec<PieceInput>> = Vec::new();
    let mut window_was_split: Vec<bool> = Vec::new();
    let mut seen_in_earlier_windows = HashSet::new();
    let mut previous_window: Option<usize> = None;

    for window_piece in window_pieces {
        let window_parts = oversize::split_oversize(window_piece, language);
        let was_split = window_parts.iter().any(|piece| piece.info.part.is_some());
        let mut current = Vec::new();
        let mut window_keys = Vec::new();
        for piece in window_parts {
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

        if let Some(previous_index) = previous_window {
            current.retain(|piece| {
                !kept_by_window[previous_index]
                    .iter()
                    .any(|earlier| strictly_contains(earlier, piece))
            });
            kept_by_window[previous_index]
                .retain(|piece| !current.iter().any(|later| strictly_contains(later, piece)));
        }
        seen_in_earlier_windows.extend(window_keys);
        window_was_split.push(was_split);
        kept_by_window.push(current);
        previous_window = Some(kept_by_window.len() - 1);
    }

    let mut pieces = Vec::new();
    for (window_parts, was_split) in kept_by_window.into_iter().zip(window_was_split) {
        if window_parts.is_empty() {
            continue;
        }
        if was_split {
            let part_count = u32::try_from(window_parts.len()).expect("part count fits u32");
            for (index, mut piece) in window_parts.into_iter().enumerate() {
                let part_number = u32::try_from(index + 1).expect("part number fits u32");
                piece.info.part = Some(part_number);
                piece.info.part_count = Some(part_count);
                pieces.push(piece);
            }
        } else {
            pieces.extend(window_parts);
        }
    }
    pieces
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
    fn split_file_routes_rust_parse_errors_to_fallback_windows() {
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

    #[test]
    fn split_file_renumbers_surviving_parts_after_overlap_removal() {
        let mut lines: Vec<String> = (0..100).map(|index| format!("line {index}")).collect();
        lines[9] = "x".repeat(8_000);
        lines[69] = "y".repeat(8_000);
        let source = lines.join("\n");
        let output = split_file("big.txt", &source);

        let ranges: Vec<(u32, u32)> = output
            .pieces
            .iter()
            .map(|piece| (piece.info.start_line, piece.info.end_line))
            .collect();
        assert_eq!(
            ranges,
            vec![
                (1, 9),
                (10, 10),
                (10, 10),
                (11, 69),
                (70, 70),
                (70, 70),
                (71, 100),
            ]
        );
        let part_info: Vec<(Option<u32>, Option<u32>)> = output
            .pieces
            .iter()
            .map(|piece| (piece.info.part, piece.info.part_count))
            .collect();
        assert_eq!(
            part_info,
            vec![
                (Some(1), Some(6)),
                (Some(2), Some(6)),
                (Some(3), Some(6)),
                (Some(4), Some(6)),
                (Some(5), Some(6)),
                (Some(6), Some(6)),
                (Some(1), Some(1)),
            ]
        );
        assert_eq!(output.pieces[1].code.len(), 7_000);
        assert_eq!(output.pieces[2].code.len(), 1_000);
        assert_eq!(output.pieces[4].code.len(), 7_000);
        assert_eq!(output.pieces[5].code.len(), 1_000);
    }

    #[test]
    fn split_file_renumbers_single_surviving_part_from_split_windows() {
        let lines: Vec<String> = (0..160).map(|_| "x".repeat(90)).collect();
        let source = lines.join("\n");
        let output = split_file("big.txt", &source);

        let ranges: Vec<(u32, u32)> = output
            .pieces
            .iter()
            .map(|piece| (piece.info.start_line, piece.info.end_line))
            .collect();
        assert_eq!(ranges, vec![(1, 76), (66, 141), (131, 160)]);
        let part_info: Vec<(Option<u32>, Option<u32>)> = output
            .pieces
            .iter()
            .map(|piece| (piece.info.part, piece.info.part_count))
            .collect();
        assert_eq!(
            part_info,
            vec![(Some(1), Some(1)), (Some(1), Some(1)), (None, None),]
        );
    }
}
