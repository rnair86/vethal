//! Safe construction of FTS5 `MATCH` queries from plain user terms.

use unicode_normalization::UnicodeNormalization;

/// Trims surrounding whitespace and NFC-normalizes one user-supplied term.
///
/// Returns `None` when the term is empty after trimming or contains a NUL byte.
/// FTS5 receives SQLite text as a C string, so a NUL would truncate the quoted
/// term and leave an unterminated string.
pub fn normalize_query_term(term: &str) -> Option<String> {
    let trimmed = term.trim();
    if trimmed.is_empty() || trimmed.contains('\0') {
        return None;
    }
    Some(trimmed.nfc().collect())
}

/// Escapes one user-supplied term for an FTS5 `MATCH` query.
///
/// Trims whitespace and NFC-normalizes the term first. Empty or
/// whitespace-only terms return `None`. Spaces inside the term are kept.
pub fn escape_fts5_term(term: &str) -> Option<String> {
    let normalized = normalize_query_term(term)?;
    let escaped = normalized.replace('"', "\"\"");
    Some(format!("\"{escaped}\""))
}

/// Builds an FTS5 `MATCH` query from plain user terms.
///
/// Calls [`escape_fts5_term`] for each term, drops empty terms, joins the
/// escaped terms with single spaces, and returns `None` when no term remains.
pub fn build_fts5_match_query(terms: &[String]) -> Option<String> {
    if terms.iter().any(|term| term.contains('\0')) {
        return None;
    }
    let escaped: Vec<String> = terms
        .iter()
        .filter_map(|term| escape_fts5_term(term))
        .collect();
    if escaped.is_empty() {
        None
    } else {
        Some(escaped.join(" "))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_and_whitespace_terms_return_none() {
        assert_eq!(escape_fts5_term(""), None);
        assert_eq!(escape_fts5_term(" \t\r\n "), None);
        assert_eq!(build_fts5_match_query(&[]), None);
        assert_eq!(
            build_fts5_match_query(&[String::new(), "   ".to_string(), "\t\n".to_string(),]),
            None
        );
    }

    #[test]
    fn nul_bytes_are_rejected_for_the_whole_query() {
        assert_eq!(normalize_query_term("foo\0bar"), None);
        assert_eq!(escape_fts5_term("foo\0bar"), None);
        assert_eq!(escape_fts5_term("  \0  "), None);
        assert_eq!(build_fts5_match_query(&["foo\0bar".to_string()]), None);
        assert_eq!(
            build_fts5_match_query(&["valid".to_string(), "foo\0bar".to_string()]),
            None
        );
    }

    #[test]
    fn plain_and_code_names_are_wrapped_in_quotes() {
        assert_eq!(
            escape_fts5_term("PolicyEngine::evaluate"),
            Some("\"PolicyEngine::evaluate\"".to_string())
        );
        assert_eq!(
            escape_fts5_term("  PolicyEngine::evaluate  "),
            Some("\"PolicyEngine::evaluate\"".to_string())
        );
        assert_eq!(escape_fts5_term("A::b"), Some("\"A::b\"".to_string()));
        assert_eq!(
            build_fts5_match_query(&["PolicyEngine::evaluate".to_string()]),
            Some("\"PolicyEngine::evaluate\"".to_string())
        );
    }

    #[test]
    fn internal_quotes_are_doubled() {
        assert_eq!(
            escape_fts5_term("foo\"bar"),
            Some("\"foo\"\"bar\"".to_string())
        );
        assert_eq!(
            escape_fts5_term("a\"b\"c"),
            Some("\"a\"\"b\"\"c\"".to_string())
        );
        assert_eq!(escape_fts5_term("\""), Some("\"\"\"\"".to_string()));
        assert_eq!(
            build_fts5_match_query(&["foo\"bar".to_string()]),
            Some("\"foo\"\"bar\"".to_string())
        );
    }

    #[test]
    fn search_operators_and_punctuation_are_quoted() {
        for (term, expected) in [
            ("NOT", "\"NOT\""),
            ("-flag", "\"-flag\""),
            ("*wildcard*", "\"*wildcard*\""),
            ("a*b", "\"a*b\""),
            ("OR", "\"OR\""),
            ("AND", "\"AND\""),
            ("NEAR(foo bar)", "\"NEAR(foo bar)\""),
        ] {
            assert_eq!(escape_fts5_term(term), Some(expected.to_string()));
        }
    }

    #[test]
    fn multiple_terms_join_with_spaces_and_drop_empty_terms() {
        assert_eq!(
            build_fts5_match_query(&["NOT".to_string(), "-flag".to_string(), "a*b".to_string(),]),
            Some("\"NOT\" \"-flag\" \"a*b\"".to_string())
        );
        assert_eq!(
            build_fts5_match_query(&[
                "   ".to_string(),
                "PolicyEngine".to_string(),
                "".to_string(),
                "evaluate".to_string(),
            ]),
            Some("\"PolicyEngine\" \"evaluate\"".to_string())
        );
    }

    #[test]
    fn internal_whitespace_stays_inside_the_quotes() {
        assert_eq!(
            escape_fts5_term("  foo bar  "),
            Some("\"foo bar\"".to_string())
        );
        assert_eq!(
            build_fts5_match_query(&["PolicyEngine::evaluate".to_string()]),
            Some("\"PolicyEngine::evaluate\"".to_string())
        );
    }

    #[test]
    fn terms_are_normalized_to_unicode_nfc() {
        let decomposed = "cafe\u{0301}";
        let composed = "caf\u{00e9}";
        assert_eq!(normalize_query_term(decomposed).as_deref(), Some(composed));
        assert_eq!(
            escape_fts5_term(decomposed),
            Some(format!("\"{composed}\""))
        );
        assert_eq!(escape_fts5_term(composed), Some(format!("\"{composed}\"")));
        assert_eq!(
            build_fts5_match_query(&[decomposed.to_string()]),
            Some(format!("\"{composed}\""))
        );
        let decomposed_quote = "e\u{0301}\"x";
        assert_eq!(
            escape_fts5_term(decomposed_quote),
            Some("\"\u{00e9}\"\"x\"".to_string()),
            "quote escaping must happen after NFC composition"
        );
    }
}
