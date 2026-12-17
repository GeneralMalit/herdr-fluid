//! Sanitizers and escaping helpers ported from `src/core.mjs`.

use crate::model::{Align, Mark};

pub fn escape_html(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for ch in value.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(ch),
        }
    }
    out
}

fn has_control(value: &str) -> bool {
    value
        .chars()
        .any(|ch| (ch as u32) <= 0x1f || (ch as u32) == 0x7f)
}

pub fn safe_color(value: &str) -> Option<String> {
    let color = value.trim();
    if color.is_empty() || color.chars().count() > 64 {
        return None;
    }
    if is_valid_color(color) {
        Some(color.to_string())
    } else {
        None
    }
}

fn is_valid_color(color: &str) -> bool {
    let lower = color.to_ascii_lowercase();
    if let Some(hex) = lower.strip_prefix('#') {
        return (3..=8).contains(&hex.len()) && hex.chars().all(|c| c.is_ascii_hexdigit());
    }
    for func in ["rgba(", "rgb(", "hsla(", "hsl("] {
        if let Some(rest) = lower.strip_prefix(func) {
            if rest.ends_with(')') {
                let inner = &rest[..rest.len() - 1];
                return !inner.is_empty() && inner.chars().count() <= 60 && !inner.contains(')');
            }
        }
    }
    // Named colour: 3..20 ascii lowercase letters.
    (3..=20).contains(&lower.len()) && lower.chars().all(|c| c.is_ascii_lowercase())
}

pub fn safe_href(value: &str) -> Option<String> {
    let href = value.trim();
    if href.is_empty() || has_control(href) {
        return None;
    }
    let lower = href.to_ascii_lowercase();
    if lower.starts_with("javascript:")
        || lower.starts_with("data:")
        || lower.starts_with("vbscript:")
        || lower.starts_with("file:")
        || href.starts_with("//")
    {
        return None;
    }
    if let Some(colon) = lower.find(':') {
        let scheme = &lower[..colon];
        let valid_scheme = !scheme.is_empty()
            && scheme.as_bytes()[0].is_ascii_alphabetic()
            && scheme
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'.' | b'-'));
        if valid_scheme
            && !(lower.starts_with("http:")
                || lower.starts_with("https:")
                || lower.starts_with("mailto:"))
        {
            return None;
        }
    }
    Some(href.to_string())
}

/// Image sources: http(s), relative paths and raster data URLs.
pub fn safe_src(value: &str) -> Option<String> {
    let src = value.trim();
    if src.is_empty() || has_control(src) {
        return None;
    }
    if let Some(rest) = src.strip_prefix("data:") {
        let lower = rest.to_ascii_lowercase();
        if let Some(after) = lower.strip_prefix("image/") {
            for (mime, _ext) in [
                ("png;base64,", "png"),
                ("jpg;base64,", "jpg"),
                ("jpeg;base64,", "jpeg"),
                ("gif;base64,", "gif"),
                ("webp;base64,", "webp"),
            ] {
                if after.starts_with(mime) {
                    let payload = &src[5 + 6 + mime.len()..];
                    if !payload.is_empty()
                        && payload
                            .chars()
                            .all(|c| c.is_ascii_alphanumeric() || c == '+' || c == '/' || c == '=')
                    {
                        return Some(src.to_string());
                    }
                    return None;
                }
            }
        }
        return None;
    }
    let lower = src.to_ascii_lowercase();
    if let Some(colon) = lower.find(':') {
        let scheme = &lower[..colon];
        let valid_scheme = !scheme.is_empty()
            && scheme.as_bytes()[0].is_ascii_alphabetic()
            && scheme
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'.' | b'-'));
        if valid_scheme {
            return if lower.starts_with("http:") || lower.starts_with("https:") {
                Some(src.to_string())
            } else {
                None
            };
        }
    }
    if src.starts_with("//") {
        None
    } else {
        Some(src.to_string())
    }
}

/// Characters that would end a Markdown link destination early.
pub fn escape_destination(url: &str) -> String {
    let mut out = String::with_capacity(url.len());
    for ch in url.chars() {
        if matches!(ch, '(' | ')' | ' ' | '<' | '>' | '\t' | '\n' | '\r') {
            let code = ch as u32;
            out.push_str(&format!("%{:02X}", code));
        } else {
            out.push(ch);
        }
    }
    out
}

pub fn safe_align(value: Option<&str>) -> Option<Align> {
    Align::from_name(value)
}

/// Sanitize a mark for clean output (drops removed marks; validates links,
/// colours and highlights). Returns None when the mark must be dropped.
pub fn sanitize_mark(mark: &Mark) -> Option<Mark> {
    match mark {
        Mark::Removed | Mark::Comment { .. } => None,
        Mark::Link { href, title } => {
            let href = safe_href(href.as_deref().unwrap_or(""))?;
            Some(Mark::Link {
                href: Some(href),
                title: title.clone().filter(|t| !t.is_empty()),
            })
        }
        Mark::Color { color } => {
            let color = safe_color(color.as_deref().unwrap_or(""))?;
            Some(Mark::Color { color: Some(color) })
        }
        Mark::Highlight { color } => {
            let color =
                safe_color(color.as_deref().unwrap_or("")).unwrap_or_else(|| "#fff3a3".to_string());
            Some(Mark::Highlight { color: Some(color) })
        }
        other => Some(other.clone()),
    }
}

