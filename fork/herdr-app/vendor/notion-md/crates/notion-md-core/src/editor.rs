//! Editor runtime: state, history, payloads, snapshots and callbacks.

use crate::commands::run_command;
use crate::html::html_from_doc;
use crate::markdown::markdown_from_doc;
use crate::model::{Mark, MarkKind, Node};
use crate::parse::markdown_to_doc;
use crate::pos::resolve;
use crate::pos::selection_near;
use crate::rows::{clean_markdown_from_rows, rows_to_doc, Row};
use crate::state::{
    DocState, EditorStateJson, Payload, Selection, SelectionInfo, Snapshot, StoredSelection,
};
use crate::tree::{
    delete_range, editable_gaps, ghost_info, insert_inline_at, protected_ranges, splice_range,
};
use serde_json::Value;
use std::collections::VecDeque;
use std::ops::Range;

const UNDO_MAX_STEPS: usize = 100;
/// Hard memory budget for undo/redo top-level patches. Entries retain only
/// the changed top-level nodes (shared copy-on-write subtrees) so a long
/// editing session stays far below the budget.
const HISTORY_BYTE_BUDGET: usize = 4 * 1024 * 1024;

/// Top-level `doc.content` range that changed between two document revisions.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DocChange {
    pub old_range: Range<usize>,
    pub new_range: Range<usize>,
}

pub(crate) struct HistoryEntry {
    pub old_range: Range<usize>,
    pub new_range: Range<usize>,
    pub old_nodes: Vec<Node>,
    pub new_nodes: Vec<Node>,
    pub before_selection: Selection,
    pub before_stored_marks: Option<Vec<Mark>>,
    pub after_selection: Selection,
    pub after_stored_marks: Option<Vec<Mark>>,
    /// Absolute position where `new_range` starts. Cached for the active
    /// typing group so joins avoid scanning top-level blocks.
    pub window_pos_start: usize,
    pub bytes: usize,
}

struct TopDiff {
    old_range: Range<usize>,
    new_range: Range<usize>,
    old_nodes: Vec<Node>,
    new_nodes: Vec<Node>,
}

fn nodes_equal(a: &Node, b: &Node) -> bool {
    a.ptr_eq(b) || a == b
}

/// Diff top-level document children using pointer equality for unchanged
/// subtrees and structural equality for the changed span.
fn diff_top_level_slices(old: &[Node], new: &[Node]) -> Option<TopDiff> {
    let mut start = 0usize;
    let min_len = old.len().min(new.len());
    while start < min_len && nodes_equal(&old[start], &new[start]) {
        start += 1;
    }
    if start == old.len() && start == new.len() {
        return None;
    }
    let mut old_end = old.len();
    let mut new_end = new.len();
    while old_end > start && new_end > start && nodes_equal(&old[old_end - 1], &new[new_end - 1]) {
        old_end -= 1;
        new_end -= 1;
    }
    Some(TopDiff {
        old_range: start..old_end,
        new_range: start..new_end,
        old_nodes: old[start..old_end].to_vec(),
        new_nodes: new[start..new_end].to_vec(),
    })
}

fn diff_top_level(old_doc: &Node, new_doc: &Node) -> Option<TopDiff> {
    diff_top_level_slices(&old_doc.content, &new_doc.content)
}

/// Compose an open typing-group entry with a subsequent top-level diff.
fn compose_entry(entry: &mut HistoryEntry, current: &[Node], next: &[Node], q: &TopDiff) {
    let p_start = entry.new_range.start;
    let p_end = entry.new_range.end;
    let q_start = q.old_range.start;
    let q_old_end = q.old_range.end;
    debug_assert_eq!(q_start, q.new_range.start);
    let u_start = p_start.min(q_start);
    let u_end = p_end.max(q_old_end);

    let mut old_nodes =
        Vec::with_capacity((p_start - u_start) + entry.old_nodes.len() + (u_end - p_end));
    old_nodes.extend(current[u_start..p_start].iter().cloned());
    old_nodes.extend(entry.old_nodes.iter().cloned());
    old_nodes.extend(current[p_end..u_end].iter().cloned());

    let mut new_nodes =
        Vec::with_capacity((q_start - u_start) + q.new_nodes.len() + (u_end - q_old_end));
    new_nodes.extend(current[u_start..q_start].iter().cloned());
    new_nodes.extend(q.new_nodes.iter().cloned());
    new_nodes.extend(current[q_old_end..u_end].iter().cloned());

    if u_start != p_start {
        entry.window_pos_start = next[..u_start].iter().map(|n| n.node_size()).sum();
    }
    entry.old_range = u_start..u_start + old_nodes.len();
    entry.new_range = u_start..u_start + new_nodes.len();
    entry.old_nodes = old_nodes;
    entry.new_nodes = new_nodes;
}

/// Cheap upper-bound estimate of the heap held by a document subtree.
fn estimate_node_bytes(node: &Node) -> usize {
    let mut bytes = std::mem::size_of::<Node>()
        + std::mem::size_of::<crate::model::NodeInner>()
        + node.text.len()
        + node.latex.len()
        + node.src.len()
        + node.alt.len()
        + node.language.as_ref().map_or(0, |s| s.len())
        + node.title.as_ref().map_or(0, |s| s.len())
        + node.marks.len() * std::mem::size_of::<Mark>()
        + node.content.capacity() * std::mem::size_of::<Node>();
    for child in &node.content {
        bytes += estimate_node_bytes(child);
    }
    bytes
}

