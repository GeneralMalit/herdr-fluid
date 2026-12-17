//! Positional tree editing primitives.
//!
//! The JavaScript core relies on ProseMirror's transform pipeline. This port
//! keeps the same positional model and implements the operations the editor
//! needs directly on the tree.

use crate::model::{
    add_mark_to_set, remove_mark_from_set, utf16_len, utf16_slice, Mark, MarkKind, Node, NodeKind,
};
use crate::pos::{descendants, resolve};

#[derive(Clone, Debug)]
pub enum Frag {
    /// Inline content (text and inline atoms) inserted into a textblock or
    /// joined into surrounding textblocks.
    Inline(Vec<Node>),
    /// Block nodes inserted into a container (splitting surrounding blocks as
    /// needed).
    Blocks(Vec<Node>),
    /// Pure deletion.
    Empty,
}

pub fn merge_text_nodes(content: &mut Vec<Node>) {
    let mut out: Vec<Node> = Vec::with_capacity(content.len());
    for node in content.drain(..) {
        if node.is_text() && node.text.is_empty() {
            continue;
        }
        if let Some(last) = out.last_mut() {
            if last.is_text() && node.is_text() && last.marks == node.marks {
                last.text.push_str(&node.text);
                continue;
            }
        }
        out.push(node);
    }
    *content = out;
}

/// Split inline content at a UTF-16 offset (relative to the content start).
pub fn split_inline_at(content: &[Node], offset: usize) -> (Vec<Node>, Vec<Node>) {
    let mut left: Vec<Node> = Vec::new();
    let mut right: Vec<Node> = Vec::new();
    let mut acc = 0usize;
    for child in content {
        let size = child.node_size();
        if acc + size <= offset {
            left.push(child.clone());
        } else if acc >= offset {
            right.push(child.clone());
        } else if child.is_text() {
            let local = offset - acc;
            let len = utf16_len(&child.text);
            let l = utf16_slice(&child.text, 0, local);
            let r = utf16_slice(&child.text, local, len);
            if !l.is_empty() {
                left.push(Node::text(l, child.marks.clone()));
            }
            if !r.is_empty() {
                right.push(Node::text(r, child.marks.clone()));
            }
        } else if child.is_container() {
            let local = (offset - acc).saturating_sub(1);
            let (l, r) = split_inline_at(&child.content, local);
            let mut ln = child.clone();
            ln.content = l;
            left.push(ln);
            let mut rn = child.clone();
            rn.content = r;
            right.push(rn);
        } else {
            // Atom of size 1 can never be split at an integer position.
            right.push(child.clone());
        }
        acc += size;
    }
    (left, right)
}

/// Replace `[from, to)` in inline content with `insert`.
pub fn inline_replace(content: &mut Vec<Node>, from: usize, to: usize, insert: Vec<Node>) {
    let size: usize = content.iter().map(|n| n.node_size()).sum();
    let from = from.min(size);
    let to = to.min(size).max(from);
    let (left, rest) = split_inline_at(content, from);
    let (_discard, right) = split_inline_at(&rest, to - from);
    let mut out = left;
    out.extend(insert);
    out.extend(right);
    merge_text_nodes(&mut out);
    *content = out;
}

/// Split a child list at an offset in content coordinates.
fn split_children(content: &[Node], offset: usize) -> (Vec<Node>, Vec<Node>) {
    let mut left = Vec::new();
    let mut right = Vec::new();
    let mut acc = 0usize;
    for child in content {
        let size = child.node_size();
        if acc + size <= offset {
            left.push(child.clone());
        } else if acc >= offset {
            right.push(child.clone());
        } else if child.is_container() {
            let local_node_pos = offset - acc;
            let lc = local_node_pos.saturating_sub(1);
            let (l, r) = split_node_at_content(child, lc);
            left.push(l);
            right.push(r);
        } else {
            right.push(child.clone());
        }
        acc += size;
    }
    (left, right)
}

/// Split a node into two nodes of the same kind at `local_content`, an offset
/// in the node's own content (0..=content_size).
pub fn split_node_at_content(node: &Node, local_content: usize) -> (Node, Node) {
    let mut left = node.clone();
    let mut right = node.clone();
    let local_content = local_content.min(node.content_size());
    if node.is_textblock() {
        let (l, r) = split_inline_at(&node.content, local_content);
        left.content = l;
        right.content = r;
    } else {
        let (l, r) = split_children(&node.content, local_content);
        left.content = l;
        right.content = r;
    }
    (left, right)
}

