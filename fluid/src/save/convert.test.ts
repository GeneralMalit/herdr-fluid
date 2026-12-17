import { describe, expect, test } from "bun:test";
import { panesOf, SAVE_FORMAT, SAVE_VERSION, validateSave, type SaveFile, type SavePane, type SaveSpace, type SaveThread } from "../schema";
import { emptyStore, type PurposeStore } from "../purpose";
import { convertSpaces } from "./convert";
import type { DocNode, DocSpace, DocTab, ProcInfo, ResolveOmpThread, TerminalInfo } from "./types";

const FOLDER = "C:\\work\\proj-a";
const PWSH = "C:\\Program Files\\PowerShell\\7\\pwsh.exe";

const term = (address: string, over: Partial<TerminalInfo> = {}): TerminalInfo => ({ address, agent: PWSH, cwd: FOLDER, title: null, shellPid: 100, paneName: null, ...over });
const leaf = (address: string, weight = 1): DocNode => ({ id: `b-${address}`, type: "block", size: { weight }, content: { terminal: address } });
const bare = (address: string): DocNode => ({ id: `b-${address}`, type: "block", content: { terminal: address } });
const mod = (name: string, props?: unknown): DocNode => ({ id: `m-${name}`, type: "block", size: { weight: 1 }, content: { mod: name, props } });
const split = (type: "row" | "column", weight: number, ...children: DocNode[]): DocNode => ({ id: `${type}-${weight}`, type, size: { weight }, children });
const tab = (name: string, root: DocNode): DocTab => ({ id: `tab-${name}`, name, root });
const space = (name: string, folder: string | null, ...tabs: DocTab[]): DocSpace => ({ id: `space-${name}`, name, folder, tabs });
const shell = (weight: number): SavePane => ({ kind: "pane", weight, name: null, cwd: FOLDER, shell: "pwsh.exe", running: { type: "shell" }, purpose: null });
const thread = (id: string): SaveThread => ({ id, title: null, file: null, confidence: "newest-in-folder", resume: ["omp", "--resume", id], lastActive: null });
const fakeOmp = (calls: [string, number][]): ResolveOmpThread => async (t, ompPanesInCwd) => {
  calls.push([t.address, ompPanesInCwd]);
  return { thread: thread(`id-${t.address}`), note: "newest in folder" };
};
const run = (spaces: DocSpace[], terminals: TerminalInfo[] = [], procs: ProcInfo[] = [], calls: [string, number][] = [], purposes: PurposeStore = emptyStore()) => convertSpaces(spaces, terminals, procs, fakeOmp(calls), purposes);
const asFile = (spaces: SaveSpace[]): SaveFile => ({ format: SAVE_FORMAT, version: SAVE_VERSION, name: "morning", savedAt: "2026-12-14T08:00:00.000Z", source: { hcVersion: "0.1.22", session: "default" }, spaces });
const panesIn = (spaces: SaveSpace[]): SavePane[] => spaces.flatMap((s) => s.tabs.flatMap((t) => panesOf(t.root)));

