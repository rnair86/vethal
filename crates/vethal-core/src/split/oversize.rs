//! Splits oversized Pieces into numbered parts within fixture size limits.

use crate::domain::{PieceInfo, PieceInput};

use super::Language;
use super::tokens::{estimate_tokens, tokenize_search_words};

/// Maximum lines allowed in an unsplit Piece.
pub(crate) const MAX_PIECE_LINES: usize = 200;
/// Maximum UTF-8 bytes allowed in an unsplit Piece.
pub(crate) const MAX_PIECE_BYTES: usize = 7_000;

const PART_WINDOW_LINES: usize = 80;
const PART_OVERLAP_LINES: usize = 15;
const PART_OVERLAP_BYTES: usize = 1_000;

struct PartSpan {
    start_index: usize,
    end_index: usize,
    code: String,
}

/// Splits `piece` when it exceeds 200 lines or 7,000 bytes.
///
/// The returned parts preserve symbol metadata, use 1-based inclusive line
/// numbers, have `part = Some(1..=n)` and `part_count = Some(n)`, and recompute
/// `token_count` and `tokenized_code` for each part's code. A Piece within both
/// limits is returned unchanged as a single-element vector.
pub(crate) fn split_oversize(piece: PieceInput, language: Option<Language>) -> Vec<PieceInput> {
    let lines: Vec<&str> = piece.code.split('\n').collect();
    if lines.len() <= MAX_PIECE_LINES && piece.code.len() <= MAX_PIECE_BYTES {
        return vec![piece];
    }

    let spans = split_parts(&lines);
    let part_count = u32::try_from(spans.len()).expect("part count fits u32");
    let original_info = piece.info;
    spans
        .into_iter()
        .enumerate()
        .map(|(index, span)| {
            let part_number = u32::try_from(index + 1).expect("part number fits u32");
            build_part(&original_info, span, part_number, part_count, language)
        })
        .collect()
}

fn split_parts(lines: &[&str]) -> Vec<PartSpan> {
    let Some(last_index) = lines.len().checked_sub(1) else {
        return Vec::new();
    };

    let mut parts = Vec::new();
    let mut start = 0usize;
    loop {
        if lines[start].len() > MAX_PIECE_BYTES {
            if !lines[start].trim().is_empty() {
                for (chunk_start, chunk_end) in utf8_chunks(lines[start], MAX_PIECE_BYTES) {
                    parts.push(PartSpan {
                        start_index: start,
                        end_index: start,
                        code: lines[start][chunk_start..chunk_end].to_string(),
                    });
                }
            }
            if start == last_index {
                break;
            }
            start += 1;
            continue;
        }

        let mut end = start;
        let mut bytes = lines[start].len();
        while end < last_index && end - start + 2 <= PART_WINDOW_LINES {
            let next_len = lines[end + 1].len();
            let candidate = bytes + 1 + next_len;
            if candidate > MAX_PIECE_BYTES {
                break;
            }
            end += 1;
            bytes = candidate;
        }
        if !lines[start..=end].iter().all(|line| line.trim().is_empty()) {
            parts.push(PartSpan {
                start_index: start,
                end_index: end,
                code: lines[start..=end].join("\n"),
            });
        }
        if end == last_index {
            break;
        }

        // Canonical Q8 overlap is capped at 15 lines / 1,000 bytes. Also
        // require the next part to include at least one new line, so a
        // near-7,000-byte next line cannot produce an overlap-only subset part.
        let window_len = end - start + 1;
        let max_overlap = (window_len - 1).min(PART_OVERLAP_LINES);
        let next_line_len = lines[end + 1].len();
        let mut overlap = 0usize;
        if next_line_len <= MAX_PIECE_BYTES {
            for candidate in (1..=max_overlap).rev() {
                let overlap_start = end + 1 - candidate;
                let overlap_bytes = line_slice_byte_len(lines, overlap_start, end);
                if overlap_bytes > PART_OVERLAP_BYTES {
                    continue;
                }
                if overlap_bytes + 1 + next_line_len <= MAX_PIECE_BYTES {
                    overlap = candidate;
                    break;
                }
            }
        }
        start = end - overlap + 1;
    }
    parts
}

fn line_slice_byte_len(lines: &[&str], start: usize, end: usize) -> usize {
    lines[start..=end]
        .iter()
        .enumerate()
        .map(|(offset, line)| line.len() + usize::from(offset > 0))
        .sum()
}