#[derive(Clone, Copy, Debug)]
enum Loc {
    /// Strictly inside child i's content; local is relative to child's content.
    Inside(usize, usize),
    Boundary(usize),
}

fn locate(content: &[Node], pos: usize) -> Loc {
    let mut acc = 0usize;
    for (i, child) in content.iter().enumerate() {
        let size = child.node_size();
        if pos > acc && pos < acc + size {
            let local = pos.saturating_sub(acc + 1);
            return Loc::Inside(i, local);
        }
        if pos == acc {
            return Loc::Boundary(i);
        }
        acc += size;
        if pos == acc {
            return Loc::Boundary(i + 1);
        }
    }
    Loc::Boundary(content.len())
}

fn joinable_textblocks(a: &Node, b: &Node) -> bool {
    if !a.is_textblock() || !b.is_textblock() {
        return false;
    }
    match (a.kind, b.kind) {
        (NodeKind::Paragraph, NodeKind::Paragraph) => true,
        (NodeKind::Heading, NodeKind::Heading) => a.level == b.level,
        (NodeKind::CodeBlock, NodeKind::CodeBlock) => true,
        _ => false,
    }
}

fn filter_code_inline(nodes: Vec<Node>) -> Vec<Node> {
    let mut out = Vec::new();
    for node in nodes {
        if node.is_text() {
            out.push(node);
        } else if node.is_inline() {
            let text = node.leaf_text().unwrap_or_default();
            if !text.is_empty() {
                out.push(Node::text(text, node.marks.clone()));
            }
        }
    }
    out
}

fn append_inline_to_last_textblock(node: &mut Node, inline: &[Node]) -> bool {
    if node.is_textblock() {
        let insert = if node.is_code() {
            filter_code_inline(inline.to_vec())
        } else {
            inline.to_vec()
        };
        let size = node.content_size();
        inline_replace(&mut node.content, size, size, insert);
        return true;
    }
    for child in node.content.iter_mut().rev() {
        if child.is_container() && append_inline_to_last_textblock(child, inline) {
            return true;
        }
    }
    false
}

fn prepend_inline_to_first_textblock(node: &mut Node, inline: &[Node]) -> bool {
    if node.is_textblock() {
        let insert = if node.is_code() {
            filter_code_inline(inline.to_vec())
        } else {
            inline.to_vec()
        };
        inline_replace(&mut node.content, 0, 0, insert);
        return true;
    }
    for child in node.content.iter_mut() {
        if child.is_container() && prepend_inline_to_first_textblock(child, inline) {
            return true;
        }
    }
    false
}

fn keep_partial_block(node: &Node) -> bool {
    if node.is_textblock() {
        node.content_size() > 0
    } else {
        !node.content.is_empty()
    }
}

