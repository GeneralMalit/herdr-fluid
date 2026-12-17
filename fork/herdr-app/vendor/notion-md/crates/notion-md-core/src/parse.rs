//! Markdown -> document parser.
//!
//! Mirrors the JavaScript pipeline (markdown-it with `html:false, linkify:true,
//! breaks:true`, custom inline rules for `$math$`, `++underline++` and
//! `==highlight==`, task-list extraction, then ProseMirror schema parsing) on
//! top of comrak's CommonMark/GFM AST.

use std::sync::LazyLock;

use comrak::nodes::{AstNode, ListType, NodeValue, Sourcepos, TableAlignment};
use comrak::{parse_document, Arena, Options};
use regex::Regex;

use crate::math::clamp_latex;
use crate::model::{add_mark_to_set, normalize_marks, Align, Mark, Node, NodeKind};
use crate::sanitize::{safe_href, safe_src};

const PH_OPEN: char = '\u{E100}';
const PH_CLOSE: char = '\u{E101}';
const ESC_DOLLAR: char = '\u{E102}';
const ESC_PLUS: char = '\u{E103}';
const ESC_EQ: char = '\u{E104}';

#[derive(Clone, Debug)]
enum PhKind {
    Equation,
    Underline,
    Highlight,
}

#[derive(Clone, Debug)]
struct Placeholder {
    kind: PhKind,
    content: String,
    #[allow(dead_code)]
    original: String,
}

fn base36(mut n: usize) -> String {
    const DIGITS: &[u8] = b"0123456789abcdefghijklmnopqrstuvwxyz";
    if n == 0 {
        return "0".to_string();
    }
    let mut buf = Vec::new();
    while n > 0 {
        buf.push(DIGITS[n % 36]);
        n /= 36;
    }
    buf.reverse();
    String::from_utf8(buf).unwrap()
}

fn parse_base36(s: &str) -> Option<usize> {
    usize::from_str_radix(s, 36).ok()
}

fn parser_options() -> Options<'static> {
    let mut options = Options::default();
    options.extension.table = true;
    options.extension.strikethrough = true;
    options.extension.autolink = true;
    options.extension.tasklist = false;
    options
}

pub fn markdown_to_doc(markdown: &str) -> Node {
    let (processed, placeholders) = preprocess(markdown);
    let ctx = Ctx {
        placeholders,
        source: processed.clone(),
    };
    let arena = Arena::new();
    let root = parse_document(&arena, &processed, &parser_options());
    let blocks = convert_blocks(&ctx, root);
    let blocks = if blocks.is_empty() {
        vec![Node::empty_paragraph()]
    } else {
        blocks
    };
    let doc = Node::doc(blocks);
    if doc.content_size() == 0 {
        Node::doc(vec![Node::empty_paragraph()])
    } else {
        doc
    }
}

struct Ctx {
    placeholders: Vec<Placeholder>,
    source: String,
}

/// Preprocess source: skip fenced code blocks, protect backtick code spans,
/// and replace `$...$`, `++...++`, `==...==` with placeholder tokens so comrak
/// does not interpret characters inside them (notably `*`/`_` inside LaTeX).
fn preprocess(src: &str) -> (String, Vec<Placeholder>) {
    let mut out = String::with_capacity(src.len());
    let mut placeholders = Vec::new();
    let mut fence: Option<(char, usize)> = None;
    for line in src.split_inclusive('\n') {
        let trimmed = line.trim_end_matches('\n').trim_end_matches('\r');
        if let Some((ch, len)) = fence {
            out.push_str(line);
            if is_closing_fence(trimmed, ch, len) {
                fence = None;
            }
            continue;
        }
        if let Some((ch, len)) = opening_fence(trimmed) {
            fence = Some((ch, len));
            out.push_str(line);
            continue;
        }
        process_inline_line(line, &mut out, &mut placeholders);
    }
    (out, placeholders)
}

fn opening_fence(line: &str) -> Option<(char, usize)> {
    let trimmed = line.trim_start_matches(' ');
    if line.len() - trimmed.len() > 3 {
        return None;
    }
    let ch = trimmed.chars().next()?;
    if ch != '`' && ch != '~' {
        return None;
    }
    let len = trimmed.chars().take_while(|c| *c == ch).count();
    if len >= 3 {
        Some((ch, len))
    } else {
        None
    }
}

