use super::*;
use crate::domain::PieceInput;
use crate::split::{Language, split_file};

type Row<'a> = (Option<&'a str>, &'a str, u32, u32, Option<u32>);
type EdgeRow<'a> = (Option<&'a str>, &'a str, u32, u32, Option<u32>, &'a str);
type ImplRow<'a> = (
    &'a str,
    Option<&'a str>,
    Option<&'a str>,
    &'a str,
    u32,
    u32,
    Option<u32>,
);
type StructRow<'a> = (
    &'a str,
    Option<&'a str>,
    Option<&'a str>,
    u32,
    u32,
    Option<u32>,
);
type BrokenRow<'a> = (Option<&'a str>, Option<&'a str>, u32, u32, Option<u32>);
type GapRow<'a> = (Option<&'a str>, u32, u32, Option<u32>, Option<u32>);

#[test]
fn split_file_extracts_a_free_function() {
    let source = "pub fn greet() -> u32 {\n    7\n}\n";
    let output = split_file("src/lib.rs", source);

    assert_eq!(output.language, Some(Language::Rust));
    assert_eq!(output.pieces.len(), 1);
    let piece = &output.pieces[0];
    assert_eq!(piece.info.rel_path, "src/lib.rs");
    assert_eq!(piece.info.symbol_name.as_deref(), Some("greet"));
    assert_eq!(piece.info.symbol_tail.as_deref(), Some("greet"));
    assert_eq!(piece.info.trait_name, None);
    assert_eq!(piece.info.chunk_kind, "function");
    assert_eq!(piece.info.start_line, 1);
    assert_eq!(piece.info.end_line, 3);
    assert_eq!(piece.info.def_line, Some(1));
    assert_eq!(piece.info.part, None);
    assert_eq!(piece.info.part_count, None);
    assert_eq!(piece.code, "pub fn greet() -> u32 {\n    7\n}");
}

#[test]
fn split_file_attaches_docs_and_attributes_with_def_line() {
    let source = "\
/// Loads the config from disk.
#[inline]
pub fn load() -> u32 {
    1
}
";
    let output = split_file("src/lib.rs", source);

    assert_eq!(output.pieces.len(), 1);
    let piece = &output.pieces[0];
    assert_eq!(piece.info.symbol_name.as_deref(), Some("load"));
    assert_eq!(piece.info.chunk_kind, "function");
    assert_eq!(piece.info.start_line, 1);
    assert_eq!(piece.info.end_line, 5);
    assert_eq!(piece.info.def_line, Some(3));
    assert_eq!(
        piece.code,
        "/// Loads the config from disk.\n#[inline]\npub fn load() -> u32 {\n    1\n}"
    );
}

#[test]
fn split_file_emits_shortened_impl_containers_and_typed_methods() {
    let source = "\
pub struct Config {
    pub name: String,
}

impl Config {
    /// Builds a fresh config.
    #[inline]
    pub fn new(name: &str) -> Self {
        Config { name: name.to_string() }
    }
}

impl Display for Config {
    /// Writes the config.
    #[inline]
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        write!(f, \"{}\", self.name)
    }
}
";
    let output = split_file("src/lib.rs", source);
    let summary: Vec<ImplRow<'_>> = output
        .pieces
        .iter()
        .map(|piece| {
            (
                piece.info.symbol_name.as_deref().unwrap_or(""),
                piece.info.symbol_tail.as_deref(),
                piece.info.trait_name.as_deref(),
                piece.info.chunk_kind.as_str(),
                piece.info.start_line,
                piece.info.end_line,
                piece.info.def_line,
            )
        })
        .collect();

    assert_eq!(
        summary,
        vec![
            ("Config", Some("Config"), None, "struct", 1, 3, Some(1)),
            ("Config", Some("Config"), None, "impl", 5, 11, Some(5)),
            ("Config::new", Some("new"), None, "method", 6, 10, Some(8)),
            (
                "Config",
                Some("Config"),
                Some("Display"),
                "impl",
                13,
                19,
                Some(13)
            ),
            (
                "Config::fmt",
                Some("fmt"),
                Some("Display"),
                "method",
                14,
                18,
                Some(16)
            ),
        ]
    );

    let inherent_impl = &output.pieces[1];
    assert_eq!(
        inherent_impl.code,
        "impl Config {\n    /// Builds a fresh config.\n    #[inline]\n    pub fn new(name: &str) -> Self { ... }\n}"
    );
    let new_method = &output.pieces[2];
    assert_eq!(
        new_method.code,
        "    /// Builds a fresh config.\n    #[inline]\n    pub fn new(name: &str) -> Self {\n        Config { name: name.to_string() }\n    }"
    );
    let trait_impl = &output.pieces[3];
    assert_eq!(
        trait_impl.code,
        "impl Display for Config {\n    /// Writes the config.\n    #[inline]\n    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result { ... }\n}"
    );
    let fmt_method = &output.pieces[4];
    assert_eq!(fmt_method.info.trait_name.as_deref(), Some("Display"));
    assert_eq!(
        fmt_method.code,
        "    /// Writes the config.\n    #[inline]\n    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {\n        write!(f, \"{}\", self.name)\n    }"
    );
}

#[test]
fn split_file_elides_trait_default_methods_and_keeps_signatures() {
    let source = "\
pub trait Store {
    fn get(&self, key: &str) -> Option<String>;

    fn get_or(&self, key: &str, fallback: &str) -> String {
        self.get(key).unwrap_or_else(|| fallback.to_string())
    }
}
";
    let output = split_file("src/lib.rs", source);

    assert_eq!(output.pieces.len(), 2);
    let container = &output.pieces[0];
    assert_eq!(container.info.symbol_name.as_deref(), Some("Store"));
    assert_eq!(container.info.chunk_kind, "interface");
    assert_eq!(container.info.start_line, 1);
    assert_eq!(container.info.end_line, 7);
    assert_eq!(
        container.code,
        "pub trait Store {\n    fn get(&self, key: &str) -> Option<String>;\n\n    fn get_or(&self, key: &str, fallback: &str) -> String { ... }\n}"
    );
    let method = &output.pieces[1];
    assert_eq!(method.info.symbol_name.as_deref(), Some("Store::get_or"));
    assert_eq!(method.info.symbol_tail.as_deref(), Some("get_or"));
    assert_eq!(method.info.trait_name, None);
    assert_eq!(method.info.chunk_kind, "method");
    assert_eq!(method.info.start_line, 4);
    assert_eq!(method.info.end_line, 6);
    assert_eq!(method.info.def_line, Some(4));
}

