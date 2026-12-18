//! Text input rules and keyboard handling, ported from the plugins in
//! `src/core.mjs`.

use std::sync::LazyLock;

use regex::Regex;

use crate::commands;
use crate::editor::Editor;
use crate::math::clamp_latex;
use crate::model::{
    add_mark_to_set, remove_mark_from_set, utf16_len, utf16_slice, Mark, MarkKind, Node, NodeKind,
};
use crate::pos::{before_of_path, node_mut_at_path, resolve, selection_near, text_between};
use crate::sanitize::safe_src;
use crate::state::Selection;
use crate::tree::{
    delete_range, insert_inline_at, position_is_protected, protected_ranges, range_has_protection,
    splice_range, split_node_at_content, Frag,
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Modifiers {
    pub shift: bool,
    pub ctrl: bool,
    pub alt: bool,
    pub meta: bool,
}

impl Modifiers {
    pub fn none() -> Modifiers {
        Modifiers::default()
    }

    pub fn shift() -> Modifiers {
        Modifiers {
            shift: true,
            ..Default::default()
        }
    }
}

const RED_LOCKED: &str = "Removed text is locked in place. Restore it to edit.";

// ---------------------------------------------------------------------------
// Text input
// ---------------------------------------------------------------------------

pub fn handle_text_input(editor: &mut Editor, from: usize, to: usize, text: &str) -> bool {
    // Ghost guard: typing that touches removed text only replaces editable gaps.
    if editor.has_removed_marks() && range_has_protection(&editor.state.doc, from, to) {
        let marks = editor
            .state
            .stored_marks
            .clone()
            .unwrap_or_else(|| resolve(&editor.state.doc, from).marks());
        let marks: Vec<Mark> = marks
            .into_iter()
            .filter(|m| !matches!(m.kind(), MarkKind::Removed | MarkKind::Comment))
            .collect();
        let node = Node::text(text, marks);
        editor.replace_editable(from, to, vec![node], true);
        return true;
    }
    run_input_rules(editor, from, to, text)
}

static RE_HEADING: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^(#{1,3})\s$").unwrap());
static RE_CODE_FENCE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^```$").unwrap());
static RE_QUOTE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\s*>\s$").unwrap());
static RE_BULLET: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\s*([-+*])\s$").unwrap());
static RE_ORDERED: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^(\d+)\.\s$").unwrap());
static RE_STRONG_STAR: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\*\*([^*\n]+)\*\*$").unwrap());
static RE_STRONG_UNDER: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"__([^_\n]+)__$").unwrap());
static RE_EM_STAR: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\*([^*\n]+)\*$").unwrap());
static RE_EM_UNDER: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"_([^_\n]+)_$").unwrap());
static RE_STRIKE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"~~([^~\n]+)~~$").unwrap());
static RE_UNDERLINE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\+\+([^+\n]+)\+\+$").unwrap());
static RE_HIGHLIGHT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"==([^=\n]+)==$").unwrap());
static RE_IMAGE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"!\[([^\]\n]*)\]\(([^)\s]+)\)$").unwrap());
static RE_TASK: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\s*\[([ xX]?)\]\s$").unwrap());
static RE_DIVIDER: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^---$").unwrap());
static RE_MATH: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\$([^$\n]+)\$$").unwrap());

struct MatchInfo {
    start: usize,
    to: usize,
    groups: Vec<String>,
}

fn compute_match(
    text_before: &str,
    from: usize,
    to: usize,
    typed: &str,
    re: &Regex,
) -> Option<MatchInfo> {
    let caps = re.captures(text_before)?;
    let m = caps.get(0)?;
    let whole = m.as_str().to_string();
    let whole_len = utf16_len(&whole);
    let typed_len = utf16_len(typed);
    if whole_len < typed_len {
        return None;
    }
    let delta = whole_len - typed_len;
    if from < delta {
        return None;
    }
    let start = from - delta;
    let mut groups = Vec::new();
    for i in 1..caps.len() {
        groups.push(
            caps.get(i)
                .map(|g| g.as_str().to_string())
                .unwrap_or_default(),
        );
    }
    Some(MatchInfo { start, to, groups })
}

fn run_input_rules(editor: &mut Editor, from: usize, to: usize, text: &str) -> bool {
    // Every input rule ends in one of these characters. Ordinary letters and
    // digits cannot trigger a rule, so skip the whole rule chain on the hot
    // typing path without cloning or scanning the document.
    let Some(last_char) = text.chars().last() else {
        return false;
    };
    if !matches!(
        last_char,
        ' ' | '*' | '_' | '~' | '+' | '=' | ')' | '`' | '$' | '-'
    ) {
        return false;
    }
    let r = resolve(&editor.state.doc, from);
    let parent = r.parent().clone();
    if !parent.is_textblock() || parent.kind == NodeKind::CodeBlock {
        return false;
    }
    let text_offset = r.parent_offset().min(parent.content_size());
    let start_local = text_offset.saturating_sub(500);
    let leaf = |_node: &Node| "\u{FFFC}".to_string();
    let mut text_before = text_between(&parent, start_local, text_offset, None, Some(&leaf));
    text_before.push_str(text);
    let mut cached_doc: Option<Node> = None;

    type RuleResult = Option<(Node, Selection, Option<Vec<Mark>>)>;
    let mut stored_marks_cache: Option<Option<Vec<Mark>>> = None;
    macro_rules! try_rule {
        ($re:expr, $handler:expr) => {
            if let Some(m) = compute_match(&text_before, from, to, text, &$re) {
                let doc: &Node = cached_doc.get_or_insert_with(|| editor.state.doc.clone());
                let stored_marks: &Option<Vec<Mark>> =
                    stored_marks_cache.get_or_insert_with(|| editor.state.stored_marks.clone());
                let handler = $handler;
                let result: RuleResult = handler(doc, stored_marks, m);
                if let Some((new_doc, new_sel, new_stored)) = result {
                    editor.commit_doc(new_doc, new_sel, new_stored, true, true);
                    return true;
                }
            }
        };
    }

    // 1. textblockTypeInputRule /^(#{1,3})\s$/
    try_rule!(RE_HEADING, |doc: &Node,
                           _sm: &Option<Vec<Mark>>,
                           m: MatchInfo| {
        let level = m.groups[0].len().clamp(1, 6) as u8;
        rule_textblock_type(doc, m.start, m.to, NodeKind::Heading, Some(level))
    });
    // 2. textblockTypeInputRule /^```$/
    try_rule!(RE_CODE_FENCE, |doc: &Node,
                              _sm: &Option<Vec<Mark>>,
                              m: MatchInfo| {
        rule_textblock_type(doc, m.start, m.to, NodeKind::CodeBlock, None)
    });
    // 3. wrappingInputRule /^\s*>\s$/
    try_rule!(RE_QUOTE, |doc: &Node,
                         _sm: &Option<Vec<Mark>>,
                         m: MatchInfo| {
        rule_wrap(doc, m.start, m.to, WrapKind::Blockquote, true)
    });
    // 4. wrappingInputRule /^\s*([-+*])\s$/
    try_rule!(RE_BULLET, |doc: &Node,
                          _sm: &Option<Vec<Mark>>,
                          m: MatchInfo| {
        rule_wrap(
            doc,
            m.start,
            m.to,
            WrapKind::List(NodeKind::BulletList, 1),
            true,
        )
    });
    // 5. wrappingInputRule /^(\d+)\.\s$/
    try_rule!(RE_ORDERED, |doc: &Node,
                           _sm: &Option<Vec<Mark>>,
                           m: MatchInfo| {
        let order = m.groups[0].parse::<i64>().unwrap_or(1);
        rule_wrap(
            doc,
            m.start,
            m.to,
            WrapKind::List(NodeKind::OrderedList, order.max(1)),
            true,
        )
    });
    // 6-12. mark input rules
    try_rule!(
        RE_STRONG_STAR,
        |doc: &Node, sm: &Option<Vec<Mark>>, m: MatchInfo| {
            rule_mark(doc, sm, m.start, m.to, &m.groups[0], Mark::Strong)
        }
    );
    try_rule!(
        RE_STRONG_UNDER,
        |doc: &Node, sm: &Option<Vec<Mark>>, m: MatchInfo| {
            rule_mark(doc, sm, m.start, m.to, &m.groups[0], Mark::Strong)
        }
    );
    try_rule!(RE_EM_STAR, |doc: &Node,
                           sm: &Option<Vec<Mark>>,
                           m: MatchInfo| {
        rule_mark(doc, sm, m.start, m.to, &m.groups[0], Mark::Em)
    });
    try_rule!(RE_EM_UNDER, |doc: &Node,
                            sm: &Option<Vec<Mark>>,
                            m: MatchInfo| {
        rule_mark(doc, sm, m.start, m.to, &m.groups[0], Mark::Em)
    });
    try_rule!(RE_STRIKE, |doc: &Node,
                          sm: &Option<Vec<Mark>>,
                          m: MatchInfo| {
        rule_mark(doc, sm, m.start, m.to, &m.groups[0], Mark::Strike)
    });
    try_rule!(RE_UNDERLINE, |doc: &Node,
                             sm: &Option<Vec<Mark>>,
                             m: MatchInfo| {
        rule_mark(doc, sm, m.start, m.to, &m.groups[0], Mark::Underline)
    });
    try_rule!(RE_HIGHLIGHT, |doc: &Node,
                             sm: &Option<Vec<Mark>>,
                             m: MatchInfo| {
        rule_mark(
            doc,
            sm,
            m.start,
            m.to,
            &m.groups[0],
            Mark::Highlight { color: None },
        )
    });
    // 13. image input rule
    try_rule!(RE_IMAGE, |doc: &Node,
                         _sm: &Option<Vec<Mark>>,
                         m: MatchInfo| {
        let src = safe_src(&m.groups[1])?;
        let alt = m.groups[0].clone();
        let mut new_doc = doc.clone();
        splice_range(
            &mut new_doc,
            m.start,
            m.to,
            &Frag::Inline(vec![Node::image(src, alt, None, Vec::new())]),
        );
        let pos = (m.start + 1).min(new_doc.content_size());
        Some((new_doc, Selection::cursor(pos), None))
    });
    // 14. task item input rule
    try_rule!(RE_TASK, |doc: &Node,
                        _sm: &Option<Vec<Mark>>,
                        m: MatchInfo| {
        rule_task_list(doc, m.start, m.to, &m.groups[0])
    });
    // 15. divider input rule
    try_rule!(RE_DIVIDER, |doc: &Node,
                           _sm: &Option<Vec<Mark>>,
                           m: MatchInfo| {
        rule_divider(doc, m.start, m.to)
    });
    // 16. inline equation input rule
    try_rule!(RE_MATH, |doc: &Node,
                        _sm: &Option<Vec<Mark>>,
                        m: MatchInfo| {
        let latex = clamp_latex(&m.groups[0]);
        let mut new_doc = doc.clone();
        splice_range(
            &mut new_doc,
            m.start,
            m.to,
            &Frag::Inline(vec![Node::equation(latex, Vec::new())]),
        );
        let pos = (m.start + 1).min(new_doc.content_size());
        Some((new_doc, Selection::cursor(pos), None))
    });

    false
}

