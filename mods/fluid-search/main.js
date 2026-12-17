// Palette: "Search panes and notes…". Type to find a pane by name, folder, agent thread or screen text,
// or a note by its title or text; Enter opens it.
import { run, spaces } from "herdr";
import { PickList } from "./picklist.js";
import { fluid } from "./fluid.js";
import { ageLabel, listNotes, searchNotes } from "./notes.js";
import { openNote } from "./notes-open.js";

export default class FluidSearch extends PickList {
  title() {
    return "Search panes and notes";
  }

  placeholder() {
    return "Search names, folders, agent threads, screens and notes…";
  }

  hint() {
    return "Type 3+ characters to search thread text and terminal screens";
  }

  emptyText() {
    return this.text().trim() ? "No matches" : "Type to search";
  }

  async search(text) {
    const q = text.trim();
    if (!q) return [];
    const { hits } = await fluid("search", q);
    let notesList = [];
    try {
      this.notes ??= await listNotes();
      notesList = this.notes;
    } catch {
      this.notes = null;
    }
    const spaceName = (id) => (id ? spaces().find((s) => s.id === id)?.name || "Closed space" : "");
    const notes = searchNotes(notesList, q, 10).map((n) => ({
      noteId: n.id,
      label: n.title,
      detail: ["Note", spaceName(n.space), ageLabel(n.updated), n.snippet].filter(Boolean).join(" · "),
    }));
    return [
      ...hits.map((h) => ({
        terminal: h.terminal,
        label: h.snippet || h.where || h.terminal,
        detail: [[h.space, h.tab].filter(Boolean).join(" / "), h.where].filter(Boolean).join(" · "),
      })),
      ...notes,
    ];
  }

  pick(row) {
    if (row.noteId) openNote(row.noteId);
    else run("pane.focus", { terminal: row.terminal });
    this.close();
  }
}