fn estimate_marks_bytes(marks: &Option<Vec<Mark>>) -> usize {
    let Some(marks) = marks else {
        return 0;
    };
    let mut bytes = marks.capacity() * std::mem::size_of::<Mark>();
    for mark in marks {
        bytes += match mark {
            Mark::Link { href, title } => {
                href.as_ref().map_or(0, |s| s.len()) + title.as_ref().map_or(0, |s| s.len())
            }
            Mark::Color { color } | Mark::Highlight { color } => {
                color.as_ref().map_or(0, |s| s.len())
            }
            Mark::Comment { id, body, author } => id.len() + body.len() + author.len(),
            _ => 0,
        };
    }
    bytes
}

fn estimate_entry_bytes(entry: &HistoryEntry) -> usize {
    let mut bytes = std::mem::size_of::<HistoryEntry>()
        + entry.old_nodes.capacity() * std::mem::size_of::<Node>()
        + entry.new_nodes.capacity() * std::mem::size_of::<Node>()
        + estimate_marks_bytes(&entry.before_stored_marks)
        + estimate_marks_bytes(&entry.after_stored_marks);
    for node in &entry.old_nodes {
        bytes += estimate_node_bytes(node);
    }
    for node in &entry.new_nodes {
        bytes += estimate_node_bytes(node);
    }
    bytes
}

fn node_has_removed_mark(node: &Node) -> bool {
    if node.has_mark(MarkKind::Removed) {
        return true;
    }
    node.content.iter().any(node_has_removed_mark)
}

pub(crate) struct History {
    pub undo_stack: VecDeque<HistoryEntry>,
    pub redo_stack: VecDeque<HistoryEntry>,
    pub undo_bytes: usize,
    pub redo_bytes: usize,
    pub group_open: bool,
    pub last_after: Option<Selection>,
    pub last_tick: u64,
}

impl History {
    fn new() -> History {
        History {
            undo_stack: VecDeque::new(),
            redo_stack: VecDeque::new(),
            undo_bytes: 0,
            redo_bytes: 0,
            group_open: false,
            last_after: None,
            last_tick: 0,
        }
    }

    fn reset(&mut self) {
        self.undo_stack.clear();
        self.redo_stack.clear();
        self.undo_bytes = 0;
        self.redo_bytes = 0;
        self.group_open = false;
        self.last_after = None;
        self.last_tick = 0;
    }

    pub fn push_undo(&mut self, entry: HistoryEntry) {
        let bytes = entry.bytes;
        self.undo_bytes += bytes;
        self.undo_stack.push_back(entry);
        self.trim_undo();
    }

    fn trim_undo(&mut self) {
        while self.undo_stack.len() > UNDO_MAX_STEPS
            || (self.undo_bytes > HISTORY_BYTE_BUDGET && self.undo_stack.len() > 1)
        {
            if let Some(removed) = self.undo_stack.pop_front() {
                self.undo_bytes = self.undo_bytes.saturating_sub(removed.bytes);
            }
        }
    }

    pub fn push_redo(&mut self, entry: HistoryEntry) {
        let bytes = entry.bytes;
        self.redo_bytes += bytes;
        self.redo_stack.push_back(entry);
        while self.redo_stack.len() > UNDO_MAX_STEPS
            || (self.redo_bytes > HISTORY_BYTE_BUDGET && self.redo_stack.len() > 1)
        {
            if let Some(removed) = self.redo_stack.pop_front() {
                self.redo_bytes = self.redo_bytes.saturating_sub(removed.bytes);
            }
        }
    }

    pub fn pop_undo(&mut self) -> Option<HistoryEntry> {
        let entry = self.undo_stack.pop_back()?;
        self.undo_bytes = self.undo_bytes.saturating_sub(entry.bytes);
        Some(entry)
    }

    pub fn pop_redo(&mut self) -> Option<HistoryEntry> {
        let entry = self.redo_stack.pop_back()?;
        self.redo_bytes = self.redo_bytes.saturating_sub(entry.bytes);
        Some(entry)
    }

    pub fn clear_redo(&mut self) {
        self.redo_stack.clear();
        self.redo_bytes = 0;
    }
}

pub struct Editor {
    pub state: DocState,
    current_id: Option<i64>,
    loaded: bool,
    doc_rev: u64,
    has_removed: bool,
    pub editable: bool,
    pub dark: bool,
    destroyed: bool,
    focused: bool,
    cached_markdown: Option<String>,
    cached_html: Option<String>,
    last_doc_change: Option<DocChange>,
    history: History,
    tick: u64,
    comment_seq: u64,
    pub last_clipboard: String,
    pub on_edit: Option<Box<dyn FnMut(&Payload)>>,
    pub on_select: Option<Box<dyn FnMut(&SelectionInfo)>>,
    pub on_copy: Option<Box<dyn FnMut(&str)>>,
    pub on_status: Option<Box<dyn FnMut(&str)>>,
    pub last_status: Option<String>,
}

impl Default for Editor {
    fn default() -> Self {
        Editor::new()
    }
}

