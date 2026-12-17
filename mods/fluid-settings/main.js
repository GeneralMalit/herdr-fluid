// Settings window: the app's own settings, then herdr-fluid's (SCHEMA in ./settings.js).
// Writes at once; there is no Save step.

import { View, div, image } from "gpui-kit";
import { v_flex, h_flex, Scrollbar, InputState, Input, Popup } from "gpui-base";
import { exec, home, run, theme, themes, fonts, settings, layout, layoutOptions, layouts, shared, appHome, readTextFile, writeTextFile, playSound, props, closeOverlay, notify, window, nextCommand } from "herdr";
import { SCHEMA, fluidSettings, setSetting, resetSettings } from "./settings.js";
import { icon, iconButton, button as uiButton, row as listRow, label as sectionLabel, field } from "./style.js";

// Nav icon for each herdr-fluid section (SCHEMA id).
const ICONS = { attention: "clock", panes: "layers", launcher: "terminal", tabs: "settings", notepad: "square-pen", saves: "archive", window: "monitor" };

// Nav order: Look, Keyboard (macOS), herdr-fluid's sections, Alerts.
const pages = () => [
  { id: "look", title: "Look", icon: "palette" },
  ...(window()?.platform === "macos" ? [{ id: "keyboard", title: "Keyboard", icon: "keyboard" }] : []),
  ...SCHEMA.map((s) => ({ id: s.id, title: s.title, icon: ICONS[s.id] })),
  { id: "alerts", title: "Alerts", icon: "bell" },
];

const LOOKS = { "herdr-fluid": "herdr-fluid" };
const APPEARANCES = [
  [null, "System"],
  ["light", "Light"],
  ["dark", "Dark"],
];

// What the app uses when settings.json names no font (settings.rs).
const DEFAULT_FONT = "JetBrains Mono";
const DEFAULT_UI_FONT = "Geist";

// Buttons of SCHEMA's action rows, by action id.
const ACTIONS = {
  openSaves,
  saveState: () => run("mod.open", { name: "fluid-save" }),
  loadState: () => run("mod.open", { name: "fluid-load" }),
};

// exec resolves with the exit code, so only a failure to start reaches the catch.
function openSaves() {
  const dir = `${home()}/.herdr-fluid/saves`;
  const opener = { windows: "explorer", macos: "open" }[window()?.platform] ?? "xdg-open";
  exec(opener, [dir]).catch((e) => notify({ title: "Couldn't open the saves folder", body: String(e?.message ?? e), level: "error" }));
}

// The shipped layout carries its own pane veil; the app setting overrides it.
function paneVeil(node) {
  if (!node || typeof node !== "object") return undefined;
  const pane = node.content?.pane;
  if (pane && typeof pane.veil === "number") return pane.veil;
  for (const child of node.children ?? []) {
    const found = paneVeil(child);
    if (found !== undefined) return found;
  }
  return undefined;
}

export default class Settings extends View {
  init(_props, cx) {
    this.pages = pages();
    const asked = props()?.section;
    this.section = this.pages.some((p) => p.id === asked) ? asked : "look";
    this.picking = null; // "font" | "ui_font" while its list is open
    this.filter = "";
    this.fontInput = InputState.new({ placeholder: "Type to search fonts" });
    this.fontInput.on("change", (_e, cx) => { this.filter = this.fontInput.value(); cx.notify(); });
    // One InputState per text row, made here: render must not make new ones, or focus and text are lost.
    this.inputs = new Map();
    for (const row of SCHEMA.flatMap((s) => s.rows)) {
      if (row.type !== "text") continue;
      const input = InputState.new({ value: fluidSettings()[row.key] });
      input.on("submit", (_e, cx) => this.saveText(row.key, cx));
      input.on("blur", (_e, cx) => this.saveText(row.key, cx));
      this.inputs.set(row.key, input);
    }
    this.closed = false;
    this.resetArmed = false;
    this.person = {};
    this.raw = null;
    this.previews = Object.create(null);
    this.previewsOf = "";
    this.layoutTitles = Object.create(null);
    this.handle = cx.focus_handle();
    this.handle.focus();
    cx.spawn(async (cx) => {
      await this.load();
      cx.notify();
    });
    // Commands from the app: "focus", and "section:<id>" to open a page.
    cx.spawn(async (cx) => {
      for (;;) {
        const cmd = String(await nextCommand()).split(".").pop();
        if (cmd === "focus") this.handle.focus();
        else if (cmd.startsWith("section:") && this.pages.some((p) => p.id === cmd.slice(8))) {
          this.section = cmd.slice(8);
          this.picking = null;
          this.handle.focus();
        }
        cx.notify();
      }
    });
  }

  file() {
    return `${appHome()}/settings.json`;
  }

