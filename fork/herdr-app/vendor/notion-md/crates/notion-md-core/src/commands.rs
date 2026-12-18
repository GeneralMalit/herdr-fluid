//! Editor commands, ported one-to-one from `COMMANDS` in `src/core.mjs`.

use serde_json::Value;
use unicode_segmentation::UnicodeSegmentation;

use crate::editor::Editor;
use crate::math::clamp_latex;
use crate::model::{
    add_mark_to_set, remove_mark_from_set, utf16_to_byte, Mark, MarkKind, Node, NodeKind, RowKind,
};
use crate::pos::{
    before_of_path, node_mut_at_path, nodes_between, resolve, selection_near, text_between,
    ResolvedPos,
};
use crate::sanitize::{safe_align, safe_color, safe_href, safe_src};
use crate::state::Selection;
use crate::tree::{
    add_mark_range, delete_range, editable_gaps, insert_inline_at, position_is_protected,
    protected_ranges, range_has_protection, remove_mark_range, set_row_kind_removed_to_current,
    splice_range, split_node_at_content, Frag,
};

// ---------------------------------------------------------------------------
// JSON argument helpers (commands take the same loosely-typed args as JS)
// ---------------------------------------------------------------------------

pub fn js_to_string(value: &Value) -> String {
    match value {
        Value::Null => String::new(),
        Value::String(s) => s.clone(),
        Value::Number(n) => n.to_string(),
        Value::Bool(b) => b.to_string(),
        Value::Array(_) | Value::Object(_) => "[object Object]".to_string(),
    }
}

fn js_truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64().map(|v| v != 0.0 && !v.is_nan()).unwrap_or(false),
        Value::String(s) => !s.is_empty(),
        Value::Array(_) | Value::Object(_) => true,
    }
}

fn field<'a>(arg: &'a Value, key: &str) -> Option<&'a Value> {
    match arg {
        Value::Object(map) => map.get(key),
        _ => None,
    }
}

fn field_string(arg: &Value, key: &str) -> Option<String> {
    field(arg, key).map(js_to_string)
}

fn field_unless_null(arg: &Value, key: &str) -> String {
    match field(arg, key) {
        None | Some(Value::Null) => String::new(),
        Some(v) => js_to_string(v),
    }
}

fn truthy_string(arg: &Value, key: &str) -> Option<String> {
    match field(arg, key) {
        Some(v) if js_truthy(v) => Some(js_to_string(v)),
        _ => None,
    }
}

fn parse_js_int(value: Option<&Value>, fallback: i64) -> i64 {
    match value {
        None | Some(Value::Null) => fallback,
        Some(Value::Bool(_)) => fallback,
        Some(Value::Number(n)) => {
            if let Some(i) = n.as_i64() {
                i
            } else if let Some(f) = n.as_f64() {
                if f.is_finite() {
                    f.trunc() as i64
                } else {
                    fallback
                }
            } else {
                fallback
            }
        }
        Some(Value::String(s)) => {
            let t = s.trim_start();
            let mut chars = t.chars().peekable();
            let mut sign = 1i64;
            if let Some(&c) = chars.peek() {
                if c == '-' {
                    sign = -1;
                    chars.next();
                } else if c == '+' {
                    chars.next();
                }
            }
            let mut digits = String::new();
            while let Some(&c) = chars.peek() {
                if c.is_ascii_digit() {
                    digits.push(c);
                    chars.next();
                } else {
                    break;
                }
            }
            if digits.is_empty() {
                fallback
            } else {
                digits.parse::<i64>().map(|v| v * sign).unwrap_or(fallback)
            }
        }
        _ => fallback,
    }
}

fn clamp_count(value: Option<&Value>, fallback: i64, max: i64) -> usize {
    let parsed = parse_js_int(value, fallback);
    let parsed = if parsed == 0 { fallback } else { parsed };
    parsed.clamp(1, max) as usize
}

// ---------------------------------------------------------------------------
// Small shared helpers
// ---------------------------------------------------------------------------

fn apply_mark(editor: &mut Editor, mark: Mark, remove: bool, toggle: bool) -> bool {
    let doc = editor.state.doc.clone();
    let sel = editor.state.selection;
    let kind = mark.kind();
    if sel.empty() {
        let stored = editor.state.stored_marks.clone();
        let base = stored
            .clone()
            .unwrap_or_else(|| resolve(&doc, sel.from()).marks());
        let toggle_off = toggle
            && stored
                .as_ref()
                .map(|marks| marks.iter().any(|m| m.kind() == kind))
                .unwrap_or(false);
        let should_remove = remove || toggle_off;
        let mut next = base;
        if should_remove {
            remove_mark_from_set(&mut next, kind);
        } else {
            add_mark_to_set(&mut next, mark);
        }
        editor.commit_selection(sel, Some(next));
        return true;
    }
    let gaps = editable_gaps(&doc, sel.from(), sel.to());
    if gaps.is_empty() {
        return true;
    }
    let mut has_everywhere = true;
    let mut has_text = false;
    for (gap_from, gap_to) in &gaps {
        nodes_between(&doc, *gap_from, *gap_to, &mut |node, _pos| {
            if node.is_text() {
                has_text = true;
                if !node.marks.iter().any(|candidate| *candidate == mark) {
                    has_everywhere = false;
                }
            }
            true
        });
        if !has_everywhere {
            break;
        }
    }
    let should_remove = remove || (toggle && has_text && has_everywhere);
    let mut new_doc = doc;
    for (gap_from, gap_to) in &gaps {
        if should_remove {
            remove_mark_range(&mut new_doc, *gap_from, *gap_to, kind);
        } else {
            add_mark_range(&mut new_doc, *gap_from, *gap_to, &mark);
        }
    }
    editor.commit_doc(new_doc, sel, None, true, true);
    true
}

fn turn_into_heading(level: u8, content: Vec<Node>) -> Node {
    Node::heading(level, content)
}

fn convert_textblock(node: &Node, kind: NodeKind, level: Option<u8>) -> Node {
    if kind == NodeKind::CodeBlock {
        let mut content = Vec::new();
        for child in &node.content {
            if child.is_text() {
                content.push(child.clone());
            } else if child.is_inline() {
                let text = child.leaf_text().unwrap_or_default();
                if !text.is_empty() {
                    content.push(Node::text(text, child.marks.clone()));
                }
            }
        }
        let mut out = Node::code_block(None, content);
        out.row_kind = node.row_kind;
        out
    } else if kind == NodeKind::Heading {
        let mut out = turn_into_heading(level.unwrap_or(1), node.content.clone());
        out.row_kind = node.row_kind;
        out
    } else {
        let mut out = Node::paragraph(node.content.clone());
        out.row_kind = node.row_kind;
        out
    }
}

pub(crate) fn can_replace_with(
    parent: &Node,
    start_index: usize,
    end_index: usize,
    new_kind: NodeKind,
) -> bool {
    match parent.kind {
        NodeKind::Doc | NodeKind::Blockquote => new_kind.is_block(),
        NodeKind::ListItem => {
            if start_index == 0 {
                if end_index > 1 {
                    // Replacing the leading paragraph plus following blocks while
                    // keeping index 0: the new first child must be a paragraph.
                    new_kind == NodeKind::Paragraph
                } else {
                    new_kind == NodeKind::Paragraph
                }
            } else {
                new_kind.is_block()
            }
        }
        NodeKind::TableCell | NodeKind::TableHeader => new_kind == NodeKind::Paragraph,
        NodeKind::BulletList | NodeKind::OrderedList => new_kind == NodeKind::ListItem,
        NodeKind::Table => new_kind == NodeKind::TableRow,
        NodeKind::TableRow => matches!(new_kind, NodeKind::TableCell | NodeKind::TableHeader),
        _ => new_kind.is_block(),
    }
}

pub(crate) struct BlockRange {
    pub(crate) depth: usize,
    pub(crate) start: usize,
    pub(crate) end: usize,
    pub(crate) parent_path: Vec<usize>,
    pub(crate) start_index: usize,
    pub(crate) end_index: usize,
}

pub(crate) fn block_range(doc: &Node, from: usize, to: usize) -> Option<BlockRange> {
    let rf = resolve(doc, from.min(to));
    let rt = resolve(doc, to.max(from));
    let start_d = rf
        .depth()
        .saturating_sub(if rf.parent().is_textblock() || rf.pos == rt.pos {
            1
        } else {
            0
        });
    for d in (0..=start_d).rev() {
        let end = rf.end(d);
        if rt.pos <= end {
            let start = if d < rf.depth() {
                rf.before(d + 1)
            } else {
                rf.pos
            };
            let end_pos = if d < rt.depth() {
                rt.after(d + 1)
            } else if d == 0 {
                doc.content_size()
            } else {
                rt.pos
            };
            return Some(BlockRange {
                depth: d,
                start,
                end: end_pos,
                parent_path: rf.path_to_node(d),
                start_index: rf.index(d),
                end_index: rt.index_after(d),
            });
        }
    }
    None
}

fn map_pos_through_block_wrap(
    pos: usize,
    range_start: usize,
    range_end: usize,
    wrap_depth: usize,
) -> usize {
    if pos <= range_start {
        pos
    } else if pos >= range_end {
        pos + wrap_depth * 2
    } else {
        pos + wrap_depth
    }
}

/// Wrap the blocks selected by the current selection in a blockquote.
fn wrap_selection_in_blockquote(editor: &mut Editor) -> bool {
    let doc = editor.state.doc.clone();
    let sel = editor.state.selection;
    let Some(range) = block_range(&doc, sel.from(), sel.to()) else {
        return false;
    };
    if !can_replace_with(
        &resolve(&doc, sel.from())
            .node(range.depth as isize)
            .cloned()
            .unwrap_or_else(|| doc.clone()),
        range.start_index,
        range.end_index,
        NodeKind::Blockquote,
    ) {
        return false;
    }
    let parent = resolve(&doc, sel.from())
        .node(range.depth as isize)
        .cloned()
        .unwrap_or_else(|| doc.clone());
    if range.start_index >= parent.content.len() || range.end_index > parent.content.len() {
        return false;
    }
    let selected: Vec<Node> = parent.content[range.start_index..range.end_index].to_vec();
    if selected.is_empty() {
        return false;
    }
    let wrapper = Node::blockquote(selected);
    let mut new_doc = doc;
    splice_range(
        &mut new_doc,
        range.start,
        range.end,
        &Frag::Blocks(vec![wrapper]),
    );
    let anchor = map_pos_through_block_wrap(sel.anchor, range.start, range.end, 1);
    let head = map_pos_through_block_wrap(sel.head, range.start, range.end, 1);
    let new_sel = normalize_selection(&new_doc, anchor, head);
    editor.commit_doc(new_doc, new_sel, None, true, true);
    true
}

fn normalize_selection(doc: &Node, anchor: usize, head: usize) -> Selection {
    let max = doc.content_size();
    let a = anchor.min(max);
    let h = head.min(max);
    let ra = resolve(doc, a);
    let rh = resolve(doc, h);
    if ra.parent().is_textblock() && rh.parent().is_textblock() {
        Selection::new(a, h)
    } else if ra.parent().is_textblock() {
        let near = selection_near(doc, h, 1);
        Selection::new(a, near)
    } else {
        let near = selection_near(doc, a, 1);
        Selection::new(near, near)
    }
}

