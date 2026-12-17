import { describe, expect, test } from "bun:test";
import { SAVE_FORMAT, SAVE_VERSION, type SaveFile, type SaveNode, type SavePane, type SaveSpace, type SaveSplit, type SaveTab, type SaveThread } from "../schema";
import { planLoad } from "./plan";
import type { LoadPlan } from "./types";

const pane = (over: Partial<SavePane> = {}): SavePane => ({ kind: "pane", weight: 1, name: null, cwd: null, shell: "pwsh.exe", running: { type: "shell" }, purpose: null, ...over });
const row = (...children: SaveNode[]): SaveSplit => ({ kind: "split", direction: "row", weight: 1, children });
const column = (...children: SaveNode[]): SaveSplit => ({ kind: "split", direction: "column", weight: 1, children });
const tab = (name: string, root: SaveNode, named = true): SaveTab => ({ name, named, root });
const space = (name: string, tabs: SaveTab[], opts: { folder?: string; named?: boolean } = {}): SaveSpace => ({ name, named: opts.named ?? true, folder: opts.folder ?? null, tabs });
const save = (...spaces: SaveSpace[]): SaveFile => ({ format: SAVE_FORMAT, version: SAVE_VERSION, name: "morning", savedAt: "2026-12-14T08:00:00.000Z", source: { hcVersion: "0.1.22", session: "default" }, spaces });
const threadOf = (resume: string[] | null): SaveThread => ({ id: "abc-123", title: null, file: null, confidence: "exact", resume, lastActive: null });
const agentPane = (thread: SaveThread | null, cwd = "C:\\b"): SavePane => pane({ cwd, running: { type: "agent", agent: "omp", thread } });
/** id, command and args of each step: what the executor sends. */
const calls = (plan: LoadPlan) => plan.steps.map(({ id, command, args }) => ({ id, command, args }));

describe("planLoad: purposes", () => {
  test("a pane's purpose rides on the step that creates its terminal", () => {
    const plan = planLoad(save(space("proj-a", [
      tab("main", row(pane({ cwd: "C:\\a", purpose: "fix login" }), pane({ cwd: "C:\\b" }))),
      tab("other", pane({ cwd: "C:\\c", purpose: "watch tests" })),
    ])));
    expect(plan.steps.map(s => [s.command, s.purpose ?? null])).toEqual([
      ["space.new", "fix login"],
      ["pane.focus", null],
      ["terminal.open", null],
      ["tab.new", "watch tests"],
    ]);
  });
});