fn rule_textblock_type(
    doc: &Node,
    start_pos: usize,
    to: usize,
    kind: NodeKind,
    level: Option<u8>,
) -> Option<(Node, Selection, Option<Vec<Mark>>)> {
    let r = resolve(doc, start_pos);
    let parent = r.node(-1)?;
    let idx = r.index(r.depth().checked_sub(1)?);
    let idx_after = r.index_after(r.depth().checked_sub(1)?);
    if !commands::can_replace_with_rule(parent, idx, idx_after, kind) {
        return None;
    }
    let mut new_doc = doc.clone();
    delete_range(&mut new_doc, start_pos, to);
    let r2 = resolve(&new_doc, start_pos.min(new_doc.content_size()));
    if !r2.parent().is_textblock() {
        return None;
    }
    let block_path = r2.path_to_node(r2.depth());
    let block_node = r2.parent().clone();
    let mut converted = if kind == NodeKind::CodeBlock {
        let mut content = Vec::new();
        for child in &block_node.content {
            if child.is_text() {
                content.push(child.clone());
            } else if child.is_inline() {
                let t = child.leaf_text().unwrap_or_default();
                if !t.is_empty() {
                    content.push(Node::text(t, child.marks.clone()));
                }
            }
        }
        Node::code_block(None, content)
    } else if kind == NodeKind::Heading {
        Node::heading(level.unwrap_or(1), block_node.content.clone())
    } else {
        Node::paragraph(block_node.content.clone())
    };
    converted.row_kind = block_node.row_kind;
    let block_before = commands::path_before_pub(&new_doc, &block_path);
    splice_range(
        &mut new_doc,
        block_before,
        block_before + block_node.node_size(),
        &Frag::Blocks(vec![converted]),
    );
    let pos = start_pos.min(new_doc.content_size());
    let pos = selection_near(&new_doc, pos, 1);
    Some((new_doc, Selection::cursor(pos), None))
}

enum WrapKind {
    Blockquote,
    List(NodeKind, i64),
}

fn rule_wrap(
    doc: &Node,
    start_pos: usize,
    to: usize,
    kind: WrapKind,
    join_before: bool,
) -> Option<(Node, Selection, Option<Vec<Mark>>)> {
    let mut new_doc = doc.clone();
    delete_range(&mut new_doc, start_pos, to);
    let pos = start_pos.min(new_doc.content_size());
    let (new_pos, _) = wrap_block_at(&mut new_doc, pos, kind, join_before)?;
    Some((new_doc, Selection::cursor(new_pos), None))
}

/// Wrap the block range at `pos` in a wrapper. Returns
/// `(new caretcandidate position, wrapped first block content start)`.
fn wrap_block_at(
    doc: &mut Node,
    pos: usize,
    kind: WrapKind,
    join_before: bool,
) -> Option<(usize, usize)> {
    let range = commands::block_range_pub(doc, pos, pos)?;
    let (range_start, range_end, parent_path, start_index, end_index, depth) = (
        range.start,
        range.end,
        range.parent_path.clone(),
        range.start_index,
        range.end_index,
        range.depth,
    );
    let parent_content_start = commands::content_start_of_path_pub(doc, &parent_path);
    let offset_in_block = pos.saturating_sub(range_start + 1);
    let selected_blocks: Vec<Node> = {
        let r = resolve(doc, pos);
        let parent = r.node(depth as isize)?.clone();
        parent.content.get(start_index..end_index)?.to_vec()
    };
    if selected_blocks.is_empty() {
        return None;
    }
    let (wrapper, wrapper_kind, inner_depth) = match kind {
        WrapKind::Blockquote => {
            if !commands::can_replace_with_rule(
                resolve(doc, pos).node(-1).unwrap_or(doc),
                start_index,
                end_index,
                NodeKind::Blockquote,
            ) && !commands::can_replace_with_rule(
                resolve(doc, pos).node(depth as isize)?,
                start_index,
                end_index,
                NodeKind::Blockquote,
            ) {
                return None;
            }
            (
                Node::blockquote(selected_blocks.clone()),
                NodeKind::Blockquote,
                1usize,
            )
        }
        WrapKind::List(list_kind, order) => {
            let parent = resolve(doc, pos).node(depth as isize)?.clone();
            if !commands::can_replace_with_rule(&parent, start_index, end_index, list_kind) {
                return None;
            }
            let item = Node::list_item(None, selected_blocks.clone());
            let list = if list_kind == NodeKind::OrderedList {
                Node::ordered_list(order, vec![item])
            } else {
                Node::bullet_list(vec![item])
            };
            (list, list_kind, 2usize)
        }
    };
    let _ = range_end;
    let parent = node_mut_at_path(doc, &parent_path)?;
    let old_prev = if join_before && start_index > 0 {
        let prev = &parent.content[start_index - 1];
        if prev.kind == wrapper_kind {
            Some((prev.clone(), prev.content_size()))
        } else {
            None
        }
    } else {
        None
    };
    let first_block_content_start;
    if let Some((old_prev_node, _old_prev_size)) = old_prev {
        let prev_index = start_index - 1;
        let prev_before = parent_content_start
            + parent.content[..prev_index]
                .iter()
                .map(|n| n.node_size())
                .sum::<usize>();
        let prev_content_size_before = old_prev_node.content_size();
        // Merge wrapper's children into the previous node.
        let mut merged = old_prev_node;
        merged.content.extend(wrapper.content.clone());
        parent.content[prev_index] = merged;
        parent.content.drain(start_index..end_index);
        first_block_content_start = match kind {
            WrapKind::Blockquote => prev_before + 2 + prev_content_size_before,
            WrapKind::List(_, _) => prev_before + 4 + prev_content_size_before,
        };
        let _ = inner_depth;
    } else {
        let wrapper_before = parent_content_start
            + parent.content[..start_index]
                .iter()
                .map(|n| n.node_size())
                .sum::<usize>();
        parent.content.splice(start_index..end_index, [wrapper]);
        first_block_content_start = match kind {
            WrapKind::Blockquote => wrapper_before + 2,
            WrapKind::List(_, _) => wrapper_before + 3,
        };
    }
    Some((
        first_block_content_start + offset_in_block,
        first_block_content_start,
    ))
}