#[test]
fn split_file_keeps_nested_functions_inside_the_parent() {
    let source = "\
pub fn outer(values: &[i32]) -> i32 {
    fn square(x: i32) -> i32 {
        x * x
    }
    square(values[0])
}
";
    let output = split_file("src/lib.rs", source);

    assert_eq!(output.pieces.len(), 1);
    let piece = &output.pieces[0];
    assert_eq!(piece.info.symbol_name.as_deref(), Some("outer"));
    assert_eq!(piece.info.chunk_kind, "function");
    assert_eq!(piece.info.start_line, 1);
    assert_eq!(piece.info.end_line, 6);
    assert_eq!(piece.info.def_line, Some(1));
}

#[test]
fn split_file_matches_edges_structural_rules() {
    let source = "\
//! Edge cases for module docs, constants and comments.
//! Second line of the module docs.

pub fn first() -> u32 {
    1
}

pub const SHORT: u32 = 7;
// Retry budget for the short path.
pub static NAME: &str = \"edges\";

pub fn second() -> u32 {
    2
}

pub const TABLE: [u32; 10] = [
    1,
    2,
    3,
    4,
    5,
    6,
    7,
    8,
    9,
    10,
];

pub fn third() -> u32 {
    3
}

// A note that stands alone,
// long enough to keep,
// because it has three lines.

pub fn fourth() -> u32 {
    4
}

// Short note, skipped.

// Plain comment directly above, so it is attached.
pub fn attached() -> u32 {
    struct Local {
        v: u32,
    }
    Local { v: 2 }.v
}

/// Unix domain sockets.
pub mod uds {
    pub fn bind() -> bool {
        true
    }
}
";
    let output = split_file("src/edges.rs", source);
    let expected: Vec<EdgeRow<'_>> = vec![
        (
            None,
            "block",
            1,
            2,
            None,
            "//! Edge cases for module docs, constants and comments.\n//! Second line of the module docs.",
        ),
        (
            Some("first"),
            "function",
            4,
            6,
            Some(4),
            "pub fn first() -> u32 {\n    1\n}",
        ),
        (
            None,
            "block",
            8,
            10,
            None,
            "pub const SHORT: u32 = 7;\n// Retry budget for the short path.\npub static NAME: &str = \"edges\";",
        ),
        (
            Some("second"),
            "function",
            12,
            14,
            Some(12),
            "pub fn second() -> u32 {\n    2\n}",
        ),
        (
            Some("TABLE"),
            "block",
            16,
            27,
            None,
            "pub const TABLE: [u32; 10] = [\n    1,\n    2,\n    3,\n    4,\n    5,\n    6,\n    7,\n    8,\n    9,\n    10,\n];",
        ),
        (
            Some("third"),
            "function",
            29,
            31,
            Some(29),
            "pub fn third() -> u32 {\n    3\n}",
        ),
        (
            None,
            "block",
            33,
            35,
            None,
            "// A note that stands alone,\n// long enough to keep,\n// because it has three lines.",
        ),
        (
            Some("fourth"),
            "function",
            37,
            39,
            Some(37),
            "pub fn fourth() -> u32 {\n    4\n}",
        ),
        (
            Some("attached"),
            "function",
            43,
            49,
            Some(44),
            "// Plain comment directly above, so it is attached.\npub fn attached() -> u32 {\n    struct Local {\n        v: u32,\n    }\n    Local { v: 2 }.v\n}",
        ),
        (
            Some("uds"),
            "block",
            51,
            51,
            None,
            "/// Unix domain sockets.",
        ),
        (
            Some("bind"),
            "function",
            53,
            55,
            Some(53),
            "    pub fn bind() -> bool {\n        true\n    }",
        ),
    ];

    assert_eq!(output.pieces.len(), expected.len());
    for (piece, want) in output.pieces.iter().zip(expected) {
        assert_eq!(piece.info.symbol_name.as_deref(), want.0);
        assert_eq!(piece.info.chunk_kind, want.1);
        assert_eq!(piece.info.start_line, want.2);
        assert_eq!(piece.info.end_line, want.3);
        assert_eq!(piece.info.def_line, want.4);
        assert_eq!(piece.code, want.5);
        assert_eq!(
            piece.info.token_count,
            estimate_tokens(piece.code.len(), Some(Language::Rust))
        );
    }
}

#[test]
fn split_file_skips_license_and_generated_banners() {
    let licensed = "// Copyright 2026 Example Authors.\n// SPDX-License-Identifier: MIT\npub fn licensed() -> u32 {\n    1\n}\n";
    let output = split_file("src/license_header.rs", licensed);
    assert_eq!(output.pieces.len(), 1);
    assert_eq!(
        output.pieces[0].info.symbol_name.as_deref(),
        Some("licensed")
    );
    assert_eq!(output.pieces[0].info.start_line, 3);
    assert_eq!(output.pieces[0].info.def_line, Some(3));

    let generated = "\
// This file is @generated by prost-build.
#[derive(Clone, PartialEq)]
pub struct HelloRequest {
    pub name: String,
}
impl HelloRequest {
    pub fn encoded_len(&self) -> usize {
        self.name.len() + 2
    }
}
";
    let output = split_file("src/generated.rs", generated);
    let summary: Vec<StructRow<'_>> = output
        .pieces
        .iter()
        .map(|piece| {
            (
                piece.info.chunk_kind.as_str(),
                piece.info.symbol_name.as_deref(),
                piece.info.symbol_tail.as_deref(),
                piece.info.start_line,
                piece.info.end_line,
                piece.info.def_line,
            )
        })
        .collect();
    assert_eq!(
        summary,
        vec![
            (
                "struct",
                Some("HelloRequest"),
                Some("HelloRequest"),
                2,
                5,
                Some(3)
            ),
            (
                "impl",
                Some("HelloRequest"),
                Some("HelloRequest"),
                6,
                10,
                Some(6)
            ),
            (
                "method",
                Some("HelloRequest::encoded_len"),
                Some("encoded_len"),
                7,
                9,
                Some(7),
            ),
        ]
    );
    assert_eq!(
        output.pieces[0].code,
        "#[derive(Clone, PartialEq)]\npub struct HelloRequest {\n    pub name: String,\n}"
    );
}