impl Editor {
    pub fn new() -> Editor {
        let doc = Node::doc(vec![Node::empty_paragraph()]);
        let selection = Selection::near(&doc, 0, 1);
        Editor {
            state: DocState::new(doc, selection),
            current_id: None,
            loaded: false,
            doc_rev: 0,
            has_removed: false,
            editable: true,
            dark: false,
            destroyed: false,
            focused: false,
            cached_markdown: None,
            cached_html: None,
            last_doc_change: None,
            history: History::new(),
            tick: 0,
            comment_seq: 0,
            last_clipboard: String::new(),
            on_edit: None,
            on_select: None,
            on_copy: None,
            on_status: None,
            last_status: None,
        }
    }

    pub fn announce_status(&mut self, message: &str) {
        self.last_status = Some(message.to_string());
        if let Some(cb) = self.on_status.as_mut() {
            cb(message);
        }
    }

    pub fn with_callbacks(
        on_edit: Option<Box<dyn FnMut(&Payload)>>,
        on_select: Option<Box<dyn FnMut(&SelectionInfo)>>,
    ) -> Editor {
        let mut editor = Editor::new();
        editor.on_edit = on_edit;
        editor.on_select = on_select;
        editor
    }

    pub fn is_destroyed(&self) -> bool {
        self.destroyed
    }

    pub fn destroy(&mut self) {
        self.destroyed = true;
    }

    pub fn current_id(&self) -> Option<i64> {
        self.current_id
    }

    pub fn is_focused(&self) -> bool {
        self.focused
    }

    pub fn set_focused(&mut self, focused: bool) {
        if self.focused == focused {
            return;
        }
        self.focused = focused;
        self.emit_select();
    }

    fn emit_select(&mut self) {
        if self.on_select.is_none() {
            return;
        }
        let info = self.selection_info();
        if let Some(cb) = self.on_select.as_mut() {
            cb(&info);
        }
    }

    fn emit_edit(&mut self) {
        if self.on_edit.is_none() {
            return;
        }
        let payload = self.payload_from_state(&self.state, self.current_id);
        if let Some(cb) = self.on_edit.as_mut() {
            cb(&payload);
        }
    }

    /// Monotonic document revision; increments whenever `state.doc` changes.
    /// UI layers use this to cache flattened render models and serialized
    /// Markdown/HTML instead of recomputing them per frame.
    pub fn doc_revision(&self) -> u64 {
        self.doc_rev
    }

    /// Top-level `doc.content` range changed by the most recent document
    /// mutation. `None` means the consumer should do a full rebuild.
    pub fn last_doc_change(&self) -> Option<DocChange> {
        self.last_doc_change.clone()
    }

    /// Whether the document contains any inline removed-marked text. Normal
    /// documents never acquire removed marks through edits, so ghost checks
    /// can skip a full-document traversal.
    pub(crate) fn has_removed_marks(&self) -> bool {
        self.has_removed
    }

    fn mark_doc_changed(&mut self) {
        self.cached_markdown = None;
        self.cached_html = None;
        self.doc_rev = self.doc_rev.wrapping_add(1);
    }

    /// Estimated bytes retained by undo/redo snapshots (bounded by
    /// `HISTORY_BYTE_BUDGET`).
    pub fn history_memory_bytes(&self) -> usize {
        self.history.undo_bytes + self.history.redo_bytes
    }

    pub fn history_len(&self) -> usize {
        self.history.undo_stack.len()
    }

    pub fn next_comment_id(&mut self) -> String {
        self.comment_seq += 1;
        format!("c-{}", self.comment_seq)
    }

    pub fn write_clipboard(&mut self, text: &str) {
        self.last_clipboard = text.to_string();
        if let Some(cb) = self.on_copy.as_mut() {
            cb(text);
        }
    }

    fn payload_from_state(&self, state: &DocState, id: Option<i64>) -> Payload {
        let markdown = self
            .cached_markdown
            .clone()
            .unwrap_or_else(|| markdown_from_doc(&state.doc));
        let html = self
            .cached_html
            .clone()
            .unwrap_or_else(|| html_from_doc(&state.doc));
        Payload {
            id,
            markdown: markdown.clone(),
            html: html.clone(),
            state: EditorStateJson {
                version: 1,
                doc: state.doc.clone(),
                selection: StoredSelection {
                    anchor: state.selection.anchor,
                    head: state.selection.head,
                },
                stored_marks: state.stored_marks.clone(),
                markdown,
                html,
            },
        }
    }

    pub fn payload(&self) -> Payload {
        self.payload_from_state(&self.state, self.current_id)
    }

    pub fn get_markdown(&mut self) -> String {
        if self.cached_markdown.is_none() {
            self.cached_markdown = Some(markdown_from_doc(&self.state.doc));
        }
        self.cached_markdown.clone().unwrap_or_default()
    }

    pub fn get_html(&mut self) -> String {
        if self.cached_html.is_none() {
            self.cached_html = Some(html_from_doc(&self.state.doc));
        }
        self.cached_html.clone().unwrap_or_default()
    }

    pub fn get_state(&mut self) -> EditorStateJson {
        self.payload().state
    }

    pub fn selection_info(&self) -> SelectionInfo {
        if self.destroyed {
            return SelectionInfo::default_info();
        }
        let from = self.state.selection.from();
        let to = self.state.selection.to();
        let (has_removed, red_only) = if self.has_removed {
            ghost_info(&self.state.doc, from, to)
        } else {
            (false, false)
        };
        SelectionInfo {
            empty: self.state.selection.empty(),
            from,
            to,
            rect: None,
            red_only,
            has_removed,
            is_active: !self.state.selection.empty() && self.focused,
        }
    }