fn rule_mark(
    doc: &Node,
    stored_marks: &Option<Vec<Mark>>,
    start_pos: usize,
    to: usize,
    content: &str,
    mark: Mark,
) -> Option<(Node, Selection, Option<Vec<Mark>>)> {
    if content.is_empty() {
        return None;
    }
    let base = stored_marks
        .clone()
        .unwrap_or_else(|| resolve(doc, start_pos).marks());
    let kind = mark.kind();
    let mut base_marks: Vec<Mark> = base
        .into_iter()
        .filter(|m| m.kind() != kind && !matches!(m.kind(), MarkKind::Removed | MarkKind::Comment))
        .collect();
    // Normalize base marks.
    base_marks.sort_by_key(|m| m.rank());
    let mut marks = base_marks.clone();
    add_mark_to_set(&mut marks, mark);
    let mut new_doc = doc.clone();
    splice_range(
        &mut new_doc,
        start_pos,
        to,
        &Frag::Inline(vec![Node::text(content.to_string(), marks)]),
    );
    let pos = (start_pos + utf16_len(content)).min(new_doc.content_size());
    let near = selection_near(&new_doc, pos, -1);
    Some((new_doc, Selection::cursor(near), Some(base_marks)))
}

fn rule_task_list(
    doc: &Node,
    start_pos: usize,
    to: usize,
    checked_char: &str,
) -> Option<(Node, Selection, Option<Vec<Mark>>)> {
    let mut new_doc = doc.clone();
    delete_range(&mut new_doc, start_pos, to);
    let pos = start_pos.min(new_doc.content_size());
    let r = resolve(&new_doc, pos);
    let mut item_pos;
    if r.node(-1).map(|n| n.kind) != Some(NodeKind::ListItem) {
        let (new_pos, _) = wrap_block_at(
            &mut new_doc,
            pos,
            WrapKind::List(NodeKind::BulletList, 1),
            false,
        )?;
        item_pos = new_pos;
    } else {
        item_pos = pos;
    }
    let rp = resolve(&new_doc, item_pos);
    let mut item_path = None;
    for d in (1..=rp.depth()).rev() {
        if rp.node(d as isize).map(|n| n.kind) == Some(NodeKind::ListItem) {
            item_path = Some(rp.path_to_node(d));
            break;
        }
    }
    let path = item_path?;
    let checked = checked_char.eq_ignore_ascii_case("x");
    if let Some(item) = node_mut_at_path(&mut new_doc, &path) {
        item.checked = Some(checked);
    }
    let near = selection_near(&new_doc, item_pos, 1);
    let _ = &mut item_pos;
    Some((new_doc, Selection::cursor(near), None))
}

fn rule_divider(
    doc: &Node,
    start_pos: usize,
    to: usize,
) -> Option<(Node, Selection, Option<Vec<Mark>>)> {
    // Resolve against the pre-delete document (as the JS rule does).
    let r0 = resolve(doc, start_pos);
    if r0.depth() != 1 || r0.parent().kind != NodeKind::Paragraph {
        return None;
    }
    let before = r0.before(1);
    let mut new_doc = doc.clone();
    delete_range(&mut new_doc, start_pos, to);
    let size = resolve(&new_doc, before)
        .node_after()
        .map(|n| n.node_size())
        .unwrap_or(2);
    splice_range(
        &mut new_doc,
        before,
        before + size,
        &Frag::Blocks(vec![Node::hr(), Node::empty_paragraph()]),
    );
    let target = (before + 2).min(new_doc.content_size());
    let near = selection_near(&new_doc, target, 1);
    Some((new_doc, Selection::cursor(near), None))
}

// ---------------------------------------------------------------------------
// Keyboard handling
// ---------------------------------------------------------------------------

// ---------------------------------------------------------------------------
// Block schema helpers for the ProseMirror baseKeymap delete commands
// ---------------------------------------------------------------------------

const BLOCK_KINDS: [NodeKind; 8] = [
    NodeKind::Paragraph,
    NodeKind::Heading,
    NodeKind::Blockquote,
    NodeKind::BulletList,
    NodeKind::OrderedList,
    NodeKind::CodeBlock,
    NodeKind::Hr,
    NodeKind::Table,
];
const INLINE_KINDS: [NodeKind; 4] = [
    NodeKind::Text,
    NodeKind::HardBreak,
    NodeKind::Equation,
    NodeKind::Image,
];

fn is_block_group(kind: NodeKind) -> bool {
    BLOCK_KINDS.contains(&kind)
}

fn is_inline_group(kind: NodeKind) -> bool {
    INLINE_KINDS.contains(&kind)
}

fn is_isolating(kind: NodeKind) -> bool {
    matches!(
        kind,
        NodeKind::Table | NodeKind::TableCell | NodeKind::TableHeader
    )
}

fn allowed_first(kind: NodeKind) -> &'static [NodeKind] {
    match kind {
        NodeKind::Doc | NodeKind::Blockquote => &BLOCK_KINDS,
        NodeKind::BulletList | NodeKind::OrderedList => &[NodeKind::ListItem],
        NodeKind::ListItem => &[NodeKind::Paragraph],
        NodeKind::CodeBlock => &[NodeKind::Text],
        NodeKind::Paragraph | NodeKind::Heading => &INLINE_KINDS,
        NodeKind::Table => &[NodeKind::TableRow],
        NodeKind::TableRow => &[NodeKind::TableCell, NodeKind::TableHeader],
        NodeKind::TableCell | NodeKind::TableHeader => &[NodeKind::Paragraph],
        _ => &[],
    }
}

fn compatible_content(a: NodeKind, b: NodeKind) -> bool {
    if a == b {
        return true;
    }
    let first = allowed_first(a);
    let second = allowed_first(b);
    first.iter().any(|kind| second.contains(kind))
}

/// Whether `children` is a valid content sequence for a node of `kind`.
fn content_valid_refs(kind: NodeKind, children: &[&Node]) -> bool {
    match kind {
        NodeKind::Doc | NodeKind::Blockquote => {
            !children.is_empty() && children.iter().all(|c| is_block_group(c.kind))
        }
        NodeKind::BulletList | NodeKind::OrderedList => {
            !children.is_empty() && children.iter().all(|c| c.kind == NodeKind::ListItem)
        }
        NodeKind::ListItem => {
            !children.is_empty()
                && children[0].kind == NodeKind::Paragraph
                && children[1..].iter().all(|c| is_block_group(c.kind))
        }
        NodeKind::CodeBlock => children.iter().all(|c| c.kind == NodeKind::Text),
        NodeKind::Table => {
            !children.is_empty() && children.iter().all(|c| c.kind == NodeKind::TableRow)
        }
        NodeKind::TableRow => children
            .iter()
            .all(|c| matches!(c.kind, NodeKind::TableCell | NodeKind::TableHeader)),
        NodeKind::TableCell | NodeKind::TableHeader => {
            children.len() == 1 && children[0].kind == NodeKind::Paragraph
        }
        NodeKind::Paragraph | NodeKind::Heading => {
            children.iter().all(|c| is_inline_group(c.kind))
        }
        _ => children.is_empty(),
    }
}

fn content_valid_owned(kind: NodeKind, children: &[Node]) -> bool {
    let refs: Vec<&Node> = children.iter().collect();
    content_valid_refs(kind, &refs)
}

fn can_replace_children(
    parent_kind: NodeKind,
    children: &[Node],
    from: usize,
    to: usize,
    replacement: &[Node],
) -> bool {
    if from > to || to > children.len() {
        return false;
    }
    let mut refs: Vec<&Node> = Vec::with_capacity(children.len() - (to - from) + replacement.len());
    refs.extend(children[..from].iter());
    refs.extend(replacement.iter());
    refs.extend(children[to..].iter());
    content_valid_refs(parent_kind, &refs)
}

fn node_can_append(a: &Node, b: &Node) -> bool {
    if a.is_leaf() {
        return false;
    }
    let mut refs: Vec<&Node> = a.content.iter().collect();
    refs.extend(b.content.iter());
    content_valid_refs(a.kind, &refs)
}

fn node_at_path<'a>(doc: &'a Node, path: &[usize]) -> Option<&'a Node> {
    let mut node = doc;
    for &index in path {
        node = node.content.get(index)?;
    }
    Some(node)
}

fn map_delete_pos(pos: usize, from: usize, to: usize) -> usize {
    if pos <= from {
        pos
    } else if pos < to {
        from
    } else {
        pos - (to - from)
    }
}