/// Lift the block at the selection out of its enclosing blockquote.
fn lift_blockquote(editor: &mut Editor) -> bool {
    let doc = editor.state.doc.clone();
    let sel = editor.state.selection;
    let r = resolve(&doc, sel.from());
    // Find the nearest blockquote ancestor.
    let mut quote_depth = None;
    for d in (1..=r.depth()).rev() {
        if r.node(d as isize).map(|n| n.kind) == Some(NodeKind::Blockquote) {
            quote_depth = Some(d);
            break;
        }
    }
    let Some(qd) = quote_depth else {
        return false;
    };
    let quote_path = r.path_to_node(qd);
    let quote_before = before_of_path(&doc, &quote_path).unwrap_or(0);
    let quote_node = r.node(qd as isize).cloned().unwrap();
    // Find the block range inside the blockquote covering the selection.
    let quote_content_start = quote_before + 1;
    let local_from = sel.from().saturating_sub(quote_content_start);
    let local_to = sel.to().saturating_sub(quote_content_start);
    // Determine which direct children of the blockquote overlap [from, to).
    let mut acc = 0usize;
    let mut start_idx = None;
    let mut end_idx = 0usize;
    for (i, child) in quote_node.content.iter().enumerate() {
        let size = child.node_size();
        let child_start = acc;
        let child_end = acc + size;
        if end_idx == 0 && child_end > local_from && child_start < local_to.max(local_from + 1) {
            if start_idx.is_none() {
                start_idx = Some(i);
            }
        }
        if child_end > local_from && child_start < local_to.max(local_from + 1) {
            end_idx = i + 1;
        }
        acc = child_end;
    }
    let Some(start_idx) = start_idx else {
        return false;
    };
    if end_idx <= start_idx {
        return false;
    }
    let lifted: Vec<Node> = quote_node.content[start_idx..end_idx].to_vec();
    let before_children: Vec<Node> = quote_node.content[..start_idx].to_vec();
    let after_children: Vec<Node> = quote_node.content[end_idx..].to_vec();
    let mut replacement: Vec<Node> = Vec::new();
    if !before_children.is_empty() {
        let mut q = Node::blockquote(before_children);
        q.row_kind = quote_node.row_kind;
        replacement.push(q);
    }
    replacement.extend(lifted.clone());
    if !after_children.is_empty() {
        let mut q = Node::blockquote(after_children);
        q.row_kind = quote_node.row_kind;
        replacement.push(q);
    }
    let mut new_doc = doc;
    splice_range(
        &mut new_doc,
        quote_before,
        quote_before + quote_node.node_size(),
        &Frag::Blocks(replacement),
    );
    // Map selection: lifted block lost one wrapper token (for a single quote).
    let delta: isize = -1;
    let a = (sel.anchor as isize + delta).max(0) as usize;
    let h = (sel.head as isize + delta).max(0) as usize;
    let new_sel = normalize_selection(&new_doc, a, h);
    editor.commit_doc(new_doc, new_sel, None, true, true);
    true
}

// ---------------------------------------------------------------------------
// Lists
// ---------------------------------------------------------------------------

struct ListItemCtx {
    item_depth: usize,
    item_index: usize,
    list_depth: usize,
}

fn find_list_item_ctx(r: &ResolvedPos) -> Option<ListItemCtx> {
    for d in (1..=r.depth()).rev() {
        if r.node(d as isize).map(|n| n.kind) == Some(NodeKind::ListItem) {
            return Some(ListItemCtx {
                item_depth: d,
                item_index: r.index(d - 1),
                list_depth: d - 1,
            });
        }
    }
    None
}

fn child_before_pos(node: &Node, content_start: usize, index: usize) -> usize {
    content_start
        + node
            .content
            .iter()
            .take(index)
            .map(|n| n.node_size())
            .sum::<usize>()
}

fn path_before(doc: &Node, path: &[usize]) -> usize {
    before_of_path(doc, path).unwrap_or(0)
}

/// Absolute position where the content of the node at `path` starts. For the
/// document (empty path) content starts at 0; for every other node it starts
/// one position after the node itself.
pub(crate) fn content_start_of_path(doc: &Node, path: &[usize]) -> usize {
    if path.is_empty() {
        0
    } else {
        path_before(doc, path) + 1
    }
}

fn list_node_from_kind(kind: NodeKind, original: &Node, items: Vec<Node>) -> Node {
    let mut list = if kind == NodeKind::OrderedList {
        Node::ordered_list(original.order, items)
    } else {
        Node::bullet_list(items)
    };
    list.row_kind = original.row_kind;
    list
}

fn wrap_range_in_new_list(
    editor: &mut Editor,
    list_kind: NodeKind,
    range: &BlockRange,
    parent: &Node,
) -> Option<(Node, Selection)> {
    // findWrapping: [list_kind, list_item]
    let selected: Vec<Node> = parent.content[range.start_index..range.end_index].to_vec();
    if selected.is_empty() {
        return None;
    }
    let item = Node::list_item(None, selected);
    let mut list = if list_kind == NodeKind::OrderedList {
        Node::ordered_list(1, vec![item])
    } else {
        Node::bullet_list(vec![item])
    };
    list.row_kind = RowKind::Current;
    let doc = editor.state.doc.clone();
    let mut new_doc = doc;
    splice_range(
        &mut new_doc,
        range.start,
        range.end,
        &Frag::Blocks(vec![list]),
    );
    let sel = editor.state.selection;
    let anchor = map_pos_through_block_wrap(sel.anchor, range.start, range.end, 2);
    let head = map_pos_through_block_wrap(sel.head, range.start, range.end, 2);
    let new_sel = normalize_selection(&new_doc, anchor, head);
    Some((new_doc, new_sel))
}

fn wrap_in_list(editor: &mut Editor, list_kind: NodeKind) -> bool {
    let doc = editor.state.doc.clone();
    let sel = editor.state.selection;
    let Some(range) = block_range(&doc, sel.from(), sel.to()) else {
        return false;
    };
    let parent = resolve(&doc, sel.from())
        .node(range.depth as isize)
        .cloned()
        .unwrap_or_else(|| doc.clone());

    // Top-of-list-item special case (mirrors wrapRangeInList in prosemirror-schema-list).
    if range.depth >= 2 && range.start_index == 0 {
        let r = resolve(&doc, sel.from());
        let parent_of_parent = r.node(range.depth as isize - 2).cloned();
        if let Some(pp) = parent_of_parent {
            if pp.kind.is_list() {
                // Both lists have the same content match (list_item+).
                if r.index(range.depth - 1) == 0 {
                    return false;
                }
                // Move selected blocks into a nested list appended to the previous item.
                let list_path = r.path_to_node(range.depth - 1);
                let item_index = r.index(range.depth - 1);
                let mut new_doc = doc.clone();
                let list_node = node_mut_at_path(&mut new_doc, &list_path).map(|n| n.clone());
                let Some(list_node) = list_node else {
                    return false;
                };
                let mut item_node = list_node
                    .content
                    .get(item_index)
                    .cloned()
                    .unwrap_or_else(|| parent.clone());
                let start_i = range.start_index.min(item_node.content.len());
                let end_i = range.end_index.min(item_node.content.len());
                if end_i <= start_i {
                    return false;
                }
                let selected: Vec<Node> = item_node.content.drain(start_i..end_i).collect();
                let sel_off_a = sel.anchor as isize
                    - (path_before(&doc, &r.path_to_node(range.depth)) as isize);
                let sel_off_h =
                    sel.head as isize - (path_before(&doc, &r.path_to_node(range.depth)) as isize);
                // Remove item if it became empty.
                let list_mut = node_mut_at_path(&mut new_doc, &list_path).unwrap();
                let mut item_removed = false;
                if item_node.content.is_empty() {
                    let _ = item_node;
                    list_mut.content.remove(item_index);
                    item_removed = true;
                } else {
                    list_mut.content[item_index] = item_node;
                }
                let prev_idx = item_index - 1;
                let nested_item = Node::list_item(None, selected);
                let nested_list = if list_kind == NodeKind::OrderedList {
                    Node::ordered_list(1, vec![nested_item])
                } else {
                    Node::bullet_list(vec![nested_item])
                };
                let prev_item = &mut list_mut.content[prev_idx];
                let joined_existing = match prev_item.content.last_mut() {
                    Some(last) if last.kind == list_kind => {
                        last.content.push(Node::list_item(
                            None,
                            nested_list.content[0].content.clone(),
                        ));
                        true
                    }
                    _ => false,
                };
                if !joined_existing {
                    prev_item.content.push(nested_list);
                }
                // Recompute selection: locate the moved content.
                let prev_before =
                    path_before(&new_doc, &[list_path.as_slice(), &[prev_idx]].concat());
                let prev_node =
                    node_mut_at_path(&mut new_doc, &[list_path.as_slice(), &[prev_idx]].concat())
                        .map(|n| n.clone())
                        .unwrap();
                let prev_content_start = prev_before + 1;
                let nested_idx = prev_node.content.len() - 1;
                let nested_before = child_before_pos(&prev_node, prev_content_start, nested_idx);
                let nested_list_node = prev_node.content.get(nested_idx).cloned().unwrap();
                let item_in_nested_before = nested_before + 1;
                let first_block_before = item_in_nested_before + 1;
                let new_first_block_content_start = first_block_before + 1;
                let old_first_block_content_start =
                    path_before(&doc, &r.path_to_node(range.depth)) + 2;
                let delta =
                    new_first_block_content_start as isize - old_first_block_content_start as isize;
                let new_a =
                    (sel_off_a + path_before(&doc, &r.path_to_node(range.depth)) as isize + delta)
                        .max(0) as usize;
                let new_h =
                    (sel_off_h + path_before(&doc, &r.path_to_node(range.depth)) as isize + delta)
                        .max(0) as usize;
                let _ = (list_node, item_removed, nested_list_node);
                let new_sel = normalize_selection(&new_doc, new_a, new_h);
                editor.commit_doc(new_doc, new_sel, None, true, true);
                return true;
            }
        }
    }

    if !can_replace_with(&parent, range.start_index, range.end_index, list_kind) {
        // Wrapping at index 0 of a list item is not allowed.
        return false;
    }
    match wrap_range_in_new_list(editor, list_kind, &range, &parent) {
        Some((new_doc, new_sel)) => {
            editor.commit_doc(new_doc, new_sel, None, true, true);
            true
        }
        None => false,
    }
}

