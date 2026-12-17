import { expect, test } from "bun:test";
import { planLoad } from "../load/plan";
import { panesOf } from "../schema";
import { captureState } from "./index";
import { slugForCwd } from "./omp";
import type { SaverIO } from "./types";

const ROOT = "C:\\sessions";
const SESSION_FILE = `${ROOT}\\${slugForCwd("C:\\work\\proj-a")}\\2026-12-01T00-00-00-000Z_0a1b2c3d-0000-4000-8000-00000000abcd.jsonl`;

/** One space, one tab: a row of [shell, column[omp agent, dev server]]. */
const fakeIO = (): SaverIO => ({
  ompSessionsRoot: ROOT,
  session: "default",
  docGet: async () => ({
    spaces: [{
      id: "sp1", name: "proj-a", folder: "C:\\work\\proj-a",
      tabs: [{
        id: "tb1", name: "1",
        root: {
          id: "r", type: "row",
          children: [
            { id: "a", type: "block", size: { weight: 2 }, content: { terminal: "t1" } },
            { id: "c", type: "column", size: { weight: 1 }, children: [
              { id: "b", type: "block", content: { terminal: "t2" } },
              { id: "d", type: "block", content: { terminal: "t3" } },
            ] },
          ],
        },
      }],
    }],
  }),
  terminals: async () => [
    { address: "t1", agent: "C:\\Program Files\\PowerShell\\7\\pwsh.exe", cwd: "C:\\work\\proj-a", title: null, shellPid: 10, paneName: null },
    { address: "t2", agent: "omp", cwd: "C:\\work\\proj-a", title: "\u03c0 > \u283f Fix Login", shellPid: 20, paneName: "login" },
    { address: "t3", agent: "pwsh.exe", cwd: "C:\\work\\proj-a\\api", title: null, shellPid: 30, paneName: null },
  ],
  processes: async () => [{ pid: 31, ppid: 30, name: "bun.exe" }, { pid: 32, ppid: 30, name: "conhost.exe" }],
  sessionFiles: async dir => (dir.includes("proj-a") ? [{ file: SESSION_FILE, mtimeMs: Date.parse("2026-12-01T00:00:00Z") }] : []),
  sessionTitle: async () => "Fix login flow",
  hcVersion: async () => "0.1.22",
  purposes: async () => ({
    version: 1,
    terminals: {
      t1: { text: "run the tests", at: "2026-12-14T09:00:00.000Z" },
      t3: { text: "watch the dev server", at: "2026-12-14T09:00:00.000Z" },
    },
  }),
});

test("a captured workspace round-trips into a plan that resumes the agent and notes the dev server", async () => {
  const save = await captureState({ name: "t", io: fakeIO(), now: () => new Date("2026-12-14T00:00:00Z") });
  const panes = panesOf(save.spaces[0]!.tabs[0]!.root);
  expect(panes.map(p => p.running.type)).toEqual(["shell", "agent", "program"]);
  expect(panes[1]!.running).toMatchObject({ type: "agent", agent: "omp", thread: { id: "0a1b2c3d-0000-4000-8000-00000000abcd", confidence: "title-match" } });
  expect(panes.map(p => p.purpose)).toEqual(["run the tests", null, "watch the dev server"]);

  const plan = planLoad(save);
  const resume = plan.steps.find(s => s.startsAgent);
  expect(resume?.args.argv).toEqual(["omp", "--resume", "0a1b2c3d-0000-4000-8000-00000000abcd"]);
  expect(plan.notes.some(n => n.includes("bun.exe") && n.includes("not restarted"))).toBe(true);
  expect(plan.steps.filter(s => s.command === "pane.rename").map(s => s.args.name)).toEqual(["login"]);
});
