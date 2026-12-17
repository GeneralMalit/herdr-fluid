//! Position resolution and traversal mirroring prosemirror-model.

use crate::model::{utf16_len, Node};

/// ProseMirror-style resolved position. `depth == 0` is the document node.
/// Keeps a borrowed document pointer plus the child-index path instead of
/// cloning every ancestor on each resolve.
#[derive(Clone, Debug)]
pub struct ResolvedPos<'a> {
    pub pos: usize,
    doc: &'a Node,
    /// indices[d] is the child index within the node at depth d at which the
    /// position lies (for d == depth, this is the offset index inside parent).
    indices: Vec<usize>,
    /// befores[d] is the absolute position directly before the node at depth d.
    befores: Vec<usize>,
}

impl<'a> ResolvedPos<'a> {
    pub fn depth(&self) -> usize {
        self.indices.len() - 1
    }

    pub fn parent(&self) -> &Node {
        self.node(self.depth() as isize)
            .expect("resolved pos has at least the doc node")
    }

    /// ProseMirror `$pos.node(depth)`: non-negative depths are absolute from
    /// the document (0 = doc); negative depths are relative to the current
    /// depth (-1 = parent).
    pub fn node(&self, depth: isize) -> Option<&Node> {
        let target = if depth < 0 {
            self.depth() as isize + depth
        } else {
            depth
        };
        if target < 0 {
            return None;
        }
        let target = target as usize;
        if target > self.depth() {
            return None;
        }
        let mut node = self.doc;
        for &idx in &self.indices[..target] {
            node = node.content.get(idx)?;
        }
        Some(node)
    }

    pub fn before(&self, depth: usize) -> usize {
        if depth == 0 {
            0
        } else {
            self.befores.get(depth).copied().unwrap_or(0)
        }
    }

    pub fn start(&self, depth: usize) -> usize {
        if depth == 0 {
            0
        } else {
            self.before(depth) + 1
        }
    }

    pub fn after(&self, depth: usize) -> usize {
        if depth == 0 {
            self.doc.content_size()
        } else {
            self.before(depth)
                + self
                    .node(depth as isize)
                    .map(|n| n.node_size())
                    .unwrap_or(0)
        }
    }

    pub fn index(&self, depth: usize) -> usize {
        self.indices.get(depth).copied().unwrap_or(0)
    }

    pub fn parent_offset(&self) -> usize {
        self.pos.saturating_sub(self.start(self.depth()))
    }

    pub fn text_offset(&self) -> usize {
        if self.parent().is_textblock() {
            self.parent_offset()
        } else {
            0
        }
    }

    fn child_layout(&self) -> (usize, usize, usize) {
        // Returns (boundary index, local offset, start offset of boundary child if any)
        let parent = self.parent();
        let local = self.parent_offset();
        let mut acc = 0usize;
        for (i, child) in parent.content.iter().enumerate() {
            let size = child.node_size();
            if local < acc + size {
                return (i, local, acc);
            }
            acc += size;
        }
        (parent.content.len(), local, acc)
    }

    pub fn node_after(&self) -> Option<&Node> {
        let (idx, _, _) = self.child_layout();
        self.parent().content.get(idx)
    }

    pub fn node_before(&self) -> Option<&Node> {
        let (idx, local, acc) = self.child_layout();
        let parent = self.parent();
        if idx < parent.content.len() && local > acc {
            parent.content.get(idx)
        } else if idx > 0 {
            parent.content.get(idx - 1)
        } else {
            None
        }
    }

    /// Marks active at this position, like ProseMirror's `$pos.marks()`.
    pub fn marks(&self) -> Vec<crate::model::Mark> {
        if !self.parent().is_textblock() {
            return Vec::new();
        }
        if let Some(before) = self.node_before() {
            if before.is_inline() {
                return before.marks.clone();
            }
        }
        if let Some(after) = self.node_after() {
            if after.is_inline() {
                return after.marks.clone();
            }
        }
        Vec::new()
    }

    /// Path of child indices from the doc down to the parent node.
    pub fn parent_path(&self) -> Vec<usize> {
        self.indices[..self.depth()].to_vec()
    }

    /// Path including the parent itself (indices for nodes[0..=depth]).
    pub fn path_to_parent(&self) -> Vec<usize> {
        self.indices[..self.depth()].to_vec()
    }

