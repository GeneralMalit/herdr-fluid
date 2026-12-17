// herdr-fluid's brand row: the app's name (also the OS window title) and the sidebar toggle.
import { View, div, svg } from "gpui-kit";
import { h_flex } from "gpui-base";
import { theme, run, window, shared, setShared, layout, setWindowTitle, nextCommand } from "herdr";
import { fluidSettings } from "./settings.js";
import { SIZE, iconButton } from "./style.js";
import { openSettings } from "./tabs.js";

// herdr-fluid: the app's name, shown in the sidebar and as the OS window title (taskbar, Alt+Tab).
const appName = () => fluidSettings()["chrome.appName"] || "herdr-fluid";

function find(node, id) {
  if (node?.id === id) return node;
  for (const child of node?.children ?? []) {
    const found = find(child, id);
    if (found) return found;
  }
  return null;
}

// The sidebar's rail goes by its width, not a flag: dragging its edge narrows it too.
const narrow = () => (find(layout(), "sidebar")?.size?.px ?? Infinity) < 160;

// To the rail, or back to the width it had. The rail is 76 px on macOS so the traffic lights fit.
function toggleSidebar() {
  if (narrow()) run("layout.resize", { id: "sidebar", px: shared("sidebar.width") ?? 264 });
  else {
    setShared("sidebar.width", find(layout(), "sidebar")?.size?.px);
    run("layout.resize", { id: "sidebar", px: window()?.platform === "macos" ? 76 : 44 });
  }
}

export default class WorkspaceChrome extends View {
  init(_props, cx) {
    this.handle = cx.focus_handle();
    cx.spawn(async () => {
      for (;;) {
        const cmd = String(await nextCommand()).split(".").pop();
        if (cmd === "settings") openSettings();
        else if (cmd === "welcome") run("mod.open", { name: "fluid-welcome" });
      }
    });
  }

  render() {
    const t = theme();
    // The OS title is a global last-call-wins value: set it when the name changes, not on every render.
    const name = appName();
    if (name !== this.title) {
      this.title = name;
      setWindowTitle(name);
    }
    const w = window();
    const collapsed = narrow();
    const mac = w?.platform === "macos";
    return h_flex().id("fluid-chrome-root").size_full().min_w(0).gap(4).items_center()
      .track_focus(this.handle)
      .on_mouse_down("left", () => this.handle.focus())
      .pl(collapsed ? 0 : 14).pr(collapsed ? 0 : 8)
      .when(collapsed, (el) => el.justify_center())
      .when(mac && !w?.fullscreen && !collapsed, (el) => el.pl(76))
      .when(!collapsed, (el) => el.child(h_flex().flex_1().min_w(0).gap(8).items_center()
        .child(svg("mods/fluid-chrome/logo.svg").size(16).flex_none().text_color(t.accent))
        .child(div().min_w(0).truncate().text_size(SIZE.body).font_semibold().text_color(t.foreground).child(name))))
      // The macOS traffic lights take the rail's top, so the toggle is hidden there.
      .when(!(collapsed && mac), (el) => el.child(iconButton(t, "sidebar-toggle", "sidebar", collapsed ? "Show sidebar" : "Hide sidebar", toggleSidebar)));
  }
}
