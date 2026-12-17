// The context bar: the work column's top row, 44px, with no tab strip. It shows the space and
// tab (program, name, status), close tab, new tab, new agent, notepad, Files/Changes
// panels, and window controls. Tabs are picked in the sidebar navigator; a wheel over the bar
// steps through them. Settings, read on every render: tabs.newAgent, tabs.notepad, tabs.panels.
import { View, div, svg, image } from "gpui-kit";
import { h_flex } from "gpui-base";
import { spaces, panes, run, theme, window, shared, setShared, layout, settings, commands, notify } from "herdr";
import { fluidSettings } from "./settings.js";
import { leadPane, tabLabel, openNewMenu, openTabMenu } from "./tabs.js";
import { newNote } from "./notes-open.js";
import { assignSpaceColors, spaceFill } from "./attention.js";
import { icon, iconButton, iconPath, statusMark, statusText } from "./style.js";

function find(node, id) {
  if (node?.id === id) return node;
  for (const child of node?.children ?? []) {
    const found = find(child, id);
    if (found) return found;
  }
  return null;
}

const stop = (_e, cx) => cx.stop_propagation();

// The lead pane's program icon, as the agents list draws it.
function programIcon(program, t) {
  if (!program?.icon) return null;
  return program.tint
    ? svg(program.icon).size(14).flex_none().text_color(t.muted)
    : image(program.icon).size(14).flex_none();
}

// Window controls for a window Herdr draws no buttons for (`window().buttons`): full height,
// flush right. Close turns the danger color on hover, as the dialogs' danger buttons do.
function caption(t, id, name, tip, action, close = false) {
  return h_flex().id(id).w(46).h_full().flex_none().items_center().justify_center()
    .text_color(t.muted).cursor_pointer().role("button").accessibility_label(tip).tooltip(tip)
    .hover((s) => (close ? s.bg(t.hover).text_color(t.blocked) : s.bg(t.hover).text_color(t.foreground)))
    .on_mouse_down("left", stop)
    .on_click((_e, cx) => { cx.stop_propagation(); action(); })
    .child(svg(iconPath(name)).size(16));
}

export default class Tabs extends View {
  init(_props, cx) {
    try { this.panels = JSON.parse(localStorage.getItem("panels") ?? "{}"); } catch { this.panels = {}; }
    if (!this.panels || typeof this.panels !== "object" || Array.isArray(this.panels)) this.panels = {};
    this.swipe = { acc: 0, steps: 0, at: 0, last: 0 };
    this.hovered = false;
    this.handle = cx.focus_handle();
  }

  // One tab per wheel notch. A touchpad or smooth-scrolling mouse sends many
  // small events per gesture: a short swipe or one smoothed notch (about
  // 25 px) switches one tab, a longer swipe keeps going a tab per 60 px, at
  // most one every 100 ms so each shows.
  wheel(e) {
    if (e.delta_lines) {
      if (e.delta_lines.y) run(e.delta_lines.y > 0 ? "tab.prev" : "tab.next");
      return;
    }
    const s = this.swipe, now = Date.now();
    // Phases often arrive only as moves (a macOS touchpad included): a pause
    // or a turn starts a new gesture.
    if (e.touch_phase === "started" || now - s.at > 250 || e.delta.y * s.acc < 0) Object.assign(s, { acc: 0, steps: 0 });
    s.at = now;
    s.acc += e.delta.y;
    const need = s.steps ? 60 : 20;
    if (Math.abs(s.acc) < need || now - s.last < 100) return;
    s.acc -= Math.sign(s.acc) * need;
    s.steps++;
    s.last = now;
    run(e.delta.y > 0 ? "tab.prev" : "tab.next");
  }

  // The side panel is remembered per space: switching shows that space's choice
  // (closed if it never had one), and opening or closing it records it.
  syncPanel(space, panel, body, enabled) {
    if (!space || !panel) return;
    const now = panel.hidden ? null : body?.active ?? null;
    if (space.id !== this.space) {
      const first = this.space === undefined;
      this.space = space.id; this.pending = null;
      if (!(first && !(space.id in this.panels))) {
        const stored = this.panels[space.id] ?? null, want = enabled.includes(stored) ? stored : null;
        if (want !== now) {
          this.pending = { want, until: Date.now() + 1000 };
          if (want) { run("layout.select", { stack: "panel-body", child: want }); run("layout.show", { id: "panel" }); }
          else run("layout.hide", { id: "panel" });
          return;
        }
      }
    }
    // Until the restore lands (or something else won), the old state isn't a choice.
    if (this.pending) {
      if (this.pending.want !== now && Date.now() < this.pending.until) return;
      this.pending = null;
    }
    if (this.panels[space.id] === now) return;
    this.panels[space.id] = now;
    localStorage.setItem("panels", JSON.stringify(this.panels));
  }

