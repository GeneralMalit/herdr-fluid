// herdr-fluid's sidebar: a vertical tab navigator. Spaces are group headers and each one's tabs
// nest under it independently; an active space starts open until the person collapses it.
// Attention lists the agents that need you or have finished, and any working outside the active
// space. The footer holds the workspace and settings buttons. Narrower than 160 px
// it becomes a rail of icons.
import { View, div, svg, image } from "gpui-kit";
import { h_flex, v_flex, ScrollHandle } from "gpui-base";
import { agents, spaces, panes, theme, run, shared, setShared, layout, window, checking } from "herdr";
import { threadTitle } from "./naming.js";
import { fluidSettings } from "./settings.js";
import { assignSpaceColors, classifyAgents, formatAge, spaceFill } from "./attention.js";
import { SIZE, button, icon, iconButton, label, row, statusMark } from "./style.js";
import { leadPane, openSettings, openSpaceMenu, openTabMenu, tabLabel } from "./tabs.js";

const RAIL_BELOW = 160;
// Space id -> open (true) or closed (false), once the person has chosen or the space was active.
const EXPANDED_KEY = "side.expanded";

function expandedState() {
  const raw = shared(EXPANDED_KEY);
  const state = {};
  if (raw && typeof raw === "object" && !Array.isArray(raw)) {
    for (const [id, open] of Object.entries(raw)) if (typeof open === "boolean") state[id] = open;
  }
  return state;
}

function find(node, id) {
  if (node?.id === id) return node;
  for (const child of node?.children ?? []) {
    const found = find(child, id);
    if (found) return found;
  }
  return null;
}

export default class FluidSide extends View {
  init(_props, cx) {
    this.scroll = ScrollHandle.new();
    this.railScroll = ScrollHandle.new();
    this.hovered = null;
    this.pressed = null;
    this.revealed = null;
    this.agentScroll = ScrollHandle.new();
    // Idle agents stay folded until asked for.
    this.quietOpen = false;
    this.tick(cx);
  }

  // Ages and stale marks move with time: repaint every 30 s while the window is visible.
  tick(cx) {
    cx.timer.after(30000, () => {
      if (window()?.visible) cx.notify();
      this.tick(cx);
    });
  }

  isOpen(space, expanded) {
    const chosen = expanded[space.id];
    return typeof chosen === "boolean" ? chosen : Boolean(space.active);
  }

  setOpen(id, open, cx) {
    const next = { ...expandedState(), [id]: Boolean(open) };
    setShared(EXPANDED_KEY, next);
    cx?.notify?.();
  }

  // The first time a space is active it starts open, and stays open when another space is shown.
  syncExpanded(list) {
    const state = expandedState();
    let changed = false;
    for (const s of list) {
      if (s.active && state[s.id] === undefined) {
        state[s.id] = true;
        changed = true;
      }
    }
    if (changed && !checking()) setShared(EXPANDED_KEY, state);
    return state;
  }

  openWelcome() {
    run("mod.open", { name: "fluid-welcome" });
  }

  header(t) {
    return h_flex().flex_none().h(36).pl(10).pr(4).items_center().justify_between()
      .child(label(t, "Spaces"))
      .child(iconButton(t, "fluid-side-new", "plus", "New space (What are you working on?)", () => this.openWelcome()));
  }

  // A group header: chevron to expand or fold without switching, colour mark, name and dim count.
  // Clicking the row selects the space and opens it when folded, folds it when open.
  spaceRow(t, s, fill, open, count) {
    const active = Boolean(s.active);
    const key = `space-${s.id}`;
    const mark = statusMark(t, s.status);
    const chevron = h_flex().size(16).flex_none().items_center().justify_center().rounded(SIZE.radius)
      .cursor_pointer()
      .tooltip(open ? "Collapse space" : "Expand space")
      .hover((st) => st.bg(t.hover))
      .on_mouse_down("left", (_e, cx) => cx.stop_propagation())
      .on_click((_e, cx) => {
        cx.stop_propagation();
        this.setOpen(s.id, !open, cx);
      })
      .child(icon(open ? "chevron-down" : "chevron-right", active ? t.muted : t.dim, 12));
    return row(t, `fluid-space-${s.id}`, { height: 34 }).mx(6).mt(s === this.firstSpace ? 2 : 0).pl(4).pr(6).gap(6)
      .tooltip(`${[s.name, s.branch].filter(Boolean).join(" · ")} · Right-click for rename, new tab, close`)
      .on_hover((over, cx) => {
        this.hovered = over ? key : this.hovered === key ? null : this.hovered;
        cx.notify();
      })
      .on_click((_e, cx) => {
        this.setOpen(s.id, !open, cx);
        if (!active) run("space.select", { id: s.id });
      })
      .on_mouse_down("right", (_e, cx) => {
        cx.stop_propagation();
        openSpaceMenu(s.id);
      })
      .child(chevron)
      .child(div().w(3).h(16).flex_none().rounded(2).bg(fill))
      .child(div().flex_1().min_w(0).truncate().text_size(SIZE.space).text_color(active ? t.foreground : t.muted)
        .when(active, (el) => el.font_semibold())
        .when(!active, (el) => el.font_medium())
        .child(s.name))
      .when(Boolean(mark), (el) => el.child(mark))
      .when(this.hovered === key, (el) => el.child(iconButton(t, `fluid-space-new-${s.id}`, "plus", "New tab in this space",
        () => run("tab.new", { space: s.id }), { size: 24, iconSize: 12 })))
      .when(this.hovered === key, (el) => el.child(iconButton(t, `fluid-space-close-${s.id}`, "x", "Close space (ends its terminals)…",
        () => run("space.close", { id: s.id }), { size: 24, iconSize: 12 })))
      .when(this.hovered !== key, (el) => el.child(div().flex_none().text_size(SIZE.label).text_color(t.dim).child(String(count))));
  }

