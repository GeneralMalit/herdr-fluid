//! GPUI editor surface: block rendering, text layout, IME input, selection,
//! caret, keyboard commands and the docked toolbars/menus.

use std::cell::RefCell;
use std::collections::HashMap;
use std::ops::Range;
use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use gpui::prelude::*;
use gpui::{
    div, fill, list, point, px, relative, rgb, size, AnyElement, App, BorderStyle, Bounds,
    ClipboardItem, Context, Corners, DispatchPhase, Div, Edges, Element, ElementId, ElementInputHandler, Entity,
    EntityInputHandler, FocusHandle, Focusable, FontStyle, FontWeight, GlobalElementId,
    InspectorElementId, LayoutId, LineCap, LineJoin, ListAlignment, ListOffset, ListState, MouseButton, MouseDownEvent, MouseUpEvent,
    MouseMoveEvent, PaintQuad, PathBuilder, PathStyle, Pixels, Point, Render, SharedString, StrokeOptions, StrikethroughStyle,
    Style, StyleRefinement, StyledText, TextLayout, TextRun, TextStyle, UTF16Selection,
    UnderlineStyle, Window,
};
use notion_md_core::model::{Mark, MarkKind, Node, NodeKind, RowKind};
use notion_md_core::pos::{before_of_path, resolve};
use notion_md_core::slash::{self, SlashItem};
use notion_md_core::{html_from_doc, markdown_from_doc, Editor, Payload, Row, Snapshot};
use serde_json::{json, Value};
use unicode_segmentation::UnicodeSegmentation;

use crate::layout;
use crate::model::{
    build_render_model, build_render_model_from, byte_to_utf16, mark_page_title,
    utf16_to_byte_local, RenderEntry, RenderModel, TextBlockModel,
};
use crate::theme::{Theme, ThemeMode};
use crate::{
    BackTab, Backspace, BulletListBlock, CodeBlock, CopyText, CutText, Delete, DeleteWordBackward,
    DeleteWordForward, DuplicateBlock, End, Enter, Escape, HardBreak, Heading1, Heading2, Heading3, Home,
    MoveBlockDown, MoveBlockUp, MoveDocumentEnd, MoveDocumentStart, MoveDown, MoveLeft, MoveRight,
    MoveUp, MoveWordLeft,
    MoveWordRight, OpenComment, OpenLink, OrderedListBlock, ParagraphBlock, PasteText, Redo, Save,
    SelectAll, SelectDocumentEnd, SelectDocumentStart, SelectDown, SelectEnd, SelectHome,
    SelectLeft, SelectRight, SelectUp,
    SelectWordLeft, SelectWordRight, Tab, TodoBlock, ToggleBold, ToggleCode, ToggleItalic,
    ToggleStrike, ToggleUnderline, Undo,
};

pub const KEY_CONTEXT: &str = "NotionMdEditor";
const BASE_FONT_SIZE: f32 = 14.0;
const BG_ALPHA: f32 = 1.0;

static INSTANCE_COUNTER: AtomicUsize = AtomicUsize::new(1);
static COMMENT_COUNTER: AtomicUsize = AtomicUsize::new(1);

#[derive(Clone)]
pub struct EditorOptions {
    pub markdown: String,
    pub rows: Option<Vec<Row>>,
    pub editable: bool,
    pub theme: ThemeMode,
    pub toolbar: bool,
    pub slash: bool,
    pub tables: bool,
    pub review: bool,
    /// When set, the document is a Notion page: the first block is the page
    /// title (stored as Heading 1 in core, painted as the title block). The
    /// title string is used to seed that first block.
    pub title: Option<String>,
    /// Put the initial caret in the page title instead of the first body block.
    pub focus_title: bool,
}