  render() {
    const t = theme();
    const cfg = fluidSettings();
    const all = panes();
    const space = spaces().find((p) => p.active);
    const tab = space?.tabs?.find((c) => c.active) ?? null;
    const lead = tab ? leadPane(tab.id, all) : null;
    const colors = assignSpaceColors(spaces(), shared("space.colors")).colors;
    const followedTabs = Array.isArray(shared("queue.followed")) ? shared("queue.followed") : [];
    const following = Boolean(tab && followedTabs.includes(tab.id));
    const mark = tab?.status === "blocked" ? statusText(t, "blocked") : statusMark(t, tab?.status);
    const progIcon = lead?.mod === "fluid-notepad" && !lead?.program?.icon ? icon("notepad", t.muted) : programIcon(lead?.program, t);

    const root = layout(), sidebar = find(root, "sidebar"), w = window();
    // Old saved rails and a dragged-narrow sidebar can be smaller than the window buttons.
    const lightsPadding = w?.platform === "macos" && w.titlebar === "none" && !w.fullscreen && root?.traffic_lights
      ? Math.max(14, (root.traffic_lights[0] + 64) / settings().zoom - (sidebar?.hidden ? 0 : sidebar?.size?.px ?? 0))
      : 14;

    // Herdr's Files and Changes side panels, shown when the settings say so; the buttons and the
    // per-space memory work as the shipped tab bar's do.
    const panels = cfg["tabs.panels"];
    const enabled = panels ? (shared("workspace.panels") ?? ["files", "changes"]) : [];
    const panel = find(root, "panel"), body = find(root, "panel-body");
    if (panels) this.syncPanel(space, panel, body, enabled);
    else if (panel && !panel.hidden) run("layout.hide", { id: "panel" });
    const panelButton = (id, iconName, tip) => {
      const on = Boolean(panel && !panel.hidden && body?.active === id);
      return iconButton(t, `bar-panel-${id}`, iconName, tip, () => {
        if (on) run("layout.hide", { id: "panel" });
        else { run("layout.select", { stack: "panel-body", child: id }); run("layout.show", { id: "panel" }); }
      }, { active: on });
    };

    const newTabTip = space ? `New tab in ${space.name}` : "New tab";
    const left = h_flex().flex_1().min_w(0).h_full().items_center().gap(8)
      .when(Boolean(space), (el) => el
        .child(div().w(3).h(14).flex_none().rounded(2).bg(spaceFill(t, colors[space.id])))
        .child(div().min_w(0).max_w(160).truncate().text_size(13).text_color(t.muted).child(space.name)))
      .when(Boolean(space) && !tab, (el) => el.child(div().text_size(12).text_color(t.dim).child("No tabs")))
      .when(Boolean(tab), (el) => el
        .child(icon("chevron-right", t.dim, 12))
        .when(Boolean(progIcon), (e) => e.child(progIcon))
        .child(div().id(`bar-tab-${tab.id}`).min_w(0).max_w(320).truncate().text_size(13).font_medium().text_color(t.foreground).cursor_pointer()
          .tooltip("Double-click to rename · Right-click for menu")
          .on_mouse_down("left", (e, cx) => { cx.stop_propagation(); if (e.click_count === 2) run("tab.rename", { id: tab.id }); })
          .on_mouse_down("right", (_e, cx) => { cx.stop_propagation(); openTabMenu(tab.id, space.id); })
          .child(tabLabel(tab, lead)))
        .when(Boolean(mark), (e) => e.child(mark))
        .child(iconButton(t, "bar-follow", following ? "pin-off" : "pin", following ? "Stop following attention in this tab" : "Follow attention in this tab", () => {
          if (!tab) return;
          const current = Array.isArray(shared("queue.followed")) ? shared("queue.followed") : [];
          if (current.includes(tab.id)) {
            setShared("queue.followed", current.filter((id) => id !== tab.id));
            return;
          }
          const canFollow = commands().some((c) => c.name === "pane.arrange" && c.args?.some((a) => a.name === "master"));
          if (!canFollow) {
            notify({ title: "Cannot follow attention", body: "This Herdr has no master panes.", level: "warning" });
            return;
          }
          run("pane.arrange", { mode: "master", tab: tab.id });
          setShared("queue.followed", [...current, tab.id]);
        }, { active: following }))
        .child(iconButton(t, "bar-close-tab", "x", "Close tab (ends its terminals)", () => run("tab.close", { id: tab.id, confirmed: true }))));

    const create = h_flex().flex_none().items_center().gap(2)
      .child(iconButton(t, "bar-new", "plus", newTabTip, () => openNewMenu()))
      .when(cfg["tabs.newAgent"], (el) => el.child(iconButton(t, "bar-agent", "agent", "New agent", () => run("mod.open", { name: "fluid-launcher" }))))
      .when(cfg["tabs.notepad"], (el) => el.child(h_flex().id("bar-notepad-group").flex_none()
        .on_mouse_down("right", (_e, cx) => { cx.stop_propagation(); run("mod.open", { name: "fluid-notepad" }); })
        .child(iconButton(t, "bar-notepad", "notepad", "New note · right-click for all notes", () => newNote()))))
      .when(enabled.includes("files"), (el) => el.child(panelButton("files", "files", "Files")))
      .when(enabled.includes("changes"), (el) => el.child(panelButton("changes", "git-compare", "Changes")));

    const caps = w?.buttons
      ? h_flex().flex_none().h_full().items_center()
        .child(caption(t, "bar-min", "win-min", "Minimize", () => run("window.minimize")))
        .child(caption(t, "bar-max", w.maximized ? "win-restore" : "win-max", w.maximized ? "Restore" : "Maximize", () => run("window.maximize")))
        .child(caption(t, "bar-close-window", "win-close", "Close window", () => run("window.close"), true))
      : null;

    return h_flex().id("fluid-tabs-root").size_full().min_w(0).pl(lightsPadding).pr(caps ? 0 : 8).gap(12).items_center()
      .track_focus(this.handle)
      .on_mouse_down("left", () => this.handle.focus())
      .on_hover((hovered, cx) => { this.hovered = hovered; cx.notify(); })
      .on_scroll_wheel((e) => this.wheel(e))
      .child(left)
      .child(h_flex().flex_none().h_full().items_center().gap(12)
        .child(create)
        .when(Boolean(caps), (el) => el.child(caps)));
  }
}
