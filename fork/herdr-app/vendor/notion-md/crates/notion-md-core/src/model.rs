//! Document model mirroring the ProseMirror schema from `src/core.mjs`.
//!
//! Positions use UTF-16 code units, exactly like ProseMirror in JavaScript.
//! A text node's size is its UTF-16 length; leaf atoms have size 1; every
//! other non-document node adds 2 for its opening/closing tokens; the document
//! node's size is the sum of its children.

use serde::{Deserialize, Serialize};
use std::fmt;
use std::ops::{Deref, DerefMut};
use std::rc::Rc;

pub fn utf16_len(s: &str) -> usize {
    if s.is_ascii() {
        s.len()
    } else {
        s.encode_utf16().count()
    }
}

/// Convert a UTF-16 offset to a byte offset in `s`, rounding down to the char
/// boundary when the offset lands inside a surrogate pair.
pub fn utf16_to_byte(s: &str, off: usize) -> usize {
    if off == 0 {
        return 0;
    }
    let mut units = 0usize;
    for (byte, ch) in s.char_indices() {
        if units >= off {
            return byte;
        }
        let len = ch.len_utf16();
        if units + len > off {
            return byte;
        }
        units += len;
        if units == off {
            return byte + ch.len_utf8();
        }
    }
    s.len()
}