    pub fn load(&mut self, snapshot: Snapshot) -> Payload {
        if self.destroyed {
            return self.payload();
        }
        let id = snapshot.id.or(self.current_id);
        if self.loaded && self.current_id == id {
            if let Some(dark) = snapshot.dark {
                self.dark = dark;
            }
            if let Some(editable) = snapshot.editable {
                self.editable = editable;
            }
            return self.payload();
        }

        let old_len = self.state.doc.content.len();
        let rows: Vec<Row> = snapshot.rows.unwrap_or_default();
        let from_rows = !rows.is_empty();
        let expected = if from_rows {
            clean_markdown_from_rows(&rows)
        } else {
            snapshot.markdown.clone().unwrap_or_default()
        };

        let mut state: Option<DocState> = None;
        if let Some(stored) = &snapshot.state {
            if stored.markdown == expected {
                let candidate = stored.doc.clone();
                if markdown_from_doc(&candidate) == stored.markdown {
                    let max = candidate.content_size();
                    let anchor = stored.selection.anchor;
                    let head = stored.selection.head;
                    if anchor <= max && head <= max {
                        let ra = resolve(&candidate, anchor);
                        let rh = resolve(&candidate, head);
                        if ra.parent().is_textblock() && rh.parent().is_textblock() {
                            state = Some(DocState {
                                doc: candidate,
                                selection: Selection::new(anchor, head),
                                stored_marks: stored.stored_marks.clone(),
                            });
                        }
                    }
                }
            }
        }
        let state = state.unwrap_or_else(|| {
            let doc = if from_rows {
                rows_to_doc(&rows)
            } else {
                markdown_to_doc(&expected)
            };
            let selection = Selection::near(&doc, 0, 1);
            DocState::new(doc, selection)
        });

        self.state = state;
        self.last_doc_change = Some(DocChange {
            old_range: 0..old_len,
            new_range: 0..self.state.doc.content.len(),
        });
        self.current_id = id;
        if let Some(dark) = snapshot.dark {
            self.dark = dark;
        }
        if let Some(editable) = snapshot.editable {
            self.editable = editable;
        }
        self.history.reset();
        self.loaded = true;
        self.has_removed = node_has_removed_mark(&self.state.doc);
        self.cached_markdown = None;
        self.cached_html = None;
        let payload = self.payload_from_state(&self.state, id);
        self.doc_rev = self.doc_rev.wrapping_add(1);
        self.emit_select();
        payload
    }

    /// Prepend a Notion-style page title block to the current document and put
    /// the caret at its start. The title is a normal Heading(1) block in the
    /// document so selection, caret, IME and undo work across title and body;
    /// the GPUI layer paints the first block as the page title.
    pub fn prepend_page_title(&mut self, title: &str) {
        let content = if title.is_empty() {
            Vec::new()
        } else {
            vec![Node::text(title, Vec::new())]
        };
        self.state
            .doc
            .content
            .insert(0, Node::heading(1, content));
        self.state.selection = Selection::near(&self.state.doc, 0, 1);
        self.last_doc_change = None;
        self.history.reset();
        self.cached_markdown = None;
        self.cached_html = None;
        self.has_removed = node_has_removed_mark(&self.state.doc);
        self.doc_rev = self.doc_rev.wrapping_add(1);
        self.emit_select();
    }

    pub fn appearance(&mut self, dark: Option<bool>, editable: Option<bool>) {
        if let Some(dark) = dark {
            self.dark = dark;
        }
        if let Some(editable) = editable {
            self.editable = editable;
        }
    }

    pub fn close_history(&mut self) {
        self.history.group_open = false;
        self.history.last_after = None;
    }

    /// Core commit path for document edits.
    pub(crate) fn commit_doc(
        &mut self,
        next_doc: Node,
        next_selection: Selection,
        next_stored_marks: Option<Vec<Mark>>,
        add_history: bool,
        emit_edit: bool,
    ) -> bool {
        if self.destroyed {
            return false;
        }
        let doc_changed = !nodes_equal(&self.state.doc, &next_doc);
        let sel_changed = !next_selection.eq(&self.state.selection);
        let marks_changed = next_stored_marks != self.state.stored_marks;
        if !doc_changed && !sel_changed && !marks_changed {
            return false;
        }
        let mut doc_change: Option<DocChange> = None;
        if doc_changed {
            if let Some(q) = diff_top_level(&self.state.doc, &next_doc) {
                doc_change = Some(DocChange {
                    old_range: q.old_range.clone(),
                    new_range: q.new_range.clone(),
                });
                if add_history {
                    let can_join = self.history.group_open
                        && self
                            .history
                            .last_after
                            .as_ref()
                            .map(|s| s.eq(&self.state.selection))
                            .unwrap_or(false)
                        && self.tick.saturating_sub(self.history.last_tick) <= 400;
                    self.history.clear_redo();
                    let joins = can_join && !self.history.undo_stack.is_empty();
                    if joins {
                        let (old_bytes, new_bytes) = {
                            let entry = self.history.undo_stack.back_mut().unwrap();
                            let old_bytes = entry.bytes;
                            compose_entry(entry, &self.state.doc.content, &next_doc.content, &q);
                            entry.after_selection = next_selection;
                            entry.after_stored_marks = next_stored_marks.clone();
                            let new_bytes = estimate_entry_bytes(entry);
                            entry.bytes = new_bytes;
                            (old_bytes, new_bytes)
                        };
                        self.history.undo_bytes =
                            self.history.undo_bytes.saturating_sub(old_bytes) + new_bytes;
                        self.history.trim_undo();
                    } else {
                        let start = q.new_range.start;
                        let window_pos_start: usize = next_doc.content[..start]
                            .iter()
                            .map(|n| n.node_size())
                            .sum();
                        let mut entry = HistoryEntry {
                            old_range: q.old_range,
                            new_range: q.new_range,
                            old_nodes: q.old_nodes,
                            new_nodes: q.new_nodes,
                            before_selection: self.state.selection,
                            before_stored_marks: self.state.stored_marks.clone(),
                            after_selection: next_selection,
                            after_stored_marks: next_stored_marks.clone(),
                            window_pos_start,
                            bytes: 0,
                        };
                        entry.bytes = estimate_entry_bytes(&entry);
                        self.history.push_undo(entry);
                    }
                    self.history.group_open = true;
                    self.tick += 1;
                    self.history.last_tick = self.tick;
                    self.history.last_after = Some(next_selection);
                }
            }
        }
        self.state = DocState {
            doc: next_doc,
            selection: next_selection,
            stored_marks: next_stored_marks,
        };
        if doc_changed {
            self.last_doc_change = doc_change;
            if self.has_removed {
                self.has_removed = node_has_removed_mark(&self.state.doc);
            }
            self.mark_doc_changed();
            if emit_edit {
                self.emit_edit();
            }
        }
        if doc_changed || sel_changed {
            self.emit_select();
        }
        doc_changed
    }

