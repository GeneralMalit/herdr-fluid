//! Render model: flattens the core document into styled, editable text blocks
//! and display entries (paragraphs, tables, dividers), with UTF-16 position
//! mapping between core document positions and display byte offsets.

use std::ops::Range;
use std::rc::Rc;

use gpui::SharedString;
use notion_md_core::model::{
    utf16_len, utf16_slice, utf16_to_byte, Mark, MarkKind, Node, NodeKind, RowKind,
};
use notion_md_core::DocChange;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlockKind {
    PageTitle,
    Paragraph,
    Heading(u8),
    CodeBlock,
}

#[derive(Clone, Debug, PartialEq)]
pub enum PieceStyle {
    Text,
    HardBreak,
    Equation,
    Image,
    Placeholder,
    Prefix { checked: Option<bool> },
}

#[derive(Clone, Debug)]
pub struct DisplayPiece {
    /// Byte range in `TextBlockModel::display`.
    pub disp_start: usize,
    pub disp_end: usize,
    /// Position relative to the textblock content start.
    pub core_start: usize,
    pub core_size: usize,
    pub marks: Vec<Mark>,
    pub style: PieceStyle,
}

#[derive(Clone, Copy, Debug)]
pub struct TaskMarker {
    /// Position before the list_item node (for `toggleTaskItem`).
    pub item_pos: usize,
    pub checked: bool,
}

#[derive(Clone, Debug)]
pub struct TextBlockModel {
    /// Absolute position before the textblock node.
    pub block_pos: usize,
    /// Absolute position of the first content position.
    pub content_start: usize,
    pub content_size: usize,
    pub kind: BlockKind,
    pub display: SharedString,
    /// Shared piece list so shifting a block's absolute positions during an
    /// incremental update only clones the model shell, not mark/atom data.
    pub pieces: Rc<Vec<DisplayPiece>>,
    pub prefix_bytes: usize,
    pub empty_placeholder: bool,
    pub marker: Option<TaskMarker>,
    /// Absolute position before the node this block's gutter handle moves
    /// (the list item for its first block, otherwise the block itself).
    /// `None` for a page title and table cells.
    pub move_pos: Option<usize>,
    pub indent: f32,
    pub quote_depth: usize,
    pub row_kind: RowKind,
    pub table_cell: Option<(usize, usize)>,
    pub has_review_inline: bool,
}

impl TextBlockModel {
    pub fn font_size(&self) -> f32 {
        match self.kind {
            BlockKind::PageTitle => 32.0,
            BlockKind::Heading(1) => 23.0,
            BlockKind::Heading(2) => 19.0,
            BlockKind::Heading(3) => 16.0,
            BlockKind::Heading(_) => 14.0,
            BlockKind::CodeBlock => 13.0,
            BlockKind::Paragraph => 14.0,
        }
    }

    pub fn editable_display(&self) -> &str {
        if self.empty_placeholder {
            ""
        } else {
            &self.display[self.prefix_bytes..]
        }
    }

    pub fn editable_display_len_bytes(&self) -> usize {
        self.display.len().saturating_sub(self.prefix_bytes)
    }

    pub fn editable_display_u16_len(&self) -> usize {
        utf16_len(self.editable_display())
    }

    /// Byte offset in `display` for a core document position.
    pub fn core_to_display(&self, position: usize) -> usize {
        if position <= self.content_start {
            return self.prefix_bytes.min(self.display.len());
        }
        if position >= self.content_start + self.content_size {
            return self.display.len();
        }
        let local = position - self.content_start;
        for piece in self.pieces.iter() {
            if matches!(piece.style, PieceStyle::Prefix { .. }) {
                continue;
            }
            let piece_end = piece.core_start + piece.core_size;
            if local < piece.core_start {
                return piece.disp_start;
            }
            if local == piece.core_start {
                return piece.disp_start;
            }
            if local < piece_end {
                if piece.style == PieceStyle::Text {
                    let sub = &self.display[piece.disp_start..piece.disp_end];
                    let off = local - piece.core_start;
                    return piece.disp_start + utf16_to_byte(sub, off);
                }
                return piece.disp_end;
            }
            if local == piece_end {
                return piece.disp_end;
            }
        }
        self.display.len()
    }