#[test]
fn split_file_emits_macro_rules_as_macro_and_unparsed_macro_call_as_block() {
    let source = "\
macro_rules! cfg_net {
    ($($item:item)*) => {
        $( #[cfg(feature = \"net\")] $item )*
    };
}

route_table! {
    \"/connect\" => connect_handler,
}
";
    let output = split_file("src/macros.rs", source);
    assert_eq!(output.pieces.len(), 2);
    assert_eq!(
        output.pieces[0].info.symbol_name.as_deref(),
        Some("cfg_net")
    );
    assert_eq!(output.pieces[0].info.chunk_kind, "macro");
    assert_eq!(output.pieces[0].info.start_line, 1);
    assert_eq!(output.pieces[0].info.end_line, 5);
    assert_eq!(output.pieces[0].info.def_line, Some(1));
    assert_eq!(output.pieces[1].info.symbol_name, None);
    assert_eq!(output.pieces[1].info.chunk_kind, "block");
    assert_eq!(output.pieces[1].info.start_line, 7);
    assert_eq!(output.pieces[1].info.end_line, 9);
    assert_eq!(output.pieces[1].info.def_line, None);
    assert_eq!(
        output.pieces[1].code,
        "route_table! {\n    \"/connect\" => connect_handler,\n}"
    );
}

#[test]
fn split_file_keeps_valid_functions_around_a_mid_file_syntax_error() {
    let source = "\
/// Good docs.
pub fn good() -> u32 {
    1
}

this is not valid rust !!!

/// Other docs.
pub fn other() -> u32 {
    2
}
";
    let output = split_file("src/mid_error.rs", source);
    let summary: Vec<Row<'_>> = output
        .pieces
        .iter()
        .map(|piece| {
            (
                piece.info.symbol_name.as_deref(),
                piece.info.chunk_kind.as_str(),
                piece.info.start_line,
                piece.info.end_line,
                piece.info.def_line,
            )
        })
        .collect();
    assert_eq!(
        summary,
        vec![
            (Some("good"), "function", 1, 4, Some(2)),
            (None, "block", 6, 6, None),
            (Some("other"), "function", 8, 11, Some(9)),
        ]
    );
    assert_eq!(output.pieces[0].info.symbol_tail.as_deref(), Some("good"));
    assert_eq!(output.pieces[2].info.symbol_tail.as_deref(), Some("other"));
    assert_eq!(output.pieces[1].code, "this is not valid rust !!!");
}

#[test]
fn split_file_attaches_block_doc_comments_and_attributes() {
    let source = "\
/**
 * Config docs.
 */
#[derive(Debug)]
pub struct Boxed {
    pub value: u32,
}
";
    let output = split_file("src/boxed.rs", source);
    assert_eq!(output.pieces.len(), 1);
    let piece = &output.pieces[0];
    assert_eq!(piece.info.symbol_name.as_deref(), Some("Boxed"));
    assert_eq!(piece.info.chunk_kind, "struct");
    assert_eq!(piece.info.start_line, 1);
    assert_eq!(piece.info.end_line, 7);
    assert_eq!(piece.info.def_line, Some(5));
}

#[test]
fn split_file_recovers_broken_fixture_items_and_windows_the_gap() {
    let source = "\
pub fn ok_before(x: i32) -> i32 {
    x + 1
}

pub fn broken(x: i32) -> i32 {
    let y = x +;
    if y > 3 {
        return y;
}

pub struct Intact {
    pub id: u32,
}

pub fn ok_after() -> i32 {
    7
}
";
    let output = split_file("src/broken.rs", source);
    let summary: Vec<BrokenRow<'_>> = output
        .pieces
        .iter()
        .map(|piece| {
            (
                piece.info.symbol_name.as_deref(),
                Some(piece.info.chunk_kind.as_str()),
                piece.info.start_line,
                piece.info.end_line,
                piece.info.def_line,
            )
        })
        .collect();
    assert_eq!(
        summary,
        vec![
            (Some("ok_before"), Some("function"), 1, 3, Some(1)),
            (None, Some("block"), 5, 9, None),
            (Some("Intact"), Some("struct"), 11, 13, Some(11)),
            (Some("ok_after"), Some("function"), 15, 17, Some(15)),
        ]
    );
    assert_eq!(
        output.pieces[1].code,
        "pub fn broken(x: i32) -> i32 {\n    let y = x +;\n    if y > 3 {\n        return y;\n}"
    );
}

