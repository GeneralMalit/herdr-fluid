// The notes library: every note, newest first. Filter by title or text, start a new note, open a
// note in a pane, or delete one: hover its row, click the quiet delete icon, then confirm inline.
import { View, div } from "gpui-kit";
import { v_flex, h_flex, InputState, Input } from "gpui-base";
import { theme, props, closeOverlay, spaces, panes, run } from "herdr";
import { SIZE, iconButton, button, row as rowEl, dialogHeader, field } from "./style.js";
import { listNotes, searchNotes, ageLabel, deleteNote, openPanes } from "./notes.js";
import { openNote, newNote } from "./notes-open.js";

const VISIBLE = 9;
const joined = (...parts) => parts.filter(Boolean).join(" · ");

function spaceLabel(id) {
  if (!id) return "";
  return spaces().find((s) => s.id === id)?.name || "Closed space";
}

export class NotesLibrary extends View {
  init(_props, cx) {
    this.notes = [];
    this.rows = [];
    this.at = 0;
    this.top = 0;
    this.hover = null;
    this.confirm = null;
    this.status = null;
    this.busy = false;
    this.closed = false;
    this.handle = cx.focus_handle();
    this.input = InputState.new({ placeholder: "Search notes…" });
    this.input.on("change", (_e, cx) => {
      this.at = 0;
      this.top = 0;
      this.confirm = null;
      this.status = null;
      this.refresh();
      cx.notify();
    });
    this.input.on("submit", (_e, cx) => this.choose(cx));
    this.input.focus();
    cx.timer.after(600, () => {
      if (!this.closed) this.input.focus();
    });
    cx.spawn(async (cx) => {
      try {
        this.notes = await listNotes();
      } catch (e) {
        this.status = { text: String(e?.message ?? e), error: true };
      }
      this.refresh();
      cx.notify();
    });
  }

  close() {
    this.closed = true;
    closeOverlay(props().overlay);
  }

  refresh() {
    this.rows = this.buildRows();
    if (this.at >= this.rows.length) this.at = Math.max(0, this.rows.length - 1);
  }

  buildRows() {
    const q = this.input.value().trim();
    if (!q) {
      return [
        { create: true, label: "New note", detail: "Start a blank note" },
        ...this.notes.map((n) => ({
          id: n.id,
          label: n.title,
          detail: joined(spaceLabel(n.space), ageLabel(n.updated), n.preview),
        })),
      ];
    }
    const byId = new Map(this.notes.map((n) => [n.id, n]));
    return searchNotes(this.notes, q).map((n) => ({
      id: n.id,
      label: n.title,
      detail: joined(spaceLabel(byId.get(n.id)?.space ?? n.space), ageLabel(n.updated), n.snippet),
    }));
  }

  choose(cx) {
    const row = this.rows[this.at];
    if (!row || this.busy) return;
    if (!row.create && this.confirm === row.id) {
      this.remove(row, cx);
      return;
    }
    this.busy = true;
    this.status = null;
    cx.notify();
    cx.spawn(async (cx) => {
      try {
        if (row.create) await newNote();
        else openNote(row.id);
        this.close();
        return;
      } catch (e) {
        this.status = { text: String(e?.message ?? e), error: true };
      }
      this.busy = false;
      cx.notify();
    });
  }

  remove(row, cx) {
    if (this.busy) return;
    this.busy = true;
    this.status = null;
    cx.spawn(async (cx) => {
      try {
        const open = openPanes();
        for (const [paneId, noteId] of Object.entries(open)) {
          if (noteId === row.id && panes().some((p) => p.pane === paneId && p.mod === "fluid-notepad")) run("pane.close", { pane: paneId });
        }
        await deleteNote(row.id);
        this.notes = await listNotes();
        this.confirm = null;
        this.hover = null;
        this.refresh();
      } catch (e) {
        this.status = { text: String(e?.message ?? e), error: true };
      }
      this.busy = false;
      cx.notify();
    });
  }

  renderRow(t, r, index) {
    const selected = index === this.at;
    const key = r.id ?? "new";
    const armed = !r.create && this.confirm === r.id;
    const showDelete = !r.create && (this.hover === key || armed);
    return rowEl(t, r.create ? "notes-new" : `note-${r.id}`, { selected, height: 44 })
      .on_hover((over, cx) => {
        if (over) {
          this.hover = key;
        } else {
          if (this.hover === key) this.hover = null;
          if (this.confirm === r.id) this.confirm = null;
        }
        cx.notify();
      })
      .on_click((_e, cx) => {
        this.at = index;
        this.choose(cx);
      })
      .child(
        v_flex().flex_1().min_w(0).gap(1)
          .child(div().truncate().text_size(SIZE.body).text_color(t.foreground).child(r.label))
          .when(Boolean(r.detail), (el) =>
            el.child(div().truncate().text_size(SIZE.small).text_color(t.dim).child(r.detail))),
      )
      .when(showDelete, (el) =>
        el.child(
          armed
            ? button(t, `note-delete-${r.id}`, "Delete?", (_e, cx) => this.remove(r, cx), { kind: "danger" })
            : iconButton(t, `note-delete-${r.id}`, "x", "Delete note", (_e, cx) => {
                this.confirm = r.id;
                cx.notify();
              }, { size: 26, iconSize: 13 }),
        ),
      );
  }

  render() {
    const t = theme();
    const rows = this.rows;
    if (this.at >= rows.length) this.at = Math.max(0, rows.length - 1);
    if (this.at < this.top) this.top = this.at;
    if (this.at >= this.top + VISIBLE) this.top = this.at - VISIBLE + 1;
    const shown = rows.slice(this.top, this.top + VISIBLE);

    return v_flex()
      .id("notes-library")
      .track_focus(this.handle)
      .size_full()
      .min_h(0)
      .bg(t.popover)
      .text_size(SIZE.body)
      .on_key_down((e, cx) => {
        if (e.key === "escape") return this.close();
        if (e.key === "down" && rows.length) this.at = (this.at + 1) % rows.length;
        else if (e.key === "up" && rows.length) this.at = (this.at + rows.length - 1) % rows.length;
        else if ((e.key === "delete" || (e.key === "enter" && this.confirm)) && rows.length) {
          const row = rows[this.at];
          if (!row || row.create) return;
          if (e.key === "enter" || this.confirm === row.id) {
            this.remove(row, cx);
            return;
          }
          this.confirm = row.id;
        } else return;
        cx.stop_propagation();
        cx.notify();
      })
      .child(dialogHeader(t, "Notes", { subtitle: "Newest first", onClose: () => this.close(), id: "notes" }))
      .child(
        v_flex().flex_1().min_h(0).px(18).pb(12).gap(10)
          .child(field(t, Input.new(this.input).flex_1().min_w(0).h_full().text_size(SIZE.body).text_color(t.foreground)))
          .child(
            rows.length
              ? v_flex().id("notes-rows").gap(2).children(shown.map((r, i) => this.renderRow(t, r, this.top + i)))
              : div().px(10).py(8).text_size(SIZE.small).text_color(t.dim)
                  .child(this.input.value().trim() ? "No matching notes" : "No notes yet"),
          )
          .when(Boolean(this.status), (el) =>
            el.child(div().px(2).text_size(SIZE.small).text_color(this.status.error ? t.blocked : t.dim).child(this.status.text))),
      )
      .child(div().flex_none().px(18).pb(14).text_size(11).text_color(t.dim).child("↑↓ move · Enter open · Delete delete · Esc close"));
  }
}