    /// Core document position for a display byte offset.
    pub fn display_to_core(&self, byte: usize) -> usize {
        let byte = byte.min(self.display.len());
        if byte < self.prefix_bytes {
            return self.content_start;
        }
        for piece in self.pieces.iter() {
            if matches!(piece.style, PieceStyle::Prefix { .. }) {
                continue;
            }
            if piece.style == PieceStyle::Placeholder {
                return self.content_start + piece.core_start;
            }
            if byte <= piece.disp_start {
                return self.content_start + piece.core_start;
            }
            if byte < piece.disp_end {
                if piece.style == PieceStyle::Text {
                    let sub = &self.display[piece.disp_start..piece.disp_end];
                    let rel = byte - piece.disp_start;
                    let units = byte_to_utf16(sub, rel);
                    return self.content_start + piece.core_start + units;
                }
                return self.content_start + piece.core_start + piece.core_size;
            }
            if byte == piece.disp_end {
                return self.content_start + piece.core_start + piece.core_size;
            }
        }
        self.content_start + self.content_size
    }

    /// Editable-display byte offset for a core position (prefix excluded).
    pub fn core_to_editable_byte(&self, position: usize) -> usize {
        if self.empty_placeholder {
            return 0;
        }
        let d = self.core_to_display(position);
        d.saturating_sub(self.prefix_bytes)
            .min(self.editable_display_len_bytes())
    }

    /// Core position for an editable-display byte offset (prefix excluded).
    pub fn editable_byte_to_core(&self, byte: usize) -> usize {
        if self.empty_placeholder {
            return self.content_start;
        }
        let d = self.prefix_bytes + byte.min(self.editable_display_len_bytes());
        self.display_to_core(d)
    }

    pub fn caret_display_byte(&self, position: usize) -> usize {
        if self.empty_placeholder {
            return self.prefix_bytes;
        }
        self.core_to_display(position).max(self.prefix_bytes)
    }

    pub fn selection_display_range(&self, from: usize, to: usize) -> Option<(usize, usize)> {
        let block_end = self.content_start + self.content_size;
        if to <= self.content_start && !(from == to && from == self.content_start) {
            return None;
        }
        if from >= block_end && !(from == to && from == block_end) {
            return None;
        }
        let lo_core = from.max(self.content_start);
        let hi_core = to.min(block_end);
        let mut lo = self.core_to_display(lo_core);
        let mut hi = self.core_to_display(hi_core);
        if self.empty_placeholder {
            lo = self.prefix_bytes;
            hi = self.prefix_bytes;
        }
        lo = lo.max(self.prefix_bytes);
        hi = hi.max(lo);
        Some((lo, hi))
    }
}

#[derive(Clone, Debug)]
pub enum RenderEntry {
    Block {
        index: usize,
        quote_depth: usize,
    },
    Hr {
        pos: usize,
        row_kind: RowKind,
        quote_depth: usize,
    },
    TableRow {
        cells: Vec<usize>,
        header: bool,
        table_pos: usize,
        quote_depth: usize,
    },
}

/// Metadata for one top-level `doc.content` child. The flattened blocks and
/// entries produced by a child form contiguous ranges, which lets incremental
/// updates rebuild only the changed top-level children.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RenderChunk {
    pub doc_start: usize,
    pub doc_end: usize,
    pub entry_start: usize,
    pub entry_end: usize,
    pub block_start: usize,
    pub block_end: usize,
}

#[derive(Clone, Debug, Default)]
pub struct RenderModel {
    pub blocks: Vec<Rc<TextBlockModel>>,
    pub entries: Vec<RenderEntry>,
    pub chunks: Vec<RenderChunk>,
}

impl RenderModel {
    pub fn changed_block_entries(&self) -> Vec<usize> {
        let mut out = Vec::new();
        for entry in &self.entries {
            match entry {
                RenderEntry::Block { index, .. } => {
                    let b = &self.blocks[*index];
                    if b.row_kind != RowKind::Current || b.has_review_inline {
                        out.push(*index);
                    }
                }
                RenderEntry::Hr { row_kind, .. } => {
                    if *row_kind != RowKind::Current {
                        out.push(usize::MAX);
                    }
                }
                RenderEntry::TableRow { .. } => {}
            }
        }
        out
    }

    /// Entry indices matching [`Self::changed_block_entries`], in the same
    /// order. Used for review navigation, where scrolling targets a list entry
    /// rather than a flattened block index.
    pub fn changed_entry_indices(&self) -> Vec<usize> {
        let mut out = Vec::new();
        for (entry_ix, entry) in self.entries.iter().enumerate() {
            match entry {
                RenderEntry::Block { index, .. } => {
                    let b = &self.blocks[*index];
                    if b.row_kind != RowKind::Current || b.has_review_inline {
                        out.push(entry_ix);
                    }
                }
                RenderEntry::Hr { row_kind, .. } => {
                    if *row_kind != RowKind::Current {
                        out.push(entry_ix);
                    }
                }
                RenderEntry::TableRow { .. } => {}
            }
        }
        out
    }
}