#[test]
fn split_file_covers_long_syntax_error_gap_with_80_line_windows() {
    let mut lines = vec![
        "pub fn ok_before(x: i32) -> i32 {".to_string(),
        "    x + 1".to_string(),
        "}".to_string(),
        String::new(),
        "pub fn broken(x: i32) -> i32 {".to_string(),
        "    let y = x +;".to_string(),
        "    if y > 3 {".to_string(),
    ];
    for value in 1..=100 {
        lines.push(format!("        let a{value} = {value};"));
    }
    lines.push("        return y;".to_string());
    lines.push("}".to_string());
    lines.push(String::new());
    lines.push("pub fn ok_after() -> i32 {".to_string());
    lines.push("    7".to_string());
    lines.push("}".to_string());
    let source = lines.join("\n") + "\n";

    let output = split_file("src/long_broken.rs", &source);
    let summary: Vec<Row<'_>> = output
        .pieces
        .iter()
        .map(|piece| {
            (
                piece.info.symbol_name.as_deref(),
                piece.info.chunk_kind.as_str(),
                piece.info.start_line,
                piece.info.end_line,
                piece.info.def_line,
            )
        })
        .collect();
    assert_eq!(
        summary,
        vec![
            (Some("ok_before"), "function", 1, 3, Some(1)),
            (None, "block", 5, 84, None),
            (None, "block", 70, 109, None),
            (Some("ok_after"), "function", 111, 113, Some(111)),
        ]
    );
    for block in &output.pieces[1..3] {
        assert!(block.info.end_line - block.info.start_line < 80);
        assert_eq!(
            block.info.token_count,
            estimate_tokens(block.code.len(), Some(Language::Rust))
        );
    }
    assert_eq!(output.pieces[1].code, lines[4..84].join("\n"));
    assert_eq!(output.pieces[2].code, lines[69..109].join("\n"));
}

#[test]
fn split_file_splits_long_trait_method_parts_preserving_metadata() {
    let mut lines = vec![
        "pub struct Worker {".to_string(),
        "}".to_string(),
        String::new(),
        "impl Work for Worker {".to_string(),
        "    fn run(&self) -> u64 {".to_string(),
        "        let mut acc = 0u64;".to_string(),
    ];
    for value in 1..=230 {
        lines.push(format!("        acc = acc.wrapping_add({value});"));
    }
    lines.push("        acc".to_string());
    lines.push("    }".to_string());
    lines.push("}".to_string());
    let source = lines.join("\n") + "\n";

    let output = split_file("src/worker.rs", &source);
    let parts: Vec<&PieceInput> = output
        .pieces
        .iter()
        .filter(|piece| piece.info.symbol_name.as_deref() == Some("Worker::run"))
        .collect();
    assert!(parts.len() > 1, "long method should split into parts");
    let part_count = u32::try_from(parts.len()).expect("part count fits u32");
    for (index, part) in parts.iter().enumerate() {
        let expected_part = u32::try_from(index + 1).expect("part number fits u32");
        assert_eq!(part.info.part, Some(expected_part));
        assert_eq!(part.info.part_count, Some(part_count));
        assert_eq!(part.info.symbol_name.as_deref(), Some("Worker::run"));
        assert_eq!(part.info.symbol_tail.as_deref(), Some("run"));
        assert_eq!(part.info.trait_name.as_deref(), Some("Work"));
        assert_eq!(part.info.chunk_kind, "method");
        assert_eq!(part.info.def_line, Some(5));
        assert!(part.code.split('\n').count() <= 200);
        assert!(part.code.len() <= 7_000);
        assert_eq!(
            part.info.token_count,
            estimate_tokens(part.code.len(), Some(Language::Rust))
        );
    }
    assert_eq!(parts.first().expect("parts").info.start_line, 5);
    assert_eq!(
        parts.last().expect("parts").info.end_line,
        (lines.len() - 1) as u32
    );
}

#[test]
fn split_file_splits_wide_rust_function_by_bytes() {
    let body_line = format!("    let _ = \"{}\";", "x".repeat(7_500));
    let source = format!("pub fn wide() {{\n{body_line}\n}}\n");
    let output = split_file("src/wide.rs", &source);
    let parts: Vec<&PieceInput> = output
        .pieces
        .iter()
        .filter(|piece| piece.info.symbol_name.as_deref() == Some("wide"))
        .collect();
    assert!(parts.len() > 1, "wide function should split by bytes");
    let part_count = u32::try_from(parts.len()).expect("part count fits u32");
    for (index, part) in parts.iter().enumerate() {
        let expected_part = u32::try_from(index + 1).expect("part number fits u32");
        assert_eq!(part.info.part, Some(expected_part));
        assert_eq!(part.info.part_count, Some(part_count));
        assert_eq!(part.info.symbol_tail.as_deref(), Some("wide"));
        assert_eq!(part.info.def_line, Some(1));
        assert!(part.code.len() <= 7_000);
    }
}

#[test]
fn split_file_handles_deeply_nested_rust_expressions_iteratively() {
    let depth = 5_000;
    let expression = format!("{}1{}", "(".repeat(depth), ")".repeat(depth));
    let source = format!("pub fn deep() -> i32 {{\n    {expression}\n}}\n");
    let output = split_file("src/deep.rs", &source);

    assert!(!output.pieces.is_empty());
    let part_count = u32::try_from(output.pieces.len()).expect("part count fits u32");
    for (index, piece) in output.pieces.iter().enumerate() {
        let expected_part = u32::try_from(index + 1).expect("part number fits u32");
        assert_eq!(piece.info.symbol_name.as_deref(), Some("deep"));
        assert_eq!(piece.info.symbol_tail.as_deref(), Some("deep"));
        assert_eq!(piece.info.chunk_kind, "function");
        assert_eq!(piece.info.def_line, Some(1));
        assert_eq!(piece.info.part, Some(expected_part));
        assert_eq!(piece.info.part_count, Some(part_count));
    }
}

#[test]
fn split_file_attaches_docs_and_attributes_to_long_constants() {
    let source = "\
/// Lookup table.
#[cfg(test)]
pub const TABLE: [u32; 10] = [
    1,
    2,
    3,
    4,
    5,
    6,
    7,
    8,
    9,
    10,
];
";
    let output = split_file("src/table.rs", source);

    assert_eq!(output.pieces.len(), 1);
    let piece = &output.pieces[0];
    assert_eq!(piece.info.symbol_name.as_deref(), Some("TABLE"));
    assert_eq!(piece.info.chunk_kind, "block");
    assert_eq!(piece.info.start_line, 1);
    assert_eq!(piece.info.end_line, 14);
    assert_eq!(piece.info.def_line, None);
    assert_eq!(piece.code, source.trim_end());
}