  // A quiet row at the end of an open space's tabs: the discoverable way to add
  // another tab to this space (works even when the space currently has zero tabs).
  newTabRow(t, s) {
    const key = `new-tab-${s.id}`;
    return row(t, `fluid-tab-new-${s.id}`, { height: 26, indent: 27 }).mx(6).gap(6)
      .tooltip(`New tab in ${s.name}`)
      .on_hover((over, cx) => {
        this.hovered = over ? key : this.hovered === key ? null : this.hovered;
        cx.notify();
      })
      .on_click(() => run("tab.new", { space: s.id }))
      .child(icon("plus", this.hovered === key ? t.muted : t.dim, 12))
      .child(div().flex_1().min_w(0).truncate().text_size(SIZE.small).text_color(this.hovered === key ? t.muted : t.dim).child("New tab"));
  }

  tabRow(t, s, c, lead, fill) {
    const key = `tab-${c.id}`;
    const active = Boolean(s.active) && Boolean(c.active);
    const name = tabLabel(c, lead);
    const program = lead?.program;
    const ink = active ? t.foreground : t.dim;
    const glyph = !program?.icon ? icon(lead?.mod === "fluid-notepad" ? "notepad" : "terminal", active ? t.accent : t.dim)
      : program.tint ? svg(program.icon).size(SIZE.icon).flex_none().text_color(ink)
      : image(program.icon).size(SIZE.icon).flex_none();
    const mark = statusMark(t, c.status, 6);
    return row(t, `fluid-tab-${c.id}`, { selected: active, height: 28, indent: 27 }).mx(6).relative()
      .tooltip(`${name} · Double-click to rename, right-click for menu`)
      .on_hover((over, cx) => {
        this.hovered = over ? key : this.hovered === key ? null : this.hovered;
        cx.notify();
      })
      .on_mouse_down("left", (e, cx) => {
        cx.stop_propagation();
        this.pressed = { space: s.id, tab: c.id };
        if (e.click_count === 2) run("tab.rename", { id: c.id });
      })
      // Press on this tab and release on another of the same space: the pressed tab moves there.
      .on_mouse_up("left", () => {
        const from = this.pressed;
        this.pressed = null;
        if (!from) return;
        if (from.space === s.id && from.tab !== c.id) {
          run("tab.move", { id: from.tab, index: s.tabs.findIndex((x) => x.id === c.id) + 1 });
        } else if (from.tab === c.id) {
          if (!s.active) run("space.select", { id: s.id });
          run("tab.select", { id: c.id });
        }
      })
      .on_mouse_down("right", (_e, cx) => {
        cx.stop_propagation();
        openTabMenu(c.id, s.id);
      })
      .child(div().absolute().left(26).top(0).bottom(0).w(1).bg(fill).opacity(0.32))
      .when(active, (el) => el.child(div().absolute().left(0).top(5).w(3).h(18).rounded(2).bg(t.accent)))
      .child(glyph)
      .child(div().flex_1().min_w(0).truncate().text_size(SIZE.small).text_color(ink).when(active, (el) => el.font_semibold()).child(name))
      .when(Boolean(mark), (el) => el.child(mark))
      .when(Boolean(c.zoomed), (el) => el.child(icon("zoom", t.dim, 12)))
      .when(this.hovered === key || active, (el) => el.child(iconButton(t, `fluid-tab-close-${c.id}`, "x", "Close tab (ends its terminals)",
        () => run("tab.close", { id: c.id, confirmed: true }), { size: 24, iconSize: 12 })).on_mouse_up("left", (_e, cx) => cx.stop_propagation()));
  }

