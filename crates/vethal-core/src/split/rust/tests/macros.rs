use super::Row;
use crate::split::split_file;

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

#[test]
fn split_file_extracts_macro_wrapped_methods_inside_containers() {
    let source = "\
impl Stream {
    cfg_net! {
        /// Connects the stream.
        pub fn connect(&self) -> bool {
            true
        }
    }
}

impl fmt::Display for Stream {
    cfg_net! {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            write!(f, \"stream\")
        }
    }
}

pub trait Store {
    cfg_unix! {
        fn has(&self) -> bool {
            true
        }
    }
}
";
    let output = split_file("src/macro_members.rs", source);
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
            (Some("Stream"), "impl", 1, 8, Some(1)),
            (Some("Stream::connect"), "method", 3, 6, Some(4)),
            (Some("Stream"), "impl", 10, 16, Some(10)),
            (Some("Stream::fmt"), "method", 12, 14, Some(12)),
            (Some("Store"), "interface", 18, 24, Some(18)),
            (Some("Store::has"), "method", 20, 22, Some(20)),
        ]
    );
    assert_eq!(output.pieces[1].info.trait_name, None);
    assert_eq!(
        output.pieces[2].info.trait_name.as_deref(),
        Some("fmt::Display")
    );
    assert_eq!(
        output.pieces[3].info.trait_name.as_deref(),
        Some("fmt::Display")
    );
    assert_eq!(output.pieces[4].info.trait_name, None);
    assert_eq!(
        output.pieces[0].code,
        "impl Stream {\n    cfg_net! {\n        /// Connects the stream.\n        pub fn connect(&self) -> bool { ... }\n    }\n}"
    );
    assert_eq!(
        output.pieces[1].code,
        "        /// Connects the stream.\n        pub fn connect(&self) -> bool {\n            true\n        }"
    );
    assert_eq!(
        output.pieces[2].code,
        "impl fmt::Display for Stream {\n    cfg_net! {\n        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result { ... }\n    }\n}"
    );
    assert_eq!(
        output.pieces[4].code,
        "pub trait Store {\n    cfg_unix! {\n        fn has(&self) -> bool { ... }\n    }\n}"
    );
}

#[test]
fn split_file_preserves_code_sharing_macro_delimiter_lines() {
    let open = "m! { const FLAG: bool = true;\n    pub fn f() {}\n}\n";
    let output = split_file("src/open_macro_delimiter.rs", open);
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
            (Some("f"), "function", 2, 2, Some(2)),
        ]
    );
    assert_eq!(output.pieces[0].code, "m! { const FLAG: bool = true;");

    let close = "m! {\n    pub fn f() {}\n    const FLAG: bool = true; }\n";
    let output = split_file("src/close_macro_delimiter.rs", close);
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
            (Some("f"), "function", 2, 2, Some(2)),
            (None, "block", 3, 3, None),
        ]
    );
    assert_eq!(output.pieces[1].code, "    const FLAG: bool = true; }");
}

#[test]
fn split_file_preserves_code_after_macro_delimiter_block_comments() {
    let open = "m! { /* note */ const FLAG: bool = true;\n    pub fn f() {}\n}\n";
    let output = split_file("src/open_macro_block_comment.rs", open);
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
            (Some("f"), "function", 2, 2, Some(2)),
        ]
    );
    assert_eq!(
        output.pieces[0].code,
        "m! { /* note */ const FLAG: bool = true;"
    );

    let close = "m! {\n    pub fn f() {}\n} /* note */ const FLAG: bool = true;\n";
    let output = split_file("src/close_macro_block_comment.rs", close);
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
            (Some("f"), "function", 2, 2, Some(2)),
            (None, "block", 3, 3, None),
        ]
    );
    assert_eq!(
        output.pieces[1].code,
        "} /* note */ const FLAG: bool = true;"
    );

    let comments_only = "m! {\n    pub fn f() {}\n} /* note */\n";
    let output = split_file("src/macro_comment_tail.rs", comments_only);
    assert_eq!(output.pieces.len(), 1);
    assert_eq!(output.pieces[0].info.symbol_name.as_deref(), Some("f"));
    assert_eq!(output.pieces[0].info.start_line, 2);
    assert_eq!(output.pieces[0].info.end_line, 2);
}