describe("convertSpaces", () => {
  test("keeps nested row and column splits with their weights", async () => {
    const root = split("row", 2, leaf("t1"), split("column", 3, leaf("t2", 2), bare("t3")));
    const out = await run([space("proj-a", FOLDER, tab("1", root))], [term("t1"), term("t2"), term("t3")]);
    expect(out[0]?.tabs[0]?.root).toEqual({
      kind: "split", direction: "row", weight: 2,
      children: [shell(1), { kind: "split", direction: "column", weight: 3, children: [shell(2), shell(1)] }],
    });
  });

  test("collapses single-child splits into their child, which takes the split's weight", async () => {
    const one = await run([space("proj-a", FOLDER, tab("1", split("row", 5, split("column", 2, leaf("t1", 9)))))], [term("t1")]);
    expect(one[0]?.tabs[0]?.root).toEqual(shell(5));
    const nested = await run([space("proj-a", FOLDER, tab("1", split("row", 3, split("column", 2, split("row", 1, leaf("t1"), leaf("t2", 4))))))], [term("t1"), term("t2")]);
    expect(nested[0]?.tabs[0]?.root).toEqual({ kind: "split", direction: "row", weight: 3, children: [shell(1), shell(4)] });
  });

  test("classifies shells, programs under a shell, agent-less panes, mods and missing terminals", async () => {
    const root = split("column", 1, leaf("t1"), leaf("t2"), leaf("t3"), leaf("t4"), leaf("t5"), mod("fluid-tabs", { pinned: true }), leaf("t9"));
    const terminals = [
      term("t1"),
      term("t2", { agent: "C:\\Program Files\\Git\\usr\\bin\\bash.exe", shellPid: 200 }),
      term("t3", { agent: null, shellPid: null }),
      term("t4", { agent: "C:\\Windows\\System32\\cmd.exe", shellPid: 300 }),
      term("t5", { paneName: "logs", cwd: "C:\\work\\proj-b" }),
    ];
    const procs: ProcInfo[] = [{ pid: 201, ppid: 200, name: "node.exe" }, { pid: 301, ppid: 300, name: "ConHost.exe" }];
    const out = await run([space("proj-a", FOLDER, tab("1", root))], terminals, procs);
    expect(out[0]?.tabs[0]?.root).toEqual({
      kind: "split", direction: "column", weight: 1,
      children: [
        shell(1),
        { kind: "pane", weight: 1, name: null, cwd: FOLDER, shell: "bash.exe", running: { type: "program", command: null, processName: "node.exe" }, purpose: null },
        { kind: "pane", weight: 1, name: null, cwd: FOLDER, shell: null, running: { type: "shell" }, purpose: null },
        { kind: "pane", weight: 1, name: null, cwd: FOLDER, shell: "cmd.exe", running: { type: "shell" }, purpose: null },
        { kind: "pane", weight: 1, name: "logs", cwd: "C:\\work\\proj-b", shell: "pwsh.exe", running: { type: "shell" }, purpose: null },
        { kind: "pane", weight: 1, name: null, cwd: null, shell: null, running: { type: "mod", mod: "fluid-tabs", props: { pinned: true } }, purpose: null },
        { kind: "pane", weight: 1, name: null, cwd: null, shell: null, running: { type: "shell" }, purpose: null, note: "terminal not found" },
      ],
    });
  });

  test("counts the omp panes shown in a folder, case-insensitively, ignoring other agents and unreferenced terminals", async () => {
    const root = split("row", 1, leaf("t1"), leaf("t2"), leaf("t3"), leaf("t4"), leaf("t5"));
    const terminals = [
      term("t1", { agent: "omp" }),
      term("t2", { agent: "omp", cwd: "c:\\WORK\\proj-a" }),
      term("t3", { agent: "omp", cwd: "C:\\work\\proj-b" }),
      term("t4", { agent: "omp", cwd: null }),
      term("t5", { agent: "claude" }),
      term("t6", { agent: "omp" }),
    ];
    const calls: [string, number][] = [];
    await run([space("proj-a", FOLDER, tab("1", root))], terminals, [], calls);
    expect(calls).toEqual([["t1", 2], ["t2", 2], ["t3", 1], ["t4", 1]]);
  });

  test("counts omp panes shown in other spaces too", async () => {
    const calls: [string, number][] = [];
    const spaces = [space("proj-a", FOLDER, tab("1", bare("t1"))), space("proj-b", null, tab("1", bare("t2")))];
    await run(spaces, [term("t1", { agent: "omp" }), term("t2", { agent: "omp" })], [], calls);
    expect(calls).toEqual([["t1", 2], ["t2", 2]]);
  });

  test("gives omp panes the resolver's thread and note, and other agents a null thread with a note", async () => {
    const root = split("row", 1, leaf("t1"), leaf("t2"));
    const terminals = [term("t1", { agent: "omp", paneName: "chat" }), term("t2", { agent: "Claude", cwd: "C:\\work\\proj-b" })];
    const out = await run([space("proj-a", FOLDER, tab("1", root))], terminals);
    expect(panesIn(out)).toEqual([
      { kind: "pane", weight: 1, name: "chat", cwd: FOLDER, shell: null, running: { type: "agent", agent: "omp", thread: thread("id-t1") }, purpose: null, note: "newest in folder" },
      { kind: "pane", weight: 1, name: null, cwd: "C:\\work\\proj-b", shell: null, running: { type: "agent", agent: "claude", thread: null }, purpose: null, note: "claude threads are not saved yet" },
    ]);
  });

  test("names a space or tab only when it differs from the folder basename or is not all digits", async () => {
    const root = bare("t1");
    const spaces = [
      space("proj-a", "C:\\work\\proj-a\\", tab("1", root), tab("build", root)),
      space("Mail", "D:/code/proj-a", tab("007", root)),
      space("loose", null, tab("main", root)),
    ];
    const out = await run(spaces, [term("t1")]);
    expect(out.map((s) => ({ name: s.name, named: s.named, tabs: s.tabs.map((t) => t.named) }))).toEqual([
      { name: "proj-a", named: false, tabs: [false, true] },
      { name: "Mail", named: true, tabs: [false] },
      { name: "loose", named: true, tabs: [true] },
    ]);
  });

  test("converted spaces validate as a save file", async () => {
    const root = split("column", 2, split("row", 1, leaf("t1"), mod("fluid-tabs")), leaf("t2", 3), leaf("t9"));
    const terminals = [term("t1", { agent: "omp", paneName: "chat" }), term("t2", { agent: "codex" })];
    const spaces = [space("proj-a", FOLDER, tab("1", root)), space("Mail", null, tab("inbox", bare("t2")))];
    expect(validateSave(asFile(await run(spaces, terminals)))).toEqual([]);
  });

  test("saves a fluid-notepad mod pane as a note node", async () => {
    const root = split("row", 1, leaf("t1"), mod("fluid-notepad", { file: "daily.notes-1" }), mod("fluid-tabs", { pinned: true }));
    const out = await run([space("proj-a", FOLDER, tab("1", root))], [term("t1")]);
    expect(out[0]?.tabs[0]?.root).toEqual({
      kind: "split", direction: "row", weight: 1,
      children: [
        shell(1),
        { kind: "note", weight: 1, note: "daily.notes-1" },
        { kind: "pane", weight: 1, name: null, cwd: null, shell: null, running: { type: "mod", mod: "fluid-tabs", props: { pinned: true } }, purpose: null },
      ],
    });
    expect(validateSave(asFile(out))).toEqual([]);
  });

  test("keeps a notepad pane without a valid note id as an ordinary mod pane", async () => {
    const root = split("column", 1, mod("fluid-notepad", {}), mod("fluid-notepad", { file: "bad id" }), mod("fluid-notepad", { file: 5 }));
    const out = await run([space("proj-a", FOLDER, tab("1", root))]);
    expect(panesIn(out).map(p => p.running)).toEqual([
      { type: "mod", mod: "fluid-notepad", props: {} },
      { type: "mod", mod: "fluid-notepad", props: { file: "bad id" } },
      { type: "mod", mod: "fluid-notepad", props: { file: 5 } },
    ]);
  });

  test("gives every pane its terminal's purpose, and null where there is none", async () => {
    const purposes: PurposeStore = { version: 1, terminals: { t1: { text: "fix login", at: "2026-12-14T09:00:00.000Z" } } };
    const root = split("row", 1, leaf("t1"), leaf("t2"), mod("fluid-tabs"));
    const out = await run([space("proj-a", FOLDER, tab("1", root))], [term("t1"), term("t2")], [], [], purposes);
    expect(panesIn(out).map((p) => p.purpose)).toEqual(["fix login", null, null]);
  });
});
