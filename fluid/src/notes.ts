// Notes storage shared with the mods (see local://notes-contract.md): `<home>/.herdr-fluid/notes/`.
import { readFile } from "node:fs/promises";
import { join } from "node:path";

export interface NoteInfo {
  title: string;
  created?: number;
  updated?: number;
}

export interface NotesIndex {
  version: number;
  notes: Record<string, NoteInfo>;
}

export const NOTE_ID = /^[\w.-]+$/;

export function notesDir(home: string): string {
  return join(home, ".herdr-fluid", "notes");
}

export function notesIndexPath(home: string): string {
  return join(notesDir(home), "index.json");
}

const emptyIndex = (): NotesIndex => ({ version: 1, notes: {} });

/** Reads `notes/index.json`; a missing or invalid file is treated as an empty index. */
export async function readNotesIndex(path: string): Promise<NotesIndex> {
  let raw: unknown;
  try {
    raw = JSON.parse(await readFile(path, "utf8"));
  } catch {
    return emptyIndex();
  }
  if (typeof raw !== "object" || raw === null || Array.isArray(raw)) return emptyIndex();
  const obj = raw as Record<string, unknown>;
  const notes: Record<string, NoteInfo> = {};
  if (typeof obj.notes === "object" && obj.notes !== null && !Array.isArray(obj.notes)) {
    for (const [id, value] of Object.entries(obj.notes as Record<string, unknown>)) {
      if (typeof value !== "object" || value === null) continue;
      const info = value as Record<string, unknown>;
      if (typeof info.title !== "string") continue;
      notes[id] = {
        title: info.title,
        ...(typeof info.created === "number" ? { created: info.created } : {}),
        ...(typeof info.updated === "number" ? { updated: info.updated } : {}),
      };
    }
  }
  return { version: typeof obj.version === "number" ? obj.version : 1, notes };
}

/** The stored title of a note, or its id when the index has no usable title. */
export function noteTitle(index: NotesIndex, id: string): string {
  const title = index.notes[id]?.title;
  return typeof title === "string" && title.trim().length > 0 ? title : id;
}