/// Splice a fragment into `node`'s content at positions relative to that
/// content's start.
fn splice_content(node: &mut Node, from: usize, to: usize, frag: &Frag) {
    if node.is_textblock() {
        let size = node.content_size();
        let from = from.min(size);
        let to = to.min(size).max(from);
        let insert = match frag {
            Frag::Inline(nodes) => {
                if node.is_code() {
                    filter_code_inline(nodes.clone())
                } else {
                    nodes.clone()
                }
            }
            Frag::Blocks(nodes) => {
                if node.is_code() {
                    filter_code_inline(nodes.clone())
                } else {
                    Vec::new()
                }
            }
            Frag::Empty => Vec::new(),
        };
        inline_replace(&mut node.content, from, to, insert);
        return;
    }

    let size = node.content_size();
    let from = from.min(size);
    let to = to.min(size).max(from);

    // Collapsed insertion.
    if from == to {
        match locate(&node.content, from) {
            Loc::Inside(i, local) => {
                let child_is_textblock = node.content[i].is_textblock();
                match frag {
                    Frag::Inline(_) | Frag::Empty => {
                        splice_content(&mut node.content[i], local, local, frag);
                        return;
                    }
                    Frag::Blocks(_) => {
                        if !child_is_textblock {
                            splice_content(&mut node.content[i], local, local, frag);
                            return;
                        }
                        // Split the textblock around the inserted blocks below.
                        let (mut left_part, right_part) =
                            split_node_at_content(&node.content[i], local);
                        let mut pieces: Vec<Node> = Vec::new();
                        if keep_partial_block(&left_part) {
                            pieces.push(left_part);
                        } else {
                            let _ = &mut left_part;
                        }
                        if let Frag::Blocks(blocks) = frag {
                            pieces.extend(blocks.clone());
                        }
                        if keep_partial_block(&right_part) {
                            pieces.push(right_part);
                        }
                        node.content.splice(i..=i, pieces);
                        if node.kind == NodeKind::Doc && node.content.is_empty() {
                            node.content.push(Node::empty_paragraph());
                        }
                        return;
                    }
                }
            }
            Loc::Boundary(k) => {
                match frag {
                    Frag::Empty => {}
                    Frag::Blocks(blocks) => {
                        node.content.splice(k..k, blocks.clone());
                    }
                    Frag::Inline(inline) => {
                        if inline.is_empty() {
                            return;
                        }
                        if k < node.content.len() && node.content[k].is_textblock() {
                            splice_content(&mut node.content[k], 0, 0, frag);
                        } else if k > 0 && node.content[k - 1].is_textblock() {
                            let end = node.content[k - 1].content_size();
                            splice_content(&mut node.content[k - 1], end, end, frag);
                        } else if k < node.content.len()
                            && node.content[k].is_container()
                            && prepend_inline_to_first_textblock(&mut node.content[k], inline)
                        {
                        } else if k > 0
                            && node.content[k - 1].is_container()
                            && append_inline_to_last_textblock(&mut node.content[k - 1], inline)
                        {
                        } else {
                            node.content.insert(k, Node::paragraph(inline.clone()));
                        }
                    }
                }
                return;
            }
        }
    }

    // Both ends strictly inside the same child: recurse when possible.
    if let (Loc::Inside(i, lf), Loc::Inside(j, lt)) =
        (locate(&node.content, from), locate(&node.content, to))
    {
        if i == j {
            let child_is_textblock = node.content[i].is_textblock();
            let recurse = match frag {
                Frag::Inline(_) | Frag::Empty => true,
                Frag::Blocks(_) => !child_is_textblock,
            };
            if recurse {
                splice_content(&mut node.content[i], lf, lt, frag);
                return;
            }
        }
    }

    // General range replacement at this container level.
    let mut prefix: Vec<Node> = Vec::new();
    let mut suffix: Vec<Node> = Vec::new();
    let mut left_partial: Option<Node> = None;
    let mut right_partial: Option<Node> = None;
    let start_idx;
    let end_idx_exclusive;
    match locate(&node.content, from) {
        Loc::Inside(i, lf) => {
            let (l, _r) = split_node_at_content(&node.content[i], lf);
            left_partial = Some(l);
            start_idx = i;
        }
        Loc::Boundary(k) => {
            start_idx = k;
        }
    }
    match locate(&node.content, to) {
        Loc::Inside(j, lt) => {
            let (_l, r) = split_node_at_content(&node.content[j], lt);
            right_partial = Some(r);
            end_idx_exclusive = j + 1;
        }
        Loc::Boundary(k) => {
            end_idx_exclusive = k;
        }
    }
    prefix.extend(node.content[..start_idx].iter().cloned());
    if end_idx_exclusive < node.content.len() {
        suffix.extend(node.content[end_idx_exclusive..].iter().cloned());
    }

    match frag {
        Frag::Inline(_) | Frag::Empty => {
            let inline_nodes: &[Node] = match frag {
                Frag::Inline(nodes) => nodes,
                _ => &[],
            };
            let mut out = prefix;
            let mut right = right_partial.take();
            if let Some(mut lp) = left_partial.take() {
                if lp.is_textblock() {
                    let end = lp.content_size();
                    splice_content(&mut lp, end, end, &Frag::Inline(inline_nodes.to_vec()));
                    if let Some(rp) = right.take() {
                        if joinable_textblocks(&lp, &rp) {
                            // Merge right textblock's inline content into left.
                            let rp_content = rp.content.clone();
                            let end = lp.content_size();
                            splice_content(&mut lp, end, end, &Frag::Inline(rp_content));
                            right = None;
                        } else {
                            right = Some(rp);
                        }
                    }
                    out.push(lp);
                } else {
                    if !inline_nodes.is_empty() {
                        append_inline_to_last_textblock(&mut lp, inline_nodes);
                    }
                    out.push(lp);
                    if let Some(mut rp) = right.take() {
                        if !inline_nodes.is_empty() {
                            prepend_inline_to_first_textblock(&mut rp, inline_nodes);
                        }
                        right = Some(rp);
                    }
                }
            } else if let Some(mut rp) = right.take() {
                if !rp.is_textblock() {
                    if !inline_nodes.is_empty() {
                        prepend_inline_to_first_textblock(&mut rp, inline_nodes);
                    }
                } else if !inline_nodes.is_empty() {
                    splice_content(&mut rp, 0, 0, &Frag::Inline(inline_nodes.to_vec()));
                }
                out.push(rp);
            } else if !inline_nodes.is_empty() {
                out.push(Node::paragraph(inline_nodes.to_vec()));
            }
            if let Some(rp) = right {
                out.push(rp);
            }
            out.extend(suffix);
            node.content = out;
            if node.kind == NodeKind::Doc && node.content.is_empty() {
                node.content.push(Node::empty_paragraph());
            }
        }
        Frag::Blocks(blocks) => {
            let mut out = prefix;
            if let Some(lp) = left_partial.take() {
                if keep_partial_block(&lp) {
                    out.push(lp);
                }
            }
            out.extend(blocks.clone());
            if let Some(rp) = right_partial.take() {
                if keep_partial_block(&rp) {
                    out.push(rp);
                }
            }
            out.extend(suffix);
            node.content = out;
            if node.kind == NodeKind::Doc && node.content.is_empty() {
                node.content.push(Node::empty_paragraph());
            }
        }
    }
}

