import { describe, expect, test } from "bun:test";
import { join } from "node:path";
import type { SearchHit } from "../cli-contract";
import { slugForCwd } from "../save/omp";
import type { DocNode, DocSpace, SessionFile, TerminalInfo } from "../save/types";
import { type SearchIO, searchPanes } from "./index";

const ROOT = "C:\\s";

interface SessionFixture { name: string; mtimeMs: number; title: string | null; jsonl: string }

interface FakeSpec {
  terminals: TerminalInfo[];
  spaces?: DocSpace[];
  /** Screen text per terminal address. An Error makes readScreen reject. */
  screens?: Record<string, string | Error>;
  /** Session files, keyed by the cwd of the pane they belong to. */
  sessions?: Record<string, SessionFixture[]>;
}

interface Fake { io: SearchIO; screenReads: string[]; fileReads: string[] }

/** Synthetic io. Session files live in join(ROOT, slugForCwd(cwd)), as the resolver expects. */
function fake(spec: FakeSpec): Fake {
  const dirFiles = new Map<string, SessionFile[]>();
  const titles = new Map<string, string>();
  const texts = new Map<string, string>();
  for (const [cwd, fixtures] of Object.entries(spec.sessions ?? {})) {
    const dir = join(ROOT, slugForCwd(cwd));
    dirFiles.set(dir, fixtures.map((f) => ({ file: join(dir, f.name), mtimeMs: f.mtimeMs })));
    for (const f of fixtures) {
      const file = join(dir, f.name);
      if (f.title !== null) titles.set(file, f.title);
      texts.set(file, f.jsonl);
    }
  }
  const screenReads: string[] = [];
  const fileReads: string[] = [];
  const io: SearchIO = {
    ompSessionsRoot: ROOT,
    terminals: async () => spec.terminals,
    docGet: async () => ({ spaces: spec.spaces ?? [] }),
    sessionFiles: async (dir) => dirFiles.get(dir) ?? [],
    sessionTitle: async (file) => titles.get(file) ?? null,
    readScreen: async (address) => {
      screenReads.push(address);
      const screen = spec.screens?.[address] ?? "";
      if (screen instanceof Error) throw screen;
      return screen;
    },
    readFileText: async (file) => {
      fileReads.push(file);
      return texts.get(file) ?? "";
    },
  };
  return { io, screenReads, fileReads };
}

const term = (address: string, over: Partial<TerminalInfo> = {}): TerminalInfo => ({
  address, agent: null, cwd: null, title: null, shellPid: null, paneName: null, ...over,
});
const leaf = (id: string, terminal: string, title?: string): DocNode =>
  title === undefined ? { id, type: "block", content: { terminal } } : { id, type: "block", title, content: { terminal } };
const branch = (type: "row" | "column", id: string, children: DocNode[]): DocNode => ({ id, type, children });
const space = (name: string, tabs: [string, DocNode][]): DocSpace => ({
  id: `space-${name}`,
  name,
  folder: null,
  tabs: tabs.map(([tabName, root], i) => ({ id: `${name}-tab-${i}`, name: tabName, root })),
});
const hitsOf = (hits: SearchHit[]): string[] => hits.map((h) => `${h.terminal}:${h.where}`);
const userLine = (text: string): string =>
  JSON.stringify({ type: "message", message: { role: "user", content: [{ type: "text", text }] } });
/** n (1-9) sets the file name's timestamp and uuid; mtimeMs decides which file is newest. */
const sessionFile = (n: number, mtimeMs: number, jsonl: string, title: string | null = null): SessionFixture => ({
  name: `2026-12-14T1${n}-00-00-000Z_0a1b2c3d-0000-4000-8000-${String(n).padStart(12, "0")}.jsonl`,
  mtimeMs, title, jsonl,
});

describe("query handling", () => {
  test("empty and whitespace-only queries return no hits", async () => {
    const { io } = fake({ terminals: [term("t1", { title: "needle" })] });
    expect(await searchPanes("", io)).toEqual([]);
    expect(await searchPanes(" \t\n ", io)).toEqual([]);
  });

  test("the query is trimmed before matching", async () => {
    const { io } = fake({ terminals: [term("t1", { title: "a needle here" })] });
    expect(hitsOf(await searchPanes("  needle  ", io))).toEqual(["t1:title"]);
  });
});

describe("ranking", () => {
  test("a screen hit on t1 sorts after a name hit on t2", async () => {
    const { io, screenReads } = fake({
      terminals: [term("t1"), term("t2")],
      spaces: [space("S", [["T", branch("row", "r", [leaf("l1", "t1"), leaf("l2", "t2", "needle pane")])]])],
      screens: { t1: "text with needle inside", t2: "" },
    });
    expect(hitsOf(await searchPanes("needle", io))).toEqual(["t2:name", "t1:screen"]);
    expect(screenReads).toHaveLength(2);
  });

  test("at most three hits per terminal when all five sources match", async () => {
    const { io, fileReads } = fake({
      terminals: [term("t1", { agent: "omp", cwd: "C:\\needle\\a", title: "needle title" })],
      spaces: [space("S", [["T", leaf("l1", "t1", "needle name")]])],
      screens: { t1: "needle screen" },
      sessions: { "C:\\needle\\a": [sessionFile(1, 10, userLine("needle session"), null)] },
    });
    expect(hitsOf(await searchPanes("needle", io))).toEqual(["t1:name", "t1:title", "t1:folder"]);
    expect(fileReads).toHaveLength(1);
  });

  test("hits of the same rank keep terminal order", async () => {
    const { io } = fake({
      terminals: [term("t3", { title: "needle c" }), term("t1", { title: "needle a" }), term("t2", { title: "b" })],
    });
    expect(hitsOf(await searchPanes("needle", io))).toEqual(["t3:title", "t1:title"]);
  });

  test("limit keeps the best-ranked hits, not the first found", async () => {
    const { io } = fake({ terminals: [term("t1"), term("t2", { title: "needle" })], screens: { t1: "needle" } });
    expect(hitsOf(await searchPanes("needle", io, { limit: 1 }))).toEqual(["t2:title"]);
  });
});