fn is_closing_fence(line: &str, ch: char, min_len: usize) -> bool {
    let trimmed = line.trim_start_matches(' ');
    if line.len() - trimmed.len() > 3 {
        return false;
    }
    let len = trimmed.chars().take_while(|c| *c == ch).count();
    if len < min_len {
        return false;
    }
    trimmed[len..].trim().is_empty()
}

fn process_inline_line(line: &str, out: &mut String, placeholders: &mut Vec<Placeholder>) {
    let mut i = 0usize;
    while i < line.len() {
        let rest = &line[i..];
        let ch = rest.chars().next().unwrap();
        let clen = ch.len_utf8();
        if ch == '\\' {
            if let Some(next) = rest[clen..].chars().next() {
                let nlen = next.len_utf8();
                match next {
                    '$' => {
                        out.push(ESC_DOLLAR);
                        i += clen + nlen;
                        continue;
                    }
                    '+' => {
                        out.push(ESC_PLUS);
                        i += clen + nlen;
                        continue;
                    }
                    '=' => {
                        out.push(ESC_EQ);
                        i += clen + nlen;
                        continue;
                    }
                    '\n' | '\r' => {
                        out.push('\\');
                        i += clen;
                        continue;
                    }
                    _ => {
                        out.push_str(&line[i..i + clen + nlen]);
                        i += clen + nlen;
                        continue;
                    }
                }
            }
            out.push('\\');
            i += clen;
            continue;
        }
        if ch == '`' {
            let run = rest.chars().take_while(|c| *c == '`').count();
            let run_bytes: usize = run;
            let mut j = i + run_bytes;
            let mut found: Option<usize> = None;
            while j < line.len() {
                if let Some(rel) = line[j..].find('`') {
                    let start = j + rel;
                    let m = line[start..].chars().take_while(|c| *c == '`').count();
                    if m == run {
                        found = Some(start + m);
                        break;
                    }
                    j = start + m;
                } else {
                    break;
                }
            }
            if let Some(end) = found {
                out.push_str(&line[i..end]);
                i = end;
            } else {
                out.push_str(&line[i..i + run_bytes]);
                i += run_bytes;
            }
            continue;
        }
        let marker = if ch == '$' {
            Some("$")
        } else if rest.starts_with("++") {
            Some("++")
        } else if rest.starts_with("==") {
            Some("==")
        } else {
            None
        };
        if let Some(marker) = marker {
            let after = i + marker.len();
            if let Some(rel) = line[after..].find(marker) {
                let close = after + rel;
                let content = &line[after..close];
                let valid = !content.is_empty()
                    && !content.chars().next().unwrap().is_whitespace()
                    && !content.chars().last().unwrap().is_whitespace();
                if valid {
                    let idx = placeholders.len();
                    let kind = match marker {
                        "$" => PhKind::Equation,
                        "++" => PhKind::Underline,
                        _ => PhKind::Highlight,
                    };
                    placeholders.push(Placeholder {
                        kind,
                        content: content.to_string(),
                        original: line[i..close + marker.len()].to_string(),
                    });
                    out.push(PH_OPEN);
                    out.push_str(&base36(idx));
                    out.push(PH_CLOSE);
                    i = close + marker.len();
                    continue;
                }
            }
            out.push_str(marker);
            i = after;
            continue;
        }
        out.push(ch);
        i += clen;
    }
}

fn convert_blocks<'a>(ctx: &Ctx, parent: &'a AstNode<'a>) -> Vec<Node> {
    let mut out = Vec::new();
    for child in parent.children() {
        convert_block(ctx, child, &mut out);
    }
    out
}