  // Each layout file may name itself and a picture of itself.
  loadPreviews(names, cx) {
    const key = names.join("\n");
    this.previewsOf = key;
    cx.spawn(async (cx) => {
      const previews = Object.create(null);
      const titles = Object.create(null);
      for (const name of names) {
        try {
          const { title, preview } = JSON.parse((await readTextFile(`${appHome()}/layouts/${name}.json`)) ?? "{}");
          if (typeof preview === "string" && preview) previews[name] = preview;
          if (typeof title === "string" && title.trim()) titles[name] = title.trim();
        } catch {}
      }
      if (this.previewsOf !== key) return;
      this.previews = previews;
      this.layoutTitles = titles;
      cx.notify();
    });
  }

  // `broken`: settings.json doesn't parse (mid-edit), or isn't an object, so
  // nothing may be written over it.
  async load() {
    this.raw = await readTextFile(this.file());
    try {
      const person = this.raw ? JSON.parse(this.raw) : {};
      this.broken = !person || typeof person !== "object" || Array.isArray(person);
      this.person = this.broken ? {} : person;
    } catch {
      this.person = {};
      this.broken = true;
    }
  }

  // Changes settings.json the way an agent would: read, change, write back
  // only if nobody changed it meanwhile (else read again and redo). Says so
  // when it couldn't.
  change(edit, cx) {
    cx.spawn(async (cx) => {
      const failed = await this.save(edit);
      if (failed) notify({ ...failed, level: "error" });
      cx.notify();
    });
  }

  // The toast saying why `edit` wasn't written, or null once it is.
  async save(edit) {
    let error;
    for (let attempt = 0; attempt < 3; attempt++) {
      let next;
      try {
        await this.load();
        if (this.broken) return { title: "settings.json has errors: fix it first" };
        next = JSON.parse(JSON.stringify(this.person));
        edit(next);
      } catch (e) {
        return { title: "Cannot read settings.json", body: String(e?.message ?? e) };
      }
      try {
        await writeTextFile(this.file(), JSON.stringify(next, null, 2) + "\n", this.raw);
        this.person = next;
        return null;
      } catch (e) {
        error = e;
      }
    }
    return { title: "Not saved to settings.json", body: String(error?.message ?? error) };
  }

  close() {
    this.closed = true;
    closeOverlay(props().overlay);
  }

  // herdr-fluid's rows: setSetting() applies each change at once.
  setFluid(key, value, cx) {
    setSetting(key, value);
    cx.notify();
  }

  // Text rows save on Enter or on blur; the box then shows the stored value (trimmed, capped).
  saveText(key, cx) {
    const input = this.inputs.get(key);
    setSetting(key, input.value());
    if (this.closed) return;
    input.set_value(fluidSettings()[key]);
    cx.notify();
  }

  // Back to herdr-fluid's defaults; the text boxes follow.
  reset(cx) {
    resetSettings();
    this.resetArmed = false;
    for (const [key, input] of this.inputs) input.set_value(fluidSettings()[key]);
    cx.notify();
  }

  armReset(cx) {
    if (this.resetArmed) {
      this.reset(cx);
      return;
    }
    this.resetArmed = true;
    cx.notify();
    cx.timer.after(3000, (next) => {
      if (this.closed || !this.resetArmed) return;
      this.resetArmed = false;
      next.notify();
    });
  }

  // Pieces ---------------------------------------------------------------

  group(t, title, rows, caption) {
    return v_flex().w_full().gap(4)
      .when(Boolean(title), (el) => el.child(sectionLabel(t, title)))
      .child(v_flex().w_full().children(rows))
      .when(Boolean(caption), (el) => el.child(div().pt(4).text_size(12).line_height("17px").text_color(t.dim).child(caption)));
  }

  // One setting: what it is on the left, the control on the right. No card, no divider.
  row(t, title, about, control) {
    return h_flex()
      .w_full()
      .min_h(44)
      .py(8)
      .gap(16)
      .items_center()
      .flex_wrap()
      .child(
        v_flex()
          .flex_grow(1)
          .flex_basis(140)
          .min_w(0)
          .gap(2)
          .child(div().text_size(13).text_color(t.foreground).child(title))
          .when(Boolean(about), (el) => el.child(div().text_size(12).line_height("17px").text_color(t.dim).child(about))),
      )
      .child(div().flex_none().max_w_full().child(control));
  }

  button(t, id, text, onClick) {
    return uiButton(t, id, text, onClick, { kind: "secondary" });
  }

  // − value +
  stepper(t, id, value, onMinus, onPlus) {
    return h_flex()
      .items_center()
      .rounded(8)
      .bg(t.hover)
      .p(1)
      .child(iconButton(t, `${id}-minus`, "minus", "Decrease", onMinus, { size: 26, iconSize: 12 }))
      .child(div().w(50).text_size(12.5).text_color(t.foreground).flex().justify_center().child(value))
      .child(iconButton(t, `${id}-plus`, "plus", "Increase", onPlus, { size: 26, iconSize: 12 }));
  }

