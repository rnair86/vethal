//! Token estimation and identifier-aware search word tokenization.

use std::collections::HashSet;

use super::Language;
use super::normalize;

/// Estimates a Token Estimate from normalized text byte length.
///
/// General files (including Rust) use 3.5 bytes per token, rounded up. The
/// match on `language` is the extension point for language-specific ratios
/// such as Go's 3.0 bytes per token in Milestone 2.1.
pub fn estimate_tokens(byte_len: usize, language: Option<Language>) -> u32 {
    let bytes_per_token = match language {
        None | Some(Language::Rust) => 3.5,
    };
    (byte_len as f64 / bytes_per_token).ceil() as u32
}

/// Builds the searchable text for one Piece from its path, names, and code.
///
/// Whole inputs are kept intact first, followed by deduplicated lowercased
/// sub-words split on camelCase, PascalCase, acronym, underscore, and
/// digit-before-uppercase boundaries. Digits otherwise stay attached to the
/// preceding word so names such as `sha256` and `utf8` remain intact. Every
/// input and the result are NFC-normalized.
pub fn tokenize_search_words(
    rel_path: &str,
    symbol_name: Option<&str>,
    trait_name: Option<&str>,
    code: &str,
) -> String {
    let rel_path = normalize::nfc(rel_path);
    let symbol_name = symbol_name.map(normalize::nfc);
    let trait_name = trait_name.map(normalize::nfc);
    let code = normalize::nfc(code);
    let fields = [
        Some(rel_path.as_str()),
        symbol_name.as_deref(),
        trait_name.as_deref(),
        Some(code.as_str()),
    ];

    let mut whole = String::new();
    for field in fields.iter().copied().flatten() {
        if field.is_empty() {
            continue;
        }
        if !whole.is_empty() {
            whole.push(' ');
        }
        whole.push_str(field);
    }

    let mut seen = HashSet::new();
    let mut split_words = Vec::new();
    for field in fields.iter().copied().flatten() {
        collect_split_words(field, &mut seen, &mut split_words);
    }
    if split_words.is_empty() {
        return whole;
    }
    if !whole.is_empty() {
        whole.push(' ');
    }
    whole.push_str(&split_words.join(" "));
    whole
}

/// Returns the final Symbol Name segment after `::`.
pub fn symbol_tail(symbol_name: &str) -> &str {
    symbol_name.rsplit("::").next().unwrap_or(symbol_name)
}

fn is_identifier_char(ch: char) -> bool {
    ch.is_alphanumeric() || ch == '_'
}

fn collect_split_words(text: &str, seen: &mut HashSet<String>, words: &mut Vec<String>) {
    let mut start = None;
    for (idx, ch) in text.char_indices() {
        if is_identifier_char(ch) {
            if start.is_none() {
                start = Some(idx);
            }
        } else if let Some(run_start) = start.take() {
            push_identifier_parts(&text[run_start..idx], seen, words);
        }
    }
    if let Some(run_start) = start {
        push_identifier_parts(&text[run_start..], seen, words);
    }
}

fn push_identifier_parts(identifier: &str, seen: &mut HashSet<String>, words: &mut Vec<String>) {
    let mut parts = Vec::new();
    for segment in identifier.split('_').filter(|segment| !segment.is_empty()) {
        split_segment(segment, &mut parts);
    }
    if parts.is_empty() {
        return;
    }
    if parts.len() == 1 {
        let lower_part = normalize::nfc(&parts[0].to_lowercase());
        let lower_identifier = normalize::nfc(&identifier.to_lowercase());
        if lower_part == lower_identifier {
            return;
        }
    }
    for part in parts {
        let lower = normalize::nfc(&part.to_lowercase());
        if seen.insert(lower.clone()) {
            words.push(lower);
        }
    }
}

fn split_segment<'a>(segment: &'a str, parts: &mut Vec<&'a str>) {
    let mut start = 0;
    let mut previous = None;
    let mut chars = segment.char_indices().peekable();
    while let Some((idx, ch)) = chars.next() {
        let next = chars.peek().map(|&(_, next_ch)| next_ch);
        if let Some(prev) = previous
            && is_subword_boundary(prev, ch, next)
        {
            parts.push(&segment[start..idx]);
            start = idx;
        }
        previous = Some(ch);
    }
    if start < segment.len() {
        parts.push(&segment[start..]);
    }
}