/// `sinkListItem`: Tab in a list item.
pub(crate) fn sink_list_item(editor: &mut Editor) -> bool {
    let doc = editor.state.doc.clone();
    let sel = editor.state.selection;
    let r = resolve(&doc, sel.from());
    let Some(ctx) = find_list_item_ctx(&r) else {
        return false;
    };
    if ctx.item_index == 0 {
        return false;
    }
    let list_path = r.path_to_node(ctx.list_depth);
    let item_path = r.path_to_node(ctx.item_depth);
    let item_before_old = path_before(&doc, &item_path);
    let list_kind = r.node(ctx.list_depth as isize).map(|n| n.kind).unwrap();
    let mut new_doc = doc.clone();
    let list_mut = node_mut_at_path(&mut new_doc, &list_path).unwrap();
    let item = list_mut.content.remove(ctx.item_index);
    let prev_idx = ctx.item_index - 1;
    let prev_item = &mut list_mut.content[prev_idx];
    let mut nested = false;
    if let Some(last) = prev_item.content.last_mut() {
        if last.kind == list_kind && last.kind.is_list() {
            last.content.push(item);
        } else {
            nested = true;
            let mut nl = if list_kind == NodeKind::OrderedList {
                Node::ordered_list(1, vec![item])
            } else {
                Node::bullet_list(vec![item])
            };
            nl.row_kind = RowKind::Current;
            prev_item.content.push(nl);
        }
    } else {
        nested = true;
        let nl = if list_kind == NodeKind::OrderedList {
            Node::ordered_list(1, vec![item])
        } else {
            Node::bullet_list(vec![item])
        };
        prev_item.content.push(nl);
    }
    let _ = nested;
    // Compute the moved item's new position.
    let prev_path: Vec<usize> = [list_path.as_slice(), &[prev_idx]].concat();
    let prev_before = path_before(&new_doc, &prev_path);
    let prev_node = node_mut_at_path(&mut new_doc, &prev_path)
        .map(|n| n.clone())
        .unwrap();
    let prev_content_start = prev_before + 1;
    let last_idx = prev_node.content.len() - 1;
    let last_before = child_before_pos(&prev_node, prev_content_start, last_idx);
    let last_node = prev_node.content.get(last_idx).cloned().unwrap();
    let new_item_before = if last_node.kind.is_list() {
        // Appended inside the nested list at its last index.
        child_before_pos(&last_node, last_before + 1, last_node.content.len() - 1)
    } else {
        last_before
    };
    let delta = new_item_before as isize - item_before_old as isize;
    let a = (sel.anchor as isize + delta).max(0) as usize;
    let h = (sel.head as isize + delta).max(0) as usize;
    let new_sel = normalize_selection(&new_doc, a, h);
    editor.commit_doc(new_doc, new_sel, None, true, true);
    true
}

/// `liftListItem`: Shift+Tab in a list item, or `toggleList('paragraph')`.
pub(crate) fn lift_list_item(editor: &mut Editor) -> bool {
    let doc = editor.state.doc.clone();
    let sel = editor.state.selection;
    let r = resolve(&doc, sel.from());
    let Some(ctx) = find_list_item_ctx(&r) else {
        return false;
    };
    let list_path = r.path_to_node(ctx.list_depth);
    let item_path = r.path_to_node(ctx.item_depth);
    let item_before_old = path_before(&doc, &item_path);
    let list_node = r.node(ctx.list_depth as isize).cloned().unwrap();
    let list_kind = list_node.kind;

    // Nested list (list parent is a list_item): lift item to the outer list.
    let parent_of_list = r.node(ctx.list_depth as isize - 1).cloned();
    if let Some(parent_node) = &parent_of_list {
        if parent_node.kind == NodeKind::ListItem && ctx.list_depth >= 2 {
            let outer_item_path = r.path_to_node(ctx.list_depth - 1);
            let outer_list_path = r.path_to_node(ctx.list_depth - 2);
            let outer_item_index = outer_item_path.last().copied().unwrap_or(0);
            let mut new_doc = doc.clone();
            let item_opt = {
                let inner_list = node_mut_at_path(&mut new_doc, &list_path).unwrap();
                if ctx.item_index < inner_list.content.len() {
                    Some(inner_list.content.remove(ctx.item_index))
                } else {
                    None
                }
            };
            let Some(item) = item_opt else {
                return false;
            };
            // Remove the inner list from the outer item if empty.
            if let Some(outer_item) = node_mut_at_path(&mut new_doc, &outer_item_path) {
                outer_item
                    .content
                    .retain(|c| !(c.kind.is_list() && c.content.is_empty()));
            }
            // Insert item into the outer list after the outer item.
            let outer_list = node_mut_at_path(&mut new_doc, &outer_list_path).unwrap();
            let insert_at = (outer_item_index + 1).min(outer_list.content.len());
            outer_list.content.insert(insert_at, item.clone());
            // Compute the new item's position.
            let outer_list_before = path_before(&new_doc, &outer_list_path);
            let outer_list_node = node_mut_at_path(&mut new_doc, &outer_list_path)
                .map(|n| n.clone())
                .unwrap();
            let new_item_before =
                child_before_pos(&outer_list_node, outer_list_before + 1, insert_at);
            let delta = new_item_before as isize - item_before_old as isize;
            let a = (sel.anchor as isize + delta).max(0) as usize;
            let h = (sel.head as isize + delta).max(0) as usize;
            let new_sel = normalize_selection(&new_doc, a, h);
            editor.commit_doc(new_doc, new_sel, None, true, true);
            return true;
        }
    }

    // Outer list: unwrap the item into its block children between list fragments.
    let Some(item) = list_node.content.get(ctx.item_index).cloned() else {
        return false;
    };
    let before_items: Vec<Node> = list_node.content[..ctx.item_index].to_vec();
    let after_items: Vec<Node> = list_node.content[ctx.item_index + 1..].to_vec();
    let mut replacement: Vec<Node> = Vec::new();
    if !before_items.is_empty() {
        replacement.push(list_node_from_kind(list_kind, &list_node, before_items));
    }
    let lifted_start_idx = replacement.len();
    let lifted_blocks = item.content.clone();
    replacement.extend(lifted_blocks.clone());
    if !after_items.is_empty() {
        replacement.push(list_node_from_kind(list_kind, &list_node, after_items));
    }
    let parent_path = r.path_to_node(ctx.list_depth.saturating_sub(1));
    let list_index = *list_path.last().unwrap_or(&0);
    let mut new_doc = doc.clone();
    let parent = node_mut_at_path(&mut new_doc, &parent_path).unwrap();
    parent.content.splice(list_index..=list_index, replacement);
    // Compute the new position of the lifted content.
    let parent_content_start = content_start_of_path(&new_doc, &parent_path);
    let parent_node = node_mut_at_path(&mut new_doc, &parent_path)
        .map(|n| n.clone())
        .unwrap();
    let lifted_block_idx = list_index + lifted_start_idx;
    let lifted_first_before =
        child_before_pos(&parent_node, parent_content_start, lifted_block_idx);
    // Old content start of the item's first child (item > first block > content).
    let old_first_child_before = item_before_old + 1;
    let delta = (lifted_first_before + 1) as isize - (old_first_child_before + 1) as isize;
    let a = (sel.anchor as isize + delta).max(0) as usize;
    let h = (sel.head as isize + delta).max(0) as usize;
    let new_sel = normalize_selection(&new_doc, a, h);
    editor.commit_doc(new_doc, new_sel, None, true, true);
    true
}

fn toggle_task_list(editor: &mut Editor) -> bool {
    let sel = editor.state.selection;
    let r = resolve(&editor.state.doc, sel.from());
    let in_item = r.node(-1).map(|n| n.kind) == Some(NodeKind::ListItem);
    if !in_item {
        if !wrap_in_list(editor, NodeKind::BulletList) {
            return false;
        }
    }
    // Collect list items under the selection on the current state.
    let doc = editor.state.doc.clone();
    let sel = editor.state.selection;
    let mut items: Vec<(usize, Node)> = Vec::new();
    nodes_between(&doc, sel.from(), sel.to(), &mut |node, pos| {
        if !node.is_textblock() {
            return true;
        }
        let rp = resolve(&doc, pos + 1);
        for d in (1..=rp.depth()).rev() {
            if rp.node(d as isize).map(|n| n.kind) == Some(NodeKind::ListItem) {
                let before = rp.before(d);
                if !items.iter().any(|(p, _)| *p == before) {
                    if let Some(item) = rp.node(d as isize) {
                        items.push((before, item.clone()));
                    }
                }
                break;
            }
        }
        false
    });
    if items.is_empty() {
        return false;
    }
    let enable = items.iter().any(|(_, item)| item.checked.is_none());
    let mut new_doc = doc.clone();
    for (pos, item) in &items {
        if let Some(node) = node_at_mut(&mut new_doc, *pos) {
            if node.kind == NodeKind::ListItem {
                node.checked = if enable { Some(false) } else { None };
                let _ = item;
            }
        }
    }
    editor.commit_doc(new_doc, sel, None, true, true);
    true
}

/// Find a mutable node whose start position is exactly `pos`.
fn node_at_mut<'a>(doc: &'a mut Node, pos: usize) -> Option<&'a mut Node> {
    // Navigate by resolving first on an immutable clone would be expensive;
    // walk the tree computing offsets.
    fn walk<'a>(node: &'a mut Node, content_start: usize, pos: usize) -> Option<&'a mut Node> {
        let mut offset = 0usize;
        for child in node.content.iter_mut() {
            let child_before = content_start + offset;
            let size = child.node_size();
            if child_before == pos {
                return Some(child);
            }
            if child_before < pos && pos < child_before + size && child.is_container() {
                return walk(child, child_before + 1, pos);
            }
            offset += size;
        }
        None
    }
    walk(doc, 0, pos)
}

fn node_at(doc: &Node, pos: usize) -> Option<Node> {
    let r = resolve(doc, pos);
    // The node starting at `pos` is nodeAfter when pos is a boundary.
    let parent = r.parent();
    let local = r.pos.saturating_sub(r.start(r.depth()));
    let mut child_start = 0usize;
    for child in &parent.content {
        let size = child.node_size();
        if r.start(r.depth()) + child_start == pos {
            return Some(child.clone());
        }
        if local > child_start && local < child_start + size && child.is_container() {
            return node_at(child, pos - (r.start(r.depth()) + child_start + 1));
        }
        child_start += size;
    }
    None
}

// ---------------------------------------------------------------------------
// Tables
// ---------------------------------------------------------------------------

struct TableCtx {
    table_path: Vec<usize>,
    table_before: usize,
    table_node: Node,
    row_index: usize,
    cell_index: usize,
}

fn table_context(doc: &Node, pos: usize) -> Option<TableCtx> {
    let r = resolve(doc, pos);
    for d in (1..=r.depth()).rev() {
        let kind = r.node(d as isize)?.kind;
        if matches!(kind, NodeKind::TableCell | NodeKind::TableHeader) && d >= 3 {
            let table_depth = d - 2;
            let table_node = r.node(table_depth as isize)?.clone();
            let table_path = r.path_to_node(table_depth);
            let table_before = if table_depth == 0 {
                0
            } else {
                r.before(table_depth)
            };
            return Some(TableCtx {
                table_before,
                row_index: r.index(d - 2),
                cell_index: r.index(d - 1),
                table_path,
                table_node,
            });
        }
    }
    None
}

fn empty_cell(kind: NodeKind) -> Node {
    let p = Node::empty_paragraph();
    if kind == NodeKind::TableHeader {
        Node::table_header(None, vec![p])
    } else {
        Node::table_cell(None, vec![p])
    }
}

fn map_disjoint_edits(
    pos: usize,
    deletions: &[(usize, usize)],
    insertions: &[(usize, usize)],
) -> usize {
    let mut shift = 0usize;
    for (from, to) in deletions {
        if pos >= *to {
            shift += to - from;
        } else if pos <= *from {
            break;
        } else {
            return from.saturating_sub(shift);
        }
    }
    let mut new_pos = pos.saturating_sub(shift);
    for (at, size) in insertions {
        if *at <= pos {
            new_pos += size;
        }
    }
    new_pos
}