  toggle(t, id, on, onClick) {
    return div()
      .id(id)
      .w(36)
      .h(20)
      .rounded(10)
      .p(2)
      .cursor_pointer()
      .bg(on ? t.accent : t.hover)
      .flex()
      .when(on, (el) => el.justify_end())
      .on_click(onClick)
      .child(div().w(16).h(16).rounded(8).bg(on ? t.accent_foreground : t.muted));
  }

  // herdr-fluid -----------------------------------------------------------

  textField(t, key) {
    return h_flex().w(200).max_w_full().child(
      field(t, Input.new(this.inputs.get(key)).flex_1().min_w(0).h(24).text_size(13).text_color(t.foreground), { height: 32 }).w_full(),
    );
  }

  fluidRow(t, row, fluid) {
    if (row.type === "action") {
      return this.row(t, row.title, row.about, this.button(t, `st-${row.action}`, row.label, () => ACTIONS[row.action]()));
    }
    if (row.type === "text") return this.row(t, row.title, row.about, this.textField(t, row.key));
    const id = `st-${row.key}`;
    if (row.type === "choice") {
      return this.row(t, row.title, row.about, this.segmented(t, id, row.options, fluid[row.key], (value, cx) => this.setFluid(row.key, value, cx)));
    }
    return this.row(t, row.title, row.about, this.toggle(t, id, fluid[row.key], (_e, cx) => this.setFluid(row.key, !fluidSettings()[row.key], cx)));
  }

  fluidSection(t, section, fluid) {
    return this.group(t, null, section.rows.map((row) => this.fluidRow(t, row, fluid)));
  }

  // Look -----------------------------------------------------------------

  // A small drawing of each layout, in the theme's colors (as the welcome draws them).
  preview(t, name) {
    const row = () => div().flex().flex_row();
    const col = () => div().flex().flex_col();
    const line = (w, c = t.dim) => div().h(3).w(w).flex_none().rounded(2).bg(c);
    const lines = (n, c) => col().gap(4).p(5).children([...Array(n)].map((_, i) => line(i % 2 ? 22 : 32, c)));
    const frame = (el) => el.size_full().rounded(6).overflow_hidden().bg(t.canvas);
    if (name === "main")
      return frame(row()).bg(t.chrome)
        .child(col().w(36).child(lines(4)))
        .child(col().flex_1().min_w(0).pr(5).pb(6)
          .child(row().h(14).items_end().gap(4).pl(8)
            .child(div().w(24).h(10).rounded_t(3).bg(t.background))
            .child(line(14).self_center()))
          .child(row().flex_1().rounded(3).overflow_hidden().bg(t.background)
            .child(col().flex_1().rounded(2).bg(t.canvas).child(lines(2)))
            .child(col().flex_1().rounded(2).bg(t.hover).child(lines(2, t.muted)))));
    if (name === "terminals") {
      const card = () => col().flex_1().rounded(4).overflow_hidden().bg("#17191c")
        .child(row().h(9).px(3).items_center().bg("#1f2228").child(line(14, "#5d6168")));
      return frame(col())
        .bg("#131619")
        .p(4)
        .gap(4)
        .child(row().h(10).gap(3).p(1).rounded(4).bg("#1d1f22").child(div().w(30).rounded(3).bg("#34373c")).child(div().w(30)))
        .child(row().flex_1().gap(4).child(card()).child(card()));
    }
    // A layout of the person's own: a plain frame.
    return frame(col()).bg(t.chrome)
      .child(row().h(13).px(4).gap(3).items_center().bg(t.canvas)
        .child(div().w(22).h(6).rounded(2).bg(t.surface))
        .child(line(12, t.muted)))
      .child(row().flex_1().p(4).gap(4)
        .child(div().w(14).rounded(2).bg(t.canvas))
        .child(div().flex_1().rounded(2).bg(t.background)));
  }

  pickerTile(t, selected) {
    return v_flex().gap(4).p(3).rounded(8)
      .when(selected, (el) => el.bg(t.selected))
      .cursor_pointer()
      .hover((s) => s.bg(selected ? t.selected : t.hover));
  }

  layoutTitle(name) {
    return this.layoutTitles?.[name] || (Object.hasOwn(LOOKS, name) ? LOOKS[name] : name);
  }

  layoutThumbnail(t, name, height) {
    const preview = this.previews[name];
    return div().w_full().h(height).overflow_hidden().rounded(6)
      .child(preview ? image(preview).w_full().h(height).rounded(6) : this.preview(t, name));
  }

  layoutTile(t, name, selected, title) {
    return this.pickerTile(t, selected)
      .id(`st-l-${name}`)
      .role("button")
      .accessibility_label(selected ? `${title}, in use` : title)
      .tooltip(title)
      .on_click((_e, cx) => {
        run("layout.switch", { name });
        cx.notify();
      });
  }

