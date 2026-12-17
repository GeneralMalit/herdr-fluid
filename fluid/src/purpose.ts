// Purpose per pane: the one-line "what is this for?" of a terminal, keyed by the address Herdr reports
// (`props().terminal`, `agents()[i].address`, `focused().terminal`, `tab.new` result `terminal`).
// File: ~/.herdr-fluid/purpose.json (docs/context-contract.md, section A).
// The helpers at the top are pure; the file helpers at the bottom are the only IO.
import { mkdir, readFile, rename, writeFile } from "node:fs/promises";
import { dirname, join } from "node:path";

export const PURPOSE_VERSION = 1 as const;
/** Longer text is cut, by code point so an emoji is never split in half. */
export const PURPOSE_MAX = 120;
/** Entries not written for this long are dropped on the next write. */
export const PURPOSE_TTL_MS = 60 * 24 * 60 * 60 * 1000;

export interface PurposeEntry {
  /** One trimmed line, at most PURPOSE_MAX characters. */
  text: string;
  /** ISO 8601 time of the last write. */
  at: string;
}

export interface PurposeStore {
  version: typeof PURPOSE_VERSION;
  terminals: Record<string, PurposeEntry>;
}

export const emptyStore = (): PurposeStore => ({ version: PURPOSE_VERSION, terminals: {} });

/** One line: newlines (and the blanks around them) become a single space, then trimmed and cut to PURPOSE_MAX. */
export function normalizePurpose(text: string): string {
  const oneLine = text.replace(/(?:\s*[\r\n\u2028\u2029]\s*)+/g, " ").trim();
  return Array.from(oneLine).slice(0, PURPOSE_MAX).join("").trimEnd();
}

/** Reads the store's JSON text. A missing or unparseable document is an empty store; malformed entries are dropped. */
export function parseStore(text: string): PurposeStore {
  let raw: unknown;
  try {
    raw = JSON.parse(text);
  } catch {
    return emptyStore();
  }
  // The file boundary: every field is checked, so a hand-edited store cannot bring in a bad entry.
  if (typeof raw !== "object" || raw === null || Array.isArray(raw) || !("terminals" in raw)) return emptyStore();
  const stored = raw.terminals;
  if (typeof stored !== "object" || stored === null || Array.isArray(stored)) return emptyStore();
  const terminals: Record<string, PurposeEntry> = {};
  for (const [terminal, value] of Object.entries(stored)) {
    if (typeof value !== "object" || value === null || !("text" in value) || !("at" in value)) continue;
    if (typeof value.text !== "string" || typeof value.at !== "string") continue;
    const purpose = normalizePurpose(value.text);
    if (purpose.length > 0) terminals[terminal] = { text: purpose, at: value.at };
  }
  return { version: PURPOSE_VERSION, terminals };
}

export function serializeStore(store: PurposeStore): string {
  return JSON.stringify(store, null, 2);
}

/** A new store with `terminal` set to the normalized `text` (empty text deletes the key), pruned against `now`. */
export function setPurpose(store: PurposeStore, terminal: string, text: string, now: Date): PurposeStore {
  const cutoff = now.getTime() - PURPOSE_TTL_MS;
  const terminals: Record<string, PurposeEntry> = {};
  for (const [key, entry] of Object.entries(store.terminals)) {
    const at = Date.parse(entry.at);
    if (!Number.isNaN(at) && at < cutoff) continue;
    terminals[key] = entry;
  }
  const purpose = normalizePurpose(text);
  if (purpose.length > 0) terminals[terminal] = { text: purpose, at: now.toISOString() };
  else delete terminals[terminal];
  return { version: PURPOSE_VERSION, terminals };
}

/** The stored text of `terminal`, or null. */
export function purposeOf(store: PurposeStore, terminal: string): string | null {
  const entry: PurposeEntry | undefined = Object.hasOwn(store.terminals, terminal) ? store.terminals[terminal] : undefined;
  return entry?.text ?? null;
}

export const purposePath = (home: string): string => join(home, ".herdr-fluid", "purpose.json");

/** The store at `path`; a missing file is an empty store. */
export async function readPurposeStore(path: string): Promise<PurposeStore> {
  try {
    return parseStore(await readFile(path, "utf8"));
  } catch (e) {
    if (typeof e === "object" && e !== null && "code" in e && e.code === "ENOENT") return emptyStore();
    throw e;
  }
}

let tmpSeq = 0;

/** Rewrites the whole store through a temp file and a rename, so a reader never sees half a file. */
export async function writePurposeStore(path: string, store: PurposeStore): Promise<void> {
  await mkdir(dirname(path), { recursive: true });
  const tmp = `${path}.${process.pid}.${tmpSeq++}.tmp`;
  await writeFile(tmp, serializeStore(store));
  await rename(tmp, path);
}

/** Applies many purposes with ONE read and ONE write: a load creates several panes at once. */
export async function setPurposes(
  path: string,
  entries: { terminal: string; text: string }[],
  now: Date,
): Promise<PurposeStore> {
  let store = await readPurposeStore(path);
  for (const entry of entries) store = setPurpose(store, entry.terminal, entry.text, now);
  await writePurposeStore(path, store);
  return store;
}

/** Records one purpose and returns the store as written. */
export const updatePurpose = (path: string, terminal: string, text: string, now: Date): Promise<PurposeStore> =>
  setPurposes(path, [{ terminal, text }], now);
