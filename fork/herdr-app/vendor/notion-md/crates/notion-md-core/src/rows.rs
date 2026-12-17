//! Suggestion-review rows -> document conversion, ported from `rowsToDoc`.

use std::sync::LazyLock;

use regex::Regex;
use serde::{Deserialize, Serialize};

use crate::model::{Mark, Node, NodeKind, RowKind};
use crate::parse::markdown_to_doc;
use crate::pos::{descendants, resolve};
use crate::tree::{add_mark_range, delete_range, set_row_kind_range};

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
pub struct Row {
    #[serde(default)]
    pub kind: String,
    #[serde(default)]
    pub markdown: String,
}

impl Row {
    pub fn new(kind: impl Into<String>, markdown: impl Into<String>) -> Row {
        Row {
            kind: kind.into(),
            markdown: markdown.into(),
        }
    }

    pub fn row_kind(&self) -> RowKind {
        match self.kind.as_str() {
            "added" => RowKind::Added,
            "removed" => RowKind::Removed,
            _ => RowKind::Current,
        }
    }
}

static LEADING_BLANK: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^(?:[ \t]*\r?\n)+").unwrap());
static THEMATIC_BREAK: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^[ \t]{0,3}(?:(?:\*[ \t]*){3,}|(?:-[ \t]*){3,}|(?:_[ \t]*){3,})[ \t]*(?:\r?\n|$)")
        .unwrap()
});
static BLOCK_PREFIX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^([ \t]*)(#{1,6}[ \t]+|[-*+][ \t]+|\d+[.)][ \t]+|>[ \t]?|```[^\n]*\n)").unwrap()
});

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

fn sentinel_for(index: usize) -> String {
    format!("\u{E000}{}\u{E001}", base36(index))
}

fn with_sentinel(markdown: &str, sentinel: &str) -> String {
    let source = markdown;
    let leading = LEADING_BLANK
        .find(source)
        .map(|m| source[..m.end()].to_string())
        .unwrap_or_default();
    let rest = &source[leading.len()..];
    if rest.is_empty() {
        return source.to_string();
    }
    if THEMATIC_BREAK.is_match(rest) {
        return format!("{leading}{sentinel}\n\n{rest}");
    }
    if let Some(m) = BLOCK_PREFIX.find(rest) {
        let prefix_end = m.end();
        let mut out = String::with_capacity(source.len() + sentinel.len());
        out.push_str(&leading);
        out.push_str(&rest[..prefix_end]);
        out.push_str(sentinel);
        out.push_str(&rest[prefix_end..]);
        return out;
    }
    format!("{leading}{sentinel}{rest}")
}

fn parse_base36(s: &str) -> Option<usize> {
    usize::from_str_radix(s, 36).ok()
}

#[derive(Clone, Debug)]
struct Marker {
    index: usize,
    from: usize,
    to: usize,
    whole: bool,
}

pub fn rows_to_doc(rows: &[Row]) -> Node {
    if rows.is_empty() {
        return Node::doc(vec![Node::empty_paragraph()]);
    }
    let mut joined = String::new();
    for (i, row) in rows.iter().enumerate() {
        let sentinel = sentinel_for(i);
        joined.push_str(&with_sentinel(&row.markdown, &sentinel));
    }
    let mut doc = markdown_to_doc(&joined);

    // Find sentinel markers inside text nodes.
    let mut markers: Vec<Marker> = Vec::new();
    descendants(&doc, &mut |node, pos| {
        if !node.is_text() {
            return true;
        }
        let text = &node.text;
        let chars: Vec<char> = text.chars().collect();
        let mut i = 0usize;
        let mut u16_off = 0usize;
        while i < chars.len() {
            if chars[i] == '\u{E000}' {
                let mut j = i + 1;
                let mut digits = String::new();
                let mut valid = true;
                while j < chars.len() && chars[j] != '\u{E001}' {
                    if chars[j].is_ascii_lowercase() || chars[j].is_ascii_digit() {
                        digits.push(chars[j]);
                    } else {
                        valid = false;
                        break;
                    }
                    j += 1;
                }
                if valid && j < chars.len() && chars[j] == '\u{E001}' && !digits.is_empty() {
                    if let Some(index) = parse_base36(&digits) {
                        let match_text: String = chars[i..=j].iter().collect();
                        let len_u16 = match_text.encode_utf16().count();
                        let from = pos + u16_off;
                        let to = from + len_u16;
                        let whole = if node.text == match_text {
                            let r = resolve(&doc, from);
                            r.depth() == 1
                                && r.parent().kind == NodeKind::Paragraph
                                && r.parent().content_size() == node.node_size()
                        } else {
                            false
                        };
                        markers.push(Marker {
                            index,
                            from,
                            to,
                            whole,
                        });
                        u16_off += len_u16;
                        i = j + 1;
                        continue;
                    }
                }
            }
            u16_off += chars[i].len_utf16();
            i += 1;
        }
        true
    });
    markers.sort_by_key(|m| m.from);

    // Final positions of the deleted markers in the marker-free document.
    let mut cum_deleted = 0usize;
    let mut positions: Vec<usize> = Vec::with_capacity(markers.len());
    for m in &markers {
        let deleted_len = m.to - m.from + if m.whole { 2 } else { 0 };
        let start = if m.whole { m.from - 1 } else { m.from };
        positions.push(start.saturating_sub(cum_deleted));
        cum_deleted += deleted_len;
    }

    for idx in (0..markers.len()).rev() {
        let m = &markers[idx];
        if m.whole {
            delete_range(&mut doc, m.from - 1, m.to + 1);
        } else {
            delete_range(&mut doc, m.from, m.to);
        }
    }

    let final_size = doc.content_size();
    for i in 0..markers.len() {
        let from = positions[i];
        let to = if i + 1 < markers.len() {
            positions[i + 1]
        } else {
            final_size
        };
        if to <= from {
            continue;
        }
        let row_index = markers[i].index;
        let kind = rows
            .get(row_index)
            .map(|row| row.row_kind())
            .unwrap_or(RowKind::Current);
        match kind {
            RowKind::Removed => add_mark_range(&mut doc, from, to, &Mark::Removed),
            RowKind::Added => add_mark_range(&mut doc, from, to, &Mark::Added),
            RowKind::Current => {}
        }
        set_row_kind_range(&mut doc, from, to, kind);
    }
    doc
}

pub fn clean_markdown_from_rows(rows: &[Row]) -> String {
    let mut out = String::new();
    for row in rows {
        if row.kind != "removed" {
            out.push_str(&row.markdown);
        }
    }
    out
}