pub fn utf16_slice(s: &str, start: usize, end: usize) -> &str {
    if end <= start {
        return "";
    }
    let a = utf16_to_byte(s, start);
    let b = utf16_to_byte(s, end);
    if b <= a {
        ""
    } else {
        &s[a..b]
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum RowKind {
    #[default]
    Current,
    Added,
    Removed,
}

impl RowKind {
    pub fn from_name(value: Option<&str>) -> RowKind {
        match value {
            Some("added") => RowKind::Added,
            Some("removed") => RowKind::Removed,
            _ => RowKind::Current,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            RowKind::Current => "current",
            RowKind::Added => "added",
            RowKind::Removed => "removed",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Align {
    Left,
    Center,
    Right,
}

impl Align {
    pub fn from_name(value: Option<&str>) -> Option<Align> {
        match value {
            Some("left") => Some(Align::Left),
            Some("center") => Some(Align::Center),
            Some("right") => Some(Align::Right),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Align::Left => "left",
            Align::Center => "center",
            Align::Right => "right",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MarkKind {
    Strong,
    Em,
    Underline,
    Strike,
    Code,
    Link,
    Color,
    Highlight,
    Removed,
    Added,
    Comment,
}

/// Schema mark order. ProseMirror keeps mark sets sorted by schema rank.
pub const FORMAT_MARKS: [MarkKind; 8] = [
    MarkKind::Strong,
    MarkKind::Em,
    MarkKind::Underline,
    MarkKind::Strike,
    MarkKind::Code,
    MarkKind::Link,
    MarkKind::Color,
    MarkKind::Highlight,
];

impl MarkKind {
    pub fn name(self) -> &'static str {
        match self {
            MarkKind::Strong => "strong",
            MarkKind::Em => "em",
            MarkKind::Underline => "underline",
            MarkKind::Strike => "strike",
            MarkKind::Code => "code",
            MarkKind::Link => "link",
            MarkKind::Color => "color",
            MarkKind::Highlight => "highlight",
            MarkKind::Removed => "removed",
            MarkKind::Added => "added",
            MarkKind::Comment => "comment",
        }
    }

    pub fn from_name(name: &str) -> Option<MarkKind> {
        Some(match name {
            "strong" => MarkKind::Strong,
            "em" => MarkKind::Em,
            "underline" => MarkKind::Underline,
            "strike" => MarkKind::Strike,
            "code" => MarkKind::Code,
            "link" => MarkKind::Link,
            "color" => MarkKind::Color,
            "highlight" => MarkKind::Highlight,
            "removed" => MarkKind::Removed,
            "added" => MarkKind::Added,
            "comment" => MarkKind::Comment,
            _ => return None,
        })
    }

    pub fn rank(self) -> u8 {
        match self {
            MarkKind::Strong => 0,
            MarkKind::Em => 1,
            MarkKind::Underline => 2,
            MarkKind::Strike => 3,
            MarkKind::Code => 4,
            MarkKind::Link => 5,
            MarkKind::Color => 6,
            MarkKind::Highlight => 7,
            MarkKind::Removed => 8,
            MarkKind::Added => 9,
            MarkKind::Comment => 10,
        }
    }

    pub fn is_visible(self) -> bool {
        matches!(
            self,
            MarkKind::Strong
                | MarkKind::Em
                | MarkKind::Underline
                | MarkKind::Strike
                | MarkKind::Code
                | MarkKind::Link
                | MarkKind::Color
                | MarkKind::Highlight
        )
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Mark {
    Strong,
    Em,
    Underline,
    Strike,
    Code,
    Link {
        #[serde(default)]
        href: Option<String>,
        #[serde(default)]
        title: Option<String>,
    },
    Color {
        #[serde(default)]
        color: Option<String>,
    },
    Highlight {
        #[serde(default)]
        color: Option<String>,
    },
    Removed,
    Added,
    Comment {
        #[serde(default)]
        id: String,
        #[serde(default)]
        body: String,
        #[serde(default)]
        author: String,
    },
}

impl Mark {
    pub fn kind(&self) -> MarkKind {
        match self {
            Mark::Strong => MarkKind::Strong,
            Mark::Em => MarkKind::Em,
            Mark::Underline => MarkKind::Underline,
            Mark::Strike => MarkKind::Strike,
            Mark::Code => MarkKind::Code,
            Mark::Link { .. } => MarkKind::Link,
            Mark::Color { .. } => MarkKind::Color,
            Mark::Highlight { .. } => MarkKind::Highlight,
            Mark::Removed => MarkKind::Removed,
            Mark::Added => MarkKind::Added,
            Mark::Comment { .. } => MarkKind::Comment,
        }
    }

    pub fn rank(&self) -> u8 {
        self.kind().rank()
    }

    pub fn link(href: impl Into<String>, title: Option<String>) -> Mark {
        Mark::Link {
            href: Some(href.into()),
            title,
        }
    }

    pub fn color(color: Option<String>) -> Mark {
        Mark::Color { color }
    }

    pub fn highlight(color: Option<String>) -> Mark {
        Mark::Highlight { color }
    }

    pub fn comment(
        id: impl Into<String>,
        body: impl Into<String>,
        author: impl Into<String>,
    ) -> Mark {
        Mark::Comment {
            id: id.into(),
            body: body.into(),
            author: author.into(),
        }
    }

    pub fn attrs_eq(&self, other: &Mark) -> bool {
        self == other
    }
}

/// Add a mark to a mark set, replacing any existing mark of the same type and
/// keeping schema rank order.
pub fn add_mark_to_set(marks: &mut Vec<Mark>, mark: Mark) {
    if let Some(existing) = marks.iter_mut().find(|m| m.kind() == mark.kind()) {
        if *existing == mark {
            return;
        }
        *existing = mark;
    } else {
        marks.push(mark);
    }
    marks.sort_by_key(|m| m.rank());
}

pub fn remove_mark_from_set(marks: &mut Vec<Mark>, kind: MarkKind) {
    marks.retain(|m| m.kind() != kind);
}

pub fn mark_in_set<'a>(marks: &'a [Mark], kind: MarkKind) -> Option<&'a Mark> {
    marks.iter().find(|m| m.kind() == kind)
}

pub fn same_mark_set(a: &[Mark], b: &[Mark]) -> bool {
    a.len() == b.len() && a.iter().all(|m| b.iter().any(|n| n == m))
}

pub fn add_marks_to_set(marks: &mut Vec<Mark>, add: &[Mark]) {
    for mark in add {
        add_mark_to_set(marks, mark.clone());
    }
}

pub fn remove_marks_from_set(marks: &mut Vec<Mark>, remove: &[Mark]) {
    for mark in remove {
        remove_mark_from_set(marks, mark.kind());
    }
}

pub fn visible_marks(marks: &[Mark]) -> Vec<&Mark> {
    marks.iter().filter(|m| m.kind().is_visible()).collect()
}

/// Mirrors JS `markSignature(node)`: concatenation of visible marks and their
/// attributes. Used by Markdown/HTML serializers to merge runs.
pub fn mark_signature(marks: &[Mark]) -> String {
    let mut out = String::new();
    let mut first = true;
    for mark in marks.iter().filter(|m| m.kind().is_visible()) {
        if !first {
            out.push('|');
        }
        first = false;
        out.push_str(mark.kind().name());
        out.push(':');
        out.push_str(&mark_attrs_json(mark));
    }
    out
}

/// Compact, deterministic attribute JSON matching the shape of
/// `JSON.stringify(mark.attrs)` for the marks that carry attributes.
pub fn mark_attrs_json(mark: &Mark) -> String {
    let mut pairs: Vec<(String, String)> = Vec::new();
    match mark {
        Mark::Link { href, title } => {
            pairs.push(("href".into(), json_or_null(href.clone())));
            pairs.push(("title".into(), json_or_null(title.clone())));
        }
        Mark::Color { color } | Mark::Highlight { color } => {
            pairs.push(("color".into(), json_or_null(color.clone())));
        }
        Mark::Comment { id, body, author } => {
            pairs.push(("id".into(), json_string(id)));
            pairs.push(("body".into(), json_string(body)));
            pairs.push(("author".into(), json_string(author)));
        }
        Mark::Strong
        | Mark::Em
        | Mark::Underline
        | Mark::Strike
        | Mark::Code
        | Mark::Removed
        | Mark::Added => {}
    }
    let mut out = String::from("{");
    for (i, (k, v)) in pairs.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        out.push_str(&json_string(k));
        out.push(':');
        out.push_str(v);
    }
    out.push('}');
    out
}

fn json_or_null(value: Option<String>) -> String {
    match value {
        Some(v) => json_string(&v),
        None => "null".into(),
    }
}

fn json_string(value: &str) -> String {
    serde_json::to_string(value).unwrap_or_else(|_| "\"\"".into())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NodeKind {
    Doc,
    Paragraph,
    Heading,
    Blockquote,
    BulletList,
    OrderedList,
    ListItem,
    CodeBlock,
    Hr,
    Table,
    TableRow,
    TableHeader,
    TableCell,
    Text,
    HardBreak,
    Equation,
    Image,
}

impl NodeKind {
    pub fn name(self) -> &'static str {
        match self {
            NodeKind::Doc => "doc",
            NodeKind::Paragraph => "paragraph",
            NodeKind::Heading => "heading",
            NodeKind::Blockquote => "blockquote",
            NodeKind::BulletList => "bullet_list",
            NodeKind::OrderedList => "ordered_list",
            NodeKind::ListItem => "list_item",
            NodeKind::CodeBlock => "code_block",
            NodeKind::Hr => "hr",
            NodeKind::Table => "table",
            NodeKind::TableRow => "table_row",
            NodeKind::TableHeader => "table_header",
            NodeKind::TableCell => "table_cell",
            NodeKind::Text => "text",
            NodeKind::HardBreak => "hard_break",
            NodeKind::Equation => "equation",
            NodeKind::Image => "image",
        }
    }

    pub fn is_text(self) -> bool {
        matches!(self, NodeKind::Text)
    }

    pub fn is_textblock(self) -> bool {
        matches!(
            self,
            NodeKind::Paragraph | NodeKind::Heading | NodeKind::CodeBlock
        )
    }

    pub fn is_code(self) -> bool {
        matches!(self, NodeKind::CodeBlock)
    }

    pub fn is_leaf(self) -> bool {
        matches!(
            self,
            NodeKind::Text
                | NodeKind::HardBreak
                | NodeKind::Equation
                | NodeKind::Image
                | NodeKind::Hr
        )
    }

    pub fn is_atom(self) -> bool {
        matches!(
            self,
            NodeKind::HardBreak | NodeKind::Equation | NodeKind::Image | NodeKind::Hr
        )
    }

    pub fn is_inline(self) -> bool {
        matches!(
            self,
            NodeKind::Text | NodeKind::HardBreak | NodeKind::Equation | NodeKind::Image
        )
    }

    pub fn is_block(self) -> bool {
        !matches!(
            self,
            NodeKind::Doc
                | NodeKind::Text
                | NodeKind::HardBreak
                | NodeKind::Equation
                | NodeKind::Image
        )
    }

    pub fn supports_row_kind(self) -> bool {
        matches!(
            self,
            NodeKind::Paragraph
                | NodeKind::Heading
                | NodeKind::Blockquote
                | NodeKind::BulletList
                | NodeKind::OrderedList
                | NodeKind::ListItem
                | NodeKind::CodeBlock
                | NodeKind::Hr
        )
    }

    pub fn is_list(self) -> bool {
        matches!(self, NodeKind::BulletList | NodeKind::OrderedList)
    }
}

fn default_level() -> u8 {
    1
}
fn default_order() -> i64 {
    1
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct NodeInner {
    pub kind: NodeKind,
    #[serde(default)]
    pub row_kind: RowKind,
    #[serde(default = "default_level")]
    pub level: u8,
    #[serde(default = "default_order")]
    pub order: i64,
    #[serde(default)]
    pub checked: Option<bool>,
    #[serde(default)]
    pub language: Option<String>,
    #[serde(default)]
    pub align: Option<Align>,
    #[serde(default)]
    pub latex: String,
    #[serde(default)]
    pub src: String,
    #[serde(default)]
    pub alt: String,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub text: String,
    #[serde(default)]
    pub marks: Vec<Mark>,
    #[serde(default)]
    pub content: Vec<Node>,
}

/// Copy-on-write node handle. Cloning shares the underlying `Rc`; any
/// mutation clones the node (and only the touched path) via `Rc::make_mut`.
#[derive(Clone, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Node {
    inner: Rc<NodeInner>,
}

impl Node {
    pub(crate) fn ptr_eq(&self, other: &Node) -> bool {
        Rc::ptr_eq(&self.inner, &other.inner)
    }
}

impl Deref for Node {
    type Target = NodeInner;

    fn deref(&self) -> &NodeInner {
        self.inner.as_ref()
    }
}

impl DerefMut for Node {
    fn deref_mut(&mut self) -> &mut NodeInner {
        Rc::make_mut(&mut self.inner)
    }
}

impl PartialEq for Node {
    fn eq(&self, other: &Node) -> bool {
        Rc::ptr_eq(&self.inner, &other.inner) || *self.inner == *other.inner
    }
}

impl fmt::Debug for Node {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Node")
            .field("kind", &self.inner.kind)
            .field("row_kind", &self.inner.row_kind)
            .field("level", &self.inner.level)
            .field("order", &self.inner.order)
            .field("checked", &self.inner.checked)
            .field("language", &self.inner.language)
            .field("align", &self.inner.align)
            .field("latex", &self.inner.latex)
            .field("src", &self.inner.src)
            .field("alt", &self.inner.alt)
            .field("title", &self.inner.title)
            .field("text", &self.inner.text)
            .field("marks", &self.inner.marks)
            .field("content", &self.inner.content)
            .finish()
    }
}

impl Node {
    fn base(kind: NodeKind, content: Vec<Node>) -> Node {
        Node {
            inner: Rc::new(NodeInner {
                kind,
                row_kind: RowKind::Current,
                level: 1,
                order: 1,
                checked: None,
                language: None,
                align: None,
                latex: String::new(),
                src: String::new(),
                alt: String::new(),
                title: None,
                text: String::new(),
                marks: Vec::new(),
                content,
            }),
        }
    }

    pub fn doc(content: Vec<Node>) -> Node {
        Node::base(NodeKind::Doc, content)
    }

    pub fn paragraph(content: Vec<Node>) -> Node {
        Node::base(NodeKind::Paragraph, content)
    }

    pub fn empty_paragraph() -> Node {
        Node::paragraph(Vec::new())
    }

    pub fn heading(level: u8, content: Vec<Node>) -> Node {
        let mut node = Node::base(NodeKind::Heading, content);
        node.level = level.clamp(1, 6);
        node
    }

    pub fn blockquote(content: Vec<Node>) -> Node {
        Node::base(NodeKind::Blockquote, content)
    }

    pub fn bullet_list(content: Vec<Node>) -> Node {
        Node::base(NodeKind::BulletList, content)
    }

    pub fn ordered_list(order: i64, content: Vec<Node>) -> Node {
        let mut node = Node::base(NodeKind::OrderedList, content);
        node.order = if order > 0 { order } else { 1 };
        node
    }

    pub fn list_item(checked: Option<bool>, content: Vec<Node>) -> Node {
        let mut node = Node::base(NodeKind::ListItem, content);
        node.checked = checked;
        node
    }

    pub fn code_block(language: Option<String>, content: Vec<Node>) -> Node {
        let mut node = Node::base(NodeKind::CodeBlock, content);
        node.language = language;
        node
    }

    pub fn code_text(language: Option<String>, text: impl Into<String>, marks: Vec<Mark>) -> Node {
        let text = text.into();
        let content = if text.is_empty() {
            Vec::new()
        } else {
            vec![Node::text(text, marks)]
        };
        Node::code_block(language, content)
    }

    pub fn hr() -> Node {
        Node::base(NodeKind::Hr, Vec::new())
    }

    pub fn table(rows: Vec<Node>) -> Node {
        Node::base(NodeKind::Table, rows)
    }

    pub fn table_row(cells: Vec<Node>) -> Node {
        Node::base(NodeKind::TableRow, cells)
    }

    pub fn table_header(align: Option<Align>, content: Vec<Node>) -> Node {
        let mut node = Node::base(NodeKind::TableHeader, content);
        node.align = align;
        node
    }

    pub fn table_cell(align: Option<Align>, content: Vec<Node>) -> Node {
        let mut node = Node::base(NodeKind::TableCell, content);
        node.align = align;
        node
    }

    pub fn text(text: impl Into<String>, marks: Vec<Mark>) -> Node {
        let mut node = Node::base(NodeKind::Text, Vec::new());
        node.text = text.into();
        node.marks = normalize_marks(marks);
        node
    }

    pub fn hard_break(marks: Vec<Mark>) -> Node {
        let mut node = Node::base(NodeKind::HardBreak, Vec::new());
        node.marks = normalize_marks(marks);
        node
    }

    pub fn equation(latex: impl Into<String>, marks: Vec<Mark>) -> Node {
        let mut node = Node::base(NodeKind::Equation, Vec::new());
        node.latex = latex.into();
        node.marks = normalize_marks(marks);
        node
    }

    pub fn image(
        src: impl Into<String>,
        alt: impl Into<String>,
        title: Option<String>,
        marks: Vec<Mark>,
    ) -> Node {
        let mut node = Node::base(NodeKind::Image, Vec::new());
        node.src = src.into();
        node.alt = alt.into();
        node.title = title;
        node.marks = normalize_marks(marks);
        node
    }

    pub fn with_row_kind(mut self, row_kind: RowKind) -> Node {
        self.row_kind = row_kind;
        self
    }

    pub fn with_marks(mut self, marks: Vec<Mark>) -> Node {
        self.marks = normalize_marks(marks);
        self
    }

    pub fn kind(&self) -> NodeKind {
        self.kind
    }

    pub fn is_text(&self) -> bool {
        self.kind == NodeKind::Text
    }

    pub fn is_textblock(&self) -> bool {
        self.kind.is_textblock()
    }

    pub fn is_code(&self) -> bool {
        self.kind == NodeKind::CodeBlock
    }

    pub fn is_leaf(&self) -> bool {
        self.kind.is_leaf()
    }

    pub fn is_block(&self) -> bool {
        self.kind.is_block()
    }

    pub fn is_inline(&self) -> bool {
        self.kind.is_inline()
    }

    pub fn is_container(&self) -> bool {
        !self.is_leaf()
    }

    pub fn inline_content(&self) -> bool {
        self.is_textblock()
    }

    /// Node size in UTF-16 position units.
    pub fn node_size(&self) -> usize {
        match self.kind {
            NodeKind::Text => utf16_len(&self.text),
            NodeKind::HardBreak | NodeKind::Equation | NodeKind::Image | NodeKind::Hr => 1,
            NodeKind::Doc => self.content_size(),
            _ => self.content_size() + 2,
        }
    }

    pub fn content_size(&self) -> usize {
        self.content.iter().map(|n| n.node_size()).sum()
    }

    pub fn child(&self, index: usize) -> Option<&Node> {
        self.content.get(index)
    }

    pub fn first_child(&self) -> Option<&Node> {
        self.content.first()
    }

    pub fn last_child(&self) -> Option<&Node> {
        self.content.last()
    }

    pub fn child_count(&self) -> usize {
        self.content.len()
    }

    pub fn leaf_text(&self) -> Option<String> {
        match self.kind {
            NodeKind::Equation => Some(format!("${}$", self.latex)),
            NodeKind::Image => Some(format!("![{}]({})", self.alt, self.src)),
            _ => None,
        }
    }

    /// ProseMirror `node.textContent`.
    pub fn text_content(&self) -> String {
        if self.is_text() {
            return self.text.clone();
        }
        if self.is_leaf() {
            return self.leaf_text().unwrap_or_default();
        }
        let mut out = String::new();
        for child in &self.content {
            out.push_str(&child.text_content());
        }
        out
    }

    pub fn has_mark(&self, kind: MarkKind) -> bool {
        self.marks.iter().any(|m| m.kind() == kind)
    }

    pub fn get_mark(&self, kind: MarkKind) -> Option<&Mark> {
        self.marks.iter().find(|m| m.kind() == kind)
    }

    pub fn visible_marks(&self) -> Vec<&Mark> {
        visible_marks(&self.marks)
    }

    pub fn mark_signature(&self) -> String {
        mark_signature(&self.marks)
    }

    pub fn is_marked_removed(&self) -> bool {
        self.has_mark(MarkKind::Removed)
    }

    /// Same kind and attributes (marks for inline nodes) — used to join
    /// adjacent text nodes with identical markup.
    pub fn same_markup(&self, other: &Node) -> bool {
        self.kind == other.kind
            && self.row_kind == other.row_kind
            && self.level == other.level
            && self.order == other.order
            && self.checked == other.checked
            && self.language == other.language
            && self.align == other.align
            && self.latex == other.latex
            && self.src == other.src
            && self.alt == other.alt
            && self.title == other.title
            && self.marks == other.marks
    }

    pub fn is_empty_textblock(&self) -> bool {
        self.is_textblock() && self.content_size() == 0
    }

    /// Merge adjacent text nodes with identical marks inside this node's
    /// content (non-recursive).
    pub fn merge_adjacent_text(&mut self) {
        let mut out: Vec<Node> = Vec::with_capacity(self.content.len());
        for child in self.content.drain(..) {
            if child.is_text() && child.text.is_empty() {
                continue;
            }
            if let Some(last) = out.last_mut() {
                if last.is_text() && child.is_text() && last.marks == child.marks {
                    last.text.push_str(&child.text);
                    continue;
                }
            }
            out.push(child);
        }
        self.content = out;
    }
}

pub fn normalize_marks(marks: Vec<Mark>) -> Vec<Mark> {
    let mut out: Vec<Mark> = Vec::with_capacity(marks.len());
    for mark in marks {
        add_mark_to_set(&mut out, mark);
    }
    out
}
