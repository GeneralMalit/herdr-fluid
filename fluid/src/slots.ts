import { readFile, readdir } from "node:fs/promises";
import { basename, extname, join, resolve } from "node:path";
import type { SlotInfo } from "./cli-contract";
import { notesOf, panesOf, parseSave, type SaveFile } from "./schema";

/** Where `fluid` keeps its save slots: `<home>/.herdr-fluid/saves`. */
export function slotsDir(home: string): string {
  return join(home, ".herdr-fluid", "saves");
}

export function summarizeSave(save: SaveFile, noteTitle: (id: string) => string = (id) => id): Omit<SlotInfo, "name" | "path"> {
  const tabs = save.spaces.flatMap((space) => space.tabs);
  const panes = tabs.flatMap((tab) => panesOf(tab.root));
  const notes = tabs.flatMap((tab) => notesOf(tab.root));
  return {
    savedAt: save.savedAt,
    spaces: save.spaces.length,
    tabs: tabs.length,
    panes: panes.length + notes.length,
    agents: panes.filter((pane) => pane.running.type === "agent").length,
    spaceNames: save.spaces.map((space) => space.name),
    notes: notes.map((note) => noteTitle(note.note)),
  };
}

/** Valid save slots in `dir`, newest first. A missing dir has none; unreadable or invalid files are skipped. */
export async function listSlots(dir: string, opts: { noteTitle?: (id: string) => string } = {}): Promise<SlotInfo[]> {
  let entries: string[];
  try {
    entries = await readdir(dir);
  } catch (err) {
    if (err instanceof Error && "code" in err && err.code === "ENOENT") return [];
    throw err;
  }
  const slots = await Promise.all(
    entries
      .filter((entry) => extname(entry) === ".json")
      .map(async (entry): Promise<SlotInfo | null> => {
        const path = resolve(dir, entry);
        const save = await readSave(path);
        return save === null ? null : { name: basename(entry, ".json"), path, ...summarizeSave(save, opts.noteTitle) };
      }),
  );
  return slots
    .filter((slot): slot is SlotInfo => slot !== null)
    .sort((a, b) => Date.parse(b.savedAt) - Date.parse(a.savedAt));
}

/** The save at `path`, or null when it cannot be read, is not JSON, or fails validation. */
async function readSave(path: string): Promise<SaveFile | null> {
  try {
    return parseSave(JSON.parse(await readFile(path, "utf8")));
  } catch {
    return null;
  }
}