/// Splice a fragment into the document at absolute positions `[from, to)`.
pub fn splice_range(doc: &mut Node, from: usize, to: usize, frag: &Frag) {
    splice_content(doc, from, to, frag);
}

/// Insert inline nodes at an absolute position.
pub fn insert_inline_at(doc: &mut Node, pos: usize, nodes: &[Node]) {
    splice_range(doc, pos, pos, &Frag::Inline(nodes.to_vec()));
}

/// Delete an absolute range.
pub fn delete_range(doc: &mut Node, from: usize, to: usize) {
    if to <= from {
        return;
    }
    splice_range(doc, from, to, &Frag::Empty);
}

/// Visit every textblock overlapping `[from, to)`, applying `f` to inline
/// nodes in the overlapping slice (splitting text nodes at the boundaries).
pub fn transform_inline_range(
    doc: &mut Node,
    from: usize,
    to: usize,
    f: &mut dyn FnMut(&mut Node),
) {
    if to <= from {
        return;
    }
    visit_inline_mut(doc, 0, true, from, to, f);
}

fn visit_inline_mut(
    node: &mut Node,
    base_before: usize,
    is_doc: bool,
    from: usize,
    to: usize,
    f: &mut dyn FnMut(&mut Node),
) {
    let content_base = if is_doc { base_before } else { base_before + 1 };
    let mut offset = 0usize;
    for child in node.content.iter_mut() {
        let child_before = content_base + offset;
        let size = child.node_size();
        let child_end = child_before + size;
        if child.is_textblock() {
            let cs = child_before + 1;
            let ce = cs + child.content_size();
            if ce > from && cs < to {
                let local_from = from.saturating_sub(cs).min(child.content_size());
                let local_to = to.saturating_sub(cs).min(child.content_size());
                if local_to > local_from {
                    split_and_apply(&mut child.content, local_from, local_to, f);
                }
            }
        } else if child.is_container() && child_end > from && child_before < to {
            visit_inline_mut(child, child_before, false, from, to, f);
        }
        offset += size;
    }
}