describe("planLoad: one tab", () => {
  test("a single shell pane is one space.new in the pane's folder", () => {
    const plan = planLoad(save(space("proj-a", [tab("main", pane({ cwd: "C:\\a" }))])));
    expect(calls(plan)).toEqual([{ id: "s1", command: "space.new", args: { focus: false, name: "proj-a", tab: "main", folder: "C:\\a" } }]);
    expect(plan.notes).toEqual([]);
  });

  test("the space folder is the fallback when the first pane has no cwd", () => {
    const plan = planLoad(save(space("proj-a", [tab("main", pane())], { folder: "C:\\work" })));
    expect(calls(plan)).toEqual([{ id: "s1", command: "space.new", args: { focus: false, name: "proj-a", tab: "main", folder: "C:\\work" } }]);
  });

  test("a row of three splits right, each new pane from the previous one", () => {
    const plan = planLoad(save(space("proj-a", [tab("main", row(pane({ cwd: "C:\\a" }), pane({ cwd: "C:\\b" }), pane({ cwd: "C:\\c" })))])));
    expect(calls(plan)).toEqual([
      { id: "s1", command: "space.new", args: { focus: false, name: "proj-a", tab: "main", folder: "C:\\a" } },
      { id: "s2", command: "pane.focus", args: { terminal: { $ref: "s1.terminal" } } },
      { id: "s3", command: "terminal.open", args: { place: "right", folder: "C:\\b" } },
      { id: "s4", command: "pane.focus", args: { terminal: { $ref: "s3.terminal" } } },
      { id: "s5", command: "terminal.open", args: { place: "right", folder: "C:\\c" } },
    ]);
    expect(plan.notes).toEqual(["split sizes are approximated"]);
  });

  test("a column of two splits down from the first pane", () => {
    const plan = planLoad(save(space("proj-a", [tab("main", column(pane({ cwd: "C:\\a" }), pane({ cwd: "C:\\b" })))])));
    expect(calls(plan)).toEqual([
      { id: "s1", command: "space.new", args: { focus: false, name: "proj-a", tab: "main", folder: "C:\\a" } },
      { id: "s2", command: "pane.focus", args: { terminal: { $ref: "s1.terminal" } } },
      { id: "s3", command: "terminal.open", args: { place: "down", folder: "C:\\b" } },
    ]);
    expect(plan.notes).toEqual(["split sizes are approximated"]);
  });

  test("a named pane is focused and renamed once the panes around it exist", () => {
    const plan = planLoad(save(space("proj-a", [tab("main", row(pane({ name: "editor", cwd: "C:\\a" }), pane({ cwd: "C:\\b" })))])));
    expect(calls(plan)).toEqual([
      { id: "s1", command: "space.new", args: { focus: false, name: "proj-a", tab: "main", folder: "C:\\a" } },
      { id: "s2", command: "pane.focus", args: { terminal: { $ref: "s1.terminal" } } },
      { id: "s3", command: "terminal.open", args: { place: "right", folder: "C:\\b" } },
      { id: "s4", command: "pane.focus", args: { terminal: { $ref: "s1.terminal" } } },
      { id: "s5", command: "pane.rename", args: { name: "editor" } },
    ]);
  });

  test("the saver's note is copied into notes", () => {
    const plan = planLoad(save(space("proj-a", [tab("main", pane({ note: "thread could not be determined" }))])));
    expect(plan.notes.join("\n")).toContain("thread could not be determined");
  });
});
describe("planLoad: tabs and spaces", () => {
  test("a second tab in a space is a tab.new that references the space step", () => {
    const plan = planLoad(save(space("proj-a", [tab("main", pane({ cwd: "C:\\a" })), tab("logs", pane({ cwd: "C:\\l" }))])));
    expect(calls(plan)).toEqual([
      { id: "s1", command: "space.new", args: { focus: false, name: "proj-a", tab: "main", folder: "C:\\a" } },
      { id: "s2", command: "tab.new", args: { space: { $ref: "s1.space" }, focus: false, name: "logs", folder: "C:\\l" } },
    ]);
  });

  test("each space opens with its own space.new", () => {
    const plan = planLoad(save(space("proj-a", [tab("main", pane({ cwd: "C:\\a" }))]), space("proj-b", [tab("main", pane({ cwd: "C:\\b" }))])));
    expect(calls(plan)).toEqual([
      { id: "s1", command: "space.new", args: { focus: false, name: "proj-a", tab: "main", folder: "C:\\a" } },
      { id: "s2", command: "space.new", args: { focus: false, name: "proj-b", tab: "main", folder: "C:\\b" } },
    ]);
  });

  test("spaces: [2] plans only the second space, with 1-based indexes", () => {
    const a = space("proj-a", [tab("main", pane({ cwd: "C:\\a" }))]);
    const b = space("proj-b", [tab("main", row(pane({ cwd: "C:\\b1" }), pane({ cwd: "C:\\b2" })))]);
    const plan = planLoad(save(a, b), { spaces: [2] });
    expect(calls(plan)).toEqual([
      { id: "s1", command: "space.new", args: { focus: false, name: "proj-b", tab: "main", folder: "C:\\b1" } },
      { id: "s2", command: "pane.focus", args: { terminal: { $ref: "s1.terminal" } } },
      { id: "s3", command: "terminal.open", args: { place: "right", folder: "C:\\b2" } },
    ]);
  });

  test("an empty selection plans no steps and no notes", () => {
    expect(planLoad(save(space("proj-a", [tab("main", row(pane(), pane()))])), { spaces: [] })).toEqual({ steps: [], notes: [] });
  });

  test("an out-of-range space index throws; indexes are 1-based", () => {
    const one = save(space("proj-a", [tab("main", pane())]));
    expect(() => planLoad(one, { spaces: [2] })).toThrow("out of range");
    expect(() => planLoad(one, { spaces: [0] })).toThrow("out of range");
  });

  test("split sizes are noted only when a planned tab root is a split", () => {
    const single = space("proj-a", [tab("main", pane())]);
    const split = space("proj-b", [tab("main", row(pane(), pane()))]);
    expect(planLoad(save(single, split), { spaces: [1] }).notes).toEqual([]);
    expect(planLoad(save(single, split), { spaces: [2] }).notes).toEqual(["split sizes are approximated"]);
  });

  test("names are passed only when named; unnamed tabs carry no name", () => {
    const plan = planLoad(save(space("proj-a", [tab("main", pane({ cwd: "C:\\a" }), false), tab("logs", pane({ cwd: "C:\\l" }), false)], { named: false })));
    expect(plan.steps[0].args).toStrictEqual({ focus: false, folder: "C:\\a" });
    expect(plan.steps[1].args).toStrictEqual({ space: { $ref: "s1.space" }, focus: false, folder: "C:\\l" });
  });

  test("every $ref names an earlier step", () => {
    const plan = planLoad(rich());
    const refs = plan.steps.flatMap((step, i) => {
      const earlier = plan.steps.slice(0, i).map(s => s.id);
      return refsIn(step.args).map(ref => ({ ref, ok: earlier.includes(ref.slice(0, ref.indexOf("."))) }));
    });
    expect(refs.length).toBeGreaterThan(0);
    expect(refs.filter(r => !r.ok)).toEqual([]);
  });

  test("startsAgent is true exactly on steps whose args carry argv", () => {
    const plan = planLoad(rich());
    const starting = plan.steps.filter(s => s.startsAgent).map(s => s.id);
    expect(starting).toEqual(plan.steps.filter(s => "argv" in s.args).map(s => s.id));
    expect(starting).toEqual(["s1"]);
  });
});

