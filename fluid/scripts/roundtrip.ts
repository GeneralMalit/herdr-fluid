// Viability test for save/load, against an ISOLATED Herdr (see scratch.ps1; started with fluid/scripts/stub on PATH):
//   bun run scripts/roundtrip.ts --home <scratch home> --session <scratch session>
// The agent is a stub (scripts/stub/omp.cmd, called by absolute path because Herdr rewrites PATH for its shells);
// it appends its arguments to scripts/stub/stub.log.
// Builds a known layout, saves it, loads the save back into the same instance, and compares the two.
import { mkdir, rm, writeFile } from "node:fs/promises";
import { join } from "node:path";
import { parseArgs } from "node:util";
import { assertSafeTarget, executeLoad, makeRunner } from "../src/load/exec";
import { planLoad } from "../src/load/plan";
import { captureState } from "../src/save";
import { createRealIO } from "../src/save/io";
import { slugForCwd } from "../src/save/omp";
import type { DocNode, TerminalInfo } from "../src/save/types";

const { values } = parseArgs({ options: { home: { type: "string" }, session: { type: "string" } } });
const home = values.home;
const session = values.session;
if (!home || !session) throw new Error("--home and --session are required");
const stubCmd = join(import.meta.dir, "stub", "omp.cmd");
const stubLog = join(import.meta.dir, "stub", "stub.log");
await rm(stubLog, { force: true });

// Never inherit the pane's own core: only the scratch app home and scratch core session.
const { HC_TERMINAL_SOCKET: _s, HC_TERMINAL_ID: _i, HC_SCOPE: _c, ...inherited } = process.env;
const env = { ...inherited, HERDR_APP_HOME: home, HC_SESSION: session };
assertSafeTarget(env, { live: false });

const app = join(env.LOCALAPPDATA ?? "", "Programs", "herdr-app", "herdr-app.exe");
const rawRun = makeRunner(app, env);
const io = createRealIO(env);
/** With RT_TRACE=1, prints the space names after every command, to see which command creates which space. */
const run: typeof rawRun = async (command, args) => {
  const result = await rawRun(command, args);
  if (process.env.RT_TRACE === "1") console.log(`${command} -> ${(await io.docGet()).spaces.map(s => s.name || "~").join(", ")}`);
  return result;
};
const sessionsRoot = join(home, "home", ".omp", "agent", "sessions");
const sleep = (ms: number) => Bun.sleep(ms);

const work = join(home, "work", "proj-a");
await Promise.all([mkdir(join(work, "api"), { recursive: true }), mkdir(join(work, "web"), { recursive: true })]);

// 1. Source layout: tab 1 = row[shell, column[api (named), web]]; tab 2 = stub omp agent.
const a = await run("space.new", { name: "rt-space", folder: work, focus: false });
const first = a.terminal as string;
await run("pane.focus", { terminal: first });
const b = await run("terminal.open", { place: "right", folder: join(work, "api") });
await run("pane.focus", { terminal: b.terminal as string });
await run("pane.rename", { name: "api" });
await run("terminal.open", { place: "down", folder: join(work, "web") });
await run("tab.new", { space: a.space as string, name: "agent", folder: work, argv: [stubCmd], focus: false });

// 2. A synthetic omp session whose title matches the stub's terminal title.
const sessionId = "0a1b2c3d-0000-4000-8000-00000000abcd";
const sessionDir = join(sessionsRoot, slugForCwd(work));
await mkdir(sessionDir, { recursive: true });
await writeFile(join(sessionDir, `2026-12-14T00-00-00-000Z_${sessionId}.jsonl`), `${JSON.stringify({ type: "title", title: "Fix Login" })}\n`);

for (let i = 0; i < 30 && !(await io.terminals()).some(t => t.agent === "omp"); i++) await sleep(500);

// 3. Save, plan, load (into the same instance, next to the original).
const scratchIO = { ...io, ompSessionsRoot: sessionsRoot };
const captured = await captureState({ name: "rt", io: scratchIO });
// Real saves say `omp`; here the stub's absolute path stands in so the load starts the stub, not the real omp.
const save = JSON.parse(JSON.stringify(captured).replaceAll('"omp","--resume"', `${JSON.stringify(stubCmd)},"--resume"`)) as typeof captured;
const plan = planLoad(save);
console.log(`plan: ${plan.steps.length} steps; notes: ${plan.notes.join(" | ") || "none"}`);
const report = await executeLoad(plan, { run, sleep, delayMs: 800 });
if (!report.ok) throw new Error(`load failed at ${report.failed?.id}: ${report.failed?.error}`);
await sleep(4000);

// 4. Compare.
const shape = (n: DocNode): string => (n.children ? `${n.type}(${n.children.map(shape).join(",")})` : "pane");
const leaves = (n: DocNode): string[] => (n.children ? n.children.flatMap(leaves) : [n.content?.terminal ?? "?"]);
const { spaces } = await io.docGet();
const terms = new Map<string, TerminalInfo>((await io.terminals()).map(t => [t.address, t]));
const [orig, loaded] = spaces.filter(s => s.name === "rt-space").slice(-2);
const checks: [string, boolean][] = [["two rt-space spaces exist (original + loaded)", Boolean(orig && loaded)]];
if (orig && loaded) {
  const oTabs = orig.tabs.map(t => t.root);
  const lTabs = loaded.tabs.map(t => t.root);
  checks.push(["same number of tabs", oTabs.length === lTabs.length]);
  checks.push(["same split shape per tab", oTabs.map(shape).join("|") === lTabs.map(shape).join("|")]);
  const cwds = (roots: DocNode[]) => roots.flatMap(leaves).map(t => (terms.get(t)?.cwd ?? "?").toLowerCase());
  checks.push(["same folder per pane, in order", cwds(oTabs).join("|") === cwds(lTabs).join("|")]);
  const names = (roots: DocNode[]) => roots.flatMap(leaves).map(t => terms.get(t)?.paneName ?? "");
  checks.push(["same pane names", names(oTabs).join("|") === names(lTabs).join("|")]);
  checks.push(["original space still has its terminals", leaves(orig.tabs[0]!.root).every(t => terms.has(t))]);
}
const logged = (await Bun.file(stubLog).text()).split(/\r?\n/).map(l => l.trim()).filter(Boolean);
checks.push(["agent started once originally and once with `--resume <id>`", logged.includes("omp") && logged.includes(`omp --resume ${sessionId}`)]);

for (const [name, ok] of checks) console.log(`${ok ? "PASS" : "FAIL"}  ${name}`);
console.log(`stub log: ${JSON.stringify(logged)}`);
process.exit(checks.every(([, ok]) => ok) ? 0 : 1);