    pub fn is_in_textblock(&self) -> bool {
        self.parent().is_textblock()
    }
}

pub fn resolve<'a>(doc: &'a Node, pos: usize) -> ResolvedPos<'a> {
    let pos = pos.min(doc.content_size());
    let mut indices: Vec<usize> = vec![0];
    let mut befores: Vec<usize> = vec![0];
    let mut depth = 0usize;
    let mut content_start = 0usize;
    let mut current: &Node = doc;

    loop {
        // Descend into a container child whose interior strictly contains pos.
        let mut descended = None;
        let mut offset = 0usize;
        for (i, child) in current.content.iter().enumerate() {
            let size = child.node_size();
            let abs = content_start + offset;
            if child.is_container() && pos > abs && pos < abs + size {
                descended = Some((i, abs, child));
                break;
            }
            offset += size;
        }
        if let Some((i, abs, child)) = descended {
            indices[depth] = i;
            befores.push(abs);
            indices.push(0);
            depth += 1;
            content_start = abs + 1;
            current = child;
            continue;
        }
        // Position is at a boundary in this container; record the child index.
        let local = pos.saturating_sub(content_start);
        let mut acc = 0usize;
        let mut index = current.content.len();
        for (i, child) in current.content.iter().enumerate() {
            let size = child.node_size();
            if local < acc + size {
                index = i;
                break;
            }
            acc += size;
        }
        indices[depth] = index;
        break;
    }

    ResolvedPos {
        pos,
        doc,
        indices,
        befores,
    }
}

/// Visit descendants of `node` in preorder (excluding `node` itself). The
/// callback receives `(node, pos)` where pos is relative to `node`'s content
/// start, like ProseMirror's `descendants`. Return false to skip children.
pub fn descendants(node: &Node, f: &mut dyn FnMut(&Node, usize) -> bool) {
    nodes_between(node, 0, node.content_size(), f);
}

/// Mirrors `Fragment.nodesBetween`.
pub fn nodes_between(doc: &Node, from: usize, to: usize, f: &mut dyn FnMut(&Node, usize) -> bool) {
    nodes_between_content(&doc.content, from, to, 0, f);
}

