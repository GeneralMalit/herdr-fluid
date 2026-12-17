// herdr-fluid save file, versions 1 and 2. THE CONTRACT between the saver and the loader.
// Do not change this file from a slice; report contract problems instead.
//
// A save slot is a JSON file ("like a saved game"): every space, tab and split of the local
// machine, and for each pane its folder, what was running and which agent thread it was.
// Saving and loading are manual. Loading never closes anything.

export const SAVE_FORMAT = "herdr-fluid.save" as const;
/** Version 2 adds `note` panes; version 1 saves still load. */
export const SAVE_VERSION = 2 as const;
/** Versions `parseSave` still reads: 1 (before note panes) and 2. */
export const SAVE_VERSIONS = [1, SAVE_VERSION] as const;
export type SaveVersion = (typeof SAVE_VERSIONS)[number];

export interface SaveFile {
  format: typeof SAVE_FORMAT;
  version: SaveVersion;
  /** Slot name, e.g. "morning". */
  name: string;
  /** ISO 8601 timestamp. */
  savedAt: string;
  source: {
    /** `hc --version` output, e.g. "0.1.22", or null if unknown. */
    hcVersion: string | null;
    /** The herdr-core session: "default" or the HC_SESSION value. */
    session: string;
  };
  /** Local machine only in v1 (spaces on remote machines are not saved). */
  spaces: SaveSpace[];
}

export interface SaveSpace {
  name: string;
  /** false when the name is auto (follows the first terminal's folder); the loader then does not pass a name. */
  named: boolean;
  folder: string | null;
  tabs: SaveTab[];
}

export interface SaveTab {
  name: string;
  /** false when the name is auto (the tab's number, or its program); the loader then does not pass a name. */
  named: boolean;
  root: SaveNode;
}

/** The tab's split tree, as stored in the core document (`doc.get herdr-app`): `row`/`column` nodes with
 *  children and `size.weight`, and `block` leaves with `content: {terminal: "tNN"}`. A `row` lays its
 *  children side by side (`pane.split` direction "right"); a `column` stacks them (direction "down"). */
export type SaveNode = SaveSplit | SavePane | SaveNote;

export interface SaveSplit {
  kind: "split";
  direction: "row" | "column";
  /** Share of the parent, from `size.weight` (default 1). */
  weight: number;
  children: SaveNode[];
}

/** A notepad pane: the `fluid-notepad` mod pane whose `props.file` is `note`. */
export interface SaveNote {
  kind: "note";
  weight: number;
  /** Note id; its Markdown is `~/.herdr-fluid/notes/<note>.md`. */
  note: string;
}

export interface SavePane {
  kind: "pane";
  weight: number;
  /** The name someone gave the pane (`pane.rename`), or null. */
  name: string | null;
  /** The terminal's live folder when saved. */
  cwd: string | null;
  /** The shell program (basename), e.g. "pwsh.exe", or null. */
  shell: string | null;
  running: Running;
  /** The one-line "what is this for?" of the pane's terminal when saved (purpose store, section A); null if none.
   *  Saves written before purposes existed have no `purpose`: `parseSave` reads those as null. */
  purpose: string | null;
  /** Free-text caveat from the saver, e.g. "thread could not be determined". */
  note?: string;
}

export type Running =
  /** A plain shell, nothing else. */
  | { type: "shell" }
  /** A coding agent: omp, codex, claude, pi, opencode ... (normalized lower-case name). */
  | { type: "agent"; agent: string; thread: SaveThread | null }
  /** Some other program in the foreground (best effort), e.g. a dev server. Never auto-run on load. */
  | { type: "program"; command: string | null; processName: string | null }
  /** A mod pane (`pane.split {mod}`). */
  | { type: "mod"; mod: string; props: unknown };

export interface SaveThread {
  /** Session id, e.g. the uuid in omp's `<time>_<uuid>.jsonl`. */
  id: string;
  title: string | null;
  /** Absolute path of the session file, if any. */
  file: string | null;
  /** How sure the saver is that this pane runs this thread. "exact" is reserved for launcher-assigned ids. */
  confidence: "exact" | "title-match" | "newest-in-folder" | "unknown";
  /** argv that resumes the thread, e.g. ["omp", "--resume", "<id>"]; null if the agent is unsupported. */
  resume: string[] | null;
  /** ISO 8601 mtime of the session file, if known. */
  lastActive: string | null;
}