/** Every `$ref` string in a value, at any depth. */
function refsIn(value: unknown): string[] {
  if (Array.isArray(value)) return value.flatMap(refsIn);
  if (typeof value !== "object" || value === null) return [];
  if ("$ref" in value && typeof value.$ref === "string") return [value.$ref];
  return Object.values(value as Record<string, unknown>).flatMap(refsIn);
}

/** Two spaces covering nesting, an agent, a mod, a name and a second tab. */
const rich = () =>
  save(
    space("proj-a", [
      tab("main", row(agentPane(threadOf(["omp", "--resume", "abc-123"]), "C:\\a"), column(pane({ cwd: "C:\\b" }), pane({ cwd: "C:\\c", name: "logs" })), pane({ cwd: null, running: { type: "mod", mod: "kanban", props: { board: 1 } } }))),
      tab("notes", pane({ cwd: "C:\\n" })),
    ], { folder: "C:\\proj" }),
    space("proj-b", [tab("main", pane({ cwd: "C:\\d" }))]),
  );
describe("planLoad: nested layout", () => {
  test("row[A, column[B, C], D] creates every sibling before subdividing the column", () => {
    const plan = planLoad(save(space("proj-a", [tab("main", row(pane({ cwd: "C:\\a" }), column(pane({ cwd: "C:\\b" }), pane({ cwd: "C:\\c" })), pane({ cwd: "C:\\d" })))])));
    expect(calls(plan)).toEqual([
      { id: "s1", command: "space.new", args: { focus: false, name: "proj-a", tab: "main", folder: "C:\\a" } },
      { id: "s2", command: "pane.focus", args: { terminal: { $ref: "s1.terminal" } } },
      { id: "s3", command: "terminal.open", args: { place: "right", folder: "C:\\b" } },
      { id: "s4", command: "pane.focus", args: { terminal: { $ref: "s3.terminal" } } },
      { id: "s5", command: "terminal.open", args: { place: "right", folder: "C:\\d" } },
      { id: "s6", command: "pane.focus", args: { terminal: { $ref: "s3.terminal" } } },
      { id: "s7", command: "terminal.open", args: { place: "down", folder: "C:\\c" } },
    ]);
  });
});

