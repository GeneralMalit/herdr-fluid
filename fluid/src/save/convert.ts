import { win32 } from "node:path";
import { purposeOf, type PurposeStore } from "../purpose";
import type { SaveNode, SaveNote, SavePane, SaveSpace, SaveTab } from "../schema";
import type { ConvertSpaces, DocNode, DocSpace, DocTab, ProcInfo, ResolveOmpThread, TerminalInfo } from "./types";

/** Shell executables by lower-case name without `.exe`. */
const SHELLS: Record<string, true> = { pwsh: true, powershell: true, cmd: true, bash: true, zsh: true, fish: true, sh: true, nu: true, wsl: true };
/** Console hosts under a shell, never reported as its program. Lower-case. */
const TERMINAL_HOSTS: Record<string, true> = { "conhost.exe": true, "openconsole.exe": true, "windowsterminal.exe": true };
const DIGITS = /^\d+$/;

interface Ctx {
  byAddress: Map<string, TerminalInfo>;
  procs: ProcInfo[];
  resolveOmp: ResolveOmpThread;
  /** Distinct omp terminals that some leaf of any space shows. */
  ompShown: TerminalInfo[];
  /** Purpose per terminal address (section A). */
  purposes: PurposeStore;
}

/** Lower-case basename without `.exe`: `C:\x\pwsh.exe` -> `pwsh`. */
const exeName = (path: string): string => win32.basename(path).replace(/\.exe$/i, "").toLowerCase();
const isShellName = (agent: string): boolean => Object.hasOwn(SHELLS, exeName(agent));
const isOmp = (agent: string | null): boolean => agent?.toLowerCase() === "omp";
const weightOf = (node: DocNode): number => node.size?.weight ?? 1;
/** `row` or `column` for split nodes, null for leaves. */
const splitType = (node: DocNode): "row" | "column" | null => (node.type === "row" || node.type === "column" ? node.type : null);
const NOTE_MOD = "fluid-notepad";
const NOTE_ID = /^[\w.-]+$/;
const leavesOf = (node: DocNode): DocNode[] => (splitType(node) === null ? [node] : (node.children ?? []).flatMap(leavesOf));
const terminalOf = (leaf: DocNode, byAddress: Map<string, TerminalInfo>): TerminalInfo | undefined => {
  const address = leaf.content?.terminal;
  return address === undefined ? undefined : byAddress.get(address);
};

/** Distinct omp terminals that some leaf of any space shows. */
const ompShownIn = (spaces: DocSpace[], byAddress: Map<string, TerminalInfo>): TerminalInfo[] => {
  const shown = new Set<TerminalInfo>();
  for (const space of spaces) {
    for (const tab of space.tabs) {
      for (const leaf of leavesOf(tab.root)) {
        const t = terminalOf(leaf, byAddress);
        if (t !== undefined && isOmp(t.agent)) shown.add(t);
      }
    }
  }
  return [...shown];
};

const convertNode = async (node: DocNode, weight: number, ctx: Ctx): Promise<SaveNode> => {
  const type = splitType(node);
  if (type === null) return convertLeaf(node, weight, ctx);
  const kids = node.children ?? [];
  const [only] = kids;
  if (kids.length === 1 && only !== undefined) return convertNode(only, weight, ctx);
  const children: SaveNode[] = [];
  for (const kid of kids) children.push(await convertNode(kid, weightOf(kid), ctx));
  return { kind: "split", direction: type, weight, children };
};

const convertLeaf = async (node: DocNode, weight: number, ctx: Ctx): Promise<SaveNode> => {
  const mod = node.content?.mod;
  const props = node.content?.props;
  // A notepad mod pane is saved as a first-class note instead of an opaque mod pane.
  if (mod === NOTE_MOD && typeof props === "object" && props !== null && !Array.isArray(props) && "file" in props) {
    const file = props.file;
    if (typeof file === "string" && NOTE_ID.test(file)) return { kind: "note", weight, note: file } satisfies SaveNote;
  }
  // A mod pane and a lost terminal have no terminal address, so no purpose either.
  if (mod !== undefined) return { kind: "pane", weight, name: null, cwd: null, shell: null, running: { type: "mod", mod, props: props ?? null }, purpose: null };
  const t = terminalOf(node, ctx.byAddress);
  if (t === undefined) return { kind: "pane", weight, name: null, cwd: null, shell: null, running: { type: "shell" }, purpose: null, note: "terminal not found" };
  const { agent } = t;
  const pane = agent === null || isShellName(agent) ? shellPane(t, agent, weight, ctx.procs) : await agentPane(t, agent, weight, ctx);
  // The pane's name is stored on its document leaf as `title`.
  return { ...pane, name: node.title ?? pane.name, purpose: purposeOf(ctx.purposes, t.address) };
};

const shellPane = (t: TerminalInfo, agent: string | null, weight: number, procs: ProcInfo[]): Omit<SavePane, "purpose"> => {
  const child = procs.find((p) => p.ppid === t.shellPid && !Object.hasOwn(TERMINAL_HOSTS, p.name.toLowerCase()));
  return {
    kind: "pane",
    weight,
    name: t.paneName,
    cwd: t.cwd,
    shell: agent === null ? null : win32.basename(agent),
    running: child === undefined ? { type: "shell" } : { type: "program", command: null, processName: child.name },
  };
};

/** Omp terminals shown in any leaf whose cwd matches this one's case-insensitively; this terminal counts itself. */
const ompPanesInCwd = (t: TerminalInfo, ompShown: TerminalInfo[]): number =>
  ompShown.filter((o) => o.address === t.address || (o.cwd !== null && t.cwd !== null && o.cwd.toLowerCase() === t.cwd.toLowerCase())).length;

const agentPane = async (t: TerminalInfo, agent: string, weight: number, ctx: Ctx): Promise<Omit<SavePane, "purpose">> => {
  const name = agent.toLowerCase();
  const resolved = isOmp(agent)
    ? await ctx.resolveOmp(t, ompPanesInCwd(t, ctx.ompShown))
    : { thread: null, note: `${name} threads are not saved yet` };
  return {
    kind: "pane",
    weight,
    name: t.paneName,
    cwd: t.cwd,
    shell: null,
    running: { type: "agent", agent: name, thread: resolved.thread },
    ...(resolved.note === undefined ? {} : { note: resolved.note }),
  };
};

const convertTab = async (tab: DocTab, ctx: Ctx): Promise<SaveTab> => ({
  name: tab.name,
  named: !DIGITS.test(tab.name),
  root: await convertNode(tab.root, weightOf(tab.root), ctx),
});

const convertSpace = async (space: DocSpace, ctx: Ctx): Promise<SaveSpace> => {
  const tabs: SaveTab[] = [];
  for (const tab of space.tabs) tabs.push(await convertTab(tab, ctx));
  return {
    name: space.name,
    named: space.folder === null || space.name !== win32.basename(space.folder),
    folder: space.folder,
    tabs,
  };
};

export const convertSpaces: ConvertSpaces = async (spaces, terminals, procs, resolveOmp, purposes) => {
  const byAddress = new Map(terminals.map((t) => [t.address, t] as const));
  const ctx: Ctx = { byAddress, procs, resolveOmp, ompShown: ompShownIn(spaces, byAddress), purposes };
  const out: SaveSpace[] = [];
  for (const space of spaces) out.push(await convertSpace(space, ctx));
  return out;
};