describe("slow sources", () => {
  test("a 2-character query skips screens and session files but keeps shallow hits", async () => {
    const { io, screenReads, fileReads } = fake({
      terminals: [term("t1", { agent: "omp", cwd: "C:\\ab", title: "xabx" })],
      spaces: [space("S", [["T", leaf("l1", "t1", "ab pane")]])],
      screens: { t1: "ab" },
      sessions: { "C:\\ab": [sessionFile(1, 5, userLine("ab in a session"))] },
    });
    expect(hitsOf(await searchPanes("ab", io))).toEqual(["t1:name", "t1:title", "t1:folder"]);
    expect(screenReads).toEqual([]);
    expect(fileReads).toEqual([]);
  });

  test("a 3-character query does search screens", async () => {
    const { io, screenReads } = fake({ terminals: [term("t1")], screens: { t1: "abc" } });
    expect(hitsOf(await searchPanes("abc", io))).toEqual(["t1:screen"]);
    expect(screenReads).toEqual(["t1"]);
  });

  test("a throwing readScreen is swallowed and only loses that screen hit", async () => {
    const { io, screenReads } = fake({
      terminals: [term("t1", { title: "needle" }), term("t2")],
      screens: { t1: new Error("terminal ended"), t2: "needle on screen" },
    });
    expect(hitsOf(await searchPanes("needle", io))).toEqual(["t1:title", "t2:screen"]);
    expect(screenReads).toHaveLength(2);
  });
});

describe("space and tab", () => {
  test("name, space and tab come from a nested row/column document", async () => {
    const inner = branch("row", "row2", [leaf("l1", "t1", "needle pane"), leaf("l2", "t2")]);
    const { io } = fake({
      terminals: [term("t1")],
      spaces: [space("Work", [["Dev", branch("column", "col1", [branch("row", "row1", [inner])])]])],
    });
    const hits = await searchPanes("needle", io);
    expect(hits).toHaveLength(1);
    expect(hits[0]).toMatchObject({ terminal: "t1", space: "Work", tab: "Dev", where: "name" });
    expect(hits[0]?.snippet).toContain("needle");
  });

  test("a terminal absent from the document has null space and tab", async () => {
    const { io } = fake({ terminals: [term("t9", { title: "needle" })] });
    const hits = await searchPanes("needle", io);
    expect(hits).toHaveLength(1);
    expect(hits[0]).toMatchObject({ terminal: "t9", space: null, tab: null, where: "title" });
  });
});

describe("omp session text", () => {
  test("a lone omp pane in a folder reads its newest session file", async () => {
    const { io, fileReads } = fake({
      terminals: [term("t1", { agent: "omp", cwd: "C:\\proj\\alpha" })],
      sessions: {
        "C:\\proj\\alpha": [
          sessionFile(1, 100, userLine("old text"), null),
          sessionFile(2, 200, userLine("the needle is here"), null),
        ],
      },
    });
    const hits = await searchPanes("needle", io);
    expect(hitsOf(hits)).toEqual(["t1:session"]);
    expect(hits[0]?.snippet).toContain("needle");
    expect(fileReads).toHaveLength(1);
    expect(fileReads[0]).toContain("2026-12-14T12");
  });

  test("the agent name is case-insensitive", async () => {
    const { io } = fake({
      terminals: [term("t1", { agent: "OMP", cwd: "C:\\proj\\alpha" })],
      sessions: { "C:\\proj\\alpha": [sessionFile(1, 1, userLine("a needle"), null)] },
    });
    expect(hitsOf(await searchPanes("needle", io))).toEqual(["t1:session"]);
  });

  test("a non-omp agent never gets a session hit and never reads a session file", async () => {
    const { io, fileReads } = fake({
      terminals: [term("t1", { agent: "claude", cwd: "C:\\proj\\alpha", title: "needle title" })],
      sessions: { "C:\\proj\\alpha": [sessionFile(1, 1, userLine("a needle"), null)] },
    });
    expect(hitsOf(await searchPanes("needle", io))).toEqual(["t1:title"]);
    expect(fileReads).toEqual([]);
  });

  test("an omp pane whose folder has no session files gets no session hit", async () => {
    const { io, fileReads } = fake({ terminals: [term("t1", { agent: "omp", cwd: "C:\\proj\\empty" })] });
    expect(await searchPanes("needle", io)).toEqual([]);
    expect(fileReads).toEqual([]);
  });
});