#[test]
fn split_file_long_const_threshold_is_ten_lines_versus_eleven_lines() {
    let mut lines = vec!["pub const TEN: [u32; 8] = [".to_string()];
    for value in 1..=8 {
        lines.push(format!("    {value},"));
    }
    lines.push("];".to_string());
    lines.push(String::new());
    lines.push("pub fn gap() {}".to_string());
    lines.push(String::new());
    lines.push("pub const ELEVEN: [u32; 9] = [".to_string());
    for value in 1..=9 {
        lines.push(format!("    {value},"));
    }
    lines.push("];".to_string());
    let source = lines.join("\n") + "\n";

    let output = split_file("src/consts.rs", &source);
    let summary: Vec<Row<'_>> = output
        .pieces
        .iter()
        .map(|piece| {
            (
                piece.info.symbol_name.as_deref(),
                piece.info.chunk_kind.as_str(),
                piece.info.start_line,
                piece.info.end_line,
                piece.info.def_line,
            )
        })
        .collect();
    assert_eq!(
        summary,
        vec![
            (None, "block", 1, 10, None),
            (Some("gap"), "function", 12, 12, Some(12)),
            (Some("ELEVEN"), "block", 14, 24, None),
        ]
    );
}

#[test]
fn split_file_keeps_inner_docs_as_leftovers_instead_of_attaching_them() {
    let root_source = "\
//! Module docs.
fn a() {}

/*! Block module docs. */
fn b() {}
";
    let output = split_file("src/docs.rs", root_source);
    let summary: Vec<Row<'_>> = output
        .pieces
        .iter()
        .map(|piece| {
            (
                piece.info.symbol_name.as_deref(),
                piece.info.chunk_kind.as_str(),
                piece.info.start_line,
                piece.info.end_line,
                piece.info.def_line,
            )
        })
        .collect();
    assert_eq!(
        summary,
        vec![
            (None, "block", 1, 1, None),
            (Some("a"), "function", 2, 2, Some(2)),
            (None, "block", 4, 4, None),
            (Some("b"), "function", 5, 5, Some(5)),
        ]
    );
    assert_eq!(output.pieces[0].code, "//! Module docs.");
    assert_eq!(output.pieces[2].code, "/*! Block module docs. */");

    let nested_source = "\
pub mod inner {
    //! Inner module docs.
    fn nested() {}
}
";
    let output = split_file("src/nested_docs.rs", nested_source);
    let summary: Vec<Row<'_>> = output
        .pieces
        .iter()
        .map(|piece| {
            (
                piece.info.symbol_name.as_deref(),
                piece.info.chunk_kind.as_str(),
                piece.info.start_line,
                piece.info.end_line,
                piece.info.def_line,
            )
        })
        .collect();
    assert_eq!(
        summary,
        vec![
            (None, "block", 2, 2, None),
            (Some("nested"), "function", 3, 3, Some(3)),
        ]
    );
    assert_eq!(output.pieces[0].code, "    //! Inner module docs.");
}

#[test]
fn split_file_evaluates_standalone_plain_comment_runs_consecutively() {
    let source = "\
// skip one line

// keep one
// keep two
// keep three

// skip two a
// skip two b

// skip two c
// skip two d

pub fn after() -> u32 {
    1
}
";
    let output = split_file("src/comments.rs", source);
    let summary: Vec<Row<'_>> = output
        .pieces
        .iter()
        .map(|piece| {
            (
                piece.info.symbol_name.as_deref(),
                piece.info.chunk_kind.as_str(),
                piece.info.start_line,
                piece.info.end_line,
                piece.info.def_line,
            )
        })
        .collect();
    assert_eq!(
        summary,
        vec![
            (None, "block", 3, 5, None),
            (Some("after"), "function", 13, 15, Some(13)),
        ]
    );
    assert_eq!(
        output.pieces[0].code,
        "// keep one\n// keep two\n// keep three"
    );
}

#[test]
fn split_file_keeps_block_comments_with_internal_blank_lines() {
    let source = "\
/*
 * docs line.

 * more
 */

pub fn a() {}

/*!
 * inner docs.

 * more
 */
pub fn b() {}
";
    let output = split_file("src/block_comments.rs", source);
    let summary: Vec<Row<'_>> = output
        .pieces
        .iter()
        .map(|piece| {
            (
                piece.info.symbol_name.as_deref(),
                piece.info.chunk_kind.as_str(),
                piece.info.start_line,
                piece.info.end_line,
                piece.info.def_line,
            )
        })
        .collect();
    assert_eq!(
        summary,
        vec![
            (None, "block", 1, 5, None),
            (Some("a"), "function", 7, 7, Some(7)),
            (None, "block", 9, 13, None),
            (Some("b"), "function", 14, 14, Some(14)),
        ]
    );
    assert_eq!(output.pieces[0].code, "/*\n * docs line.\n\n * more\n */");
    assert_eq!(output.pieces[2].code, "/*!\n * inner docs.\n\n * more\n */");
}

#[test]
fn split_file_skips_block_style_license_banner() {
    let source = "\
/* Copyright 2026 Example Authors. */
#[derive(Debug)]
pub struct Boxed {
    pub value: u32,
}
";
    let output = split_file("src/boxed.rs", source);
    assert_eq!(output.pieces.len(), 1);
    let piece = &output.pieces[0];
    assert_eq!(piece.info.symbol_name.as_deref(), Some("Boxed"));
    assert_eq!(piece.info.chunk_kind, "struct");
    assert_eq!(piece.info.start_line, 2);
    assert_eq!(piece.info.end_line, 5);
    assert_eq!(piece.info.def_line, Some(3));
    assert_eq!(
        piece.code,
        "#[derive(Debug)]\npub struct Boxed {\n    pub value: u32,\n}"
    );
}

#[test]
fn split_file_emits_enum_as_enum_container() {
    let source = "\
pub enum Mode {
    Fast,
    Safe,
}
";
    let output = split_file("src/lib.rs", source);

    assert_eq!(output.pieces.len(), 1);
    assert_eq!(output.pieces[0].info.symbol_name.as_deref(), Some("Mode"));
    assert_eq!(output.pieces[0].info.chunk_kind, "enum");
    assert_eq!(
        output.pieces[0].code,
        "pub enum Mode {\n    Fast,\n    Safe,\n}"
    );
}