fn add_row(editor: &mut Editor, after: bool) -> bool {
    let doc = editor.state.doc.clone();
    let sel = editor.state.selection;
    let Some(ctx) = table_context(&doc, sel.from()) else {
        return false;
    };
    let insert_row_index = if after {
        ctx.row_index + 1
    } else {
        ctx.row_index
    };
    let col_count = ctx
        .table_node
        .content
        .first()
        .map(|r| r.content.len())
        .unwrap_or(0);
    if col_count == 0 {
        return false;
    }
    let cells: Vec<Node> = (0..col_count)
        .map(|_| empty_cell(NodeKind::TableCell))
        .collect();
    let new_row = Node::table_row(cells);
    let row_size = new_row.node_size();
    let insertion_pos = ctx.table_before
        + 1
        + ctx
            .table_node
            .content
            .iter()
            .take(insert_row_index)
            .map(|r| r.node_size())
            .sum::<usize>();
    let mut new_doc = doc;
    if let Some(table) = node_mut_at_path(&mut new_doc, &ctx.table_path) {
        table.content.insert(insert_row_index, new_row);
    }
    let a = if sel.anchor >= insertion_pos {
        sel.anchor + row_size
    } else {
        sel.anchor
    };
    let h = if sel.head >= insertion_pos {
        sel.head + row_size
    } else {
        sel.head
    };
    let new_sel = normalize_selection(&new_doc, a, h);
    editor.commit_doc(new_doc, new_sel, None, true, true);
    true
}

fn delete_table(editor: &mut Editor) -> bool {
    let doc = editor.state.doc.clone();
    let sel = editor.state.selection;
    let Some(ctx) = table_context(&doc, sel.from()) else {
        return false;
    };
    let from = ctx.table_before;
    let to = ctx.table_before + ctx.table_node.node_size();
    let mut new_doc = doc.clone();
    delete_range(&mut new_doc, from, to);
    let map = |p: usize| -> usize {
        if p <= from {
            p
        } else if p >= to {
            p - (to - from)
        } else {
            from
        }
    };
    let a = map(sel.anchor);
    let h = map(sel.head);
    let new_sel = normalize_selection(&new_doc, a, h);
    editor.commit_doc(new_doc, new_sel, None, true, true);
    true
}

fn delete_row(editor: &mut Editor) -> bool {
    let doc = editor.state.doc.clone();
    let sel = editor.state.selection;
    let Some(ctx) = table_context(&doc, sel.from()) else {
        return false;
    };
    let row_count = ctx.table_node.content.len();
    if row_count <= 1 {
        return delete_table(editor);
    }
    let row_before = ctx.table_before
        + 1
        + ctx
            .table_node
            .content
            .iter()
            .take(ctx.row_index)
            .map(|r| r.node_size())
            .sum::<usize>();
    let row_size = ctx.table_node.content[ctx.row_index].node_size();
    let row_end = row_before + row_size;
    let mut new_doc = doc;
    if let Some(table) = node_mut_at_path(&mut new_doc, &ctx.table_path) {
        table.content.remove(ctx.row_index);
    }
    let map = |p: usize| -> usize {
        if p <= row_before {
            p
        } else if p >= row_end {
            p - row_size
        } else {
            row_before
        }
    };
    let a = map(sel.anchor);
    let h = map(sel.head);
    let new_sel = normalize_selection(&new_doc, a, h);
    editor.commit_doc(new_doc, new_sel, None, true, true);
    true
}

fn add_column(editor: &mut Editor, after: bool) -> bool {
    let doc = editor.state.doc.clone();
    let sel = editor.state.selection;
    let Some(ctx) = table_context(&doc, sel.from()) else {
        return false;
    };
    let col_count = ctx
        .table_node
        .content
        .first()
        .map(|r| r.content.len())
        .unwrap_or(0);
    if col_count == 0 {
        return false;
    }
    let insert_col = if after {
        ctx.cell_index + 1
    } else {
        ctx.cell_index
    };
    let row_count = ctx.table_node.content.len();
    let mut insertions: Vec<(usize, usize)> = Vec::new();
    let mut new_doc = doc.clone();
    {
        let Some(table) = node_mut_at_path(&mut new_doc, &ctx.table_path) else {
            return false;
        };
        let mut row_before = ctx.table_before + 1;
        for r in 0..row_count {
            let row_cell_count = table.content[r].content.len();
            let insert_at = insert_col.min(row_cell_count);
            let row_is_header = table.content[r]
                .content
                .iter()
                .all(|c| c.kind == NodeKind::TableHeader);
            let new_cell_kind = if row_is_header && row_count == 1 {
                NodeKind::TableCell
            } else if insert_at == 0 {
                table.content[r]
                    .content
                    .first()
                    .map(|c| c.kind)
                    .unwrap_or(NodeKind::TableCell)
            } else {
                table.content[r].content[insert_at - 1].kind
            };
            let cell = empty_cell(new_cell_kind);
            let cell_size = cell.node_size();
            let cell_before = child_before_pos(&table.content[r], row_before + 1, insert_at);
            insertions.push((cell_before, cell_size));
            table.content[r].content.insert(insert_at, cell);
            row_before += table.content[r].node_size();
        }
    }
    let map = |p: usize| -> usize {
        p + insertions
            .iter()
            .filter(|(at, _)| *at <= p)
            .map(|(_, size)| *size)
            .sum::<usize>()
    };
    let new_sel = normalize_selection(&new_doc, map(sel.anchor), map(sel.head));
    editor.commit_doc(new_doc, new_sel, None, true, true);
    true
}

fn delete_column(editor: &mut Editor) -> bool {
    let doc = editor.state.doc.clone();
    let sel = editor.state.selection;
    let Some(ctx) = table_context(&doc, sel.from()) else {
        return false;
    };
    let col_count = ctx
        .table_node
        .content
        .first()
        .map(|r| r.content.len())
        .unwrap_or(0);
    if col_count <= 1 {
        return delete_table(editor);
    }
    let row_count = ctx.table_node.content.len();
    let mut deletions: Vec<(usize, usize)> = Vec::new();
    let mut row_before = ctx.table_before + 1;
    for r in 0..row_count {
        let row = &ctx.table_node.content[r];
        let cell_before = child_before_pos(row, row_before + 1, ctx.cell_index);
        let cell_size = row.content[ctx.cell_index].node_size();
        deletions.push((cell_before, cell_before + cell_size));
        row_before += row.node_size();
    }
    let mut new_doc = doc;
    if let Some(table) = node_mut_at_path(&mut new_doc, &ctx.table_path) {
        for row in table.content.iter_mut() {
            if ctx.cell_index < row.content.len() {
                row.content.remove(ctx.cell_index);
            }
        }
    }
    let map = |p: usize| map_disjoint_edits(p, &deletions, &[]);
    let new_sel = normalize_selection(&new_doc, map(sel.anchor), map(sel.head));
    editor.commit_doc(new_doc, new_sel, None, true, true);
    true
}

fn set_cell_align(editor: &mut Editor, arg: &Value) -> bool {
    let doc = editor.state.doc.clone();
    let sel = editor.state.selection;
    let Some(ctx) = table_context(&doc, sel.from()) else {
        return false;
    };
    let align_value = arg
        .get("align")
        .and_then(|v| v.as_str())
        .and_then(|s| safe_align(Some(s)));
    let row = &ctx.table_node.content[ctx.row_index];
    let current_align = row.content[ctx.cell_index].align;
    if current_align == align_value {
        return false;
    }
    let mut new_doc = doc;
    let cell_path = [ctx.table_path.as_slice(), &[ctx.row_index, ctx.cell_index]].concat();
    if let Some(cell) = node_mut_at_path(&mut new_doc, &cell_path) {
        cell.align = align_value;
    }
    editor.commit_doc(new_doc, sel, None, true, true);
    true
}

fn cell_content_range(cell: &Node, cell_before: usize) -> (usize, usize) {
    // cell > paragraph > inline content
    let paragraph = cell.first_child();
    let paragraph_size = paragraph.map(|p| p.node_size()).unwrap_or(2);
    let start = cell_before + 2;
    let end = start + (paragraph_size.saturating_sub(2));
    (start, end)
}

pub(crate) fn go_to_next_cell(editor: &mut Editor, direction: i32) -> bool {
    let doc = editor.state.doc.clone();
    let sel = editor.state.selection;
    let Some(ctx) = table_context(&doc, sel.from()) else {
        return false;
    };
    let row_count = ctx.table_node.content.len();
    let col_count = ctx.table_node.content[ctx.row_index].content.len().max(1);
    let current = ctx.row_index * col_count + ctx.cell_index;
    let next: isize = current as isize + if direction > 0 { 1 } else { -1 };
    if next < 0 || next >= (row_count * col_count) as isize {
        return false;
    }
    let next_row = next as usize / col_count;
    let next_col = next as usize % col_count;
    let row_before = ctx.table_before
        + 1
        + ctx
            .table_node
            .content
            .iter()
            .take(next_row)
            .map(|r| r.node_size())
            .sum::<usize>();
    let next_cell_before =
        child_before_pos(&ctx.table_node.content[next_row], row_before + 1, next_col);
    let cell = &ctx.table_node.content[next_row].content[next_col];
    let (start, end) = cell_content_range(cell, next_cell_before);
    let new_sel = normalize_selection(&doc, start, end);
    editor.commit_selection(new_sel, None);
    true
}

pub(crate) fn tab_in_table(editor: &mut Editor) -> bool {
    let Some(ctx) = table_context(&editor.state.doc, editor.state.selection.from()) else {
        return false;
    };
    let row_count = ctx.table_node.content.len();
    let col_count = ctx.table_node.content[ctx.row_index].content.len().max(1);
    let current = ctx.row_index * col_count + ctx.cell_index;
    if current + 1 < row_count * col_count {
        return go_to_next_cell(editor, 1);
    }
    // Last cell: append a row then move into its first cell.
    if !add_row(editor, true) {
        return false;
    }
    go_to_next_cell(editor, 1);
    true
}

// ---------------------------------------------------------------------------
// Block insertion
// ---------------------------------------------------------------------------

fn node_at_path_ref<'a>(doc: &'a Node, path: &[usize]) -> Option<&'a Node> {
    let mut node = doc;
    for &index in path {
        node = node.content.get(index)?;
    }
    Some(node)
}

/// Parent path and child index of the node that begins exactly at `pos`.
fn parent_and_index_at(doc: &Node, pos: usize) -> Option<(Vec<usize>, usize)> {
    let r = resolve(doc, pos);
    let parent = r.path_to_node(r.depth());
    let index = r.index(r.depth());
    let mut path = parent.clone();
    path.push(index);
    if before_of_path(doc, &path) != Some(pos) {
        return None;
    }
    Some((parent, index))
}

/// The sibling the cursor's block handle moves: a list item when the caret is
/// in the item's leading paragraph, otherwise the textblock itself.
fn movable_at_cursor(doc: &Node, pos: usize) -> Option<(Vec<usize>, usize)> {
    let r = resolve(doc, pos);
    if !r.parent().is_textblock() {
        return None;
    }
    let block_path = r.parent_path();
    let (&block_index, parent_slice) = block_path.split_last()?;
    let grand = r.node(-1)?;
    if grand.kind == NodeKind::ListItem && block_index == 0 {
        let (&item_index, list_slice) = parent_slice.split_last()?;
        return Some((list_slice.to_vec(), item_index));
    }
    Some((parent_slice.to_vec(), block_index))
}