fn find_cut_before(doc: &Node, cursor_pos: usize) -> Option<usize> {
    let r = resolve(doc, cursor_pos);
    if is_isolating(r.parent().kind) {
        return None;
    }
    for i in (0..r.depth()).rev() {
        if r.index(i) > 0 {
            return Some(r.before(i + 1));
        }
        if r
            .node(i as isize)
            .map(|n| is_isolating(n.kind))
            .unwrap_or(false)
        {
            break;
        }
    }
    None
}

fn find_cut_after(doc: &Node, cursor_pos: usize) -> Option<usize> {
    let r = resolve(doc, cursor_pos);
    if is_isolating(r.parent().kind) {
        return None;
    }
    for i in (0..r.depth()).rev() {
        let node = r.node(i as isize)?;
        if r.index(i) + 1 < node.child_count() {
            return Some(r.after(i + 1));
        }
        if is_isolating(node.kind) {
            break;
        }
    }
    None
}

fn commit_with_cursor(editor: &mut Editor, new_doc: Node, pos: usize) {
    let pos = pos.min(new_doc.content_size());
    let near = selection_near(&new_doc, pos, 1);
    editor.commit_doc(new_doc, Selection::cursor(near), None, true, true);
}

/// The last textblock inside `node`, descended through last children, with
/// its path relative to `node`.
fn last_textblock(node: &Node) -> Option<(Vec<usize>, Node)> {
    if node.is_textblock() {
        return Some((Vec::new(), node.clone()));
    }
    let idx = node.content.len().checked_sub(1)?;
    let child = node.content.get(idx)?;
    let (mut path, tb) = last_textblock(child)?;
    path.insert(0, idx);
    Some((path, tb))
}

/// First textblock inside `node` reached only through single-child ancestors.
fn first_textblock_only(node: &Node) -> Option<Node> {
    let mut scan = node;
    loop {
        if scan.is_textblock() {
            return Some(scan.clone());
        }
        if scan.child_count() != 1 {
            return None;
        }
        scan = scan.first_child()?;
    }
}

fn textblock_at_start_or_end(node: &Node) -> bool {
    let mut scan = Some(node);
    while let Some(n) = scan {
        if n.is_textblock() {
            return true;
        }
        scan = n.last_child();
    }
    false
}

fn last_textblock_path_of_container(
    doc: &Node,
    container_path: &[usize],
) -> Option<(Vec<usize>, Node)> {
    let node = node_at_path(doc, container_path)?;
    let (relative, tb) = last_textblock(node)?;
    let mut path = container_path.to_vec();
    path.extend(relative);
    Some((path, tb))
}

/// Lift the first textblock at `t_path` out of the first-child wrapper chain
/// above it into the first ancestor (at depth >= min_depth) that accepts it.
fn lift_textblock(
    doc: &Node,
    t_path: &[usize],
    min_depth: usize,
    cursor_pos: usize,
) -> Option<(Node, usize)> {
    let t_node = node_at_path(doc, t_path)?;
    if !t_node.is_textblock() || t_path.is_empty() {
        return None;
    }
    let t_depth = t_path.len();
    let old_content_start = before_of_path(doc, t_path)? + 1;
    let mut candidate_depth = t_depth as isize - 2;
    while candidate_depth >= min_depth as isize && candidate_depth >= 0 {
        let d = candidate_depth as usize;
        // Every wrapper from depth d+1 down to the direct parent of T must be
        // cuttable (and not isolating).
        let mut wrappers_ok = true;
        for depth in (d + 1)..t_depth {
            let wrapper_path = &t_path[..depth];
            let wrapper = node_at_path(doc, wrapper_path)?;
            if is_isolating(wrapper.kind) {
                return None;
            }
            let cuttable = wrapper.child_count() == 1
                || can_replace_children(wrapper.kind, &wrapper.content, 0, 1, &[]);
            if !cuttable {
                wrappers_ok = false;
                break;
            }
        }
        if !wrappers_ok {
            return None;
        }
        let c_path = &t_path[..d];
        let c_node = node_at_path(doc, c_path)?;
        let child_index = t_path[d];
        // Rebuild wrappers from the innermost (direct parent of T) outward to
        // the child of the candidate container.
        let mut rebuilt: Option<Node> = None;
        for depth in ((d + 1)..t_depth).rev() {
            let wrapper = node_at_path(doc, &t_path[..depth])?;
            let chain_child_index = t_path[depth];
            let mut new_children: Vec<Node> = Vec::with_capacity(wrapper.content.len());
            if let Some(inner) = rebuilt.take() {
                new_children.push(inner);
            }
            for (i, child) in wrapper.content.iter().enumerate() {
                if i != chain_child_index {
                    new_children.push(child.clone());
                }
            }
            rebuilt = if new_children.is_empty() {
                None
            } else {
                let mut copy = wrapper.clone();
                copy.content = new_children;
                Some(copy)
            };
        }
        let mut final_children: Vec<Node> = Vec::with_capacity(c_node.content.len() + 2);
        final_children.extend(c_node.content[..child_index].iter().cloned());
        final_children.push(t_node.clone());
        if let Some(rest) = rebuilt.take() {
            final_children.push(rest);
        }
        final_children.extend(c_node.content[child_index + 1..].iter().cloned());
        if content_valid_owned(c_node.kind, &final_children) {
            let mut new_doc = doc.clone();
            let target = node_mut_at_path(&mut new_doc, c_path)?;
            target.content.splice(
                child_index..child_index + 1,
                final_children[child_index..final_children.len() - (c_node.content.len() - child_index - 1)]
                    .iter()
                    .cloned(),
            );
            let mut new_t_path = c_path.to_vec();
            new_t_path.push(child_index);
            let new_content_start = before_of_path(&new_doc, &new_t_path)? + 1;
            let new_cursor = if cursor_pos >= old_content_start
                && cursor_pos <= old_content_start + t_node.content_size()
            {
                new_content_start + (cursor_pos - old_content_start)
            } else {
                cursor_pos
            };
            return Some((new_doc, new_cursor));
        }
        candidate_depth -= 1;
    }
    None
}

