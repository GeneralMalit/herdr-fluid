// The notepad mod in three roles: a note pane (props.file is a note id), the notes library overlay
// (props.overlay), and the host copy that answers the palette's "New note".
import { View, div } from 'gpui-kit';
import * as base from 'gpui-base';
import { v_flex, h_flex, InputState, Input, TextareaState, Textarea } from 'gpui-base';
import { props, theme, run, nextCommand, appHome, focused, panes, shared, setShared } from 'herdr';
import { SIZE, iconButton } from './style.js';
import { NotesLibrary } from './library.js';
import { validId, cleanTitle, DEFAULT_TITLE, loadNote, saveNote, renameNote, openPanes, claimPane, releasePane } from './notes.js';
import { newNote } from './notes-open.js';

const SAVE_DELAY_MS = 600;
const FALLBACK_NOTE = 'Plain text here. The herdr-fluid app edits notes as rich pages.';
const ZOOM_KEY = 'notepad.zoom';
const ZOOM_MIN = 0.5;
const ZOOM_MAX = 3.0;

function clampZoom(value) {
  const n = Number(value);
  if (!Number.isFinite(n)) return 1;
  return Math.round(Math.min(ZOOM_MAX, Math.max(ZOOM_MIN, n)) * 10) / 10;
}

function readZoomMap() {
  const all = shared(ZOOM_KEY);
  return all && typeof all === 'object' && !Array.isArray(all) ? all : {};
}

function zoomFor(id) {
  return clampZoom(readZoomMap()[id] ?? 1);
}

function saveZoomFor(id, zoom) {
  if (!id) return;
  setShared(ZOOM_KEY, { ...readZoomMap(), [id]: clampZoom(zoom) });
}
// The Markdown editor when this build has one; the plain textarea otherwise. Both hold the same text.
const markdown = Boolean(base.MarkdownEditorState && base.MarkdownEditor);

function editorState(text, title = '', focusTitle = false) {
  return markdown
    ? base.MarkdownEditorState.new({
        value: text,
        title,
        focusTitle,
      })
    : TextareaState.new({ value: text, rows: 20 });
}

function editorView(state) {
  if (markdown) return base.MarkdownEditor.new(state).flex_1().w_full();
  const t = theme();
  return Textarea.new(state).flex_1().w_full().border_0().bg(t.background).text_size(SIZE.body).text_color(t.foreground);
}

// The focused pane when it is a notepad. A split focuses the pane it made, so this identifies new panes.
function focusedNotePane() {
  const pane = focused()?.pane;
  return panes().some((p) => p.pane === pane && p.mod === 'fluid-notepad') ? pane : null;
}

export default class FluidNotepad extends View {
  init(_props, cx) {
    const p = props() ?? {};
    if (p.overlay) {
      this.mode = 'library';
      this.library = new NotesLibrary();
      this.library.init(p, cx);
      return;
    }
    if (validId(p.file)) {
      this.mode = 'pane';
      this.zoom = zoomFor(p.file);
      this.zoomWheel = 0;
      this.openPane(p.file, cx);
      cx.spawn(async (cx) => {
        for (;;) {
          const cmd = String(await nextCommand()).split('.').pop();
          if (cmd === 'zoom_in') this.zoomBy(1, cx);
          else if (cmd === 'zoom_out') this.zoomBy(-1, cx);
          else if (cmd === 'zoom_reset') this.zoomBy(0, cx, true);
        }
      });
      return;
    }
    this.mode = 'host';
    cx.spawn(async () => {
      for (;;) {
        const cmd = String(await nextCommand()).split('.').pop();
        if (cmd === 'new') newNote();
      }
    });
  }

  applyZoom() {
    if (this.state?.set_zoom) this.state.set_zoom(this.zoom);
  }

  zoomBy(steps, cx, reset = false) {
    const next = reset ? 1 : clampZoom(this.zoom + steps * 0.1);
    if (next === this.zoom) {
      if (reset) this.applyZoom();
      return;
    }
    this.zoom = next;
    this.zoomWheel = 0;
    saveZoomFor(this.noteId, this.zoom);
    this.applyZoom();
    cx.notify();
  }

  wheelZoom(lines, cx) {
    this.zoomWheel += lines;
    if (Math.abs(this.zoomWheel) < 1) return;
    const steps = this.zoomWheel > 0 ? 1 : -1;
    this.zoomWheel = 0;
    this.zoomBy(steps, cx);
  }

  openPane(id, cx) {
    this.noteId = id;
    this.paneId = null;
    this.title = DEFAULT_TITLE;
    this.status = '';
    this.saved = null;
    this.seq = 0;
    this.titleSeq = 0;
    this.titleDirty = false;
    this.focusTitle = false;
    this.state = null;
    this.titleInput = InputState.new({ placeholder: 'Untitled' });
    cx.spawn(async (cx) => {
      try {
        const { text, saved, title } = await loadNote(id, `${appHome()}/data/fluid-notepad-${id}.txt`);
        this.saved = saved;
        this.title = title;
        // A fresh blank page opens with its title focused; an existing note opens in its body.
        this.focusTitle = title === DEFAULT_TITLE && text === '';
        this.titleInput.set_value(title === DEFAULT_TITLE ? '' : title);
        if (!markdown) {
          this.titleInput.on('change', (_e, cx) => this.titleEdited(cx));
          this.titleInput.on('submit', (_e, cx) => {
            this.flushTitle(cx);
            this.state?.focus();
          });
          this.titleInput.on('blur', (_e, cx) => this.flushTitle(cx));
        }
        // The rich editor renders the page title as its first block so caret,
        // selection, copy and undo work across title and body. The fallback
        // textarea keeps the separate title field.
        this.zoom = zoomFor(id);
        this.state = editorState(text, title === DEFAULT_TITLE ? '' : title, this.focusTitle);
        this.applyZoom();
        this.state.on('change', (_e, cx) => this.edited(cx));
        this.ensurePane();
        this.setPaneName();
        const takeFocus = () => (markdown || !this.focusTitle ? this.state.focus() : this.titleInput.focus());
        takeFocus();
        cx.timer.after(400, () => {
          if (this.mode === 'pane') takeFocus();
        });
      } catch {
        // No editor without the saved text: typing over an unread note would overwrite it.
        this.status = 'Could not read the saved note';
      }
      cx.notify();
    });
  }