fn convert_block<'a>(ctx: &Ctx, node: &'a AstNode<'a>, out: &mut Vec<Node>) {
    let data = node.data();
    let value = &data.value;
    match value {
        NodeValue::Document => {
            drop(data);
            *out = convert_blocks(ctx, node);
        }
        NodeValue::Paragraph => {
            drop(data);
            let inline = convert_inline_children(ctx, node, Vec::new());
            out.push(Node::paragraph(inline));
        }
        NodeValue::Heading(heading) => {
            let level = heading.level;
            drop(data);
            let inline = convert_inline_children(ctx, node, Vec::new());
            out.push(Node::heading(level, inline));
        }
        NodeValue::BlockQuote => {
            drop(data);
            let blocks = convert_blocks(ctx, node);
            out.push(Node::blockquote(blocks));
        }
        NodeValue::List(list) => {
            let list_type = list.list_type;
            let start = list.start as i64;
            drop(data);
            let items = convert_list_items(ctx, node);
            if list_type == ListType::Ordered {
                out.push(Node::ordered_list(if start > 0 { start } else { 1 }, items));
            } else {
                out.push(Node::bullet_list(items));
            }
        }
        NodeValue::CodeBlock(cb) => {
            let language = language_from_info(&cb.info);
            let mut literal = cb.literal.clone();
            if literal.ends_with('\n') {
                literal.pop();
            }
            drop(data);
            let literal = restore_only(&literal);
            let content = if literal.is_empty() {
                Vec::new()
            } else {
                vec![Node::text(literal, vec![Mark::Code])]
            };
            out.push(Node::code_block(language, content));
        }
        NodeValue::HtmlBlock(block) => {
            let literal = block.literal.clone();
            drop(data);
            push_html_text_paragraphs(ctx, &literal, out);
        }
        NodeValue::ThematicBreak(_) => {
            drop(data);
            out.push(Node::hr());
        }
        NodeValue::Table(table) => {
            let alignments = table.alignments.clone();
            drop(data);
            let mut rows = Vec::new();
            for row_node in node.children() {
                let row_data = row_node.data();
                let is_header = match &row_data.value {
                    NodeValue::TableRow(row) => row.header,
                    _ => false,
                };
                drop(row_data);
                let mut cells = Vec::new();
                for (col, cell_node) in row_node.children().enumerate() {
                    let align = alignments.get(col).and_then(table_align);
                    let inline = convert_inline_children(ctx, cell_node, Vec::new());
                    let paragraph = Node::paragraph(inline);
                    if is_header {
                        cells.push(Node::table_header(align, vec![paragraph]));
                    } else {
                        cells.push(Node::table_cell(align, vec![paragraph]));
                    }
                }
                while cells.len() < alignments.len() {
                    let align = alignments.get(cells.len()).and_then(table_align);
                    let paragraph = Node::empty_paragraph();
                    if is_header {
                        cells.push(Node::table_header(align, vec![paragraph]));
                    } else {
                        cells.push(Node::table_cell(align, vec![paragraph]));
                    }
                }
                rows.push(Node::table_row(cells));
            }
            out.push(Node::table(rows));
        }
        NodeValue::TableCell => {
            drop(data);
            // A bare cell outside a table: treat as paragraph.
            let inline = convert_inline_children(ctx, node, Vec::new());
            out.push(Node::paragraph(inline));
        }
        NodeValue::Item(_) | NodeValue::TaskItem(_) => {
            drop(data);
            let item = convert_item(ctx, node);
            // A stray item outside a list: wrap in a bullet list.
            out.push(Node::bullet_list(vec![item]));
        }
        NodeValue::FrontMatter(_) => {
            drop(data);
        }
        _ => {
            // Unknown block: flatten child blocks if any, otherwise ignore.
            drop(data);
            if node.children().next().is_some() {
                let blocks = convert_blocks(ctx, node);
                push_all(out, blocks);
            }
        }
    }
}

fn table_align(value: &TableAlignment) -> Option<Align> {
    match value {
        TableAlignment::Left => Some(Align::Left),
        TableAlignment::Center => Some(Align::Center),
        TableAlignment::Right => Some(Align::Right),
        _ => None,
    }
}

fn convert_list_items<'a>(ctx: &Ctx, list_node: &'a AstNode<'a>) -> Vec<Node> {
    let mut items = Vec::new();
    for item_node in list_node.children() {
        let data = item_node.data();
        let is_item = matches!(data.value, NodeValue::Item(_) | NodeValue::TaskItem(_));
        drop(data);
        if is_item {
            items.push(convert_item(ctx, item_node));
        }
    }
    items
}

