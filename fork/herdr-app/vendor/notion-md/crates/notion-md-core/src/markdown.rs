//! Document -> Markdown serializer, ported from `src/core.mjs`.

use crate::model::{mark_signature, Node, NodeKind, RowKind};
use crate::sanitize::{
    code_fence, escape_destination, escape_markdown_text, inline_code, safe_href, safe_src,
};

pub fn markdown_from_doc(doc: &Node) -> String {
    let mut markdown = String::new();
    for node in &doc.content {
        markdown.push_str(&block_markdown(node));
    }
    let markdown = strip_trailing_spaces_per_line(&markdown);
    let markdown = collapse_blank_lines(&markdown);
    format!("{}\n", markdown.trim_end())
}

fn strip_trailing_spaces_per_line(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for (i, line) in text.split('\n').enumerate() {
        if i > 0 {
            out.push('\n');
        }
        out.push_str(line.trim_end_matches(|c| c == ' ' || c == '\t'));
    }
    out
}

fn collapse_blank_lines(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut newline_run = 0usize;
    for ch in text.chars() {
        if ch == '\n' {
            newline_run += 1;
            if newline_run <= 2 {
                out.push('\n');
            }
        } else {
            newline_run = 0;
            out.push(ch);
        }
    }
    out
}

pub fn has_visible_content(node: &Node) -> bool {
    let mut visible = false;
    crate::pos::descendants(node, &mut |child, _| {
        if visible {
            return false;
        }
        if child.kind == NodeKind::Equation || child.kind == NodeKind::Image {
            visible = true;
        }
        if child.is_text() && !child.is_marked_removed() && !child.text.trim().is_empty() {
            visible = true;
        }
        true
    });
    visible
}

pub fn unredacted_text(node: &Node) -> String {
    let mut text = String::new();
    for child in &node.content {
        if child.is_text() && !child.is_marked_removed() {
            text.push_str(&child.text);
        }
    }
    text
}