struct Walker {
    blocks: Vec<Rc<TextBlockModel>>,
    entries: Vec<RenderEntry>,
}

#[derive(Clone, Default)]
struct Extra {
    list_depth: usize,
    marker_text: Option<String>,
    marker_task: Option<TaskMarker>,
    unit_pos: Option<usize>,
    indent: f32,
    table_cell: Option<(usize, usize)>,
}

/// Turn the first block of a page into the Notion page-title block and give an
/// empty title a visible placeholder. The title is stored as a normal heading
/// in the core document so selection, caret, IME and undo work across it.
pub fn mark_page_title(model: &mut RenderModel) {
    let Some(first) = model.blocks.first().cloned() else {
        return;
    };
    let mut block = (*first).clone();
    block.kind = BlockKind::PageTitle;
    block.move_pos = None;
    if block.empty_placeholder {
        let placeholder = "Untitled";
        block.display = placeholder.into();
        block.pieces = Rc::new(vec![DisplayPiece {
            disp_start: 0,
            disp_end: placeholder.len(),
            core_start: 0,
            core_size: 0,
            marks: Vec::new(),
            style: PieceStyle::Placeholder,
        }]);
        block.prefix_bytes = 0;
    }
    model.blocks[0] = Rc::new(block);
}

pub fn build_render_model(doc: &Node) -> RenderModel {
    let mut walker = Walker {
        blocks: Vec::with_capacity(doc.content.len()),
        entries: Vec::with_capacity(doc.content.len()),
    };
    let mut chunks = Vec::with_capacity(doc.content.len());
    walk_top_level(&mut walker, &doc.content, 0, &mut chunks);
    RenderModel {
        blocks: walker.blocks,
        entries: walker.entries,
        chunks,
    }
}

/// Walk top-level `doc.content` children, appending entries, blocks and one
/// [`RenderChunk`] per child. Returns the absolute document position after the
/// last child.
fn walk_top_level(
    walker: &mut Walker,
    children: &[Node],
    mut offset: usize,
    chunks: &mut Vec<RenderChunk>,
) -> usize {
    for child in children {
        let doc_start = offset;
        let entry_start = walker.entries.len();
        let block_start = walker.blocks.len();
        walker.walk_block(child, doc_start, 0, &Extra::default());
        offset += child.node_size();
        chunks.push(RenderChunk {
            doc_start,
            doc_end: offset,
            entry_start,
            entry_end: walker.entries.len(),
            block_start,
            block_end: walker.blocks.len(),
        });
    }
    offset
}

/// Build a render model from `doc`, reusing `previous` when `change` describes
/// the top-level `doc.content` child range that was replaced. `None` for the
/// change (or any range that cannot be applied) falls back to a full rebuild.
pub fn build_render_model_from(
    previous: Option<&RenderModel>,
    doc: &Node,
    change: Option<DocChange>,
) -> RenderModel {
    match (previous, change) {
        (Some(previous), Some(change)) => update_render_model(previous, doc, change),
        _ => build_render_model(doc),
    }
}

