// bun run src/load/cli.ts <save.json | slot> [--spaces 1,3] [--restore] [--delay-ms N] [--execute] [--live]
// Default is a DRY RUN that prints the plan. --execute runs it, but only against a scratch Herdr
// (HERDR_APP_HOME and HC_SESSION both set to scratch values) unless --live is also given.
// Loading only adds spaces/tabs/panes; it never closes or changes anything that exists.
import { readFile } from "node:fs/promises";
import { homedir } from "node:os";
import { join } from "node:path";
import { parseArgs } from "node:util";
import { noteTitle, notesIndexPath, readNotesIndex } from "../notes";
import { purposePath, setPurposes } from "../purpose";
import { parseSave } from "../schema";
import { resolveAppExe } from "../app-exe";
import { assertSafeTarget, executeLoad, formatPlan, makeRunner } from "./exec";
import { planLoad } from "./plan";

const { values, positionals } = parseArgs({
  args: Bun.argv.slice(2),
  allowPositionals: true,
  options: {
    spaces: { type: "string" },
    restore: { type: "boolean", default: false },
    "delay-ms": { type: "string", default: "1500" },
    execute: { type: "boolean", default: false },
    live: { type: "boolean", default: false },
  },
});

const target = positionals[0];
if (!target) {
  console.error("usage: bun run src/load/cli.ts <save.json | slot> [--spaces 1,3] [--restore] [--delay-ms N] [--execute] [--live]");
  process.exit(2);
}

const isPath = /[\\/]|\.json$/i.test(target);
const file = isPath ? target : join(homedir(), ".herdr-fluid", "saves", `${target}.json`);
const save = parseSave(JSON.parse(await readFile(file, "utf8")));

const spaces = values.spaces?.split(",").map(s => Number.parseInt(s, 10));
if (spaces?.some(Number.isNaN)) {
  console.error("--spaces takes comma-separated numbers, e.g. 1,3");
  process.exit(2);
}
const index = await readNotesIndex(notesIndexPath(homedir()));
const plan = planLoad(save, { spaces, restore: values.restore, noteTitle: (id) => noteTitle(index, id) });
console.log(formatPlan(plan));

if (!values.execute) {
  console.log("\nDry run: nothing was changed. Add --execute (against a scratch Herdr, or --live) to run it.");
  process.exit(0);
}

assertSafeTarget(process.env, { live: values.live });
const app = resolveAppExe(process.env);
const report = await executeLoad(plan, {
  run: makeRunner(app, process.env),
  sleep: ms => Bun.sleep(ms),
  delayMs: Number.parseInt(values["delay-ms"], 10),
  // A scratch Herdr keeps its own store: its terminal addresses also name live terminals.
  recordPurposes: async entries => { await setPurposes(purposePath(process.env.HERDR_APP_HOME || homedir()), entries, new Date()); },
});
if (report.ok) {
  console.log(`\nLoaded: ${report.ran.length} steps ran.`);
} else {
  console.error(`\nStopped at ${report.failed?.id}: ${report.failed?.error}\n${report.ran.length} steps had run; nothing was undone.`);
  process.exit(1);
}