#[test]
fn split_file_handles_multiline_comments_after_macro_braces() {
    let closing_no_code = "m! {\n    pub fn f() {}\n} /* note\n continued */\n";
    let output = split_file("src/macro_multiline_tail.rs", closing_no_code);
    assert_eq!(output.pieces.len(), 1);
    assert_eq!(output.pieces[0].info.symbol_name.as_deref(), Some("f"));
    assert_eq!(output.pieces[0].info.start_line, 2);
    assert_eq!(output.pieces[0].info.end_line, 2);

    let opening_no_code = "m! { /* note\n continued */\n    pub fn f() {}\n}\n";
    let output = split_file("src/macro_multiline_open.rs", opening_no_code);
    assert_eq!(output.pieces.len(), 1);
    assert_eq!(output.pieces[0].info.symbol_name.as_deref(), Some("f"));
    assert_eq!(output.pieces[0].info.start_line, 3);
    assert_eq!(output.pieces[0].info.end_line, 3);

    let closing_then_code =
        "m! {\n    pub fn f() {}\n} /* note\n continued */ const FLAG: bool = true;\n";
    let output = split_file("src/macro_multiline_tail_code.rs", closing_then_code);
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
    assert!(
        summary.contains(&(Some("f"), "function", 2, 2, Some(2))),
        "missing extracted function: {summary:?}"
    );
    assert!(
        output
            .pieces
            .iter()
            .any(|piece| piece.info.symbol_name.is_none()
                && piece.code.contains("const FLAG: bool = true;")),
        "code after multiline comment terminator was dropped: {:?}",
        output
            .pieces
            .iter()
            .map(|piece| piece.code.as_str())
            .collect::<Vec<_>>()
    );

    let long_comment = "m! {\n    pub fn f() {}\n} /* note\n line two\n line three\n line four */\nconst AFTER: bool = true;\n";
    let output = split_file("src/macro_long_multiline_comment.rs", long_comment);
    assert!(
        output
            .pieces
            .iter()
            .any(|piece| piece.info.symbol_name.as_deref() == Some("f")),
        "missing extracted function for long comment case"
    );
    assert!(
        output
            .pieces
            .iter()
            .any(|piece| piece.info.symbol_name.is_none()
                && piece.code.contains("const AFTER: bool = true;")),
        "code after long multiline comment was dropped: {:?}",
        output
            .pieces
            .iter()
            .map(|piece| piece.code.as_str())
            .collect::<Vec<_>>()
    );

    let nested_comment =
        "m! {\n    pub fn f() {}\n} /* outer /* inner */ still outer\n next line */\n";
    let output = split_file("src/macro_nested_multiline_comment.rs", nested_comment);
    assert_eq!(output.pieces.len(), 1);
    assert_eq!(output.pieces[0].info.symbol_name.as_deref(), Some("f"));

    let nested_then_code = "m! {\n    pub fn f() {}\n} /* outer /* inner */ still outer\n next */ const FLAG: bool = true;\n";
    let output = split_file("src/macro_nested_comment_then_code.rs", nested_then_code);
    assert!(
        output
            .pieces
            .iter()
            .any(|piece| piece.info.symbol_name.as_deref() == Some("f")),
        "missing extracted function for nested comment case"
    );
    assert!(
        output
            .pieces
            .iter()
            .any(|piece| piece.info.symbol_name.is_none()
                && piece.code.contains("const FLAG: bool = true;")),
        "code after nested comment terminator was dropped: {:?}",
        output
            .pieces
            .iter()
            .map(|piece| piece.code.as_str())
            .collect::<Vec<_>>()
    );
}
