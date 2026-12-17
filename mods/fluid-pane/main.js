// A split pane's header: the pane frame's header, 30px, on split panes only (a lone pane has
// none). Layouts that frame their panes set it:
//   { "tab": "active", "pane": { "header": { "content": { "mod": "fluid-pane" } } } }
// herdr-fluid: the shipped header plus click-to-rename, with no frame of its own.
// Shows the program's icon, the pane's name or the terminal's title, the folder, and the agent's
// status. The pane's own split/zoom/close controls sit at the right of its header.
// Props from the app: { pane, terminal }. Click the header to focus. Click the focused pane's
// name to rename it (pane.rename; kept with the tab); an agent pane with no name shows its
// thread title (naming.js). Settings: pane.rename off makes a name click only focus.

import { View, div, svg, image } from "gpui-kit";
import { h_flex } from "gpui-base";
import { panes, props, run, theme, home } from "herdr";
import { displayName } from "./naming.js";
import { fluidSettings } from "./settings.js";
import { iconButton, statusMark, statusText } from "./style.js";

const BUTTON = { size: 26, iconSize: 14 };

function programIcon(program, size, color) {
  if (!program?.icon) return null;
  return program.tint
    ? svg(program.icon).size(size).flex_none().text_color(color)
    : image(program.icon).w(size).h(size).flex_none();
}

// The folder's own name (~ for home); the full path is the tooltip.
function folder(cwd) {
  if (!cwd) return "";
  const norm = (s) => s.replace(/[\\/]+$/, "").toLowerCase();
  if (norm(cwd) === norm(home())) return "~";
  const parts = cwd.split(/[\\/]/).filter(Boolean);
  return parts[parts.length - 1] ?? cwd;
}

export default class Pane extends View {
  init(_props, cx) {
    this.hovered = false;
  }

  me() {
    return panes().find((p) => p.pane === props()?.pane);
  }

  render() {
    const t = theme();
    const p = this.me();
    if (!p) return div();
    const settings = fluidSettings();
    const name = displayName(p, { threadNames: settings["pane.threadNames"] });
    const pane = p.pane;
    const mark = p.status === "blocked" ? statusText(t, "blocked") : statusMark(t, p.status, 7);
    const pic = programIcon(p.program, 13, p.focused ? t.accent : t.dim);
    return h_flex()
      .id(`pane-head-${pane}`)
      .size_full()
      .px(10)
      .gap(8)
      .items_center()
      .text_size(12)
      .on_hover((hovered, cx) => { this.hovered = hovered; cx.notify(); })
      .on_click(() => run("pane.focus", { pane }))
      .when(Boolean(pic), (el) => el.child(pic))
      .child(div().id(`pane-name-${pane}`).flex_none().truncate().max_w(260).px(4).py(1).rounded(4).font_medium()
        .text_color(p.focused ? t.foreground : t.muted)
        .cursor_pointer().hover((s) => s.bg(t.hover))
        .tooltip(settings["pane.rename"] && p.focused ? "Click to rename pane" : "Click to focus pane")
        .on_click((_e, cx) => { cx.stop_propagation(); run(settings["pane.rename"] && p.focused ? "pane.rename" : "pane.focus", { pane }); })
        .child(name))
      .child(div().id(`pane-for-${pane}`).min_w(0).flex_1().truncate().text_color(t.dim)
        .tooltip(p.cwd ?? "")
        .child(folder(p.cwd)))
      .when(Boolean(mark), (el) => el.child(mark))
      .child(h_flex().flex_none().items_center().gap(1).opacity(p.focused ? 1 : 0.65)
        .child(iconButton(t, `ph-r-${pane}`, "split-right", "Split right", () => run("pane.split", { direction: "right", pane }), BUTTON))
        .child(iconButton(t, `ph-d-${pane}`, "split-down", "Split down", () => run("pane.split", { direction: "down", pane }), BUTTON))
        .child(iconButton(t, `ph-z-${pane}`, p.zoomed ? "unzoom" : "zoom", p.zoomed ? "Unzoom pane" : "Zoom pane", () => run("pane.zoom", { pane }), { ...BUTTON, active: p.zoomed }))
        .child(iconButton(t, `ph-x-${pane}`, "x", p.terminal ? "Close pane (ends its terminal)" : "Close pane", () => run("pane.close", { pane }), BUTTON)));
  }
}