fn move_sibling(
    editor: &mut Editor,
    doc: &Node,
    parent_path: &[usize],
    from: usize,
    to: usize,
    after: bool,
) -> bool {
    let Some(len) = node_at_path_ref(doc, parent_path).map(|n| n.content.len()) else {
        return false;
    };
    if from >= len || to >= len {
        return false;
    }
    let mut insert = to + usize::from(after);
    if from < insert {
        insert -= 1;
    }
    if insert == from {
        return false;
    }
    let mut new_doc = doc.clone();
    let node = {
        let Some(parent) = node_mut_at_path(&mut new_doc, parent_path) else {
            return false;
        };
        parent.content.remove(from)
    };
    {
        let Some(parent) = node_mut_at_path(&mut new_doc, parent_path) else {
            return false;
        };
        parent.content.insert(insert, node);
    }
    let mut moved_path = parent_path.to_vec();
    moved_path.push(insert);
    let Some(start) = before_of_path(&new_doc, &moved_path) else {
        return false;
    };
    let near = selection_near(&new_doc, start + 1, 1);
    editor.commit_doc(new_doc, Selection::cursor(near), None, true, true);
    true
}

/// Moves a block before/after another sibling block, or by one when
/// `direction` is given. List items move as items; top-level blocks move in
/// the document. Undo is one history step.
fn move_block(editor: &mut Editor, arg: &Value) -> bool {
    let doc = editor.state.doc.clone();
    if let Some(direction) = field(arg, "direction").and_then(Value::as_i64) {
        let sel = editor.state.selection;
        let at = field(arg, "pos")
            .and_then(Value::as_u64)
            .map(|v| v as usize)
            .unwrap_or_else(|| sel.from());
        let Some((parent_path, from)) = movable_at_cursor(&doc, at) else {
            return false;
        };
        let len = node_at_path_ref(&doc, &parent_path).map(|n| n.content.len()).unwrap_or(0);
        let target = from as i64 + direction;
        if target < 0 || target >= len as i64 {
            return false;
        }
        return move_sibling(
            editor,
            &doc,
            &parent_path,
            from,
            target as usize,
            direction > 0,
        );
    }
    let Some(from_pos) = field(arg, "from").and_then(|v| v.as_u64()) else {
        return false;
    };
    let Some(to_pos) = field(arg, "to").and_then(|v| v.as_u64()) else {
        return false;
    };
    let after = field(arg, "after").and_then(Value::as_bool).unwrap_or(false);
    let Some((from_parent, from)) = parent_and_index_at(&doc, from_pos as usize) else {
        return false;
    };
    let Some((to_parent, to)) = parent_and_index_at(&doc, to_pos as usize) else {
        return false;
    };
    if from_parent != to_parent {
        return false;
    }
    move_sibling(editor, &doc, &from_parent, from, to, after)
}

 fn cleanup_empty_ancestors(doc: &mut Node, path: &mut Vec<usize>) {
    while !path.is_empty() {
        let remove = match node_at_path_ref(doc, path) {
            Some(node) => {
                matches!(
                    node.kind,
                    NodeKind::BulletList
                        | NodeKind::OrderedList
                        | NodeKind::ListItem
                        | NodeKind::Blockquote
                ) && node.content.is_empty()
            }
            None => false,
        };
        if !remove {
            break;
        }
        let index = path.pop().unwrap_or(0);
        if let Some(parent) = node_mut_at_path(doc, path) {
            if index < parent.content.len() {
                parent.content.remove(index);
            }
        }
    }
}

/// Deletes the sibling node that begins at `pos` and removes now-empty
/// wrapper nodes (lists, list items, quotes). Keeps a trailing paragraph if
/// the document would otherwise become empty.
fn delete_block(editor: &mut Editor, arg: &Value) -> bool {
    let doc = editor.state.doc.clone();
    let Some(pos) = field(arg, "pos").and_then(Value::as_u64) else {
        return false;
    };
    let pos = pos as usize;
    let Some((parent_path, index)) = parent_and_index_at(&doc, pos) else {
        return false;
    };
    let mut node_path = parent_path.clone();
    node_path.push(index);
    let Some(start) = before_of_path(&doc, &node_path) else {
        return false;
    };
    let mut new_doc = doc;
    {
        let Some(parent) = node_mut_at_path(&mut new_doc, &parent_path) else {
            return false;
        };
        if index >= parent.content.len() {
            return false;
        }
        parent.content.remove(index);
    }
    let mut clean_path = parent_path.clone();
    cleanup_empty_ancestors(&mut new_doc, &mut clean_path);
    if new_doc.content.is_empty() {
        new_doc.content.push(Node::empty_paragraph());
    }
    let near = selection_near(&new_doc, start.min(new_doc.content_size()), 1);
    editor.commit_doc(new_doc, Selection::cursor(near), None, true, true);
    true
}

/// Inserts a copy of the sibling node at `pos` directly after it.
fn duplicate_block(editor: &mut Editor, arg: &Value) -> bool {
    let doc = editor.state.doc.clone();
    let Some(pos) = field(arg, "pos").and_then(Value::as_u64) else {
        return false;
    };
    let pos = pos as usize;
    let Some((parent_path, index)) = parent_and_index_at(&doc, pos) else {
        return false;
    };
    let mut node_path = parent_path.clone();
    node_path.push(index);
    let Some(node) = node_at_path_ref(&doc, &node_path).cloned() else {
        return false;
    };
    let mut new_doc = doc;
    {
        let Some(parent) = node_mut_at_path(&mut new_doc, &parent_path) else {
            return false;
        };
        let insert_at = (index + 1).min(parent.content.len());
        parent.content.insert(insert_at, node);
    }
    let mut added_path = parent_path.clone();
    added_path.push(index + 1);
    let Some(start) = before_of_path(&new_doc, &added_path) else {
        return false;
    };
    let near = selection_near(&new_doc, start + 1, 1);
    editor.commit_doc(new_doc, Selection::cursor(near), None, true, true);
    true
}

/// Parses Markdown and inserts the blocks after the sibling node at `pos`.
/// When the target lives in a list, pasted blocks become sibling list items.
fn paste_block_after(editor: &mut Editor, arg: &Value) -> bool {
    let Some(markdown) = field_string(arg, "markdown") else {
        return false;
    };
    let Some(pos) = field(arg, "pos").and_then(Value::as_u64) else {
        return false;
    };
    let pos = pos as usize;
    let doc = editor.state.doc.clone();
    let Some((parent_path, index)) = parent_and_index_at(&doc, pos) else {
        return false;
    };
    let Some(parent_node) = node_at_path_ref(&doc, &parent_path) else {
        return false;
    };
    let parent_kind = parent_node.kind;
    let parent_is_list = matches!(parent_kind, NodeKind::BulletList | NodeKind::OrderedList);
    let parent_is_task = parent_kind == NodeKind::BulletList
        && parent_node
            .content
            .iter()
            .any(|item| item.checked.is_some());
    let parsed = crate::parse::markdown_to_doc(&markdown);
    let clean = crate::sanitize::sanitize_doc(&parsed);
    let mut blocks = clean.content.clone();
    if blocks.is_empty() {
        return false;
    }
    if parent_is_list {
        let mut items = Vec::new();
        for block in blocks {
            if matches!(block.kind, NodeKind::BulletList | NodeKind::OrderedList) {
                items.extend(block.content.clone());
            } else if block.is_textblock() {
                let checked = if parent_is_task { Some(false) } else { None };
                items.push(Node::list_item(checked, vec![block]));
            } else {
                items.push(Node::list_item(None, vec![block]));
            }
        }
        blocks = items;
        if blocks.is_empty() {
            return false;
        }
    }
    let mut new_doc = doc;
    {
        let Some(parent) = node_mut_at_path(&mut new_doc, &parent_path) else {
            return false;
        };
        let insert_at = (index + 1).min(parent.content.len());
        parent.content.splice(insert_at..insert_at, blocks);
    }
    let mut first_path = parent_path.clone();
    first_path.push(index + 1);
    let Some(start) = before_of_path(&new_doc, &first_path) else {
        return false;
    };
    let near = selection_near(&new_doc, start + 1, 1);
    editor.commit_doc(new_doc, Selection::cursor(near), None, true, true);
    true
}

/// Markdown for the sibling node beginning at `pos` (used by block copy/cut).
pub fn block_markdown_at(doc: &Node, pos: usize) -> Option<String> {
    let (parent_path, index) = parent_and_index_at(doc, pos)?;
    let mut node_path = parent_path.clone();
    node_path.push(index);
    let mut current = node_at_path_ref(doc, &node_path)?.clone();
    // Rebuild the ancestor wrapper chain with only this child so list items
    // and quoted blocks serialize with their markers.
    let mut path = parent_path;
    while !path.is_empty() {
        let parent = node_at_path_ref(doc, &path)?.clone();
        let mut wrapper = parent;
        wrapper.content = vec![current];
        current = wrapper;
        path.pop();
    }
    Some(crate::markdown::markdown_from_doc(&Node::doc(vec![current])))
}

/// Inserts the next block after the block at `pos` in its parent and puts the
/// caret in it: a new list item in a list, otherwise an empty paragraph.
fn insert_block_after(editor: &mut Editor, arg: &Value) -> bool {
    let doc = editor.state.doc.clone();
    let Some(pos) = field(arg, "pos").and_then(|v| v.as_u64()) else {
        return false;
    };
    let Some((parent_path, index)) = parent_and_index_at(&doc, pos as usize) else {
        return false;
    };
    let Some(parent) = node_at_path_ref(&doc, &parent_path) else {
        return false;
    };
    let new_node = match parent.kind {
        NodeKind::BulletList | NodeKind::OrderedList => {
            let task = parent.content.iter().any(|item| item.checked.is_some());
            Node::list_item(task.then_some(false), vec![Node::empty_paragraph()])
        }
        NodeKind::Doc | NodeKind::Blockquote | NodeKind::ListItem => Node::empty_paragraph(),
        _ => return false,
    };
    let insert = index + 1;
    let mut new_doc = doc;
    {
        let Some(parent) = node_mut_at_path(&mut new_doc, &parent_path) else {
            return false;
        };
        parent.content.insert(insert, new_node);
    }
    let mut added_path = parent_path;
    added_path.push(insert);
    let Some(start) = before_of_path(&new_doc, &added_path) else {
        return false;
    };
    let near = selection_near(&new_doc, start + 1, 1);
    editor.commit_doc(new_doc, Selection::cursor(near), None, true, true);
    true
}