describe("planLoad: agents, programs and mods", () => {
  test("an agent with a resume argv opens with it and starts the agent", () => {
    const plan = planLoad(save(space("proj-a", [tab("main", agentPane(threadOf(["omp", "--resume", "abc-123"]), "C:\\a"))])));
    expect(calls(plan)).toEqual([
      { id: "s1", command: "space.new", args: { focus: false, name: "proj-a", tab: "main", folder: "C:\\a", argv: ["omp", "--resume", "abc-123"] } },
    ]);
    expect(plan.steps[0].startsAgent).toBe(true);
    expect(plan.notes).toEqual([]);
  });

  test("restore swaps --resume for --restore in an omp argv", () => {
    const plan = planLoad(save(space("proj-a", [tab("main", agentPane(threadOf(["omp", "--resume", "abc-123"]), "C:\\a"))])), { restore: true });
    expect(plan.steps[0].args.argv).toEqual(["omp", "--restore", "abc-123"]);
  });

  test("restore does not rewrite a non-omp agent's --resume (types.ts: omp only)", () => {
    const claude = pane({ cwd: "C:\\a", running: { type: "agent", agent: "claude", thread: threadOf(["claude", "--resume", "abc-123"]) } });
    const plan = planLoad(save(space("proj-a", [tab("main", claude)])), { restore: true });
    expect(plan.steps[0].args.argv).toEqual(["claude", "--resume", "abc-123"]);
  });

  test("an agent without a thread opens in its folder with no argv and a 'not resumed' note", () => {
    const plan = planLoad(save(space("proj-a", [tab("main", agentPane(null, "C:\\a"))])));
    expect(calls(plan)).toEqual([{ id: "s1", command: "space.new", args: { focus: false, name: "proj-a", tab: "main", folder: "C:\\a" } }]);
    expect(plan.steps[0].startsAgent).toBe(false);
    expect(plan.notes.join("\n")).toContain("not resumed");
  });

  test("a program pane keeps its folder, gets no argv, and is noted as not restarted", () => {
    const program = pane({ cwd: "C:\\a", running: { type: "program", command: "bun dev", processName: "bun.exe" } });
    const plan = planLoad(save(space("proj-a", [tab("main", program)])));
    expect(calls(plan)).toEqual([{ id: "s1", command: "space.new", args: { focus: false, name: "proj-a", tab: "main", folder: "C:\\a" } }]);
    expect(plan.notes.join("\n")).toContain("not restarted");
  });

  test("a mod pane beside the first pane is created with pane.split", () => {
    const mod = pane({ running: { type: "mod", mod: "kanban", props: { board: 1 } } });
    const plan = planLoad(save(space("proj-a", [tab("main", row(pane({ cwd: "C:\\a" }), mod))])));
    expect(calls(plan)).toEqual([
      { id: "s1", command: "space.new", args: { focus: false, name: "proj-a", tab: "main", folder: "C:\\a" } },
      { id: "s2", command: "pane.focus", args: { terminal: { $ref: "s1.terminal" } } },
      { id: "s3", command: "pane.split", args: { direction: "right", mod: "kanban", props: { board: 1 } } },
    ]);
  });

  test("a mod as a tab's first pane opens a shell in the space folder, with a note", () => {
    const mod = pane({ running: { type: "mod", mod: "kanban", props: {} } });
    const plan = planLoad(save(space("proj-a", [tab("main", mod)], { folder: "C:\\work" })));
    expect(calls(plan)).toEqual([{ id: "s1", command: "space.new", args: { focus: false, name: "proj-a", tab: "main", folder: "C:\\work" } }]);
    expect(plan.notes.join("\n")).toContain("opened as a shell");
  });
});

const note = (id: string): SaveNode => ({ kind: "note", weight: 1, note: id });
const titles: Record<string, string> = { daily: "Daily plan" };