fn convert_item<'a>(ctx: &Ctx, item_node: &'a AstNode<'a>) -> Node {
    let mut blocks = convert_blocks(ctx, item_node);
    if blocks.is_empty() || !matches!(blocks.first().map(|n| n.kind), Some(NodeKind::Paragraph)) {
        blocks.insert(0, Node::empty_paragraph());
    }
    // Task-list marker extraction on the first text node of the first paragraph.
    let mut checked: Option<bool> = None;
    if let Some(first) = blocks.first_mut() {
        if let Some(first_child) = first.content.first_mut() {
            if first_child.is_text() && first_child.marks.is_empty() {
                if let Some((prefix, check, rest)) = match_task_marker(&first_child.text) {
                    checked = Some(check);
                    let new_text = format!("{prefix}{rest}");
                    first_child.text = new_text;
                }
            }
        }
        first.merge_adjacent_text();
    }
    Node::list_item(checked, blocks)
}

/// Mirrors TASK_MARKER = /^((?:\uE000[0-9a-z]+\uE001)?)\[([ xX])\](?:[ \t]+|$)/
fn match_task_marker(text: &str) -> Option<(String, bool, String)> {
    let mut byte = 0usize;
    let mut prefix = String::new();
    // Optional sentinel prefix.
    if text[byte..].starts_with('\u{E000}') {
        if let Some(close) = text[byte..].find('\u{E001}') {
            let inner = &text[byte + '\u{E000}'.len_utf8()..byte + close];
            if !inner.is_empty()
                && inner
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
            {
                prefix = text[byte..byte + close + '\u{E001}'.len_utf8()].to_string();
                byte += prefix.len();
            }
        }
    }
    let rest = &text[byte..];
    let mut chars = rest.chars();
    if chars.next()? != '[' {
        return None;
    }
    let mark = chars.next()?;
    if mark != ' ' && mark != 'x' && mark != 'X' {
        return None;
    }
    if chars.next()? != ']' {
        return None;
    }
    let after_bracket = byte + 3;
    let tail = &text[after_bracket..];
    let consumed = if tail.is_empty() {
        0
    } else if tail.starts_with(' ') || tail.starts_with('\t') {
        tail.bytes()
            .take_while(|b| *b == b' ' || *b == b'\t')
            .count()
    } else {
        return None;
    };
    let rest_after = text[after_bracket + consumed..].to_string();
    let checked = mark != ' ';
    Some((prefix, checked, rest_after))
}

static LANGUAGE_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[a-z0-9+#._-]{1,32}$").unwrap());

fn language_from_info(info: &str) -> Option<String> {
    let word = info.trim().split_whitespace().next().unwrap_or("");
    if !word.is_empty() && LANGUAGE_RE.is_match(word) {
        Some(word.to_string())
    } else {
        None
    }
}

fn restore_only(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            ESC_DOLLAR => out.push('$'),
            ESC_PLUS => out.push('+'),
            ESC_EQ => out.push('='),
            _ => out.push(ch),
        }
    }
    out
}

fn push_html_text_paragraphs(ctx: &Ctx, literal: &str, out: &mut Vec<Node>) {
    let mut literal = literal.to_string();
    if literal.ends_with('\n') {
        literal.pop();
        if literal.ends_with('\r') {
            literal.pop();
        }
    }
    if literal.is_empty() {
        return;
    }
    let mut inline: Vec<Node> = Vec::new();
    let mut first_line = true;
    for raw_line in literal.split('\n') {
        let line = raw_line.trim_end_matches('\r');
        if line.trim().is_empty() {
            if !inline.is_empty() {
                out.push(Node::paragraph(std::mem::take(&mut inline)));
                first_line = true;
            }
            continue;
        }
        if !first_line {
            push_inline(&mut inline, Node::hard_break(Vec::new()));
        }
        first_line = false;
        append_text_with_placeholders(ctx, &mut inline, line, &[]);
    }
    if !inline.is_empty() {
        out.push(Node::paragraph(inline));
    }
}

fn convert_inline_children<'a>(ctx: &Ctx, node: &'a AstNode<'a>, marks: Vec<Mark>) -> Vec<Node> {
    let mut out: Vec<Node> = Vec::new();
    for child in node.children() {
        convert_inline(ctx, child, &marks, &mut out);
    }
    out
}