fn utf8_chunks(line: &str, max_bytes: usize) -> Vec<(usize, usize)> {
    let mut chunks = Vec::new();
    let mut start = 0;
    while start < line.len() {
        let mut end = (start + max_bytes).min(line.len());
        while !line.is_char_boundary(end) {
            end -= 1;
        }
        chunks.push((start, end));
        start = end;
    }
    chunks
}

fn build_part(
    original: &PieceInfo,
    span: PartSpan,
    part: u32,
    part_count: u32,
    language: Option<Language>,
) -> PieceInput {
    let start_offset = u32::try_from(span.start_index).expect("line offset fits u32");
    let end_offset = u32::try_from(span.end_index).expect("line offset fits u32");
    let mut info = original.clone();
    info.start_line = original
        .start_line
        .checked_add(start_offset)
        .expect("line number fits u32");
    info.end_line = original
        .start_line
        .checked_add(end_offset)
        .expect("line number fits u32");
    info.part = Some(part);
    info.part_count = Some(part_count);
    info.token_count = estimate_tokens(span.code.len(), language);
    let tokenized_code = tokenize_search_words(
        &info.rel_path,
        info.symbol_name.as_deref(),
        info.trait_name.as_deref(),
        &span.code,
    );
    PieceInput {
        info,
        code: span.code,
        tokenized_code,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::split::tokenize_search_words;

    const SYMBOL: &str = "PolicyEngine::parseAuthHeader";
    const TAIL: &str = "parseAuthHeader";
    const TRAIT: &str = "Policy";

    fn make_piece(start_line: u32, code: &str) -> PieceInput {
        let line_count = if code.is_empty() {
            0
        } else {
            code.split('\n').count()
        };
        let end_line =
            start_line + u32::try_from(line_count.saturating_sub(1)).expect("line offset fits u32");
        let tokenized_code =
            tokenize_search_words("src/policy.rs", Some(SYMBOL), Some(TRAIT), code);
        PieceInput {
            info: PieceInfo {
                rel_path: "src/policy.rs".to_string(),
                symbol_name: Some(SYMBOL.to_string()),
                symbol_tail: Some(TAIL.to_string()),
                trait_name: Some(TRAIT.to_string()),
                chunk_kind: "method".to_string(),
                start_line,
                end_line,
                def_line: Some(start_line),
                part: None,
                part_count: None,
                token_count: estimate_tokens(code.len(), Some(Language::Rust)),
            },
            code: code.to_string(),
            tokenized_code,
        }
    }

    fn assert_part_metadata(original: &PieceInfo, part: &PieceInfo) {
        assert_eq!(part.rel_path, original.rel_path);
        assert_eq!(part.symbol_name, original.symbol_name);
        assert_eq!(part.symbol_tail, original.symbol_tail);
        assert_eq!(part.trait_name, original.trait_name);
        assert_eq!(part.chunk_kind, original.chunk_kind);
        assert_eq!(part.def_line, original.def_line);
    }

    fn assert_all_parts_within_limits(parts: &[PieceInput]) {
        for part in parts {
            let lines = part.code.split('\n').count();
            assert!(lines <= 200, "part has {lines} lines");
            assert!(
                part.code.len() <= 7_000,
                "part has {} bytes",
                part.code.len()
            );
            assert_eq!(
                part.info.token_count,
                estimate_tokens(part.code.len(), Some(Language::Rust))
            );
            assert_eq!(
                part.tokenized_code,
                tokenize_search_words(
                    &part.info.rel_path,
                    part.info.symbol_name.as_deref(),
                    part.info.trait_name.as_deref(),
                    &part.code,
                )
            );
        }
    }

    #[test]
    fn piece_within_line_and_byte_limits_is_returned_unchanged() {
        let two_hundred_lines = (0..200)
            .map(|index| format!("line {index}"))
            .collect::<Vec<_>>()
            .join("\n");
        let at_line_limit = make_piece(1, &two_hundred_lines);
        let result = split_oversize(at_line_limit.clone(), Some(Language::Rust));
        assert_eq!(result, vec![at_line_limit]);

        let seven_thousand_bytes = "a".repeat(7_000);
        let at_byte_limit = make_piece(3, &seven_thousand_bytes);
        let result = split_oversize(at_byte_limit.clone(), Some(Language::Rust));
        assert_eq!(result, vec![at_byte_limit]);
    }

    #[test]
    fn splits_201_line_piece_into_fixture_windows() {
        let lines: Vec<String> = (0..201).map(|index| format!("line {index}")).collect();
        let code = lines.join("\n");
        let original = make_piece(5, &code);
        let parts = split_oversize(original.clone(), Some(Language::Rust));

        let ranges: Vec<(u32, u32)> = parts
            .iter()
            .map(|part| (part.info.start_line, part.info.end_line))
            .collect();
        assert_eq!(ranges, vec![(5, 84), (70, 149), (135, 205)]);
        assert_eq!(parts.len(), 3);
        for (index, part) in parts.iter().enumerate() {
            let number = u32::try_from(index + 1).expect("part number fits u32");
            assert_eq!(part.info.part, Some(number));
            assert_eq!(part.info.part_count, Some(3));
            assert_part_metadata(&original.info, &part.info);
            let start = (part.info.start_line - 5) as usize;
            let length = (part.info.end_line - part.info.start_line + 1) as usize;
            assert_eq!(part.code, lines[start..start + length].join("\n"));
            assert!(part.tokenized_code.contains("parseAuthHeader"));
            assert!(part.tokenized_code.contains("parse auth header"));
        }
        assert_all_parts_within_limits(&parts);
    }

    #[test]
    fn splits_230_line_piece_like_rust_long_function_fixture() {
        let lines: Vec<String> = (0..230).map(|index| format!("acc ^= {index};")).collect();
        let code = lines.join("\n");
        let original = make_piece(5, &code);
        let parts = split_oversize(original, Some(Language::Rust));

        let ranges: Vec<(u32, u32)> = parts
            .iter()
            .map(|part| (part.info.start_line, part.info.end_line))
            .collect();
        assert_eq!(ranges, vec![(5, 84), (70, 149), (135, 214), (200, 234)]);
        assert_eq!(parts.len(), 4);
        assert!(parts.iter().all(|part| part.info.part_count == Some(4)));
        assert_eq!(
            parts.iter().map(|part| part.info.part).collect::<Vec<_>>(),
            vec![Some(1), Some(2), Some(3), Some(4)]
        );
        assert_all_parts_within_limits(&parts);
    }

    #[test]
    fn splits_byte_heavy_piece_with_1000_byte_overlap_cap() {
        let lines: Vec<String> = (0..44).map(|_| "x".repeat(190)).collect();
        let code = lines.join("\n");
        assert!(code.len() > 7_000);
        let original = make_piece(236, &code);
        let parts = split_oversize(original, Some(Language::Rust));

        let ranges: Vec<(u32, u32)> = parts
            .iter()
            .map(|part| (part.info.start_line, part.info.end_line))
            .collect();
        assert_eq!(ranges, vec![(236, 271), (267, 279)]);
        assert_eq!(parts.len(), 2);
        assert_eq!(parts[0].info.part, Some(1));
        assert_eq!(parts[0].info.part_count, Some(2));
        assert_eq!(parts[1].info.part, Some(2));
        assert_eq!(parts[1].info.part_count, Some(2));
        assert_all_parts_within_limits(&parts);
    }

    #[test]
    fn splits_single_line_over_7000_bytes_at_utf8_boundaries() {
        let line = format!("{}☕{}", "a".repeat(6_999), "b".repeat(100));
        assert!(line.len() > 7_000);
        let original = make_piece(7, &line);
        let parts = split_oversize(original.clone(), Some(Language::Rust));

        assert_eq!(parts.len(), 2);
        assert_eq!(parts[0].code.len(), 6_999);
        assert_eq!(parts[1].code.len(), 103);
        assert_eq!(parts[0].code.len() + parts[1].code.len(), line.len());
        assert_eq!(format!("{}{}", parts[0].code, parts[1].code), line);
        for (index, part) in parts.iter().enumerate() {
            let number = u32::try_from(index + 1).expect("part number fits u32");
            assert_eq!(part.info.start_line, 7);
            assert_eq!(part.info.end_line, 7);
            assert_eq!(part.info.part, Some(number));
            assert_eq!(part.info.part_count, Some(2));
            assert_part_metadata(&original.info, &part.info);
        }
        assert_eq!(parts[0].info.token_count, 2_000);
        assert_eq!(parts[1].info.token_count, 30);
        assert_all_parts_within_limits(&parts);
    }

    #[test]
    fn splits_oversized_line_inside_multiline_piece() {
        let first = "a".repeat(7_005);
        let code = format!("{first}\ntail");
        let original = make_piece(1, &code);
        let parts = split_oversize(original, Some(Language::Rust));

        let ranges: Vec<(u32, u32)> = parts
            .iter()
            .map(|part| (part.info.start_line, part.info.end_line))
            .collect();
        assert_eq!(ranges, vec![(1, 1), (1, 1), (2, 2)]);
        assert_eq!(parts.len(), 3);
        assert_eq!(parts[0].code.len(), 7_000);
        assert_eq!(parts[1].code, "aaaaa");
        assert_eq!(parts[2].code, "tail");
        assert_all_parts_within_limits(&parts);
    }

    #[test]
    fn splits_201_line_piece_with_trailing_empty_line() {
        let mut lines: Vec<String> = (0..200).map(|index| format!("line {index}")).collect();
        lines.push(String::new());
        let code = lines.join("\n");
        assert!(code.ends_with('\n'));
        let original = make_piece(5, &code);
        let parts = split_oversize(original, Some(Language::Rust));

        let ranges: Vec<(u32, u32)> = parts
            .iter()
            .map(|part| (part.info.start_line, part.info.end_line))
            .collect();
        assert_eq!(ranges, vec![(5, 84), (70, 149), (135, 205)]);
        assert_eq!(parts.len(), 3);
        assert_eq!(parts[2].code, lines[130..201].join("\n"));
        assert!(parts[2].code.ends_with('\n'));
        assert_eq!(parts[2].info.end_line, 205);
        assert_all_parts_within_limits(&parts);
    }

    #[test]
    fn splits_oversized_piece_with_empty_final_line_preserving_line_range() {
        let mut lines: Vec<String> = (0..79).map(|_| "x".repeat(100)).collect();
        lines.push(String::new());
        let code = lines.join("\n");
        assert!(code.len() > 7_000);
        assert!(code.ends_with('\n'));
        let original = make_piece(5, &code);
        let parts = split_oversize(original, Some(Language::Rust));

        let ranges: Vec<(u32, u32)> = parts
            .iter()
            .map(|part| (part.info.start_line, part.info.end_line))
            .collect();
        assert_eq!(ranges, vec![(5, 73), (65, 84)]);
        assert_eq!(parts.len(), 2);
        assert_eq!(parts[1].code, lines[60..80].join("\n"));
        assert!(parts[1].code.ends_with('\n'));
        assert_eq!(parts[1].info.end_line, 84);
        assert_all_parts_within_limits(&parts);
    }

    #[test]
    fn omits_blank_span_after_oversized_line() {
        let code = format!("{}\n", "x".repeat(8_000));
        let original = make_piece(1, &code);
        let parts = split_oversize(original, Some(Language::Rust));

        assert_eq!(parts.len(), 2);
        assert_eq!(parts[0].info.start_line, 1);
        assert_eq!(parts[0].info.end_line, 1);
        assert_eq!(parts[1].info.start_line, 1);
        assert_eq!(parts[1].info.end_line, 1);
        assert_eq!(parts[0].info.part, Some(1));
        assert_eq!(parts[0].info.part_count, Some(2));
        assert_eq!(parts[1].info.part, Some(2));
        assert_eq!(parts[1].info.part_count, Some(2));
        assert_eq!(parts[0].code.len(), 7_000);
        assert_eq!(parts[1].code.len(), 1_000);
        assert!(parts.iter().all(|part| !part.code.trim().is_empty()));
        assert_all_parts_within_limits(&parts);
    }

    #[test]
    fn avoids_overlap_only_subset_part_before_near_limit_line() {
        let code = format!("a\nb\n{}", "x".repeat(6_999));
        assert!(code.len() > 7_000);
        let original = make_piece(1, &code);
        let parts = split_oversize(original, Some(Language::Rust));

        let ranges: Vec<(u32, u32)> = parts
            .iter()
            .map(|part| (part.info.start_line, part.info.end_line))
            .collect();
        assert_eq!(ranges, vec![(1, 2), (3, 3)]);
        assert_eq!(parts.len(), 2);
        assert_eq!(parts[0].code, "a\nb");
        assert_eq!(parts[1].code, "x".repeat(6_999));
        assert_all_parts_within_limits(&parts);
    }
}