#[test]
fn split_file_attaches_doc_comment_to_same_line_attribute() {
    let source = "\
/// Builds a value.
#[inline] pub fn build() -> u32 {
    1
}
";
    let output = split_file("src/attr_same_line.rs", source);
    assert_eq!(output.pieces.len(), 1);
    let piece = &output.pieces[0];
    assert_eq!(piece.info.symbol_name.as_deref(), Some("build"));
    assert_eq!(piece.info.start_line, 1);
    assert_eq!(piece.info.end_line, 4);
    assert_eq!(piece.info.def_line, Some(2));
    assert_eq!(
        piece.code,
        "/// Builds a value.\n#[inline] pub fn build() -> u32 {\n    1\n}"
    );
}

#[test]
fn split_file_attaches_block_doc_after_same_line_attribute() {
    let source = "\
#[inline] /** Builds a value. */
pub fn build() -> u32 {
    1
}
";
    let output = split_file("src/attr_then_doc.rs", source);
    assert_eq!(output.pieces.len(), 1);
    let piece = &output.pieces[0];
    assert_eq!(piece.info.symbol_name.as_deref(), Some("build"));
    assert_eq!(piece.info.start_line, 1);
    assert_eq!(piece.info.end_line, 4);
    assert_eq!(piece.info.def_line, Some(2));
    assert_eq!(
        piece.code,
        "#[inline] /** Builds a value. */\npub fn build() -> u32 {\n    1\n}"
    );
}

#[test]
fn split_file_attaches_a_long_leading_comment_sequence_linearly() {
    let comments = "/*x*/ ".repeat(1_000);
    let source = format!("{comments}\npub fn build() {{}}\n");
    let output = split_file("src/long_comments.rs", &source);
    assert_eq!(output.pieces.len(), 1);
    let piece = &output.pieces[0];
    assert_eq!(piece.info.symbol_name.as_deref(), Some("build"));
    assert_eq!(piece.info.start_line, 1);
    assert_eq!(piece.info.end_line, 2);
    assert_eq!(piece.info.def_line, Some(2));
    assert_eq!(piece.info.part, None);
    assert_eq!(piece.code, source.trim_end());
}

#[test]
fn split_file_keeps_leading_docs_after_a_previous_definitions_trailing_comment() {
    for trailing in ["// explains a", "/* explains a */"] {
        let source = format!(
            "fn a() {{}} {trailing}\n/// Builds a value.\n#[inline]\npub fn build() -> u32 {{\n    1\n}}\n"
        );
        let output = split_file("src/trailing_then_docs.rs", &source);
        let summary: Vec<Row<'_>> = output
            .pieces
            .iter()
            .map(|piece| {
                (
                    piece.info.symbol_name.as_deref(),
                    piece.info.chunk_kind.as_str(),
                    piece.info.start_line,
                    piece.info.end_line,
                    piece.info.def_line,
                )
            })
            .collect();
        assert_eq!(
            summary,
            vec![
                (Some("a"), "function", 1, 1, Some(1)),
                (Some("build"), "function", 2, 6, Some(4)),
            ]
        );
        assert_eq!(
            output.pieces[1].code,
            "/// Builds a value.\n#[inline]\npub fn build() -> u32 {\n    1\n}"
        );
    }
}

#[test]
fn split_file_does_not_attach_trailing_comments_to_the_next_definition() {
    for second_line_comment in [false, true] {
        let trailing = if second_line_comment {
            "// explains a"
        } else {
            "/* explains a */"
        };
        let source = format!("fn a() {{}} {trailing}\nfn b() {{}}\n");
        let output = split_file("src/trailing.rs", &source);
        let summary: Vec<Row<'_>> = output
            .pieces
            .iter()
            .map(|piece| {
                (
                    piece.info.symbol_name.as_deref(),
                    piece.info.chunk_kind.as_str(),
                    piece.info.start_line,
                    piece.info.end_line,
                    piece.info.def_line,
                )
            })
            .collect();
        assert_eq!(
            summary,
            vec![
                (Some("a"), "function", 1, 1, Some(1)),
                (Some("b"), "function", 2, 2, Some(2)),
            ]
        );
    }
}

#[test]
fn split_file_uses_fn_line_as_def_line_after_modifiers() {
    let source = "\
pub async
fn run() -> u32 {
    1
}
";
    let output = split_file("src/async_fn.rs", source);
    assert_eq!(output.pieces.len(), 1);
    assert_eq!(output.pieces[0].info.def_line, Some(2));
    assert_eq!(output.pieces[0].info.start_line, 1);
    assert_eq!(output.pieces[0].info.end_line, 4);

    let impl_source = "\
impl Worker {
    pub async
    fn run(&self) -> u32 {
        1
    }
}
";
    let output = split_file("src/async_method.rs", impl_source);
    assert_eq!(output.pieces.len(), 2);
    assert_eq!(output.pieces[0].info.chunk_kind, "impl");
    assert_eq!(output.pieces[0].info.def_line, Some(1));
    assert_eq!(
        output.pieces[1].info.symbol_name.as_deref(),
        Some("Worker::run")
    );
    assert_eq!(output.pieces[1].info.start_line, 2);
    assert_eq!(output.pieces[1].info.end_line, 5);
    assert_eq!(output.pieces[1].info.def_line, Some(3));
}