fn is_subword_boundary(previous: char, current: char, next: Option<char>) -> bool {
    if (previous.is_lowercase() || previous.is_numeric()) && current.is_uppercase() {
        return true;
    }
    previous.is_uppercase() && current.is_uppercase() && next.is_some_and(char::is_lowercase)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn estimate_tokens_rounds_up_bytes_over_3_5() {
        for (byte_len, expected) in [
            (0, 0),
            (1, 1),
            (3, 1),
            (4, 2),
            (7, 2),
            (14, 4),
            (31, 9),
            (32, 10),
            (6_999, 2_000),
            (7_000, 2_000),
            (7_001, 2_001),
        ] {
            assert_eq!(estimate_tokens(byte_len, None), expected);
            assert_eq!(estimate_tokens(byte_len, Some(Language::Rust)), expected);
        }
    }

    #[test]
    fn tokenizer_keeps_whole_identifier_and_appends_lowercase_subwords() {
        assert_eq!(
            tokenize_search_words("", None, None, "parseAuthHeader"),
            "parseAuthHeader parse auth header"
        );
        assert_eq!(
            tokenize_search_words("", None, None, "HTTPServer"),
            "HTTPServer http server"
        );
        assert_eq!(
            tokenize_search_words("", None, None, "snake_case"),
            "snake_case snake case"
        );
        assert_eq!(
            tokenize_search_words("", None, None, "XMLHttpRequest"),
            "XMLHttpRequest xml http request"
        );
        assert_eq!(
            tokenize_search_words("", None, None, "parse_authHeader"),
            "parse_authHeader parse auth header"
        );
        assert_eq!(
            tokenize_search_words("", None, None, "foo_bar"),
            "foo_bar foo bar"
        );
    }

    #[test]
    fn tokenizer_handles_underscore_runs_digits_and_unicode() {
        assert_eq!(
            tokenize_search_words("", None, None, "__foo__bar__"),
            "__foo__bar__ foo bar"
        );
        assert_eq!(
            tokenize_search_words("", None, None, "foo2Bar"),
            "foo2Bar foo2 bar"
        );
        assert_eq!(
            tokenize_search_words("", None, None, "Gr\u{00f6}\u{00df}e"),
            "Gr\u{00f6}\u{00df}e"
        );
        assert_eq!(
            tokenize_search_words("", None, None, "caf\u{00e9}_au_lait"),
            "caf\u{00e9}_au_lait caf\u{00e9} au lait"
        );
    }

    #[test]
    fn tokenizer_splits_underscore_edges_and_keeps_digits_with_words() {
        assert_eq!(
            tokenize_search_words("", None, None, "_handler"),
            "_handler handler"
        );
        assert_eq!(
            tokenize_search_words("", None, None, "__init__"),
            "__init__ init"
        );
        assert_eq!(tokenize_search_words("", None, None, "type_"), "type_ type");
        assert_eq!(
            tokenize_search_words("", None, None, "sha256_hash"),
            "sha256_hash sha256 hash"
        );
        assert_eq!(
            tokenize_search_words("", None, None, "Utf8Error"),
            "Utf8Error utf8 error"
        );
        assert_eq!(
            tokenize_search_words("", None, None, "sha256Hash"),
            "sha256Hash sha256 hash"
        );
        assert_eq!(tokenize_search_words("", None, None, "_"), "_");
        assert_eq!(tokenize_search_words("", None, None, "handler"), "handler");
    }

    #[test]
    fn tokenizer_includes_path_symbol_trait_and_deduplicates_subwords() {
        let result = tokenize_search_words(
            "src/auth/HTTP_server.rs",
            Some("PolicyEngine::parseAuthHeader"),
            Some("HeaderParser"),
            "fn parseAuthHeader() {}",
        );

        assert_eq!(
            result,
            "src/auth/HTTP_server.rs PolicyEngine::parseAuthHeader HeaderParser \
             fn parseAuthHeader() {} http server policy engine parse auth header parser"
        );
    }

    #[test]
    fn tokenizer_nfc_normalizes_inputs_and_output() {
        let decomposed = "cafe\u{0301}";
        let composed = "caf\u{00e9}";

        let result = tokenize_search_words(
            &format!("src/{decomposed}.rs"),
            Some("parseAuthHeader"),
            None,
            &format!("fn {decomposed}() {{}}"),
        );

        assert!(!result.contains("e\u{0301}"));
        assert!(result.contains(&format!("src/{composed}.rs")));
        assert!(result.contains(&format!("fn {composed}() {{}}")));
        assert!(result.contains("parseAuthHeader"));
        for word in ["parse", "auth", "header"] {
            assert!(result.split_whitespace().any(|term| term == word));
        }
        assert_eq!(tokenize_search_words("", None, None, decomposed), composed);
    }

    #[test]
    fn tokenizer_handles_empty_inputs_without_extra_spaces() {
        assert_eq!(tokenize_search_words("", None, None, ""), "");
        assert_eq!(
            tokenize_search_words("src/lib.rs", None, Some(""), ""),
            "src/lib.rs"
        );
    }

    #[test]
    fn symbol_tail_returns_final_segment_after_double_colon() {
        assert_eq!(symbol_tail("PolicyEngine::evaluate"), "evaluate");
        assert_eq!(symbol_tail("evaluate"), "evaluate");
        assert_eq!(symbol_tail("A::B::c"), "c");
        assert_eq!(symbol_tail("Type::"), "");
        assert_eq!(symbol_tail(""), "");
    }
}