impl Default for EditorOptions {
    fn default() -> Self {
        EditorOptions {
            markdown: String::new(),
            rows: None,
            editable: true,
            theme: ThemeMode::Light,
            toolbar: true,
            slash: true,
            tables: true,
            review: false,
            title: None,
            focus_title: false,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum PopupKind {
    Link,
    Color,
    Highlight,
    Equation,
    Comment,
    Help,
}

struct PopupState {
    kind: PopupKind,
    value: String,
    comment_id: Option<String>,
}

struct Geometry {
    /// Only blocks painted in the current body frame (visible plus list
    /// overdraw) have geometry, keyed by flattened block index.
    blocks: HashMap<usize, BlockGeometry>,
    root_bounds: Option<Bounds<Pixels>>,
    /// Bounds of the scrollable content area (overlay coordinate space).
    content_bounds: Option<Bounds<Pixels>>,
}

impl Default for Geometry {
    fn default() -> Self {
        Geometry {
            blocks: HashMap::new(),
            root_bounds: None,
            content_bounds: None,
        }
    }
}

struct BlockGeometry {
    layout: TextLayout,
    bounds: Bounds<Pixels>,
}

struct RunCacheEntry {
    base: TextStyle,
    dark: bool,
    runs: Vec<TextRun>,
}

/// Cached `TextRun` vectors per flattened block. Keys are validated against the
/// document revision, theme (`dark`) and inherited `TextStyle`; any change
/// re-computes only the requested block. Full shaping (`TextLayout`) stays with
/// GPUI's own element-state reuse because retaining layouts outside the frame
/// is not supported by the public 0.3 API.
#[derive(Default)]
struct RunCache {
    doc_rev: u64,
    entries: Vec<Option<RunCacheEntry>>,
}

impl RunCache {
    fn reset(&mut self, doc_rev: u64) {
        self.doc_rev = doc_rev;
        self.entries.clear();
    }

    fn runs_for(
        &mut self,
        doc_rev: u64,
        index: usize,
        block: &TextBlockModel,
        theme: &Theme,
        base: &TextStyle,
    ) -> Vec<TextRun> {
        if self.doc_rev != doc_rev {
            self.doc_rev = doc_rev;
            self.entries.clear();
        }
        if self.entries.len() <= index {
            self.entries.resize_with(index + 1, || None);
        }
        if let Some(entry) = self.entries.get(index).and_then(|e| e.as_ref()) {
            if entry.dark == theme.dark && entry.base == *base {
                return entry.runs.clone();
            }
        }
        let runs = build_runs(block, theme, base);
        self.entries[index] = Some(RunCacheEntry {
            base: base.clone(),
            dark: theme.dark,
            runs: runs.clone(),
        });
        runs
    }
}

const TEXT_COLORS: [(&str, &str); 8] = [
    ("", "Default text colour"),
    ("#1F1E1B", "Ink"),
    ("#0D6E64", "Teal"),
    ("#2563EB", "Blue"),
    ("#7C3AED", "Violet"),
    ("#B42318", "Red"),
    ("#B45309", "Amber"),
    ("#64748B", "Slate"),
];

const HIGHLIGHT_COLORS: [(&str, &str); 6] = [
    ("", "No highlight"),
    ("#FEF3C7", "Yellow highlight"),
    ("#DCFCE7", "Green highlight"),
    ("#DBEAFE", "Blue highlight"),
    ("#FCE7F3", "Pink highlight"),
    ("#E2E8F0", "Grey highlight"),
];

/// What a host hears from an [`EditorView`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EditorEvent {
    /// The document changed by an edit or a command. Loading a document with
    /// `set_markdown` or `set_rows` does not emit this.
    Changed,
}

pub struct EditorView {
    pub editor: Editor,
    editable: bool,
    theme_mode: ThemeMode,
    toolbar_enabled: bool,
    slash_enabled: bool,
    tables_enabled: bool,
    review_enabled: bool,
    focus_handle: FocusHandle,
    geometry: Rc<RefCell<Geometry>>,
    goal_x: Option<Pixels>,
    popup: Option<PopupState>,
    block_menu_open: bool,
    /// Flattened block index selected through its gutter grip.
    block_selected: Option<usize>,
    /// Whether the selected-block action menu is shown.
    block_actions_open: bool,
    slash_open: bool,
    slash_active: usize,
    slash_suppressed_at: Option<usize>,
    slash_items: Vec<&'static SlashItem>,
    review_active: Option<usize>,
    status: Option<(String, Instant)>,
    save_cb: Option<Box<dyn Fn(&Payload)>>,
    /// Cached document body rendered as a child entity. Selection/caret changes
    /// only re-render `EditorView` (toolbar + overlay); this entity re-renders
    /// only when the document model, theme, review state or viewport changes.
    body: Entity<DocBody>,
    list_state: ListState,
    scratch_rects: Rc<RefCell<Vec<Bounds<Pixels>>>>,
    scratch_rows: Rc<RefCell<Vec<layout::Row>>>,
    /// Toggles a harmless inherited text-colour value used only as part of the
    /// cached body view's cache key. GPUI's cached `Entity` view reuses its
    /// prepaint unless the entity is dirty before the draw, while doc/theme
    /// state can also change during the parent's render pass; changing the
    /// cache-key text style forces the body to re-prepaint in the same frame.
    body_key_flip: bool,
    render_cache: RefCell<Option<(u64, Rc<RenderModel>)>>,
    /// Built lazily for IME and cross-block navigation; cleared when the
    /// document revision changes so stale models are not retained.
    virtual_cache: RefCell<Option<(u64, Rc<VirtualDoc>)>>,
    markdown_cache: RefCell<Option<(u64, String)>>,
    html_cache: RefCell<Option<(u64, String)>>,
    /// The document revision the last `Changed` event reported.
    emitted_rev: u64,
    /// Turns edits into `Changed` events; dropping it stops them.
    _doc_observer: gpui::Subscription,
    /// The host's palette. `None` draws with the light/dark mode.
    palette: Option<Theme>,
    /// Whether the first block is the Notion page title.
    page_title: bool,
    /// Caret blink phase and the last time it was reset by input/navigation.
    caret_blink_on: bool,
    caret_activity: Instant,
    /// Per-pane content scale (0.5..=3.0). Scales every block's type and spacing.
    zoom: f32,
    /// Block gutter controls (Notion-style + / drag handle).
    hover_chunk: Option<usize>,
    hover_part: Option<HandlePart>,
    block_drag: Option<BlockDrag>,
    /// At most one deferred caret-reveal check is queued per frame.
    pending_caret_reveal: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum HandlePart {
    Plus,
    Grip,
}

#[derive(Clone, Copy)]
struct BlockDrop {
    pos: usize,
    after: bool,
    left: f32,
    top: f32,
    bottom: f32,
}

struct BlockDrag {
    /// Start position of the movable sibling (list item / block).
    chunk: usize,
    /// Flattened block index under the clicked handle (for click-to-menu).
    block: usize,
    start: Point<Pixels>,
    pointer: Point<Pixels>,
    active: bool,
    target: Option<BlockDrop>,
    source_left: f32,
    source_top: f32,
    source_bottom: f32,
}

#[derive(Clone, Copy)]
struct ChunkAnchor {
    chunk: usize,
    block: usize,
    left: f32,
    top: f32,
    bottom: f32,
    line_height: f32,
}

/// Every visible rendered text block with a movable sibling unit. List items
/// get their own anchor; a page title or table cell has none.
fn chunk_anchors(model: &RenderModel, geometry: &Geometry) -> Vec<ChunkAnchor> {
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    for entry in &model.entries {
        let RenderEntry::Block { index, .. } = entry else {
            continue;
        };
        let block = &model.blocks[*index];
        let Some(unit) = block.move_pos else {
            continue;
        };
        let Some(bg) = geometry.blocks.get(index) else {
            continue;
        };
        if !seen.insert(unit) {
            continue;
        }
        let bounds = bg.bounds;
        out.push(ChunkAnchor {
            chunk: unit,
            block: *index,
            left: bounds.origin.x.as_f32(),
            top: bounds.origin.y.as_f32(),
            bottom: (bounds.origin.y + bounds.size.height).as_f32(),
            line_height: bg.layout.line_height().as_f32(),
        });
    }
    out.sort_by(|a, b| a.top.total_cmp(&b.top));
    out
}

fn unit_parent(doc: &notion_md_core::Node, pos: usize) -> Option<Vec<usize>> {
    let r = resolve(doc, pos);
    let parent = r.path_to_node(r.depth());
    let index = r.index(r.depth());
    let mut path = parent.clone();
    path.push(index);
    (before_of_path(doc, &path) == Some(pos)).then_some(parent)
}

/// First visible geometry for a top-level chunk (for top-level drop targets).
fn chunk_visual_bounds(
    model: &RenderModel,
    geometry: &Geometry,
    chunk: usize,
) -> Option<(f32, f32, f32)> {
    let ch = model.chunks.get(chunk)?;
    for entry in model.entries.get(ch.entry_start..ch.entry_end).unwrap_or(&[]) {
        let block_index = match entry {
            RenderEntry::Block { index, .. } => Some(*index),
            RenderEntry::TableRow { cells, .. } => cells
                .iter()
                .find(|index| geometry.blocks.contains_key(index))
                .copied(),
            RenderEntry::Hr { .. } => None,
        };
        if let Some(index) = block_index {
            if let Some(bg) = geometry.blocks.get(&index) {
                return Some((
                    bg.bounds.origin.x.as_f32(),
                    bg.bounds.origin.y.as_f32(),
                    (bg.bounds.origin.y + bg.bounds.size.height).as_f32(),
                ));
            }
        }
    }
    None
}

/// Gutter button boxes: plus left, six-dot grip next to the block. The gutter
/// lives in the content's coordinate space, so its offsets and targets scale
/// with the editor zoom just like the body padding and glyphs.
fn handle_boxes(anchor: &ChunkAnchor, zoom: f32) -> (Bounds<Pixels>, Bounds<Pixels>) {
    let z = zoom.clamp(0.5, 3.0);
    let center = anchor.top + anchor.line_height * 0.5;
    let button = 24. * z;
    let half = button * 0.5;
    let plus = Bounds::new(
        point(px(anchor.left - 56. * z), px(center - half)),
        size(px(button), px(button)),
    );
    let grip = Bounds::new(
        point(px(anchor.left - 32. * z), px(center - half)),
        size(px(button), px(button)),
    );
    (plus, grip)
}

fn point_in(bounds: Bounds<Pixels>, pos: Point<Pixels>) -> bool {
    let x = pos.x.as_f32();
    let y = pos.y.as_f32();
    let left = bounds.origin.x.as_f32();
    let top = bounds.origin.y.as_f32();
    x >= left
        && x <= left + bounds.size.width.as_f32()
        && y >= top
        && y <= top + bounds.size.height.as_f32()
}

fn gutter_hit(
    model: &RenderModel,
    geometry: &Geometry,
    pos: Point<Pixels>,
    zoom: f32,
) -> Option<(usize, ChunkAnchor, Option<HandlePart>)> {
    let z = zoom.clamp(0.5, 3.0);
    let anchors = chunk_anchors(model, geometry);
    for anchor in anchors.iter().rev() {
        let (plus, grip) = handle_boxes(anchor, z);
        if point_in(plus, pos) {
            return Some((anchor.chunk, *anchor, Some(HandlePart::Plus)));
        }
        if point_in(grip, pos) {
            return Some((anchor.chunk, *anchor, Some(HandlePart::Grip)));
        }
    }
    let y = pos.y.as_f32();
    let x = pos.x.as_f32();
    anchors
        .iter()
        .rev()
        .find(|a| {
            y >= a.top - 2. * z
                && y <= a.bottom + 8. * z
                && x >= a.left - 60. * z
                && x <= a.left + 900. * z
        })
        .map(|a| (a.chunk, *a, None))
}

/// Nearest insertion boundary among siblings of the dragged block.
fn drop_target_at(
    model: &RenderModel,
    geometry: &Geometry,
    doc: &notion_md_core::Node,
    y: f32,
    source: usize,
) -> Option<BlockDrop> {
    let parent = unit_parent(doc, source)?;
    let mut best: Option<(f32, BlockDrop)> = None;
    if parent.is_empty() {
        // Top-level source: target top-level document children, including
        // whole lists/quotes/tables as chunks.
        for (chunk, ch) in model.chunks.iter().enumerate() {
            if ch.doc_start == source {
                continue;
            }
            let Some((left, top, bottom)) = chunk_visual_bounds(model, geometry, chunk) else {
                continue;
            };
            let mid = (top + bottom) * 0.5;
            let after = y > mid;
            let boundary = if after { bottom + 4. } else { top - 4. };
            let dist = (y - boundary).abs();
            if best.is_none_or(|(d, _)| dist < d) {
                best = Some((
                    dist,
                    BlockDrop {
                        pos: ch.doc_start,
                        after,
                        left,
                        top,
                        bottom,
                    },
                ));
            }
        }
    } else {
        for anchor in chunk_anchors(model, geometry) {
            if anchor.chunk == source || unit_parent(doc, anchor.chunk) != Some(parent.clone()) {
                continue;
            }
            let mid = (anchor.top + anchor.bottom) * 0.5;
            let after = y > mid;
            let boundary = if after { anchor.bottom + 4. } else { anchor.top - 4. };
            let dist = (y - boundary).abs();
            if best.is_none_or(|(d, _)| dist < d) {
                best = Some((
                    dist,
                    BlockDrop {
                        pos: anchor.chunk,
                        after,
                        left: anchor.left,
                        top: anchor.top,
                        bottom: anchor.bottom,
                    },
                ));
            }
        }
    }
    best.map(|(_, target)| target)
}

struct VirtualDoc {
    model: Rc<RenderModel>,
    text: String,
    /// UTF-16 start offset and length for each block's editable display.
    spans: Vec<(usize, usize)>,
}

/// Virtualized document body: a `ListState`-backed `list` whose items are the
/// model entries (blocks, rules, table rows). Selection and caret are painted
/// by `EditorView`'s overlay using geometry recorded here, so selection movement
/// never rebuilds this entity.
struct DocBody {
    model: Rc<RenderModel>,
    doc_rev: u64,
    theme: Theme,
    zoom: f32,
    review_enabled: bool,
    review_active: Option<usize>,
    geometry: Rc<RefCell<Geometry>>,
    run_cache: Rc<RefCell<RunCache>>,
    list_state: ListState,
    instance_id: usize,
}

impl DocBody {
    fn sync(
        &mut self,
        model: &Rc<RenderModel>,
        doc_rev: u64,
        theme: Theme,
        zoom: f32,
        review_enabled: bool,
        review_active: Option<usize>,
    ) -> bool {
        let mut changed = false;
        if self.doc_rev != doc_rev || !Rc::ptr_eq(&self.model, model) {
            self.doc_rev = doc_rev;
            self.model = model.clone();
            self.run_cache.borrow_mut().reset(doc_rev);
            changed = true;
        }
        if self.theme != theme {
            self.theme = theme;
            // Theme affects run colors/fonts but not list item heights.
            self.run_cache.borrow_mut().entries.clear();
            changed = true;
        }
        if (self.zoom - zoom).abs() > f32::EPSILON {
            self.zoom = zoom;
            self.run_cache.borrow_mut().entries.clear();
            changed = true;
        }
        if self.review_enabled != review_enabled {
            self.review_enabled = review_enabled;
            changed = true;
        }
        if self.review_active != review_active {
            self.review_active = review_active;
            changed = true;
        }
        changed
    }
}

impl Render for DocBody {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        // Stale geometry from the previous frame (including offscreen blocks
        // that are no longer painted) must not be used by hit-testing/overlay.
        self.geometry.borrow_mut().blocks.clear();

        let model = self.model.clone();
        let theme = self.theme;
        let geometry = self.geometry.clone();
        let run_cache = self.run_cache.clone();
        let doc_rev = self.doc_rev;
        let instance_id = self.instance_id;
        let zoom = self.zoom;
        let active_changed = if self.review_enabled {
            self.review_active
                .and_then(|ix| model.changed_block_entries().get(ix).copied())
        } else {
            None
        };
        let list_state = self.list_state.clone();

        let render_item = move |ix: usize, _window: &mut Window, _cx: &mut App| -> AnyElement {
            match model.entries.get(ix) {
                Some(entry) => render_entry_element(
                    entry,
                    model.as_ref(),
                    theme,
                    &geometry,
                    &run_cache,
                    instance_id,
                    doc_rev,
                    zoom,
                    active_changed,
                ),
                None => div().into_any(),
            }
        };

        div().flex().flex_col().size_full().child(
            list(list_state, render_item)
                .flex_1()
                .min_h(px(0.))
                .w_full()
                .pl(px(64. * zoom))
                .pr(px(24. * zoom))
                .pt(px(14. * zoom))
                .pb(px(60. * zoom)),
        )
    }
}

impl EditorView {
    pub fn new(options: EditorOptions, cx: &mut Context<Self>) -> Self {
        let mut editor = Editor::new();
        let id = INSTANCE_COUNTER.fetch_add(1, Ordering::Relaxed);
        if let Some(rows) = options.rows.clone() {
            if !rows.is_empty() {
                editor.load(Snapshot {
                    id: Some(1),
                    markdown: None,
                    rows: Some(rows),
                    state: None,
                    dark: Some(options.theme == ThemeMode::Dark),
                    editable: Some(options.editable),
                });
            } else {
                editor.load(Snapshot {
                    id: Some(1),
                    markdown: Some(options.markdown.clone()),
                    rows: None,
                    state: None,
                    dark: Some(options.theme == ThemeMode::Dark),
                    editable: Some(options.editable),
                });
            }
        } else {
            editor.load(Snapshot {
                id: Some(1),
                markdown: Some(options.markdown.clone()),
                rows: None,
                state: None,
                dark: Some(options.theme == ThemeMode::Dark),
                editable: Some(options.editable),
            });
        }
        let page_title = options.title.is_some();
        if let Some(title) = options.title.as_deref() {
            editor.prepend_page_title(title);
            if !options.focus_title {
                // Existing pages open in the body: put the caret at the start of
                // the first block after the page title.
                let title_size = editor
                    .state
                    .doc
                    .content
                    .first()
                    .map(|node| node.node_size())
                    .unwrap_or(0);
                let body_start = (title_size + 1).min(editor.state.doc.content_size());
                editor.set_selection(body_start, body_start);
            }
        }
        let geometry = Rc::new(RefCell::new(Geometry::default()));
        let run_cache = Rc::new(RefCell::new(RunCache::default()));
        let mut initial_model = build_render_model(&editor.state.doc);
        if page_title {
            mark_page_title(&mut initial_model);
        }
        let initial_model = Rc::new(initial_model);
        let initial_rev = editor.doc_revision();
        run_cache.borrow_mut().reset(initial_rev);
        let list_state = ListState::new(initial_model.entries.len(), ListAlignment::Top, px(200.));
        let initial_theme = match options.theme {
            ThemeMode::Dark => Theme::dark(),
            _ => Theme::light(),
        };
        let review_enabled = options.review;
        let body = cx.new(|_| DocBody {
            model: initial_model.clone(),
            doc_rev: initial_rev,
            theme: initial_theme,
            zoom: 1.0,
            review_enabled,
            review_active: None,
            geometry: geometry.clone(),
            run_cache: run_cache.clone(),
            list_state: list_state.clone(),
            instance_id: id,
        });
        // The list is its own scroll container; when it scrolls, remeasure and
        // repaint the selection/caret overlay too so geometry stays in sync.
        let weak_editor = cx.weak_entity();
        let weak_body = body.downgrade();
        list_state.set_scroll_handler(move |_event, _window, cx| {
            if let Some(editor) = weak_editor.upgrade() {
                let _ = editor.update(cx, |_view, cx| cx.notify());
            }
            if let Some(body) = weak_body.upgrade() {
                let _ = body.update(cx, |_body, cx| cx.notify());
            }
        });
        // Each edit notifies the view; the observer turns a new document
        // revision into one `Changed` event.
        let doc_observer = cx.observe_self(|this, cx| {
            let revision = this.editor.doc_revision();
            if revision != this.emitted_rev {
                this.emitted_rev = revision;
                cx.emit(EditorEvent::Changed);
            }
        });
        let view = EditorView {
            editor,
            editable: options.editable,
            theme_mode: options.theme,
            toolbar_enabled: options.toolbar,
            slash_enabled: options.slash,
            tables_enabled: options.tables,
            review_enabled,
            focus_handle: cx.focus_handle(),
            geometry,
            goal_x: None,
            popup: None,
            block_menu_open: false,
            block_selected: None,
            block_actions_open: false,
            slash_open: false,
            slash_active: 0,
            slash_suppressed_at: None,
            slash_items: Vec::new(),
            review_active: None,
            status: None,
            save_cb: None,
            body,
            list_state,
            scratch_rects: Rc::new(RefCell::new(Vec::new())),
            scratch_rows: Rc::new(RefCell::new(Vec::new())),
            body_key_flip: false,
            render_cache: RefCell::new(Some((initial_rev, initial_model))),
            virtual_cache: RefCell::new(None),
            markdown_cache: RefCell::new(None),
            html_cache: RefCell::new(None),
            emitted_rev: initial_rev,
            _doc_observer: doc_observer,
            palette: None,
            page_title,
            caret_blink_on: true,
            caret_activity: Instant::now(),
            zoom: 1.0,
            hover_chunk: None,
            hover_part: None,
            block_drag: None,
            pending_caret_reveal: false,
        };
        // Blink the caret while idle. Any edit/navigation resets `caret_activity`
        // so the caret stays solid while the user is typing.
        cx.spawn(async move |weak, cx| loop {
            cx.background_executor()
                .timer(Duration::from_millis(500))
                .await;
            let keep = weak
                .update(cx, |view, cx| {
                    if view.caret_activity.elapsed() >= Duration::from_millis(480) {
                        view.caret_blink_on = !view.caret_blink_on;
                        view.caret_activity = Instant::now();
                        cx.notify();
                    }
                })
                .is_ok();
            if !keep {
                break;
            }
        })
        .detach();
        view
    }

    pub fn editor(&self) -> &Editor {
        &self.editor
    }

    pub fn editor_mut(&mut self) -> &mut Editor {
        &mut self.editor
    }

    pub fn focus_handle(&self) -> FocusHandle {
        self.focus_handle.clone()
    }

    /// Latest document mutation as top-level `doc.content` child ranges.
    pub fn last_doc_change(&self) -> Option<notion_md_core::DocChange> {
        self.editor.last_doc_change()
    }

    pub fn markdown_text(&self) -> String {
        let rev = self.editor.doc_revision();
        if let Some((cached_rev, text)) = self.markdown_cache.borrow().as_ref() {
            if *cached_rev == rev {
                return text.clone();
            }
        }
        let text = markdown_from_doc(&self.editor.state.doc);
        *self.markdown_cache.borrow_mut() = Some((rev, text.clone()));
        text
    }

    /// The page title (without the synthetic title block's node wrappers).
    pub fn title_text(&self) -> String {
        if !self.page_title {
            return String::new();
        }
        self.editor
            .state
            .doc
            .content
            .first()
            .map(|node| node.text_content().replace('\n', " "))
            .unwrap_or_default()
    }

    /// The Markdown for the editable body. In page-title mode the synthetic
    /// first block is omitted so hosts keep title metadata separate from the
    /// Markdown file, exactly like the notes index does.
    pub fn body_markdown_text(&self) -> String {
        if !self.page_title {
            return self.markdown_text();
        }
        let mut doc = self.editor.state.doc.clone();
        if !doc.content.is_empty() {
            doc.content.remove(0);
        }
        if doc.content.is_empty() {
            doc.content.push(Node::empty_paragraph());
        }
        markdown_from_doc(&doc)
    }

    fn mark_caret_activity(&mut self) {
        self.caret_blink_on = true;
        self.caret_activity = Instant::now();
    }

    pub fn html_text(&self) -> String {
        let rev = self.editor.doc_revision();
        if let Some((cached_rev, text)) = self.html_cache.borrow().as_ref() {
            if *cached_rev == rev {
                return text.clone();
            }
        }
        let text = html_from_doc(&self.editor.state.doc);
        *self.html_cache.borrow_mut() = Some((rev, text.clone()));
        text
    }

    pub fn payload(&mut self) -> Payload {
        self.editor.payload()
    }

    pub fn get_markdown(&mut self) -> String {
        self.editor.get_markdown()
    }

    pub fn get_html(&mut self) -> String {
        self.editor.get_html()
    }

    pub fn set_markdown(&mut self, markdown: &str) {
        let title = self.page_title.then(|| self.title_text());
        self.editor.set_markdown(markdown, None);
        if let Some(title) = title {
            self.editor.prepend_page_title(&title);
            let title_size = self
                .editor
                .state
                .doc
                .content
                .first()
                .map(|node| node.node_size())
                .unwrap_or(0);
            let body_start = (title_size + 1).min(self.editor.state.doc.content_size());
            self.editor.set_selection(body_start, body_start);
        }
        self.emitted_rev = self.editor.doc_revision();
        self.reset_transient();
        self.geometry.borrow_mut().blocks.clear();
    }

    pub fn set_rows(&mut self, rows: Vec<Row>) {
        self.editor.set_rows(rows);
        self.emitted_rev = self.editor.doc_revision();
        self.reset_transient();
        self.geometry.borrow_mut().blocks.clear();
    }

    pub fn set_editable(&mut self, editable: bool) {
        self.editable = editable;
        self.editor.editable = editable;
        if !editable {
            self.popup = None;
            self.block_menu_open = false;
            self.block_selected = None;
            self.block_actions_open = false;
            self.slash_open = false;
        }
    }

    pub fn set_theme(&mut self, mode: ThemeMode) {
        self.theme_mode = mode;
    }

    /// Draws with the host's palette instead of the light or dark mode; `None`
    /// goes back to the mode. Notifies only when the palette changes.
    pub fn set_palette(&mut self, palette: Option<Theme>, cx: &mut Context<Self>) {
        if self.palette != palette {
            self.palette = palette;
            cx.notify();
        }
    }

    /// The editor's content scale (1.0 = 100%).
    pub fn zoom(&self) -> f32 {
        self.zoom
    }

    /// Sets the editor's content scale, clamped to 50%..300%.
    pub fn set_zoom(&mut self, zoom: f32, cx: &mut Context<Self>) {
        let zoom = if zoom.is_finite() { zoom.clamp(0.5, 3.0) } else { 1.0 };
        if (self.zoom - zoom).abs() <= f32::EPSILON {
            return;
        }
        self.zoom = zoom;
        self.geometry.borrow_mut().blocks.clear();
        self.body_key_flip = !self.body_key_flip;
        self.body.update(cx, |_body, cx| cx.notify());
        cx.notify();
    }

    pub fn palette(&self) -> Option<Theme> {
        self.palette
    }

    /// The theme the next frame is drawn with: the host's palette when one is
    /// set, otherwise the mode resolved against the window appearance.
    fn resolved_theme(&self, window: &Window) -> Theme {
        self.palette
            .unwrap_or_else(|| Theme::from_mode(self.theme_mode, window.appearance()))
    }

    pub fn set_on_save(&mut self, cb: Option<Box<dyn Fn(&Payload)>>) {
        self.save_cb = cb;
    }

    pub fn run(&mut self, command: &str, arg: Value) -> bool {
        let result = self.editor.run(command, &arg);
        self.refresh_slash(false);
        result
    }

    fn reset_transient(&mut self) {
        self.popup = None;
        self.block_menu_open = false;
        self.block_selected = None;
        self.block_actions_open = false;
        self.slash_open = false;
        self.slash_active = 0;
        self.slash_items.clear();
        self.slash_suppressed_at = None;
        self.goal_x = None;
    }

    fn set_status(&mut self, message: impl Into<String>, cx: &mut Context<Self>) {
        let stamp = Instant::now();
        let text = message.into();
        self.status = Some((text, stamp));
        cx.spawn(async move |weak, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(2600))
                .await;
            let _ = weak.update(cx, |view, cx| {
                if view
                    .status
                    .as_ref()
                    .map(|(_, at)| *at == stamp)
                    .unwrap_or(false)
                {
                    view.status = None;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn sync_status_from_core(&mut self, cx: &mut Context<Self>) {
        if let Some(message) = self.editor.last_status.clone() {
            let changed = self
                .status
                .as_ref()
                .map(|(m, _)| m != &message)
                .unwrap_or(true);
            if changed {
                self.set_status(message, cx);
            }
        }
    }

    fn notify_core(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.mark_caret_activity();
        self.block_selected = None;
        self.block_actions_open = false;
        self.sync_status_from_core(cx);
        self.refresh_slash(false);
        self.sync_body_pre_draw(window, cx);
        window.notify_text_input_changed(&self.focus_handle);
        window.notify_text_selection_changed(&self.focus_handle);
        window.invalidate_character_coordinates();
        self.schedule_caret_reveal(window, cx);
        cx.notify();
    }

    /// Queue one post-layout check so typing beyond the viewport follows the
    /// caret like a plain text editor without fighting manual scrolling.
    fn schedule_caret_reveal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.pending_caret_reveal {
            return;
        }
        self.pending_caret_reveal = true;
        let weak = cx.weak_entity();
        window.on_next_frame(move |window, cx| {
            let _ = weak.update(cx, |view, cx| {
                view.pending_caret_reveal = false;
                if view.reveal_caret(window) {
                    cx.notify();
                }
            });
        });
    }

    /// Scroll the list minimally so the caret's row is inside the viewport.
    /// Visible caret positions use the measured glyph rect; offscreen ones fall
    /// back to revealing their list entry.
    fn reveal_caret(&mut self, window: &mut Window) -> bool {
        if !self.focus_handle.is_focused(window) {
            return false;
        }
        let model = self.render_model();
        let sel = self.editor.state.selection;
        let Some(block_idx) = self.block_index_for_core(&model, sel.head) else {
            return false;
        };
        let Some(entry_ix) = entry_index_for_block(&model, block_idx) else {
            return false;
        };
        let viewport = self.list_state.viewport_bounds();
        if viewport.size.height <= px(0.) {
            return false;
        }
        let margin = px((10. * self.zoom).clamp(6., 24.));
        let top_limit = viewport.top() + margin;
        let bottom_limit = viewport.bottom() - margin;
        let Some(caret) = self.caret_rect_for_core(&model, sel.head) else {
            self.list_state.scroll_to_reveal_item(entry_ix);
            return true;
        };
        if caret.bottom() <= bottom_limit && caret.top() >= top_limit {
            return false;
        }
        let delta = if caret.bottom() > bottom_limit {
            caret.bottom() - bottom_limit
        } else {
            caret.top() - top_limit
        };
        let scroll = self.list_state.logical_scroll_top();
        if let Some(top_bounds) = self.list_state.bounds_for_item(scroll.item_ix) {
            let desired = scroll.offset_in_item + delta;
            if desired >= px(0.) && desired < top_bounds.size.height {
                self.list_state.scroll_to(ListOffset {
                    item_ix: scroll.item_ix,
                    offset_in_item: desired,
                });
                return true;
            }
        }
        self.list_state.scroll_to_reveal_item(entry_ix);
        true
    }

    // ---------------------------------------------------------------------
    // Virtual document mapping for IME / text input
    // ---------------------------------------------------------------------

    fn virtual_doc(&self) -> Rc<VirtualDoc> {
        let rev = self.editor.doc_revision();
        if let Some((cached_rev, vdoc)) = self.virtual_cache.borrow().as_ref() {
            if *cached_rev == rev {
                return vdoc.clone();
            }
        }
        let model = self.render_model();
        let mut text = String::new();
        let mut spans = Vec::with_capacity(model.blocks.len());
        let mut utf16_cursor = 0usize;
        for (i, block) in model.blocks.iter().enumerate() {
            if i > 0 {
                text.push('\n');
                utf16_cursor += 1;
            }
            let start = utf16_cursor;
            text.push_str(block.editable_display());
            let len = block.editable_display_u16_len();
            spans.push((start, len));
            utf16_cursor += len;
        }
        let vdoc = Rc::new(VirtualDoc { model, text, spans });
        *self.virtual_cache.borrow_mut() = Some((rev, vdoc.clone()));
        vdoc
    }

    fn core_to_virtual(&self, vdoc: &VirtualDoc, core_pos: usize) -> usize {
        let blocks = &vdoc.model.blocks;
        let idx = blocks.partition_point(|b| b.content_start + b.content_size < core_pos);
        if idx < blocks.len() {
            let block = &blocks[idx];
            if core_pos >= block.content_start {
                let byte = block.core_to_editable_byte(core_pos);
                let off = byte_to_utf16(block.editable_display(), byte);
                return vdoc.spans[idx].0 + off;
            }
            // Position in a token gap before this block: snap to its start.
            return vdoc.spans[idx].0;
        }
        vdoc.text.encode_utf16().count()
    }

    fn virtual_to_core(&self, vdoc: &VirtualDoc, offset: usize) -> usize {
        let blocks = &vdoc.model.blocks;
        if blocks.is_empty() {
            return 0;
        }
        let idx = vdoc
            .spans
            .partition_point(|(start, _)| *start <= offset)
            .saturating_sub(1);
        let (start, len) = vdoc.spans[idx];
        if offset <= start + len {
            let rel = offset - start;
            let block = &blocks[idx];
            let text = block.editable_display();
            let byte = utf16_to_byte_local(text, rel);
            return block.editable_byte_to_core(byte);
        }
        if idx + 1 < blocks.len() {
            return blocks[idx + 1].content_start;
        }
        blocks
            .last()
            .map(|b| b.content_start + b.content_size)
            .unwrap_or(0)
    }

    fn block_index_for_core(&self, model: &RenderModel, core_pos: usize) -> Option<usize> {
        let blocks = &model.blocks;
        if blocks.is_empty() {
            return None;
        }
        let idx = blocks.partition_point(|b| b.content_start + b.content_size < core_pos);
        if idx < blocks.len() && core_pos >= blocks[idx].content_start {
            return Some(idx);
        }
        if idx > 0 {
            return Some(idx - 1);
        }
        Some(0)
    }

    fn caret_rect_for_core(&self, model: &RenderModel, core_pos: usize) -> Option<Bounds<Pixels>> {
        let idx = self.block_index_for_core(model, core_pos)?;
        let block = &model.blocks[idx];
        let geom = self.geometry.borrow();
        let bg = geom.blocks.get(&idx)?;
        let byte = block.caret_display_byte(core_pos);
        layout::caret_bounds(&bg.layout, &block.display, byte, bg.layout.line_height())
    }

    fn hit_test(&self, position: Point<Pixels>) -> Option<(usize, usize, usize)> {
        let model = self.render_model();
        let geom = self.geometry.borrow();
        let mut best: Option<(usize, usize, usize)> = None;
        for (&idx, bg) in geom.blocks.iter() {
            let Some(block) = model.blocks.get(idx) else {
                continue;
            };
            if let Some(byte) = layout::hit_index(&bg.layout, &block.display, position) {
                let core = block.display_to_core(byte);
                if best.map_or(true, |(best_idx, _, _)| idx < best_idx) {
                    best = Some((idx, core, byte));
                }
            }
        }
        best
    }

    /// Click/drag position to a document caret. Unlike `hit_test`, this clamps
    /// positions in block gaps and to the left/right of text to the nearest
    /// visible block, like the browser/Notion text surface.
    fn position_to_core_clamped(&self, position: Point<Pixels>) -> Option<usize> {
        let model = self.render_model();
        let geom = self.geometry.borrow();
        let mut best: Option<(usize, f32)> = None;
        for (&idx, bg) in geom.blocks.iter() {
            let bounds = bg.layout.bounds();
            let top = bounds.origin.y;
            let bottom = top + bounds.size.height;
            let dy = if position.y < top {
                (top - position.y).as_f32()
            } else if position.y >= bottom {
                (position.y - bottom).as_f32()
            } else {
                0.0
            };
            if best.map_or(true, |(_, best_dy)| dy < best_dy) {
                best = Some((idx, dy));
            }
        }
        let (idx, _) = best?;
        let block = model.blocks.get(idx)?;
        let bg = geom.blocks.get(&idx)?;
        let bounds = bg.layout.bounds();
        let top = bounds.origin.y;
        let bottom = top + bounds.size.height;
        let y = if bottom > top {
            position.y.clamp(top, bottom - px(0.01))
        } else {
            top
        };
        let byte = layout::hit_index(&bg.layout, &block.display, point(position.x, y))?;
        Some(block.display_to_core(byte))
    }

    /// True when the point is in the empty tail below the last rendered block.
    fn is_trailing_area(&self, position: Point<Pixels>, model: &RenderModel) -> bool {
        let Some(last_idx) = model.blocks.len().checked_sub(1) else {
            return false;
        };
        let geom = self.geometry.borrow();
        let Some(bg) = geom.blocks.get(&last_idx) else {
            return false;
        };
        let bottom = bg.bounds.origin.y + bg.bounds.size.height;
        position.y > bottom + px(2.)
    }

    fn refresh_slash(&mut self, typed_slash_key: bool) {
        if !self.slash_enabled || !self.editable || self.popup.is_some() {
            self.slash_open = false;
            self.slash_items.clear();
            return;
        }
        let doc = &self.editor.state.doc;
        let sel = self.editor.state.selection;
        if !sel.empty() {
            self.slash_open = false;
            self.slash_items.clear();
            self.slash_suppressed_at = None;
            return;
        }
        let pos = sel.from();
        let r = resolve(doc, pos);
        if r.parent().kind != NodeKind::Paragraph {
            self.slash_open = false;
            self.slash_items.clear();
            return;
        }
        let text = r.parent().text_content();
        let offset = r.parent_offset();
        let block_start = r.start(r.depth());
        if offset != notion_md_core::model::utf16_len(&text) || !text.starts_with('/') {
            self.slash_open = false;
            self.slash_items.clear();
            self.slash_suppressed_at = None;
            return;
        }
        // No slash menu in table cells.
        for d in 1..=r.depth() {
            if let Some(node) = r.node(d as isize) {
                if matches!(node.kind, NodeKind::TableCell | NodeKind::TableHeader) {
                    self.slash_open = false;
                    self.slash_items.clear();
                    return;
                }
                if node.row_kind == RowKind::Removed {
                    self.slash_open = false;
                    self.slash_items.clear();
                    return;
                }
            }
        }
        // Parent paragraph must not contain removed text.
        let mut safe = true;
        notion_md_core::pos::descendants(r.parent(), &mut |node, _| {
            if node.is_text() && node.has_mark(MarkKind::Removed) {
                safe = false;
            }
            true
        });
        if !safe {
            self.slash_open = false;
            self.slash_items.clear();
            return;
        }
        if self.slash_suppressed_at == Some(block_start) {
            self.slash_open = false;
            self.slash_items.clear();
            return;
        }
        self.slash_suppressed_at = None;
        let query = &text[1..];
        let items = slash::visible_items(query);
        self.slash_items = items;
        if !self.slash_open {
            if typed_slash_key || text == "/" {
                self.slash_active = 0;
                self.slash_open = true;
            } else {
                // Only open on the initial "/" or when explicitly typed.
                self.slash_open = false;
                return;
            }
        }
        if self.slash_items.is_empty() {
            self.slash_active = 0;
        } else if self.slash_active >= self.slash_items.len() {
            self.slash_active = 0;
        }
    }

    fn slash_context_block_start(&self) -> Option<usize> {
        let doc = &self.editor.state.doc;
        let sel = self.editor.state.selection;
        if !sel.empty() {
            return None;
        }
        let r = resolve(doc, sel.from());
        if r.parent().kind != NodeKind::Paragraph {
            return None;
        }
        for d in 1..=r.depth() {
            if let Some(node) = r.node(d as isize) {
                if matches!(node.kind, NodeKind::TableCell | NodeKind::TableHeader) {
                    return None;
                }
            }
        }
        Some(r.start(r.depth()))
    }

    fn choose_slash(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if !self.slash_open {
            return;
        }
        if index >= self.slash_items.len() {
            // No match: dismiss without touching the text.
            if let Some(start) = self.slash_context_block_start() {
                self.slash_suppressed_at = Some(start);
            }
            self.slash_open = false;
            self.slash_items.clear();
            cx.notify();
            return;
        }
        let item = self.slash_items[index];
        let doc = &self.editor.state.doc;
        let sel = self.editor.state.selection;
        let r = resolve(doc, sel.from());
        let start = r.start(r.depth());
        let end = sel.from();
        self.editor.delete_range_editable(start, end);
        match item.arg {
            Some(arg) => {
                self.editor
                    .run(item.command, &Value::String(arg.to_string()));
            }
            None => {
                self.editor.run(item.command, &Value::Null);
            }
        }
        self.slash_open = false;
        self.slash_items.clear();
        window.focus(&self.focus_handle, cx);
        self.notify_core(window, cx);
    }

    fn apply_popup(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(popup) = self.popup.take() else {
            return;
        };
        match popup.kind {
            PopupKind::Link => {
                let mut href = popup.value.trim().to_string();
                if href.is_empty() {
                    self.editor.run("unsetLink", &Value::Null);
                    self.set_status("Link removed", cx);
                } else {
                    let has_scheme = href.contains(':')
                        && href
                            .split(':')
                            .next()
                            .map(|s| {
                                !s.is_empty()
                                    && s.chars().all(|c| {
                                        c.is_ascii_alphanumeric() || matches!(c, '+' | '.' | '-')
                                    })
                            })
                            .unwrap_or(false);
                    if !has_scheme && !href.starts_with('#') && !href.starts_with('/') {
                        href = format!("https://{href}");
                    }
                    self.editor.run("setLink", &json!({"href": href}));
                    self.set_status("Link applied", cx);
                }
            }
            PopupKind::Equation => {
                let latex = popup.value.trim().to_string();
                if latex.is_empty() {
                    self.popup = Some(popup);
                    self.set_status("Enter an equation first", cx);
                    cx.notify();
                    return;
                }
                if !self.editor.run("editEquation", &json!({"latex": latex})) {
                    self.editor.run("insertEquation", &json!({"latex": latex}));
                    self.set_status("Equation inserted", cx);
                } else {
                    self.set_status("Equation updated", cx);
                }
            }
            PopupKind::Comment => {
                let text = popup.value.trim().to_string();
                if text.is_empty() {
                    self.popup = Some(popup);
                    self.set_status("Enter a note first", cx);
                    cx.notify();
                    return;
                }
                let id = popup.comment_id.unwrap_or_else(|| {
                    format!("note-{}", COMMENT_COUNTER.fetch_add(1, Ordering::Relaxed))
                });
                self.editor.run(
                    "setComment",
                    &json!({"id": id, "body": text, "author": "You"}),
                );
                self.set_status("Private note saved", cx);
            }
            PopupKind::Color | PopupKind::Highlight | PopupKind::Help => {}
        }
        self.popup = None;
        window.focus(&self.focus_handle, cx);
        self.notify_core(window, cx);
    }

    fn open_popup(&mut self, kind: PopupKind, cx: &mut Context<Self>) {
        let value = match kind {
            PopupKind::Link => self.current_link_href().unwrap_or_default(),
            PopupKind::Comment => self
                .current_comment()
                .map(|(_, body)| body)
                .unwrap_or_default(),
            PopupKind::Equation => self.current_equation().unwrap_or_default(),
            _ => String::new(),
        };
        let comment_id = if kind == PopupKind::Comment {
            self.current_comment().map(|(id, _)| id)
        } else {
            None
        };
        self.popup = Some(PopupState {
            kind,
            value,
            comment_id,
        });
        self.block_menu_open = false;
        self.slash_open = false;
        cx.notify();
    }

    fn current_link_href(&self) -> Option<String> {
        let doc = &self.editor.state.doc;
        let sel = self.editor.state.selection;
        let mut found = None;
        notion_md_core::pos::nodes_between(doc, sel.from(), sel.to(), &mut |node, _| {
            if let Some(Mark::Link { href: Some(h), .. }) = node.get_mark(MarkKind::Link) {
                found = Some(h.clone());
            }
            true
        });
        if found.is_none() && sel.empty() {
            for mark in resolve(doc, sel.from()).marks() {
                if let Mark::Link { href: Some(h), .. } = mark {
                    found = Some(h);
                }
            }
        }
        found
    }

    fn current_comment(&self) -> Option<(String, String)> {
        let doc = &self.editor.state.doc;
        let sel = self.editor.state.selection;
        let mut found = None;
        notion_md_core::pos::nodes_between(doc, sel.from(), sel.to(), &mut |node, _| {
            if let Some(Mark::Comment { id, body, .. }) = node.get_mark(MarkKind::Comment) {
                found = Some((id.clone(), body.clone()));
            }
            true
        });
        if found.is_none() && sel.empty() {
            for mark in resolve(doc, sel.from()).marks() {
                if let Mark::Comment { id, body, .. } = mark {
                    found = Some((id, body));
                }
            }
        }
        found
    }

    fn current_equation(&self) -> Option<String> {
        let doc = &self.editor.state.doc;
        let sel = self.editor.state.selection;
        let r = resolve(doc, sel.from());
        for candidate in [r.node_before(), r.node_after()] {
            if let Some(node) = candidate {
                if node.kind == NodeKind::Equation {
                    return Some(node.latex.clone());
                }
            }
        }
        None
    }

    // ---------------------------------------------------------------------
    // Editing helpers
    // ---------------------------------------------------------------------

    fn insert_multiline(&mut self, from: usize, to: usize, text: &str) {
        let mut lines = text.replace("\r\n", "\n").replace('\r', "\n");
        let parts: Vec<&str> = lines.split('\n').collect();
        if parts.len() == 1 {
            if parts[0].is_empty() {
                self.editor.delete_range_editable(from, to);
            } else {
                self.editor.insert_text_raw(from, to, parts[0]);
            }
            return;
        }
        let first = parts[0];
        if first.is_empty() {
            self.editor.delete_range_editable(from, to);
        } else {
            self.editor.insert_text_raw(from, to, first);
        }
        for line in &parts[1..] {
            self.editor
                .handle_key_down("Enter", notion_md_core::input::Modifiers::none());
            if !line.is_empty() {
                let sel = self.editor.state.selection;
                self.editor.insert_text_raw(sel.from(), sel.to(), line);
            }
        }
        lines.clear();
    }

    fn move_horizontal(
        &mut self,
        forward: bool,
        extend: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.popup.is_some() {
            return;
        }
        let vdoc = self.virtual_doc();
        let sel = self.editor.state.selection;
        let anchor_v = self.core_to_virtual(&vdoc, sel.anchor);
        let head_v = self.core_to_virtual(&vdoc, sel.head);
        let selected = sel.from() != sel.to();
        let new_head_v = if !extend && selected {
            if forward {
                anchor_v.max(head_v) // selection end
            } else {
                anchor_v.min(head_v)
            }
        } else {
            let byte = utf16_to_byte_local(&vdoc.text, head_v);
            let next = if forward {
                layout::next_boundary(&vdoc.text, byte)
            } else {
                layout::prev_boundary(&vdoc.text, byte)
            };
            byte_to_utf16(&vdoc.text, next)
        };
        let new_head = self.virtual_to_core(&vdoc, new_head_v);
        if extend {
            self.editor.set_selection(sel.anchor, new_head);
        } else {
            self.editor.set_selection(new_head, new_head);
        }
        self.goal_x = None;
        self.after_navigation(window, cx);
    }

    fn move_word(
        &mut self,
        forward: bool,
        extend: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.popup.is_some() {
            return;
        }
        let vdoc = self.virtual_doc();
        let sel = self.editor.state.selection;
        let anchor_v = self.core_to_virtual(&vdoc, sel.anchor);
        let head_v = self.core_to_virtual(&vdoc, sel.head);
        let selected = sel.from() != sel.to();
        let new_head_v = if !extend && selected {
            if forward {
                anchor_v.max(head_v)
            } else {
                anchor_v.min(head_v)
            }
        } else if forward {
            next_word_virtual(&vdoc.text, head_v)
        } else {
            prev_word_virtual(&vdoc.text, head_v)
        };
        let new_head = self.virtual_to_core(&vdoc, new_head_v);
        if extend {
            self.editor.set_selection(sel.anchor, new_head);
        } else {
            self.editor.set_selection(new_head, new_head);
        }
        self.goal_x = None;
        self.after_navigation(window, cx);
    }

    fn move_document(
        &mut self,
        end: bool,
        extend: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.popup.is_some() {
            return;
        }
        let vdoc = self.virtual_doc();
        let sel = self.editor.state.selection;
        let target_v = if end {
            vdoc.text.encode_utf16().count()
        } else {
            0
        };
        let target = self.virtual_to_core(&vdoc, target_v);
        let anchor = if extend { sel.anchor } else { target };
        self.editor.set_selection(anchor, target);
        self.goal_x = None;
        self.after_navigation(window, cx);
    }

    fn move_home_end(
        &mut self,
        end: bool,
        extend: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.popup.is_some() {
            return;
        }
        let vdoc = self.virtual_doc();
        let sel = self.editor.state.selection;
        let block_idx = self
            .block_index_for_core(&vdoc.model, sel.head)
            .unwrap_or(0);
        let (start, len) = vdoc.spans.get(block_idx).copied().unwrap_or((0, 0));
        let target_v = if end { start + len } else { start };
        let target = self.virtual_to_core(&vdoc, target_v);
        let anchor = if extend { sel.anchor } else { target };
        self.editor.set_selection(anchor, target);
        self.goal_x = None;
        self.after_navigation(window, cx);
    }

    fn move_vertical(
        &mut self,
        down: bool,
        extend: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.popup.is_some() {
            return;
        }
        let vdoc = self.virtual_doc();
        let sel = self.editor.state.selection;
        let Some(rect) = self.caret_rect_for_core(&vdoc.model, sel.head) else {
            return;
        };
        let line_height = rect.size.height;
        let x = self.goal_x.unwrap_or(rect.origin.x);
        let target_y = if down {
            rect.origin.y + line_height + px(1.)
        } else {
            rect.origin.y - px(1.)
        };
        let hit = self.hit_test(point(x, target_y));
        let target_core = if let Some((_, core, _)) = hit {
            core
        } else {
            // Step to the adjacent block.
            let idx = self
                .block_index_for_core(&vdoc.model, sel.head)
                .unwrap_or(0);
            if down {
                if idx + 1 < vdoc.model.blocks.len() {
                    let block = &vdoc.model.blocks[idx + 1];
                    let geom = self.geometry.borrow();
                    if let Some(bg) = geom.blocks.get(&(idx + 1)) {
                        let local = point(x, bg.bounds.origin.y + bg.layout.line_height() * 0.5);
                        if let Some(byte) = layout::hit_index(&bg.layout, &block.display, local) {
                            block.display_to_core(byte)
                        } else {
                            block.content_start
                        }
                    } else {
                        block.content_start
                    }
                } else {
                    vdoc.model
                        .blocks
                        .last()
                        .map(|b| b.content_start + b.content_size)
                        .unwrap_or(0)
                }
            } else if idx > 0 {
                let block = &vdoc.model.blocks[idx - 1];
                let geom = self.geometry.borrow();
                if let Some(bg) = geom.blocks.get(&(idx - 1)) {
                    let local = point(
                        x,
                        bg.bounds.origin.y + bg.bounds.size.height - bg.layout.line_height() * 0.5,
                    );
                    if let Some(byte) = layout::hit_index(&bg.layout, &block.display, local) {
                        block.display_to_core(byte)
                    } else {
                        block.content_start + block.content_size
                    }
                } else {
                    block.content_start + block.content_size
                }
            } else {
                vdoc.model
                    .blocks
                    .first()
                    .map(|b| b.content_start)
                    .unwrap_or(0)
            }
        };
        let anchor = if extend { sel.anchor } else { target_core };
        self.editor.set_selection(anchor, target_core);
        self.goal_x = Some(x);
        self.after_navigation(window, cx);
    }

    fn after_navigation(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.mark_caret_activity();
        self.block_menu_open = false;
        self.block_selected = None;
        self.block_actions_open = false;
        self.refresh_slash(false);
        window.notify_text_selection_changed(&self.focus_handle);
        window.invalidate_character_coordinates();
        self.schedule_caret_reveal(window, cx);
        cx.notify();
    }

    // ---------------------------------------------------------------------
    // Event handlers
    // ---------------------------------------------------------------------

    fn move_block(&mut self, direction: i32, window: &mut Window, cx: &mut Context<Self>) {
        if self.editor.run("moveBlock", &json!({ "direction": direction })) {
            self.goal_x = None;
            self.block_menu_open = false;
            self.notify_core(window, cx);
        }
    }

    fn clear_block_selection(&mut self) {
        self.block_selected = None;
        self.block_actions_open = false;
    }

    /// Metrics for the selected block: (movable node position, content start,
    /// content size). `None` when nothing is selected or the index is stale.
    fn selected_block_metrics(&self) -> Option<(usize, usize, usize)> {
        let idx = self.block_selected?;
        let model = self.render_model();
        let block = model.blocks.get(idx)?;
        Some((block.move_pos?, block.content_start, block.content_size))
    }

    fn select_block_for_menu(
        &mut self,
        block_idx: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let model = self.render_model();
        let Some(block) = model.blocks.get(block_idx) else {
            return;
        };
        let content_start = block
            .content_start
            .min(self.editor.state.doc.content_size());
        self.editor.set_selection(content_start, content_start);
        self.block_selected = Some(block_idx);
        self.block_actions_open = true;
        self.block_menu_open = false;
        self.popup = None;
        self.slash_open = false;
        self.goal_x = None;
        self.mark_caret_activity();
        window.notify_text_input_changed(&self.focus_handle);
        window.notify_text_selection_changed(&self.focus_handle);
        window.invalidate_character_coordinates();
        cx.notify();
    }

    fn copy_selected_block(&mut self, cx: &mut Context<Self>) -> bool {
        let Some((pos, _, _)) = self.selected_block_metrics() else {
            return false;
        };
        let Some(markdown) =
            notion_md_core::commands::block_markdown_at(&self.editor.state.doc, pos)
        else {
            return false;
        };
        cx.write_to_clipboard(ClipboardItem::new_string(markdown));
        self.set_status("Copied block", cx);
        cx.notify();
        true
    }

    fn delete_selected_block(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some((pos, _, _)) = self.selected_block_metrics() else {
            return false;
        };
        if self.editor.run("deleteBlock", &json!({ "pos": pos })) {
            self.clear_block_selection();
            self.goal_x = None;
            self.notify_core(window, cx);
            true
        } else {
            false
        }
    }

    fn duplicate_selected_block(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some((pos, _, _)) = self.selected_block_metrics() else {
            return false;
        };
        if self.editor.run("duplicateBlock", &json!({ "pos": pos })) {
            self.clear_block_selection();
            self.goal_x = None;
            self.notify_core(window, cx);
            true
        } else {
            false
        }
    }

    fn paste_selected_block_after(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) else {
            return false;
        };
        if text.is_empty() {
            return false;
        }
        let Some((pos, _, _)) = self.selected_block_metrics() else {
            return false;
        };
        if self
            .editor
            .run("pasteBlockAfter", &json!({ "pos": pos, "markdown": text }))
        {
            self.clear_block_selection();
            self.goal_x = None;
            self.notify_core(window, cx);
            true
        } else {
            false
        }
    }

    fn move_selected_block(
        &mut self,
        direction: i32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some((_, content_start, _)) = self.selected_block_metrics() else {
            return false;
        };
        if self.editor.run(
            "moveBlock",
            &json!({ "direction": direction, "pos": content_start }),
        ) {
            self.clear_block_selection();
            self.goal_x = None;
            self.notify_core(window, cx);
            true
        } else {
            false
        }
    }

    fn turn_into_selected_block(
        &mut self,
        kind: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some((_, content_start, content_size)) = self.selected_block_metrics() else {
            return false;
        };
        self.editor
            .set_selection(content_start, content_start + content_size);
        if self.editor.run("turnInto", &Value::String(kind)) {
            let selection = self.editor.state.selection;
            let caret = selection.from().min(selection.to());
            self.editor.set_selection(caret, caret);
            self.clear_block_selection();
            self.goal_x = None;
            self.notify_core(window, cx);
            true
        } else {
            self.editor.set_selection(content_start, content_start);
            false
        }
    }

    fn on_mouse_down(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.editable {
            return;
        }
        let model = self.render_model();
        if event.button == MouseButton::Left {
            let hit = {
                let geom = self.geometry.borrow();
                gutter_hit(&model, &geom, event.position, self.zoom)
            };
            if let Some((unit, anchor, part)) = hit {
                match part {
                    Some(HandlePart::Plus) => {
                        if self.editor.run("insertBlockAfter", &json!({ "pos": unit })) {
                            self.hover_chunk = None;
                            self.hover_part = None;
                            self.block_menu_open = false;
                            self.clear_block_selection();
                            self.goal_x = None;
                            self.notify_core(window, cx);
                        }
                        return;
                    }
                    Some(HandlePart::Grip) => {
                        window.focus(&self.focus_handle, cx);
                        self.popup = None;
                        self.slash_open = false;
                        self.clear_block_selection();
                        self.block_drag = Some(BlockDrag {
                            chunk: unit,
                            block: anchor.block,
                            start: event.position,
                            pointer: event.position,
                            active: false,
                            target: None,
                            source_left: anchor.left,
                            source_top: anchor.top,
                            source_bottom: anchor.bottom,
                        });
                        self.hover_chunk = Some(unit);
                        self.hover_part = Some(HandlePart::Grip);
                        cx.notify();
                        return;
                    }
                    None => {}
                }
            }
        }
        window.focus(&self.focus_handle, cx);
        if self.popup.is_some() {
            self.popup = None;
        }
        self.block_menu_open = false;
        self.clear_block_selection();
        let model = self.render_model();
        if !event.modifiers.shift && self.is_trailing_area(event.position, &model) {
            self.editor.run("appendParagraph", &Value::Null);
            self.goal_x = None;
            self.refresh_slash(false);
            self.notify_core(window, cx);
            return;
        }
        let clicked = self.hit_test(event.position).or_else(|| {
            self.position_to_core_clamped(event.position)
                .map(|core| (usize::MAX, core, 0))
        });
        if let Some((block_idx, core_pos, byte)) = clicked {
            if block_idx != usize::MAX {
                if let Some(block) = model.blocks.get(block_idx) {
                    if let Some(marker) = block.marker {
                        if byte <= block.prefix_bytes {
                            self.editor
                                .run("toggleTaskItem", &json!({"pos": marker.item_pos}));
                            self.notify_core(window, cx);
                            return;
                        }
                    }
                }
            }
            let sel = self.editor.state.selection;
            if event.modifiers.shift {
                self.editor.set_selection(sel.anchor, core_pos);
            } else {
                self.editor.set_selection(core_pos, core_pos);
            }
            self.goal_x = None;
            self.refresh_slash(false);
            self.mark_caret_activity();
            window.notify_text_input_changed(&self.focus_handle);
            window.notify_text_selection_changed(&self.focus_handle);
            window.invalidate_character_coordinates();
            cx.notify();
        }
    }

    fn on_mouse_move(
        &mut self,
        event: &MouseMoveEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.editable {
            let drag_info = self.block_drag.as_ref().map(|d| (d.chunk, d.start, d.active));
            if let Some((chunk, start, was_active)) = drag_info {
                if event.pressed_button == Some(MouseButton::Left) {
                    let dx = (event.position.x - start.x).as_f32();
                    let dy = (event.position.y - start.y).as_f32();
                    let active = was_active || (dx * dx + dy * dy).sqrt() > 4.0;
                    if active {
                        let model = self.render_model();
                        let doc = self.editor.state.doc.clone();
                        let y = event.position.y.as_f32();
                        let target = {
                            let geom = self.geometry.borrow();
                            drop_target_at(&model, &geom, &doc, y, chunk)
                        };
                        if let Some(drag) = self.block_drag.as_mut() {
                            drag.active = true;
                            drag.pointer = event.position;
                            drag.target = target;
                        }
                        self.hover_part = None;
                        cx.notify();
                    }
                    return;
                }
            }
        }
        if !self.editable {
            return;
        }
        if event.pressed_button.is_none() {
            let model = self.render_model();
            let hit = {
                let geom = self.geometry.borrow();
                gutter_hit(&model, &geom, event.position, self.zoom)
            };
            let (chunk, part) = match hit {
                Some((chunk, _, part)) => (Some(chunk), part),
                None => (None, None),
            };
            if self.hover_chunk != chunk || self.hover_part != part {
                self.hover_chunk = chunk;
                self.hover_part = part;
                cx.notify();
            }
            return;
        }
        if event.pressed_button != Some(MouseButton::Left) {
            return;
        }
        let model = self.render_model();
        let core_pos = self
            .hit_test(event.position)
            .map(|(_, core, _)| core)
            .or_else(|| {
                if self.is_trailing_area(event.position, &model) {
                    model
                        .blocks
                        .last()
                        .map(|block| block.content_start + block.content_size)
                } else {
                    self.position_to_core_clamped(event.position)
                }
            });
        if let Some(core_pos) = core_pos {
            let sel = self.editor.state.selection;
            self.editor.set_selection(sel.anchor, core_pos);
            self.goal_x = None;
            self.refresh_slash(false);
            self.mark_caret_activity();
            window.notify_text_selection_changed(&self.focus_handle);
            window.invalidate_character_coordinates();
            cx.notify();
        }
    }

    fn on_mouse_up(
        &mut self,
        event: &MouseUpEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if event.button != MouseButton::Left {
            return;
        }
        let Some(drag) = self.block_drag.take() else {
            return;
        };
        if drag.active {
            if let Some(target) = drag.target {
                if self.editor.run(
                    "moveBlock",
                    &json!({
                        "from": drag.chunk,
                        "to": target.pos,
                        "after": target.after,
                    }),
                ) {
                    self.goal_x = None;
                    self.block_menu_open = false;
                    self.notify_core(window, cx);
                }
            }
        } else {
            // Click (no drag) selects the block and opens its action menu.
            self.select_block_for_menu(drag.block, window, cx);
        }
        self.hover_chunk = None;
        self.hover_part = None;
        cx.notify();
    }

    fn on_backspace(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(popup) = self.popup.as_mut() {
            popup.value.pop();
            cx.notify();
            return;
        }
        if self.block_selected.is_some() {
            self.delete_selected_block(window, cx);
            return;
        }
        // The page title is the first block. Backspace at the start of the
        // first top-level body block must not swallow body text into the
        // title. Nested blocks (list items, quotes) can still lift out.
        let sel = self.editor.state.selection;
        if self.page_title && sel.empty() {
            let model = self.render_model();
            if self.block_index_for_core(&model, sel.from()) == Some(1) {
                let r = resolve(&self.editor.state.doc, sel.from());
                if r.parent().is_textblock() && r.parent_offset() == 0 && r.depth() == 1 {
                    self.mark_caret_activity();
                    return;
                }
            }
        }
        let handled = self
            .editor
            .handle_key_down("Backspace", notion_md_core::input::Modifiers::none());
        if !handled {
            let sel = self.editor.state.selection;
            if sel.empty() {
                let r = resolve(&self.editor.state.doc, sel.from());
                if r.parent().is_textblock() && r.parent_offset() > 0 {
                    self.editor.run("deleteBackward", &Value::Null);
                }
            } else {
                self.editor.delete_range_editable(sel.from(), sel.to());
            }
        }
        self.notify_core(window, cx);
    }

    fn on_delete(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.popup.is_some() {
            return;
        }
        if self.block_selected.is_some() {
            self.delete_selected_block(window, cx);
            return;
        }
        let handled = self
            .editor
            .handle_key_down("Delete", notion_md_core::input::Modifiers::none());
        if !handled {
            let sel = self.editor.state.selection;
            if sel.empty() {
                let r = resolve(&self.editor.state.doc, sel.from());
                if r.parent().is_textblock() && r.parent_offset() < r.parent().content_size() {
                    self.editor.run("deleteForward", &Value::Null);
                }
            } else {
                self.editor.delete_range_editable(sel.from(), sel.to());
            }
        }
        self.notify_core(window, cx);
    }

    fn on_delete_word(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.popup.is_some() {
            return;
        }
        if self.block_selected.is_some() {
            self.delete_selected_block(window, cx);
            return;
        }
        let mods = notion_md_core::input::Modifiers {
            ctrl: true,
            ..Default::default()
        };
        let key = if forward { "Delete" } else { "Backspace" };
        self.editor.handle_key_down(key, mods);
        self.notify_core(window, cx);
    }

    fn on_enter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.popup.is_some() {
            self.apply_popup(window, cx);
            return;
        }
        if self.slash_open {
            let active = self.slash_active;
            self.choose_slash(active, window, cx);
            return;
        }
        if self.block_selected.is_some() {
            if let Some((_, content_start, content_size)) = self.selected_block_metrics() {
                let end = content_start + content_size;
                self.clear_block_selection();
                self.editor.set_selection(end, end);
            }
        }
        self.editor
            .handle_key_down("Enter", notion_md_core::input::Modifiers::none());
        self.notify_core(window, cx);
    }

    fn on_hard_break(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.popup.is_some() || self.slash_open {
            return;
        }
        let mods = notion_md_core::input::Modifiers {
            shift: true,
            ..Default::default()
        };
        self.editor.handle_key_down("Enter", mods);
        self.notify_core(window, cx);
    }

    fn on_tab(&mut self, shift: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.popup.is_some() {
            return;
        }
        if self.slash_open && !shift {
            let active = self.slash_active;
            self.choose_slash(active, window, cx);
            return;
        }
        let mods = notion_md_core::input::Modifiers {
            shift,
            ..Default::default()
        };
        self.editor.handle_key_down("Tab", mods);
        self.notify_core(window, cx);
    }

    fn on_escape(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.popup.is_some() {
            self.popup = None;
            window.focus(&self.focus_handle, cx);
            cx.notify();
            return;
        }
        if self.block_actions_open {
            self.block_actions_open = false;
            cx.notify();
            return;
        }
        if self.block_selected.is_some() {
            self.clear_block_selection();
            cx.notify();
            return;
        }
        if self.block_menu_open {
            self.block_menu_open = false;
            cx.notify();
            return;
        }
        if self.slash_open {
            if let Some(start) = self.slash_context_block_start() {
                self.slash_suppressed_at = Some(start);
            }
            self.slash_open = false;
            self.slash_items.clear();
            cx.notify();
        }
    }

    fn on_copy(&mut self, cx: &mut Context<Self>) {
        if let Some(popup) = self.popup.as_ref() {
            cx.write_to_clipboard(ClipboardItem::new_string(popup.value.clone()));
            return;
        }
        if self.block_selected.is_some() {
            self.copy_selected_block(cx);
            return;
        }
        if let Some(text) = self.editor.copy_selection_text() {
            cx.write_to_clipboard(ClipboardItem::new_string(text));
        }
    }

    fn on_cut(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(popup) = self.popup.as_mut() {
            cx.write_to_clipboard(ClipboardItem::new_string(popup.value.clone()));
            popup.value.clear();
            cx.notify();
            return;
        }
        if self.block_selected.is_some() {
            if self.copy_selected_block(cx) {
                self.delete_selected_block(window, cx);
            }
            return;
        }
        if let Some(text) = self.editor.cut_selection_text() {
            cx.write_to_clipboard(ClipboardItem::new_string(text));
        } else {
            let info = self.editor.selection_info();
            if !info.empty {
                if let Some(text) = self.editor.copy_selection_text() {
                    cx.write_to_clipboard(ClipboardItem::new_string(text));
                }
                self.editor.delete_range_editable(info.from, info.to);
            }
        }
        self.notify_core(window, cx);
    }

    fn on_paste(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) else {
            return;
        };
        if let Some(popup) = self.popup.as_mut() {
            let cleaned = text.replace(['\r', '\n'], " ");
            popup.value.push_str(&cleaned);
            cx.notify();
            return;
        }
        if self.block_selected.is_some() {
            self.paste_selected_block_after(window, cx);
            return;
        }
        let sel = self.editor.state.selection;
        let from = sel.from();
        let to = sel.to();
        if self.editor.paste_text(&text) {
            // handled (or rejected by the ghost guard)
        } else if to > from {
            self.editor.delete_range_editable(from, to);
            let sel = self.editor.state.selection;
            self.insert_multiline(sel.from(), sel.to(), &text);
        } else if text.contains('\n') {
            self.insert_multiline(from, to, &text);
        } else {
            self.editor.insert_text_raw(from, to, &text);
        }
        self.notify_core(window, cx);
    }

    fn on_duplicate_block(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.popup.is_some() {
            return;
        }
        self.duplicate_selected_block(window, cx);
    }

    fn on_undo(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.popup.is_some() {
            return;
        }
        if self.editor.undo() {
            self.refresh_slash(false);
            self.notify_core(window, cx);
        }
    }

    fn on_redo(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.popup.is_some() {
            return;
        }
        if self.editor.redo() {
            self.refresh_slash(false);
            self.notify_core(window, cx);
        }
    }

    fn on_toggle_mark(&mut self, command: &str, window: &mut Window, cx: &mut Context<Self>) {
        if self.popup.is_some() {
            return;
        }
        self.editor.run(command, &Value::Null);
        self.notify_core(window, cx);
    }

    fn on_open_link(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.popup.is_some() || !self.editable {
            return;
        }
        let info = self.editor.selection_info();
        if info.empty || info.red_only {
            return;
        }
        self.open_popup(PopupKind::Link, cx);
        window.focus(&self.focus_handle, cx);
        cx.notify();
    }

    fn on_open_comment(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.popup.is_some() || !self.editable {
            return;
        }
        let info = self.editor.selection_info();
        if info.empty || info.red_only {
            return;
        }
        self.open_popup(PopupKind::Comment, cx);
        window.focus(&self.focus_handle, cx);
        cx.notify();
    }

    fn on_save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.popup.is_some() {
            self.apply_popup(window, cx);
            return;
        }
        let payload = self.editor.payload();
        if let Some(cb) = self.save_cb.as_ref() {
            cb(&payload);
        }
    }

    fn ui_run(&mut self, command: &str, arg: Value, window: &mut Window, cx: &mut Context<Self>) {
        self.editor.run(command, &arg);
        self.popup = None;
        self.block_menu_open = false;
        window.focus(&self.focus_handle, cx);
        self.notify_core(window, cx);
    }

    fn ui_open(&mut self, kind: PopupKind, window: &mut Window, cx: &mut Context<Self>) {
        if !self.editable {
            return;
        }
        let info = self.editor.selection_info();
        if matches!(kind, PopupKind::Link | PopupKind::Comment) && (info.empty || info.red_only) {
            return;
        }
        self.open_popup(kind, cx);
        window.focus(&self.focus_handle, cx);
        cx.notify();
    }

    // ---------------------------------------------------------------------
    // Rendering helpers
    // ---------------------------------------------------------------------

    fn render_model(&self) -> Rc<RenderModel> {
        let rev = self.editor.doc_revision();
        if let Some((cached_rev, model)) = self.render_cache.borrow().as_ref() {
            if *cached_rev == rev {
                return model.clone();
            }
        }
        let previous = self
            .render_cache
            .borrow()
            .as_ref()
            .map(|(_, model)| model.clone());
        let change = self.editor.last_doc_change();
        let change_ranges = change
            .as_ref()
            .map(|change| (change.old_range.clone(), change.new_range.clone()));
        let mut model = build_render_model_from(
            previous.as_deref(),
            &self.editor.state.doc,
            change,
        );
        if self.page_title {
            mark_page_title(&mut model);
        }
        let model = Rc::new(model);
        // DocBody::render clears and repopulates layout geometry during the
        // same draw. Do not clear it here: the floating selection menu reads
        // selection bounds from geometry during this parent render pass.
        *self.virtual_cache.borrow_mut() = None;
        *self.markdown_cache.borrow_mut() = None;
        *self.html_cache.borrow_mut() = None;
        sync_list_state(&self.list_state, previous.as_deref(), &model, change_ranges);
        *self.render_cache.borrow_mut() = Some((rev, model.clone()));
        model
    }

    /// Push the latest model/theme/review state into the cached body entity.
    /// Selection/caret movement leaves this untouched so the body subtree is
    /// not re-rendered.
    fn sync_body(
        &mut self,
        model: &Rc<RenderModel>,
        rev: u64,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> bool {
        let review_enabled = self.review_enabled;
        let review_active = self.review_active;
        let zoom = self.zoom;
        let changed = self.body.update(cx, |body, _cx| {
            body.sync(model, rev, theme, zoom, review_enabled, review_active)
        });
        if changed {
            self.body_key_flip = !self.body_key_flip;
        }
        changed
    }

    /// Sync the body before a draw and mark it dirty for the upcoming frame.
    /// Called from edit handlers (outside the draw phase) so the cached body
    /// view is re-rendered with the new document/theme.
    fn sync_body_pre_draw(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let model = self.render_model();
        let rev = self.editor.doc_revision();
        let theme = self.resolved_theme(window);
        if self.sync_body(&model, rev, theme, cx) {
            let _ = self.body.update(cx, |_body, cx| cx.notify());
        }
    }

    fn button(&self, label: &str, active: bool, theme: Theme) -> Div {
        div()
            .px(px(6.))
            .py(px(3.))
            .rounded_sm()
            .border_1()
            .border_color(if active {
                theme.accent
            } else {
                theme.ui_border
            })
            .bg(if active { theme.ui_active } else { theme.ui_bg })
            .text_color(if active {
                theme.ui_active_fg
            } else {
                theme.ui_fg
            })
            .text_size(px(12.))
            .child(SharedString::from(label.to_string()))
    }

    fn render_header_bars(
        &self,
        model: &RenderModel,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> Vec<Div> {
        let mut bars: Vec<Div> = Vec::new();

        // Review navigation bar.
        if self.review_enabled {
            let changed = model.changed_block_entries();
            let count = changed.len();
            let label = if let Some(active) = self.review_active {
                format!("Change {} of {}", active + 1, count)
            } else {
                format!(
                    "{} changed paragraph{}",
                    count,
                    if count == 1 { "" } else { "s" }
                )
            };
            let mut bar = div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(6.))
                .px(px(12.))
                .py(px(5.))
                .border_b_1()
                .border_color(theme.border)
                .bg(theme.bg)
                .text_color(theme.text)
                .text_size(px(12.));
            bar = bar.child(div().flex_1().child(label));
            let prev = self.button("Previous", false, theme).on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _: &MouseDownEvent, window, cx| {
                    let model = this.render_model();
                    let changed = model.changed_block_entries();
                    if changed.is_empty() {
                        return;
                    }
                    let idx = match this.review_active {
                        Some(a) => (a + changed.len() - 1) % changed.len(),
                        None => changed.len() - 1,
                    };
                    this.review_active = Some(idx);
                    let entries = model.changed_entry_indices();
                    if let Some(entry_ix) = entries.get(idx) {
                        this.list_state.scroll_to_reveal_item(*entry_ix);
                    }
                    this.sync_body_pre_draw(window, cx);
                    cx.notify();
                }),
            );
            let next = self.button("Next", false, theme).on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _: &MouseDownEvent, window, cx| {
                    let model = this.render_model();
                    let changed = model.changed_block_entries();
                    if changed.is_empty() {
                        return;
                    }
                    let idx = match this.review_active {
                        Some(a) => (a + 1) % changed.len(),
                        None => 0,
                    };
                    this.review_active = Some(idx);
                    let entries = model.changed_entry_indices();
                    if let Some(entry_ix) = entries.get(idx) {
                        this.list_state.scroll_to_reveal_item(*entry_ix);
                    }
                    this.sync_body_pre_draw(window, cx);
                    cx.notify();
                }),
            );
            bar = bar.child(prev).child(next);
            bars.push(bar);
        }

        // Slash menu.
        if self.slash_open {
            let mut menu = div()
                .flex()
                .flex_col()
                .gap(px(1.))
                .px(px(10.))
                .py(px(6.))
                .border_b_1()
                .border_color(theme.ui_border)
                .bg(theme.ui_bg)
                .text_color(theme.ui_fg)
                .text_size(px(12.5));
            menu = menu.child(
                div()
                    .text_color(theme.ui_muted)
                    .text_size(px(11.))
                    .child("Type to filter · ↑↓ select · ↵ run · esc dismiss"),
            );
            if self.slash_items.is_empty() {
                menu = menu.child(div().px(px(6.)).child("No matching blocks"));
            }
            for (i, item) in self.slash_items.iter().enumerate() {
                let active = i == self.slash_active;
                let row = div()
                    .flex()
                    .flex_row()
                    .gap(px(8.))
                    .px(px(6.))
                    .py(px(3.))
                    .rounded_sm()
                    .bg(if active { theme.ui_active } else { theme.ui_bg })
                    .text_color(if active {
                        theme.ui_active_fg
                    } else {
                        theme.ui_fg
                    })
                    .child(div().w(px(24.)).child(item.glyph))
                    .child(item.label)
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _: &MouseDownEvent, window, cx| {
                            this.choose_slash(i, window, cx);
                        }),
                    );
                menu = menu.child(row);
            }
            bars.push(menu);
        }

        // Table bar.
        if self.tables_enabled && self.editable {
            let in_table = is_in_table(&self.editor.state.doc, self.editor.state.selection.from());
            if in_table {
                bars.push(self.render_table_bar(theme, cx));
            }
        }

        bars
    }

    fn render_popup(&self, popup: &PopupState, theme: Theme, cx: &mut Context<Self>) -> Div {
        let mut panel = div()
            .flex()
            .flex_col()
            .gap(px(6.))
            .px(px(10.))
            .py(px(8.))
            .border_1()
            .rounded_md()
            .border_color(theme.ui_border)
            .bg(theme.ui_bg)
            .text_color(theme.ui_fg)
            .text_size(px(12.5))
            .shadow(vec![
                gpui::BoxShadow::new(px(0.), px(6.), gpui::hsla(0., 0., 0., 0.16))
                    .blur_radius(px(20.)),
                gpui::BoxShadow::new(px(0.), px(1.), gpui::hsla(0., 0., 0., 0.10))
                    .blur_radius(px(3.)),
            ]);
        match popup.kind {
            PopupKind::Color | PopupKind::Highlight => {
                let (title, colors, is_highlight) = if popup.kind == PopupKind::Color {
                    ("Text colour", &TEXT_COLORS[..], false)
                } else {
                    ("Highlight", &HIGHLIGHT_COLORS[..], true)
                };
                panel = panel.child(div().text_color(theme.ui_muted).child(title));
                let mut row = div().flex().flex_row().flex_wrap().gap(px(6.));
                for (color, label) in colors {
                    let color_str = color.to_string();
                    let swatch = div()
                        .w(px(22.))
                        .h(px(22.))
                        .rounded_sm()
                        .border_1()
                        .border_color(theme.ui_border)
                        .bg(parse_css_color(color).unwrap_or(theme.ui_hover))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, _: &MouseDownEvent, window, cx| {
                                let arg = if is_highlight {
                                    json!({"color": color_str})
                                } else {
                                    json!({"color": color_str})
                                };
                                let command = if is_highlight {
                                    "setHighlight"
                                } else {
                                    "setColor"
                                };
                                this.ui_run(command, arg, window, cx);
                            }),
                        );
                    let swatch = swatch.child(div().text_size(px(1.)).child(label.to_string()));
                    row = row.child(swatch);
                }
                panel = panel.child(row);
                let close = self.button("Done", false, theme).on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _: &MouseDownEvent, window, cx| {
                        this.popup = None;
                        window.focus(&this.focus_handle, cx);
                        cx.notify();
                    }),
                );
                panel.child(close)
            }
            PopupKind::Help => {
                panel = panel.child(
                    div()
                        .font_weight(FontWeight::BOLD)
                        .child("Editing shortcuts"),
                );
                for (label, keys) in [
                    ("Text / H1 / H2 / H3", "Ctrl+Shift+0–3"),
                    ("To-do / bullets / numbers", "Ctrl+Shift+4–6"),
                    ("Code block", "Ctrl+Shift+8"),
                    ("Bold / italic / underline", "Ctrl+B / I / U"),
                    ("Strike / inline code", "Ctrl+Shift+S / Ctrl+E"),
                    ("Link / comment", "Ctrl+K / Ctrl+Shift+M"),
                    ("Colour / highlight", "Selection menu"),
                    ("Undo / redo", "Ctrl+Z / Ctrl+Y"),
                ] {
                    panel = panel.child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .w_full()
                            .gap(px(12.))
                            .text_size(px(11.5))
                            .child(div().child(label))
                            .child(
                                div()
                                    .whitespace_nowrap()
                                    .text_color(theme.ui_muted)
                                    .child(keys),
                            ),
                    );
                }
                let close = div()
                    .flex()
                    .items_center()
                    .justify_center()
                    .w_full()
                    .py(px(4.))
                    .rounded_md()
                    .bg(theme.ui_hover)
                    .text_size(px(12.))
                    .child("Got it")
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _: &MouseDownEvent, window, cx| {
                            this.popup = None;
                            window.focus(&this.focus_handle, cx);
                            cx.notify();
                        }),
                    );
                panel.child(close)
            }
            PopupKind::Link | PopupKind::Equation | PopupKind::Comment => {
                let (title, placeholder, apply_label) = match popup.kind {
                    PopupKind::Link => (
                        "Link URL",
                        "https://example.com",
                        if self.current_link_href().is_some() {
                            "Update link"
                        } else {
                            "Apply link"
                        },
                    ),
                    PopupKind::Equation => (
                        "Equation (LaTeX)",
                        "LaTeX, e.g. E = mc^2",
                        if self.current_equation().is_some() {
                            "Update equation"
                        } else {
                            "Insert equation"
                        },
                    ),
                    _ => (
                        "Private comment (saved only in this draft)",
                        "Private note",
                        "Save note",
                    ),
                };
                panel = panel.child(div().text_color(theme.ui_muted).child(title));
                let value = if popup.value.is_empty() {
                    placeholder.to_string()
                } else {
                    popup.value.clone()
                };
                let field_text_color = if popup.value.is_empty() {
                    theme.ui_muted
                } else {
                    theme.ui_fg
                };
                let mut input_box = div()
                    .min_w(px(260.))
                    .px(px(8.))
                    .py(px(4.))
                    .rounded_sm()
                    .border_1()
                    .border_color(theme.ui_border)
                    .bg(theme.ui_field)
                    .text_color(field_text_color)
                    .child(SharedString::from(value));
                if !popup.value.is_empty() {
                    input_box = input_box.child("▏");
                }
                panel = panel.child(input_box);
                let mut actions = div().flex().flex_row().gap(px(6.));
                actions = actions.child(self.button(apply_label, false, theme).on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _: &MouseDownEvent, window, cx| {
                        this.apply_popup(window, cx);
                    }),
                ));
                if popup.kind == PopupKind::Link {
                    actions = actions.child(self.button("Remove", false, theme).on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _: &MouseDownEvent, window, cx| {
                            this.editor.run("unsetLink", &Value::Null);
                            this.popup = None;
                            this.set_status("Link removed", cx);
                            window.focus(&this.focus_handle, cx);
                            this.notify_core(window, cx);
                        }),
                    ));
                }
                if popup.kind == PopupKind::Comment && popup.comment_id.is_some() {
                    actions = actions.child(self.button("Delete", false, theme).on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _: &MouseDownEvent, window, cx| {
                            if let Some(popup) = this.popup.take() {
                                if let Some(id) = popup.comment_id {
                                    this.editor.run("unsetComment", &json!({"id": id}));
                                    this.set_status("Private note removed", cx);
                                }
                            }
                            window.focus(&this.focus_handle, cx);
                            this.notify_core(window, cx);
                        }),
                    ));
                }
                actions = actions.child(self.button("Cancel", false, theme).on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _: &MouseDownEvent, window, cx| {
                        this.popup = None;
                        window.focus(&this.focus_handle, cx);
                        cx.notify();
                    }),
                ));
                panel.child(actions)
            }
        }
    }

    fn block_type_label(&self) -> (String, String) {
        let doc = &self.editor.state.doc;
        let sel = self.editor.state.selection;
        let r = resolve(doc, sel.from());
        let mut heading: Option<u8> = None;
        let mut code = false;
        let mut quote = false;
        let mut list_kind: Option<&'static str> = None;
        let mut checked: Option<bool> = None;
        for d in 1..=r.depth() {
            let Some(node) = r.node(d as isize) else {
                continue;
            };
            match node.kind {
                NodeKind::Heading => heading = Some(node.level.clamp(1, 6)),
                NodeKind::CodeBlock => code = true,
                NodeKind::Blockquote => quote = true,
                NodeKind::BulletList => {
                    let has_task = node.content.iter().any(|child| child.checked.is_some());
                    list_kind = Some(if has_task { "todo" } else { "bullet" });
                }
                NodeKind::OrderedList => list_kind = Some("ordered"),
                NodeKind::ListItem => {
                    if let Some(checked_value) = node.checked {
                        checked = Some(checked_value);
                    }
                }
                _ => {}
            }
        }
        if let Some(level) = heading {
            return (format!("H{level}"), format!("Heading {level}"));
        }
        if code {
            return ("<>".to_string(), "Code block".to_string());
        }
        if checked.is_some() || list_kind == Some("todo") {
            return ("☑".to_string(), "To-do list".to_string());
        }
        if list_kind == Some("bullet") {
            return ("•".to_string(), "Bulleted list".to_string());
        }
        if list_kind == Some("ordered") {
            return ("1.".to_string(), "Numbered list".to_string());
        }
        if quote {
            return ("❞".to_string(), "Quote".to_string());
        }
        ("T".to_string(), "Text".to_string())
    }

    fn selection_window_bounds(
        &self,
        model: &RenderModel,
        from: usize,
        to: usize,
    ) -> Option<Bounds<Pixels>> {
        let geom = self.geometry.borrow();
        let mut rows: Vec<layout::Row> = Vec::new();
        let mut rects: Vec<Bounds<Pixels>> = Vec::new();
        for (&idx, bg) in geom.blocks.iter() {
            let Some(block) = model.blocks.get(idx) else {
                continue;
            };
            if let Some((lo, hi)) = block.selection_display_range(from, to) {
                if hi > lo {
                    layout::visual_rows_into(&bg.layout, &block.display, &mut rows);
                    layout::selection_rects_from_rows(
                        &rows,
                        lo,
                        hi,
                        bg.layout.line_height(),
                        &mut rects,
                    );
                }
            }
        }
        let first = rects.first().copied()?;
        let mut left = first.origin.x.as_f32();
        let mut top = first.origin.y.as_f32();
        let mut right = left + first.size.width.as_f32();
        let mut bottom = top + first.size.height.as_f32();
        for rect in rects.iter().skip(1) {
            left = left.min(rect.origin.x.as_f32());
            top = top.min(rect.origin.y.as_f32());
            right = right.max(rect.origin.x.as_f32() + rect.size.width.as_f32());
            bottom = bottom.max(rect.origin.y.as_f32() + rect.size.height.as_f32());
        }
        Some(Bounds::new(
            point(px(left), px(top)),
            size(px((right - left).max(1.)), px((bottom - top).max(1.))),
        ))
    }

    /// A lightweight floating copy of the dragged block. It reuses the block's
    /// cached `StyledText` element (same runs, stable element id) so moving the
    /// pointer only moves the wrapper; the text is not reshaped per frame.
    fn render_drag_ghost(
        &self,
        model: &RenderModel,
        theme: Theme,
        doc_rev: u64,
        zoom: f32,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let drag = self.block_drag.as_ref()?;
        if !drag.active {
            return None;
        }
        let block = model.blocks.get(drag.block)?.clone();
        let (content_origin, content_width, block_width) = {
            let geom = self.geometry.borrow();
            let cb = geom.content_bounds?;
            let block_width = geom
                .blocks
                .get(&drag.block)
                .map(|bg| bg.bounds.size.width.as_f32())
                .unwrap_or(0.0);
            (cb.origin, cb.size.width.as_f32(), block_width)
        };
        let dx = (drag.pointer.x - drag.start.x).as_f32();
        let dy = (drag.pointer.y - drag.start.y).as_f32();
        let local_left = drag.source_left + dx - content_origin.x.as_f32();
        let local_top = drag.source_top + dy - content_origin.y.as_f32();
        let available = (content_width - (drag.source_left + dx - content_origin.x.as_f32()))
            .max(80.0);
        let width = block_width.clamp(40.0, available);
        let mut ghost = div()
            .absolute()
            .left(px(local_left))
            .top(px(local_top))
            .w(px(width))
            .flex()
            .flex_row()
            .items_start()
            .text_size(px(block.font_size() * zoom))
            .text_color(theme.text);
        if matches!(
            block.kind,
            crate::model::BlockKind::PageTitle | crate::model::BlockKind::Heading(_)
        ) {
            ghost = ghost.font_weight(FontWeight::SEMIBOLD);
        }
        let body = self.body.read(cx);
        Some(ghost.child(BlockElement {
            geometry: self.geometry.clone(),
            run_cache: body.run_cache.clone(),
            doc_rev,
            instance_id: body.instance_id,
            index: drag.block,
            block,
            theme,
            zoom,
            ghost: true,
        }))
    }

    fn render_floating_overlay(
        &self,
        model: &RenderModel,
        theme: Theme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        if !self.editable || !self.focus_handle.is_focused(window) {
            return None;
        }
        if self.block_selected.is_some() {
            if self.block_actions_open {
                return self.render_block_menu(theme, cx);
            }
            return None;
        }
        if !self.toolbar_enabled {
            return None;
        }
        let info = self.editor.selection_info();
        if info.empty || info.red_only {
            return None;
        }
        let sel = self.selection_window_bounds(model, info.from, info.to)?;
        let content = self.geometry.borrow().content_bounds?;
        let panel_w = 276.0f32;
        let base_h = if self.block_menu_open { 344.0 } else { 104.0 };
        let popup_gap = if self.popup.is_some() { 6.0 } else { 0.0 };
        let popup_h = match self.popup.as_ref().map(|p| p.kind) {
            Some(PopupKind::Help) => 196.0,
            Some(_) => 118.0,
            None => 0.0,
        };
        let total_h = base_h + popup_gap + popup_h;
        let margin = 8.0f32;
        let min_x = content.origin.x.as_f32() + margin;
        let max_x =
            (content.origin.x.as_f32() + content.size.width.as_f32() - panel_w - margin).max(min_x);
        let center = sel.origin.x.as_f32() + sel.size.width.as_f32() * 0.5;
        let x = (center - panel_w * 0.5).clamp(min_x, max_x);
        let min_y = content.origin.y.as_f32() + margin;
        let max_y = (content.origin.y.as_f32() + content.size.height.as_f32() - total_h - margin)
            .max(min_y);
        let above = sel.origin.y.as_f32() - margin - total_h;
        let below = sel.origin.y.as_f32() + sel.size.height.as_f32() + margin;
        let y = (if above >= min_y { above } else { below }).clamp(min_y, max_y);
        let mut wrap = div()
            .absolute()
            .left(px(x - content.origin.x.as_f32()))
            .top(px(y - content.origin.y.as_f32()))
            .w(px(panel_w))
            .flex()
            .flex_col()
            .gap(px(6.))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|_, _, _, cx| cx.stop_propagation()),
            );
        wrap = wrap.child(self.render_toolbar(&info, theme, cx));
        if let Some(popup) = self.popup.as_ref() {
            wrap = wrap.child(self.render_popup(popup, theme, cx));
        }
        Some(wrap)
    }

    fn menu_row(glyph: &str, label: &str, hint: &str, theme: Theme) -> Div {
        let mut row = div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(8.))
            .px(px(6.))
            .h(px(28.))
            .rounded_md()
            .text_color(theme.ui_fg)
            .hover(|s| s.bg(theme.ui_hover))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_center()
                    .w(px(20.))
                    .h(px(20.))
                    .rounded_sm()
                    .bg(theme.ui_hover)
                    .text_size(px(10.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(theme.ui_muted)
                    .child(glyph.to_string()),
            )
            .child(
                div()
                    .flex_1()
                    .font_weight(FontWeight::MEDIUM)
                    .child(label.to_string()),
            );
        if !hint.is_empty() {
            row = row.child(
                div()
                    .text_size(px(10.5))
                    .text_color(theme.ui_muted)
                    .child(hint.to_string()),
            );
        }
        row
    }

    /// Dedicated Notion-style block menu anchored to the selected block.
    /// Opened by clicking the six-dot block grip.
    fn render_block_menu(&self, theme: Theme, cx: &mut Context<Self>) -> Option<Div> {
        let block_idx = self.block_selected?;
        let (block_bounds, content) = {
            let geom = self.geometry.borrow();
            let block_bounds = geom.blocks.get(&block_idx)?.bounds;
            let content = geom.content_bounds?;
            (block_bounds, content)
        };
        let panel_w = 284.0f32;
        let action_h = 28.0f32;
        let turn_h = 26.0f32;
        let label_h = 22.0f32;
        let panel_h = 8.0 + 7.0 * action_h + 1.0 + label_h + 9.0 * turn_h + 8.0;
        let margin = 8.0f32;
        let min_x = content.origin.x.as_f32() + margin;
        let max_x =
            (content.origin.x.as_f32() + content.size.width.as_f32() - panel_w - margin)
                .max(min_x);
        let x = (block_bounds.origin.x.as_f32() - 12.0).clamp(min_x, max_x);
        let min_y = content.origin.y.as_f32() + margin;
        let max_y = (content.origin.y.as_f32() + content.size.height.as_f32()
            - panel_h
            - margin)
            .max(min_y);
        let block_top = block_bounds.origin.y.as_f32();
        let block_bottom = block_top + block_bounds.size.height.as_f32();
        let content_bottom = content.origin.y.as_f32() + content.size.height.as_f32();
        let below = block_bottom + 4.0;
        let above = block_top - panel_h - 4.0;
        let y = if below <= content_bottom - margin {
            below
        } else if above >= min_y {
            above
        } else {
            min_y
        };
        let y = y.clamp(min_y, max_y);

        let mut panel = div()
            .absolute()
            .left(px(x - content.origin.x.as_f32()))
            .top(px(y - content.origin.y.as_f32()))
            .w(px(panel_w))
            .flex()
            .flex_col()
            .gap(px(1.))
            .p(px(4.))
            .border_1()
            .border_color(theme.ui_border)
            .rounded_md()
            .bg(theme.ui_bg)
            .text_color(theme.ui_fg)
            .text_size(px(12.5))
            .shadow(vec![
                gpui::BoxShadow::new(px(4.), px(8.), gpui::hsla(0., 0., 0., 0.16))
                    .blur_radius(px(24.)),
                gpui::BoxShadow::new(px(0.), px(1.), gpui::hsla(0., 0., 0., 0.10))
                    .blur_radius(px(3.)),
            ])
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|_, _, _, cx| cx.stop_propagation()),
            );

        for (glyph, label, hint, action) in [
            ("⧉", "Duplicate", "Ctrl+D", "duplicate"),
            ("C", "Copy", "Ctrl+C", "copy"),
            ("X", "Cut", "Ctrl+X", "cut"),
            ("V", "Paste below", "Ctrl+V", "paste"),
            ("↑", "Move up", "Alt+↑", "up"),
            ("↓", "Move down", "Alt+↓", "down"),
            ("×", "Delete", "Del", "delete"),
        ] {
            let action = action.to_string();
            let row = Self::menu_row(glyph, label, hint, theme).on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _: &MouseDownEvent, window, cx| match action.as_str() {
                    "duplicate" => {
                        this.duplicate_selected_block(window, cx);
                    }
                    "copy" => {
                        this.copy_selected_block(cx);
                        this.block_actions_open = false;
                        cx.notify();
                    }
                    "cut" => {
                        if this.copy_selected_block(cx) {
                            this.delete_selected_block(window, cx);
                        }
                    }
                    "paste" => {
                        this.paste_selected_block_after(window, cx);
                    }
                    "up" => {
                        this.move_selected_block(-1, window, cx);
                    }
                    "down" => {
                        this.move_selected_block(1, window, cx);
                    }
                    "delete" => {
                        this.delete_selected_block(window, cx);
                    }
                    _ => {}
                }),
            );
            panel = panel.child(row);
        }

        panel = panel.child(div().mx(px(4.)).my(px(2.)).h(px(1.)).bg(theme.ui_border));
        panel = panel.child(
            div()
                .px(px(8.))
                .pt(px(2.))
                .pb(px(2.))
                .text_size(px(10.5))
                .font_weight(FontWeight::MEDIUM)
                .text_color(theme.ui_muted)
                .child("Turn into"),
        );
        for (glyph, label, kind) in [
            ("T", "Text", "paragraph"),
            ("H1", "Heading 1", "heading1"),
            ("H2", "Heading 2", "heading2"),
            ("H3", "Heading 3", "heading3"),
            ("•", "Bulleted list", "bulletList"),
            ("1.", "Numbered list", "orderedList"),
            ("☑", "To-do list", "taskList"),
            ("❞", "Quote", "blockquote"),
            ("<>", "Code block", "codeBlock"),
        ] {
            let kind = kind.to_string();
            let row = Self::menu_row(glyph, label, "", theme).h(px(turn_h)).on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _: &MouseDownEvent, window, cx| {
                    this.turn_into_selected_block(kind.clone(), window, cx);
                }),
            );
            panel = panel.child(row);
        }
        Some(panel)
    }

    fn render_toolbar(
        &self,
        info: &notion_md_core::SelectionInfo,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> Div {
        let editable = self.editable;
        let mut panel = div()
            .flex()
            .flex_col()
            .gap(px(2.))
            .p(px(4.))
            .w_full()
            .border_1()
            .border_color(theme.ui_border)
            .rounded_md()
            .bg(theme.ui_bg)
            .text_color(theme.ui_fg)
            .text_size(px(12.5))
            .shadow(vec![
                gpui::BoxShadow::new(px(4.), px(8.), gpui::hsla(0., 0., 0., 0.16))
                    .blur_radius(px(24.)),
                gpui::BoxShadow::new(px(0.), px(1.), gpui::hsla(0., 0., 0., 0.10))
                    .blur_radius(px(3.)),
            ]);

        if info.red_only || !editable {
            let note = if !editable {
                "Read-only: copy the text."
            } else {
                "Read-only original. Copy it, or restore it to edit."
            };
            panel = panel.child(
                div()
                    .px(px(6.))
                    .py(px(4.))
                    .text_color(theme.ui_muted)
                    .child(note),
            );
        } else {
            let (glyph, label) = self.block_type_label();
            let arrow = if self.block_menu_open { "⌄" } else { "›" };
            panel = panel.child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .w_full()
                    .px(px(6.))
                    .py(px(3.))
                    .rounded_md()
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(10.))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .w(px(20.))
                                    .h(px(18.))
                                    .rounded_sm()
                                    .bg(theme.ui_hover)
                                    .text_size(px(10.))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(theme.ui_muted)
                                    .child(glyph),
                            )
                            .child(div().font_weight(FontWeight::MEDIUM).child(label)),
                    )
                    .child(div().text_color(theme.ui_muted).child(arrow))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _: &MouseDownEvent, _, cx| {
                            this.block_menu_open = !this.block_menu_open;
                            cx.notify();
                        }),
                    ),
            );
            if self.block_menu_open {
                panel = panel.child(div().mx(px(4.)).h(px(1.)).bg(theme.ui_border));
                for (menu_glyph, menu_label, arg) in [
                    ("T", "Text", "paragraph"),
                    ("H1", "Heading 1", "heading1"),
                    ("H2", "Heading 2", "heading2"),
                    ("H3", "Heading 3", "heading3"),
                    ("•", "Bulleted list", "bulletList"),
                    ("1.", "Numbered list", "orderedList"),
                    ("☑", "To-do list", "taskList"),
                    ("❞", "Quote", "blockquote"),
                    ("<>", "Code block", "codeBlock"),
                ] {
                    let arg = arg.to_string();
                    panel = panel.child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(8.))
                            .px(px(6.))
                            .py(px(3.))
                            .rounded_md()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .w(px(22.))
                                    .h(px(20.))
                                    .rounded_sm()
                                    .bg(theme.ui_hover)
                                    .text_size(px(10.))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(theme.ui_muted)
                                    .child(menu_glyph),
                            )
                            .child(menu_label)
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, _: &MouseDownEvent, window, cx| {
                                    this.block_menu_open = false;
                                    this.ui_run("turnInto", Value::String(arg.clone()), window, cx);
                                }),
                            ),
                    );
                }
                panel = panel.child(div().mx(px(4.)).h(px(1.)).bg(theme.ui_border));
            }

            // Inline formatting row: eight evenly spaced icon columns.
            let mut inline_row = div().flex().flex_row().items_center().w_full().gap(px(0.));
            for (button_label, command) in [
                ("B", "toggleBold"),
                ("I", "toggleItalic"),
                ("U", "toggleUnderline"),
                ("Tx", "clearFormatting"),
                ("Link", "openLink"),
                ("S", "toggleStrike"),
                ("</>", "toggleCode"),
                ("√x", "openEquation"),
            ] {
                let command = command.to_string();
                let glyph: Div = match button_label {
                    "B" => div().font_weight(FontWeight::BOLD).child("B"),
                    "I" => div().italic().child("I"),
                    "U" => div().underline().child("U"),
                    "Tx" => div().text_size(px(10.)).child("Tx"),
                    "Link" => div().text_size(px(12.)).child("🔗"),
                    "S" => div().line_through().child("S"),
                    "</>" => div().text_size(px(10.)).child("</>"),
                    _ => div().text_size(px(12.)).child("√x"),
                };
                let button = div()
                    .flex()
                    .flex_1()
                    .items_center()
                    .justify_center()
                    .h(px(26.))
                    .rounded_sm()
                    .text_size(px(13.))
                    .text_color(theme.ui_fg)
                    .child(glyph)
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _: &MouseDownEvent, window, cx| {
                            match command.as_str() {
                                "openLink" => this.ui_open(PopupKind::Link, window, cx),
                                "openEquation" => this.ui_open(PopupKind::Equation, window, cx),
                                other => this.ui_run(other, Value::Null, window, cx),
                            };
                        }),
                    );
                inline_row = inline_row.child(button);
            }
            panel = panel.child(inline_row);

            let mut extra_row = div().flex().flex_row().items_center().w_full().gap(px(0.));
            for (action, label) in [
                ("color", "Colour"),
                ("highlight", "Highlight"),
                ("comment", "Comment"),
                ("help", "Help"),
            ] {
                let action = action.to_string();
                let button = div()
                    .flex()
                    .flex_1()
                    .items_center()
                    .justify_center()
                    .h(px(24.))
                    .rounded_sm()
                    .text_size(px(11.))
                    .text_color(if action == "help" {
                        theme.ui_muted
                    } else {
                        theme.ui_fg
                    })
                    .child(label)
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _: &MouseDownEvent, window, cx| {
                            let kind = match action.as_str() {
                                "color" => PopupKind::Color,
                                "highlight" => PopupKind::Highlight,
                                "comment" => PopupKind::Comment,
                                _ => PopupKind::Help,
                            };
                            this.ui_open(kind, window, cx);
                        }),
                    );
                extra_row = extra_row.child(button);
            }
            panel = panel.child(extra_row);
        }

        if info.has_removed {
            panel = panel.child(div().mx(px(4.)).h(px(1.)).bg(theme.ui_border));
            panel = panel.child(
                div()
                    .px(px(6.))
                    .text_color(theme.ui_muted)
                    .text_size(px(11.))
                    .child(if info.red_only {
                        "Read-only original."
                    } else {
                        "Includes original text."
                    }),
            );
            let mut removed_row = div().flex().flex_row().items_center().gap(px(2.));
            for (button_label, action) in [
                ("Copy", "copy"),
                ("Restore", "restore"),
                ("Restore all", "restoreAll"),
            ] {
                if !editable && action != "copy" {
                    continue;
                }
                let action = action.to_string();
                let button = div()
                    .flex()
                    .items_center()
                    .px(px(8.))
                    .h(px(28.))
                    .rounded_md()
                    .text_size(px(12.))
                    .child(button_label)
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _: &MouseDownEvent, window, cx| {
                            match action.as_str() {
                                "copy" => {
                                    this.on_copy(cx);
                                    this.set_status("Copied", cx);
                                    cx.notify();
                                }
                                "restore" => {
                                    this.ui_run("restoreRemoved", Value::Null, window, cx);
                                    this.set_status("Original text restored", cx);
                                }
                                _ => {
                                    this.ui_run("restoreAllRemoved", Value::Null, window, cx);
                                    this.set_status("All original text restored", cx);
                                }
                            }
                        }),
                    );
                removed_row = removed_row.child(button);
            }
            panel = panel.child(removed_row);
        }
        panel
    }

    fn render_table_bar(&self, theme: Theme, cx: &mut Context<Self>) -> Div {
        let mut bar = div()
            .flex()
            .flex_row()
            .flex_wrap()
            .items_center()
            .gap(px(4.))
            .px(px(10.))
            .py(px(5.))
            .border_b_1()
            .border_color(theme.ui_border)
            .bg(theme.ui_bg)
            .text_color(theme.ui_fg)
            .text_size(px(12.));
        let buttons: [(&str, &str, Option<Value>); 10] = [
            ("↑ Row", "addRowBefore", None),
            ("↓ Row", "addRowAfter", None),
            ("− Row", "deleteRow", None),
            ("← Col", "addColumnBefore", None),
            ("→ Col", "addColumnAfter", None),
            ("− Col", "deleteColumn", None),
            ("L", "setCellAlign", Some(json!({"align": "left"}))),
            ("C", "setCellAlign", Some(json!({"align": "center"}))),
            ("R", "setCellAlign", Some(json!({"align": "right"}))),
            ("Delete table", "deleteTable", None),
        ];
        for (label, command, arg) in buttons {
            let command = command.to_string();
            let arg = arg.clone().unwrap_or(Value::Null);
            bar = bar.child(self.button(label, false, theme).on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _: &MouseDownEvent, window, cx| {
                    this.ui_run(&command, arg.clone(), window, cx);
                }),
            ));
        }
        bar
    }
}