/// ProseMirror's `deleteBarrier`: try to join/absorb/lift across the cut.
fn delete_barrier(
    editor: &mut Editor,
    doc: &Node,
    cut_pos: usize,
    dir: i32,
    cursor_pos: usize,
) -> bool {
    let cut = resolve(doc, cut_pos);
    let parent_depth = cut.depth();
    let parent_path = cut.path_to_node(parent_depth);
    let parent = cut.parent().clone();
    let j = cut.index(parent_depth);
    if j == 0 || j >= parent.content.len() {
        return false;
    }
    let before = parent.content[j - 1].clone();
    let after = parent.content[j].clone();
    let before_start = cut_pos.saturating_sub(before.node_size());
    let isolated = is_isolating(before.kind) || is_isolating(after.kind);
    let can_del_after = !isolated && can_replace_children(parent.kind, &parent.content, j, j + 1, &[]);

    // 1. joinMaybeClear
    if !isolated && compatible_content(before.kind, after.kind) {
        if before.content_size() == 0 && can_replace_children(parent.kind, &parent.content, j - 1, j, &[])
        {
            let mut new_doc = doc.clone();
            if let Some(target) = node_mut_at_path(&mut new_doc, &parent_path) {
                target.content.remove(j - 1);
            }
            let new_pos = map_delete_pos(cursor_pos, before_start, cut_pos);
            commit_with_cursor(editor, new_doc, new_pos);
            return true;
        }
        if can_del_after && (after.is_textblock() || node_can_append(&before, &after)) {
            let mut merged = before.clone();
            if before.kind == NodeKind::CodeBlock {
                for child in &after.content {
                    if child.is_text() {
                        merged.content.push(child.clone());
                    } else if child.is_inline() {
                        let text = child.leaf_text().unwrap_or_default();
                        if !text.is_empty() {
                            merged.content.push(Node::text(text, child.marks.clone()));
                        }
                    }
                }
            } else {
                merged.content.extend(after.content.iter().cloned());
            }
            if merged.is_textblock() {
                coalesce_inline_text(&mut merged.content);
            }
            if content_valid_owned(before.kind, &merged.content) {
                let mut new_doc = doc.clone();
                if let Some(target) = node_mut_at_path(&mut new_doc, &parent_path) {
                    target.content.splice(j - 1..j + 1, std::iter::once(merged));
                }
                let new_pos = map_delete_pos(cursor_pos, cut_pos.saturating_sub(1), cut_pos + 1);
                commit_with_cursor(editor, new_doc, new_pos);
                return true;
            }
        }
    }

    // 2. Fit `after` at the end of `before`, possibly wrapped (new list item).
    if can_del_after {
        let mut direct_children = before.content.clone();
        direct_children.push(after.clone());
        if content_valid_owned(before.kind, &direct_children) {
            let mut new_doc = doc.clone();
            let mut new_before = before.clone();
            new_before.content.push(after.clone());
            if let Some(target) = node_mut_at_path(&mut new_doc, &parent_path) {
                target.content.splice(j - 1..j + 1, std::iter::once(new_before));
            }
            let new_pos = if cursor_pos > cut_pos && cursor_pos < cut_pos + after.node_size() {
                cursor_pos - 1
            } else {
                cursor_pos
            };
            commit_with_cursor(editor, new_doc, new_pos);
            return true;
        }
        if matches!(before.kind, NodeKind::BulletList | NodeKind::OrderedList)
            && after.kind == NodeKind::Paragraph
        {
            let item = Node::list_item(None, vec![after.clone()]);
            let mut wrapped_children = before.content.clone();
            wrapped_children.push(item);
            if content_valid_owned(before.kind, &wrapped_children) {
                let mut new_doc = doc.clone();
                let mut new_before = before.clone();
                new_before
                    .content
                    .push(Node::list_item(None, vec![after.clone()]));
                if let Some(target) = node_mut_at_path(&mut new_doc, &parent_path) {
                    target.content.splice(j - 1..j + 1, std::iter::once(new_before));
                }
                let new_pos = if cursor_pos >= cut_pos + after.node_size() {
                    cursor_pos + 2
                } else {
                    cursor_pos
                };
                commit_with_cursor(editor, new_doc, new_pos);
                return true;
            }
        }
    }

    // 3. Lift `after`'s first textblock out of its wrappers.
    if !(dir > 0 && isolated) && !is_isolating(after.kind) {
        let mut path = parent_path.clone();
        path.push(j);
        let mut node = after.clone();
        while !node.is_textblock() {
            let Some(first) = node.content.first() else {
                break;
            };
            if is_isolating(node.kind) {
                break;
            }
            node = first.clone();
            path.push(0);
        }
        if node.is_textblock() && path.len() >= 2 {
            if let Some((new_doc, new_pos)) = lift_textblock(doc, &path, parent_depth, cursor_pos) {
                commit_with_cursor(editor, new_doc, new_pos);
                return true;
            }
        }
    }

    // 4. Merge `after`'s leading textblock into `before`'s trailing textblock.
    if can_del_after {
        if let Some(after_text) = first_textblock_only(&after) {
            if textblock_at_start_or_end(&before) {
                let before_path = {
                    let mut p = parent_path.clone();
                    p.push(j - 1);
                    p
                };
                if let Some((at_path, at_node)) = last_textblock_path_of_container(doc, &before_path) {
                    let old_at_size = at_node.content_size();
                    if can_replace_children(
                        at_node.kind,
                        &at_node.content,
                        at_node.content.len(),
                        at_node.content.len(),
                        &after_text.content,
                    ) {
                        let mut new_doc = doc.clone();
                        if let Some(at_mut) = node_mut_at_path(&mut new_doc, &at_path) {
                            at_mut.content.extend(after_text.content.iter().cloned());
                            coalesce_inline_text(&mut at_mut.content);
                        }
                        if let Some(parent_mut) = node_mut_at_path(&mut new_doc, &parent_path) {
                            parent_mut.content.remove(j);
                        }
                        let join_point = before_of_path(&new_doc, &at_path).unwrap_or(0) + 1 + old_at_size;
                        commit_with_cursor(editor, new_doc, join_point);
                        return true;
                    }
                }
            }
        }
    }
    false
}

/// Backspace at the start of a top-level textblock: merge its inline content
/// into the previous top-level textblock, remove the current block, and put
/// the caret at the join point. For an empty current block the join point is
/// simply the end of the previous block.
fn merge_top_level_textblock_backward(editor: &mut Editor, cursor_pos: usize) -> bool {
    let doc = editor.state.doc.clone();
    let r = resolve(&doc, cursor_pos);
    if r.depth() != 1 || !r.parent().is_textblock() || r.parent_offset() != 0 {
        return false;
    }
    let index = r.index(0);
    if index == 0 {
        return false;
    }
    let Some(previous) = doc.content.get(index - 1) else {
        return false;
    };
    if !previous.is_textblock() {
        return false;
    }
    let current = &doc.content[index];
    let mut merged_content = previous.content.clone();
    merged_content.extend(current.content.iter().cloned());
    if !content_valid_owned(previous.kind, &merged_content) {
        return false;
    }
    let join_point = before_of_path(&doc, &[index - 1]).unwrap_or(0) + 1 + previous.content_size();
    let mut new_doc = doc.clone();
    if let Some(target) = node_mut_at_path(&mut new_doc, &[index - 1]) {
        target.content = merged_content;
        coalesce_inline_text(&mut target.content);
    }
    if let Some(parent) = node_mut_at_path(&mut new_doc, &[]) {
        parent.content.remove(index);
    }
    commit_with_cursor(editor, new_doc, join_point);
    true
}

fn join_backward(editor: &mut Editor, cursor_pos: usize) -> bool {
    let doc = editor.state.doc.clone();
    let r = resolve(&doc, cursor_pos);
    if r.depth() == 0 || !r.parent().is_textblock() || r.parent_offset() != 0 {
        return false;
    }
    if merge_top_level_textblock_backward(editor, cursor_pos) {
        return true;
    }
    if let Some(cut_pos) = find_cut_before(&doc, cursor_pos) {
        if delete_barrier(editor, &doc, cut_pos, -1, cursor_pos) {
            return true;
        }
        // Empty current block: delete it and put the cursor at the end of the
        // previous textblock (or select the previous block).
        if r.parent().content_size() == 0 {
            let cut = resolve(&doc, cut_pos);
            let parent = cut.parent();
            let before = parent.content.get(cut.index(cut.depth()).saturating_sub(1));
            if let Some(before) = before {
                if textblock_at_start_or_end(before) || !before.is_textblock() && before.is_leaf() {
                    let mut depth = r.depth();
                    loop {
                        let node_path = r.path_to_node(depth);
                        let parent_depth = depth.saturating_sub(1);
                        let parent_path = if parent_depth == 0 {
                            Vec::new()
                        } else {
                            r.path_to_node(parent_depth)
                        };
                        let parent_node = match node_at_path(&doc, &parent_path) {
                            Some(n) => n,
                            None => break,
                        };
                        let child_idx = node_path.last().copied().unwrap_or(0);
                        let this_path = r.path_to_node(depth);
                        let this_node = match node_at_path(&doc, &this_path) {
                            Some(n) => n,
                            None => break,
                        };
                        if can_replace_children(parent_node.kind, &parent_node.content, child_idx, child_idx + 1, &[]) {
                            let node_start = before_of_path(&doc, &this_path).unwrap_or(0);
                            let node_end = node_start + this_node.node_size();
                            let mut new_doc = doc.clone();
                            if let Some(target) = node_mut_at_path(&mut new_doc, &parent_path) {
                                target.content.remove(child_idx);
                            }
                            let new_pos = if textblock_at_start_or_end(before) {
                                let before_path = {
                                    let mut p = parent_path.clone();
                                    if child_idx > 0 { p.push(child_idx - 1); }
                                    p
                                };
                                last_textblock_path_of_container(&new_doc, &before_path)
                                    .map(|(p, tb)| before_of_path(&new_doc, &p).unwrap_or(0) + 1 + tb.content_size())
                                    .unwrap_or_else(|| map_delete_pos(cursor_pos, node_start, node_end))
                            } else {
                                // select the previous block
                                let before_path = {
                                    let mut p = parent_path.clone();
                                    if child_idx > 0 { p.push(child_idx - 1); }
                                    p
                                };
                                if let Some(start) = before_of_path(&new_doc, &before_path) {
                                    let size = node_at_path(&new_doc, &before_path).map(|n| n.node_size()).unwrap_or(0);
                                    editor.commit_doc(new_doc, Selection::from_to(start, start + size), None, true, true);
                                    return true;
                                }
                                map_delete_pos(cursor_pos, node_start, node_end)
                            };
                            commit_with_cursor(editor, new_doc, new_pos);
                            return true;
                        }
                        if depth == 1 || r.node(depth as isize - 2).map(|n| n.child_count() > 1).unwrap_or(false) {
                            break;
                        }
                        depth -= 1;
                    }
                }
            }
        }
        // Atom before this textblock.
        let cut = resolve(&doc, cut_pos);
        if cut.index(cut.depth()) > 0 {
            if let Some(before) = cut.parent().content.get(cut.index(cut.depth()) - 1) {
                if before.kind.is_atom() && cut.depth() + 1 == r.depth() {
                    let from = cut_pos.saturating_sub(before.node_size());
                    let mut new_doc = doc.clone();
                    delete_range(&mut new_doc, from, cut_pos);
                    let new_pos = map_delete_pos(cursor_pos, from, cut_pos);
                    commit_with_cursor(editor, new_doc, new_pos);
                    return true;
                }
            }
        }
        // Select the selectable node before this textblock.
        let cut = resolve(&doc, cut_pos);
        if cut.index(cut.depth()) > 0 {
            if let Some(before) = cut.parent().content.get(cut.index(cut.depth()) - 1) {
                let start = cut_pos.saturating_sub(before.node_size());
                editor.set_selection(start, cut_pos);
                editor.commit_selection(editor.state.selection, None);
                return true;
            }
        }
    } else {
        // Nothing before this block: lift out of enclosing wrappers.
        let t_path = r.path_to_node(r.depth());
        if let Some((new_doc, new_pos)) = lift_textblock(&doc, &t_path, 0, cursor_pos) {
            commit_with_cursor(editor, new_doc, new_pos);
            return true;
        }
    }
    false
}