fn insert_block(editor: &mut Editor, node: Node) -> bool {
    let doc = editor.state.doc.clone();
    let sel = editor.state.selection;
    if press_touches_red(&doc, &sel) {
        return true;
    }
    let r = resolve(&doc, sel.from());
    let paragraph_empty = r.parent().kind == NodeKind::Paragraph && r.parent().content_size() == 0;
    let start = if paragraph_empty {
        r.before(r.depth())
    } else {
        sel.from()
    };
    let mut new_doc = doc;
    splice_range(
        &mut new_doc,
        sel.from(),
        sel.to(),
        &Frag::Blocks(vec![node]),
    );
    if new_doc.last_child().map(|n| n.kind) != Some(NodeKind::Paragraph) {
        new_doc.content.push(Node::empty_paragraph());
    }
    let target = start.min(new_doc.content_size());
    let near = selection_near(&new_doc, target, 1);
    editor.commit_doc(new_doc, Selection::cursor(near), None, true, true);
    true
}

/// Ensure a trailing empty top-level paragraph and place the caret at its
/// content start. Reuses an existing trailing empty paragraph. Exposed both
/// as the `appendParagraph` command and for direct GPUI use.
pub fn append_paragraph(editor: &mut Editor) -> bool {
    let mut new_doc = editor.state.doc.clone();
    let caret = match new_doc.content.last() {
        Some(last) if last.kind == NodeKind::Paragraph && last.content_size() == 0 => {
            let index = new_doc.content.len() - 1;
            before_of_path(&new_doc, &[index]).unwrap_or(0) + 1
        }
        _ => {
            let caret = new_doc.content_size() + 1;
            new_doc.content.push(Node::empty_paragraph());
            caret
        }
    };
    editor.commit_doc(new_doc, Selection::cursor(caret), None, true, true);
    true
}

pub fn insert_table_node(rows: usize, cols: usize) -> Node {
    let header: Vec<Node> = (0..cols)
        .map(|_| Node::table_header(None, vec![Node::empty_paragraph()]))
        .collect();
    let mut table_rows = vec![Node::table_row(header)];
    for _ in 1..rows {
        let cells: Vec<Node> = (0..cols)
            .map(|_| Node::table_cell(None, vec![Node::empty_paragraph()]))
            .collect();
        table_rows.push(Node::table_row(cells));
    }
    Node::table(table_rows)
}

fn insert_table(editor: &mut Editor, arg: &Value) -> bool {
    let rows = clamp_count(field(arg, "rows"), 3, 50);
    let cols = clamp_count(field(arg, "cols"), 3, 12);
    insert_block(editor, insert_table_node(rows, cols));
    true
}

// ---------------------------------------------------------------------------
// Review helpers
// ---------------------------------------------------------------------------

pub(crate) fn press_touches_red(doc: &Node, sel: &Selection) -> bool {
    if !sel.empty() {
        return range_has_protection(doc, sel.from(), sel.to());
    }
    let adjacent = |pos: usize| {
        protected_ranges(doc)
            .iter()
            .any(|range| pos >= range.from.saturating_sub(1) && pos <= range.to)
    };
    adjacent(sel.from()) || (sel.from() > 0 && adjacent(sel.from() - 1))
}

pub(crate) fn inside_red_text(doc: &Node, pos: usize) -> bool {
    let mut merged: Vec<(usize, usize)> = Vec::new();
    for range in protected_ranges(doc) {
        if let Some(last) = merged.last_mut() {
            if range.from <= last.1 {
                last.1 = last.1.max(range.to);
                continue;
            }
        }
        merged.push((range.from, range.to));
    }
    merged.iter().any(|(from, to)| *from < pos && pos < *to)
}

pub(crate) fn delete_outside_selection(editor: &mut Editor, direction: i32, word: bool) -> bool {
    let sel = editor.state.selection;
    let has_removed = editor.has_removed_marks();
    let (from, to) = if !sel.empty() {
        (sel.from(), sel.to())
    } else if !word && !has_removed {
        let doc = &editor.state.doc;
        let Some((from, to)) = adjacent_unit_range(doc, sel.from(), direction) else {
            return true;
        };
        (from, to)
    } else {
        let doc = &editor.state.doc;
        let Some(cursor) = nearest_editable_char(doc, sel.from(), direction, has_removed) else {
            return true;
        };
        let mut from = cursor as i64;
        let mut to = cursor as i64 + 1;
        let size = doc.content_size() as i64;
        if word && direction < 0 {
            while from > 0
                && (!has_removed || !position_is_protected(doc, (from - 1) as usize))
                && !is_white_text(&text_between(
                    doc,
                    (from - 1).max(0) as usize,
                    from as usize,
                    None,
                    None,
                ))
            {
                from -= 1;
            }
        } else if word && direction > 0 {
            while to < size
                && (!has_removed || !position_is_protected(doc, to as usize))
                && !is_white_text(&text_between(
                    doc,
                    to as usize,
                    (to + 1).min(size) as usize,
                    None,
                    None,
                ))
            {
                to += 1;
            }
        }
        let from = from.clamp(0, size) as usize;
        let to = to.clamp(from as i64, size) as usize;
        (from, to)
    };
    editor.delete_range_editable(from, to);
    true
}

/// The grapheme cluster or inline atom directly before/after `pos` within
/// its textblock. Used by plain Backspace/Delete when the keymap leaves the
/// edit to the browser's default inline behaviour.
fn adjacent_unit_range(doc: &Node, pos: usize, direction: i32) -> Option<(usize, usize)> {
    let r = resolve(doc, pos);
    if !r.parent().is_textblock() {
        return None;
    }
    let parent = r.parent();
    let offset = r.parent_offset();
    let size = parent.content_size();
    let content_start = r.start(r.depth());
    if direction < 0 {
        if offset == 0 {
            return None;
        }
        let mut acc = 0usize;
        for child in &parent.content {
            let cs = acc;
            let ce = cs + child.node_size();
            acc = ce;
            if offset > cs && offset <= ce {
                if child.is_text() {
                    let local_end = offset - cs;
                    let text = &child.text;
                    let byte_end = utf16_to_byte(text, local_end);
                    let mut cluster_start = byte_end;
                    for (idx, g) in text.grapheme_indices(true) {
                        let end = idx + g.len();
                        if end >= byte_end {
                            cluster_start = idx;
                            break;
                        }
                    }
                    let start_utf16 = text[..cluster_start].encode_utf16().count();
                    return Some((
                        content_start + cs + start_utf16,
                        content_start + cs + local_end,
                    ));
                }
                return Some((content_start + cs, content_start + ce));
            }
        }
        None
    } else {
        if offset >= size {
            return None;
        }
        let mut acc = 0usize;
        for child in &parent.content {
            let cs = acc;
            let ce = cs + child.node_size();
            acc = ce;
            if offset >= cs && offset < ce {
                if child.is_text() {
                    let local_start = offset - cs;
                    let text = &child.text;
                    let byte_start = utf16_to_byte(text, local_start);
                    let mut end_byte = text.len();
                    for (idx, g) in text.grapheme_indices(true) {
                        let end = idx + g.len();
                        if end > byte_start {
                            end_byte = end;
                            break;
                        }
                    }
                    let end_utf16 = text[..end_byte].encode_utf16().count();
                    return Some((
                        content_start + cs + local_start,
                        content_start + cs + end_utf16,
                    ));
                }
                return Some((content_start + cs, content_start + ce));
            }
        }
        None
    }
}

fn is_white_text(text: &str) -> bool {
    let t = if text.is_empty() { " " } else { text };
    t.chars().all(|c| c.is_whitespace())
}

fn nearest_editable_char(
    doc: &Node,
    pos: usize,
    direction: i32,
    has_removed: bool,
) -> Option<usize> {
    let size = doc.content_size() as i64;
    let mut cursor: i64 = if direction < 0 {
        (pos as i64 - 1).min(size)
    } else {
        pos as i64
    };
    if !has_removed {
        return if cursor >= 0 && cursor < size {
            Some(cursor as usize)
        } else {
            None
        };
    }
    let limit = if direction < 0 { 0i64 } else { size };
    while cursor >= 0 && cursor < size {
        if !position_is_protected(doc, cursor as usize) {
            return Some(cursor as usize);
        }
        cursor += direction as i64;
        if (direction < 0 && cursor < limit) || (direction > 0 && cursor >= limit) {
            break;
        }
    }
    None
}

fn restore_removed(editor: &mut Editor, all: bool) -> bool {
    let doc = editor.state.doc.clone();
    let sel = editor.state.selection;
    let ranges = protected_ranges(&doc);
    let selected: Vec<(usize, usize)> = if all {
        ranges.iter().map(|r| (r.from, r.to)).collect()
    } else {
        ranges
            .iter()
            .filter(|r| r.to > sel.from() && r.from < sel.to())
            .map(|r| (r.from, r.to))
            .collect()
    };
    if selected.is_empty() {
        return true;
    }
    let mut new_doc = doc;
    for (from, to) in &selected {
        remove_mark_range(&mut new_doc, *from, *to, MarkKind::Removed);
    }
    for (from, to) in &selected {
        set_row_kind_removed_to_current(&mut new_doc, *from, *to);
    }
    editor.commit_doc(new_doc, sel, None, true, true);
    true
}

// ---------------------------------------------------------------------------
// turnInto / toggleList
// ---------------------------------------------------------------------------

fn set_block_type(editor: &mut Editor, kind: NodeKind, level: Option<u8>) -> bool {
    let doc = editor.state.doc.clone();
    let sel = editor.state.selection;
    let mut targets: Vec<(usize, Node)> = Vec::new();
    nodes_between(&doc, sel.from(), sel.to(), &mut |node, pos| {
        if node.is_textblock() {
            let rp = resolve(&doc, pos + 1);
            let parent_depth = rp.depth().saturating_sub(1);
            if let Some(parent) = rp.node(-1).cloned() {
                let idx = rp.index(parent_depth);
                let idx_after = rp.index_after(parent_depth);
                let already = match kind {
                    NodeKind::Paragraph => node.kind == NodeKind::Paragraph,
                    NodeKind::Heading => {
                        node.kind == NodeKind::Heading && node.level == level.unwrap_or(1)
                    }
                    NodeKind::CodeBlock => {
                        node.kind == NodeKind::CodeBlock && node.language.is_none()
                    }
                    _ => false,
                };
                if !already && can_replace_with(&parent, idx, idx_after, kind) {
                    targets.push((pos, node.clone()));
                }
            }
        }
        true
    });
    if targets.is_empty() {
        return false;
    }
    let mut new_doc = doc;
    for (pos, node) in targets.iter().rev() {
        let new_node = convert_textblock(node, kind, level);
        let size = node.node_size();
        splice_range(
            &mut new_doc,
            *pos,
            *pos + size,
            &Frag::Blocks(vec![new_node]),
        );
    }
    let new_sel = normalize_selection(&new_doc, sel.anchor, sel.head);
    editor.commit_doc(new_doc, new_sel, None, true, true);
    true
}

