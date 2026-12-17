// herdr-fluid settings: one object in Herdr's shared store, shared("fluid.settings"), which Herdr
// keeps in ~/.config/herdr-app/shared.json. Every mod reads it with fluidSettings(); setShared()
// re-renders every mod, so a change applies at once. SCHEMA also drives the settings dialog
// (mods/fluid-settings): add a row here and it shows up there.
import { shared, setShared } from "herdr";

export const KEY = "fluid.settings";

/** Sections of rows. Row types: "bool", "choice" (options: [value, label][]), "text" (max length),
 * "action" (a button the dialog handles by `action` id; no stored value). */
export const SCHEMA = [
  {
    id: "attention",
    title: "Attention",
    rows: [
      { key: "queue.show", type: "bool", default: true, title: "Attention pill", about: "The pill at the top right listing agents that need you or finished. Off hides it; the palette's \"Next agent that needs me\" still works." },
      { key: "queue.done", type: "bool", default: true, title: "Count finished agents", about: "Off: the pill only shows agents that need you." },
      { key: "queue.snoozeMinutes", type: "choice", default: 30, options: [[10, "10 min"], [30, "30 min"], [60, "1 hour"], [120, "2 hours"]], title: "Snooze for", about: "How long snooze hides an agent from the pill." },
    ],
  },
  {
    id: "panes",
    title: "Panes",
    rows: [
      { key: "pane.rename", type: "bool", default: true, title: "Click a name to rename", about: "On the focused pane's header. Off: a click only focuses the pane." },
      { key: "pane.threadNames", type: "bool", default: true, title: "Name agent panes after their thread", about: "An agent pane you haven't named shows its thread title instead of the program." },
    ],
  },
  {
    id: "launcher",
    title: "New agent",
    rows: [
      { key: "launcher.folder", type: "choice", default: "ask", options: [["ask", "Ask each time"], ["here", "Focused pane's folder"]], title: "Where to start", about: "Ask, or start right away where the focused pane is." },
    ],
  },
  {
    id: "tabs",
    title: "Tab bar",
    rows: [
      { key: "tabs.newAgent", type: "bool", default: true, title: "New agent button" },
      { key: "tabs.notepad", type: "bool", default: true, title: "Notepad button" },
      { key: "tabs.panels", type: "bool", default: false, title: "Files and Changes buttons", about: "Herdr's own side panels. herdr-fluid hides them." },
    ],
  },
  {
    id: "notepad",
    title: "Notepad",
    rows: [
      { key: "notepad.direction", type: "choice", default: "right", options: [["right", "To the right"], ["down", "Below"]], title: "Open notes" },
    ],
  },
  {
    id: "saves",
    title: "Save & load",
    rows: [
      { action: "saveState", type: "action", title: "Save workspace", about: "Saves every space, tab and pane, and which agent thread each pane runs, to a named save.", label: "Save…" },
      { action: "loadState", type: "action", title: "Load workspace", about: "Loading only adds spaces, tabs and panes. It never closes anything.", label: "Load…" },
      { action: "openSaves", type: "action", title: "Saves folder", about: "Every save is one JSON file in ~/.herdr-fluid/saves.", label: "Open" },
    ],
  },
  {
    id: "window",
    title: "Window",
    rows: [
      { key: "chrome.appName", type: "text", default: "herdr-fluid", max: 40, title: "App name", about: "In the sidebar and the window title (taskbar, Alt+Tab)." },
    ],
  },
];

const ROWS = new Map(SCHEMA.flatMap((s) => s.rows).filter((r) => r.key).map((r) => [r.key, r]));

export const DEFAULTS = Object.freeze(Object.fromEntries([...ROWS.values()].map((r) => [r.key, r.default])));

/** The value as this row stores it, or undefined when it is not a valid value for the row. */
export function validValue(key, value) {
  const row = ROWS.get(key);
  if (!row) return undefined;
  if (row.type === "bool") return typeof value === "boolean" ? value : undefined;
  if (row.type === "choice") return row.options.some(([v]) => v === value) ? value : undefined;
  if (row.type === "text") {
    if (typeof value !== "string") return undefined;
    return value.replace(/\s+/g, " ").trim().slice(0, row.max) || row.default;
  }
  return undefined;
}

/** Every setting: the stored value where it is valid, else the default. Unknown keys are dropped. */
export function normalizeSettings(raw) {
  const out = { ...DEFAULTS };
  if (!raw || typeof raw !== "object" || Array.isArray(raw)) return out;
  for (const key of ROWS.keys()) {
    const value = validValue(key, raw[key]);
    if (value !== undefined) out[key] = value;
  }
  return out;
}

/** The stored changes with `key` set to `value`; a default value is dropped so defaults can change later. */
export function withSetting(raw, key, value) {
  const valid = validValue(key, value);
  if (valid === undefined) throw new Error(`invalid value for ${key}`);
  const next = {};
  const current = normalizeSettings(raw);
  for (const k of ROWS.keys()) if (k !== key && current[k] !== DEFAULTS[k]) next[k] = current[k];
  if (valid !== DEFAULTS[key]) next[key] = valid;
  return next;
}

export function fluidSettings() {
  return normalizeSettings(shared(KEY));
}

export function setSetting(key, value) {
  setShared(KEY, withSetting(shared(KEY), key, value));
}

export function resetSettings() {
  setShared(KEY, {});
}
