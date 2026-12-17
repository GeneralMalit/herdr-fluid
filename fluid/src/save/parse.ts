// Pure parsers for the saver's external reads. No I/O.
import type { DocSpace, ProcInfo, TerminalInfo } from "./types";

type Obj = Record<string, unknown>;
const isObj = (v: unknown): v is Obj => typeof v === "object" && v !== null && !Array.isArray(v);
const str = (v: unknown): string | null => (typeof v === "string" ? v : null);

/** Object rows under `key`; throws when the list is missing, so a changed tool format fails loudly. */
function rows(v: unknown, key: string): Obj[] {
  const list = isObj(v) ? v[key] : undefined;
  if (!Array.isArray(list)) throw new Error(`expected a "${key}" array`);
  return list.filter(isObj);
}

/** One doc.get reply line: a JSON-RPC error throws, otherwise the herdr-app spaces. */
export function parseDocGet(line: string): { spaces: DocSpace[] } {
  const msg: unknown = JSON.parse(line);
  if (!isObj(msg)) throw new Error("doc.get: reply is not an object");
  if ("error" in msg) throw new Error(`doc.get failed: ${JSON.stringify(msg.error)}`);
  const value = isObj(msg.result) ? msg.result.value : undefined;
  if (!isObj(value) || !Array.isArray(value.spaces)) throw new Error("doc.get: reply has no spaces");
  return { spaces: value.spaces as DocSpace[] };
}

export interface LsRow { address: string; agent: string | null; cwd: string | null }
export interface GetRow { title: string | null; shellPid: number | null; labels: Record<string, string> }

/** `hc ls --json`: live terminals only. */
export function parseLs(text: string): LsRow[] {
  return rows(JSON.parse(text), "terminals")
    .filter((r): r is Obj & { address: string } => r.state === "live" && typeof r.address === "string")
    .map((r) => ({ address: r.address, agent: str(r.agent), cwd: str(r.cwd) }));
}

/** `hc get --json`: the program's title, the foreground (shell) pid and the terminal's string labels. */
export function parseGet(text: string): GetRow {
  const v: unknown = JSON.parse(text);
  if (!isObj(v)) throw new Error("hc get: reply is not an object");
  const pid = isObj(v.foreground) ? v.foreground.pid : undefined;
  const labels = isObj(v.labels) ? Object.entries(v.labels).filter((e): e is [string, string] => typeof e[1] === "string") : [];
  return { title: str(v.title), shellPid: typeof pid === "number" ? pid : null, labels: Object.fromEntries(labels) };
}

/** `herdr-app ls`: terminal address -> pane name, null when unnamed. */
export function parseAppNames(text: string): Map<string, string | null> {
  const terminals = rows(JSON.parse(text), "spaces")
    .flatMap((s) => rows(s, "tabs"))
    .flatMap((t) => rows(t, "terminals"))
    .filter((t): t is Obj & { terminal: string } => typeof t.terminal === "string");
  return new Map(terminals.map((t): [string, string | null] => [t.terminal, str(t.name)]));
}

/** Joins each live `hc ls` row with its `hc get` details and its herdr-app pane name (null when absent). */
export function mergeTerminals(parts: { ls: LsRow; get: GetRow }[], paneNames: Map<string, string | null>): TerminalInfo[] {
  return parts.map(({ ls, get }) => ({ ...ls, ...get, paneName: paneNames.get(ls.address) ?? null }));
}

interface WinProc { ProcessId: number; ParentProcessId: number; Name: string }
const isWinProc = (v: unknown): v is WinProc =>
  isObj(v) && typeof v.ProcessId === "number" && typeof v.ParentProcessId === "number" && typeof v.Name === "string";

/** `ConvertTo-Json` yields an array, or one bare object when there is a single process. */
export function parseProcesses(text: string): ProcInfo[] {
  const parsed: unknown = JSON.parse(text);
  const list: unknown[] = Array.isArray(parsed) ? parsed : [parsed];
  return list.filter(isWinProc).map((p) => ({ pid: p.ProcessId, ppid: p.ParentProcessId, name: p.Name }));
}

/** Title of the first `type: "title"` record. A cut last line does not parse and is skipped. */
export function parseTitle(chunk: string): string | null {
  for (const line of chunk.split("\n")) {
    const rec = parseRecord(line);
    if (rec?.type === "title") return str(rec.title);
  }
  return null;
}

function parseRecord(line: string): Obj | null {
  try {
    const v: unknown = JSON.parse(line);
    return isObj(v) ? v : null;
  } catch {
    return null;
  }
}

/** `hc --version` prints e.g. "hc 0.1.22". */
export function parseVersion(text: string): string | null {
  return /^hc (\d\S*)/.exec(text.trim())?.[1] ?? null;
}