describe("planLoad: note panes", () => {
  test("a note beside a pane splits as a fluid-notepad mod with its note id", () => {
    const plan = planLoad(
      save(space("proj-a", [tab("main", row(pane({ cwd: "C:\\a" }), note("daily")))])),
      { noteTitle: (id) => titles[id] ?? id },
    );
    expect(calls(plan)).toEqual([
      { id: "s1", command: "space.new", args: { focus: false, name: "proj-a", tab: "main", folder: "C:\\a" } },
      { id: "s2", command: "pane.focus", args: { terminal: { $ref: "s1.terminal" } } },
      { id: "s3", command: "pane.split", args: { direction: "right", mod: "fluid-notepad", props: { file: "daily" } } },
    ]);
    expect(plan.notes.join("\n")).toContain('note "Daily plan"');
  });

  test("a note in a column splits down; its title falls back to the id", () => {
    const plan = planLoad(save(space("proj-a", [tab("main", column(pane({ cwd: "C:\\a" }), note("ideas")))], { named: false })));
    expect(plan.steps.at(-1)).toMatchObject({
      command: "pane.split",
      args: { direction: "down", mod: "fluid-notepad", props: { file: "ideas" } },
    });
    expect(plan.notes).toContain('proj-a/main: note "ideas"');
  });

  test("a note as a later tab's first pane opens that tab as the note", () => {
    const plan = planLoad(save(space("proj-a", [
      tab("main", pane({ cwd: "C:\\a" })),
      tab("notes", note("daily")),
    ])));
    expect(calls(plan)).toEqual([
      { id: "s1", command: "space.new", args: { focus: false, name: "proj-a", tab: "main", folder: "C:\\a" } },
      { id: "s2", command: "tab.new", args: { space: { $ref: "s1.space" }, focus: false, name: "notes", mod: "fluid-notepad", props: { file: "daily" } } },
    ]);
    expect(plan.notes).toContain('proj-a/notes: note "daily"');
  });

  test("a note as a later tab's first pane anchors its sibling split", () => {
    const plan = planLoad(save(space("proj-a", [
      tab("main", pane({ cwd: "C:\\a" })),
      tab("notes", row(note("daily"), pane({ cwd: "C:\\b" }))),
    ])));
    expect(calls(plan)).toEqual([
      { id: "s1", command: "space.new", args: { focus: false, name: "proj-a", tab: "main", folder: "C:\\a" } },
      { id: "s2", command: "tab.new", args: { space: { $ref: "s1.space" }, focus: false, name: "notes", mod: "fluid-notepad", props: { file: "daily" } } },
      { id: "s3", command: "pane.focus", args: { pane: { $ref: "s2.pane" } } },
      { id: "s4", command: "terminal.open", args: { place: "right", folder: "C:\\b" } },
    ]);
  });

  test("a note as a space's first pane is split beside a stand-in shell", () => {
    const plan = planLoad(
      save(space("proj-a", [tab("notes", note("daily"))], { folder: "C:\\work" })),
      { noteTitle: (id) => titles[id] ?? id },
    );
    expect(calls(plan)).toEqual([
      { id: "s1", command: "space.new", args: { focus: false, name: "proj-a", tab: "notes", folder: "C:\\work" } },
      { id: "s2", command: "pane.focus", args: { terminal: { $ref: "s1.terminal" } } },
      { id: "s3", command: "pane.split", args: { direction: "right", mod: "fluid-notepad", props: { file: "daily" } } },
    ]);
    expect(plan.notes.join("\n")).toContain("opened beside a shell");
    expect(plan.notes.join("\n")).toContain('note "Daily plan"');
  });

  test("a version 1 slot with an old notepad mod pane still loads", () => {
    const old: SaveFile = {
      ...save(space("proj-a", [tab("main", row(
        pane({ cwd: "C:\\a" }),
        pane({ running: { type: "mod", mod: "fluid-notepad", props: { file: "legacy" } } }),
      ))])),
      version: 1,
    };
    const plan = planLoad(old);
    expect(plan.steps.some(s => s.command === "pane.split" && JSON.stringify(s.args) === JSON.stringify({ direction: "right", mod: "fluid-notepad", props: { file: "legacy" } }))).toBe(true);
  });
});
