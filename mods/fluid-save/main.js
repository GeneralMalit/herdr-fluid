// Palette: "Save workspace…". Saves every space, tab and split (and which agent thread each pane runs) to a slot.
import { notify } from "herdr";
import { PickList } from "./picklist.js";
import { fluid } from "./fluid.js";

const NAME = /^[\w.-]+$/;

export default class FluidSave extends PickList {
  title() { return "Save workspace"; }
  placeholder() { return "Name this save (letters, digits, . _ -)"; }
  emptyText() { return this.text().trim() ? "Use letters, digits, . _ -" : "Type a name for the save"; }

  async search(text) {
    this.slots ??= (await fluid("slots")).slots;
    const typed = text.trim();
    if (this.armed && this.armedTyped !== typed) this.armed = null;
    const rows = [];
    if (NAME.test(typed) && !this.slots.some((s) => s.name === typed)) rows.push({ id: typed, label: `Save as “${typed}”`, detail: "new" });
    for (const s of this.slots) {
      if (typed && !s.name.toLowerCase().includes(typed.toLowerCase())) continue;
      const armed = this.armed === s.name;
      rows.push({
        id: s.name,
        existing: true,
        label: armed ? `Overwrite “${s.name}”?` : `Overwrite “${s.name}”`,
        detail: armed
          ? "Select again to replace this save"
          : `${s.spaces} spaces · ${s.agents} agents${s.notes?.length ? ` · notes: ${s.notes.join(", ")}` : ""}`,
      });
    }
    return rows;
  }

  async pick(row, cx) {
    if (row.existing && this.armed !== row.id) {
      this.armed = row.id;
      this.armedTyped = this.text().trim();
      this.say(`Select “${row.id}” again to overwrite it`, cx);
      this.refresh(cx);
      cx.notify();
      return;
    }
    this.say(`Saving “${row.id}”…`, cx);
    const r = await fluid("save", row.id);
    notify({ title: `Saved “${r.name}”`, body: `${r.spaces} spaces, ${r.panes} panes, ${r.agents} agents`, level: "success" });
    this.close();
  }
}
