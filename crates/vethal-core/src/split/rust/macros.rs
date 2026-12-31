use tree_sitter::{Node, Point, Range, Tree};

use super::super::normalize::nfc;
use super::{PieceDraft, RustSplitter, function_def_line, mark_lines, node_lines, rust_parser};

const MAX_MACRO_DEPTH: usize = 8;

pub(super) struct MacroMember {
    pub(super) start_line: u32,
    pub(super) end_line: u32,
    pub(super) def_line: u32,
    pub(super) method_name: String,
    pub(super) code: String,
    pub(super) body_span: Option<(usize, usize)>,
}

impl<'a> RustSplitter<'a> {
    pub(super) fn process_macro_invocation(&mut self, node: Node<'_>, macro_depth: usize) {
        let Some((token_tree, body_tree)) = self.eligible_macro_body(node, macro_depth) else {
            self.emit_macro_call_block(node);
            return;
        };
        let body_root = body_tree.root_node();
        let pieces_before = self.pieces.len();
        self.collect_line_masks(body_root);
        if body_root.kind() == "ERROR" {
            self.recover_from_error(body_root, macro_depth + 1);
        } else {
            self.visit_scope(body_root, macro_depth + 1);
        }
        let recovered_named = self.pieces[pieces_before..]
            .iter()
            .any(|piece| piece.symbol_name.is_some());
        if recovered_named {
            self.mark_macro_delimiters(node, token_tree);
        } else {
            self.pieces.truncate(pieces_before);
            self.emit_macro_call_block(node);
        }
    }

    pub(super) fn collect_member_macros(
        &mut self,
        body: Node<'_>,
        macro_depth: usize,
        out: &mut Vec<MacroMember>,
    ) {
        self.collect_macro_scope(body, macro_depth, out, false);
    }

    fn collect_macro_scope(
        &mut self,
        scope: Node<'_>,
        macro_depth: usize,
        out: &mut Vec<MacroMember>,
        collect_functions: bool,
    ) {
        let mut cursor = scope.walk();
        let children: Vec<Node> = scope.named_children(&mut cursor).collect();
        for child in children {
            match child.kind() {
                "function_item" if collect_functions => {
                    if let Some(member) = self.macro_member(child) {
                        out.push(member);
                    }
                }
                "macro_invocation" => {
                    if let Some((_token_tree, body_tree)) =
                        self.eligible_macro_body(child, macro_depth)
                    {
                        let body_root = body_tree.root_node();
                        self.collect_line_masks(body_root);
                        self.collect_macro_scope(body_root, macro_depth + 1, out, true);
                    }
                }
                _ => {}
            }
        }
    }

    fn macro_member(&self, node: Node<'_>) -> Option<MacroMember> {
        let name_node = node.child_by_field_name("name")?;
        let (_, node_end) = node_lines(node);
        let start_line = self.start_line_for(node, true);
        let body_span = node
            .child_by_field_name("body")
            .filter(|body| body.kind() == "block")
            .map(|body| (body.start_byte(), body.end_byte()));
        Some(MacroMember {
            start_line,
            end_line: node_end,
            def_line: function_def_line(node),
            method_name: nfc(self.node_text(name_node).trim()),
            code: self.lines_code(start_line, node_end),
            body_span,
        })
    }