fn split_and_apply(content: &mut Vec<Node>, from: usize, to: usize, f: &mut dyn FnMut(&mut Node)) {
    let (left, rest) = split_inline_at(content, from);
    let (mut mid, right) = split_inline_at(&rest, to - from);
    for node in mid.iter_mut() {
        if node.is_inline() {
            f(node);
        }
    }
    let mut out = left;
    out.extend(mid);
    out.extend(right);
    merge_text_nodes(&mut out);
    *content = out;
}

/// Apply a mark over `[from, to)` (inline nodes, splitting text as needed).
pub fn add_mark_range(doc: &mut Node, from: usize, to: usize, mark: &Mark) {
    transform_inline_range(doc, from, to, &mut |node| {
        add_mark_to_set(&mut node.marks, mark.clone());
    });
}

pub fn remove_mark_range(doc: &mut Node, from: usize, to: usize, kind: MarkKind) {
    transform_inline_range(doc, from, to, &mut |node| {
        remove_mark_from_set(&mut node.marks, kind);
    });
}

/// Visit block nodes overlapping `[from, to)` that support `rowKind`.
pub fn set_row_kind_range(doc: &mut Node, from: usize, to: usize, row_kind: crate::model::RowKind) {
    if to <= from {
        return;
    }
    visit_blocks_mut(doc, 0, true, from, to, &mut |node| {
        if node.kind.supports_row_kind() {
            node.row_kind = row_kind;
        }
    });
}

fn visit_blocks_mut(
    node: &mut Node,
    base_before: usize,
    is_doc: bool,
    from: usize,
    to: usize,
    f: &mut dyn FnMut(&mut Node),
) {
    let content_base = if is_doc { base_before } else { base_before + 1 };
    let mut offset = 0usize;
    for child in node.content.iter_mut() {
        let child_before = content_base + offset;
        let size = child.node_size();
        let child_end = child_before + size;
        if child_end > from && child_before < to {
            if child.kind.supports_row_kind() {
                f(child);
            }
            if child.is_container() && !child.is_textblock() {
                visit_blocks_mut(child, child_before, false, from, to, f);
            }
        }
        offset += size;
    }
}

/// Collect textblock inline nodes overlapping `[from, to)` (cloned), for
/// read-only checks such as active marks.
pub fn inline_nodes_between(doc: &Node, from: usize, to: usize) -> Vec<Node> {
    let mut out = Vec::new();
    if to <= from {
        return out;
    }
    visit_inline_immut(doc, 0, true, from, to, &mut |node| out.push(node.clone()));
    out
}