/** Returns a list of problems; empty means valid. */
export function validateSave(x: unknown): string[] {
  const errs: string[] = [];
  const isObj = (v: unknown): v is Record<string, unknown> => typeof v === "object" && v !== null && !Array.isArray(v);
  const strOrNull = (v: unknown) => v === null || typeof v === "string";
  const at = (p: string, msg: string) => errs.push(`${p}: ${msg}`);

  if (!isObj(x)) return ["root: not an object"];
  if (x.format !== SAVE_FORMAT) at("format", `expected "${SAVE_FORMAT}"`);
  if (x.version !== 1 && x.version !== SAVE_VERSION) at("version", `expected 1 or ${SAVE_VERSION}`);
  if (typeof x.name !== "string" || !x.name) at("name", "non-empty string required");
  if (typeof x.savedAt !== "string" || Number.isNaN(Date.parse(x.savedAt))) at("savedAt", "ISO date string required");
  if (!isObj(x.source) || typeof x.source.session !== "string" || !strOrNull(x.source.hcVersion)) at("source", "{hcVersion: string|null, session: string} required");
  if (!Array.isArray(x.spaces)) { at("spaces", "array required"); return errs; }

  const NOTE_ID = /^[\w.-]+$/;
  const node = (n: unknown, p: string) => {
    if (!isObj(n)) return at(p, "not an object");
    if (typeof n.weight !== "number" || !(n.weight > 0)) at(`${p}.weight`, "positive number required");
    if (n.kind === "note") {
      if (typeof n.note !== "string" || !NOTE_ID.test(n.note)) at(`${p}.note`, "note id required (letters, digits, . _ -)");
    } else if (n.kind === "split") {
      if (n.direction !== "row" && n.direction !== "column") at(`${p}.direction`, 'must be "row" or "column"');
      if (!Array.isArray(n.children) || n.children.length < 1) return at(`${p}.children`, "non-empty array required");
      n.children.forEach((c, i) => node(c, `${p}.children[${i}]`));
    } else if (n.kind === "pane") {
      if (!strOrNull(n.name)) at(`${p}.name`, "string|null required");
      if (!strOrNull(n.cwd)) at(`${p}.cwd`, "string|null required");
      if (!strOrNull(n.shell)) at(`${p}.shell`, "string|null required");
      // Missing entirely means an older save; null means the pane had no purpose.
      if (n.purpose !== undefined && !strOrNull(n.purpose)) at(`${p}.purpose`, "string|null required");
      const r = n.running;
      if (!isObj(r)) return at(`${p}.running`, "object required");
      if (r.type === "agent") {
        if (typeof r.agent !== "string" || !r.agent) at(`${p}.running.agent`, "non-empty string required");
        const t = r.thread;
        if (t !== null) {
          if (!isObj(t)) at(`${p}.running.thread`, "object|null required");
          else {
            if (typeof t.id !== "string" || !t.id) at(`${p}.running.thread.id`, "non-empty string required");
            if (!["exact", "title-match", "newest-in-folder", "unknown"].includes(t.confidence as string)) at(`${p}.running.thread.confidence`, "invalid");
            if (t.resume !== null && !(Array.isArray(t.resume) && t.resume.length > 0 && t.resume.every(a => typeof a === "string"))) at(`${p}.running.thread.resume`, "string[]|null required");
          }
        }
      } else if (r.type === "program") {
        if (!strOrNull(r.command) || !strOrNull(r.processName)) at(`${p}.running`, "command/processName must be string|null");
      } else if (r.type === "mod") {
        if (typeof r.mod !== "string") at(`${p}.running.mod`, "string required");
      } else if (r.type !== "shell") at(`${p}.running.type`, "must be shell|agent|program|mod");
    } else at(`${p}.kind`, 'must be "split", "pane" or "note"');
  };

  x.spaces.forEach((s, i) => {
    const sp = `spaces[${i}]`;
    if (!isObj(s)) return at(sp, "not an object");
    if (typeof s.name !== "string") at(`${sp}.name`, "string required");
    if (typeof s.named !== "boolean") at(`${sp}.named`, "boolean required");
    if (!strOrNull(s.folder)) at(`${sp}.folder`, "string|null required");
    if (!Array.isArray(s.tabs)) return at(`${sp}.tabs`, "array required");
    s.tabs.forEach((t, j) => {
      const tp = `${sp}.tabs[${j}]`;
      if (!isObj(t)) return at(tp, "not an object");
      if (typeof t.name !== "string") at(`${tp}.name`, "string required");
      if (typeof t.named !== "boolean") at(`${tp}.named`, "boolean required");
      node(t.root, `${tp}.root`);
    });
  });
  return errs;
}

/** Validates and narrows an unknown value; throws with every problem listed. */
export function parseSave(x: unknown): SaveFile {
  const problems = validateSave(x);
  if (problems.length > 0) throw new Error(`not a valid save file:\n${problems.map(p => `  ${p}`).join("\n")}`);
  // validateSave above checked the whole shape.
  const file = x as SaveFile;
  for (const space of file.spaces) for (const tab of space.tabs) fillPurpose(tab.root);
  return file;
}

/** Saves written before purposes existed have no `purpose` on their panes; the rest of the program reads it directly. */
function fillPurpose(node: SaveNode): void {
  if (node.kind === "pane") {
    node.purpose ??= null;
    return;
  }
  if (node.kind === "split") for (const child of node.children) fillPurpose(child);
}


/** Every terminal pane of a tree, in reading order (depth-first, children in order). */
export function panesOf(node: SaveNode): SavePane[] {
  if (node.kind === "pane") return [node];
  return node.kind === "split" ? node.children.flatMap(panesOf) : [];
}

/** Every note pane of a tree, in reading order (depth-first, children in order). */
export function notesOf(node: SaveNode): SaveNote[] {
  if (node.kind === "note") return [node];
  return node.kind === "split" ? node.children.flatMap(notesOf) : [];
}
