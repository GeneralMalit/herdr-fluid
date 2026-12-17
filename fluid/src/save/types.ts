// Saver contract (shared by convert.ts, omp.ts, io.ts, index.ts). Do not change from a slice.
import type { PurposeStore } from "../purpose";
import type { SaveSpace, SaveThread } from "../schema";

/** `doc.get herdr-app` value, narrowed. `type` is "row" | "column" (have children) or "block" (leaf). */
export interface DocNode {
  id: string;
  type: string;
  size?: { weight?: number };
  /** The name someone gave the pane (`pane.rename`); only present on leaves that were renamed. */
  title?: string;
  children?: DocNode[];
  /** A leaf shows a terminal, or a mod pane. */
  content?: { terminal?: string; mod?: string; props?: unknown };
}
export interface DocTab { id: string; name: string; root: DocNode }
export interface DocSpace { id: string; name: string; folder: string | null; tabs: DocTab[] }

/** One terminal, merged from `hc ls`, `hc get` and `herdr-app ls`. */
export interface TerminalInfo {
  /** "t2" */
  address: string;
  /** `agent` from `hc ls`: a path to a shell exe (shell pane) or an agent name such as "omp". */
  agent: string | null;
  cwd: string | null;
  /** `hc get` .title (what the program set). */
  title: string | null;
  /** `hc get` .foreground.pid: the SHELL's pid, even while an agent runs inside it. */
  shellPid: number | null;
  /** `herdr-app ls` terminals[].name: the name someone gave the pane. */
  paneName: string | null;
  /** `hc get` .labels (string values only). `fluid.thread` = `omp:<session id>` is set by the launcher. */
  labels?: Record<string, string>;
}

export interface ProcInfo { pid: number; ppid: number; name: string }
export interface SessionFile { file: string; mtimeMs: number }

/** Everything the saver reads. Real implementation: io.ts. Tests use fakes. All read-only. */
export interface SaverIO {
  docGet(): Promise<{ spaces: DocSpace[] }>;
  terminals(): Promise<TerminalInfo[]>;
  processes(): Promise<ProcInfo[]>;
  /** `*.jsonl` files (not folders) in an omp sessions slug dir; [] if the dir does not exist. */
  sessionFiles(slugDir: string): Promise<SessionFile[]>;
  /** The title record's text of one session file, reading at most its first 64 KB; null if none. */
  sessionTitle(file: string): Promise<string | null>;
  hcVersion(): Promise<string | null>;
  /** e.g. C:\Users\User\.omp\agent\sessions */
  ompSessionsRoot: string;
  /** "default" or the HC_SESSION value. */
  session: string;
  /** The purpose store (section A): each pane takes its terminal's purpose from it. */
  purposes(): Promise<PurposeStore>;
}

export interface ThreadResolution { thread: SaveThread | null; note?: string }

/** Resolves the thread of ONE omp pane. `ompPanesInCwd` = number of omp panes sharing that pane's cwd. */
export type ResolveOmpThread = (t: TerminalInfo, ompPanesInCwd: number) => Promise<ThreadResolution>;

/** convert.ts: doc spaces -> SaveSpace[]. */
export type ConvertSpaces = (
  spaces: DocSpace[],
  terminals: TerminalInfo[],
  procs: ProcInfo[],
  resolveOmp: ResolveOmpThread,
  purposes: PurposeStore,
) => Promise<SaveSpace[]>;
