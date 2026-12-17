// bun run src/save/cli.ts <name> [--out <file>] [--summary-only]
// Reads the live Herdr workspace (read-only) and writes a save slot. The printed summary is redacted:
// counts only, never names, folders or titles.
import { mkdir, writeFile } from "node:fs/promises";
import { homedir } from "node:os";
import { dirname, join } from "node:path";
import { parseArgs } from "node:util";
import { notesOf, panesOf, type SaveFile } from "../schema";
import { captureState } from "./index";
import { createRealIO } from "./io";

function tally(keys: string[]): string {
  const counts = new Map<string, number>();
  for (const k of keys) counts.set(k, (counts.get(k) ?? 0) + 1);
  return [...counts].map(([k, n]) => `${k}=${n}`).join(" ") || "none";
}

function summarize(save: SaveFile): string {
  const tabs = save.spaces.flatMap(s => s.tabs);
  const panes = tabs.flatMap(t => panesOf(t.root));
  const notes = tabs.flatMap(t => notesOf(t.root));
  const agents = panes.flatMap(p => (p.running.type === "agent" ? [p.running] : []));
  return [
    `spaces=${save.spaces.length} tabs=${tabs.length} panes=${panes.length + notes.length}`,
    `panes by type: ${tally([...panes.map(p => p.running.type), ...notes.map(() => "note")])}`,
    `agent threads: ${tally(agents.map(a => a.thread?.confidence ?? "none"))}`,
  ].join("\n");
}

const { values, positionals } = parseArgs({
  args: Bun.argv.slice(2),
  allowPositionals: true,
  options: { out: { type: "string" }, "summary-only": { type: "boolean", default: false } },
});

const name = positionals[0];
if (!name || !/^[\w.-]+$/.test(name)) {
  console.error("usage: bun run src/save/cli.ts <name> [--out <file>] [--summary-only]  (name: letters, digits, . _ -)");
  process.exit(2);
}

const save = await captureState({ name, io: createRealIO(process.env) });
console.log(summarize(save));
if (values["summary-only"]) {
  console.log("summary only: nothing written");
} else {
  const out = values.out ?? join(homedir(), ".herdr-fluid", "saves", `${name}.json`);
  await mkdir(dirname(out), { recursive: true });
  await writeFile(out, JSON.stringify(save, null, 2));
  console.log(`saved: ${out}`);
}