  agentRow(t, a) {
    const key = `agent-${a.address}`;
    const settings = fluidSettings();
    const thread = settings["pane.threadNames"] ? threadTitle(a.title, a.program?.name) : "";
    const title = a.pane_name || thread || (settings["pane.threadNames"] ? a.title : "") || a.program?.name || a.address;
    const where = [a.space_name, a.tab_name].filter(Boolean).join(" · ");
    const hovered = this.hovered === key;
    const mark = statusMark(t, a.status) ?? div().size(7).flex_none().rounded_full().bg(t.dim).opacity(0.5);
    const age = a.stale ? "Taking long" : formatAge(a.ageMs);
    return row(t, `fluid-agent-${a.address}`, { height: 40, selected: Boolean(a.focused) }).mx(6).mt(2)
      .tooltip(`${where}${a.program?.name ? ` · ${a.program.name}` : ""}`.trim())
      .on_hover((over, cx) => {
        this.hovered = over ? key : this.hovered === key ? null : this.hovered;
        cx.notify();
      })
      .on_click(() => run("pane.focus", { pane: a.pane }))
      .child(mark)
      .child(v_flex().flex_1().min_w(0).gap(1)
        .child(div().truncate().text_size(SIZE.body).text_color(a.status === "idle" ? t.muted : t.foreground).child(title))
        .when(Boolean(where), (el) => el.child(div().truncate().text_size(SIZE.label).text_color(t.dim).child(where))))
      .when(Boolean(age), (el) => el.child(div().flex_none().text_size(SIZE.label).text_color(a.stale ? t.working : t.dim).child(age)));
  }

  groupLabel(t, text, count, color) {
    return h_flex().h(26).mt(6).pl(12).pr(12).gap(6).items_center()
      .child(div().text_size(SIZE.label).font_medium().text_color(color ?? t.dim).child(text))
      .child(div().text_size(SIZE.label).text_color(t.dim).child(String(count)));
  }

  // Every agent, grouped by what it needs from you: needs you, working, done, then idle (folded).
  agentsPanel(t, groups) {
    const total = groups.needs.length + groups.working.length + groups.done.length + groups.quiet.length;
    if (total === 0) return null;
    const items = [];
    const section = (text, list, color) => {
      if (list.length === 0) return;
      items.push(this.groupLabel(t, text, list.length, color));
      for (const a of list) items.push(this.agentRow(t, a));
    };
    section("Needs you", groups.needs, t.blocked);
    section("Working", groups.working, t.working);
    section("Done", groups.done, t.done);
    if (groups.quiet.length > 0) {
      const open = this.quietOpen;
      items.push(h_flex().id("fluid-agents-quiet").h(26).mt(6).mx(6).pl(6).pr(6).gap(6).items_center().rounded(SIZE.radius).cursor_pointer()
        .hover((s) => s.bg(t.hover))
        .on_click((_e, cx) => { this.quietOpen = !open; cx.notify(); })
        .child(icon(open ? "chevron-down" : "chevron-right", t.dim, 12))
        .child(div().text_size(SIZE.label).font_medium().text_color(t.dim).child("Idle"))
        .child(div().text_size(SIZE.label).text_color(t.dim).child(String(groups.quiet.length))));
      if (open) for (const a of groups.quiet) items.push(this.agentRow(t, a));
    }
    return v_flex().flex_none().min_h(0).max_h(340).pt(8)
      .child(h_flex().flex_none().h(28).pl(12).pr(10).items_center().justify_between()
        .child(label(t, "Agents"))
        .child(div().text_size(SIZE.label).text_color(t.dim).child(String(total))))
      .child(v_flex().id("fluid-agents-list").flex_1().min_h(0).pb(6).overflow_y_scrollbar().mode("hover").track_scroll(this.agentScroll).children(items));
  }

  footer(t) {
    return h_flex().flex_none().h(40).pl(6).pr(4).gap(4).items_center()
      .child(div().flex_1())
      .child(iconButton(t, "fluid-side-save", "save", "Save workspace…", () => run("mod.open", { name: "fluid-save" })))
      .child(iconButton(t, "fluid-side-load", "folder-open", "Load workspace…", () => run("mod.open", { name: "fluid-load" })))
      .child(iconButton(t, "fluid-side-settings", "settings", "Settings", () => openSettings()));
  }

