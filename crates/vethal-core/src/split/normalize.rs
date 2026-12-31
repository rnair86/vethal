//! Input normalization, line indexing, and Unicode NFC composition for splitting.

use unicode_normalization::UnicodeNormalization;

/// Strips one leading UTF-8 BOM (U+FEFF) at byte 0.
///
/// Any later U+FEFF characters are left intact.
pub(crate) fn strip_bom(source: &str) -> &str {
    source.strip_prefix('\u{FEFF}').unwrap_or(source)
}

/// Normalizes CRLF and lone CR line endings to LF without changing line counts.
pub(crate) fn normalize_newlines(source: &str) -> String {
    let mut normalized = String::with_capacity(source.len());
    let mut chars = source.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '\r' {
            if chars.peek() == Some(&'\n') {
                chars.next();
            }
            normalized.push('\n');
        } else {
            normalized.push(ch);
        }
    }
    normalized
}

/// Strips a leading BOM and normalizes line endings to LF.
pub(crate) fn normalize_source(source: &str) -> String {
    normalize_newlines(strip_bom(source))
}

/// Returns the Unicode NFC-normalized form of `value`.
pub(crate) fn nfc(value: &str) -> String {
    value.nfc().collect()
}

/// Byte offsets of the start of each line in normalized LF text.
///
/// A trailing newline terminates the last line rather than creating a phantom
/// empty line, matching the canonical fixture line numbering. An empty text
/// has zero lines.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct LineIndex {
    starts: Vec<usize>,
    ends: Vec<usize>,
}

impl LineIndex {
    /// Builds the line offset table for normalized LF text.
    pub(crate) fn new(text: &str) -> Self {
        let mut starts = Vec::new();
        let mut ends = Vec::new();
        if !text.is_empty() {
            starts.push(0);
            for (offset, byte) in text.bytes().enumerate() {
                if byte == b'\n' {
                    ends.push(offset);
                    if offset + 1 < text.len() {
                        starts.push(offset + 1);
                    }
                }
            }
            if ends.len() < starts.len() {
                ends.push(text.len());
            }
        }
        Self { starts, ends }
    }

    /// Number of lines in the indexed text.
    pub(crate) fn line_count(&self) -> usize {
        self.starts.len()
    }

    /// Byte offset of the start of each line in normalized text.
    pub(crate) fn line_starts(&self) -> &[usize] {
        &self.starts
    }