    /// Commit a selection/stored-marks-only change (no history record).
    pub(crate) fn commit_selection(
        &mut self,
        next_selection: Selection,
        next_stored_marks: Option<Vec<Mark>>,
    ) -> bool {
        if self.destroyed {
            return false;
        }
        let sel_changed = !next_selection.eq(&self.state.selection);
        if !sel_changed && next_stored_marks == self.state.stored_marks {
            return false;
        }
        self.state.selection = next_selection;
        self.state.stored_marks = next_stored_marks;
        if sel_changed {
            self.emit_select();
        }
        false
    }

    pub fn undo(&mut self) -> bool {
        if self.destroyed {
            return false;
        }
        let Some(mut entry) = self.history.pop_undo() else {
            return false;
        };
        entry.after_selection = self.state.selection;
        entry.after_stored_marks = self.state.stored_marks.clone();
        entry.bytes = estimate_entry_bytes(&entry);
        self.state
            .doc
            .content
            .splice(entry.new_range.clone(), entry.old_nodes.iter().cloned());
        self.state.selection = entry.before_selection;
        self.state.stored_marks = entry.before_stored_marks.clone();
        let change = DocChange {
            old_range: entry.new_range.clone(),
            new_range: entry.old_range.clone(),
        };
        self.history.push_redo(entry);
        self.history.group_open = false;
        self.history.last_after = None;
        self.last_doc_change = Some(change);
        self.has_removed = node_has_removed_mark(&self.state.doc);
        self.mark_doc_changed();
        self.emit_edit();
        self.emit_select();
        true
    }

    pub fn redo(&mut self) -> bool {
        if self.destroyed {
            return false;
        }
        let Some(mut entry) = self.history.pop_redo() else {
            return false;
        };
        entry.before_selection = self.state.selection;
        entry.before_stored_marks = self.state.stored_marks.clone();
        entry.bytes = estimate_entry_bytes(&entry);
        self.state
            .doc
            .content
            .splice(entry.old_range.clone(), entry.new_nodes.iter().cloned());
        self.state.selection = entry.after_selection;
        self.state.stored_marks = entry.after_stored_marks.clone();
        let change = DocChange {
            old_range: entry.old_range.clone(),
            new_range: entry.new_range.clone(),
        };
        self.history.push_undo(entry);
        self.history.group_open = false;
        self.history.last_after = None;
        self.last_doc_change = Some(change);
        self.has_removed = node_has_removed_mark(&self.state.doc);
        self.mark_doc_changed();
        self.emit_edit();
        self.emit_select();
        true
    }

    /// Mirrors `replaceEditable` in `src/core.mjs`.
    pub(crate) fn replace_editable(
        &mut self,
        from: usize,
        to: usize,
        insert: Vec<Node>,
        select: bool,
    ) -> bool {
        let doc = self.state.doc.clone();
        let gaps = if self.has_removed {
            editable_gaps(&doc, from, to)
        } else {
            let max = doc.content_size();
            let start = from.min(max);
            let end = to.min(max).max(start);
            vec![(start, end)]
        };
        if gaps.is_empty() {
            if select {
                let max = doc.content_size();
                let target = to.min(max);
                let near = selection_near(&doc, target, 1);
                self.commit_selection(Selection::cursor(near), None);
            }
            return true;
        }
        let insert_at = gaps[0].0;
        let mut new_doc = doc;
        for (gap_from, gap_to) in gaps.iter().rev() {
            delete_range(&mut new_doc, *gap_from, *gap_to);
        }
        let inserted_size: usize = insert.iter().map(|n| n.node_size()).sum();
        if inserted_size > 0 || !insert.is_empty() {
            insert_inline_at(&mut new_doc, insert_at, &insert);
        }
        let mut new_selection = self.state.selection;
        if select {
            let target = (insert_at + inserted_size).min(new_doc.content_size());
            let bias = if inserted_size > 0 { -1 } else { 1 };
            let near = selection_near(&new_doc, target, bias);
            new_selection = Selection::cursor(near);
        }
        self.commit_doc(new_doc, new_selection, None, true, true);
        true
    }