pub fn update_render_model(previous: &RenderModel, doc: &Node, change: DocChange) -> RenderModel {
    let old_range: Range<usize> = change.old_range;
    let new_range: Range<usize> = change.new_range;
    if !can_increment(previous, doc, &old_range, &new_range) {
        return build_render_model(doc);
    }

    let prefix_chunks = old_range.start;
    let prefix_entry_count = if prefix_chunks == 0 {
        0
    } else {
        previous.chunks[prefix_chunks - 1].entry_end
    };
    let prefix_block_count = if prefix_chunks == 0 {
        0
    } else {
        previous.chunks[prefix_chunks - 1].block_end
    };
    let prefix_doc_end = if prefix_chunks == 0 {
        0
    } else {
        previous.chunks[prefix_chunks - 1].doc_end
    };
    let old_after_entry = if old_range.end == 0 {
        0
    } else {
        previous.chunks[old_range.end - 1].entry_end
    };
    let old_after_block = if old_range.end == 0 {
        0
    } else {
        previous.chunks[old_range.end - 1].block_end
    };
    let old_after_doc = if old_range.end == 0 {
        0
    } else {
        previous.chunks[old_range.end - 1].doc_end
    };

    let mut sub = Walker {
        blocks: Vec::new(),
        entries: Vec::new(),
    };
    let mut changed_chunks = Vec::with_capacity(new_range.len());
    let new_after_doc = walk_top_level(
        &mut sub,
        &doc.content[new_range.clone()],
        prefix_doc_end,
        &mut changed_chunks,
    );

    let old_changed_blocks = old_after_block - prefix_block_count;
    let old_changed_entries = old_after_entry - prefix_entry_count;
    let block_delta = sub.blocks.len() as i64 - old_changed_blocks as i64;
    let entry_delta = sub.entries.len() as i64 - old_changed_entries as i64;
    let doc_delta = new_after_doc as i64 - old_after_doc as i64;

    let suffix_blocks = previous.blocks.len() - old_after_block;
    let mut blocks = Vec::with_capacity(prefix_block_count + sub.blocks.len() + suffix_blocks);
    blocks.extend(previous.blocks[..prefix_block_count].iter().cloned());
    blocks.extend(sub.blocks.iter().cloned());
    if doc_delta == 0 {
        blocks.extend(previous.blocks[old_after_block..].iter().cloned());
    } else {
        blocks.extend(
            previous.blocks[old_after_block..]
                .iter()
                .map(|block| shift_block(block, doc_delta)),
        );
    }

    let suffix_entries = previous.entries.len() - old_after_entry;
    let mut entries = Vec::with_capacity(prefix_entry_count + sub.entries.len() + suffix_entries);
    entries.extend(previous.entries[..prefix_entry_count].iter().cloned());
    for entry in sub.entries {
        let mut entry = entry;
        offset_entry_blocks(&mut entry, prefix_block_count);
        entries.push(entry);
    }
    for entry in &previous.entries[old_after_entry..] {
        let mut entry = entry.clone();
        shift_entry_positions(&mut entry, block_delta, doc_delta);
        entries.push(entry);
    }

    let mut chunks = Vec::with_capacity(doc.content.len());
    chunks.extend(previous.chunks[..prefix_chunks].iter().cloned());
    for chunk in changed_chunks {
        chunks.push(RenderChunk {
            doc_start: chunk.doc_start,
            doc_end: chunk.doc_end,
            entry_start: chunk.entry_start + prefix_entry_count,
            entry_end: chunk.entry_end + prefix_entry_count,
            block_start: chunk.block_start + prefix_block_count,
            block_end: chunk.block_end + prefix_block_count,
        });
    }
    for chunk in &previous.chunks[old_range.end..] {
        chunks.push(RenderChunk {
            doc_start: add_delta(chunk.doc_start, doc_delta),
            doc_end: add_delta(chunk.doc_end, doc_delta),
            entry_start: add_delta(chunk.entry_start, entry_delta),
            entry_end: add_delta(chunk.entry_end, entry_delta),
            block_start: add_delta(chunk.block_start, block_delta),
            block_end: add_delta(chunk.block_end, block_delta),
        });
    }

    RenderModel {
        blocks,
        entries,
        chunks,
    }
}

fn can_increment(
    previous: &RenderModel,
    doc: &Node,
    old_range: &Range<usize>,
    new_range: &Range<usize>,
) -> bool {
    if old_range.start > old_range.end || new_range.start > new_range.end {
        return false;
    }
    // Reused prefix/suffix children must sit at the same top-level index.
    if old_range.start != new_range.start {
        return false;
    }
    if old_range.end > previous.chunks.len() || new_range.end > doc.content.len() {
        return false;
    }
    if previous.chunks.len() - old_range.end != doc.content.len() - new_range.end {
        return false;
    }
    if previous.chunks.is_empty() && (!previous.blocks.is_empty() || !previous.entries.is_empty()) {
        return false;
    }
    if let Some(last) = previous.chunks.last() {
        if last.block_end != previous.blocks.len() || last.entry_end != previous.entries.len() {
            return false;
        }
    }
    // Guard against ragged chunk ranges from a hand-built model.
    let mut last_entry = 0;
    let mut last_block = 0;
    for chunk in &previous.chunks {
        if chunk.entry_start != last_entry || chunk.block_start != last_block {
            return false;
        }
        last_entry = chunk.entry_end;
        last_block = chunk.block_end;
    }
    true
}