  layoutPicker(t, cx) {
    const current = shared("layout") ?? "herdr-fluid";
    // Shipped looks in the welcome's order, then the person's own; new files show up by themselves.
    const shipped = Object.keys(LOOKS);
    const rank = (n) => (shipped.includes(n) ? shipped.indexOf(n) : shipped.length);
    const names = [...layouts()].sort((a, b) => rank(a) - rank(b) || a.localeCompare(b));
    const details = names.includes(current) ? names : [...names, current];
    if (details.join("\n") !== this.previewsOf) this.loadPreviews(details, cx);
    const others = names.filter((name) => name !== current);
    const title = layout()?.title?.trim() || this.layoutTitle(current);
    const options = this.layoutOptionRows(t);
    const active = h_flex().w_full().py(8).gap(16).items_center().flex_wrap()
      .child(this.layoutTile(t, current, true, title).w(162).max_w_full().child(this.layoutThumbnail(t, current, 86)))
      .child(v_flex().flex_grow(1).flex_basis(125).min_w(0).gap(4)
        .child(h_flex().items_center().flex_wrap().gap(8)
          .child(div().text_size(15).font_semibold().text_color(t.foreground).child(title))
          .child(div().text_size(11.5).font_medium().text_color(t.accent).child("In use")))
        .when(!options, (el) => el.child(div().text_size(12).text_color(t.dim).child("This layout has no options."))));
    return v_flex().w_full().gap(26)
      .child(this.group(t, "Layout", options ? [active, options] : [active]))
      .when(others.length > 0, (el) => el.child(v_flex().w_full().gap(4)
        .child(sectionLabel(t, "Other layouts"))
        .child(h_flex().w_full().flex_wrap().gap(6)
          .children(others.map((name) => {
            const title = this.layoutTitle(name);
            return this.layoutTile(t, name, false, title)
              .w(98)
              .max_w_full()
              .child(this.layoutThumbnail(t, name, 50))
              .child(div().w_full().truncate().text_size(12).text_color(t.muted).child(title));
          })))));
  }

  layoutOptionRows(t) {
    const shown = layout();
    const entries = Object.entries(shown?.options ?? {}).filter(([, option]) => option.kind === "switch" || option.kind === "choice");
    if (!entries.length) return null;

    const name = shared("layout") ?? "herdr-fluid";
    const title = shown.title?.trim() || this.layoutTitle(name);
    const active = layoutOptions();
    const change = (key, edit, cx) => this.change((p) => {
      const layouts = p.layouts;
      const previous = layouts && Object.hasOwn(layouts, name) ? layouts[name] : undefined;
      const ensureMap = (object, path) => {
        if (object !== undefined && (!object || typeof object !== "object" || Array.isArray(object)))
          throw new Error(`${path} must be an object`);
      };
      ensureMap(layouts, "layouts");
      ensureMap(previous, `layouts.${name}`);
      const saved = previous && Object.hasOwn(previous, key) ? previous[key] : undefined;
      p.layouts = { ...layouts, [name]: { ...previous, [key]: edit(saved) } };
    }, cx);

    return v_flex()
      .w_full()
      .child(h_flex().pt(10).pb(2).gap(8).flex_wrap().items_center()
        .child(div().text_size(12).font_medium().text_color(t.muted).child(`${title} options`))
        .child(div().text_size(12).text_color(t.dim).child("Only affects this layout.")))
      .child(v_flex().w_full().children(entries.map(([key, option]) => {
        const id = `st-opt-${key}`;
        const value = Object.hasOwn(active, key) ? active[key] : option.default;
        const isSwitch = option.kind === "switch";
        const choose = (value, cx) => change(key, () => isSwitch ? value === "on" : value, cx);
        if (isSwitch) {
          const control = this.toggle(t, id, value, (_e, cx) => change(key, (saved) => !(typeof saved === "boolean" ? saved : option.default), cx));
          return this.row(t, option.label, option.description ?? null, control);
        }
        const control = this.layoutOptionPicker(t, id, option.choices, value, choose);
        return this.row(t, option.label, option.description ?? null, control);
      })));
  }

  layoutOptionPicker(t, id, choices, selected, choose) {
    return h_flex()
      .max_w(256)
      .flex_wrap()
      .p(2)
      .gap(2)
      .rounded(8)
      .bg(t.hover)
      .children(
        choices.map(({ value, label }, index) => {
          return div()
            .id(`${id}-${index}`)
            .max_w(240)
            .truncate()
            .tooltip(label)
            .px(10)
            .py(4)
            .rounded(6)
            .text_size(12.5)
            .cursor_pointer()
            .when(selected === value, (el) => el.bg(t.accent).text_color(t.accent_foreground).font_medium())
            .when(selected !== value, (el) => el.text_color(t.muted).hover((s) => s.bg(t.selected).text_color(t.foreground)))
            .on_click((_e, cx) => choose(value, cx))
            .child(label);
        }),
      );
  }

  segmented(t, id, options, current, select) {
    return h_flex()
      .p(2)
      .gap(2)
      .rounded(8)
      .bg(t.hover)
      .children(
        options.map(([value, label]) =>
          div()
            .id(`${id}-${label}`)
            .px(12)
            .py(4)
            .rounded(6)
            .text_size(12.5)
            .cursor_pointer()
            .when(current === value, (el) => el.bg(t.accent).text_color(t.accent_foreground).font_medium())
            .when(current !== value, (el) => el.text_color(t.muted).hover((s) => s.bg(t.selected).text_color(t.foreground)))
            .on_click((_e, cx) => select(value, cx))
            .child(label),
        ),
      );
  }

