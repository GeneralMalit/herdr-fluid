// Tab naming and app-level openers shared by the sidebar navigator and the context bar.
import { panes, openOverlay } from "herdr";

// Same as the agents mod: drops a status glyph, keeps a leading bracket or quote.
const clean = (s) => (s ?? "").replace(/^[^\p{L}\p{N}\p{Ps}\p{Pi}]+/u, "").replace(/^\[ [!.] \] /, "").trim();

// The pane that speaks for a tab: its agent pane, else its first pane.
export function leadPane(tabId, list = panes()) {
  return list.find((p) => p.tab === tabId && p.program?.agent) ?? list.find((p) => p.tab === tabId) ?? null;
}

// A tab Herdr named (unnamed, or after its program) follows its agent's live
// title, as the agents list does; a name the person gave stays.
export function tabLabel(tab, lead) {
  const prog = lead?.program?.name;
  const base = tab.named ? tab.name : prog ?? (lead?.mod === "fluid-notepad" ? "Note" : "Terminal");
  if (!lead?.program?.agent) return base;
  const live = clean(lead.title);
  // clean() would strip a path's leading ~ or /: test the title with only its status glyph gone.
  const path = /^[~/]|^[A-Za-z]:\\/.test((lead.title ?? "").replace(/^[^\p{L}\p{N}~/]+/u, ""));
  const telling = live && live !== lead.terminal && live !== prog && !path && !live.includes("@") && live.toLowerCase() !== lead.program.key;
  return (tab.name === prog || !tab.named) && telling ? live : base;
}

export function openSettings(section) {
  openOverlay({ mod: "fluid-settings", kind: "window", key: "settings", width: 900, height: 620, props: section ? { section } : {} });
}

export function openNewMenu() {
  openOverlay({ mod: "new-menu", kind: "popup", width: 250, height: 512 });
}

export function openTabMenu(tabId, spaceId) {
  openOverlay({ mod: "menu", kind: "popup", width: 200, props: { tab: "tab", target: { id: tabId, space: spaceId } } });
}

export function openSpaceMenu(spaceId) {
  openOverlay({ mod: "menu", kind: "popup", width: 200, props: { tab: "space", target: { id: spaceId } } });
}