impl gpui::EventEmitter<EditorEvent> for EditorView {}

impl Focusable for EditorView {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

fn chunk_entry_range(model: &RenderModel, range: &Range<usize>) -> Option<Range<usize>> {
    if range.start > range.end || range.end > model.chunks.len() {
        return None;
    }
    if range.start == range.end {
        let at = if range.start < model.chunks.len() {
            model.chunks[range.start].entry_start
        } else {
            model.entries.len()
        };
        Some(at..at)
    } else {
        Some(model.chunks[range.start].entry_start..model.chunks[range.end - 1].entry_end)
    }
}

fn remap_scrolled_item(
    item_ix: usize,
    old_entries: Option<&Range<usize>>,
    new_entries: Option<&Range<usize>>,
    new_len: usize,
) -> usize {
    let mapped = match (old_entries, new_entries) {
        (Some(old), Some(new)) => {
            if item_ix < old.start {
                item_ix
            } else if item_ix < old.end {
                // The anchor sat inside the replaced range (e.g. editing one
                // item inside a single top-level list chunk): keep the same
                // relative item when possible, clamped to the new range.
                let rel = item_ix - old.start;
                if new.is_empty() {
                    new.start
                } else {
                    new.start + rel.min(new.len() - 1)
                }
            } else {
                item_ix - old.len() + new.len()
            }
        }
        _ => item_ix,
    };
    mapped.min(new_len.saturating_sub(1))
}

fn sync_list_state(
    list_state: &ListState,
    previous: Option<&RenderModel>,
    next: &RenderModel,
    change: Option<(Range<usize>, Range<usize>)>,
) {
    let before = list_state.logical_scroll_top();
    let had_scroll = before.item_ix > 0 || before.offset_in_item > px(0.);

    let Some((previous, (old_range, new_range))) = previous.zip(change) else {
        list_state.reset(next.entries.len());
        if had_scroll {
            let ix = before.item_ix.min(next.entries.len().saturating_sub(1));
            list_state.scroll_to(ListOffset {
                item_ix: ix,
                offset_in_item: before.offset_in_item,
            });
        }
        return;
    };
    let old_entries = if old_range.end <= previous.chunks.len() {
        chunk_entry_range(previous, &old_range)
    } else {
        None
    };
    let new_entries = if new_range.end <= next.chunks.len() {
        chunk_entry_range(next, &new_range)
    } else {
        None
    };
    let valid = old_range.start <= old_range.end
        && old_range.end <= previous.chunks.len()
        && new_range.start <= new_range.end
        && new_range.end <= next.chunks.len()
        && old_range.start == new_range.start
        && previous.chunks.len() - old_range.end == next.chunks.len() - new_range.end;
    match valid {
        true if old_entries.is_some() && new_entries.is_some() => {
            let old_p = old_entries.as_ref().unwrap();
            let new_p = new_entries.as_ref().unwrap();
            list_state.splice(old_p.clone(), new_p.len());
            if had_scroll {
                let ix = remap_scrolled_item(
                    before.item_ix,
                    Some(old_p),
                    Some(new_p),
                    next.entries.len(),
                );
                list_state.scroll_to(ListOffset {
                    item_ix: ix,
                    offset_in_item: before.offset_in_item,
                });
            }
        }
        _ => {
            list_state.reset(next.entries.len());
            if had_scroll {
                let ix = remap_scrolled_item(
                    before.item_ix,
                    old_entries.as_ref(),
                    new_entries.as_ref(),
                    next.entries.len(),
                );
                list_state.scroll_to(ListOffset {
                    item_ix: ix,
                    offset_in_item: before.offset_in_item,
                });
            }
        }
    }
}

fn entry_index_for_block(model: &RenderModel, block_idx: usize) -> Option<usize> {
    model.entries.iter().position(|entry| match entry {
        RenderEntry::Block { index, .. } => *index == block_idx,
        RenderEntry::TableRow { cells, .. } => cells.contains(&block_idx),
        RenderEntry::Hr { .. } => false,
    })
}

fn is_in_table(doc: &notion_md_core::Node, pos: usize) -> bool {
    let r = resolve(doc, pos);
    for d in 1..=r.depth() {
        if let Some(node) = r.node(d as isize) {
            if matches!(
                node.kind,
                NodeKind::Table | NodeKind::TableRow | NodeKind::TableCell | NodeKind::TableHeader
            ) {
                return true;
            }
        }
    }
    false
}

impl Render for EditorView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = self.resolved_theme(window);
        let model_rc = self.render_model();
        let rev = self.editor.doc_revision();
        self.sync_body(&model_rc, rev, theme, cx);
        let model: &RenderModel = &model_rc;
        let body_text_color = body_cache_key_color(theme.text, self.body_key_flip);
        let editable = self.editable;