  appearancePicker(t) {
    return this.segmented(t, "st-ap", APPEARANCES, this.person.appearance ?? null, (value, cx) =>
      this.change((p) => {
        if (value === null) delete p.appearance;
        else p.appearance = value;
      }, cx),
    );
  }

  themePicker(t, light) {
    const s = settings();
    const current = light ? s.theme_light : s.theme_dark;
    return h_flex()
      .max_w_full()
      .flex_wrap()
      .gap(6)
      .children(
        // A theme named like a layout (themes/win98.json) is that layout's own.
        themes()
          .filter((x) => Boolean(x.light) === light && (x.name === shared("layout") || !layouts().includes(x.name)))
          .map(({ name, colors: c }) => {
          const on = name === current;
          const label = name.replace(/[-_]+/g, " ").replace(/(^|\s)\p{L}/gu, (initial) => initial.toUpperCase());
          const dot = (color) => div().w(6).h(6).rounded(3).bg(color);
          return this.pickerTile(t, on)
            .id(`st-t-${name}`)
            .role("button")
            .accessibility_label(label)
            .aria_selected(on)
            .tooltip(label)
            .w(90)
            .on_click((_e, cx) => {
              run("app.theme", { name });
              cx.notify();
            })
            .child(
              v_flex()
                .h(30)
                .w_full()
                .p(5)
                .justify_end()
                .gap(3)
                .rounded(6)
                .bg(c.background)
                .child(div().h(3).w(36).rounded(2).bg(c.terminal_foreground))
                .child(h_flex().gap(4).child(dot(c.accent)).child(dot(c.ansi1)).child(dot(c.ansi2)).child(dot(c.ansi3)).child(dot(c.ansi5))),
            )
            .child(
              div().w_full().truncate().text_center().text_size(11)
                .when(on, (el) => el.text_color(t.accent).font_medium())
                .when(!on, (el) => el.text_color(t.muted))
                .child(label),
            );
        }),
      );
  }

  // The font in use, written in itself; a click opens the list.
  fontButton(t, which, family, def) {
    const open = this.picking === which;
    const trigger = h_flex()
      .id(`st-f-${which}`)
      .w(200)
      .max_w_full()
      .h(34)
      .px(12)
      .gap(8)
      .items_center()
      .rounded(6)
      .bg(open ? t.selected : t.input)
      .cursor_pointer()
      .hover((s) => s.bg(open ? t.selected : t.hover))
      .on_click((_e, cx) => {
        this.picking = open ? null : which;
        this.filter = "";
        this.fontInput.set_value("");
        if (this.picking) this.fontInput.focus();
        else this.handle.focus();
        cx.notify();
      })
      .child(div().flex_1().min_w(0).truncate().font_family(family).text_size(13).text_color(t.foreground).child(family))
      .child(icon("chevron-down", open ? t.accent : t.dim, 12));
    return Popup.new(`st-fp-${which}`, trigger)
      .when(open, (el) => el.content(this.fontList(t, which, def)));
  }

  fontList(t, which, def) {
    const q = this.filter.toLowerCase();
    const matches = fonts().filter((f) => f.toLowerCase().includes(q)).slice(0, 200);
    const choose = (name, cx) => {
      this.change((p) => {
        if (name === null) delete p[which];
        else p[which] = name;
      }, cx);
      this.picking = null;
      this.handle.focus();
      cx.notify();
    };
    const item = (id, label, family, onClick) =>
      div()
        .id(id)
        .px(10)
        .py(5)
        .rounded(6)
        .cursor_pointer()
        .hover((s) => s.bg(t.hover))
        .on_click(onClick)
        .child(div().font_family(family).text_size(13.5).text_color(t.foreground).child(label));
    return v_flex()
      .id(`st-font-list-${which}`)
      .w(360)
      .on_mouse_down_out((_e, cx) => {
        this.picking = null;
        this.handle.focus();
        cx.notify();
      })
      .rounded(8)
      .bg(t.popover)
      // Let the child's native scroll run before stopping the page's wheel event.
      .on_scroll_wheel((_e, cx) => cx.stop_propagation())
      .child(
        h_flex().px(8).pt(8).pb(4)
          .child(field(t, Input.new(this.fontInput).flex_1().min_w(0).h(24).text_size(13).text_color(t.foreground), { height: 32 }).w_full()),
      )
      .child(
        div()
          .id(`st-fl-${which}`)
          .h(200)
          .p(4)
          .overflow_y_scrollbar()
          .when(!q, (el) => el.child(item(`st-fd-${which}`, `Default (${def})`, def, (_e, cx) => choose(null, cx))))
          .children(matches.map((f, i) => item(`st-fi-${which}-${i}`, f, f, (_e, cx) => choose(f, cx)))),
      );
  }