fn turn_into(editor: &mut Editor, arg: &Value) -> bool {
    let kind = match arg {
        Value::String(s) => s.clone(),
        _ => return false,
    };
    match kind.as_str() {
        "paragraph" => {
            let r = resolve(&editor.state.doc, editor.state.selection.from());
            match r.node(-1).map(|n| n.kind) {
                Some(NodeKind::ListItem) => lift_list_item(editor),
                Some(NodeKind::Blockquote) => lift_blockquote(editor),
                _ => set_block_type(editor, NodeKind::Paragraph, None),
            }
        }
        "heading1" => set_block_type(editor, NodeKind::Heading, Some(1)),
        "heading2" => set_block_type(editor, NodeKind::Heading, Some(2)),
        "heading3" => set_block_type(editor, NodeKind::Heading, Some(3)),
        "codeBlock" => set_block_type(editor, NodeKind::CodeBlock, None),
        "blockquote" => {
            let r = resolve(&editor.state.doc, editor.state.selection.from());
            let inside = r.node(-1).map(|n| n.kind) == Some(NodeKind::Blockquote);
            if inside {
                if lift_blockquote(editor) {
                    true
                } else {
                    false
                }
            } else {
                wrap_selection_in_blockquote(editor)
            }
        }
        "taskList" => toggle_task_list(editor),
        "bulletList" | "orderedList" => {
            let target = if kind == "bulletList" {
                NodeKind::BulletList
            } else {
                NodeKind::OrderedList
            };
            let r = resolve(&editor.state.doc, editor.state.selection.from());
            let in_list = r.node(-1).map(|n| n.kind) == Some(target);
            if in_list {
                lift_list_item(editor)
            } else {
                wrap_in_list(editor, target)
            }
        }
        _ => false,
    }
}

fn toggle_list(editor: &mut Editor, arg: &Value) -> bool {
    let kind = match arg {
        Value::String(s) => s.clone(),
        _ => return false,
    };
    if kind == "paragraph" {
        return lift_list_item(editor);
    }
    turn_into(editor, arg)
}

// ---------------------------------------------------------------------------
// Command implementations that need direct state access
// ---------------------------------------------------------------------------

fn set_comment(editor: &mut Editor, arg: &Value) -> bool {
    let id = match field(arg, "id") {
        Some(v) if js_truthy(v) => js_to_string(v),
        _ => editor.next_comment_id(),
    };
    let body = field_unless_null(arg, "body");
    let author = field_unless_null(arg, "author");
    let mark = Mark::Comment { id, body, author };
    apply_mark(editor, mark, false, false)
}

fn unset_comment(editor: &mut Editor, arg: &Value) -> bool {
    let doc = editor.state.doc.clone();
    let sel = editor.state.selection;
    let id_filter = field(arg, "id").filter(|v| !v.is_null()).map(js_to_string);
    let from = sel.from();
    let to = sel.to();
    if from == to {
        return true;
    }
    let mut ranges: Vec<(usize, usize)> = Vec::new();
    nodes_between(&doc, from, to, &mut |node, pos| {
        if let Some(Mark::Comment { id, .. }) = node.get_mark(MarkKind::Comment) {
            if id_filter.as_ref().map(|f| f == id).unwrap_or(true) {
                let start = from.max(pos);
                let end = to.min(pos + node.node_size());
                if end > start {
                    ranges.push((start, end));
                }
            }
        }
        true
    });
    if ranges.is_empty() {
        return true;
    }
    let mut new_doc = doc;
    for (a, b) in ranges {
        remove_mark_range(&mut new_doc, a, b, MarkKind::Comment);
    }
    editor.commit_doc(new_doc, sel, None, true, true);
    true
}

fn clear_formatting(editor: &mut Editor) -> bool {
    let doc = editor.state.doc.clone();
    let sel = editor.state.selection;
    if sel.empty() {
        if let Some(stored) = editor.state.stored_marks.clone() {
            if !stored.is_empty() {
                let mut next = stored;
                for kind in crate::model::FORMAT_MARKS {
                    remove_mark_from_set(&mut next, kind);
                }
                editor.commit_selection(sel, Some(next));
                return true;
            }
        }
    }
    let gaps = editable_gaps(&doc, sel.from(), sel.to());
    if gaps.is_empty() {
        return true;
    }
    let mut new_doc = doc;
    for (from, to) in &gaps {
        for kind in crate::model::FORMAT_MARKS {
            remove_mark_range(&mut new_doc, *from, *to, kind);
        }
    }
    // If selection was empty and storedMarks existed but empty, still commit.
    if sel.empty() && editor.state.stored_marks.is_some() {
        editor.commit_selection(sel, None);
        return true;
    }
    editor.commit_doc(new_doc, sel, None, true, true);
    true
}

fn set_task_checked(editor: &mut Editor, pos: usize, checked: Option<bool>) -> bool {
    let doc = editor.state.doc.clone();
    let Some(node) = node_at(&doc, pos) else {
        return false;
    };
    if node.kind != NodeKind::ListItem
        || node.checked.is_none()
        || node.row_kind == RowKind::Removed
    {
        return false;
    }
    let next_checked = checked.unwrap_or(!node.checked.unwrap_or(false));
    let mut new_doc = doc;
    if let Some(target) = node_at_mut(&mut new_doc, pos) {
        target.checked = Some(next_checked);
    }
    let sel = editor.state.selection;
    editor.commit_doc(new_doc, sel, None, true, true);
    true
}

/// Insert a literal newline text node, as Enter does in a CodeBlock.
/// A hard_break would violate the CodeBlock inline schema.
fn insert_code_newline(editor: &mut Editor) -> bool {
    let doc = editor.state.doc.clone();
    let sel = editor.state.selection;
    let mut new_doc = doc;
    delete_range(&mut new_doc, sel.from(), sel.to());
    insert_inline_at(&mut new_doc, sel.from(), &[Node::text("\n", Vec::new())]);
    let new_sel = normalize_selection(&new_doc, sel.from() + 1, sel.from() + 1);
    editor.commit_doc(new_doc, new_sel, None, true, true);
    true
}

pub(crate) fn insert_hard_break(editor: &mut Editor) -> bool {
    let doc = editor.state.doc.clone();
    let sel = editor.state.selection;
    if press_touches_red(&doc, &sel) {
        return true;
    }
    if resolve(&doc, sel.from()).parent().kind == NodeKind::CodeBlock {
        return insert_code_newline(editor);
    }
    let mut new_doc = doc;
    delete_range(&mut new_doc, sel.from(), sel.to());
    let node = Node::hard_break(Vec::new());
    insert_inline_at(&mut new_doc, sel.from(), &[node]);
    let target = (sel.from() + 1).min(new_doc.content_size());
    let new_sel = normalize_selection(&new_doc, target, target);
    // Stored marks are cleared to an explicit empty set.
    editor.commit_doc(new_doc, new_sel, Some(Vec::new()), true, true);
    true
}

// ---------------------------------------------------------------------------
// Keyboard enter flow
// ---------------------------------------------------------------------------

pub fn enter_flow(editor: &mut Editor) -> bool {
    let doc = editor.state.doc.clone();
    let sel = editor.state.selection;
    let r = resolve(&doc, sel.from());

    // code blocks insert a newline (Shift+Enter shares this path).
    if r.parent().kind == NodeKind::CodeBlock {
        return insert_code_newline(editor);
    }

    // list items: split or exit.
    if let Some(ctx) = find_list_item_ctx(&r) {
        let list_path = r.path_to_node(ctx.list_depth);
        let item_path = r.path_to_node(ctx.item_depth);
        let item_before_old = path_before(&doc, &item_path);
        let item_node = r.node(ctx.item_depth as isize).cloned().unwrap();
        let paragraph_index_in_item = r.index(ctx.item_depth);
        let paragraph = r.parent().clone();
        let local = sel.from().saturating_sub(r.start(r.depth()));
        let item_is_only_paragraph = item_node.content.len() == 1;
        if paragraph.content_size() == 0 && item_is_only_paragraph && sel.empty() {
            // Exit the list: lift the item out as a paragraph.
            let list_node = r.node(ctx.list_depth as isize).cloned().unwrap();
            let list_before = path_before(&doc, &list_path);
            let before_items: Vec<Node> = list_node.content[..ctx.item_index].to_vec();
            let after_items: Vec<Node> = list_node.content[ctx.item_index + 1..].to_vec();
            let mut replacement: Vec<Node> = Vec::new();
            let list_kind = list_node.kind;
            if !before_items.is_empty() {
                replacement.push(list_node_from_kind(list_kind, &list_node, before_items));
            }
            let lifted: Vec<Node> = item_node.content.clone();
            let lifted_index = replacement.len();
            replacement.extend(lifted.clone());
            if !after_items.is_empty() {
                replacement.push(list_node_from_kind(list_kind, &list_node, after_items));
            }
            let parent_path = r.path_to_node(ctx.list_depth.saturating_sub(1));
            let list_index = *list_path.last().unwrap_or(&0);
            let mut new_doc = doc;
            let parent = node_mut_at_path(&mut new_doc, &parent_path).unwrap();
            parent.content.splice(list_index..=list_index, replacement);
            let parent_content_start = content_start_of_path(&new_doc, &parent_path);
            let parent_node = node_mut_at_path(&mut new_doc, &parent_path)
                .map(|n| n.clone())
                .unwrap();
            let lifted_before = child_before_pos(
                &parent_node,
                parent_content_start,
                list_index + lifted_index,
            );
            let new_sel = Selection::cursor(lifted_before + 1);
            let _ = (list_before, item_before_old);
            editor.commit_doc(new_doc, new_sel, None, true, true);
            return true;
        }
        // Split the list item at the caret.
        let split_local = local.min(paragraph.content_size());
        let (left_para, right_para) = split_node_at_content(&paragraph, split_local);
        if !sel.empty() {
            // Delete the selected range first inside the right part.
        }
        let mut new_doc = doc;
        let item_mut = node_mut_at_path(&mut new_doc, &item_path).unwrap();
        let checked = item_mut.checked;
        // Remaining inline content for the right-hand item: right_para plus trailing blocks.
        let old_item = node_mut_at_path(&mut new_doc, &item_path).unwrap().clone();
        let mut first_item_children: Vec<Node> =
            old_item.content[..paragraph_index_in_item].to_vec();
        first_item_children.push(left_para);
        let mut second_children: Vec<Node> = vec![right_para];
        second_children.extend(
            old_item.content[paragraph_index_in_item + 1..]
                .iter()
                .cloned(),
        );
        let new_checked = match checked {
            Some(_) => Some(false),
            None => None,
        };
        let second_item = Node::list_item(new_checked, second_children);
        let first_item = Node::list_item(checked, first_item_children);
        let second_item_size = second_item.node_size();
        let list_mut = node_mut_at_path(&mut new_doc, &list_path).unwrap();
        list_mut.content[ctx.item_index] = first_item;
        list_mut.content.insert(ctx.item_index + 1, second_item);
        // Selection at the start of the new item's first paragraph content.
        let list_before = path_before(&new_doc, &list_path);
        let list_node = node_mut_at_path(&mut new_doc, &list_path)
            .map(|n| n.clone())
            .unwrap();
        let first_item_before = child_before_pos(&list_node, list_before + 1, ctx.item_index);
        let new_item_before = first_item_before + list_node.content[ctx.item_index].node_size();
        let new_sel = Selection::cursor(new_item_before + 2);
        let _ = second_item_size;
        editor.commit_doc(new_doc, new_sel, None, true, true);
        return true;
    }

    // liftEmptyBlock: an empty textblock inside a wrapper (a quote) is lifted
    // out of it, splitting the wrapper around the lifted block.
    if sel.empty() && r.parent().is_textblock() && r.parent().content_size() == 0 && r.depth() >= 2
    {
        if lift_empty_block(editor) {
            return true;
        }
    }

    // splitBlock: split the current textblock at the caret.
    let block_depth = r.depth();
    if block_depth == 0 {
        return false;
    }
    let block_path = r.path_to_node(block_depth);
    let parent_path = r.path_to_node(block_depth - 1);
    let block_before = path_before(&doc, &block_path);
    let local = sel.from().saturating_sub(r.start(block_depth));
    let mut new_doc = doc;
    if !sel.empty() {
        delete_range(&mut new_doc, sel.from(), sel.to());
    }
    let current_block = node_mut_at_path(&mut new_doc, &block_path)
        .map(|n| n.clone())
        .unwrap();
    let split_at = local.min(current_block.content_size());
    let (left, right) = split_node_at_content(&current_block, split_at);
    let new_kind = if current_block.kind == NodeKind::Heading {
        NodeKind::Paragraph
    } else {
        current_block.kind
    };
    let mut right_block = right;
    if right_block.kind != new_kind {
        right_block = Node::paragraph(right_block.content.clone());
    }
    let right_size_start = block_before + left.node_size();
    let block_index = *block_path.last().unwrap_or(&0);
    if let Some(parent) = node_mut_at_path(&mut new_doc, &parent_path) {
        parent.content[block_index] = left;
        parent.content.insert(block_index + 1, right_block);
    }
    let new_sel = Selection::cursor(right_size_start + 1);
    editor.commit_doc(new_doc, new_sel, None, true, true);
    true
}

