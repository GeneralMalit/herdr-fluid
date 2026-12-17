// Palette: "Load workspace…". Pick a save, then load all of it or one space. Loading only adds spaces, tabs and panes.
import { notify } from "herdr";
import { PickList } from "./picklist.js";
import { fluid } from "./fluid.js";

function ago(iso) {
  const min = Math.floor((Date.now() - Date.parse(iso)) / 60000);
  if (min < 1) return "just now";
  if (min < 60) return `${min} min ago`;
  const h = Math.floor(min / 60);
  return h < 24 ? `${h} h ago` : `${Math.floor(h / 24)} d ago`;
}

export default class FluidLoad extends PickList {
  init(props, cx) { this.stage = "slots"; super.init(props, cx); }
  title() { return this.stage === "slots" ? "Load workspace" : `Load “${this.slot.name}”`; }
  placeholder() { return "Filter saves…"; }
  emptyText() { return "No saved workspaces yet. Save one from the sidebar."; }

  async search(text) { return this.stage === "slots" ? this.slotRows(text) : this.planRows(); }

  async slotRows(text) {
    this.slots ??= (await fluid("slots")).slots;
    const q = text.trim().toLowerCase();
    return this.slots
      .filter((s) => s.name.toLowerCase().includes(q))
      .map((slot) => ({
        kind: "slot",
        slot,
        label: slot.name,
        detail: [
          `${slot.spaces} spaces`,
          `${slot.agents} agents`,
          ...(slot.notes?.length ? [`notes: ${slot.notes.join(", ")}`] : []),
          ago(slot.savedAt),
        ].join(" · "),
      }));
  }

  planRows() {
    const { plan } = this;
    if (plan.notes?.length) this.status = { text: plan.notes.join(" · ").slice(0, 160) };
    return [
      { kind: "all", label: `Load everything (${plan.spaces.length} spaces)`, detail: `${plan.steps} steps` },
      ...plan.spaces.map((s) => ({ kind: "space", index: s.index, label: `Only “${s.name}”`, detail: `${s.tabs} tabs · ${s.agents} agents` })),
      { kind: "back", label: "← Back" },
    ];
  }

  async pick(row, cx) {
    if (row.kind === "slot") {
      this.slot = row.slot;
      this.plan = await fluid("load", row.slot.name, "--dry-run");
      this.stage = "confirm";
      this.resetInput();
      this.refresh(cx);
      return;
    }
    if (row.kind === "back") { this.stage = "slots"; this.resetInput(); this.refresh(cx); return; }
    this.say("Loading…", cx);
    const args = ["load", this.slot.name, "--apply"];
    if (row.kind === "space") args.push("--spaces", String(row.index));
    const r = await fluid(...args);
    if (r.ok) notify({ title: `Loaded “${this.slot.name}”`, body: `${r.steps} steps`, level: "success" });
    else notify({ title: "Load stopped", body: r.failed?.error ?? "unknown error", level: "error" });
    this.close();
  }
}