  look(t, cx) {
    const s = settings();
    const p = this.person;
    // Numbers come back from the host as 32-bit floats: 1.1 reads as 1.100000023841858.
    const same = (a, b) => (typeof a === "number" && typeof b === "number" ? Math.abs(a - b) < 1e-4 : a === b);
    const own = (key, composed, def) => !same(p[key] ?? def, composed);
    const size = (key, value, d, cx) => this.change((q) => (q[key] = Math.max(8, Math.min(32, (q[key] ?? value) + d))), cx);
    const step = (key, value, d, lo, hi, cx) => this.change((q) => (q[key] = Math.round(Math.max(lo, Math.min(hi, (q[key] ?? value) + d)) * 100) / 100), cx);
    const fontRow = (which, sizeKey, title, family, def, sizeNow) =>
      this.row(
        t,
        title,
        own(which, family, def) ? "This layout sets its own; yours shows in the others." : null,
        h_flex()
          .max_w_full()
          .flex_wrap()
          .gap(8)
          .items_center()
          .child(this.fontButton(t, which, family, def))
          // The panels' text follows zoom: they size their rows to it.
          .when(Boolean(sizeKey), (el) => el.child(this.stepper(t, `st-${sizeKey}`, `${Math.round(sizeNow)}`, (_e, cx) => size(sizeKey, sizeNow, -1, cx), (_e, cx) => size(sizeKey, sizeNow, 1, cx)))),
      );
    const typography = [
      this.row(
        t,
        "Zoom",
        "Everything: terminals, panels, text.",
        h_flex()
          .gap(8)
          .items_center()
          .child(this.stepper(t, "st-zoom", `${Math.round(s.zoom * 100)}%`, () => run("app.zoom_out"), () => run("app.zoom_in")))
          .child(this.button(t, "st-zoom-reset", "Reset", () => run("app.zoom_reset"))),
      ),
      fontRow("font", "font_size", "Terminal font", s.font_family, DEFAULT_FONT, s.font_size),
      this.row(
        t,
        "Terminal font weight",
        own("font_weight", s.font_weight, 500) ? "This layout sets its own; yours shows in the others." : null,
        this.stepper(t, "st-font_weight", `${s.font_weight}`, (_e, cx) => step("font_weight", s.font_weight, -100, 100, 900, cx), (_e, cx) => step("font_weight", s.font_weight, 100, 100, 900, cx)),
      ),
      ...[
        ["terminal_line_height", "Terminal line height", 0.8, 2, 0.1],
        ["terminal_cell_width", "Terminal cell width", 0.8, 2, 0.05],
        ["terminal_scroll_speed", "Terminal scroll speed", 0.1, 5, 0.1],
      ].map(([key, title, min, max, step]) => {
        const by = (d) => (_e, cx) => this.change((q) => (q[key] = Math.max(min, Math.min(max, Math.round(Math.round(((q[key] ?? s[key]) + d) / step) * step * 100) / 100))), cx);
        return this.row(
          t, title,
          own(key, s[key], 1) ? "This layout sets its own; yours shows in the others." : null,
          this.stepper(t, `st-${key}`, `${Math.round(s[key] * 100)}%`, by(-step), by(step)),
        );
      }),
      fontRow("ui_font", null, "Interface font", s.ui_font_family, DEFAULT_UI_FONT),
    ];
    const layoutVeil = paneVeil(layout());
    const dimNow = typeof p.unfocused_dim === "number"
      ? p.unfocused_dim
      : typeof s.unfocused_dim === "number"
        ? s.unfocused_dim
        : typeof layoutVeil === "number" ? layoutVeil : 0.5;
    const dimStep = (d) => (_e, cx) => this.change((q) => {
      const base = typeof q.unfocused_dim === "number" ? q.unfocused_dim : dimNow;
      q.unfocused_dim = Math.max(0, Math.min(1, Math.round((base + d) * 100) / 100));
    }, cx);
    const togglePerson = (id, key, value) =>
      this.toggle(t, `st-${id}`, value, (_e, cx) => this.change((q) => { q[key] = !value; }, cx));
    const animationMs = (d) => (_e, cx) => this.change((q) => {
      const base = typeof q.unfocused_dim_animation_ms === "number" ? q.unfocused_dim_animation_ms : (s.unfocused_dim_animation_ms ?? 160);
      q.unfocused_dim_animation_ms = Math.max(0, Math.min(1000, Math.round(base + d)));
    }, cx);
    const contrastStep = (d) => (_e, cx) => this.change((q) => {
      const base = typeof q.minimum_contrast === "number" ? q.minimum_contrast : (s.minimum_contrast ?? 1);
      q.minimum_contrast = Math.round(Math.max(1, Math.min(21, base + d)) * 10) / 10;
    }, cx);
    const focusRows = [
      this.row(
        t,
        "Dim unfocused panes",
        typeof p.unfocused_dim === "number"
          ? "Overrides the layout's pane veil."
          : `How much the theme background is painted over panes that aren't focused. Layout default: ${Math.round((typeof layoutVeil === "number" ? layoutVeil : 0.5) * 100)}%.`,
        this.stepper(t, "st-unfocused_dim", `${Math.round(dimNow * 100)}%`, dimStep(-0.05), dimStep(0.05)),
      ),
      this.row(
        t,
        "Animate dimming",
        "Fade panes in and out as focus moves between them.",
        togglePerson("unfocused_dim_animate", "unfocused_dim_animate", s.unfocused_dim_animate !== false),
      ),
      ...(s.unfocused_dim_animate !== false ? [this.row(
        t,
        "Focus fade duration",
        "How long the fade takes. Longer is slower; 0 turns the fade off.",
        this.stepper(t, "st-unfocused_dim_animation_ms", `${Math.round(s.unfocused_dim_animation_ms ?? 160)} ms`, animationMs(-20), animationMs(20)),
      )] : []),
      this.row(t, "Terminal scrollbars", "A slim draggable thumb at the right edge of terminal panes.", togglePerson("pane_scrollbars", "pane_scrollbars", s.pane_scrollbars !== false)),
      this.row(t, "Copy on select", "Copy a mouse selection as soon as the button is released.", togglePerson("copy_on_select", "copy_on_select", s.copy_on_select !== false)),
      this.row(t, "Programs can write the clipboard", "Allow terminal programs, including remote ones, to copy text locally.", togglePerson("clipboard_write", "clipboard_write", s.clipboard_write !== false)),
      this.row(t, "Terminal ligatures", "Use the font's programming ligatures in terminal text.", togglePerson("font_ligatures", "font_ligatures", Boolean(s.font_ligatures))),
      this.row(t, "Right-to-left terminal text", "Reorder right-to-left text in terminal panes.", togglePerson("terminal_rtl", "terminal_rtl", Boolean(s.terminal_rtl))),
      this.row(t, "Terminal bold weight", "Weight used for bold terminal text.", this.stepper(t, "st-font_weight_bold", `${s.font_weight_bold ?? 700}`, (_e, cx) => step("font_weight_bold", s.font_weight_bold ?? 700, -100, 100, 900, cx), (_e, cx) => step("font_weight_bold", s.font_weight_bold ?? 700, 100, 100, 900, cx))),
      this.row(t, "Minimum terminal contrast", "Raise low-contrast program colors to this contrast ratio; 1.0 leaves them unchanged.", this.stepper(t, "st-minimum_contrast", `${Number(s.minimum_contrast ?? 1).toFixed(1)}×`, contrastStep(-0.2), contrastStep(0.2))),
    ];
    return v_flex()
      .w_full()
      .gap(26)
      .child(this.layoutPicker(t, cx))
      .child(this.group(t, "Theme", [
        this.row(t, "Appearance", "Light or dark, or as your system is now.", this.appearancePicker(t)),
        this.row(t, "Dark", null, this.themePicker(t, false)),
        this.row(t, "Light", null, this.themePicker(t, true)),
      ], "For the layout you're in: each layout keeps its own light and dark theme."))
      .child(this.group(t, "Size and fonts", typography))
      .child(this.group(t, "Panes and focus", focusRows));
  }