fn push_all(out: &mut Vec<Node>, nodes: Vec<Node>) {
    for node in nodes {
        push_inline(out, node);
    }
}

fn push_inline(out: &mut Vec<Node>, node: Node) {
    if node.is_text() {
        if node.text.is_empty() {
            return;
        }
        if let Some(last) = out.last_mut() {
            if last.is_text() && last.marks == node.marks {
                last.text.push_str(&node.text);
                return;
            }
        }
    }
    out.push(node);
}

fn with_mark(marks: &[Mark], mark: Mark) -> Vec<Mark> {
    let mut next = marks.to_vec();
    add_mark_to_set(&mut next, mark);
    normalize_marks(next)
}

fn converted_marked(mut nodes: Vec<Node>, outer: &[Mark], extra: Option<&Mark>) -> Vec<Node> {
    for node in nodes.iter_mut() {
        if !node.is_inline() {
            continue;
        }
        let mut marks = node.marks.clone();
        for m in outer {
            add_mark_to_set(&mut marks, m.clone());
        }
        if let Some(m) = extra {
            add_mark_to_set(&mut marks, m.clone());
        }
        node.marks = normalize_marks(marks);
    }
    let mut merged: Vec<Node> = Vec::with_capacity(nodes.len());
    for node in nodes {
        push_inline(&mut merged, node);
    }
    merged
}

fn convert_inline<'a>(ctx: &Ctx, node: &'a AstNode<'a>, marks: &[Mark], out: &mut Vec<Node>) {
    let data = node.data();
    match &data.value {
        NodeValue::Text(text) => {
            let text = text.to_string();
            drop(data);
            append_text_with_placeholders(ctx, out, &text, marks);
        }
        NodeValue::SoftBreak | NodeValue::LineBreak => {
            drop(data);
            push_inline(out, Node::hard_break(marks.to_vec()));
        }
        NodeValue::Code(code) => {
            let literal = code.literal.clone();
            drop(data);
            if !literal.is_empty() {
                let m = with_mark(marks, Mark::Code);
                push_inline(out, Node::text(literal, m));
            }
        }
        NodeValue::HtmlInline(html) => {
            let html = html.clone();
            drop(data);
            append_text_with_placeholders(ctx, out, &html, marks);
        }
        NodeValue::Emph(_) => {
            drop(data);
            let inner = convert_inline_children(ctx, node, marks.to_vec());
            push_all(out, converted_marked(inner, marks, Some(&Mark::Em)));
        }
        NodeValue::Strong(_) => {
            drop(data);
            let inner = convert_inline_children(ctx, node, marks.to_vec());
            push_all(out, converted_marked(inner, marks, Some(&Mark::Strong)));
        }
        NodeValue::Strikethrough(_) => {
            drop(data);
            let inner = convert_inline_children(ctx, node, marks.to_vec());
            push_all(out, converted_marked(inner, marks, Some(&Mark::Strike)));
        }
        NodeValue::Highlight => {
            drop(data);
            let inner = convert_inline_children(ctx, node, marks.to_vec());
            push_all(
                out,
                converted_marked(inner, marks, Some(&Mark::Highlight { color: None })),
            );
        }
        NodeValue::Link(link) => {
            let url = link.url.clone();
            let title = link.title.clone();
            let srcpos = data.sourcepos;
            drop(data);
            if !markdown_it_link_valid(&url) {
                // markdown-it rejects unsafe protocols before creating a link
                // token, so the original bracket syntax stays literal text.
                push_inline(out, Node::text("[", marks.to_vec()));
                let inner = convert_inline_children(ctx, node, marks.to_vec());
                push_all(out, inner);
                push_inline(
                    out,
                    Node::text(
                        format!("]({}{})", url, title_literal(&title)),
                        marks.to_vec(),
                    ),
                );
                return;
            }
            let raw = source_span(&ctx.source, srcpos).unwrap_or("");
            let is_bare_autolink = !raw.starts_with('[') && !raw.starts_with('<');
            if is_bare_autolink && previous_is_private_use(&ctx.source, srcpos) {
                let inner = convert_inline_children(ctx, node, marks.to_vec());
                push_all(out, inner);
                return;
            }
            let link_mark = safe_href(&url).map(|href| Mark::Link {
                href: Some(href),
                title: if title.is_empty() {
                    None
                } else {
                    Some(title.clone())
                },
            });
            let mut next_marks = marks.to_vec();
            if let Some(m) = &link_mark {
                add_mark_to_set(&mut next_marks, m.clone());
            }
            let inner = convert_inline_children(ctx, node, next_marks);
            push_all(out, inner);
        }
        NodeValue::Image(link) => {
            let url = link.url.clone();
            let title = link.title.clone();
            drop(data);
            if !markdown_it_link_valid(&url) {
                let literal = format!("![{}]({}{})", alt_text(node), url, title_literal(&title));
                push_inline(out, Node::text(literal, marks.to_vec()));
                return;
            }
            let src = match safe_src(&url) {
                Some(s) => s,
                None => return,
            };
            let alt = alt_text(node);
            let node_marks = normalize_marks(marks.to_vec());
            push_inline(
                out,
                Node::image(
                    src,
                    alt,
                    if title.is_empty() { None } else { Some(title) },
                    node_marks,
                ),
            );
        }
        _ => {
            drop(data);
            // Unknown inline wrappers: recursively convert children.
            if node.children().next().is_some() {
                let inner = convert_inline_children(ctx, node, marks.to_vec());
                push_all(out, inner);
            }
        }
    }
}