    pub fn delete_range_editable(&mut self, from: usize, to: usize) -> bool {
        self.replace_editable(from, to, Vec::new(), true)
    }

    pub fn set_markdown(&mut self, markdown: &str, state: Option<EditorStateJson>) {
        let next_id = self.next_sequence_id();
        self.load(Snapshot {
            id: Some(next_id),
            markdown: Some(markdown.to_string()),
            rows: None,
            state,
            dark: None,
            editable: None,
        });
    }

    pub fn set_rows(&mut self, rows: Vec<Row>) {
        let next_id = self.next_sequence_id();
        self.load(Snapshot {
            id: Some(next_id),
            markdown: None,
            rows: Some(rows),
            state: None,
            dark: None,
            editable: None,
        });
    }

    fn next_sequence_id(&self) -> i64 {
        self.current_id.unwrap_or(0) + 1
    }

    pub fn run(&mut self, name: &str, arg: &Value) -> bool {
        if self.destroyed {
            return false;
        }
        run_command(self, name, arg)
    }

    /// Emulates `view.state.tr.insertText(text, from, to)` (typing fallback
    /// when no input rule handled the character).
    pub fn insert_text_raw(&mut self, from: usize, to: usize, text: &str) -> bool {
        if self.destroyed {
            return false;
        }
        let sel = self.state.selection;
        if from == to && text.is_empty() {
            return true;
        }
        let len = crate::model::utf16_len(text);

        // Hot typing path: join the current undo group without snapshotting or
        // cloning the whole document; mutate the owned tree in place and only
        // refresh the open group's top-level window.
        let can_join = self.history.group_open
            && self
                .history
                .last_after
                .as_ref()
                .map(|s| s.eq(&sel))
                .unwrap_or(false)
            && self.tick.saturating_sub(self.history.last_tick) <= 400;

        let fast_window = if can_join {
            self.history.undo_stack.back().and_then(|entry| {
                let start = entry.new_range.start;
                let win_len = entry.new_range.len();
                let pos_start = entry.window_pos_start;
                let pos_end =
                    pos_start + entry.new_nodes.iter().map(|n| n.node_size()).sum::<usize>();
                let in_place = self.state.doc.content.len() >= start + win_len
                    && entry
                        .new_nodes
                        .iter()
                        .enumerate()
                        .all(|(i, node)| self.state.doc.content[start + i].ptr_eq(node));
                if in_place && from >= pos_start && to <= pos_end {
                    Some((start, win_len, pos_start, pos_end))
                } else {
                    None
                }
            })
        } else {
            None
        };

        // A single-block window whose edit lies strictly inside that block's
        // content can be mutated directly: no top-level scan, no root splice.
        let single_block = fast_window.and_then(|(start, win_len, pos_start, pos_end)| {
            if win_len != 1 || from > to || from < pos_start + 1 || to > pos_end.saturating_sub(1) {
                return None;
            }
            let block = &self.state.doc.content[start];
            let content_size = block.content_size();
            let local_from = from - (pos_start + 1);
            let local_to = to - (pos_start + 1);
            if local_from <= local_to && local_to <= content_size {
                Some((start, local_from, local_to, pos_start))
            } else {
                None
            }
        });

        let (from, to) = if single_block.is_some() {
            (from, to)
        } else {
            let doc_size = self.state.doc.content_size();
            let from = from.min(doc_size);
            let to = to.min(doc_size).max(from);
            if from == to && text.is_empty() {
                return true;
            }
            (from, to)
        };

        let marks = self.state.stored_marks.clone().unwrap_or_else(|| {
            if let Some((win_start, local_from, _, _)) = single_block {
                let block = &self.state.doc.content[win_start];
                resolve(block, local_from).marks()
            } else {
                resolve(&self.state.doc, from).marks()
            }
        });

        let old_total_blocks = self.state.doc.content.len();
        let old_content = if fast_window.is_none() {
            Some(self.state.doc.content.clone())
        } else {
            None
        };

        if let Some((win_start, local_from, local_to, _)) = single_block {
            let block = &mut self.state.doc.content[win_start];
            delete_range(block, local_from, local_to);
            if !text.is_empty() {
                insert_inline_at(block, local_from, &[Node::text(text, marks)]);
            }
        } else {
            delete_range(&mut self.state.doc, from, to);
            if !text.is_empty() {
                insert_inline_at(&mut self.state.doc, from, &[Node::text(text, marks)]);
            }
        }
        let fast_new_selection = if let Some((win_start, _, _, pos_start)) = single_block {
            let block = &self.state.doc.content[win_start];
            let mut mapped = None;
            if block.is_textblock()
                && ((sel.empty() && sel.from() == from) || (sel.from() == from && sel.to() == to))
            {
                let content_start = pos_start + 1;
                let content_end = pos_start + block.node_size() - 1;
                let pos = from + len;
                if pos >= content_start && pos <= content_end {
                    mapped = Some(Selection::cursor(pos));
                }
            }
            mapped
        } else {
            None
        };
        let new_selection = fast_new_selection.unwrap_or_else(|| {
            if (sel.empty() && sel.from() == from) || (sel.from() == from && sel.to() == to) {
                let pos = (from + len).min(self.state.doc.content_size());
                Selection::cursor(selection_near(&self.state.doc, pos, -1))
            } else {
                let map = |p: usize| -> usize {
                    if p < from {
                        p
                    } else if p > to {
                        p + len - (to - from)
                    } else {
                        from + len
                    }
                };
                let max = self.state.doc.content_size();
                let a = map(sel.anchor).min(max);
                let h = map(sel.head).min(max);
                let ra = resolve(&self.state.doc, a);
                let rh = resolve(&self.state.doc, h);
                if ra.parent().is_textblock() && rh.parent().is_textblock() {
                    Selection::new(a, h)
                } else {
                    let near = selection_near(&self.state.doc, a, 1);
                    Selection::cursor(near)
                }
            }
        });

        let mut bytes_update: Option<(usize, usize)> = None;
        let mut doc_change: Option<DocChange> = None;
        if let Some((win_start, old_win_len, _, _)) = fast_window {
            let total_now = self.state.doc.content.len();
            let delta = total_now as isize - old_total_blocks as isize;
            let win_start = win_start.min(total_now);
            let new_win_len =
                ((old_win_len as isize + delta).max(0) as usize).min(total_now - win_start);
            let new_nodes = self.state.doc.content[win_start..win_start + new_win_len].to_vec();
            let (old_bytes, new_bytes) = {
                let entry = self.history.undo_stack.back_mut().unwrap();
                let old_bytes = entry.bytes;
                entry.new_range = win_start..win_start + new_win_len;
                entry.new_nodes = new_nodes;
                entry.after_selection = new_selection;
                entry.after_stored_marks = None;
                let new_bytes = estimate_entry_bytes(entry);
                entry.bytes = new_bytes;
                (old_bytes, new_bytes)
            };
            bytes_update = Some((old_bytes, new_bytes));
            doc_change = Some(DocChange {
                old_range: win_start..win_start + old_win_len,
                new_range: win_start..win_start + new_win_len,
            });
        } else if let Some(old_content) = old_content {
            if let Some(q) = diff_top_level_slices(&old_content, &self.state.doc.content) {
                doc_change = Some(DocChange {
                    old_range: q.old_range.clone(),
                    new_range: q.new_range.clone(),
                });
                let joins = can_join && !self.history.undo_stack.is_empty();
                if joins {
                    let (old_bytes, new_bytes) = {
                        let entry = self.history.undo_stack.back_mut().unwrap();
                        let old_bytes = entry.bytes;
                        compose_entry(entry, &old_content, &self.state.doc.content, &q);
                        entry.after_selection = new_selection;
                        entry.after_stored_marks = None;
                        let new_bytes = estimate_entry_bytes(entry);
                        entry.bytes = new_bytes;
                        (old_bytes, new_bytes)
                    };
                    bytes_update = Some((old_bytes, new_bytes));
                } else {
                    let start = q.new_range.start;
                    let window_pos_start: usize =
                        old_content[..start].iter().map(|n| n.node_size()).sum();
                    let mut entry = HistoryEntry {
                        old_range: q.old_range,
                        new_range: q.new_range,
                        old_nodes: q.old_nodes,
                        new_nodes: q.new_nodes,
                        before_selection: sel,
                        before_stored_marks: self.state.stored_marks.clone(),
                        after_selection: new_selection,
                        after_stored_marks: None,
                        window_pos_start,
                        bytes: 0,
                    };
                    entry.bytes = estimate_entry_bytes(&entry);
                    self.history.push_undo(entry);
                }
            }
        }

        self.history.clear_redo();
        if let Some((old_bytes, new_bytes)) = bytes_update {
            self.history.undo_bytes = self.history.undo_bytes.saturating_sub(old_bytes) + new_bytes;
            self.history.trim_undo();
        }
        self.history.group_open = true;
        self.tick += 1;
        self.history.last_tick = self.tick;
        self.history.last_after = Some(new_selection);
        self.last_doc_change = doc_change;
        self.state.selection = new_selection;
        self.state.stored_marks = None;
        if self.has_removed {
            self.has_removed = node_has_removed_mark(&self.state.doc);
        }
        self.mark_doc_changed();
        self.emit_edit();
        self.emit_select();
        true
    }

