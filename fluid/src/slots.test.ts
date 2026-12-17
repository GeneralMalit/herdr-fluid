import { afterEach, beforeEach, describe, expect, test } from "bun:test";
import { mkdtemp, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join, sep } from "node:path";
import {
  SAVE_FORMAT,
  SAVE_VERSION,
  type Running,
  type SaveFile,
  type SaveNode,
  type SaveNote,
  type SavePane,
  type SaveSpace,
  type SaveTab,
} from "./schema";
import { listSlots, slotsDir, summarizeSave } from "./slots";

let dir: string;

beforeEach(async () => {
  dir = await mkdtemp(join(tmpdir(), "herdr-fluid-slots-"));
});

afterEach(async () => {
  await rm(dir, { recursive: true, force: true });
});

function pane(running: Running): SavePane {
  return { kind: "pane", weight: 1, name: null, cwd: null, shell: "pwsh.exe", running, purpose: null };
}

function note(note: string): SaveNote {
  return { kind: "note", weight: 1, note };
}

function tab(root: SaveNode): SaveTab {
  return { name: "1", named: false, root };
}

function space(name: string, tabs: SaveTab[]): SaveSpace {
  return { name, named: true, folder: null, tabs };
}

function saveFile(name: string, savedAt: string, spaces: SaveSpace[]): SaveFile {
  return { format: SAVE_FORMAT, version: SAVE_VERSION, name, savedAt, source: { hcVersion: null, session: "default" }, spaces };
}

function write(file: string, text: string): Promise<void> {
  return writeFile(join(dir, file), text);
}

const shellPane = pane({ type: "shell" });
const agentPane = pane({ type: "agent", agent: "omp", thread: null });
const programPane = pane({ type: "program", command: "npm run dev", processName: "node" });
/** row[shell, column[agent, program]]: 3 panes, 1 agent. */
const nested: SaveNode = {
  kind: "split",
  direction: "row",
  weight: 1,
  children: [shellPane, { kind: "split", direction: "column", weight: 1, children: [agentPane, programPane] }],
};
const work = space("work", [tab(shellPane)]);

describe("listSlots", () => {
  test("lists saves newest first, comparing savedAt as dates", async () => {
    await write("oldest.json", JSON.stringify(saveFile("oldest", "2026-12-13T23:00:00Z", [work])));
    // 09:00+02:00 is 07:00Z: older than the 08:00Z save, but its text sorts above it.
    await write("middle.json", JSON.stringify(saveFile("middle", "2026-12-14T09:00:00+02:00", [work])));
    await write("newest.json", JSON.stringify(saveFile("newest", "2026-12-14T08:00:00Z", [work])));

    const slots = await listSlots(dir);

    expect(slots.map((slot) => slot.name)).toEqual(["newest", "middle", "oldest"]);
  });

  test("describes each slot by file name, absolute path and counts", async () => {
    const spaces = [space("work", [tab(nested)]), space("play", [tab(shellPane)])];
    await write("morning.json", JSON.stringify(saveFile("morning", "2026-12-14T08:00:00Z", spaces)));

    expect(await listSlots(dir)).toEqual([
      {
        name: "morning",
        path: join(dir, "morning.json"),
        savedAt: "2026-12-14T08:00:00Z",
        spaces: 2,
        tabs: 2,
        panes: 4,
        agents: 1,
        spaceNames: ["work", "play"],
        notes: [],
      },
    ]);
  });

  test("reads a version 1 slot written before note panes", async () => {
    await write("old.json", JSON.stringify({ ...saveFile("old", "2026-12-14T08:00:00Z", [work]), version: 1 }));

    const slots = await listSlots(dir);
    expect(slots).toHaveLength(1);
    expect(slots[0]?.name).toBe("old");
  });

  test("shows note panes by resolved title, falling back to the note id", async () => {
    const root: SaveNode = {
      kind: "split",
      direction: "row",
      weight: 1,
      children: [shellPane, note("daily"), note("untitled-id")],
    };
    await write("notes.json", JSON.stringify(saveFile("notes", "2026-12-14T08:00:00Z", [space("work", [tab(root)])])));

    const [slot] = await listSlots(dir, { noteTitle: (id) => (id === "daily" ? "Daily plan" : id) });
    expect(slot?.notes).toEqual(["Daily plan", "untitled-id"]);
    expect(slot?.panes).toBe(3);
  });

  test("skips a file that is not valid JSON", async () => {
    await write("broken.json", "{not json");
    await write("good.json", JSON.stringify(saveFile("good", "2026-12-14T08:00:00Z", [work])));

    expect((await listSlots(dir)).map((slot) => slot.name)).toEqual(["good"]);
  });

  test("skips valid JSON that is not a save file, including another version", async () => {
    await write("other.json", JSON.stringify({ hello: "world" }));
    await write("future.json", JSON.stringify({ ...saveFile("future", "2026-12-14T08:00:00Z", [work]), version: 3 }));
    await write("good.json", JSON.stringify(saveFile("good", "2026-12-14T08:00:00Z", [work])));

    expect((await listSlots(dir)).map((slot) => slot.name)).toEqual(["good"]);
  });

  test("ignores files that are not named *.json", async () => {
    const text = JSON.stringify(saveFile("notes", "2026-12-14T08:00:00Z", [work]));
    await write("notes.txt", text);
    await write("morning.json.bak", text);
    await write("good.json", JSON.stringify(saveFile("good", "2026-12-14T08:00:00Z", [work])));

    expect((await listSlots(dir)).map((slot) => slot.name)).toEqual(["good"]);
  });

  test("returns no slots when the directory does not exist", async () => {
    expect(await listSlots(join(dir, "absent"))).toEqual([]);
  });
});

describe("summarizeSave", () => {
  test("counts spaces, tabs, panes and agents across a nested split tree", () => {
    const save = saveFile("morning", "2026-12-14T08:00:00Z", [space("work", [tab(nested)])]);

    expect(summarizeSave(save)).toEqual({
      savedAt: "2026-12-14T08:00:00Z",
      spaces: 1,
      tabs: 1,
      panes: 3,
      agents: 1,
      spaceNames: ["work"],
      notes: [],
    });
  });

  test("counts note panes and keeps their ids when no title resolver is given", () => {
    const root: SaveNode = { kind: "split", direction: "column", weight: 1, children: [shellPane, note("ideas")] };
    const save = saveFile("morning", "2026-12-14T08:00:00Z", [space("work", [tab(root)])]);

    expect(summarizeSave(save)).toMatchObject({ panes: 2, notes: ["ideas"] });
  });
 });

describe("slotsDir", () => {
  test("is the .herdr-fluid/saves folder inside the home directory", () => {
    const home = join(dir, "home");
    const saves = slotsDir(home);

    expect(saves.startsWith(home + sep)).toBe(true);
    expect(saves.split(sep).slice(-2)).toEqual([".herdr-fluid", "saves"]);
  });
});