  ensurePane() {
    if (this.paneId) return;
    const pane = focusedNotePane();
    if (!pane) return;
    const open = openPanes();
    if (open[pane] && open[pane] !== this.noteId) return;
    this.paneId = pane;
    claimPane(pane, this.noteId);
  }

  setPaneName(title = this.title) {
    if (this.paneId) run('pane.rename', { pane: this.paneId, name: title });
  }

  // The title input changed. Saving is debounced, then the index and the pane name follow.
  titleEdited(cx) {
    this.ensurePane();
    this.titleDirty = true;
    const n = ++this.titleSeq;
    this.status = 'Editing…';
    cx.notify();
    cx.timer.after(SAVE_DELAY_MS, (next) => {
      if (n === this.titleSeq) this.flushTitle(next);
    });
  }

  flushTitle(cx) {
    if (!this.titleDirty) return;
    this.ensurePane();
    this.titleDirty = false;
    this.titleSeq++;
    const raw = this.titleInput.value();
    cx.spawn(async (cx) => {
      try {
        const title = await renameNote(this.noteId, raw);
        this.title = title;
        this.setPaneName(title);
        this.status = 'Saved';
      } catch {
        this.status = 'Could not save';
      }
      cx.notify();
    });
  }

  // A change. A pane that could not claim its note on open claims it now: typing means it has focus.
  edited(cx) {
    if (!this.paneId) {
      this.ensurePane();
      this.setPaneName();
    }
    const n = ++this.seq;
    this.status = 'Editing…';
    cx.notify();
    cx.timer.after(SAVE_DELAY_MS, (next) => {
      if (n === this.seq) this.save(next);
    });
  }

  save(cx) {
    const text = this.state.value();
    const rawTitle = markdown ? cleanTitle(this.state.title()) : null;
    cx.spawn(async (cx) => {
      try {
        if (markdown && rawTitle !== this.title) {
          const title = await renameNote(this.noteId, rawTitle);
          if (title !== this.title) {
            this.title = title;
            this.setPaneName(title);
          }
        }
        await saveNote(this.noteId, text, this.saved);
        this.saved = text;
        this.status = 'Saved';
      } catch {
        this.status = 'Could not save';
      }
      cx.notify();
    });
  }

  // A pane that closes frees its claim on its note.
  close() {
    if (this.mode === 'pane' && this.paneId) releasePane(this.paneId, this.noteId);
  }

  render() {
    if (this.mode === 'library') return this.library.render();
    if (this.mode !== 'pane') return div();
    const t = theme();
    const zoom = Math.round(this.zoom * 100);
    return v_flex()
      .size_full()
      .min_h(0)
      .text_color(t.foreground)
      .on_scroll_wheel((e, cx) => {
        if (!e.modifiers?.control) return;
        cx.stop_propagation();
        const lines = e.delta_lines?.y ?? Number(e.delta?.y ?? 0) / 40;
        if (lines) this.wheelZoom(lines, cx);
      })
      .child(h_flex().flex_none().h(30).px(10).gap(4).items_center().justify_end()
        .child(div().flex_none().mr(4).text_size(SIZE.label).text_color(t.dim).child(this.status))
        .child(iconButton(t, 'notepad-zoom-out', 'minus', 'Zoom out (Ctrl+- / Ctrl+wheel)', (_e, cx) => this.zoomBy(-1, cx)))
        .child(div().flex_none().min_w(34).text_size(SIZE.label).text_color(t.dim).text_center().child(`${zoom}%`)
          .cursor_pointer().tooltip('Reset zoom to 100%')
          .on_click((e, cx) => { cx.stop_propagation(); this.zoomBy(0, cx, true); }))
        .child(iconButton(t, 'notepad-zoom-in', 'plus', 'Zoom in (Ctrl++ / Ctrl+wheel)', (_e, cx) => this.zoomBy(1, cx)))
        .child(div().flex_none().w(1).h(14).bg(t.border))
        .child(iconButton(t, 'notes-library', 'files', 'All notes', () => run('mod.open', { name: 'fluid-notepad' }))))
      // The editor pads its own body by 24px on each side. In the fallback
      // textarea the title row uses the same inset so both line up.
      .child(v_flex().flex_1().min_h(0).w_full().max_w(760).mx_auto().pb(12)
        .when(!markdown, (el) =>
          el
            .child(div().flex_none().w_full().pt(26).pb(4).px(24)
              .child(Input.new(this.titleInput)
                .w_full()
                .h(46)
                .border_0()
                .bg(t.background)
                .px_0()
                .text_size(32)
                .font_semibold()
                .text_color(t.foreground)))
            .child(div().flex_none().pb(10).px(24).text_size(SIZE.small).text_color(t.dim).child(FALLBACK_NOTE)))
        .when(Boolean(this.state), (el) =>
          el.child(v_flex().flex_1().min_h(0).w_full().child(editorView(this.state)))));
  }
}