  keyboard(t) {
    const choices = [
      ["auto", "Automatic (Alt on US keyboards)"],
      ["on", "Alt"],
      ["off", "Types characters"],
      ["left", "Left Option is Alt"],
      ["right", "Right Option is Alt"],
    ];
    const rows = choices.map(([value, label]) => {
      const on = (this.person.option_as_alt ?? "auto") === value;
      return listRow(t, `st-option-${value}`, { selected: on, height: 36 })
        .w_full()
        .on_click((_e, cx) => this.change((p) => { p.option_as_alt = value; }, cx))
        .child(div().size(14).flex_none().flex().items_center().justify_center()
          .when(on, (el) => el.child(icon("check", t.accent, 14))))
        .child(div().text_size(13).when(on, (el) => el.font_medium()).text_color(on ? t.foreground : t.muted).child(label));
    });
    return this.group(t, "Option key", rows, "Use Option for terminal shortcuts or to type accents and special characters.");
  }

  // Alerts ---------------------------------------------------------------

  alerts(t) {
    const sounds = this.person.sounds ?? {};
    const on = sounds.enabled !== false;
    const telemetry = this.person.telemetry !== false;
    const notification = this.person.notifications ?? "in_app";
    const file = (f) => (f ? f.split(/[\\/]/).pop() : "herdr-fluid's sound");
    return v_flex().w_full().gap(26)
      .child(this.group(t, "Notifications", [
        this.row(
          t,
          "Notification delivery",
          "Show attention notes in the app, or hand them to the operating system's notification center.",
          this.segmented(t, "st-notifications", [["in_app", "In the app"], ["system", "System"]], notification, (value, cx) => this.change((p) => { p.notifications = value; }, cx)),
        ),
      ]))
      .child(this.group(t, "Sounds", [
        this.row(
          t,
          "Play sounds",
          "When an agent needs you, and when one finishes while you're not looking. A note shows in the corner either way.",
          this.toggle(t, "st-sounds", on, (_e, cx) => this.change((p) => (p.sounds = { ...(p.sounds ?? {}), enabled: !on }), cx)),
        ),
        this.row(t, "An agent needs you", file(sounds.blocked), this.button(t, "st-play-blocked", "Play", () => playSound("blocked"))),
        this.row(t, "An agent finished", file(sounds.done), this.button(t, "st-play-done", "Play", () => playSound("done"))),
      ], "Want your own sounds? Ask your agent to set sounds.done and sounds.blocked in settings.json to an MP3."))
      .child(this.group(t, "Privacy", [
        this.row(
          t,
          "Anonymous usage data",
          "Share anonymous usage data to help improve the app.",
          this.toggle(t, "st-telemetry", telemetry, (_e, cx) => this.change((p) => { p.telemetry = !telemetry; }, cx)),
        ),
      ]));
  }