    fn eligible_macro_body<'t>(
        &self,
        node: Node<'t>,
        macro_depth: usize,
    ) -> Option<(Node<'t>, Tree)> {
        if macro_depth >= MAX_MACRO_DEPTH {
            return None;
        }
        let token_tree = Self::macro_token_tree(node)?;
        let token_text = self.node_text(token_tree);
        if !token_text.starts_with('{') || !token_text.ends_with('}') {
            return None;
        }
        let (body_start, body_end) = (token_tree.start_byte() + 1, token_tree.end_byte() - 1);
        if body_end <= body_start || self.source[body_start..body_end].trim().is_empty() {
            return None;
        }
        let body_tree = self.parse_included_macro_body(token_tree)?;
        Some((token_tree, body_tree))
    }

    fn mark_macro_delimiters(&mut self, node: Node<'_>, token_tree: Node<'_>) {
        let (macro_start, macro_end) = node_lines(node);
        let (tree_start, tree_end) = node_lines(token_tree);
        let line_start_byte = |line: u32| self.line_starts[(line - 1) as usize];
        let line_end_byte = |line: u32| {
            let index = (line - 1) as usize;
            self.line_starts[index] + self.lines[index].len()
        };
        for line in macro_start..tree_start {
            let start = line_start_byte(line);
            let end = line_end_byte(line);
            let prefix_end = if line == macro_start && node.start_byte() >= start {
                node.start_byte().min(end)
            } else {
                start
            };
            if self.source[start..prefix_end].trim().is_empty() {
                self.delimiter_lines[line as usize] = true;
            }
        }
        let open_idx = (tree_start - 1) as usize;
        let open_start = self.line_starts[open_idx];
        let open_end = open_start + self.lines[open_idx].len();
        let open_prefix_end = if node.start_byte() >= open_start && node.start_byte() <= open_end {
            node.start_byte()
        } else {
            token_tree.start_byte().min(open_end)
        };
        let after_open = token_tree.start_byte() + 1;
        if self.source[open_start..open_prefix_end].trim().is_empty()
            && let Some(span) = delimiter_tail_span(&self.source[after_open..])
        {
            mark_lines(
                &mut self.delimiter_lines,
                tree_start,
                tree_start.saturating_add(span.saturating_sub(1)),
            );
        }
        let close_idx = (tree_end - 1) as usize;
        let close_start = self.line_starts[close_idx];
        let close_end = close_start + self.lines[close_idx].len();
        let closing_brace = token_tree.end_byte().saturating_sub(1);
        if tree_end != tree_start && closing_brace >= close_start && closing_brace <= close_end {
            let after_close = token_tree.end_byte();
            if self.source[close_start..closing_brace].trim().is_empty()
                && let Some(span) = delimiter_tail_span(&self.source[after_close..])
            {
                mark_lines(
                    &mut self.delimiter_lines,
                    tree_end,
                    tree_end.saturating_add(span.saturating_sub(1)),
                );
            }
        }
        if macro_end > tree_end {
            for line in (tree_end + 1)..=macro_end {
                let start = self.line_starts[(line - 1) as usize];
                if let Some(span) = delimiter_tail_span(&self.source[start..]) {
                    mark_lines(
                        &mut self.delimiter_lines,
                        line,
                        line.saturating_add(span.saturating_sub(1)),
                    );
                }
            }
        }
    }

    fn macro_token_tree<'t>(node: Node<'t>) -> Option<Node<'t>> {
        let mut cursor = node.walk();
        node.named_children(&mut cursor)
            .find(|child| child.kind() == "token_tree")
    }

    /// Parses only the brace-delimited macro token body while retaining the
    /// outer file's absolute byte offsets and 1-based line coordinates.
    fn parse_included_macro_body(&self, token_tree: Node<'_>) -> Option<Tree> {
        let start = token_tree.start_position();
        let end = token_tree.end_position();
        let range = Range {
            start_byte: token_tree.start_byte() + 1,
            end_byte: token_tree.end_byte() - 1,
            start_point: Point {
                row: start.row,
                column: start.column + 1,
            },
            end_point: Point {
                row: end.row,
                column: end.column.saturating_sub(1),
            },
        };
        let mut parser = rust_parser();
        parser.set_included_ranges(&[range]).ok()?;
        parser.parse(self.source, None)
    }

    fn emit_macro_call_block(&mut self, node: Node<'_>) {
        let (_, node_end) = node_lines(node);
        let start_line = self.start_line_for(node, true);
        let code = self.lines_code(start_line, node_end);
        self.push_piece(PieceDraft::new(
            start_line, node_end, None, None, None, "block", code,
        ));
    }
}

fn delimiter_tail_span(tail: &str) -> Option<u32> {
    let bytes = tail.as_bytes();
    let mut index = 0usize;
    let mut newlines = 0u32;
    while index < bytes.len() {
        match bytes[index] {
            b' ' | b'\t' | b'\r' | b';' => index += 1,
            b'\n' => return Some(1 + newlines),
            b'/' if bytes.get(index + 1) == Some(&b'/') => return Some(1 + newlines),
            b'/' if bytes.get(index + 1) == Some(&b'*') => {
                let mut depth = 1usize;
                index += 2;
                while index < bytes.len() && depth > 0 {
                    if bytes[index] == b'/' && bytes.get(index + 1) == Some(&b'*') {
                        depth += 1;
                        index += 2;
                    } else if bytes[index] == b'*' && bytes.get(index + 1) == Some(&b'/') {
                        depth -= 1;
                        index += 2;
                    } else {
                        if bytes[index] == b'\n' {
                            newlines += 1;
                        }
                        index += 1;
                    }
                }
                if depth != 0 {
                    return None;
                }
            }
            _ => return None,
        }
    }
    Some(1 + newlines)
}