fn nodes_between_content(
    content: &[Node],
    from: usize,
    to: usize,
    node_start: usize,
    f: &mut dyn FnMut(&Node, usize) -> bool,
) {
    let mut pos = 0usize;
    for child in content {
        if pos >= to {
            break;
        }
        let end = pos + child.node_size();
        if end > from && f(child, node_start + pos) {
            if !child.content.is_empty() {
                let start = pos + 1;
                let child_from = from.saturating_sub(start);
                let child_to = if to > start { to - start } else { 0 };
                let child_to = child_to.min(child.content_size());
                if child_to > 0 || child_from < child_to {
                    nodes_between_content(
                        &child.content,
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

/// Mirrors ProseMirror `Node.textBetween` / `Fragment.textBetween`.
pub fn text_between(
    doc: &Node,
    from: usize,
    to: usize,
    block_separator: Option<&str>,
    leaf_text: Option<&dyn Fn(&Node) -> String>,
) -> String {
    let mut text = String::new();
    let mut first = true;
    nodes_between(doc, from, to, &mut |node, pos| {
        let node_text: String = if node.is_text() {
            let len = utf16_len(&node.text);
            let start = from.saturating_sub(pos);
            let end = to.saturating_sub(pos).min(len);
            if start >= end {
                String::new()
            } else {
                crate::model::utf16_slice(&node.text, start, end).to_string()
            }
        } else if !node.is_leaf() {
            String::new()
        } else if let Some(f) = leaf_text {
            f(node)
        } else {
            node.leaf_text().unwrap_or_default()
        };

        if node.is_block()
            && ((node.is_leaf() && !node_text.is_empty()) || node.is_textblock())
            && block_separator.is_some()
        {
            if first {
                first = false;
            } else {
                text.push_str(block_separator.unwrap_or(""));
            }
        }
        text.push_str(&node_text);
        true
    });
    text
}

/// Collect all textblock content ranges `(content_start, content_end, node_pos)`
/// in document order.
pub fn textblock_ranges(doc: &Node) -> Vec<(usize, usize, usize)> {
    let mut out = Vec::new();
    descendants(doc, &mut |node, pos| {
        if node.is_textblock() {
            let start = pos + 1;
            let end = pos + node.node_size() - 1;
            out.push((start, end, pos));
        }
        true
    });
    out
}

/// Mirrors `Selection.near` for text selections: find a valid caret position
/// near `pos` searching in `bias` direction first.
pub fn selection_near(doc: &Node, pos: usize, bias: isize) -> usize {
    let pos = pos.min(doc.content_size());
    let resolved = resolve(doc, pos);
    if resolved.parent().is_textblock() {
        return pos;
    }
    let ranges = textblock_ranges(doc);
    let bias = if bias >= 0 { 1 } else { -1 };

    fn find(ranges: &[(usize, usize, usize)], pos: usize, dir: isize) -> Option<usize> {
        if dir > 0 {
            for (start, _end, _npos) in ranges {
                if *start >= pos {
                    return Some(*start);
                }
            }
            None
        } else {
            for (_start, end, _npos) in ranges.iter().rev() {
                if *end <= pos {
                    return Some(*end);
                }
            }
            None
        }
    }

    if let Some(found) = find(&ranges, pos, bias) {
        return found;
    }
    if let Some(found) = find(&ranges, pos, -bias) {
        return found;
    }
    // As a last resort, return the start of the first textblock.
    ranges.first().map(|(start, _, _)| *start).unwrap_or(0)
}

/// Position directly before the node at `path` (child indices from doc).
pub fn before_of_path(doc: &Node, path: &[usize]) -> Option<usize> {
    let mut node = doc;
    let mut content_start = 0usize;
    let mut before = 0usize;
    for &idx in path {
        let mut acc = 0usize;
        for c in node.content.iter().take(idx) {
            acc += c.node_size();
        }
        before = content_start + acc;
        let child = node.content.get(idx)?;
        content_start = before + 1;
        node = child;
    }
    Some(before)
}

/// Get a mutable node at child-index `path` from `doc`.
pub fn node_mut_at_path<'a>(doc: &'a mut Node, path: &[usize]) -> Option<&'a mut Node> {
    match path.split_first() {
        None => Some(doc),
        Some((&idx, rest)) => {
            let child = doc.content.get_mut(idx)?;
            node_mut_at_path(child, rest)
        }
    }
}

/// If both positions sit inside the same textblock, return the parent's path
/// and the local offsets within that textblock's content.
pub fn same_textblock(doc: &Node, from: usize, to: usize) -> Option<(Vec<usize>, usize, usize)> {
    let rf = resolve(doc, from);
    let rt = resolve(doc, to);
    if rf.depth() == 0 || rf.depth() != rt.depth() {
        return None;
    }
    if !rf.parent().is_textblock() || !rt.parent().is_textblock() {
        return None;
    }
    let path = rf.parent_path();
    if path != rt.parent_path() {
        return None;
    }
    let local_from = from.saturating_sub(rf.start(rf.depth()));
    let local_to = to.saturating_sub(rt.start(rt.depth()));
    Some((path, local_from, local_to))
}

pub fn index_of_node(parent: &Node, child_index: usize) -> Option<usize> {
    if child_index > parent.content.len() {
        return None;
    }
    Some(
        parent
            .content
            .iter()
            .take(child_index)
            .map(|n| n.node_size())
            .sum(),
    )
}

impl<'a> ResolvedPos<'a> {
    /// Content end position of the node at `depth` (ProseMirror `$pos.end(depth)`).
    pub fn end(&self, depth: usize) -> usize {
        self.start(depth)
            + self
                .node(depth as isize)
                .map(|n| n.content_size())
                .unwrap_or(0)
    }

    /// ProseMirror `$pos.indexAfter(depth)`.
    pub fn index_after(&self, depth: usize) -> usize {
        let d = depth.min(self.depth());
        let text_offset = if self.parent().is_textblock() {
            self.parent_offset()
        } else {
            0
        };
        self.index(d)
            + if d == self.depth() && text_offset == 0 {
                0
            } else {
                1
            }
    }

    /// Child-index path from the document to the node at `depth`.
    pub fn path_to_node(&self, depth: usize) -> Vec<usize> {
        self.indices[..depth.min(self.depth())].to_vec()
    }
}