    /// Mirrors pasting via `clipboardTextParser`: parse Markdown, sanitize,
    /// and insert the resulting slice at the selection.
    pub fn paste_text(&mut self, text: &str) -> bool {
        let doc = self.state.doc.clone();
        let sel = self.state.selection;
        let r = resolve(&doc, sel.from());
        if r.parent().kind == crate::model::NodeKind::CodeBlock {
            return false;
        }
        let parsed = markdown_to_doc(text);
        let clean = crate::sanitize::sanitize_doc(&parsed);
        let from = sel.from();
        let to = sel.to();
        // A plain replaceSelection transaction is rejected by the ghost
        // guard when it would alter removed text.
        if self.has_removed && !protected_ranges(&doc).is_empty() {
            let touches = crate::tree::range_has_protection(&doc, from, to)
                || crate::tree::position_is_protected(&doc, from);
            if touches {
                return true;
            }
        }
        let blocks = clean.content.clone();
        if blocks.len() == 1 && blocks[0].kind == crate::model::NodeKind::Paragraph {
            let inline = blocks[0].content.clone();
            let size: usize = inline.iter().map(|n| n.node_size()).sum();
            let mut new_doc = doc;
            splice_range(&mut new_doc, from, to, &crate::tree::Frag::Inline(inline));
            let target = (from + size).min(new_doc.content_size());
            let near = selection_near(&new_doc, target, -1);
            self.commit_doc(new_doc, Selection::cursor(near), None, true, true);
            true
        } else {
            let total_size: usize = blocks.iter().map(|n| n.node_size()).sum();
            let mut new_doc = doc;
            crate::tree::splice_range(&mut new_doc, from, to, &crate::tree::Frag::Blocks(blocks));
            if new_doc.last_child().map(|n| n.kind) != Some(crate::model::NodeKind::Paragraph)
                && new_doc
                    .content
                    .last()
                    .map(|n| n.kind.is_list())
                    .unwrap_or(false)
            {
                // keep schema valid; nothing extra in most cases
            }
            let target = (from + total_size).min(new_doc.content_size());
            let near = selection_near(&new_doc, target, -1);
            self.commit_doc(new_doc, Selection::cursor(near), None, true, true);
            true
        }
    }