fn markdown_it_link_valid(url: &str) -> bool {
    let lower = url.trim().to_ascii_lowercase();
    if lower.starts_with("vbscript:")
        || lower.starts_with("javascript:")
        || lower.starts_with("file:")
    {
        return false;
    }
    if lower.starts_with("data:") {
        return [
            "data:image/gif;",
            "data:image/png;",
            "data:image/jpeg;",
            "data:image/webp;",
        ]
        .iter()
        .any(|prefix| lower.starts_with(prefix));
    }
    true
}

fn title_literal(title: &str) -> String {
    if title.is_empty() {
        String::new()
    } else {
        format!(" \"{}\"", title)
    }
}

fn source_offset(source: &str, line_col: comrak::nodes::LineColumn) -> Option<usize> {
    let line = line_col.line;
    let column = line_col.column;
    let mut offset = 0usize;
    for (i, text_line) in source.split_inclusive('\n').enumerate() {
        if i + 1 == line {
            let trimmed = text_line.trim_end_matches(['\n', '\r']);
            let col = column.saturating_sub(1).min(trimmed.len());
            return Some(offset + col);
        }
        offset += text_line.len();
    }
    None
}

fn source_span<'a>(source: &'a str, pos: Sourcepos) -> Option<&'a str> {
    let start = source_offset(source, pos.start)?;
    let end = source_offset(source, pos.end)
        .map(|e| e + 1)
        .unwrap_or(source.len());
    if end <= start || end > source.len() {
        return None;
    }
    source.get(start..end)
}

fn previous_is_private_use(source: &str, pos: Sourcepos) -> bool {
    let Some(start) = source_offset(source, pos.start) else {
        return false;
    };
    if start == 0 {
        return false;
    }
    let prev = source[..start].chars().next_back();
    match prev {
        Some(ch) => {
            let code = ch as u32;
            (0xE000..=0xF8FF).contains(&code) || code >= 0xF0000
        }
        None => false,
    }
}

fn alt_text<'a>(node: &'a AstNode<'a>) -> String {
    let mut out = String::new();
    for child in node.children() {
        let data = child.data();
        match &data.value {
            NodeValue::Text(t) => out.push_str(t),
            NodeValue::Code(c) => out.push_str(&c.literal),
            NodeValue::SoftBreak | NodeValue::LineBreak => out.push(' '),
            _ => {
                drop(data);
                out.push_str(&alt_text(child));
                continue;
            }
        }
    }
    out
}