        let mut root = div()
            .relative()
            .flex()
            .flex_col()
            .size_full()
            .bg(theme.bg)
            .text_color(theme.text)
            .text_size(px(BASE_FONT_SIZE * self.zoom))
            .font_family("Segoe UI");

        if editable {
            root = root
                .key_context(KEY_CONTEXT)
                .track_focus(&self.focus_handle)
                .on_action(
                    cx.listener(|this, _: &Backspace, window, cx| this.on_backspace(window, cx)),
                )
                .on_action(cx.listener(|this, _: &Delete, window, cx| this.on_delete(window, cx)))
                .on_action(cx.listener(|this, _: &DeleteWordBackward, window, cx| {
                    this.on_delete_word(false, window, cx)
                }))
                .on_action(cx.listener(|this, _: &DeleteWordForward, window, cx| {
                    this.on_delete_word(true, window, cx)
                }))
                .on_action(cx.listener(|this, _: &Enter, window, cx| this.on_enter(window, cx)))
                .on_action(
                    cx.listener(|this, _: &HardBreak, window, cx| this.on_hard_break(window, cx)),
                )
                .on_action(cx.listener(|this, _: &Tab, window, cx| this.on_tab(false, window, cx)))
                .on_action(
                    cx.listener(|this, _: &BackTab, window, cx| this.on_tab(true, window, cx)),
                )
                .on_action(cx.listener(|this, _: &Escape, window, cx| this.on_escape(window, cx)))
                .on_action(cx.listener(|this, _: &MoveLeft, window, cx| {
                    this.move_horizontal(false, false, window, cx)
                }))
                .on_action(cx.listener(|this, _: &MoveRight, window, cx| {
                    this.move_horizontal(true, false, window, cx)
                }))
                .on_action(cx.listener(|this, _: &MoveWordLeft, window, cx| {
                    this.move_word(false, false, window, cx)
                }))
                .on_action(cx.listener(|this, _: &MoveWordRight, window, cx| {
                    this.move_word(true, false, window, cx)
                }))
                .on_action(cx.listener(|this, _: &MoveDocumentStart, window, cx| {
                    this.move_document(false, false, window, cx)
                }))
                .on_action(cx.listener(|this, _: &MoveDocumentEnd, window, cx| {
                    this.move_document(true, false, window, cx)
                }))
                .on_action(cx.listener(|this, _: &SelectLeft, window, cx| {
                    this.move_horizontal(false, true, window, cx)
                }))
                .on_action(cx.listener(|this, _: &SelectRight, window, cx| {
                    this.move_horizontal(true, true, window, cx)
                }))
                .on_action(cx.listener(|this, _: &SelectWordLeft, window, cx| {
                    this.move_word(false, true, window, cx)
                }))
                .on_action(cx.listener(|this, _: &SelectWordRight, window, cx| {
                    this.move_word(true, true, window, cx)
                }))
                .on_action(cx.listener(|this, _: &SelectDocumentStart, window, cx| {
                    this.move_document(false, true, window, cx)
                }))
                .on_action(cx.listener(|this, _: &SelectDocumentEnd, window, cx| {
                    this.move_document(true, true, window, cx)
                }))
                .on_action(cx.listener(|this, _: &MoveUp, window, cx| {
                    if this.slash_open {
                        if !this.slash_items.is_empty() {
                            this.slash_active = (this.slash_active + this.slash_items.len() - 1)
                                % this.slash_items.len();
                        }
                        cx.notify();
                    } else {
                        this.move_vertical(false, false, window, cx)
                    }
                }))
                .on_action(cx.listener(|this, _: &MoveDown, window, cx| {
                    if this.slash_open {
                        if !this.slash_items.is_empty() {
                            this.slash_active = (this.slash_active + 1) % this.slash_items.len();
                        }
                        cx.notify();
                    } else {
                        this.move_vertical(true, false, window, cx)
                    }
                }))
                .on_action(cx.listener(|this, _: &SelectUp, window, cx| {
                    this.move_vertical(false, true, window, cx)
                }))
                .on_action(cx.listener(|this, _: &SelectDown, window, cx| {
                    this.move_vertical(true, true, window, cx)
                }))
                .on_action(cx.listener(|this, _: &MoveBlockUp, window, cx| {
                    this.move_block(-1, window, cx)
                }))
                .on_action(cx.listener(|this, _: &MoveBlockDown, window, cx| {
                    this.move_block(1, window, cx)
                }))
                .on_action(cx.listener(|this, _: &DuplicateBlock, window, cx| {
                    this.on_duplicate_block(window, cx)
                }))
                .on_action(cx.listener(|this, _: &Home, window, cx| {
                    this.move_home_end(false, false, window, cx)
                }))
                .on_action(cx.listener(|this, _: &End, window, cx| {
                    this.move_home_end(true, false, window, cx)
                }))
                .on_action(cx.listener(|this, _: &SelectHome, window, cx| {
                    this.move_home_end(false, true, window, cx)
                }))
                .on_action(cx.listener(|this, _: &SelectEnd, window, cx| {
                    this.move_home_end(true, true, window, cx)
                }))
                .on_action(cx.listener(|this, _: &SelectAll, window, cx| {
                    let model = this.render_model();
                    if let (Some(first), Some(last)) = (model.blocks.first(), model.blocks.last()) {
                        let from = first.content_start;
                        let to = last.content_start + last.content_size;
                        this.editor.set_selection(from, to);
                    }
                    this.after_navigation(window, cx);
                }))
                .on_action(cx.listener(|this, _: &CopyText, _window, cx| this.on_copy(cx)))
                .on_action(cx.listener(|this, _: &CutText, window, cx| this.on_cut(window, cx)))
                .on_action(cx.listener(|this, _: &PasteText, window, cx| this.on_paste(window, cx)))
                .on_action(cx.listener(|this, _: &Undo, window, cx| this.on_undo(window, cx)))
                .on_action(cx.listener(|this, _: &Redo, window, cx| this.on_redo(window, cx)))
                .on_action(cx.listener(|this, _: &ParagraphBlock, window, cx| {
                    this.ui_run("turnInto", Value::String("paragraph".into()), window, cx)
                }))
                .on_action(cx.listener(|this, _: &Heading1, window, cx| {
                    this.ui_run("turnInto", Value::String("heading1".into()), window, cx)
                }))
                .on_action(cx.listener(|this, _: &Heading2, window, cx| {
                    this.ui_run("turnInto", Value::String("heading2".into()), window, cx)
                }))
                .on_action(cx.listener(|this, _: &Heading3, window, cx| {
                    this.ui_run("turnInto", Value::String("heading3".into()), window, cx)
                }))
                .on_action(cx.listener(|this, _: &TodoBlock, window, cx| {
                    this.ui_run("turnInto", Value::String("taskList".into()), window, cx)
                }))
                .on_action(cx.listener(|this, _: &BulletListBlock, window, cx| {
                    this.ui_run("turnInto", Value::String("bulletList".into()), window, cx)
                }))
                .on_action(cx.listener(|this, _: &OrderedListBlock, window, cx| {
                    this.ui_run("turnInto", Value::String("orderedList".into()), window, cx)
                }))
                .on_action(cx.listener(|this, _: &CodeBlock, window, cx| {
                    this.ui_run("turnInto", Value::String("codeBlock".into()), window, cx)
                }))
                .on_action(cx.listener(|this, _: &ToggleBold, window, cx| {
                    this.on_toggle_mark("toggleBold", window, cx)
                }))
                .on_action(cx.listener(|this, _: &ToggleItalic, window, cx| {
                    this.on_toggle_mark("toggleItalic", window, cx)
                }))
                .on_action(cx.listener(|this, _: &ToggleUnderline, window, cx| {
                    this.on_toggle_mark("toggleUnderline", window, cx)
                }))
                .on_action(cx.listener(|this, _: &ToggleStrike, window, cx| {
                    this.on_toggle_mark("toggleStrike", window, cx)
                }))
                .on_action(cx.listener(|this, _: &ToggleCode, window, cx| {
                    this.on_toggle_mark("toggleCode", window, cx)
                }))
                .on_action(
                    cx.listener(|this, _: &OpenLink, window, cx| this.on_open_link(window, cx)),
                )
                .on_action(
                    cx.listener(|this, _: &OpenComment, window, cx| {
                        this.on_open_comment(window, cx)
                    }),
                )
                .on_action(cx.listener(|this, _: &Save, window, cx| this.on_save(window, cx)))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, event: &MouseDownEvent, window, cx| {
                        this.on_mouse_down(event, window, cx)
                    }),
                )
                .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, window, cx| {
                    this.on_mouse_move(event, window, cx)
                }))
                .on_mouse_up(
                    MouseButton::Left,
                    cx.listener(|this, event: &MouseUpEvent, window, cx| {
                        this.on_mouse_up(event, window, cx)
                    }),
                );
        }

        for bar in self.render_header_bars(model, theme, cx) {
            root = root.child(bar);
        }

        let mut content_area = div()
            .relative()
            .flex()
            .flex_col()
            .flex_1()
            .min_h(px(0.))
            .w_full()
            .overflow_hidden()
            .text_color(body_text_color)
            .child(
                self.body.clone().cached(
                    StyleRefinement::default()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .min_h(px(0.))
                        .w_full(),
                ),
            )
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full()
                    .child(SelectionOverlay {
                        editor: cx.entity().clone(),
                        model: model_rc.clone(),
                        geometry: self.geometry.clone(),
                        theme,
                        scratch_rects: self.scratch_rects.clone(),
                        scratch_rows: self.scratch_rows.clone(),
                    }),
            );
        if let Some(floating) = self.render_floating_overlay(model, theme, window, cx) {
            content_area = content_area.child(floating);
        }
        if let Some(ghost) = self.render_drag_ghost(model, theme, rev, self.zoom, cx) {
            content_area = content_area.child(ghost);
        }
        root = root.child(content_area);

        if let Some((message, _)) = self.status.as_ref() {
            root = root.child(
                div()
                    .w_full()
                    .px(px(12.))
                    .py(px(4.))
                    .border_t_1()
                    .border_color(theme.border)
                    .bg(theme.bg)
                    .text_color(theme.muted)
                    .text_size(px(12.))
                    .child(message.clone()),
            );
        }

        let _ = BG_ALPHA;

        if editable {
            root = root.child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full()
                    .child(InputCatcher {
                        editor: cx.entity().clone(),
                        focus_handle: self.focus_handle.clone(),
                    }),
            );
        }
        root
    }
}

