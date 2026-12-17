import { afterEach, describe, expect, test } from "bun:test";
import { mkdtemp, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join, sep } from "node:path";
import { noteTitle, notesDir, notesIndexPath, readNotesIndex } from "./notes";

const dirs: string[] = [];
afterEach(async () => {
  await Promise.all(dirs.splice(0).map((dir) => rm(dir, { recursive: true, force: true })));
});

async function tempDir(): Promise<string> {
  const dir = await mkdtemp(join(tmpdir(), "herdr-fluid-notes-"));
  dirs.push(dir);
  return dir;
}

describe("notes index", () => {
  test("lives under .herdr-fluid/notes inside home", () => {
    const home = join("C:\\Users", "u");
    expect(notesDir(home)).toBe(join(home, ".herdr-fluid", "notes"));
    expect(notesIndexPath(home).startsWith(notesDir(home) + sep)).toBe(true);
    expect(notesIndexPath(home).endsWith("index.json")).toBe(true);
  });

  test("reads titles and falls back to the note id when untitled or absent", async () => {
    const dir = await tempDir();
    const path = join(dir, "index.json");
    await writeFile(path, JSON.stringify({ version: 1, notes: { daily: { title: "Daily plan", created: 1, updated: 2 }, blank: { title: "  " } } }));

    const index = await readNotesIndex(path);
    expect(noteTitle(index, "daily")).toBe("Daily plan");
    expect(noteTitle(index, "blank")).toBe("blank");
    expect(noteTitle(index, "missing")).toBe("missing");
  });

  test("treats a missing or broken index as empty", async () => {
    const dir = await tempDir();
    expect(await readNotesIndex(join(dir, "absent.json"))).toEqual({ version: 1, notes: {} });
    const broken = join(dir, "broken.json");
    await writeFile(broken, "{not json");
    expect(await readNotesIndex(broken)).toEqual({ version: 1, notes: {} });
  });
});
