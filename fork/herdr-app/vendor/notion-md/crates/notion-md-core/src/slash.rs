//! Slash command menu data and filter logic, ported from `src/slash.mjs`.

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SlashItem {
    pub key: &'static str,
    pub command: &'static str,
    pub arg: Option<&'static str>,
    pub label: &'static str,
    pub glyph: &'static str,
    pub keywords: &'static str,
}

pub const ITEMS: [SlashItem; 11] = [
    SlashItem {
        key: "heading1",
        command: "turnInto",
        arg: Some("heading1"),
        label: "Heading 1",
        glyph: "H1",
        keywords: "h1 title heading 1",
    },
    SlashItem {
        key: "heading2",
        command: "turnInto",
        arg: Some("heading2"),
        label: "Heading 2",
        glyph: "H2",
        keywords: "h2 subtitle heading 2",
    },
    SlashItem {
        key: "heading3",
        command: "turnInto",
        arg: Some("heading3"),
        label: "Heading 3",
        glyph: "H3",
        keywords: "h3 heading 3",
    },
    SlashItem {
        key: "bulletList",
        command: "turnInto",
        arg: Some("bulletList"),
        label: "Bullet list",
        glyph: "•",
        keywords: "bullet unordered ul list star",
    },
    SlashItem {
        key: "orderedList",
        command: "turnInto",
        arg: Some("orderedList"),
        label: "Numbered list",
        glyph: "1.",
        keywords: "ordered numbered ol list number",
    },
    SlashItem {
        key: "taskList",
        command: "turnInto",
        arg: Some("taskList"),
        label: "To-do list",
        glyph: "☑",
        keywords: "todo to-do task checkbox checklist check",
    },
    SlashItem {
        key: "blockquote",
        command: "turnInto",
        arg: Some("blockquote"),
        label: "Quote",
        glyph: "❞",
        keywords: "quote blockquote citation",
    },
    SlashItem {
        key: "codeBlock",
        command: "turnInto",
        arg: Some("codeBlock"),
        label: "Code block",
        glyph: "<>",
        keywords: "code pre snippet monospace",
    },
    SlashItem {
        key: "table",
        command: "insertTable",
        arg: None,
        label: "Table",
        glyph: "▦",
        keywords: "table grid rows columns",
    },
    SlashItem {
        key: "divider",
        command: "insertDivider",
        arg: None,
        label: "Divider",
        glyph: "—",
        keywords: "divider rule line separator hr horizontal",
    },
    SlashItem {
        key: "paragraph",
        command: "turnInto",
        arg: Some("paragraph"),
        label: "Plain text",
        glyph: "P",
        keywords: "plain paragraph normal text body",
    },
];

pub fn matches(item: &SlashItem, query: &str) -> bool {
    let needle = query.trim().to_lowercase();
    if needle.is_empty() {
        return true;
    }
    let haystack = format!(
        "{} {} {}",
        item.label,
        item.keywords,
        item.arg.unwrap_or("")
    )
    .to_lowercase();
    haystack
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|w| !w.is_empty())
        .any(|word| word.starts_with(&needle))
}

pub fn visible_items(query: &str) -> Vec<&'static SlashItem> {
    ITEMS.iter().filter(|item| matches(item, query)).collect()
}