fn append_text_with_placeholders(ctx: &Ctx, out: &mut Vec<Node>, text: &str, marks: &[Mark]) {
    let mut plain = String::new();
    let chars: Vec<char> = text.chars().collect();
    let mut i = 0usize;
    let flush = |plain: &mut String, out: &mut Vec<Node>| {
        if !plain.is_empty() {
            push_inline(out, Node::text(std::mem::take(plain), marks.to_vec()));
        }
    };
    while i < chars.len() {
        let ch = chars[i];
        match ch {
            ESC_DOLLAR => {
                plain.push('$');
                i += 1;
            }
            ESC_PLUS => {
                plain.push('+');
                i += 1;
            }
            ESC_EQ => {
                plain.push('=');
                i += 1;
            }
            PH_OPEN => {
                let mut j = i + 1;
                let mut digits = String::new();
                while j < chars.len() && chars[j] != PH_CLOSE {
                    digits.push(chars[j]);
                    j += 1;
                }
                if j < chars.len() && chars[j] == PH_CLOSE {
                    if let Some(idx) = parse_base36(&digits) {
                        if let Some(ph) = ctx.placeholders.get(idx) {
                            flush(&mut plain, out);
                            expand_placeholder(ctx, ph, marks, out);
                            i = j + 1;
                            continue;
                        }
                    }
                }
                plain.push(ch);
                i += 1;
            }
            _ => {
                plain.push(ch);
                i += 1;
            }
        }
    }
    flush(&mut plain, out);
}

fn expand_placeholder(ctx: &Ctx, ph: &Placeholder, marks: &[Mark], out: &mut Vec<Node>) {
    let _ = ctx;
    match ph.kind {
        PhKind::Equation => {
            let latex = clamp_latex(&ph.content);
            push_inline(out, Node::equation(latex, marks.to_vec()));
        }
        PhKind::Underline => {
            let inner = parse_inline_fragment(&ph.content);
            let marked = converted_marked(inner, marks, Some(&Mark::Underline));
            for node in marked {
                push_inline(out, node);
            }
        }
        PhKind::Highlight => {
            let inner = parse_inline_fragment(&ph.content);
            let highlight = Mark::Highlight {
                color: Some("#fff3a3".to_string()),
            };
            let marked = converted_marked(inner, marks, Some(&highlight));
            for node in marked {
                push_inline(out, node);
            }
        }
    }
}

/// Parse inline markdown (used for the inside of `==...==` / `++...++`).
fn parse_inline_fragment(content: &str) -> Vec<Node> {
    let (processed, placeholders) = preprocess(content);
    let ctx = Ctx {
        placeholders,
        source: processed.clone(),
    };
    let arena = Arena::new();
    let root = parse_document(&arena, &processed, &parser_options());
    let mut out: Vec<Node> = Vec::new();
    let mut first_block = true;
    for child in root.children() {
        let data = child.data();
        let value = &data.value;
        if matches!(value, NodeValue::Paragraph) {
            drop(data);
            if !first_block {
                push_inline(&mut out, Node::hard_break(Vec::new()));
            }
            first_block = false;
            let inner = convert_inline_children(&ctx, child, Vec::new());
            push_all(&mut out, inner);
        } else {
            // Inline content should not be parsed as blocks; recover its inline
            // content where possible, otherwise flatten its text literally.
            drop(data);
            let blocks = convert_blocks(&ctx, child);
            if !first_block {
                push_inline(&mut out, Node::hard_break(Vec::new()));
            }
            first_block = false;
            for block in blocks {
                for inline in flatten_block_to_inline(&block) {
                    push_inline(&mut out, inline);
                }
            }
        }
    }
    out
}

fn flatten_block_to_inline(block: &Node) -> Vec<Node> {
    match block.kind {
        NodeKind::Paragraph | NodeKind::Heading => block.content.clone(),
        NodeKind::CodeBlock => {
            let text = block.text_content();
            if text.is_empty() {
                Vec::new()
            } else {
                vec![Node::text(text, vec![Mark::Code])]
            }
        }
        NodeKind::Hr => vec![Node::text("---", Vec::new())],
        NodeKind::Table => block
            .content
            .iter()
            .flat_map(|row| row.content.iter())
            .flat_map(flatten_block_to_inline)
            .collect(),
        _ => block
            .content
            .iter()
            .flat_map(flatten_block_to_inline)
            .collect(),
    }
}
