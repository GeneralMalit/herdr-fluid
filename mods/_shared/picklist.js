// A filterable list dialog for herdr-fluid mods. Subclass it:
//   title()                 heading text
//   placeholder()           input placeholder
//   async search(text)      -> rows [{ label, detail?, ...anything }]; called (debounced) on every keystroke
//   async pick(row, cx)     -> run when a row is chosen (Enter or click); call this.close() when done,
//                              or this.refresh(cx) after changing state to show new rows.
//   hint()                  optional dim line under the title (the placeholder cannot change after init)
// Helpers: this.text() the typed text, this.resetInput() clears it (call before refresh() when changing
// stage), this.say(text, cx, error?) a status line, this.close().
// Keys: type to filter, up/down to move, Enter to choose, Esc to close.
import { View, div } from "gpui-kit";
import { v_flex, h_flex, InputState, Input } from "gpui-base";
import { theme, props, closeOverlay } from "herdr";
import { dialogHeader, field, row as rowEl, SIZE } from "./style.js";

const VISIBLE = 9;

export class PickList extends View {
  title() { return ""; }
  placeholder() { return "Type to filter…"; }
  hint() { return ""; }
  emptyText() { return "Nothing to show"; }
  async search(_text) { return []; }
  async pick(_row, _cx) {}

  init(_props, cx) {
    this.rows = [];
    this.at = 0;
    this.top = 0;
    this.seq = 0;
    this.busy = false;
    this.status = null;
    this.input = InputState.new({ placeholder: this.placeholder() });
    this.input.on("change", (_e, cx) => this.refresh(cx));
    this.input.on("submit", (_e, cx) => this.choose(cx));
    this.input.focus();
    cx.timer.after(600, () => this.input.focus());
    this.handle = cx.focus_handle();
    this.refresh(cx);
  }

  close() { closeOverlay(props().overlay); }
  text() { return this.input.value(); }
  resetInput() { this.input.set_value(""); }

  say(text, cx, error = false) {
    this.status = { text, error };
    cx.notify();
  }

  /** Re-runs search() for the current text, after a short pause so typing stays smooth. */
  refresh(cx) {
    const n = ++this.seq;
    const text = this.text();
    cx.timer.after(120, () => {
      if (n !== this.seq) return;
      cx.spawn(async (cx) => {
        let rows = [];
        try {
          rows = await this.search(text);
        } catch (e) {
          this.status = { text: String(e?.message ?? e), error: true };
        }
        if (n !== this.seq) return;
        this.rows = rows;
        this.at = 0;
        this.top = 0;
        cx.notify();
      });
    });
  }

  choose(cx) {
    const row = this.rows[this.at];
    if (!row || this.busy) return;
    this.busy = true;
    this.status = null;
    cx.notify();
    cx.spawn(async (cx) => {
      try {
        await this.pick(row, cx);
      } catch (e) {
        this.status = { text: String(e?.message ?? e), error: true };
      }
      this.busy = false;
      cx.notify();
    });
  }

  render() {
    const t = theme();
    const rows = this.rows;
    if (this.at >= rows.length) this.at = Math.max(0, rows.length - 1);
    if (this.at < this.top) this.top = this.at;
    if (this.at >= this.top + VISIBLE) this.top = this.at - VISIBLE + 1;
    const shown = rows.slice(this.top, this.top + VISIBLE);

    const renderRow = (r, i) => {
      const index = this.top + i;
      return rowEl(t, `pl-${index}`, { selected: index === this.at, height: 32 })
        .on_click((_e, cx) => {
          this.at = index;
          this.choose(cx);
        })
        .child(div().flex_1().min_w(0).truncate().text_size(SIZE.body).text_color(t.foreground).child(r.label))
        .when(Boolean(r.detail), (el) =>
          el.child(div().flex_none().text_size(SIZE.small).text_color(t.dim).child(r.detail)));
    };

    return v_flex()
      .id("picklist")
      .track_focus(this.handle)
      .size_full()
      .min_h(0)
      .bg(t.popover)
      .text_size(SIZE.body)
      .on_key_down((e, cx) => {
        if (e.key === "escape") return this.close();
        if (e.key === "down" && rows.length) this.at = (this.at + 1) % rows.length;
        else if (e.key === "up" && rows.length) this.at = (this.at + rows.length - 1) % rows.length;
        else return;
        cx.stop_propagation();
        cx.notify();
      })
      .child(dialogHeader(t, this.title(), {
        subtitle: this.hint() || undefined,
        onClose: () => this.close(),
        id: "picklist",
      }))
      .child(
        v_flex().flex_1().min_h(0).px(18).pb(12).gap(10)
          .child(field(t, Input.new(this.input).flex_1().min_w(0).h_full().text_size(SIZE.body).text_color(t.foreground)))
          .child(
            rows.length
              ? v_flex().id("picklist-rows").gap(2).children(shown.map(renderRow))
              : div().px(10).py(8).text_size(SIZE.small).text_color(t.dim).child(this.emptyText()),
          )
          .when(Boolean(this.status), (el) =>
            el.child(div().px(2).text_size(SIZE.small).text_color(this.status.error ? t.blocked : t.dim).child(this.status.text))),
      )
      .child(div().flex_none().px(18).pb(14).text_size(11).text_color(t.dim).child("↑↓ move · Enter choose · Esc close"));
  }
}