fn add_delta(value: usize, delta: i64) -> usize {
    if delta >= 0 {
        value.saturating_add(delta as usize)
    } else {
        value.saturating_sub(delta.unsigned_abs() as usize)
    }
}

fn shift_block(block: &Rc<TextBlockModel>, delta: i64) -> Rc<TextBlockModel> {
    if delta == 0 {
        return block.clone();
    }
    let mut shifted = (**block).clone();
    shifted.block_pos = add_delta(shifted.block_pos, delta);
    shifted.content_start = add_delta(shifted.content_start, delta);
    shifted.move_pos = shifted
        .move_pos
        .map(|pos| add_delta(pos, delta));
    if let Some(marker) = shifted.marker.as_mut() {
        marker.item_pos = add_delta(marker.item_pos, delta);
    }
    Rc::new(shifted)
}

fn offset_entry_blocks(entry: &mut RenderEntry, offset: usize) {
    match entry {
        RenderEntry::Block { index, .. } => *index += offset,
        RenderEntry::Hr { .. } => {}
        RenderEntry::TableRow { cells, .. } => {
            for cell in cells {
                *cell += offset;
            }
        }
    }
}

fn shift_entry_positions(entry: &mut RenderEntry, block_delta: i64, doc_delta: i64) {
    match entry {
        RenderEntry::Block { index, .. } => *index = add_delta(*index, block_delta),
        RenderEntry::Hr { pos, .. } => *pos = add_delta(*pos, doc_delta),
        RenderEntry::TableRow {
            cells, table_pos, ..
        } => {
            for cell in cells {
                *cell = add_delta(*cell, block_delta);
            }
            *table_pos = add_delta(*table_pos, doc_delta);
        }
    }
}

impl Walker {
    fn walk_children(
        &mut self,
        children: &[Node],
        content_start: usize,
        quote_depth: usize,
        base_extra: &Extra,
        marker_for_first: bool,
    ) {
        let mut offset = 0usize;
        for (idx, child) in children.iter().enumerate() {
            let child_before = content_start + offset;
            let mut extra = base_extra.clone();
            if !(marker_for_first && idx == 0) {
                extra.marker_text = None;
                extra.marker_task = None;
                extra.unit_pos = None;
            }
            self.walk_block(child, child_before, quote_depth, &extra);
            offset += child.node_size();
        }
    }

