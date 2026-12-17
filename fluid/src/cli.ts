// JSON entry point for the herdr-fluid mods (see cli-contract.ts). Prints one JSON document on stdout.
//   bun run src/cli.ts slots
//   bun run src/cli.ts save <name>
//   bun run src/cli.ts load <name> (--dry-run | --apply) [--spaces 1,3] [--restore]
//   bun run src/cli.ts search <query>
//   bun run src/cli.ts launch --argv-json '["omp"]' [--folder <dir>] [--name <name>] [--purpose <text>] [--new-space]
//   bun run src/cli.ts purpose <terminal> [text]   (no text clears the purpose)
// `load --apply` runs against the live Herdr only when HERDR_APP_HOME and HC_SESSION are both unset;
// if either is set it insists on scratch values for both (see assertSafeTarget).
import { randomUUID } from "node:crypto";
import { mkdir, readFile, writeFile } from "node:fs/promises";
import { homedir } from "node:os";
import { dirname, join } from "node:path";
import { parseArgs } from "node:util";
import { resolveAppExe } from "./app-exe";
import { launchAgent } from "./launch";
import { assertSafeTarget, executeLoad, makeRunner } from "./load/exec";
import { planLoad } from "./load/plan";
import { noteTitle, notesIndexPath, readNotesIndex } from "./notes";
import { purposeOf, purposePath, setPurposes, updatePurpose } from "./purpose";
import { parseSave, panesOf } from "./schema";
import { captureState } from "./save";
import { createRealIO } from "./save/io";
import { searchPanes } from "./search";
import { createSearchIO } from "./search/io";
import { listSlots, slotsDir, summarizeSave } from "./slots";

const { values, positionals } = parseArgs({
  args: Bun.argv.slice(2),
  allowPositionals: true,
  options: {
    "dry-run": { type: "boolean", default: false },
    apply: { type: "boolean", default: false },
    spaces: { type: "string" },
    restore: { type: "boolean", default: false },
    "argv-json": { type: "string" },
    folder: { type: "string" },
    name: { type: "string" },
    purpose: { type: "string" },
    "new-space": { type: "boolean", default: false },
  },
});
const [command, arg, arg2] = positionals;
const env = process.env;
const appExe = resolveAppExe(env);
const hcExe = join(env.LOCALAPPDATA ?? "", "Programs", "herdr-core", "hc.exe");
// A scratch Herdr (HERDR_APP_HOME set) keeps its own store: its terminal addresses (t2...) also name live terminals.
const purposeFile = purposePath(env.HERDR_APP_HOME || homedir());

function need(value: string | undefined, what: string): string {
  if (!value) throw new Error(`missing ${what}`);
  return value;
}

async function loadSlot(name: string) {
  return parseSave(JSON.parse(await readFile(join(slotsDir(homedir()), `${name}.json`), "utf8")));
}

async function hcLabel(terminal: string, keyValue: string): Promise<void> {
  const proc = Bun.spawn([hcExe, "label", terminal, keyValue], { stdout: "pipe", stderr: "pipe", env });
  if ((await proc.exited) !== 0) throw new Error(`hc label failed: ${(await new Response(proc.stderr).text()).trim()}`);
}

async function main(): Promise<unknown> {
  switch (command) {
    case "slots": {
      const home = homedir();
      const index = await readNotesIndex(notesIndexPath(home));
      return { slots: await listSlots(slotsDir(home), { noteTitle: (id) => noteTitle(index, id) }) };
    }
    case "save": {
      const name = need(arg, "slot name");
      if (!/^[\w.-]+$/.test(name)) throw new Error("slot names use letters, digits, . _ -");
      const save = await captureState({ name, io: createRealIO(env) });
      const path = join(slotsDir(homedir()), `${name}.json`);
      await mkdir(dirname(path), { recursive: true });
      await writeFile(path, JSON.stringify(save, null, 2));
      return { name, path, ...summarizeSave(save) };
    }
    case "load": {
      const save = await loadSlot(need(arg, "slot name"));
      const spaces = values.spaces?.split(",").map(s => Number.parseInt(s, 10));
      if (spaces?.some(Number.isNaN)) throw new Error("--spaces takes comma-separated numbers, e.g. 1,3");
      const index = await readNotesIndex(notesIndexPath(homedir()));
      const plan = planLoad(save, { spaces, restore: values.restore, noteTitle: (id) => noteTitle(index, id) });
      if (!values.apply) {
        const chosen = (spaces ?? save.spaces.map((_, i) => i + 1)).flatMap(i => (save.spaces[i - 1] ? [{ i, s: save.spaces[i - 1] }] : []));
        return {
          spaces: chosen.map(({ i, s }) => ({
            index: i,
            name: s?.name,
            tabs: s?.tabs.length,
            agents: s?.tabs.flatMap(t => panesOf(t.root)).filter(p => p.running.type === "agent").length,
          })),
          steps: plan.steps.length,
          notes: plan.notes,
        };
      }
      assertSafeTarget(env, { live: !env.HERDR_APP_HOME && !env.HC_SESSION });
      const report = await executeLoad(plan, {
        run: makeRunner(appExe, env),
        sleep: ms => Bun.sleep(ms),
        delayMs: 1500,
        recordPurposes: async entries => { await setPurposes(purposeFile, entries, new Date()); },
      });
      return { ok: report.ok, steps: report.ran.length, failed: report.failed, notes: plan.notes };
    }
    case "search":
      return { hits: await searchPanes(need(arg, "query"), createSearchIO(env)) };
    case "launch": {
      const argv: unknown = JSON.parse(need(values["argv-json"], "--argv-json"));
      if (!Array.isArray(argv) || argv.length === 0 || !argv.every(a => typeof a === "string")) throw new Error("--argv-json must be a non-empty string array");
      return launchAgent(
        { argv, folder: values.folder ?? null, name: values.name, purpose: values.purpose, newSpace: values["new-space"] },
        {
          run: makeRunner(appExe, env),
          label: hcLabel,
          recordPurpose: (terminal, text) => updatePurpose(purposeFile, terminal, text, new Date()),
          newId: randomUUID,
        },
      );
    }
    case "purpose": {
      const terminal = need(arg, "terminal address");
      const store = await updatePurpose(purposeFile, terminal, arg2 ?? "", new Date());
      return { terminal, purpose: purposeOf(store, terminal) };
    }
    default:
      throw new Error("usage: slots | save <name> | load <name> (--dry-run|--apply) | search <query> | launch --argv-json ... | purpose <terminal> [text]");
  }
}

try {
  console.log(JSON.stringify(await main()));
} catch (e) {
  console.log(JSON.stringify({ error: e instanceof Error ? e.message : String(e) }));
  process.exit(1);
}