// ---------------------------------------------------------------------------
// Entry rendering used by the virtualized body list
// ---------------------------------------------------------------------------

fn render_entry_element(
    entry: &RenderEntry,
    model: &RenderModel,
    theme: Theme,
    geometry: &Rc<RefCell<Geometry>>,
    run_cache: &Rc<RefCell<RunCache>>,
    instance_id: usize,
    doc_rev: u64,
    zoom: f32,
    active_changed: Option<usize>,
) -> AnyElement {
    match entry {
        RenderEntry::Block { index, .. } => render_block_wrapper_element(
            *index,
            model,
            theme,
            geometry,
            run_cache,
            instance_id,
            doc_rev,
            zoom,
            active_changed,
        )
        .into_any(),
        RenderEntry::Hr {
            row_kind,
            quote_depth,
            ..
        } => {
            let mut wrap = div().w_full().py(px(6. * zoom)).pl(px(*quote_depth as f32 * 14.0 * zoom));
            if *row_kind == RowKind::Removed {
                wrap = wrap.opacity(0.4);
            }
            wrap.child(div().w_full().h(px(1.)).bg(theme.border))
                .into_any()
        }
        RenderEntry::TableRow {
            cells,
            header,
            quote_depth,
            ..
        } => {
            let mut row = div()
                .w_full()
                .flex()
                .flex_row()
                .border_1()
                .border_color(theme.border)
                .pl(px(*quote_depth as f32 * 14.0 * zoom));
            for cell_idx in cells {
                let block = &model.blocks[*cell_idx];
                let mut cell = div()
                    .flex_1()
                    .min_w(px(40. * zoom))
                    .border_r_1()
                    .border_color(theme.border)
                    .px(px(8. * zoom))
                    .py(px(4. * zoom))
                    .text_size(px(block.font_size() * zoom))
                    .text_color(theme.text);
                if *header {
                    cell = cell.bg(theme.code);
                } else if let Some((_, col)) = block.table_cell {
                    // Column alignment shown in the cell content.
                    let _ = col;
                }
                if block.row_kind == RowKind::Added {
                    cell = cell.bg(theme.added_tint());
                }
                if block.row_kind == RowKind::Removed {
                    cell = cell.bg(theme.removed_tint());
                }
                cell = cell.child(BlockElement {
                    geometry: geometry.clone(),
                    run_cache: run_cache.clone(),
                    doc_rev,
                    instance_id,
                    index: *cell_idx,
                    block: block.clone(),
                    theme,
                    zoom,
                    ghost: false,
                });
                row = row.child(cell);
            }
            row.into_any()
        }
    }
}