    fn walk_block(&mut self, node: &Node, node_before: usize, quote_depth: usize, extra: &Extra) {
        match node.kind {
            NodeKind::Paragraph | NodeKind::Heading | NodeKind::CodeBlock => {
                self.push_textblock(node, node_before, quote_depth, extra, true);
            }
            NodeKind::Hr => {
                self.entries.push(RenderEntry::Hr {
                    pos: node_before,
                    row_kind: node.row_kind,
                    quote_depth,
                });
            }
            NodeKind::Blockquote => {
                let mut child_extra = extra.clone();
                child_extra.marker_text = None;
                child_extra.marker_task = None;
                child_extra.unit_pos = None;
                self.walk_children(
                    &node.content,
                    node_before + 1,
                    quote_depth + 1,
                    &child_extra,
                    false,
                );
            }
            NodeKind::BulletList | NodeKind::OrderedList => {
                let list_depth = extra.list_depth + 1;
                let list_content_start = node_before + 1;
                let mut item_offset = 0usize;
                for (item_idx, item) in node.content.iter().enumerate() {
                    let item_before = list_content_start + item_offset;
                    let marker = if let Some(checked) = item.checked {
                        (
                            // Task checkboxes are painted shapes in the GPUI editor; the
                            // prefix only reserves their cell. Six spaces give the same
                            // width for checked and unchecked rows and leave the gap before
                            // the item text.
                            "      ".to_string(),
                            Some(TaskMarker {
                                item_pos: item_before,
                                checked,
                            }),
                        )
                    } else if node.kind == NodeKind::OrderedList {
                        let num = node.order.max(1) + item_idx as i64;
                        (format!("{num}. "), None)
                    } else {
                        ("• ".to_string(), None)
                    };
                    let mut child_extra = Extra {
                        list_depth,
                        marker_text: Some(marker.0),
                        marker_task: marker.1,
                        unit_pos: Some(item_before),
                        // Top-level list items sit on the text margin; nesting adds 20px.
                        indent: (list_depth.saturating_sub(1) as f32) * 20.0,
                        table_cell: None,
                    };
                    let item_content_start = item_before + 1;
                    let mut child_offset = 0usize;
                    for (cidx, child) in item.content.iter().enumerate() {
                        let child_before = item_content_start + child_offset;
                        let mut cextra = child_extra.clone();
                        if cidx > 0 {
                            cextra.marker_text = None;
                            cextra.marker_task = None;
                            cextra.unit_pos = None;
                            // Keep the item's indentation for continuation blocks.
                        }
                        self.walk_block(child, child_before, quote_depth, &cextra);
                        child_offset += child.node_size();
                        child_extra.marker_text = None;
                        child_extra.marker_task = None;
                        child_extra.unit_pos = None;
                    }
                    item_offset += item.node_size();
                }
            }
            NodeKind::ListItem => {
                let mut extra = extra.clone();
                extra.list_depth += 1;
                extra.indent = (extra.list_depth.saturating_sub(1) as f32) * 20.0;
                extra.unit_pos = Some(node_before);
                self.walk_children(&node.content, node_before + 1, quote_depth, &extra, true);
            }
            NodeKind::Table => {
                let table_content_start = node_before + 1;
                let mut row_offset = 0usize;
                for (row_idx, row) in node.content.iter().enumerate() {
                    let row_before = table_content_start + row_offset;
                    let row_content_start = row_before + 1;
                    let header = row.content.iter().all(|c| c.kind == NodeKind::TableHeader)
                        && !row.content.is_empty();
                    let mut cells = Vec::new();
                    let mut cell_offset = 0usize;
                    for (col_idx, cell) in row.content.iter().enumerate() {
                        let cell_before = row_content_start + cell_offset;
                        let cell_extra = Extra {
                            list_depth: 0,
                            marker_text: None,
                            marker_task: None,
                            unit_pos: None,
                            indent: 0.0,
                            table_cell: Some((row_idx, col_idx)),
                        };
                        if let Some(first) = cell.content.first() {
                            let para_before = cell_before + 1;
                            let idx = self.blocks.len();
                            self.push_textblock(
                                first,
                                para_before,
                                quote_depth,
                                &cell_extra,
                                false,
                            );
                            cells.push(idx);
                            // Any extra cell content (not produced by the schema) is ignored.
                        }
                        cell_offset += cell.node_size();
                    }
                    self.entries.push(RenderEntry::TableRow {
                        cells,
                        header,
                        table_pos: node_before,
                        quote_depth,
                    });
                    row_offset += row.node_size();
                }
            }
            _ => {
                self.walk_children(&node.content, node_before + 1, quote_depth, extra, false);
            }
        }
    }