/// Lift an empty block out of its parent wrapper (used after Enter on an empty quote).
fn lift_empty_block(editor: &mut Editor) -> bool {
    let doc = editor.state.doc.clone();
    let sel = editor.state.selection;
    let r = resolve(&doc, sel.from());
    if !sel.empty() || !r.parent().is_textblock() || r.parent().content_size() != 0 {
        return false;
    }
    if r.depth() < 2 {
        return false;
    }
    let textblock_node = r.parent().clone();
    let textblock_index = r.index(r.depth() - 1);
    let parent_depth = r.depth() - 1;
    let parent = r.node(parent_depth as isize).cloned().unwrap();
    if parent.kind != NodeKind::Blockquote {
        return false;
    }
    let parent_path = r.path_to_node(parent_depth);
    let parent_before = path_before(&doc, &parent_path);
    let parent_size = parent.node_size();
    let before_children: Vec<Node> = parent.content[..textblock_index].to_vec();
    let after_children: Vec<Node> = parent.content[textblock_index + 1..].to_vec();
    let mut replacement: Vec<Node> = Vec::new();
    if !before_children.is_empty() {
        let mut q = Node::blockquote(before_children);
        q.row_kind = parent.row_kind;
        replacement.push(q);
    }
    let lifted_before = replacement.iter().map(|n| n.node_size()).sum::<usize>();
    replacement.push(textblock_node);
    if !after_children.is_empty() {
        let mut q = Node::blockquote(after_children);
        q.row_kind = parent.row_kind;
        replacement.push(q);
    }
    let mut new_doc = doc;
    splice_range(
        &mut new_doc,
        parent_before,
        parent_before + parent_size,
        &Frag::Blocks(replacement),
    );
    let new_sel = Selection::cursor(parent_before + lifted_before + 1);
    editor.commit_doc(new_doc, new_sel, None, true, true);
    true
}

// ---------------------------------------------------------------------------
// Dispatcher
// ---------------------------------------------------------------------------

pub fn run_command(editor: &mut Editor, name: &str, arg: &Value) -> bool {
    match name {
        "toggleBold" => apply_mark(editor, Mark::Strong, false, true),
        "toggleItalic" => apply_mark(editor, Mark::Em, false, true),
        "toggleUnderline" => apply_mark(editor, Mark::Underline, false, true),
        "toggleStrike" => apply_mark(editor, Mark::Strike, false, true),
        "toggleCode" => apply_mark(editor, Mark::Code, false, true),
        "clearFormatting" => clear_formatting(editor),
        "setLink" => {
            let href = field_string(arg, "href")
                .map(|s| safe_href(&s))
                .unwrap_or(None);
            match href {
                Some(href) => {
                    let mark = Mark::Link {
                        href: Some(href),
                        title: truthy_string(arg, "title"),
                    };
                    apply_mark(editor, mark, false, false)
                }
                None => apply_mark(
                    editor,
                    Mark::Link {
                        href: None,
                        title: None,
                    },
                    true,
                    false,
                ),
            }
        }
        "unsetLink" => apply_mark(
            editor,
            Mark::Link {
                href: None,
                title: None,
            },
            true,
            false,
        ),
        "setColor" => {
            let color = field_string(arg, "color").and_then(|s| safe_color(&s));
            match color {
                Some(color) => apply_mark(editor, Mark::color(Some(color)), false, false),
                None => apply_mark(editor, Mark::color(None), true, false),
            }
        }
        "setHighlight" => {
            let color = field_string(arg, "color")
                .and_then(|s| safe_color(&s))
                .unwrap_or_else(|| "#fff3a3".to_string());
            apply_mark(editor, Mark::highlight(Some(color)), false, false)
        }
        "clearHighlight" => apply_mark(editor, Mark::highlight(None), true, false),
        "setComment" => set_comment(editor, arg),
        "unsetComment" => unset_comment(editor, arg),
        "turnInto" => turn_into(editor, arg),
        "toggleList" => toggle_list(editor, arg),
        "toggleTaskItem" => {
            let pos = match arg.get("pos") {
                Some(Value::Number(n)) if n.is_i64() || n.is_u64() => {
                    n.as_i64().map(|v| v as usize)
                }
                _ => None,
            };
            let checked = match field(arg, "checked") {
                Some(Value::Bool(b)) => Some(*b),
                _ => None,
            };
            match pos {
                Some(pos) => set_task_checked(editor, pos, checked),
                None => false,
            }
        }
        "insertImage" => {
            let Some(src) = field_string(arg, "src").and_then(|s| safe_src(&s)) else {
                return false;
            };
            let alt = field_unless_null(arg, "alt");
            let title = truthy_string(arg, "title");
            let node = Node::image(src, alt, title, Vec::new());
            let sel = editor.state.selection;
            editor.replace_editable(sel.from(), sel.to(), vec![node], true)
        }
        "insertTable" => insert_table(editor, arg),
        "appendParagraph" => append_paragraph(editor),
        "insertDivider" => {
            insert_block(editor, Node::hr());
            true
        }
        "addRowBefore" => add_row(editor, false),
        "addRowAfter" => add_row(editor, true),
        "deleteRow" => delete_row(editor),
        "addColumnBefore" => add_column(editor, false),
        "addColumnAfter" => add_column(editor, true),
        "deleteColumn" => delete_column(editor),
        "deleteTable" => delete_table(editor),
        "setCellAlign" => set_cell_align(editor, arg),
        "moveBlock" => move_block(editor, arg),
        "deleteBlock" => delete_block(editor, arg),
        "duplicateBlock" => duplicate_block(editor, arg),
        "pasteBlockAfter" => paste_block_after(editor, arg),
        "insertBlockAfter" => insert_block_after(editor, arg),
        "insertEquation" => {
            let latex = clamp_latex(&field_unless_null(arg, "latex"));
            let node = Node::equation(latex, Vec::new());
            let sel = editor.state.selection;
            editor.replace_editable(sel.from(), sel.to(), vec![node], true)
        }
        "editEquation" => {
            let doc = editor.state.doc.clone();
            let sel = editor.state.selection;
            let r = resolve(&doc, sel.from());
            let candidates: [(Option<&Node>, isize); 2] =
                [(r.node_before(), -1), (r.node_after(), 0)];
            for (node, side) in candidates {
                let Some(node) = node else { continue };
                if node.kind != NodeKind::Equation {
                    continue;
                }
                if node.is_marked_removed() {
                    return true;
                }
                let pos = if side < 0 {
                    sel.from().saturating_sub(node.node_size())
                } else {
                    sel.from()
                };
                let latex = clamp_latex(&field_unless_null(arg, "latex"));
                let mut new_doc = doc.clone();
                splice_range(
                    &mut new_doc,
                    pos,
                    pos + node.node_size(),
                    &Frag::Inline(vec![Node::equation(latex, node.marks.clone())]),
                );
                editor.commit_doc(new_doc, sel, None, true, true);
                return true;
            }
            false
        }
        "insertText" => {
            let text = js_to_string(arg);
            let doc = editor.state.doc.clone();
            let sel = editor.state.selection;
            let base = editor
                .state
                .stored_marks
                .clone()
                .unwrap_or_else(|| resolve(&doc, sel.from()).marks());
            let marks: Vec<Mark> = base
                .into_iter()
                .filter(|m| !matches!(m.kind(), MarkKind::Removed | MarkKind::Comment))
                .collect();
            let node = Node::text(text, marks);
            editor.replace_editable(sel.from(), sel.to(), vec![node], true)
        }
        "deleteBackward" => delete_outside_selection(editor, -1, false),
        "deleteForward" => delete_outside_selection(editor, 1, false),
        "deleteWordBackward" => delete_outside_selection(editor, -1, true),
        "deleteWordForward" => delete_outside_selection(editor, 1, true),
        "undo" => editor.undo(),
        "redo" => editor.redo(),
        "restoreRemoved" => restore_removed(editor, false),
        "restoreAllRemoved" => restore_removed(editor, true),
        "copySelection" => editor.copy_selection_text().is_some(),
        _ => false,
    }
}

// --- pub(crate) wrappers used by input.rs ---
pub(crate) fn can_replace_with_rule(
    parent: &Node,
    start_index: usize,
    end_index: usize,
    new_kind: NodeKind,
) -> bool {
    can_replace_with(parent, start_index, end_index, new_kind)
}
pub(crate) fn block_range_pub(doc: &Node, from: usize, to: usize) -> Option<BlockRange> {
    block_range(doc, from, to)
}
pub(crate) fn content_start_of_path_pub(doc: &Node, path: &[usize]) -> usize {
    content_start_of_path(doc, path)
}
pub(crate) fn path_before_pub(doc: &Node, path: &[usize]) -> usize {
    path_before(doc, path)
}
pub(crate) fn press_touches_red_pub(doc: &Node, sel: &Selection) -> bool {
    press_touches_red(doc, sel)
}
pub(crate) fn inside_red_text_pub(doc: &Node, pos: usize) -> bool {
    inside_red_text(doc, pos)
}
pub(crate) fn delete_outside_selection_pub(
    editor: &mut Editor,
    direction: i32,
    word: bool,
) -> bool {
    delete_outside_selection(editor, direction, word)
}
pub(crate) fn insert_hard_break_pub(editor: &mut Editor) -> bool {
    insert_hard_break(editor)
}
pub(crate) fn sink_list_item_pub(editor: &mut Editor) -> bool {
    sink_list_item(editor)
}
pub(crate) fn lift_list_item_pub(editor: &mut Editor) -> bool {
    lift_list_item(editor)
}
pub(crate) fn tab_in_table_pub(editor: &mut Editor) -> bool {
    tab_in_table(editor)
}
pub(crate) fn go_to_next_cell_pub(editor: &mut Editor, direction: i32) -> bool {
    go_to_next_cell(editor, direction)
}
pub(crate) fn table_context_pub(doc: &Node, pos: usize) -> bool {
    table_context(doc, pos).is_some()
}