/// Escaping for Markdown text (`escapeMarkdownText` in core.mjs).
pub fn escape_markdown_text(text: &str) -> String {
    const ESCAPE: &[char] = &[
        '\\', '`', '*', '_', '~', '[', ']', '<', '>', '#', '+', '=', '!', '$', '&', '|',
    ];
    let mut escaped = String::with_capacity(text.len() + 8);
    for ch in text.chars() {
        if ESCAPE.contains(&ch) {
            escaped.push('\\');
        }
        escaped.push(ch);
    }
    let mut out = String::with_capacity(escaped.len() + 4);
    for (i, line) in escaped.split('\n').enumerate() {
        if i > 0 {
            out.push('\n');
        }
        // (^|\n)([ \t]*)(-) => `$1$2\-`
        let dash_line = {
            let leading_len = line
                .bytes()
                .take_while(|b| *b == b' ' || *b == b'\t')
                .count();
            let rest = &line[leading_len..];
            if rest.starts_with('-') {
                let mut l = String::with_capacity(line.len() + 1);
                l.push_str(&line[..leading_len]);
                l.push('\\');
                l.push_str(rest);
                l
            } else {
                line.to_string()
            }
        };
        // ((?:^|\n)[ \t]*\d+)([.)]) => `$1\$2`
        let leading_len = dash_line
            .bytes()
            .take_while(|b| *b == b' ' || *b == b'\t')
            .count();
        let rest = &dash_line[leading_len..];
        let digits_len = rest.bytes().take_while(|b| b.is_ascii_digit()).count();
        if digits_len > 0 {
            let after = &rest[digits_len..];
            if after.starts_with('.') || after.starts_with(')') {
                out.push_str(&dash_line[..leading_len + digits_len]);
                out.push('\\');
                out.push_str(after);
                continue;
            }
        }
        out.push_str(&dash_line);
    }
    out
}

/// Compute the longest backtick run in `text` and return a fence at least
/// `minimum` long that does not collide.
pub fn code_fence(text: &str, minimum: usize) -> String {
    let mut longest = 0usize;
    let bytes = text.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'`' {
            let start = i;
            while i < bytes.len() && bytes[i] == b'`' {
                i += 1;
            }
            longest = longest.max(i - start);
        } else {
            i += 1;
        }
    }
    "`".repeat(minimum.max(longest + 1))
}

pub fn inline_code(text: &str) -> String {
    let fence = code_fence(text, 1);
    let pad = if text.starts_with('`') || text.ends_with('`') {
        " "
    } else {
        ""
    };
    format!("{fence}{pad}{text}{pad}{fence}")
}

/// Sanitize a document/slice tree like `sanitizeNode` in core.mjs: drops
/// removed-marked inline nodes and comments, validates links/colors/highlights
/// and images, and clamps equation LaTeX.
pub fn sanitize_node(node: &crate::model::Node) -> Option<crate::model::Node> {
    use crate::model::{Mark, MarkKind, Node, NodeKind};
    if node.has_mark(MarkKind::Removed) {
        return None;
    }
    if node.is_text() {
        if node.text.is_empty() {
            return None;
        }
        let marks: Vec<Mark> = node
            .marks
            .iter()
            .filter(|m| !matches!(m.kind(), MarkKind::Removed | MarkKind::Comment))
            .filter_map(sanitize_mark)
            .collect();
        return Some(Node::text(node.text.clone(), marks));
    }
    if node.kind == NodeKind::Equation {
        return Some(Node::equation(
            crate::math::clamp_latex(&node.latex),
            node.marks
                .iter()
                .filter(|m| !matches!(m.kind(), MarkKind::Removed | MarkKind::Comment))
                .filter_map(sanitize_mark)
                .collect(),
        ));
    }
    if node.kind == NodeKind::Image {
        let src = safe_src(&node.src)?;
        let marks: Vec<Mark> = node
            .marks
            .iter()
            .filter(|m| !matches!(m.kind(), MarkKind::Removed | MarkKind::Comment))
            .filter_map(sanitize_mark)
            .collect();
        return Some(Node::image(
            src,
            node.alt.clone(),
            node.title.clone(),
            marks,
        ));
    }
    if node.is_inline() {
        let mut out = node.clone();
        out.marks = node
            .marks
            .iter()
            .filter(|m| !matches!(m.kind(), MarkKind::Removed | MarkKind::Comment))
            .filter_map(sanitize_mark)
            .collect();
        return Some(out);
    }
    let mut out = node.clone();
    let mut children = Vec::with_capacity(node.content.len());
    for child in &node.content {
        if let Some(clean) = sanitize_node(child) {
            children.push(clean);
        }
    }
    out.content = children;
    Some(out)
}

/// Sanitize a whole document (paste path).
pub fn sanitize_doc(doc: &crate::model::Node) -> crate::model::Node {
    let mut out = sanitize_node(doc).unwrap_or_else(|| crate::model::Node::doc(vec![]));
    out.kind = crate::model::NodeKind::Doc;
    if out.content.is_empty() {
        out.content.push(crate::model::Node::empty_paragraph());
    }
    out
}