    pub fn handle_text_input(&mut self, from: usize, to: usize, text: &str) -> bool {
        crate::input::handle_text_input(self, from, to, text)
    }

    pub fn handle_key_down(&mut self, key: &str, modifiers: crate::input::Modifiers) -> bool {
        crate::input::handle_key_down(self, key, modifiers)
    }

    /// Synchronous plain-text paste (bypasses markdown parsing).
    pub fn insert_plain_text(&mut self, text: &str) -> bool {
        let marks = self
            .state
            .stored_marks
            .clone()
            .unwrap_or_else(|| resolve(&self.state.doc, self.state.selection.from()).marks());
        let marks: Vec<Mark> = marks
            .into_iter()
            .filter(|m| {
                !matches!(
                    m.kind(),
                    crate::model::MarkKind::Removed | crate::model::MarkKind::Comment
                )
            })
            .collect();
        let node = Node::text(text, marks);
        self.replace_editable(
            self.state.selection.from(),
            self.state.selection.to(),
            vec![node],
            true,
        )
    }

    /// Mirrors copying a selection: updates the clipboard text and returns the
    /// text (or None for an empty selection).
    pub fn copy_selection_text(&mut self) -> Option<String> {
        let info = self.selection_info();
        if info.empty {
            return None;
        }
        let text = if info.red_only {
            equation_text(&self.state.doc, info.from, info.to)
        } else {
            red_free_slice_text(&self.state.doc, info.from, info.to)
        };
        self.write_clipboard(&text);
        Some(text)
    }

    /// Cut: removes the selected editable gaps and writes red-free text to the
    /// clipboard. Returns false when the selection has no removed text (the
    /// host's native cut path then applies).
    pub fn cut_selection_text(&mut self) -> Option<String> {
        let info = self.selection_info();
        if !info.has_removed {
            return None;
        }
        let text = red_free_slice_text(&self.state.doc, info.from, info.to);
        self.write_clipboard(&text);
        self.delete_range_editable(info.from, info.to);
        Some(text)
    }

    /// Locations of removed-marked ranges over the whole document, for the UI.
    pub fn removed_ranges(&self) -> Vec<(usize, usize)> {
        protected_ranges(&self.state.doc)
            .into_iter()
            .map(|r| (r.from, r.to))
            .collect()
    }

    /// Return whether the current selection touches removed text.
    pub fn selection_touches_removed(&self) -> bool {
        let info = self.selection_info();
        info.has_removed
    }

    /// For test harnesses: set selection directly like `TextSelection.create`.
    pub fn set_selection(&mut self, from: usize, to: usize) {
        let sel = Selection::create(&self.state.doc, from, to);
        self.commit_selection(sel, None);
    }
}

pub fn equation_text(doc: &Node, from: usize, to: usize) -> String {
    let leaf = |node: &Node| -> String {
        if node.kind == crate::model::NodeKind::Equation {
            format!("${}$", node.latex)
        } else {
            String::new()
        }
    };
    crate::pos::text_between(doc, from, to, Some("\n"), Some(&leaf))
}

/// Text of the sanitized slice: removed text dropped, comments ignored,
/// equations as `$latex$`.
pub fn red_free_slice_text(doc: &Node, from: usize, to: usize) -> String {
    use crate::pos::nodes_between;
    let mut text = String::new();
    let mut first = true;
    nodes_between(doc, from, to, &mut |node, pos| {
        if node.is_marked_removed() {
            return false;
        }
        let node_text: String = if node.is_text() {
            let len = crate::model::utf16_len(&node.text);
            let start = from.saturating_sub(pos);
            let end = to.saturating_sub(pos).min(len);
            if start >= end {
                String::new()
            } else {
                crate::model::utf16_slice(&node.text, start, end).to_string()
            }
        } else if !node.is_leaf() {
            String::new()
        } else if node.kind == crate::model::NodeKind::Equation {
            format!("${}$", node.latex)
        } else {
            String::new()
        };
        if node.is_block() && ((node.is_leaf() && !node_text.is_empty()) || node.is_textblock()) {
            if first {
                first = false;
            } else {
                text.push('\n');
            }
        }
        text.push_str(&node_text);
        true
    });
    text
}