    fn push_textblock(
        &mut self,
        node: &Node,
        node_before: usize,
        quote_depth: usize,
        extra: &Extra,
        add_entry: bool,
    ) {
        let kind = match node.kind {
            NodeKind::Heading => BlockKind::Heading(node.level.clamp(1, 6)),
            NodeKind::CodeBlock => BlockKind::CodeBlock,
            _ => BlockKind::Paragraph,
        };
        let content_start = node_before + 1;
        let content_size = node.content_size();
        let mut display = String::new();
        let mut pieces: Vec<DisplayPiece> = Vec::new();
        let mut has_review_inline = false;
        if let Some(marker) = &extra.marker_text {
            let start = display.len();
            display.push_str(marker);
            let end = display.len();
            pieces.push(DisplayPiece {
                disp_start: start,
                disp_end: end,
                core_start: 0,
                core_size: 0,
                marks: Vec::new(),
                style: PieceStyle::Prefix {
                    checked: extra.marker_task.map(|m| m.checked),
                },
            });
        }
        let prefix_bytes = display.len();
        let mut core_offset = 0usize;
        for child in &node.content {
            let core_size = child.node_size();
            if child.is_text() {
                let start = display.len();
                display.push_str(&child.text);
                let end = display.len();
                if child.has_mark(MarkKind::Removed) || child.has_mark(MarkKind::Added) {
                    has_review_inline = true;
                }
                pieces.push(DisplayPiece {
                    disp_start: start,
                    disp_end: end,
                    core_start: core_offset,
                    core_size,
                    marks: child.marks.clone(),
                    style: PieceStyle::Text,
                });
            } else {
                let (text, style) = match child.kind {
                    NodeKind::HardBreak => ("\n".to_string(), PieceStyle::HardBreak),
                    NodeKind::Equation => {
                        let latex = if child.latex.is_empty() {
                            "\\;"
                        } else {
                            child.latex.as_str()
                        };
                        (format!("${latex}$"), PieceStyle::Equation)
                    }
                    NodeKind::Image => {
                        let label = if child.alt.is_empty() {
                            child.src.clone()
                        } else {
                            child.alt.clone()
                        };
                        (format!("[image: {label}]"), PieceStyle::Image)
                    }
                    _ => (child.text_content(), PieceStyle::Text),
                };
                if child.has_mark(MarkKind::Removed) || child.has_mark(MarkKind::Added) {
                    has_review_inline = true;
                }
                let start = display.len();
                display.push_str(&text);
                let end = display.len();
                pieces.push(DisplayPiece {
                    disp_start: start,
                    disp_end: end,
                    core_start: core_offset,
                    core_size,
                    marks: child.marks.clone(),
                    style,
                });
            }
            core_offset += core_size;
        }
        let mut empty_placeholder = false;
        if pieces
            .iter()
            .all(|p| matches!(p.style, PieceStyle::Prefix { .. }))
        {
            // Empty textblock: keep a zero-width placeholder so the line has height
            // and can be hit-tested.
            empty_placeholder = true;
            let start = display.len();
            display.push('\u{200B}');
            let end = display.len();
            pieces.push(DisplayPiece {
                disp_start: start,
                disp_end: end,
                core_start: 0,
                core_size: 0,
                marks: Vec::new(),
                style: PieceStyle::Placeholder,
            });
        }
        let idx = self.blocks.len();
        self.blocks.push(Rc::new(TextBlockModel {
            block_pos: node_before,
            content_start,
            content_size,
            kind,
            display: display.into(),
            pieces: Rc::new(pieces),
            prefix_bytes,
            empty_placeholder,
            marker: extra.marker_task,
            move_pos: extra
                .table_cell
                .is_none()
                .then(|| extra.unit_pos.unwrap_or(node_before)),
            indent: extra.indent,
            quote_depth,
            row_kind: node.row_kind,
            table_cell: extra.table_cell,
            has_review_inline,
        }));
        if add_entry {
            self.entries.push(RenderEntry::Block {
                index: idx,
                quote_depth,
            });
        }
    }
}

pub fn byte_to_utf16(text: &str, byte: usize) -> usize {
    let byte = byte.min(text.len());
    let mut clamped = byte;
    while clamped > 0 && !text.is_char_boundary(clamped) {
        clamped -= 1;
    }
    text[..clamped].encode_utf16().count()
}

pub fn utf16_to_byte_local(text: &str, units: usize) -> usize {
    let mut count = 0usize;
    for (byte, ch) in text.char_indices() {
        if count >= units {
            return byte;
        }
        let len = ch.len_utf16();
        if count + len > units {
            return byte;
        }
        count += len;
    }
    text.len()
}