fn render_block_wrapper_element(
    index: usize,
    model: &RenderModel,
    theme: Theme,
    geometry: &Rc<RefCell<Geometry>>,
    run_cache: &Rc<RefCell<RunCache>>,
    instance_id: usize,
    doc_rev: u64,
    zoom: f32,
    active_changed: Option<usize>,
) -> Div {
    let block = &model.blocks[index];
    let mut wrapper = div()
        .w_full()
        .flex()
        .flex_row()
        .items_start()
        .pl(px((block.indent + block.quote_depth as f32 * 14.0) * zoom))
        .pr(px(4. * zoom))
        .pb(px(6. * zoom))
        .text_size(px(block.font_size() * zoom))
        .text_color(theme.text);
    if block.quote_depth > 0 {
        wrapper = wrapper
            .border_l_3()
            .border_color(theme.border)
            .pl(px((block.indent + block.quote_depth as f32 * 14.0 + 6.) * zoom));
    }
    match block.kind {
        crate::model::BlockKind::PageTitle => {
            wrapper = wrapper.pt(px(12. * zoom)).pb(px(10. * zoom)).font_weight(FontWeight::SEMIBOLD);
        }
        crate::model::BlockKind::Heading(level) => {
            let first = matches!(
                model.entries.first(),
                Some(RenderEntry::Block { index: first, .. }) if *first == index
            );
            wrapper = wrapper.font_weight(FontWeight::SEMIBOLD);
            wrapper = if first {
                wrapper.pt(px(4. * zoom))
            } else {
                match level {
                    1 => wrapper.pt(px(18. * zoom)),
                    2 => wrapper.pt(px(14. * zoom)),
                    3 => wrapper.pt(px(10. * zoom)),
                    _ => wrapper,
                }
            };
        }
        crate::model::BlockKind::CodeBlock => {
            wrapper = wrapper.bg(theme.code).rounded_md().py(px(6. * zoom)).px(px(4. * zoom));
        }
        crate::model::BlockKind::Paragraph => {
            if block.table_cell.is_some() {
                wrapper = wrapper.pb(px(0.));
            }
        }
    }
    if block.row_kind == RowKind::Added {
        wrapper = wrapper.bg(theme.added_tint());
    }
    if block.row_kind == RowKind::Removed {
        wrapper = wrapper.bg(theme.removed_tint());
    }
    if let Some(active_index) = active_changed {
        if active_index == index {
            wrapper = wrapper.bg(theme.selection);
        }
    }
    wrapper.child(BlockElement {
        geometry: geometry.clone(),
        run_cache: run_cache.clone(),
        doc_rev,
        instance_id,
        index,
        block: block.clone(),
        theme,
        zoom,
        ghost: false,
    })
}

