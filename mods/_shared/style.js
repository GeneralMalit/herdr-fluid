// herdr-fluid's look, shared by every fluid mod. Flat: no cards, no outlined boxes, no
// ALL-CAPS labels. Separation comes from spacing, tone (hover/selected tints) and type weight.
// Icons live in one place, mods/fluid-chrome/<name>.svg (lucide, stroke 1.75).
import { div, svg } from "gpui-kit";
import { h_flex } from "gpui-base";

export const SIZE = {
  row: 30, // list rows
  compact: 26, // dense rows (sub-items, chips)
  iconButton: 28,
  icon: 14,
  radius: 6,
  body: 13,
  space: 14, // space group headers in the sidebar navigator
  small: 12,
  label: 11.5, // section labels: sentence case, medium weight, dim
  title: 15, // dialog titles
  hero: 20, // first-run headline
  gutter: 10, // horizontal inset of sidebar/dialog content
};

export const iconPath = (name) => `mods/fluid-chrome/${name}.svg`;

export const icon = (name, color, size = SIZE.icon) => svg(iconPath(name)).size(size).flex_none().text_color(color);

const stop = (_e, cx) => cx.stop_propagation();

// Section label ("Spaces", "Attention"): never uppercase.
export function label(t, text) {
  return div().text_size(SIZE.label).font_medium().text_color(t.dim).child(text);
}

// A square, borderless icon button. `active` gives it the selected tint.
export function iconButton(t, id, name, tip, action, opts = {}) {
  const { active = false, color, size = SIZE.iconButton, iconSize = SIZE.icon } = opts;
  return h_flex().id(id).size(size).flex_none().items_center().justify_center().rounded(SIZE.radius)
    .text_color(active ? t.foreground : color ?? t.muted)
    .when(active, (el) => el.bg(t.selected))
    .hover((s) => s.bg(t.hover).text_color(t.foreground))
    .cursor_pointer()
    .when(Boolean(tip), (el) => el.role("button").accessibility_label(tip).tooltip(tip))
    .on_mouse_down("left", stop)
    .on_click((e, cx) => { cx.stop_propagation(); action(e, cx); })
    .child(svg(iconPath(name)).size(iconSize));
}

// Text buttons. kind: "primary" (accent fill), "secondary" (tint fill), "ghost" (text only),
// "danger" (blocked-colored text). Never outlined.
export function button(t, id, text, action, opts = {}) {
  const { kind = "secondary", disabled = false } = opts;
  const bg = kind === "primary" ? t.accent : kind === "secondary" ? t.selected : null;
  const fg = kind === "primary" ? t.accent_foreground : kind === "danger" ? t.blocked : kind === "ghost" ? t.muted : t.foreground;
  return h_flex().id(id).h(30).px(12).flex_none().items_center().justify_center().rounded(SIZE.radius)
    .text_size(12.5).font_medium().text_color(fg)
    .when(Boolean(bg), (el) => el.bg(bg))
    .when(disabled, (el) => el.opacity(0.4))
    .when(!disabled, (el) => el.cursor_pointer()
      .when(kind !== "primary", (b) => b.hover((s) => s.bg(t.hover).text_color(kind === "danger" ? t.blocked : t.foreground)))
      .on_mouse_down("left", stop)
      .on_click((e, cx) => { cx.stop_propagation(); action(e, cx); }))
    .child(text);
}

// A list row: hover tint, `selected` tint. Children are added by the caller.
export function row(t, id, opts = {}) {
  const { selected = false, height = SIZE.row, indent = 0 } = opts;
  return h_flex().id(id).h(height).flex_none().pl(8 + indent).pr(8).gap(8).items_center().rounded(SIZE.radius).cursor_pointer()
    .when(selected, (el) => el.bg(t.selected))
    .hover((s) => s.bg(selected ? t.selected : t.hover));
}

const pulse = (el) => el.loop("opacity", { from: 0.3, to: 1, period: 1200, easing: "ease-in-out" });

// The one status glyph: spinner (working), pulsing dot (blocked), dot (done); null otherwise.
export function statusMark(t, status, size = 7) {
  if (status === "working") return svg(iconPath("spinner")).size(size + 5).flex_none().text_color(t.working).spin(900);
  if (status === "blocked") return pulse(div().size(size).flex_none().rounded_full().bg(t.blocked));
  if (status === "done") return div().size(size).flex_none().rounded_full().bg(t.done);
  return null;
}

// Status as words, colored text only (no pill background).
export function statusText(t, status) {
  const words = { blocked: "Needs you", done: "Done", working: "Working" }[status];
  if (!words) return null;
  return div().flex_none().text_size(SIZE.label).font_medium().text_color(t[status]).child(words);
}

// A dialog's top: title, optional dim subtitle, optional close button. The app draws the
// dialog frame; content below uses px(18).
export function dialogHeader(t, title, opts = {}) {
  const { subtitle, onClose, id = "dialog" } = opts;
  return h_flex().flex_none().px(18).pt(16).pb(10).gap(10).items_start()
    .child(div().flex_1().min_w(0).flex().flex_col().gap(3)
      .child(div().text_size(SIZE.title).font_semibold().text_color(t.foreground).child(title))
      .when(Boolean(subtitle), (el) => el.child(div().text_size(SIZE.small).text_color(t.dim).child(subtitle))))
    .when(Boolean(onClose), (el) => el.child(iconButton(t, `${id}-close`, "x", "Close", onClose, { size: 26, iconSize: 14 })));
}

// A borderless input well: wrap an Input element. Tint instead of an outline.
export function field(t, child, opts = {}) {
  const { height = 36 } = opts;
  return h_flex().h(height).flex_none().px(12).items_center().rounded(SIZE.radius).bg(t.input).text_size(13.5).text_color(t.foreground).child(child);
}
