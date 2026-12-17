//! Sanitized HTML renderer, ported from `htmlFromDoc` in `src/core.mjs`.

use crate::markdown::{is_valid_language, unredacted_text};
use crate::math::render_equation_html;
use crate::model::{mark_signature, Align, Mark, MarkKind, Node, NodeKind, RowKind};
use crate::parse::markdown_to_doc;
use crate::sanitize::{escape_html, safe_color, safe_href, safe_src};

pub fn render_markdown(markdown: &str) -> String {
    html_from_doc(&markdown_to_doc(markdown))
}

pub fn html_from_doc(doc: &Node) -> String {
    let mut out = String::new();
    for node in &doc.content {
        out.push_str(&block_html(node));
    }
    out
}

pub fn inline_html(content: &[Node]) -> String {
    let nodes = content;
    let mut out: Vec<String> = Vec::new();
    let mut i = 0usize;
    while i < nodes.len() {
        let node = &nodes[i];
        if node.is_marked_removed() {
            i += 1;
            continue;
        }
        if node.kind == NodeKind::Equation {
            let latex = node.latex.clone();
            let fallback_source = if latex.is_empty() {
                "\\;".to_string()
            } else {
                latex.clone()
            };
            out.push(format!(
                "<span class=\"equation nm-equation\" data-equation=\"{}\">{}</span>",
                escape_html(&latex),
                {
                    let mut inner = render_equation_html(&latex);
                    inner.push_str(&format!(
                        "<code class=\"katex-fallback\">{}</code>",
                        escape_html(&fallback_source)
                    ));
                    inner
                }
            ));
            i += 1;
            continue;
        }
        if node.kind == NodeKind::HardBreak {
            out.push("<br>".to_string());
            i += 1;
            continue;
        }
        if node.kind == NodeKind::Image {
            if let Some(src) = safe_src(&node.src) {
                let title = node
                    .title
                    .as_ref()
                    .filter(|t| !t.is_empty())
                    .map(|t| format!(" title=\"{}\"", escape_html(t)))
                    .unwrap_or_default();
                out.push(format!(
                    "<img src=\"{}\" alt=\"{}\"{}>",
                    escape_html(&src),
                    escape_html(&node.alt),
                    title
                ));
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
                text.push_str(&escape_html(&part.text));
            }
        }
        if text.is_empty() {
            i = j;
            continue;
        }
        let visible = node.visible_marks();
        let has = |kind: MarkKind| visible.iter().any(|m| m.kind() == kind);
        if has(MarkKind::Code) {
            text = format!("<code>{text}</code>");
        }
        if has(MarkKind::Strike) {
            text = format!("<s>{text}</s>");
        }
        if has(MarkKind::Underline) {
            text = format!("<u>{text}</u>");
        }
        if has(MarkKind::Em) {
            text = format!("<em>{text}</em>");
        }
        if has(MarkKind::Strong) {
            text = format!("<strong>{text}</strong>");
        }
        if let Some(Mark::Color { color }) = visible
            .iter()
            .find(|m| m.kind() == MarkKind::Color)
            .copied()
        {
            if let Some(color) = safe_color(color.as_deref().unwrap_or("")) {
                text = format!(
                    "<span style=\"color: {}\">{text}</span>",
                    escape_html(&color)
                );
            }
        }
        if has(MarkKind::Highlight) {
            let color = visible
                .iter()
                .find_map(|m| match m {
                    Mark::Highlight { color } => Some(safe_color(color.as_deref().unwrap_or(""))),
                    _ => None,
                })
                .flatten()
                .unwrap_or_else(|| "#fff3a3".to_string());
            text = format!(
                "<mark style=\"background-color: {}\">{text}</mark>",
                escape_html(&color)
            );
        }
        if let Some(Mark::Link { href, title }) =
            visible.iter().find(|m| m.kind() == MarkKind::Link).copied()
        {
            if let Some(href) = safe_href(href.as_deref().unwrap_or("")) {
                let title_attr = title
                    .as_ref()
                    .filter(|t| !t.is_empty())
                    .map(|t| format!(" title=\"{}\"", escape_html(t)))
                    .unwrap_or_default();
                text = format!(
                    "<a href=\"{}\" rel=\"noopener noreferrer\"{}>{text}</a>",
                    escape_html(&href),
                    title_attr
                );
            }
        }
        out.push(text);
        i = j;
    }
    out.join("")
}

fn align_style(align: Option<Align>) -> String {
    match align {
        Some(a) => format!(" style=\"text-align: {}\"", a.name()),
        None => String::new(),
    }
}

fn block_html(node: &Node) -> String {
    let inner = || -> String {
        node.content
            .iter()
            .map(block_html)
            .collect::<Vec<_>>()
            .join("")
    };
    match node.kind {
        NodeKind::Paragraph => format!("<p>{}</p>", inline_html(&node.content)),
        NodeKind::Heading => {
            let level = node.level.clamp(1, 6);
            format!("<h{level}>{}</h{level}>", inline_html(&node.content))
        }
        NodeKind::Blockquote => format!("<blockquote>{}</blockquote>", inner()),
        NodeKind::BulletList => format!("<ul>{}</ul>", inner()),
        NodeKind::OrderedList => {
            let start = if node.order != 0 && node.order != 1 {
                format!(" start=\"{}\"", node.order)
            } else {
                String::new()
            };
            format!("<ol{start}>{}</ol>", inner())
        }
        NodeKind::ListItem => {
            let checked = match node.checked {
                Some(true) => " data-checked=\"true\"",
                Some(false) => " data-checked=\"false\"",
                None => "",
            };
            format!("<li{checked}>{}</li>", inner())
        }
        NodeKind::Table => format!("<table><tbody>{}</tbody></table>", inner()),
        NodeKind::TableRow => format!("<tr>{}</tr>", inner()),
        NodeKind::TableHeader | NodeKind::TableCell => {
            let tag = if node.kind == NodeKind::TableHeader {
                "th"
            } else {
                "td"
            };
            let content = node
                .first_child()
                .map(|p| inline_html(&p.content))
                .unwrap_or_default();
            format!("<{tag}{}>{content}</{tag}>", align_style(node.align))
        }
        NodeKind::CodeBlock => {
            let language = node
                .language
                .as_deref()
                .filter(|lang| is_valid_language(lang))
                .unwrap_or("");
            let class = if language.is_empty() {
                String::new()
            } else {
                format!(" class=\"language-{}\"", escape_html(language))
            };
            format!(
                "<pre><code{class}>{}</code></pre>",
                escape_html(&unredacted_text(node))
            )
        }
        NodeKind::Hr => {
            if node.row_kind == RowKind::Removed {
                String::new()
            } else {
                "<hr>".to_string()
            }
        }
        _ => inner(),
    }
}