fn join_forward(editor: &mut Editor, cursor_pos: usize) -> bool {
    let doc = editor.state.doc.clone();
    let r = resolve(&doc, cursor_pos);
    if r.depth() == 0 || !r.parent().is_textblock() || r.parent_offset() != r.parent().content_size() {
        return false;
    }
    if let Some(cut_pos) = find_cut_after(&doc, cursor_pos) {
        if delete_barrier(editor, &doc, cut_pos, 1, cursor_pos) {
            return true;
        }
        let cut = resolve(&doc, cut_pos);
        let after = cut.parent().content.get(cut.index(cut.depth())).cloned();
        // Empty current textblock: delete it and select the start of `after`.
        if r.parent().content_size() == 0 {
            if let Some(next) = after.as_ref() {
                let cuts = textblock_at_start_or_end(next) || next.is_leaf();
                if cuts {
                    let this_path = r.path_to_node(r.depth());
                    let this_node = node_at_path(&doc, &this_path).cloned();
                    let parent_path = if r.depth() <= 1 { Vec::new() } else { r.path_to_node(r.depth() - 1) };
                    let parent_node = node_at_path(&doc, &parent_path).cloned();
                    if let (Some(this_node), Some(parent_node)) = (this_node, parent_node) {
                        let child_idx = this_path.last().copied().unwrap_or(0);
                        if can_replace_children(parent_node.kind, &parent_node.content, child_idx, child_idx + 1, &[]) {
                            let node_start = before_of_path(&doc, &this_path).unwrap_or(0);
                            let node_end = node_start + this_node.node_size();
                            let mut new_doc = doc.clone();
                            if let Some(target) = node_mut_at_path(&mut new_doc, &parent_path) {
                                target.content.remove(child_idx);
                            }
                            let new_pos = if textblock_at_start_or_end(next) {
                                // Find start of the next textblock's content after deletion.
                                let next_path_in_new = {
                                    let cut_new = resolve(&new_doc, node_start);
                                    let mut p = cut_new.path_to_node(cut_new.depth());
                                    p.push(cut_new.index(cut_new.depth()));
                                    let next_node = cut_new.parent().content.get(cut_new.index(cut_new.depth()));
                                    match next_node {
                                        Some(n) if n.is_textblock() => Some(p),
                                        Some(n) => {
                                            let mut q = p.clone();
                                            let mut scan = n;
                                            while !scan.is_textblock() {
                                                if let Some(first) = scan.content.first() {
                                                    q.push(0);
                                                    scan = first;
                                                } else { break; }
                                            }
                                            Some(q)
                                        }
                                        None => None,
                                    }
                                };
                                next_path_in_new
                                    .and_then(|p| before_of_path(&new_doc, &p).map(|b| b + 1))
                                    .unwrap_or_else(|| map_delete_pos(cursor_pos, node_start, node_end))
                            } else {
                                map_delete_pos(cursor_pos, node_start, node_end)
                            };
                            commit_with_cursor(editor, new_doc, new_pos);
                            return true;
                        }
                    }
                }
            }
        }
        // Atom after this textblock.
        if let Some(after) = after.as_ref() {
            if after.kind.is_atom() && cut.depth() + 1 == r.depth() {
                let to = cut_pos + after.node_size();
                let mut new_doc = doc.clone();
                delete_range(&mut new_doc, cut_pos, to);
                let new_pos = map_delete_pos(cursor_pos, cut_pos, to);
                commit_with_cursor(editor, new_doc, new_pos);
                return true;
            }
        }
        // Select the node after this textblock.
        if let Some(after) = after.as_ref() {
            let to = cut_pos + after.node_size();
            editor.set_selection(cut_pos, to);
            editor.commit_selection(editor.state.selection, None);
            return true;
        }
    }
    false
}


fn shared_depth(rf: &crate::pos::ResolvedPos<'_>, rt: &crate::pos::ResolvedPos<'_>) -> usize {
    let mut max = rf.depth().min(rt.depth());
    while max > 0 && rf.path_to_node(max) != rt.path_to_node(max) {
        max -= 1;
    }
    max
}

fn empty_content_valid(kind: NodeKind) -> bool {
    content_valid_refs(kind, &[])
}

fn can_replace_indices(
    parent: &Node,
    from: usize,
    to: usize,
) -> bool {
    can_replace_children(parent.kind, &parent.content, from, to, &[])
}

/// Port of ProseMirror's `deleteRange` expansion (prosemirror-transform).
fn expand_delete_range(doc: &Node, from: usize, to: usize) -> (usize, usize) {
    let mut rf = resolve(doc, from);
    let mut rt = resolve(doc, to);
    let mut f = from;
    let mut t = to;
    if rf.parent().is_textblock()
        && rt.parent().is_textblock()
        && rf.start(rf.depth()) != rt.start(rt.depth())
        && rf.parent_offset() == 0
        && rt.parent_offset() == 0
    {
        let shared = shared_depth(&rf, &rt);
        let mut isolated = false;
        for d in (shared + 1)..=rf.depth() {
            if rf.node(d as isize).map(|n| is_isolating(n.kind)).unwrap_or(false) {
                isolated = true;
            }
        }
        for d in (shared + 1)..=rt.depth() {
            if rt.node(d as isize).map(|n| is_isolating(n.kind)).unwrap_or(false) {
                isolated = true;
            }
        }
        if !isolated {
            for d in (1..=rf.depth()).rev() {
                if f == rf.start(d) {
                    f = rf.before(d);
                } else {
                    break;
                }
            }
            for d in (1..=rt.depth()).rev() {
                if t == rt.start(d) {
                    t = rt.before(d);
                } else {
                    break;
                }
            }
            rf = resolve(doc, f);
            rt = resolve(doc, t);
        }
    }
    let min_depth = rf.depth().min(rt.depth());
    let mut covered: Vec<usize> = Vec::new();
    for d in (0..=min_depth).rev() {
        let start = rf.start(d);
        let outside = start < rf.pos.saturating_sub(rf.depth() - d)
            || rt.end(d) > rt.pos + (rt.depth() - d)
            || rf.node(d as isize).map(|n| is_isolating(n.kind)).unwrap_or(false)
            || rt.node(d as isize).map(|n| is_isolating(n.kind)).unwrap_or(false);
        if outside {
            break;
        }
        let same_start = start == rt.start(d);
        let textblocks_aligned = d == rf.depth()
            && d == rt.depth()
            && rf.parent().is_textblock()
            && rt.parent().is_textblock()
            && d > 0
            && rt.start(d - 1) + 1 == start;
        if same_start || textblocks_aligned {
            covered.push(d);
        }
    }
    for (i, depth) in covered.iter().enumerate() {
        let last = i + 1 == covered.len();
        let valid_end = rf
            .node(*depth as isize)
            .map(|n| empty_content_valid(n.kind))
            .unwrap_or(false);
        if (last && *depth == 0) || valid_end {
            return (rf.start(*depth), rt.end(*depth));
        }
        if *depth > 0 {
            let parent = rf.node((*depth - 1) as isize);
            if let Some(parent) = parent {
                if last
                    || can_replace_indices(
                        parent,
                        rf.index(*depth - 1),
                        rt.index_after(*depth - 1),
                    )
                {
                    return (rf.before(*depth), rt.after(*depth));
                }
            }
        }
    }
    let limit = rf.depth().min(rt.depth());
    for d in 1..=limit {
        let aligned_from = f >= rf.start(d) && f - rf.start(d) == rf.depth() - d;
        let spans_end = t > rf.end(d);
        let end_not_deep = rt.end(d) >= t && rt.end(d) - t != rt.depth() - d;
        if aligned_from
            && spans_end
            && end_not_deep
            && rf.start(d - 1) == rt.start(d - 1)
        {
            if let Some(parent) = rf.node((d - 1) as isize) {
                if can_replace_indices(parent, rf.index(d - 1), rt.index(d - 1)) {
                    return (rf.before(d), t);
                }
            }
        }
    }
    (f, t)
}