    /// Returns the text of one 1-based line, without its trailing newline.
    pub(crate) fn line_slice<'a>(&self, text: &'a str, line_1based: usize) -> Option<&'a str> {
        let index = line_1based.checked_sub(1)?;
        let start = *self.starts.get(index)?;
        let end = *self.ends.get(index)?;
        Some(&text[start..end])
    }

    /// Returns every line in order without trailing newlines.
    pub(crate) fn lines<'a>(&self, text: &'a str) -> Vec<&'a str> {
        (1..=self.line_count())
            .map(|line| {
                self.line_slice(text, line)
                    .expect("line index covers all lines")
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::split::{Language, split_file};

    #[test]
    fn strip_bom_removes_only_one_leading_bom() {
        assert_eq!(strip_bom("\u{FEFF}fn main() {}"), "fn main() {}");
        assert_eq!(strip_bom("fn main() {}"), "fn main() {}");
        assert_eq!(strip_bom("a\u{FEFF}b"), "a\u{FEFF}b");
        assert_eq!(strip_bom("\u{FEFF}\u{FEFF}x"), "\u{FEFF}x");
    }

    #[test]
    fn normalize_newlines_handles_crlf_lone_cr_and_lf() {
        assert_eq!(normalize_newlines("a\r\nb\rc\nd"), "a\nb\nc\nd");
        assert_eq!(
            normalize_newlines("line1\r\n\r\nline3\r"),
            "line1\n\nline3\n"
        );
        assert_eq!(normalize_newlines("\r\n\r\n"), "\n\n");
        assert_eq!(normalize_newlines("\r\r"), "\n\n");
    }

    #[test]
    fn normalize_source_strips_leading_bom_and_line_endings() {
        let source = "\u{FEFF}fn main() {\r\n    let x = 1;\r    x\r\n}\r\n";
        let normalized = normalize_source(source);

        assert_eq!(normalized, "fn main() {\n    let x = 1;\n    x\n}\n");
        assert!(!normalized.contains('\r'));
        assert!(!normalized.starts_with('\u{FEFF}'));
        assert_eq!(
            normalize_source("a\r\nb"),
            "a\nb",
            "CRLF must not become two newlines"
        );
    }

    #[test]
    fn nfc_composes_decomposed_accented_letters() {
        let decomposed_cafe = "cafe\u{0301}";
        let decomposed_groesse = "Gro\u{0308}\u{00df}e";

        assert_eq!(nfc(decomposed_cafe), "caf\u{00e9}");
        assert_eq!(nfc(decomposed_groesse), "Gr\u{00f6}\u{00df}e");
        assert_eq!(nfc("caf\u{00e9}"), "caf\u{00e9}");
        assert_eq!(
            nfc("\u{FB00}"),
            "\u{FB00}",
            "NFC must not apply compatibility folding"
        );
    }

    #[test]
    fn line_index_slices_lines_and_tracks_byte_offsets() {
        let text = "alpha\nbeta\n\ncaf\u{00e9}\nlast";
        let index = LineIndex::new(text);

        assert_eq!(index.line_count(), 5);
        assert_eq!(
            index.lines(text),
            vec!["alpha", "beta", "", "caf\u{00e9}", "last"]
        );
        assert_eq!(index.line_slice(text, 1), Some("alpha"));
        assert_eq!(index.line_slice(text, 3), Some(""));
        assert_eq!(index.line_slice(text, 4), Some("caf\u{00e9}"));
        assert_eq!(index.line_slice(text, 5), Some("last"));
        assert_eq!(index.line_slice(text, 0), None);
        assert_eq!(index.line_slice(text, 6), None);
    }

    #[test]
    fn line_index_matches_trailing_newline_and_empty_file_semantics() {
        let trailing = "a\nb\n";
        let trailing_index = LineIndex::new(trailing);
        assert_eq!(trailing_index.line_count(), 2);
        assert_eq!(trailing_index.lines(trailing), vec!["a", "b"]);

        let blank_tail = "a\n\n";
        let blank_index = LineIndex::new(blank_tail);
        assert_eq!(blank_index.line_count(), 2);
        assert_eq!(blank_index.lines(blank_tail), vec!["a", ""]);

        let only_newline = "\n";
        let newline_index = LineIndex::new(only_newline);
        assert_eq!(newline_index.line_count(), 1);
        assert_eq!(newline_index.lines(only_newline), vec![""]);

        let empty = "";
        let empty_index = LineIndex::new(empty);
        assert_eq!(empty_index.line_count(), 0);
        assert!(empty_index.lines(empty).is_empty());
        assert_eq!(empty_index.line_slice(empty, 1), None);
    }

    #[test]
    fn split_file_strips_bom_and_crlf_with_accurate_piece_line_ranges() {
        let source = "\u{FEFF}alpha\r\nbeta\r\ngamma\r\n";
        let output = split_file("notes.txt", source);

        assert_eq!(output.language, None);
        assert_eq!(output.pieces.len(), 1);
        let piece = &output.pieces[0];
        assert_eq!(piece.info.rel_path, "notes.txt");
        assert_eq!(piece.info.start_line, 1);
        assert_eq!(piece.info.end_line, 3);
        assert_eq!(piece.code, "alpha\nbeta\ngamma");
        assert!(!piece.code.contains('\u{FEFF}'));
        assert!(!piece.code.contains('\r'));

        let lone_cr = split_file("src/lib.rs", "\u{FEFF}fn a() {}\rfn b() {}\r\n");
        assert_eq!(lone_cr.language, Some(Language::Rust));
        assert_eq!(lone_cr.pieces.len(), 2);
        assert_eq!(lone_cr.pieces[0].info.start_line, 1);
        assert_eq!(lone_cr.pieces[0].info.end_line, 1);
        assert_eq!(lone_cr.pieces[0].code, "fn a() {}");
        assert_eq!(lone_cr.pieces[1].info.start_line, 2);
        assert_eq!(lone_cr.pieces[1].info.end_line, 2);
        assert_eq!(lone_cr.pieces[1].code, "fn b() {}");
        assert!(
            lone_cr
                .pieces
                .iter()
                .all(|piece| !piece.code.contains('\r'))
        );
    }

    #[test]
    fn split_file_returns_empty_output_for_empty_and_whitespace_only_sources() {
        for (rel_path, source) in [
            ("empty.rs", ""),
            ("blank.txt", " \r\n\t\r\n"),
            ("bom_only.rs", "\u{FEFF}"),
        ] {
            let output = split_file(rel_path, source);
            assert!(
                output.pieces.is_empty(),
                "expected empty pieces for {rel_path:?}"
            );
        }
        assert_eq!(split_file("empty.rs", "").language, Some(Language::Rust));
        assert_eq!(split_file("blank.txt", " \n").language, None);
    }
}
