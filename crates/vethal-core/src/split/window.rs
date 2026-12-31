//! Fixed 80-line fallback windows with 15 lines of overlap.

use crate::domain::{PieceInfo, PieceInput};

use super::Language;
use super::tokens::{estimate_tokens, tokenize_search_words};

/// Maximum lines in one fallback window.
pub(crate) const WINDOW_LINES: usize = 80;
/// Distance between the starts of consecutive fallback windows.
pub(crate) const WINDOW_STRIDE: usize = 65;

/// Splits normalized lines into 80-line windows stepping by 65 lines.
///
/// `start_line_1based` is the original file line number of `normalized_lines[0]`.
/// Empty or whitespace-only input yields no Pieces. Each window carries a
/// 1-based inclusive line range, normalized code joined by `\n` without a
/// trailing newline, and `chunk_kind = "block"`.
pub(crate) fn split_windows(
    rel_path: &str,
    normalized_lines: &[&str],
    start_line_1based: u32,
    language: Option<Language>,
) -> Vec<PieceInput> {
    if normalized_lines.is_empty() || normalized_lines.iter().all(|line| line.trim().is_empty()) {
        return Vec::new();
    }

    let mut pieces = Vec::new();
    let mut start = 0;
    while start < normalized_lines.len() {
        let end = (start + WINDOW_LINES).min(normalized_lines.len());
        let window_lines = &normalized_lines[start..end];
        if !window_lines.iter().all(|line| line.trim().is_empty()) {
            let offset = u32::try_from(start).expect("line offset fits u32");
            let length = u32::try_from(end - start).expect("window length fits u32");
            let start_line = start_line_1based
                .checked_add(offset)
                .expect("line number fits u32");
            let end_line = start_line
                .checked_add(length - 1)
                .expect("line number fits u32");
            let code = window_lines.join("\n");
            pieces.push(window_piece(rel_path, code, start_line, end_line, language));
        }
        if end == normalized_lines.len() {
            break;
        }
        start += WINDOW_STRIDE;
    }
    pieces
}

fn window_piece(
    rel_path: &str,
    code: String,
    start_line: u32,
    end_line: u32,
    language: Option<Language>,
) -> PieceInput {
    let token_count = estimate_tokens(code.len(), language);
    let tokenized_code = tokenize_search_words(rel_path, None, None, &code);
    PieceInput {
        info: PieceInfo {
            rel_path: rel_path.to_string(),
            symbol_name: None,
            symbol_tail: None,
            trait_name: None,
            chunk_kind: "block".to_string(),
            start_line,
            end_line,
            def_line: None,
            part: None,
            part_count: None,
            token_count,
        },
        code,
        tokenized_code,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::split::tokenize_search_words;

    fn numbered_lines(count: usize) -> Vec<String> {
        (1..=count)
            .map(|line| format!("plain text line {line}"))
            .collect()
    }

    fn ranges_for(count: usize) -> Vec<(u32, u32)> {
        let owned = numbered_lines(count);
        let lines: Vec<&str> = owned.iter().map(String::as_str).collect();
        split_windows("notes.txt", &lines, 1, None)
            .into_iter()
            .map(|piece| (piece.info.start_line, piece.info.end_line))
            .collect()
    }

    #[test]
    fn windows_return_empty_for_empty_or_whitespace_only_inputs() {
        assert!(split_windows("notes.txt", &[], 1, None).is_empty());
        assert!(split_windows("notes.txt", &["", "   ", "\t"], 1, None).is_empty());
        assert!(split_windows("notes.txt", &[""], 7, Some(Language::Rust)).is_empty());
    }

    #[test]
    fn windows_cover_160_lines_with_80_line_stride_and_15_overlap() {
        let owned = numbered_lines(160);
        let lines: Vec<&str> = owned.iter().map(String::as_str).collect();
        let pieces = split_windows("docs/notes.txt", &lines, 1, None);

        let ranges: Vec<(u32, u32)> = pieces
            .iter()
            .map(|piece| (piece.info.start_line, piece.info.end_line))
            .collect();
        assert_eq!(ranges, vec![(1, 80), (66, 145), (131, 160)]);

        for piece in &pieces {
            let start = piece.info.start_line as usize;
            let end = piece.info.end_line as usize;
            let expected_code = lines[start - 1..end].join("\n");
            assert_eq!(piece.code, expected_code);
            assert_eq!(piece.info.rel_path, "docs/notes.txt");
            assert_eq!(piece.info.symbol_name, None);
            assert_eq!(piece.info.symbol_tail, None);
            assert_eq!(piece.info.trait_name, None);
            assert_eq!(piece.info.chunk_kind, "block");
            assert_eq!(piece.info.def_line, None);
            assert_eq!(piece.info.part, None);
            assert_eq!(piece.info.part_count, None);
            assert_eq!(
                piece.info.token_count,
                estimate_tokens(piece.code.len(), None)
            );
            assert_eq!(
                piece.tokenized_code,
                tokenize_search_words("docs/notes.txt", None, None, &piece.code)
            );
        }
    }

    #[test]
    fn windows_handle_79_80_81_145_200_and_211_line_boundaries() {
        assert_eq!(ranges_for(1), vec![(1, 1)]);
        assert_eq!(ranges_for(79), vec![(1, 79)]);
        assert_eq!(ranges_for(80), vec![(1, 80)]);
        assert_eq!(ranges_for(81), vec![(1, 80), (66, 81)]);
        assert_eq!(ranges_for(145), vec![(1, 80), (66, 145)]);
        assert_eq!(ranges_for(146), vec![(1, 80), (66, 145), (131, 146)]);
        assert_eq!(ranges_for(200), vec![(1, 80), (66, 145), (131, 200)]);
        assert_eq!(ranges_for(210), vec![(1, 80), (66, 145), (131, 210)]);
        assert_eq!(
            ranges_for(211),
            vec![(1, 80), (66, 145), (131, 210), (196, 211)]
        );
    }

    #[test]
    fn windows_skip_blank_windows_inside_non_blank_input() {
        let mut owned = vec![String::new(); 160];
        owned[0] = "first".to_string();
        owned[159] = "last".to_string();
        let lines: Vec<&str> = owned.iter().map(String::as_str).collect();

        let pieces = split_windows("notes.txt", &lines, 1, None);

        let ranges: Vec<(u32, u32)> = pieces
            .iter()
            .map(|piece| (piece.info.start_line, piece.info.end_line))
            .collect();
        assert_eq!(ranges, vec![(1, 80), (131, 160)]);
        assert!(pieces.iter().all(|piece| !piece.code.trim().is_empty()));
    }

    #[test]
    fn windows_offset_line_numbers_and_preserve_inner_blank_lines() {
        let lines = ["fn first() {}", "", "   ", "fn second() {}"];
        let pieces = split_windows("src/lib.rs", &lines, 10, Some(Language::Rust));

        assert_eq!(pieces.len(), 1);
        let piece = &pieces[0];
        assert_eq!(piece.info.start_line, 10);
        assert_eq!(piece.info.end_line, 13);
        assert_eq!(piece.code, "fn first() {}\n\n   \nfn second() {}");
        assert_eq!(
            piece.info.token_count,
            estimate_tokens(piece.code.len(), Some(Language::Rust))
        );
        assert_eq!(
            piece.tokenized_code,
            tokenize_search_words("src/lib.rs", None, None, &piece.code)
        );
    }
}
