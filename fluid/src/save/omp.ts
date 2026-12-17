import { homedir, tmpdir } from "node:os";
import { join } from "node:path";
import type { SaveThread } from "../schema";
import type { ResolveOmpThread, SaverIO } from "./types";

type OmpIO = Pick<SaverIO, "sessionFiles" | "sessionTitle" | "ompSessionsRoot">;

interface Session {
  file: string;
  id: string;
  mtimeMs: number;
  title: string | null;
}

/** omp names session files `<time>_<uuid>.jsonl`; the uuid is the session id. */
const SESSION_ID = /_([0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12})\.jsonl$/i;
/** The `fluid.thread` label value the launcher sets: `omp:<session id>`. */
const LAUNCHED = /^omp:([0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12})$/i;
/** Shorter titles are too generic to identify a session. */
const MIN_TITLE_LENGTH = 4;

/** omp's sessions folder name for a working directory: `D:\chats` -> `--D--chats--`. */
export function slugForCwd(cwd: string): string {
  return `--${cwd.replace(/[:\\/]/g, "-")}--`;
}

/** The part of `cwd` below `root` (case-insensitive, Windows separators), or null when it is not below it. */
function relativeUnder(cwd: string, root: string): string | null {
  const win = (p: string) => p.replace(/\//g, "\\").replace(/\\+$/, "");
  const path = win(cwd);
  const base = win(root);
  return path.toLowerCase().startsWith(`${base.toLowerCase()}\\`) ? path.slice(base.length + 1) : null;
}

/**
 * Every folder name omp may use for a working directory. Besides the general `--D--chats--` form, omp names
 * folders below the home folder `-AppData-Local-x` and below the temp folder `-tmp-x`.
 */
export function slugCandidates(cwd: string, home: string, tmp: string): string[] {
  const names = [slugForCwd(cwd)];
  for (const [root, prefix] of [[home, "-"], [tmp, "-tmp-"]] as const) {
    const rel = relativeUnder(cwd, root);
    if (rel !== null) names.push(`${prefix}${rel.replace(/[:\\/]/g, "-")}`);
  }
  return names;
}

/** Comparable form of a title: no `π >` prefix, no leading glyphs, lower-case, single spaces. */
export function normalizeTitle(s: string): string {
  return s
    .replace(/^\s*π\s*>/u, "")
    .replace(/^[^\p{L}\p{N}]+/u, "")
    .toLowerCase()
    .replace(/\s+/g, " ")
    .trim();
}

/**
 * Resolves an omp pane to its session file: the only session whose title matches the pane's title;
 * otherwise, when the folder has a single omp pane, its newest session file.
 */
export function makeOmpResolver(io: OmpIO): ResolveOmpThread {
  return async (t, ompPanesInCwd) => {
    if (t.cwd === null) return { thread: null, note: "no folder" };
    let sessions: Session[] = [];
    for (const name of slugCandidates(t.cwd, homedir(), tmpdir())) {
      sessions = await readSessions(io, join(io.ompSessionsRoot, name));
      if (sessions.length > 0) break;
    }

    // The launcher records the session id it started the agent with: exact, no guessing.
    const launched = LAUNCHED.exec(t.labels?.["fluid.thread"] ?? "")?.[1]?.toLowerCase();
    if (launched) {
      const known = sessions.find((s) => s.id === launched);
      return { thread: known ? toThread(known, "exact") : bareThread(launched) };
    }
    if (sessions.length === 0) return { thread: null, note: "no session files for this folder" };

    const paneTitle = normalizeTitle(t.title ?? "");
    const matches = sessions.filter((s) => titlesMatch(paneTitle, s.title));
    const [onlyMatch] = matches;
    if (matches.length === 1 && onlyMatch) return { thread: toThread(onlyMatch, "title-match") };
    if (ompPanesInCwd === 1) return { thread: toThread(newestSession(sessions), "newest-in-folder") };
    return {
      thread: null,
      note: `ambiguous: ${ompPanesInCwd} omp panes share this folder and no unique title match`,
    };
  };
}

/** The folder's session files that carry a session id, each with its title. */
async function readSessions(io: OmpIO, dir: string): Promise<Session[]> {
  const withIds = (await io.sessionFiles(dir)).flatMap((f) => {
    const id = SESSION_ID.exec(f.file)?.[1];
    return id === undefined ? [] : [{ file: f.file, id, mtimeMs: f.mtimeMs }];
  });
  return Promise.all(withIds.map(async (s) => ({ ...s, title: await io.sessionTitle(s.file) })));
}

/** One title contains the other; both normalized titles must be long enough to be specific. */
function titlesMatch(paneTitle: string, fileTitle: string | null): boolean {
  const fileKey = normalizeTitle(fileTitle ?? "");
  if (paneTitle.length < MIN_TITLE_LENGTH || fileKey.length < MIN_TITLE_LENGTH) return false;
  return fileKey.includes(paneTitle) || paneTitle.includes(fileKey);
}

function newestSession(sessions: Session[]): Session {
  return sessions.reduce((a, b) => (b.mtimeMs > a.mtimeMs ? b : a));
}

/** A launcher-assigned id whose session file has not been written yet (or cannot be found). */
function bareThread(id: string): SaveThread {
  return { id, title: null, file: null, confidence: "exact", resume: ["omp", "--resume", id], lastActive: null };
}

function toThread(s: Session, confidence: "exact" | "title-match" | "newest-in-folder"): SaveThread {
  return {
    id: s.id,
    title: s.title,
    file: s.file,
    confidence,
    resume: ["omp", "--resume", s.id],
    lastActive: new Date(s.mtimeMs).toISOString(),
  };
}
