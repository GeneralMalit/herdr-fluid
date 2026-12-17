// Notes: Markdown bodies in ~/.herdr-fluid/notes/<id>.md, and index.json with each note's title,
// space and times. The notepad panes, the notes library, search and the tabs bar all go through
// this module. The fluid CLI reads the same files (fluid/src/notes.ts).
import { exec, home, readTextFile, writeTextFile, shared, setShared, window } from "herdr";

const ID = /^[\w.-]+$/;
const PREVIEW_MAX = 120;
const OPEN_KEY = "fluid.notes.open";

export const DEFAULT_TITLE = "Untitled";
export const validId = (id) => typeof id === "string" && ID.test(id);
export const newId = () => Date.now().toString(36) + Math.random().toString(36).slice(2, 6);

const dir = () => `${home()}/.herdr-fluid/notes`;
const indexPath = () => `${dir()}/index.json`;

function bodyPath(id) {
  if (!validId(id)) throw new Error(`Bad note id: ${id}`);
  return `${dir()}/${id}.md`;
}

const clip = (s, max) => (s.length > max ? s.slice(0, max) : s);
const withoutMarker = (line) => line.replace(/^#{1,6}\s+/, "");

// A title as stored: one trimmed line, or "Untitled" when blank.
export function cleanTitle(text) {
  const title = typeof text === "string" ? text.replace(/[\r\n]+/g, " ").trim() : "";
  return title || DEFAULT_TITLE;
}

// The preview of a note's Markdown: its first non-empty line, heading marker removed.
export function previewOf(md) {
  const line = md.split("\n").map((line) => withoutMarker(line.trim())).find(Boolean);
  return line ? clip(line, PREVIEW_MAX) : "";
}

// Notes whose title or text contains every word of `query` (case-insensitive), newest first. A row's
// snippet is the first body line with the first word, unless that line is the title.
export function searchNotes(notes, query, limit = 50) {
  const words = query.trim().toLowerCase().split(/\s+/).filter(Boolean);
  if (words.length === 0) return [];
  return notes
    .filter((n) => {
      const text = `${n.title}\n${n.body}`.toLowerCase();
      return words.every((w) => text.includes(w));
    })
    .sort((a, b) => b.updated - a.updated)
    .slice(0, limit)
    .map((n) => ({
      id: n.id,
      title: n.title,
      updated: n.updated,
      ...(n.space ? { space: n.space } : {}),
      snippet: snippet(n, words[0]),
    }));
}

function snippet(note, word) {
  const line = note.body
    .split("\n")
    .map((l) => withoutMarker(l.trim()))
    .find((l) => l && l !== note.title && l.toLowerCase().includes(word));
  return line ? clip(line, PREVIEW_MAX) : "";
}

// "just now", "12 min ago", "3 h ago", "2 d ago".
export function ageLabel(ms, now = Date.now()) {
  const min = Math.floor(Math.max(0, now - ms) / 60000);
  if (min < 1) return "just now";
  if (min < 60) return `${min} min ago`;
  const hours = Math.floor(min / 60);
  return hours < 24 ? `${hours} h ago` : `${Math.floor(hours / 24)} d ago`;
}

// index.json: { version: 1, notes: { id: { title, created, updated, space? } } }. Unreadable JSON is
// an empty index; entries without a valid id or finite times are dropped. Existing titles are kept;
// a missing or blank title defaults to "Untitled".
export function parseIndex(raw) {
  let data = null;
  try {
    data = raw ? JSON.parse(raw) : null;
  } catch {
    data = null;
  }
  const notes = {};
  for (const [id, e] of Object.entries(data?.notes ?? {})) {
    if (!validId(id) || !Number.isFinite(e?.created) || !Number.isFinite(e?.updated)) continue;
    const note = { title: cleanTitle(e.title), created: e.created, updated: e.updated };
    if (typeof e.space === "string" && e.space.trim()) note.space = e.space.trim();
    notes[id] = note;
  }
  return { version: 1, notes };
}

// The index with `id` set to `title` and updated at `now`; a note keeps its creation time and,
// unless `space` is given, the space it was made in.
export function withEntry(index, id, title, now, space) {
  const prev = index.notes[id];
  const entry = { title: cleanTitle(title), created: prev?.created ?? now, updated: now };
  const inSpace = space ?? prev?.space;
  if (inSpace) entry.space = inSpace;
  return { version: 1, notes: { ...index.notes, [id]: entry } };
}

// The index without `id`.
export function withoutEntry(index, id) {
  const notes = { ...index.notes };
  delete notes[id];
  return { version: 1, notes };
}

export async function loadIndex() {
  return parseIndex(await readTextFile(indexPath()));
}

// Applies `change` to index.json, retrying once on a fresh copy if another writer got in between.
// Refuses to overwrite a non-empty index that does not parse, so a corrupt file is never wiped.
async function updateIndex(change) {
  for (let attempt = 1; ; attempt++) {
    const raw = await readTextFile(indexPath());
    if (raw && raw.trim()) {
      try {
        JSON.parse(raw);
      } catch {
        throw new Error("Notes index is corrupt: fix or remove ~/.herdr-fluid/notes/index.json");
      }
    }
    const nextIndex = change(parseIndex(raw));
    const next = `${JSON.stringify(nextIndex, null, 2)}\n`;
    try {
      await writeTextFile(indexPath(), next, raw);
      return nextIndex;
    } catch (error) {
      if (attempt === 2) throw error;
    }
  }
}

// Writes a body that was last seen on disk as `saved` (null for an absent file). If the file changed
// since, the text is written over the newer copy: the note's latest edit wins.
async function writeBody(id, text, saved) {
  try {
    await writeTextFile(bodyPath(id), text, saved);
  } catch {
    await writeTextFile(bodyPath(id), text, await readTextFile(bodyPath(id)));
  }
}

async function removeBodyFile(id) {
  const path = bodyPath(id);
  let result;
  if (window()?.platform === "windows") {
    const escaped = path.replace(/'/g, "''");
    result = await exec("powershell", [
      "-NoProfile",
      "-NonInteractive",
      "-Command",
      `$p = '${escaped}'; if (Test-Path -LiteralPath $p) { Remove-Item -LiteralPath $p -Force -ErrorAction Stop }`,
    ]);
  } else {
    result = await exec("rm", ["-f", path]);
  }
  if (result?.code) throw new Error((result.stderr || "Could not delete the note").trim());
}

// A new blank note titled "Untitled", recorded in the index with the space it was made in.
export async function createNote(id, space) {
  const path = bodyPath(id);
  await writeTextFile(path, "", null);
  const now = Date.now();
  const entry = { title: DEFAULT_TITLE, created: now, updated: now };
  if (space) entry.space = space;
  await updateIndex((index) => ({ version: 1, notes: { ...index.notes, [id]: entry } }));
  return { id, ...entry };
}

// Saves a note's text and touches its index entry, keeping its title and space. Returns its title.
// A note deleted while a pane was still open is not re-created by its pending save.
export async function saveNote(id, text, saved) {
  if (!validId(id)) throw new Error(`Bad note id: ${id}`);
  const before = await loadIndex();
  if (!before.notes[id]) throw new Error("Note was deleted");
  await writeBody(id, text, saved);
  const now = Date.now();
  const index = await updateIndex((current) => (current.notes[id] ? withEntry(current, id, current.notes[id].title, now) : current));
  if (!index.notes[id]) {
    await removeBodyFile(id).catch(() => {});
    throw new Error("Note was deleted");
  }
  return index.notes[id].title;
}

// Renames a note in the index. Blank titles become "Untitled"; returns the stored title.
export async function renameNote(id, title, now = Date.now()) {
  if (!validId(id)) throw new Error(`Bad note id: ${id}`);
  const clean = cleanTitle(title);
  const index = await updateIndex((current) => (current.notes[id] ? withEntry(current, id, clean, now) : current));
  if (!index.notes[id]) throw new Error("Note was deleted");
  return clean;
}

// Deletes a note's Markdown file and its index entry. Drops the index entry first so a pending
// save from an open pane cannot put the note back.
export async function deleteNote(id) {
  await updateIndex((index) => withoutEntry(index, id));
  await removeBodyFile(id);
}

// A note's text, the text last seen on disk, its stored title and its space. A note with no body yet
// takes the old notepad's file (left in place) as its first text.
export async function loadNote(id, legacyPath) {
  const { notes } = await loadIndex();
  const entry = notes[id];
  const title = entry?.title ?? DEFAULT_TITLE;
  const space = entry?.space ? { space: entry.space } : {};
  const text = await readTextFile(bodyPath(id));
  if (text !== null) return { text, saved: text, title, ...space };
  const legacy = await readTextFile(legacyPath);
  if (legacy === null) return { text: "", saved: null, title, ...space };
  await saveNote(id, legacy, null);
  return { text: legacy, saved: legacy, title, ...space };
}

// Every note in the index, newest first, with its text, preview and space.
export async function listNotes() {
  const { notes } = await loadIndex();
  const ids = Object.keys(notes).sort((a, b) => notes[b].updated - notes[a].updated);
  return Promise.all(
    ids.map(async (id) => {
      const entry = notes[id];
      const body = (await readTextFile(bodyPath(id))) ?? "";
      return {
        id,
        title: entry.title,
        updated: entry.updated,
        ...(entry.space ? { space: entry.space } : {}),
        body,
        preview: previewOf(body),
      };
    }),
  );
}

// Notepad panes and the note each one shows: { [paneId]: noteId }.
export function openPanes() {
  const map = shared(OPEN_KEY);
  return map && typeof map === "object" ? map : {};
}

export function claimPane(paneId, noteId) {
  setShared(OPEN_KEY, { ...openPanes(), [paneId]: noteId });
}

// Drops a pane's claim, if the claim still names `noteId`.
export function releasePane(paneId, noteId) {
  const open = openPanes();
  if (open[paneId] !== noteId) return;
  const rest = { ...open };
  delete rest[paneId];
  setShared(OPEN_KEY, rest);
}