fn indent_lines(text: &str, spaces: usize) -> String {
    let pad = " ".repeat(spaces);
    text.split('\n')
        .map(|line| {
            if line.is_empty() {
                String::new()
            } else {
                format!("{pad}{line}")
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn table_markdown(table: &Node) -> String {
    let rows = &table.content;
    if rows.is_empty() {
        return String::new();
    }
    let width = rows.iter().map(|row| row.content.len()).max().unwrap_or(0);
    let cell_text = |cell: &Node| -> String {
        let inline = cell
            .first_child()
            .map(|p| inline_markdown(&p.content))
            .unwrap_or_default();
        let mut flattened = String::with_capacity(inline.len());
        let mut chars = inline.chars().peekable();
        while let Some(ch) = chars.next() {
            if ch == '\\' && chars.peek() == Some(&'\n') {
                chars.next();
                flattened.push(' ');
            } else if ch == '\n' {
                flattened.push(' ');
            } else {
                flattened.push(ch);
            }
        }
        let mut escaped = String::with_capacity(flattened.len());
        for ch in flattened.chars() {
            if ch == '|' && !escaped.ends_with('\\') {
                escaped.push('\\');
            }
            escaped.push(ch);
        }
        escaped
    };
    let line = |row: &Node| -> String {
        let mut cells: Vec<String> = row.content.iter().map(cell_text).collect();
        while cells.len() < width {
            cells.push(String::new());
        }
        format!("| {} |", cells.join(" | "))
    };
    let mut align: Vec<&str> = rows[0]
        .content
        .iter()
        .map(|cell| match cell.align {
            Some(crate::model::Align::Left) => ":---",
            Some(crate::model::Align::Center) => ":---:",
            Some(crate::model::Align::Right) => "---:",
            None => "---",
        })
        .collect();
    while align.len() < width {
        align.push("---");
    }
    let mut lines = vec![line(&rows[0]), format!("| {} |", align.join(" | "))];
    for row in rows.iter().skip(1) {
        lines.push(line(row));
    }
    format!("{}\n\n", lines.join("\n"))
}

pub fn inline_markdown(content: &[Node]) -> String {
    let nodes = content;
    let mut out: Vec<String> = Vec::new();
    let mut i = 0usize;
    while i < nodes.len() {
        let node = &nodes[i];
        if node.is_marked_removed() {
            i += 1;
            continue;
        }
        if node.kind == NodeKind::HardBreak {
            out.push("\\\n".to_string());
            i += 1;
            continue;
        }
        if node.kind == NodeKind::Equation {
            out.push(format!("${}$", node.latex.replace('$', "\\$")));
            i += 1;
            continue;
        }
        if node.kind == NodeKind::Image {
            if let Some(src) = safe_src(&node.src) {
                let alt = node
                    .alt
                    .chars()
                    .flat_map(|ch| {
                        if matches!(ch, '\\' | '[' | ']') {
                            vec!['\\', ch]
                        } else {
                            vec![ch]
                        }
                    })
                    .collect::<String>();
                let title = if let Some(title) = node.title.as_ref().filter(|t| !t.is_empty()) {
                    let escaped = title
                        .chars()
                        .flat_map(|ch| {
                            if ch == '"' || ch == '\\' {
                                vec!['\\', ch]
                            } else {
                                vec![ch]
                            }
                        })
                        .collect::<String>();
                    format!(" \"{escaped}\"")
                } else {
                    String::new()
                };
                out.push(format!("![{}]({}{})", alt, escape_destination(&src), title));
            }
            i += 1;
            continue;
        }
        let signature = mark_signature(&node.marks);
        let mut j = i + 1;
        while j < nodes.len()
            && nodes[j].is_text()
            && node.is_text()
            && !nodes[j].is_marked_removed()
            && nodes[j].kind != NodeKind::Equation
            && mark_signature(&nodes[j].marks) == signature
        {
            j += 1;
        }
        let mut text = String::new();
        for part in &nodes[i..j] {
            if part.is_text() {
                text.push_str(&part.text);
            }
        }
        if text.is_empty() {
            i = j;
            continue;
        }
        let visible = node.visible_marks();
        let has = |kind: crate::model::MarkKind| visible.iter().any(|m| m.kind() == kind);
        if has(crate::model::MarkKind::Code) {
            text = inline_code(&text);
        } else {
            text = escape_markdown_text(&text);
            if has(crate::model::MarkKind::Strike) {
                text = format!("~~{text}~~");
            }
            if has(crate::model::MarkKind::Underline) {
                text = format!("++{text}++");
            }
            if has(crate::model::MarkKind::Em) {
                text = format!("*{text}*");
            }
            if has(crate::model::MarkKind::Strong) {
                text = format!("**{text}**");
            }
            if has(crate::model::MarkKind::Highlight) {
                text = format!("=={text}==");
            }
        }
        if let Some(link) = visible
            .iter()
            .find(|m| m.kind() == crate::model::MarkKind::Link)
        {
            if let crate::model::Mark::Link { href, .. } = link {
                if let Some(href) = safe_href(href.as_deref().unwrap_or("")) {
                    text = format!("[{}]({})", text, escape_destination(&href));
                }
            }
        }
        out.push(text);
        i = j;
    }
    out.join("")
}

pub fn block_markdown(node: &Node) -> String {
    match node.kind {
        NodeKind::Paragraph => {
            let text = inline_markdown(&node.content);
            if text.is_empty() && node.row_kind == RowKind::Removed {
                String::new()
            } else if text.is_empty() {
                "\n\n".to_string()
            } else {
                format!("{text}\n\n")
            }
        }
        NodeKind::Heading => {
            let text = inline_markdown(&node.content);
            if text.is_empty() {
                return String::new();
            }
            let level = node.level.clamp(1, 6) as usize;
            format!("{} {}\n\n", "#".repeat(level), text)
        }
        NodeKind::Blockquote => {
            if node.row_kind == RowKind::Removed && !has_visible_content(node) {
                return String::new();
            }
            let inner = node
                .content
                .iter()
                .map(|child| block_markdown(child).trim_end().to_string())
                .filter(|s| !s.is_empty())
                .collect::<Vec<_>>()
                .join("\n\n");
            if inner.is_empty() {
                return String::new();
            }
            let quoted = inner
                .split('\n')
                .map(|line| format!("> {line}"))
                .collect::<Vec<_>>()
                .join("\n");
            format!("{quoted}\n\n")
        }
        NodeKind::BulletList | NodeKind::OrderedList => {
            if node.row_kind == RowKind::Removed && !has_visible_content(node) {
                return String::new();
            }
            let mut lines: Vec<String> = Vec::new();
            let mut index = if node.order != 0 { node.order } else { 1 };
            for item in &node.content {
                if !has_visible_content(item) {
                    continue;
                }
                let marker = if node.kind == NodeKind::BulletList {
                    "-".to_string()
                } else {
                    let m = format!("{index}.");
                    index += 1;
                    m
                };
                let task = match item.checked {
                    Some(true) => "[x] ",
                    Some(false) => "[ ] ",
                    None => "",
                };
                let mut children = item.content.iter();
                let first = children.next();
                let first_text = first
                    .map(|f| inline_markdown(&f.content))
                    .unwrap_or_default();
                lines.push(format!("{marker} {task}{first_text}"));
                for child in children {
                    if child.kind != NodeKind::BulletList && child.kind != NodeKind::OrderedList {
                        lines.push(String::new());
                    }
                    lines.push(indent_lines(block_markdown(child).trim_end(), 2));
                }
            }
            if lines.is_empty() {
                String::new()
            } else {
                format!("{}\n\n", lines.join("\n"))
            }
        }
        NodeKind::CodeBlock => {
            let text = unredacted_text(node);
            if text.is_empty() && node.row_kind == RowKind::Removed {
                return String::new();
            }
            let language = node
                .language
                .as_deref()
                .filter(|lang| is_valid_language(lang))
                .unwrap_or("");
            let fence = code_fence(&text, 3);
            format!("{fence}{language}\n{text}\n{fence}\n\n")
        }
        NodeKind::Hr => {
            if node.row_kind == RowKind::Removed {
                String::new()
            } else {
                "---\n\n".to_string()
            }
        }
        NodeKind::Table => table_markdown(node),
        _ => node
            .content
            .iter()
            .map(block_markdown)
            .collect::<Vec<_>>()
            .join(""),
    }
}

pub fn is_valid_language(language: &str) -> bool {
    !language.is_empty()
        && language.len() <= 32
        && language
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '#' | '.' | '_' | '-'))
}