fn visit_inline_immut(
    node: &Node,
    base_before: usize,
    is_doc: bool,
    from: usize,
    to: usize,
    f: &mut dyn FnMut(&Node),
) {
    let content_base = if is_doc { base_before } else { base_before + 1 };
    let mut offset = 0usize;
    for child in &node.content {
        let child_before = content_base + offset;
        let size = child.node_size();
        let child_end = child_before + size;
        if child.is_textblock() {
            let cs = child_before + 1;
            let ce = cs + child.content_size();
            if ce > from && cs < to {
                let local_from = from.saturating_sub(cs).min(child.content_size());
                let local_to = to.saturating_sub(cs).min(child.content_size());
                if local_to > local_from {
                    let (left, rest) = split_inline_at(&child.content, local_from);
                    let _ = left;
                    let (mid, _right) = split_inline_at(&rest, local_to - local_from);
                    for n in &mid {
                        if n.is_inline() {
                            f(n);
                        }
                    }
                }
            }
        } else if child.is_container() && child_end > from && child_before < to {
            visit_inline_immut(child, child_before, false, from, to, f);
        }
        offset += size;
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProtectedRange {
    pub from: usize,
    pub to: usize,
}

/// Mirrors `protectedRanges(doc, type = removed)`.
pub fn protected_ranges(doc: &Node) -> Vec<ProtectedRange> {
    let mut ranges = Vec::new();
    descendants(doc, &mut |node, pos| {
        if node.is_marked_removed() {
            let size = node.node_size();
            ranges.push(ProtectedRange {
                from: pos,
                to: pos + size,
            });
        }
        true
    });
    ranges.sort_by_key(|r| r.from);
    ranges
}

pub fn protected_ranges_of(doc: &Node, kind: MarkKind) -> Vec<ProtectedRange> {
    let mut ranges = Vec::new();
    descendants(doc, &mut |node, pos| {
        if node.has_mark(kind) {
            let size = node.node_size();
            ranges.push(ProtectedRange {
                from: pos,
                to: pos + size,
            });
        }
        true
    });
    ranges.sort_by_key(|r| r.from);
    ranges
}

pub fn editable_gaps(doc: &Node, from: usize, to: usize) -> Vec<(usize, usize)> {
    let start = from.min(doc.content_size());
    let end = to.min(doc.content_size()).max(start);
    if start == end {
        return if position_is_protected(doc, start) {
            Vec::new()
        } else {
            vec![(start, end)]
        };
    }
    let mut gaps = Vec::new();
    let mut cursor = start;
    for range in protected_ranges(doc) {
        if range.to <= cursor || range.from >= end {
            continue;
        }
        if range.from > cursor {
            gaps.push((cursor, range.from));
        }
        cursor = cursor.max(range.to);
    }
    if cursor < end {
        gaps.push((cursor, end));
    }
    gaps.into_iter().filter(|(a, b)| b > a).collect()
}

pub fn range_has_protection(doc: &Node, from: usize, to: usize) -> bool {
    protected_ranges(doc).iter().any(|range| {
        if from == to {
            range.from <= from && from < range.to
        } else {
            range.to > from && range.from < to
        }
    })
}

pub fn position_is_protected(doc: &Node, pos: usize) -> bool {
    protected_ranges(doc)
        .iter()
        .any(|range| range.from <= pos && pos < range.to)
}

pub fn ghost_info(doc: &Node, from: usize, to: usize) -> (bool, bool) {
    let lo = from.min(to);
    let hi = from.max(to);
    if lo == hi {
        return (false, false);
    }
    let mut total = 0usize;
    let mut red = 0usize;
    // Compute overlap precisely by walking text nodes with positions.
    crate::pos::nodes_between(doc, lo, hi, &mut |node, pos| {
        if !node.is_text() {
            return true;
        }
        let start = lo.max(pos);
        let end = hi.min(pos + node.node_size());
        if end > start {
            total += end - start;
            if node.is_marked_removed() {
                red += end - start;
            }
        }
        true
    });
    (red > 0, total > 0 && red == total)
}

/// Bookmark position helper after a deletion.
pub fn resolve_pos_info(doc: &Node, pos: usize) -> (usize, String, Option<String>, Option<String>) {
    let r = resolve(doc, pos);
    (
        r.depth(),
        r.parent().kind.name().to_string(),
        r.node(-1).map(|n| n.kind.name().to_string()),
        r.node(1).map(|n| n.kind.name().to_string()),
    )
}

/// Set `rowKind` back to `current` for blocks in the range whose row kind is
/// `removed` (mirrors the update loop in `restoreRemoved`).
pub fn set_row_kind_removed_to_current(doc: &mut Node, from: usize, to: usize) {
    if to <= from {
        return;
    }
    visit_blocks_mut(doc, 0, true, from, to, &mut |node| {
        if node.kind.supports_row_kind() && node.row_kind == crate::model::RowKind::Removed {
            node.row_kind = crate::model::RowKind::Current;
        }
    });
}

/// Mutable variant of `nodes_between` used while editing.
pub fn nodes_between_mut(
    doc: &mut Node,
    from: usize,
    to: usize,
    f: &mut dyn FnMut(&mut Node, usize),
) {
    fn rec(
        content: &mut [Node],
        from: usize,
        to: usize,
        node_start: usize,
        f: &mut dyn FnMut(&mut Node, usize),
    ) {
        let mut pos = 0usize;
        for child in content.iter_mut() {
            if pos >= to {
                break;
            }
            let end = pos + child.node_size();
            if end > from {
                f(child, node_start + pos);
                if !child.content.is_empty() {
                    let start = pos + 1;
                    let child_from = from.saturating_sub(start);
                    let child_to = if to > start { to - start } else { 0 };
                    if child_to > 0 || child_from < child_to {
                        let child_to = child_to.min(child.content_size());
                        rec(
                            &mut child.content,
                            child_from,
                            child_to,
                            node_start + start,
                            f,
                        );
                    }
                }
            }
            pos = end;
        }
    }
    rec(&mut doc.content, from, to, 0, f);
}
