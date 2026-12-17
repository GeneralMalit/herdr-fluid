// JSON contract between the `fluid` CLI (src/cli.ts) and the thin mod UIs that call it. Do not change from a slice.
//
// Mods run:  exec("bun", ["run", "<fluid dir>/src/cli.ts", "<command>", ...args])  and parse stdout as JSON.
// A failure prints {"error": "<message>"} and exits 1.

/** `fluid slots` -> { slots: SlotInfo[] }  (newest first). */
export interface SlotInfo {
  name: string;
  path: string;
  /** ISO 8601, from the file's `savedAt`. */
  savedAt: string;
  spaces: number;
  tabs: number;
  panes: number;
  /** Panes that run an agent. */
  agents: number;
  /** Names of the saved spaces, in order. */
  spaceNames: string[];
  /** Note pane titles (or their ids when untitled), in reading order. */
  notes: string[];
}

/** `fluid purpose <terminal> [text]` -> PurposeResult. No text (or empty text) clears the purpose. */
export interface PurposeResult {
  terminal: string;
  /** The one-line purpose now stored for the terminal, or null. */
  purpose: string | null;
}
/** `fluid search <query>` -> { hits: SearchHit[] }, best first. */
export interface SearchHit {
  terminal: string;
  space: string | null;
  tab: string | null;
  /** Where the query was found. */
  where: "name" | "title" | "folder" | "session" | "screen";
  /** About 80 characters around the match, whitespace collapsed. */
  snippet: string;
}