// ---------------------------------------------------------------------------
// Per-block text element (StyledText; selection/caret painted by overlay)
// ---------------------------------------------------------------------------

struct BlockElement {
    geometry: Rc<RefCell<Geometry>>,
    run_cache: Rc<RefCell<RunCache>>,
    doc_rev: u64,
    instance_id: usize,
    index: usize,
    block: Rc<TextBlockModel>,
    theme: Theme,
    zoom: f32,
    ghost: bool,
}

fn body_cache_key_color(base: gpui::Hsla, flip: bool) -> gpui::Hsla {
    if !flip {
        return base;
    }
    let mut alternate = base;
    alternate.a = if base.a > 0.5 {
        (base.a - 0.0001).max(0.0)
    } else {
        (base.a + 0.0001).min(1.0)
    };
    alternate
}

fn base_text_run(base: &TextStyle, len: usize, color: gpui::Hsla) -> TextRun {
    let font = base.font();
    TextRun {
        len,
        font,
        color,
        background_color: None,
        underline: None,
        strikethrough: None,
    }
}

fn build_runs(block: &TextBlockModel, theme: &Theme, base: &TextStyle) -> Vec<TextRun> {
    let theme = *theme;
    let mut base_font = base.font();
    if matches!(block.kind, crate::model::BlockKind::PageTitle) {
        base_font.weight = FontWeight::SEMIBOLD;
    }
    let block = block;
    let mut runs: Vec<TextRun> = Vec::with_capacity(block.pieces.len().max(1));
    for piece in block.pieces.iter() {
        let len = piece.disp_end.saturating_sub(piece.disp_start);
        if len == 0 {
            continue;
        }
        let mut font = base_font.clone();
        let mut color: gpui::Hsla = base.color;
        let mut bg: Option<gpui::Hsla> = None;
        let mut underline: Option<UnderlineStyle> = None;
        let mut strike: Option<StrikethroughStyle> = None;
        let has = |kind: MarkKind| piece.marks.iter().any(|m| m.kind() == kind);
        match &piece.style {
            crate::model::PieceStyle::Prefix { checked } => {
                // Task items paint their checkbox as a shape in `BlockElement::paint`
                // over a blank prefix cell; bullets and numbers stay text.
                if checked.is_some() {
                    color.a = 0.0;
                } else {
                    color = theme.muted;
                }
            }
            crate::model::PieceStyle::Equation => {
                font.family = "Consolas".into();
                font.style = FontStyle::Italic;
                color = theme.link;
                bg = Some(theme.code);
            }
            crate::model::PieceStyle::Image => {
                font.style = FontStyle::Italic;
                color = theme.muted;
            }
            crate::model::PieceStyle::Placeholder => {
                color = if matches!(block.kind, crate::model::BlockKind::PageTitle) {
                    theme.muted
                } else {
                    theme.text
                };
            }
            crate::model::PieceStyle::HardBreak => {
                color = theme.text;
            }
            crate::model::PieceStyle::Text => {
                if matches!(block.kind, crate::model::BlockKind::CodeBlock) || has(MarkKind::Code) {
                    font.family = "Consolas".into();
                    if has(MarkKind::Code) {
                        bg = Some(theme.code);
                    }
                }
                if has(MarkKind::Strong) {
                    font.weight = FontWeight::BOLD;
                }
                if has(MarkKind::Em) {
                    font.style = FontStyle::Italic;
                }
                if has(MarkKind::Underline) {
                    underline = Some(UnderlineStyle {
                        thickness: px(1.),
                        color: Some(color),
                        wavy: false,
                    });
                }
                if has(MarkKind::Strike) {
                    strike = Some(StrikethroughStyle {
                        thickness: px(1.),
                        color: Some(color),
                    });
                }
                if let Some(Mark::Color { color: Some(c) }) =
                    piece.marks.iter().find(|m| m.kind() == MarkKind::Color)
                {
                    if let Some(parsed) = parse_css_color(c) {
                        color = parsed;
                    }
                }
                if let Some(Mark::Highlight { color: Some(c) }) =
                    piece.marks.iter().find(|m| m.kind() == MarkKind::Highlight)
                {
                    bg = Some(
                        parse_css_color(c).unwrap_or_else(|| parse_css_color("#fff3a3").unwrap()),
                    );
                }
                if has(MarkKind::Comment) {
                    bg = Some(theme.comment_bg());
                }
                if let Some(Mark::Link { .. }) =
                    piece.marks.iter().find(|m| m.kind() == MarkKind::Link)
                {
                    color = theme.link;
                    underline = Some(UnderlineStyle {
                        thickness: px(1.),
                        color: Some(theme.link),
                        wavy: false,
                    });
                }
                if has(MarkKind::Removed) {
                    color = theme.removed;
                    strike = Some(StrikethroughStyle {
                        thickness: px(1.),
                        color: Some(theme.removed),
                    });
                }
                if has(MarkKind::Added) {
                    color = theme.added;
                }
            }
        }
        runs.push(TextRun {
            len,
            font,
            color,
            background_color: bg,
            underline,
            strikethrough: strike,
        });
    }
    if runs.is_empty() && !block.display.is_empty() {
        runs.push(base_text_run(base, block.display.len(), theme.text));
    }
    runs
}

impl Element for BlockElement {
    type RequestLayoutState = StyledText;
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        Some(ElementId::NamedInteger(
            if self.ghost { "nm-ghost-block" } else { "nm-block" }.into(),
            ((self.instance_id as u64) << 32) | self.index as u64,
        ))
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, StyledText) {
        let base = window.text_style();
        let runs = self.run_cache.borrow_mut().runs_for(
            self.doc_rev,
            self.index,
            &self.block,
            &self.theme,
            &base,
        );
        let mut styled = StyledText::new(self.block.display.clone()).with_runs(runs);
        let (text_id, _) = styled.request_layout(id, inspector_id, window, cx);
        let mut style = Style::default();
        style.size.width = relative(1.).into();
        (window.request_layout(style, [text_id], cx), styled)
    }

    fn prepaint(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        styled: &mut StyledText,
        window: &mut Window,
        cx: &mut App,
    ) {
        styled.prepaint(id, inspector_id, bounds, &mut (), window, cx);
        if !self.ghost {
            let layout = styled.layout().clone();
            let layout_bounds = layout.bounds();
            let mut geom = self.geometry.borrow_mut();
            geom.blocks.insert(
                self.index,
                BlockGeometry {
                    layout,
                    bounds: layout_bounds,
                },
            );
        }
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        styled: &mut StyledText,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        // Selection and caret are painted by the separate overlay element,
        // which reads the geometry recorded here. Keeping them out of this
        // cached text subtree means selection/caret movement never re-renders
        // or reshapes the document blocks. (GPUI 0.3 has no public retained
        // text-layer hook, so selection is composited above the glyphs with
        // the theme's translucent fill instead of between run backgrounds and
        // foreground.)
        let layout = styled.layout();
        if let Err(error) = layout.paint_background(window, cx) {
            eprintln!("notion-md: paint_background failed: {error}");
        }
        if let Err(error) = layout.paint_foreground(window, cx) {
            eprintln!("notion-md: paint_foreground failed: {error}");
        }
        if let Some(marker) = self.block.marker {
            paint_task_checkbox(
                window,
                layout,
                &self.theme,
                marker.checked,
                self.block.font_size() * self.zoom,
            );
        }
    }
}

/// Notion's task checkbox: a rounded square painted over the blank task prefix
/// cell, filled with the accent and ticked when done, outlined otherwise.
fn paint_task_checkbox(
    window: &mut Window,
    layout: &TextLayout,
    theme: &Theme,
    checked: bool,
    font_size: f32,
) {
    let Some(start) = layout.position_for_index(0) else {
        return;
    };
    let start_x = start.x.as_f32();
    let start_y = start.y.as_f32();
    let line_height = layout.line_height().as_f32();
    // The box follows the text size and sits at the left of the prefix cell ("☑  "),
    // leaving the cell's trailing spaces as the gap before the item text.
    let s = (font_size * 1.06).round();
    let origin = point(px(start_x + 0.5), px(start_y + (line_height - s) / 2.0));
    let bounds = Bounds::new(origin, size(px(s), px(s)));
    let radius = px((s / 4.0).max(1.0));
    if checked {
        window.paint_quad(fill(bounds, theme.accent).corner_radii(Corners::all(radius)));
        let mut tick = PathBuilder::stroke(px((s * 0.11).max(1.4)));
        tick.move_to(point(
            origin.x + px(s * 0.24),
            origin.y + px(s * 0.52),
        ));
        tick.line_to(point(
            origin.x + px(s * 0.43),
            origin.y + px(s * 0.70),
        ));
        tick.line_to(point(
            origin.x + px(s * 0.77),
            origin.y + px(s * 0.30),
        ));
        if let Ok(path) = tick.build() {
            window.paint_path(path, theme.on_accent);
        }
    } else {
        let mut outline = theme.muted;
        outline.a = 0.7;
        window.paint_quad(PaintQuad {
            bounds,
            corner_radii: Corners::all(radius),
            background: gpui::transparent_black().into(),
            border_widths: Edges::all(px((s / 10.0).max(1.25))),
            border_color: outline,
            border_style: BorderStyle::Solid,
        });
    }
}

// ---------------------------------------------------------------------------
// Lightweight selection/caret overlay painted above the cached body
// ---------------------------------------------------------------------------

struct SelectionOverlay {
    editor: Entity<EditorView>,
    model: Rc<RenderModel>,
    geometry: Rc<RefCell<Geometry>>,
    theme: Theme,
    scratch_rects: Rc<RefCell<Vec<Bounds<Pixels>>>>,
    scratch_rows: Rc<RefCell<Vec<layout::Row>>>,
}