fn add_node_merged(out: &mut Vec<Node>, child: Node) {
    if child.is_text() {
        if let Some(last) = out.last_mut() {
            if last.is_text() && last.marks == child.marks {
                let mut combined = last.clone();
                combined.text.push_str(&child.text);
                *last = combined;
                return;
            }
        }
    }
    out.push(child);
}

fn coalesce_inline_text(children: &mut Vec<Node>) {
    let mut out: Vec<Node> = Vec::with_capacity(children.len());
    for child in children.drain(..) {
        add_node_merged(&mut out, child);
    }
    *children = out;
}

fn cut_textblock_inline(node: &Node, from: usize, to: usize) -> Vec<Node> {
    let mut out = Vec::new();
    let size = node.content_size();
    let from = from.min(size);
    let to = to.min(size).max(from);
    let mut acc = 0usize;
    for child in &node.content {
        let child_size = child.node_size();
        let cs = acc;
        let ce = acc + child_size;
        acc = ce;
        if ce <= from || cs >= to {
            continue;
        }
        if cs >= from && ce <= to {
            add_node_merged(&mut out, child.clone());
            continue;
        }
        if child.is_text() {
            let local_from = from.saturating_sub(cs).min(child_size);
            let local_to = to.saturating_sub(cs).min(child_size);
            let text = utf16_slice(&child.text, local_from, local_to);
            if !text.is_empty() {
                add_node_merged(&mut out, Node::text(text, child.marks.clone()));
            }
        }
    }
    out
}

fn content_cut(node: &Node, from: usize, to: usize) -> Vec<Node> {
    let size = node.content_size();
    let from = from.min(size);
    let to = to.min(size).max(from);
    if node.is_textblock() {
        return cut_textblock_inline(node, from, to);
    }
    let mut out = Vec::new();
    let mut acc = 0usize;
    for child in &node.content {
        let child_size = child.node_size();
        let cs = acc;
        let ce = acc + child_size;
        acc = ce;
        if ce <= from || cs >= to {
            continue;
        }
        if cs >= from && ce <= to {
            add_node_merged(&mut out, child.clone());
            continue;
        }
        let local_from = from.saturating_sub(cs).min(child_size);
        let local_to = to.saturating_sub(cs).min(child_size);
        let (left, right) = split_node_at_content(child, local_from);
        let (mid, _tail) = split_node_at_content(&right, local_to.saturating_sub(local_from));
        let keep = |n: &Node| -> bool {
            if n.is_textblock() {
                n.content_size() > 0
            } else {
                !n.content.is_empty()
            }
        };
        if local_from == 0 && keep(&left) {
            add_node_merged(&mut out, left);
        }
        if keep(&mid) {
            add_node_merged(&mut out, mid);
        }
    }
    out
}

fn add_range_prefix(
    rf: &crate::pos::ResolvedPos<'_>,
    depth: usize,
    out: &mut Vec<Node>,
) -> Option<()> {
    let node = rf.node(depth as isize)?.clone();
    if rf.depth() == depth {
        for child in content_cut(&node, 0, rf.parent_offset()) {
            add_node_merged(out, child);
        }
    } else if rf.depth() > depth {
        let end = rf.index(depth).min(node.content.len());
        for child in node.content.iter().take(end) {
            add_node_merged(out, child.clone());
        }
    }
    Some(())
}

fn add_range_suffix(
    rt: &crate::pos::ResolvedPos<'_>,
    depth: usize,
    out: &mut Vec<Node>,
) -> Option<()> {
    let node = rt.node(depth as isize)?.clone();
    if rt.depth() == depth {
        for child in content_cut(&node, rt.parent_offset(), node.content_size()) {
            add_node_merged(out, child);
        }
    } else if rt.depth() > depth {
        let start = rt.index(depth).saturating_add(1).min(node.content.len());
        for child in node.content.iter().skip(start) {
            add_node_merged(out, child.clone());
        }
    }
    Some(())
}

fn close_node(node: &Node, content: Vec<Node>) -> Option<Node> {
    if content_valid_owned(node.kind, &content) {
        let mut copy = node.clone();
        copy.content = content;
        return Some(copy);
    }
    if node.kind == NodeKind::Doc && content.is_empty() {
        return Some(Node::doc(vec![Node::empty_paragraph()]));
    }
    None
}

fn replace_two_way(
    rf: &crate::pos::ResolvedPos<'_>,
    rt: &crate::pos::ResolvedPos<'_>,
    depth: usize,
) -> Option<Vec<Node>> {
    let mut out = Vec::new();
    add_range_prefix(rf, depth, &mut out)?;
    if rf.depth() > depth {
        if depth + 1 > rt.depth() {
            return None;
        }
        let left = rf.node((depth + 1) as isize)?.clone();
        let right = rt.node((depth + 1) as isize)?;
        if !compatible_content(left.kind, right.kind) {
            return None;
        }
        let inner = replace_two_way(rf, rt, depth + 1)?;
        let closed = close_node(&left, inner)?;
        add_node_merged(&mut out, closed);
    }
    add_range_suffix(rt, depth, &mut out)?;
    Some(out)
}

fn replace_outer_empty(
    rf: &crate::pos::ResolvedPos<'_>,
    rt: &crate::pos::ResolvedPos<'_>,
    depth: usize,
) -> Option<Node> {
    let node = rf.node(depth as isize)?.clone();
    let index = rf.index(depth);
    if index == rt.index(depth) && depth < rf.depth() && depth < rt.depth() {
        let inner = replace_outer_empty(rf, rt, depth + 1)?;
        let mut copy = node;
        if index < copy.content.len() {
            copy.content[index] = inner;
        }
        return Some(copy);
    }
    let content = replace_two_way(rf, rt, depth)?;
    close_node(&node, content)
}

fn replace_empty_doc(doc: &Node, from: usize, to: usize) -> Option<Node> {
    if to <= from {
        return None;
    }
    let rf = resolve(doc, from);
    let rt = resolve(doc, to);
    replace_outer_empty(&rf, &rt, 0)
}

fn table_context_at(
    doc: &Node,
    pos: usize,
) -> Option<(Vec<usize>, Node, Option<Vec<usize>>)> {
    let r = resolve(doc, pos);
    let mut table_depth = None;
    for d in 1..=r.depth() {
        if let Some(node) = r.node(d as isize) {
            if node.kind == NodeKind::Table {
                table_depth = Some(d);
                break;
            }
        }
    }
    let depth = table_depth?;
    let table_path = r.path_to_node(depth);
    let table = node_at_path(doc, &table_path)?.clone();
    let mut cell_path = None;
    for d in (depth + 1)..=r.depth() {
        if let Some(node) = r.node(d as isize) {
            if matches!(node.kind, NodeKind::TableCell | NodeKind::TableHeader) {
                cell_path = Some(r.path_to_node(d));
                break;
            }
        }
    }
    Some((table_path, table, cell_path))
}

fn delete_range_plain_in_doc(doc: &Node, from: usize, to: usize) -> Option<Node> {
    if from >= to {
        return Some(doc.clone());
    }
    let (eff_from, eff_to) = expand_delete_range(doc, from, to);
    if let Some(new_doc) = replace_empty_doc(doc, eff_from, eff_to) {
        return Some(new_doc);
    }
    let mut new_doc = doc.clone();
    delete_range(&mut new_doc, eff_from, eff_to);
    Some(new_doc)
}

fn clear_table_cells_in_doc(
    doc: &Node,
    table_path: &[usize],
    from: usize,
    to: usize,
) -> Option<(Node, usize)> {
    let old_size = doc.content_size();
    let mut new_doc = doc.clone();
    let mut edits: Vec<(Vec<usize>, usize, usize)> = Vec::new();
    fn collect_cells(
        doc: &Node,
        path: &[usize],
        from: usize,
        to: usize,
        edits: &mut Vec<(Vec<usize>, usize, usize)>,
    ) {
        let Some(node) = node_at_path(doc, path) else { return; };
        if node.is_textblock() {
            let content_start = before_of_path(doc, path).unwrap_or(0) + 1;
            let content_end = content_start + node.content_size();
            let local_from = from.max(content_start).saturating_sub(content_start);
            let local_to = to.min(content_end).saturating_sub(content_start);
            if local_to > local_from {
                edits.push((path.to_vec(), local_from, local_to));
            }
            return;
        }
        for (i, _) in node.content.iter().enumerate() {
            let mut child_path = path.to_vec();
            child_path.push(i);
            collect_cells(doc, &child_path, from, to, edits);
        }
    }
    collect_cells(doc, table_path, from, to, &mut edits);
    for (path, local_from, local_to) in edits {
        let node = node_mut_at_path(&mut new_doc, &path)?;
        let size = node.content_size();
        let mut out = cut_textblock_inline(node, 0, local_from);
        let tail = cut_textblock_inline(node, local_to.min(size), size);
        for child in tail {
            add_node_merged(&mut out, child);
        }
        node.content = out;
    }
    let delta = old_size.saturating_sub(new_doc.content_size());
    Some((new_doc, delta))
}