/// Select all core positions on the editable display text if the block contains
/// the given core position (used by tests/helpers).
pub fn clamp_utf16(text: &str, units: usize) -> String {
    utf16_slice(text, 0, units.min(utf16_len(text))).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use notion_md_core::markdown_to_doc;
    use notion_md_core::model::Node;
    use notion_md_core::DocChange;
    use std::rc::Rc;

    #[test]
    fn inline_mapping_round_trips_text_and_atoms() {
        let doc = markdown_to_doc("# Title\n\nA **bold** $x^2$ end\n\n- [x] task\n");
        let model = build_render_model(&doc);
        let para = model
            .blocks
            .iter()
            .find(|b| b.display.contains("A "))
            .expect("paragraph block");
        assert_eq!(para.content_start, para.block_pos + 1);
        // Every valid caret position maps into the editable display and back.
        for pos in para.content_start..=para.content_start + para.content_size {
            let byte = para.core_to_display(pos);
            assert!(byte <= para.display.len());
            assert!(para.display.is_char_boundary(byte));
            let back = para.display_to_core(byte);
            // Positions inside multi-character atoms collapse to the atom end.
            if back != pos {
                assert!(back == para.content_start + para.content_size || back > pos);
            }
            let editable = para.core_to_editable_byte(pos);
            assert!(editable <= para.editable_display_len_bytes());
            let back2 = para.editable_byte_to_core(editable);
            assert!(back2 >= para.content_start && back2 <= para.content_start + para.content_size);
        }
        // The task list item carries a checkbox marker and item position.
        let item = model
            .blocks
            .iter()
            .find(|b| b.marker.is_some())
            .expect("task item block");
        assert!(item.display.starts_with("      "));
        let marker = item.marker.unwrap();
        assert!(marker.checked);
        assert_eq!(item.prefix_bytes, 6);
    }

    #[test]
    fn table_cells_render_only_inside_table_rows() {
        let doc = markdown_to_doc("| a | b |\n| --- | --- |\n| c | d |\n");
        let model = build_render_model(&doc);
        assert_eq!(model.blocks.len(), 4);
        let block_entries = model
            .entries
            .iter()
            .filter(|e| matches!(e, RenderEntry::Block { .. }))
            .count();
        assert_eq!(block_entries, 0, "table cells must not be emitted twice");
        let rows: Vec<_> = model
            .entries
            .iter()
            .filter(|e| matches!(e, RenderEntry::TableRow { .. }))
            .collect();
        assert_eq!(rows.len(), 2);
        match rows[0] {
            RenderEntry::TableRow { cells, header, .. } => {
                assert!(*header);
                assert_eq!(cells.len(), 2);
                assert_eq!(model.blocks[cells[0]].display, "a");
                assert_eq!(model.blocks[cells[1]].display, "b");
            }
            _ => unreachable!(),
        }
        // Cell paragraph positions line up with core ProseMirror positions.
        let first = &model.blocks[0];
        let r = notion_md_core::pos::resolve(&doc, first.content_start);
        assert!(r.parent().is_textblock());
        assert_eq!(r.parent().text_content(), "a");
    }

    #[test]
    fn incremental_update_matches_full_rebuild() {
        let doc = markdown_to_doc("# Title\n\nA **bold** para\n\n- [x] task\n\n---\n\n| a | b |\n| --- | --- |\n| c | d |\n");
        let base = build_render_model(&doc);
        assert_eq!(base.chunks.len(), doc.content.len());

        // Replace a middle top-level child (a paragraph) and add one after it.
        let mut next_doc = doc.clone();
        assert!(next_doc.content.len() > 2);
        let new_para = Node::paragraph(vec![Node::text("changed text", Vec::new())]);
        next_doc.content[1] = new_para.clone();
        next_doc
            .content
            .insert(2, Node::paragraph(vec![Node::text("inserted", Vec::new())]));
        let change = DocChange {
            old_range: 1..2,
            new_range: 1..3,
        };
        let incremental = update_render_model(&base, &next_doc, change);
        let full = build_render_model(&next_doc);
        assert_eq!(incremental.blocks.len(), full.blocks.len());
        assert_eq!(incremental.entries.len(), full.entries.len());
        assert_eq!(incremental.chunks, full.chunks);
        for (a, b) in incremental.blocks.iter().zip(full.blocks.iter()) {
            assert_eq!(a.block_pos, b.block_pos);
            assert_eq!(a.content_start, b.content_start);
            assert_eq!(a.content_size, b.content_size);
            assert_eq!(a.display, b.display);
            assert_eq!(a.kind, b.kind);
            assert_eq!(a.row_kind, b.row_kind);
            assert_eq!(a.marker.map(|m| m.item_pos), b.marker.map(|m| m.item_pos));
        }
        // Untouched prefix blocks are reused by pointer.
        assert!(Rc::ptr_eq(&incremental.blocks[0], &base.blocks[0]));

        // Deletion of a top-level child matches a full rebuild as well.
        let mut shrunk = next_doc.clone();
        shrunk.content.remove(1);
        shrunk.content.remove(1);
        let change = DocChange {
            old_range: 1..3,
            new_range: 1..1,
        };
        let incremental = update_render_model(&incremental, &shrunk, change);
        let full = build_render_model(&shrunk);
        assert_eq!(incremental.chunks, full.chunks);
        assert_eq!(incremental.blocks.len(), full.blocks.len());
        assert_eq!(incremental.entries.len(), full.entries.len());
        for (a, b) in incremental.blocks.iter().zip(full.blocks.iter()) {
            assert_eq!(a.block_pos, b.block_pos);
            assert_eq!(a.content_start, b.content_start);
            assert_eq!(a.display, b.display);
        }
    }

    #[test]
    fn empty_block_has_hit_testable_placeholder_but_empty_editable_text() {
        let doc = markdown_to_doc("");
        let model = build_render_model(&doc);
        let block = &model.blocks[0];
        assert!(block.empty_placeholder);
        assert_eq!(block.editable_display(), "");
        assert_eq!(block.display.len(), '\u{200B}'.len_utf8());
        assert_eq!(block.core_to_editable_byte(block.content_start), 0);
        assert_eq!(block.editable_byte_to_core(0), block.content_start);
    }
}