  // Spaces with their tabs, one flat list of direct children so scroll_to_item can reveal the
  // active row by index. The agents panel sits below it with its own scroll.
  navigator(t, list, allPanes, groups, colors, expanded) {
    const items = [];
    this.firstSpace = list[0];
    let reveal = null;
    let revealKey = null;
    if (list.length === 0) {
      items.push(h_flex().px(10).pt(6).child(button(t, "fluid-side-start", "Start a space", () => this.openWelcome(), { kind: "secondary" })));
    }
    for (const s of list) {
      const open = this.isOpen(s, expanded);
      const tabs = s.tabs ?? [];
      const fill = spaceFill(t, colors[s.id]);
      if (s.active) {
        reveal = items.length;
        revealKey = `space-${s.id}`;
      }
      items.push(this.spaceRow(t, s, fill, open, tabs.length));
      if (!open) continue;
      for (const c of tabs) {
        if (s.active && c.active) {
          reveal = items.length;
          revealKey = `tab-${c.id}`;
        }
        items.push(this.tabRow(t, s, c, leadPane(c.id, allPanes), fill));
      }
      items.push(this.newTabRow(t, s));
    }
    // Reveal the active row when it changes, so scrolling away from it stays put.
    if (reveal !== null && revealKey !== this.revealed) {
      this.revealed = revealKey;
      this.scroll.scroll_to_item(reveal);
    }
    const agentsPanel = this.agentsPanel(t, groups);
    return v_flex().id("fluid-side-root").size_full().min_h(0).text_size(SIZE.body)
      .on_mouse_up("left", () => { this.pressed = null; })
      .child(this.header(t))
      .child(v_flex().flex_1().min_h(0).pb(10).overflow_y_scrollbar().mode("hover").track_scroll(this.scroll).children(items))
      .when(Boolean(agentsPanel), (el) => el.child(agentsPanel))
      .child(this.footer(t));
  }

  // Narrow: each space as a swatch, the active space's tabs as their program icons, then the
  // workspace and settings buttons.
  rail(t, list, allPanes, colors) {
    const railButton = (id, tip, action, glyph, active = false, status = null, onRight = null) => {
      const mark = statusMark(t, status, 6);
      return h_flex().id(id).size(SIZE.iconButton).flex_none().items_center().justify_center().rounded(SIZE.radius).relative()
        .when(active, (el) => el.bg(t.selected))
        .hover((s) => s.bg(t.hover))
        .cursor_pointer()
        .tooltip(tip)
        .on_click(action)
        .when(Boolean(onRight), (el) => el.on_mouse_down("right", (e, cx) => {
          cx.stop_propagation();
          onRight(e, cx);
        }))
        .child(glyph)
        .when(Boolean(mark), (el) => el.child(div().absolute().top(3).right(3).child(mark)));
    };
    const cells = list.flatMap((s) => {
      const swatch = railButton(`fluid-space-${s.id}`, `${s.name} · Right-click for rename, close`, () => run("space.select", { id: s.id }),
        div().size(12).rounded(3).bg(spaceFill(t, colors[s.id])), Boolean(s.active), s.status, () => openSpaceMenu(s.id));
      if (!s.active) return [swatch];
      const tabs = (s.tabs ?? []).map((c) => {
        const lead = leadPane(c.id, allPanes);
        const program = lead?.program;
        const ink = c.active ? t.foreground : t.muted;
        const glyph = !program?.icon ? icon(lead?.mod === "fluid-notepad" ? "notepad" : "terminal", t.dim, SIZE.icon)
          : program.tint ? svg(program.icon).size(SIZE.icon).text_color(ink)
          : image(program.icon).size(SIZE.icon);
        return railButton(`fluid-tab-${c.id}`, `${tabLabel(c, lead)} · Right-click for menu`, () => run("tab.select", { id: c.id }), glyph, Boolean(c.active), c.status, () => openTabMenu(c.id, s.id));
      });
      return [swatch, ...tabs, railButton(`fluid-space-new-${s.id}`, "New tab in this space", () => run("tab.new", { space: s.id }), icon("plus", t.muted))];
    });
    return v_flex().size_full().min_h(0).py(6).gap(4).items_center()
      .child(railButton("fluid-side-new", "What are you working on?", () => this.openWelcome(), icon("plus", t.muted)))
      .child(v_flex().flex_1().min_h(0).w_full().gap(4).items_center().overflow_y_scrollbar().mode("hover").track_scroll(this.railScroll).children(cells))
      .child(railButton("fluid-side-save", "Save workspace…", () => run("mod.open", { name: "fluid-save" }), icon("save", t.muted)))
      .child(railButton("fluid-side-load", "Load workspace…", () => run("mod.open", { name: "fluid-load" }), icon("folder-open", t.muted)))
      .child(railButton("fluid-side-settings", "Settings", () => openSettings(), icon("settings", t.muted)));
  }

  render() {
    const t = theme();
    const list = spaces();
    const allPanes = panes();
    const groups = classifyAgents(agents(), Date.now());
    const assigned = assignSpaceColors(list, shared("space.colors"));
    if (assigned.changed && !checking()) setShared("space.colors", assigned.colors);
    const expanded = this.syncExpanded(list);
    const width = find(layout(), "sidebar")?.size?.px ?? 264;
    if (width < RAIL_BELOW) return this.rail(t, list, allPanes, assigned.colors);
    return this.navigator(t, list, allPanes, groups, assigned.colors, expanded);
  }
}