/// Deleting a selection that touches table cells keeps the table structure:
/// selected cell text is cleared, and any selected content outside the table
/// is removed separately.
fn delete_table_cell_selection(editor: &mut Editor, from: usize, to: usize) -> bool {
    if to <= from {
        return false;
    }
    let doc = editor.state.doc.clone();
    let from_ctx = table_context_at(&doc, from);
    let to_ctx = table_context_at(&doc, to);
    let (table_path, clear_cells, right_outside, left_outside) = match (&from_ctx, &to_ctx) {
        (Some((path_a, _, cell_a)), Some((path_b, _, cell_b))) => {
            if path_a != path_b {
                return false;
            }
            if cell_a == cell_b {
                return false;
            }
            (path_a.clone(), true, None, None)
        }
        (Some((path, _, _)), None) => {
            let table = node_at_path(&doc, path).cloned().unwrap_or_else(|| doc.clone());
            let table_start = before_of_path(&doc, path).unwrap_or(0);
            let table_end = table_start + table.node_size();
            (path.clone(), true, if to > table_end { Some((table_end, to)) } else { None }, None)
        }
        (None, Some((path, _, _))) => {
            let table_start = before_of_path(&doc, path).unwrap_or(0);
            (path.clone(), true, None, if from < table_start { Some((from, table_start)) } else { None })
        }
        _ => return false,
    };
    if !clear_cells {
        return false;
    }
    let Some((mut new_doc, delta)) = clear_table_cells_in_doc(&doc, &table_path, from, to) else {
        return false;
    };
    if let Some((rf, rt)) = right_outside {
        let nf = rf.saturating_sub(delta);
        let nt = rt.saturating_sub(delta);
        if let Some(next) = delete_range_plain_in_doc(&new_doc, nf, nt) {
            new_doc = next;
        }
    }
    if let Some((lf, lt)) = left_outside {
        if let Some(next) = delete_range_plain_in_doc(&new_doc, lf, lt) {
            new_doc = next;
        }
    }
    commit_with_cursor(editor, new_doc, from);
    true
}

/// ProseMirror keymap `deleteSelection`: expand the covered nodes, then
/// replace the range with an empty slice using the model replace algorithm.
fn delete_selection_editable(editor: &mut Editor, from: usize, to: usize) -> bool {
    if delete_table_cell_selection(editor, from, to) {
        return true;
    }
    let doc = editor.state.doc.clone();
    let (eff_from, eff_to) = expand_delete_range(&doc, from, to);
    if let Some(new_doc) = replace_empty_doc(&doc, eff_from, eff_to) {
        let mapped = map_delete_pos(from, eff_from, eff_to);
        commit_with_cursor(editor, new_doc, mapped);
        return true;
    }
    editor.delete_range_editable(from, to)
}

fn base_backspace(editor: &mut Editor, forward: bool) -> bool {
    let sel = editor.state.selection;
    if !sel.empty() {
        return delete_selection_editable(editor, sel.from(), sel.to());
    }
    let cursor_pos = sel.from();
    if forward {
        join_forward(editor, cursor_pos)
    } else {
        join_backward(editor, cursor_pos)
    }
}

pub fn handle_key_down(editor: &mut Editor, key: &str, m: Modifiers) -> bool {
    let sel = editor.state.selection;

    // 1. Ghost guard plugin.
    if editor.has_removed_marks() && !protected_ranges(&editor.state.doc).is_empty() {
        match key {
            "Backspace" | "Delete" => {
                if !sel.empty() {
                    if range_has_protection(&editor.state.doc, sel.from(), sel.to()) {
                        let direction = if key == "Backspace" { -1 } else { 1 };
                        return commands::delete_outside_selection_pub(
                            editor,
                            direction,
                            m.alt || m.ctrl || m.meta,
                        );
                    }
                } else {
                    let target = if key == "Backspace" {
                        sel.from() as isize - 1
                    } else {
                        sel.from() as isize
                    };
                    if target >= 0 && position_is_protected(&editor.state.doc, target as usize) {
                        editor.announce_status(RED_LOCKED);
                        return true;
                    }
                }
            }
            "Enter" => {
                if !sel.empty() {
                    if range_has_protection(&editor.state.doc, sel.from(), sel.to()) {
                        editor.announce_status(RED_LOCKED);
                        return true;
                    }
                } else if commands::inside_red_text_pub(&editor.state.doc, sel.from()) {
                    editor.announce_status(RED_LOCKED);
                    return true;
                }
            }
            "Tab" => {
                if commands::press_touches_red_pub(&editor.state.doc, &sel) {
                    editor.announce_status(RED_LOCKED);
                    return true;
                }
            }
            _ => {}
        }
    }

    let is_mod = m.ctrl || m.meta;
    let key_lower = key.to_ascii_lowercase();

    // 2. Mod-* keymap (Notion parity).
    if is_mod && !m.alt {
        if m.shift {
            let block_cmd = match key_lower.as_str() {
                "0" => Some("paragraph"),
                "1" => Some("heading1"),
                "2" => Some("heading2"),
                "3" => Some("heading3"),
                "4" => Some("taskList"),
                "5" => Some("bulletList"),
                "6" => Some("orderedList"),
                "8" => Some("codeBlock"),
                _ => None,
            };
            if let Some(cmd) = block_cmd {
                return editor.run("turnInto", &serde_json::Value::String(cmd.to_string()));
            }
        }
        match key_lower.as_str() {
            "b" if !m.shift => return editor.run("toggleBold", &serde_json::Value::Null),
            "i" if !m.shift => return editor.run("toggleItalic", &serde_json::Value::Null),
            "u" if !m.shift => return editor.run("toggleUnderline", &serde_json::Value::Null),
            "s" if m.shift => return editor.run("toggleStrike", &serde_json::Value::Null),
            "e" if !m.shift => return editor.run("toggleCode", &serde_json::Value::Null),
            "z" if !m.shift => return editor.run("undo", &serde_json::Value::Null),
            "z" if m.shift => return editor.run("redo", &serde_json::Value::Null),
            "y" if !m.shift => return editor.run("redo", &serde_json::Value::Null),
            "backspace" => {
                return commands::delete_outside_selection_pub(editor, -1, true);
            }
            "delete" => {
                return commands::delete_outside_selection_pub(editor, 1, true);
            }
            _ => {}
        }
    }

    // 3. Enter / Shift-Enter / Tab / Shift-Tab keymap.
    if key == "Enter" && !m.ctrl && !m.alt && !m.meta {
        if m.shift {
            commands::insert_hard_break_pub(editor);
            return true;
        }
        return commands::enter_flow(editor);
    }
    if key == "Tab" && !m.ctrl && !m.alt && !m.meta {
        if m.shift {
            if commands::table_context_pub(&editor.state.doc, editor.state.selection.from()) {
                if commands::go_to_next_cell_pub(editor, -1) {
                    return true;
                }
                // In a table with no previous cell: fall through to lift (no list → false).
            }
            return commands::lift_list_item_pub(editor);
        }
        if commands::table_context_pub(&editor.state.doc, editor.state.selection.from()) {
            return commands::tab_in_table_pub(editor);
        }
        return commands::sink_list_item_pub(editor);
    }

    // 4. Base keymap.
    match key {
        "Backspace" if !m.ctrl && !m.alt && !m.meta => {
            return base_backspace(editor, false);
        }
        "Backspace" if m.shift && !m.ctrl && !m.alt && !m.meta => {
            return base_backspace(editor, false);
        }
        "Delete" if !m.ctrl && !m.alt && !m.meta => {
            return base_backspace(editor, true);
        }
        _ => {}
    }
    if is_mod && key_lower == "a" {
        let size = editor.state.doc.content_size();
        editor.set_selection(0, size);
        return true;
    }

    false
}

#[allow(dead_code)]
fn _unused(_: &mut Editor) {
    let _ = (insert_inline_at, remove_mark_from_set);
}