  // Sidebar ----------------------------------------------------------------

  // The header is the window's drag handle; the page list, the close button and the reset button stop presses.
  navigation(t) {
    return v_flex()
      .id("st-nav")
      .flex_none()
      .w(190)
      .h_full()
      .min_h(0)
      .bg(t.canvas)
      .child(
        h_flex()
          .flex_none()
          .px(10)
          .pt(14)
          .pb(10)
          .gap(8)
          .items_center()
          .justify_between()
          .child(div().flex_1().min_w(0).text_size(15).font_semibold().text_color(t.foreground).child("Settings"))
          .child(iconButton(t, "st-close", "x", "Close", () => this.close(), { size: 26, iconSize: 13 })),
      )
      .child(
        v_flex()
          .id("st-nav-list")
          .flex_1()
          .min_h(0)
          .px(8)
          .gap(2)
          .overflow_y_scrollbar()
          .on_mouse_down("left", (_e, cx) => cx.stop_propagation())
          .children(this.pages.map((page) => this.navItem(t, page))),
      )
      .child(
        h_flex()
          .flex_none()
          .p(8)
          .on_mouse_down("left", (_e, cx) => cx.stop_propagation())
          .child(
            uiButton(t, "st-reset", this.resetArmed ? "Reset herdr-fluid settings?" : "Reset herdr-fluid settings", (_e, cx) => this.armReset(cx), { kind: this.resetArmed ? "danger" : "ghost" })
              .whitespace_nowrap()
              .tooltip("Puts herdr-fluid's settings back to their defaults. Layouts, notes and saves are left alone."),
          ),
      );
  }

  navItem(t, page) {
    const on = page.id === this.section;
    return listRow(t, `st-s-${page.id}`, { selected: on })
      .on_click((_e, cx) => {
        this.section = page.id;
        this.picking = null;
        this.handle.focus();
        cx.notify();
      })
      .child(icon(page.icon, on ? t.accent : t.dim, 15))
      .child(div().flex_1().truncate().text_size(13).font_medium().text_color(on ? t.foreground : t.muted).child(page.title));
  }

  page(t, cx, fluid) {
    if (this.section === "look") return this.look(t, cx);
    if (this.section === "keyboard") return this.keyboard(t);
    if (this.section === "alerts") return this.alerts(t);
    return this.fluidSection(t, SCHEMA.find((s) => s.id === this.section), fluid);
  }

  // ----------------------------------------------------------------------

  render(cx) {
    const t = theme();
    const fluid = fluidSettings();
    return h_flex()
      .id("settings")
      .track_focus(this.handle)
      .when(Boolean(this.picking), (el) => el.on_action("overlay.close", (_e, cx) => {
        this.picking = null;
        this.handle.focus();
        cx.stop_propagation();
        cx.notify();
      }))
      .size_full()
      .min_h(0)
      .items_start()
      .on_key_down((e, cx) => {
        if (e.key !== "escape") return;
        cx.stop_propagation();
        if (!this.picking) return this.close();
        this.picking = null;
        this.handle.focus();
        cx.notify();
      })
      .child(this.navigation(t))
      .child(
        div()
          .relative()
          .flex_1()
          .min_w(0)
          .h_full()
          // Presses on the page belong to its controls, not to a drag of the window.
          .on_mouse_down("left", (_e, cx) => cx.stop_propagation())
          .child(
            div()
              .id("st-body")
              .size_full()
              .overflow_y_scroll()
              // Padding inside, not on the scroll area: there it counts as content and a page that fits still shows a bar.
              .child(div().px(28).py(22).child(v_flex().w_full().gap(22)
                .child(div().text_size(15).font_semibold().text_color(t.foreground).child(this.pages.find((p) => p.id === this.section)?.title ?? ""))
                .child(this.page(t, cx, fluid)))),
          )
          .child(Scrollbar.vertical("st-body").mode("always").absolute().inset_0()),
      );
  }
}