impl Element for SelectionOverlay {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let mut style = Style::default();
        style.size.width = relative(1.).into();
        style.size.height = relative(1.).into();
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        _: &mut (),
        _window: &mut Window,
        _cx: &mut App,
    ) {
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        self.geometry.borrow_mut().content_bounds = Some(bounds);
        let (from, to, head, focused, blink_on, caret_block, selected_block) = {
            let view = self.editor.read(cx);
            let selection = view.editor.state.selection;
            let focused = view.focus_handle.is_focused(window);
            let selected_block = view.block_selected;
            let caret_block = if focused && view.caret_blink_on && selected_block.is_none() {
                view.block_index_for_core(&self.model, selection.head)
            } else {
                None
            };
            (
                selection.from(),
                selection.to(),
                selection.head,
                focused,
                view.caret_blink_on,
                caret_block,
                selected_block,
            )
        };

        let mut rects = std::mem::take(&mut *self.scratch_rects.borrow_mut());
        rects.clear();
        let geom = self.geometry.borrow();

        if let Some(idx) = selected_block.filter(|_| focused) {
            if let Some(bg) = geom.blocks.get(&idx) {
                let z = {
                    let view = self.editor.read(cx);
                    view.zoom.clamp(0.5, 3.0)
                };
                let b = bg.bounds;
                let rect = Bounds::new(
                    point(b.origin.x, b.origin.y - px(2. * z)),
                    size(b.size.width, b.size.height + px(4. * z)),
                );
                let mut fill_color = self.theme.selection;
                fill_color.a = if self.theme.dark { 0.70 } else { 0.75 };
                window.paint_quad(
                    fill(rect, fill_color).corner_radii(Corners::all(px(4. * z))),
                );
            }
        }

        if from != to {
            let mut rows = std::mem::take(&mut *self.scratch_rows.borrow_mut());
            rows.clear();
            for (&idx, bg) in geom.blocks.iter() {
                let Some(block) = self.model.blocks.get(idx) else {
                    continue;
                };
                if let Some((lo, hi)) = block.selection_display_range(from, to) {
                    if hi > lo {
                        layout::visual_rows_into(&bg.layout, &block.display, &mut rows);
                        layout::selection_rects_from_rows(
                            &rows,
                            lo,
                            hi,
                            bg.layout.line_height(),
                            &mut rects,
                        );
                    }
                }
            }
            drop(geom);
            for rect in rects.drain(..) {
                window.paint_quad(fill(rect, self.theme.selection_fill()));
            }
            rows.clear();
            *self.scratch_rows.borrow_mut() = rows;
        } else if focused && blink_on {
            if let Some(idx) = caret_block {
                let blocks = &self.model.blocks;
                if let Some(block) = blocks.get(idx) {
                    if let Some(bg) = geom.blocks.get(&idx) {
                        let byte = block.caret_display_byte(head);
                        if let Some(caret) = layout::caret_bounds(
                            &bg.layout,
                            &block.display,
                            byte,
                            bg.layout.line_height(),
                        ) {
                            window.paint_quad(fill(caret, self.theme.text));
                        }
                    }
                }
            }
            drop(geom);
        } else {
            drop(geom);
        }
        *self.scratch_rects.borrow_mut() = rects;

        // Notion-style block controls: hover gutter (plus + six-dot drag handle),
        // lifted source tint and a drop insertion line while dragging.
        let (
            has_drag,
            hover_chunk,
            hover_part,
            drag_chunk,
            drag_active,
            drag_source,
            drag_target,
            zoom,
            selected_block,
        ) = {
            let view = self.editor.read(cx);
            let drag = view.block_drag.as_ref();
            let active = drag.is_some();
            (
                active,
                view.hover_chunk,
                view.hover_part,
                drag.map(|d| d.chunk),
                drag.is_some_and(|d| d.active),
                drag.map(|d| (d.source_left, d.source_top, d.source_bottom)),
                drag.and_then(|d| d.target),
                view.zoom,
                view.block_selected,
            )
        };
        let z = zoom.clamp(0.5, 3.0);
        if has_drag {
            let editor_move = self.editor.clone();
            window.on_mouse_event(move |ev: &MouseMoveEvent, phase, window, cx| {
                if phase == DispatchPhase::Capture {
                    let _ = editor_move.update(cx, |this, cx| {
                        if this.block_drag.is_some() {
                            this.on_mouse_move(ev, window, cx);
                        }
                    });
                }
            });
            let editor_up = self.editor.clone();
            window.on_mouse_event(move |ev: &MouseUpEvent, phase, window, cx| {
                if phase == DispatchPhase::Capture && ev.button == MouseButton::Left {
                    let handled = editor_up.update(cx, |this, cx| {
                        if this.block_drag.is_some() {
                            this.on_mouse_up(ev, window, cx);
                            true
                        } else {
                            false
                        }
                    });
                    if handled {
                        cx.stop_propagation();
                    }
                }
            });
        }
        let geom = self.geometry.borrow();
        let anchors = chunk_anchors(&self.model, &geom);
        if drag_active {
            if let Some((src_left, src_top, src_bottom)) = drag_source {
                let mut tint = self.theme.accent;
                tint.a = 0.10;
                let left = src_left - 58. * z;
                let top = src_top - 2. * z;
                let width = ((bounds.origin.x + bounds.size.width).as_f32() - 16. * z - left).max(80. * z);
                window.paint_quad(fill(
                    Bounds::new(
                        point(px(left), px(top)),
                        size(px(width), px(src_bottom - src_top + 8. * z)),
                    ),
                    tint,
                ));
            }
        }
        for anchor in &anchors {
            let dragged = drag_active && drag_chunk == Some(anchor.chunk);
            let selected = selected_block == Some(anchor.block);
            if hover_chunk != Some(anchor.chunk) && !dragged && !selected {
                continue;
            }
            let (plus, grip) = handle_boxes(anchor, z);
            let active_fg = self.theme.ui_fg;
            let mut muted_fg = self.theme.ui_muted;
            muted_fg.a *= 0.95;
            // Vector paths instead of paint_quad: GPUI snaps quad edges to
            // device pixels, which turns small zoom-scaled dots and strokes
            // into uneven clipped rectangles. Paths rasterize anti-aliased at
            // their real size and keep the icon shape at every zoom.
            let stroke = (1.6 * z).max(1.0);

            // Add block: a clean rounded plus that brightens on hover.
            let pc = if hover_part == Some(HandlePart::Plus) { active_fg } else { muted_fg };
            let cx0 = plus.origin.x.as_f32() + plus.size.width.as_f32() * 0.5;
            let cy0 = plus.origin.y.as_f32() + plus.size.height.as_f32() * 0.5;
            let arm = 8.5 * z;
            let mut plus_path = PathBuilder::stroke(px(stroke)).with_style(PathStyle::Stroke(
                StrokeOptions {
                    line_width: stroke,
                    line_cap: LineCap::Round,
                    line_join: LineJoin::Round,
                    miter_limit: 4.0,
                },
            ));
            plus_path.move_to(point(px(cx0 - arm * 0.5), px(cy0)));
            plus_path.line_to(point(px(cx0 + arm * 0.5), px(cy0)));
            plus_path.move_to(point(px(cx0), px(cy0 - arm * 0.5)));
            plus_path.line_to(point(px(cx0), px(cy0 + arm * 0.5)));
            if let Ok(path) = plus_path.build() {
                window.paint_path(path, pc);
            }

            // Drag handle: Notion-style 2x3 dot grip, drawn as filled vector circles.
            let gc = if hover_part == Some(HandlePart::Grip) || dragged || selected {
                active_fg
            } else {
                muted_fg
            };
            let gx = grip.origin.x.as_f32() + grip.size.width.as_f32() * 0.5;
            let gy = grip.origin.y.as_f32() + grip.size.height.as_f32() * 0.5;
            let dot = (2.6 * z).max(1.3);
            let r = dot * 0.5;
            let kappa = 0.552_284_75 * r;
            let dx = 3.4 * z;
            let dy_step = 4.2 * z;
            let mut dots = PathBuilder::fill();
            for row in [-1.0_f32, 0.0, 1.0] {
                for col in [-0.5_f32, 0.5] {
                    let x = gx + col * dx;
                    let y = gy + row * dy_step;
                    dots.move_to(point(px(x + r), px(y)));
                    dots.cubic_bezier_to(
                        point(px(x), px(y + r)),
                        point(px(x + r), px(y + kappa)),
                        point(px(x + kappa), px(y + r)),
                    );
                    dots.cubic_bezier_to(
                        point(px(x - r), px(y)),
                        point(px(x - kappa), px(y + r)),
                        point(px(x - r), px(y + kappa)),
                    );
                    dots.cubic_bezier_to(
                        point(px(x), px(y - r)),
                        point(px(x - r), px(y - kappa)),
                        point(px(x - kappa), px(y - r)),
                    );
                    dots.cubic_bezier_to(
                        point(px(x + r), px(y)),
                        point(px(x + kappa), px(y - r)),
                        point(px(x + r), px(y - kappa)),
                    );
                }
            }
            if let Ok(path) = dots.build() {
                window.paint_path(path, gc);
            }
        }
        if drag_active {
            if let Some(target) = drag_target {
                let y = if target.after {
                    target.bottom + 4. * z
                } else {
                    target.top - 4. * z
                };
                let left = target.left - 54. * z;
                let right = ((bounds.origin.x + bounds.size.width).as_f32() - 18. * z)
                    .max(left + 80. * z);
                let line_h = (2. * z).max(1.);
                let line = Bounds::new(
                    point(px(left), px(y - line_h * 0.5)),
                    size(px(right - left), px(line_h)),
                );
                window.paint_quad(
                    fill(line, self.theme.accent)
                        .corner_radii(Corners::all(px(line_h * 0.5))),
                );
                let marker = 7. * z;
                window.paint_quad(
                    fill(
                        Bounds::new(
                            point(px(left - marker * 0.5), px(y - marker * 0.5)),
                            size(px(marker), px(marker)),
                        ),
                        self.theme.accent,
                    )
                    .corner_radii(Corners::all(px(marker * 0.5))),
                );
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Focus input catcher: binds the EntityInputHandler to the focused view
// ---------------------------------------------------------------------------

struct InputCatcher {
    editor: Entity<EditorView>,
    focus_handle: FocusHandle,
}

impl Element for InputCatcher {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let mut style = Style::default();
        style.size.width = relative(1.).into();
        style.size.height = relative(1.).into();
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        _: &mut (),
        _window: &mut Window,
        _cx: &mut App,
    ) {
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        self.editor.update(cx, |view, _| {
            view.geometry.borrow_mut().root_bounds = Some(bounds);
        });
        window.handle_input(
            &self.focus_handle,
            ElementInputHandler::new(bounds, self.editor.clone()),
            cx,
        );
    }
}

// ---------------------------------------------------------------------------
// EntityInputHandler / IME
// ---------------------------------------------------------------------------

impl EntityInputHandler for EditorView {
    fn text_for_range(
        &mut self,
        range: Range<usize>,
        adjusted_range: &mut Option<Range<usize>>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<String> {
        if let Some(popup) = self.popup.as_ref() {
            let len = popup.value.encode_utf16().count();
            let start = range.start.min(len);
            let end = range.end.min(len);
            let text = utf16_slice_string(&popup.value, start, end);
            *adjusted_range = Some(start..end);
            return Some(text);
        }
        let vdoc = self.virtual_doc();
        let total = vdoc.text.encode_utf16().count();
        let start = range.start.min(total);
        let end = range.end.min(total).max(start);
        let text = utf16_slice_string(&vdoc.text, start, end);
        *adjusted_range = Some(start..end);
        Some(text)
    }

    fn selected_text_range(
        &mut self,
        _ignore_disabled_input: bool,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        if let Some(popup) = self.popup.as_ref() {
            let len = popup.value.encode_utf16().count();
            return Some(UTF16Selection {
                range: len..len,
                reversed: false,
            });
        }
        let vdoc = self.virtual_doc();
        let sel = self.editor.state.selection;
        let a = self.core_to_virtual(&vdoc, sel.anchor);
        let h = self.core_to_virtual(&vdoc, sel.head);
        Some(UTF16Selection {
            range: a.min(h)..a.max(h),
            reversed: h < a,
        })
    }

    fn marked_text_range(
        &self,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Range<usize>> {
        None
    }

    fn unmark_text(&mut self, _window: &mut Window, _cx: &mut Context<Self>) {}

    fn replace_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(popup) = self.popup.as_mut() {
            let len = popup.value.encode_utf16().count();
            let range = range.unwrap_or(len..len);
            let (start, end) = (range.start.min(len), range.end.min(len));
            let before = utf16_slice_string(&popup.value, 0, start);
            let after = utf16_slice_string(&popup.value, end, len);
            let cleaned = text.replace(['\r', '\n'], " ");
            popup.value = format!("{before}{cleaned}{after}");
            cx.notify();
            return;
        }
        let vdoc = self.virtual_doc();
        let sel = self.editor.state.selection;
        let (from, to) = match range {
            Some(r) => {
                let a = self.virtual_to_core(&vdoc, r.start);
                let b = self.virtual_to_core(&vdoc, r.end);
                (a.min(b), a.max(b))
            }
            None => (sel.from(), sel.to()),
        };
        let is_single = text.chars().count() == 1;
        if is_single {
            if !self.editor.handle_text_input(from, to, text) {
                self.editor.insert_text_raw(from, to, text);
            }
        } else if text.is_empty() {
            self.editor.delete_range_editable(from, to);
        } else if text.contains('\n') || text.contains('\r') {
            self.insert_multiline(from, to, text);
        } else {
            self.editor.insert_text_raw(from, to, text);
        }
        self.notify_core(window, cx);
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        new_text: &str,
        _new_selected_range: Option<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.replace_text_in_range(range, new_text, window, cx);
    }

    fn bounds_for_range(
        &mut self,
        range_utf16: Range<usize>,
        _element_bounds: Bounds<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        if self.popup.is_some() {
            let bounds = self.geometry.borrow().root_bounds?;
            return Some(Bounds::new(
                point(bounds.origin.x + px(12.), bounds.origin.y + px(12.)),
                size(px(2.), px(18.)),
            ));
        }
        let vdoc = self.virtual_doc();
        let core = self.virtual_to_core(&vdoc, range_utf16.start);
        self.caret_rect_for_core(&vdoc.model, core)
    }

    fn character_index_for_point(
        &mut self,
        position: Point<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<usize> {
        if self.popup.is_some() {
            return None;
        }
        let vdoc = self.virtual_doc();
        let geom = self.geometry.borrow();
        let mut best: Option<(usize, usize)> = None;
        for (&idx, bg) in geom.blocks.iter() {
            let Some(block) = vdoc.model.blocks.get(idx) else {
                continue;
            };
            if let Some(byte) = layout::hit_index(&bg.layout, &block.display, position) {
                let core = block.display_to_core(byte);
                let offset = self.core_to_virtual(&vdoc, core);
                if best.map_or(true, |(best_idx, _)| idx < best_idx) {
                    best = Some((idx, offset));
                }
            }
        }
        best.map(|(_, offset)| offset)
    }
}

fn is_word_grapheme(grapheme: &str) -> bool {
    grapheme
        .chars()
        .next()
        .map(|c| c.is_alphanumeric() || c == '_')
        .unwrap_or(false)
}

fn prev_grapheme(text: &str, byte: usize) -> Option<(usize, &str)> {
    if byte == 0 {
        return None;
    }
    let mut start = byte.min(text.len());
    while start > 0 && !text.is_char_boundary(start) {
        start -= 1;
    }
    text[..start].grapheme_indices(true).next_back()
}

fn next_grapheme(text: &str, byte: usize) -> Option<(usize, &str)> {
    let mut start = byte.min(text.len());
    while start < text.len() && !text.is_char_boundary(start) {
        start += 1;
    }
    text[start..]
        .grapheme_indices(true)
        .next()
        .map(|(offset, grapheme)| (start + offset, grapheme))
}

fn prev_word_byte(text: &str, byte: usize) -> usize {
    let mut i = byte.min(text.len());
    while let Some((start, grapheme)) = prev_grapheme(text, i) {
        if grapheme.chars().all(char::is_whitespace) {
            i = start;
        } else {
            break;
        }
    }
    if i == 0 {
        return 0;
    }
    let word = prev_grapheme(text, i)
        .map(|(_, grapheme)| is_word_grapheme(grapheme))
        .unwrap_or(false);
    if word {
        while let Some((start, grapheme)) = prev_grapheme(text, i) {
            if is_word_grapheme(grapheme) {
                i = start;
            } else {
                break;
            }
        }
    } else {
        while let Some((start, grapheme)) = prev_grapheme(text, i) {
            let whitespace = grapheme.chars().all(char::is_whitespace);
            if whitespace || is_word_grapheme(grapheme) {
                break;
            }
            i = start;
        }
    }
    i
}

fn next_word_byte(text: &str, byte: usize) -> usize {
    let mut i = byte.min(text.len());
    if i < text.len() {
        let first = next_grapheme(text, i);
        match first {
            Some((_, grapheme)) if is_word_grapheme(grapheme) => {
                while let Some((start, g)) = next_grapheme(text, i) {
                    if is_word_grapheme(g) {
                        i = start + g.len();
                    } else {
                        break;
                    }
                }
            }
            Some((_, grapheme)) if !grapheme.chars().all(char::is_whitespace) => {
                while let Some((start, g)) = next_grapheme(text, i) {
                    let whitespace = g.chars().all(char::is_whitespace);
                    if whitespace || is_word_grapheme(g) {
                        break;
                    }
                    i = start + g.len();
                }
            }
            _ => {}
        }
    }
    while let Some((start, grapheme)) = next_grapheme(text, i) {
        if grapheme.chars().all(char::is_whitespace) {
            i = start + grapheme.len();
        } else {
            break;
        }
    }
    i
}

fn prev_word_virtual(text: &str, utf16_index: usize) -> usize {
    let byte = utf16_to_byte_local(text, utf16_index);
    byte_to_utf16(text, prev_word_byte(text, byte))
}

fn next_word_virtual(text: &str, utf16_index: usize) -> usize {
    let byte = utf16_to_byte_local(text, utf16_index);
    byte_to_utf16(text, next_word_byte(text, byte))
}

fn utf16_slice_string(text: &str, start: usize, end: usize) -> String {
    let a = utf16_to_byte_local(text, start);
    let b = utf16_to_byte_local(text, end).max(a);
    text[a..b].to_string()
}

pub fn parse_css_color(value: &str) -> Option<gpui::Hsla> {
    let v = value.trim();
    if v.is_empty() {
        return None;
    }
    let lower = v.to_ascii_lowercase();
    if let Some(hex) = lower.strip_prefix('#') {
        let parse = |s: &str| u8::from_str_radix(s, 16).ok();
        let (r, g, b) = match hex.len() {
            3 => {
                let r = parse(&hex[0..1])?;
                let g = parse(&hex[1..2])?;
                let b = parse(&hex[2..3])?;
                (r * 17, g * 17, b * 17)
            }
            4 => {
                let r = parse(&hex[0..1])?;
                let g = parse(&hex[1..2])?;
                let b = parse(&hex[2..3])?;
                (r * 17, g * 17, b * 17)
            }
            6 | 8 => {
                let r = parse(&hex[0..2])?;
                let g = parse(&hex[2..4])?;
                let b = parse(&hex[4..6])?;
                (r, g, b)
            }
            _ => return None,
        };
        return Some(rgb(((r as u32) << 16) | ((g as u32) << 8) | (b as u32)).into());
    }
    if let Some(inner) = lower
        .strip_prefix("rgb(")
        .or_else(|| lower.strip_prefix("rgba("))
        .and_then(|s| s.strip_suffix(')'))
    {
        let parts: Vec<&str> = inner.split(',').map(|p| p.trim()).collect();
        if parts.len() >= 3 {
            let r: u8 = parts[0].parse().ok()?;
            let g: u8 = parts[1].parse().ok()?;
            let b: u8 = parts[2].parse().ok()?;
            return Some(rgb(((r as u32) << 16) | ((g as u32) << 8) | (b as u32)).into());
        }
        return None;
    }
    let named = match lower.as_str() {
        "black" => 0x000000,
        "white" => 0xffffff,
        "red" => 0xff0000,
        "green" => 0x008000,
        "blue" => 0x0000ff,
        "yellow" => 0xffff00,
        "orange" => 0xffa500,
        "purple" => 0x800080,
        "gray" | "grey" => 0x808080,
        "teal" => 0x008080,
        "navy" => 0x000080,
        "maroon" => 0x800000,
        "olive" => 0x808000,
        "silver" => 0xc0c0c0,
        "lime" => 0x00ff00,
        "aqua" | "cyan" => 0x00ffff,
        "fuchsia" | "magenta" => 0xff00ff,
        "pink" => 0xffc0cb,
        "brown" => 0xa52a2a,
        _ => return None,
    };
    Some(rgb(named).into())
}