#[test]
fn split_file_extracts_impl_type_through_reference_and_generic_wrappers() {
    let source = "\
impl Trait for &crate::Wrapper<other::Item> {
    fn method(&self) {}
}
";
    let output = split_file("src/wrapped_impl.rs", source);
    assert_eq!(output.pieces.len(), 2);
    let container = &output.pieces[0];
    assert_eq!(container.info.symbol_name.as_deref(), Some("Wrapper"));
    assert_eq!(container.info.trait_name.as_deref(), Some("Trait"));
    assert_eq!(container.info.chunk_kind, "impl");
    assert_eq!(container.info.def_line, Some(1));
    let method = &output.pieces[1];
    assert_eq!(method.info.symbol_name.as_deref(), Some("Wrapper::method"));
    assert_eq!(method.info.symbol_tail.as_deref(), Some("method"));
    assert_eq!(method.info.trait_name.as_deref(), Some("Trait"));
}

#[test]
fn split_file_keeps_short_const_with_trailing_comment() {
    let source = "const LIMIT: usize = 10; // Maximum size\n\npub fn after() {}\n";
    let output = split_file("src/const_comment.rs", source);
    let summary: Vec<Row<'_>> = output
        .pieces
        .iter()
        .map(|piece| {
            (
                piece.info.symbol_name.as_deref(),
                piece.info.chunk_kind.as_str(),
                piece.info.start_line,
                piece.info.end_line,
                piece.info.def_line,
            )
        })
        .collect();
    assert_eq!(
        summary,
        vec![
            (None, "block", 1, 1, None),
            (Some("after"), "function", 3, 3, Some(3)),
        ]
    );
    assert_eq!(
        output.pieces[0].code,
        "const LIMIT: usize = 10; // Maximum size"
    );
}

#[test]
fn split_file_maps_oversized_shortened_container_parts_to_source_lines() {
    let mut lines = vec![
        "impl Worker {".to_string(),
        "    fn first(&self) -> u32 {".to_string(),
    ];
    for value in 1..=50 {
        lines.push(format!("        let _ = {value};"));
    }
    lines.push("        0".to_string());
    lines.push("    }".to_string());
    for index in 1..=199 {
        lines.push(format!("    fn m{index}(&self) {{}}"));
    }
    lines.push("}".to_string());
    let source = lines.join("\n") + "\n";

    let output = split_file("src/big_impl.rs", &source);
    let container_parts: Vec<&PieceInput> = output
        .pieces
        .iter()
        .filter(|piece| {
            piece.info.symbol_name.as_deref() == Some("Worker") && piece.info.chunk_kind == "impl"
        })
        .collect();
    let ranges: Vec<(u32, u32, Option<u32>, Option<u32>)> = container_parts
        .iter()
        .map(|piece| {
            (
                piece.info.start_line,
                piece.info.end_line,
                piece.info.part,
                piece.info.part_count,
            )
        })
        .collect();
    assert_eq!(
        ranges,
        vec![
            (1, 132, Some(1), Some(3)),
            (118, 197, Some(2), Some(3)),
            (183, 254, Some(3), Some(3)),
        ]
    );
    for piece in container_parts {
        assert_eq!(piece.info.def_line, Some(1));
        assert!(piece.code.len() <= 7_000);
        assert!(piece.code.split('\n').count() <= 200);
    }
}

#[test]
fn split_file_deduplicates_oversized_parts_across_error_windows() {
    let mut lines = vec![
        "pub fn ok_before(x: i32) -> i32 {".to_string(),
        "    x + 1".to_string(),
        "}".to_string(),
        String::new(),
        "pub fn broken(x: i32) -> i32 {".to_string(),
        "    let y = x +;".to_string(),
        "    if y > 3 {".to_string(),
    ];
    for value in 1..=100 {
        if value == 67 {
            lines.push(format!("        let a67 = \"{}\";", "x".repeat(20_000)));
        } else {
            lines.push(format!("        let a{value} = {value};"));
        }
    }
    lines.push("        return y;".to_string());
    lines.push("}".to_string());
    lines.push(String::new());
    lines.push("pub fn ok_after() -> i32 {".to_string());
    lines.push("    7".to_string());
    lines.push("}".to_string());
    let source = lines.join("\n") + "\n";

    let output = split_file("src/long_broken.rs", &source);
    let summary: Vec<GapRow<'_>> = output
        .pieces
        .iter()
        .map(|piece| {
            (
                piece.info.symbol_name.as_deref(),
                piece.info.start_line,
                piece.info.end_line,
                piece.info.part,
                piece.info.part_count,
            )
        })
        .collect();
    assert_eq!(
        summary,
        vec![
            (Some("ok_before"), 1, 3, None, None),
            (None, 5, 73, Some(1), Some(4)),
            (None, 74, 74, Some(2), Some(4)),
            (None, 74, 74, Some(3), Some(4)),
            (None, 74, 74, Some(4), Some(4)),
            (None, 75, 109, Some(1), Some(1)),
            (Some("ok_after"), 111, 113, None, None),
        ]
    );
}

#[test]
fn split_file_follows_fixture_q15_whole_line_raw_code_for_same_line_definitions() {
    let source = "fn a() {} fn b() {}\n";
    let output = split_file("src/same_line.rs", source);
    assert_eq!(output.pieces.len(), 2);
    assert_eq!(output.pieces[0].info.symbol_name.as_deref(), Some("a"));
    assert_eq!(output.pieces[1].info.symbol_name.as_deref(), Some("b"));
    assert_eq!(output.pieces[0].code, source.trim_end());
    assert_eq!(output.pieces[1].code, source.trim_end());
}

#[test]
fn split_file_reparses_brace_macro_bodies_with_outer_line_numbers() {
    let source = "\
cfg_net! {
    pub struct TcpStream {
        fd: i32,
    }

    impl TcpStream {
        pub fn connect(&self) -> i32 {
            self.fd
        }
    }

    cfg_unix! {
        /// Returns the raw descriptor.
        pub fn raw_fd() -> i32 {
            3
        }

        pub mod uds {
            pub fn bind() -> bool {
                true
            }
        }
    }

    route_table! {
        \"/connect\" => connect_handler,
    }
}
";
    let output = split_file("src/macro_wrapped.rs", source);
    let summary: Vec<Row<'_>> = output
        .pieces
        .iter()
        .map(|piece| {
            (
                piece.info.symbol_name.as_deref(),
                piece.info.chunk_kind.as_str(),
                piece.info.start_line,
                piece.info.end_line,
                piece.info.def_line,
            )
        })
        .collect();
    assert_eq!(
        summary,
        vec![
            (Some("TcpStream"), "struct", 2, 4, Some(2)),
            (Some("TcpStream"), "impl", 6, 10, Some(6)),
            (Some("TcpStream::connect"), "method", 7, 9, Some(7)),
            (Some("raw_fd"), "function", 13, 16, Some(14)),
            (Some("bind"), "function", 19, 21, Some(19)),
            (None, "block", 25, 27, None),
        ]
    );
    assert_eq!(
        output.pieces[0].code,
        "    pub struct TcpStream {\n        fd: i32,\n    }"
    );
    assert_eq!(
        output.pieces[1].code,
        "    impl TcpStream {\n        pub fn connect(&self) -> i32 { ... }\n    }"
    );
    assert_eq!(
        output.pieces[3].code,
        "        /// Returns the raw descriptor.\n        pub fn raw_fd() -> i32 {\n            3\n        }"
    );
    assert_eq!(
        output.pieces[5].code,
        "    route_table! {\n        \"/connect\" => connect_handler,\n    }"
    );
}

#[test]
fn split_file_handles_non_item_macro_expressions_without_spurious_pieces() {
    let source = "\
pub fn uses_macros() {
    let values = vec![1, 2, 3];
    println!(\"{:?}\", values);
}
";
    let output = split_file("src/uses_macros.rs", source);
    assert_eq!(output.pieces.len(), 1);
    assert_eq!(
        output.pieces[0].info.symbol_name.as_deref(),
        Some("uses_macros")
    );
    assert_eq!(output.pieces[0].info.chunk_kind, "function");

    let top_level = "\
vec![1, 2, 3];
println!(\"hi\");
non_rust_items! {
    \"/connect\" => connect_handler,
}
";
    let output = split_file("src/top_level_macros.rs", top_level);
    assert_eq!(output.pieces.len(), 2);
    for piece in &output.pieces {
        assert_eq!(piece.info.symbol_name, None);
        assert_eq!(piece.info.chunk_kind, "block");
        assert_eq!(piece.info.def_line, None);
    }
    assert_eq!(
        output
            .pieces
            .iter()
            .map(|piece| (piece.info.start_line, piece.info.end_line))
            .collect::<Vec<_>>(),
        vec![(1, 2), (3, 5)]
    );
}

#[test]
fn split_file_caps_recursive_macro_body_depth() {
    let mut eight_levels = String::new();
    for level in 0..8 {
        eight_levels.push_str(&format!("m{level}! {{\n"));
    }
    eight_levels.push_str("pub fn deepest() {}\n");
    for _ in 0..8 {
        eight_levels.push_str("}\n");
    }
    let output = split_file("src/eight_levels.rs", &eight_levels);
    assert_eq!(output.pieces.len(), 1);
    assert_eq!(
        output.pieces[0].info.symbol_name.as_deref(),
        Some("deepest")
    );
    assert_eq!(output.pieces[0].info.chunk_kind, "function");
    assert_eq!(output.pieces[0].info.start_line, 9);
    assert_eq!(output.pieces[0].info.end_line, 9);
    assert_eq!(output.pieces[0].info.def_line, Some(9));

    let nine_levels = 9;
    let mut over_cap = String::new();
    for level in 0..nine_levels {
        over_cap.push_str(&format!("m{level}! {{\n"));
    }
    over_cap.push_str("pub fn too_deep() {}\n");
    for _ in 0..nine_levels {
        over_cap.push_str("}\n");
    }
    let output = split_file("src/over_cap.rs", &over_cap);
    assert_eq!(output.pieces.len(), 1);
    assert_eq!(output.pieces[0].info.symbol_name, None);
    assert_eq!(output.pieces[0].info.chunk_kind, "block");
    assert_eq!(output.pieces[0].info.start_line, 1);
    assert_eq!(output.pieces[0].info.end_line, 19);

    let levels = 12;
    let mut deeper = String::new();
    for level in 0..levels {
        deeper.push_str(&format!("m{level}! {{\n"));
    }
    deeper.push_str("pub fn way_too_deep() {}\n");
    for _ in 0..levels {
        deeper.push_str("}\n");
    }
    let output = split_file("src/too_deep.rs", &deeper);
    assert_eq!(output.pieces.len(), 1);
    assert_eq!(output.pieces[0].info.symbol_name, None);
    assert_eq!(output.pieces[0].info.chunk_kind, "block");
    assert_eq!(output.pieces[0].info.start_line, 1);
    assert_eq!(output.pieces[0].info.end_line, 25);
}

#[test]
fn split_file_handles_single_line_and_empty_brace_macro_bodies() {
    let single = "cfg_net! { pub fn inline() {} }\n";
    let output = split_file("src/inline_macro.rs", single);
    assert_eq!(output.pieces.len(), 1);
    assert_eq!(output.pieces[0].info.symbol_name.as_deref(), Some("inline"));
    assert_eq!(output.pieces[0].info.chunk_kind, "function");
    assert_eq!(output.pieces[0].info.start_line, 1);
    assert_eq!(output.pieces[0].info.end_line, 1);
    assert_eq!(output.pieces[0].info.def_line, Some(1));
    assert_eq!(output.pieces[0].code, single.trim_end());

    let empty = "cfg_net! {}\n";
    let output = split_file("src/empty_macro.rs", empty);
    assert_eq!(output.pieces.len(), 1);
    assert_eq!(output.pieces[0].info.symbol_name, None);
    assert_eq!(output.pieces[0].info.chunk_kind, "block");
    assert_eq!(output.pieces[0].info.start_line, 1);
    assert_eq!(output.pieces[0].info.end_line, 1);
    assert_eq!(output.pieces[0].code, empty.trim_end());

    let malformed = "cfg_net! {\n    pub fn unclosed() {\n";
    let output = split_file("src/malformed_macro.rs", malformed);
    assert!(!output.pieces.is_empty());
}
