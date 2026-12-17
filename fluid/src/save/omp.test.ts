import { describe, expect, test } from "bun:test";
import { join } from "node:path";
import { makeOmpResolver, normalizeTitle, slugForCwd } from "./omp";

const ROOT = "C:\\omp-sessions";
const CWD = "C:\\work\\proj-a";
const OTHER_CWD = "C:\\work\\proj-b";
const OLD_ID = "11111111-2222-4333-8444-555555555555";
const NEW_ID = "aaaaaaaa-bbbb-4ccc-8ddd-eeeeeeeeeeee";
const OLD_MTIME = Date.parse("2026-12-01T10:00:00.000Z");
const NEW_MTIME = Date.parse("2026-12-02T10:00:00.000Z");

const fileName = (id: string) => `2026-12-01T10-00-00-000Z_${id}.jsonl`;
const pathFor = (cwd: string, name: string) => join(ROOT, slugForCwd(cwd), name);

interface Fixture {
  cwd?: string;
  name: string;
  mtimeMs: number;
  title: string | null;
}

/** Fake saver IO: files exist only under the folder the resolver should compute for a cwd. */
function fakeIo(fixtures: Fixture[]) {
  const dirFor = (cwd: string) => join(ROOT, slugForCwd(cwd));
  const entries = fixtures.map((f) => ({
    cwd: f.cwd ?? CWD,
    file: join(dirFor(f.cwd ?? CWD), f.name),
    mtimeMs: f.mtimeMs,
    title: f.title,
  }));
  const byFile = new Map(entries.map((e) => [e.file, e.title]));
  return {
    ompSessionsRoot: ROOT,
    sessionFiles: async (slugDir: string) =>
      entries.filter((e) => dirFor(e.cwd) === slugDir).map((e) => ({ file: e.file, mtimeMs: e.mtimeMs })),
    sessionTitle: async (file: string) => byFile.get(file) ?? null,
  };
}

const pane = (title: string | null, cwd: string | null = CWD) => ({
  address: "t1", agent: "omp", cwd, title, shellPid: null, paneName: null,
});
const oldSession = (title: string | null) => ({ name: fileName(OLD_ID), mtimeMs: OLD_MTIME, title });
const newSession = (title: string | null) => ({ name: fileName(NEW_ID), mtimeMs: NEW_MTIME, title });

describe("slugForCwd", () => {
  test("replaces ':' and separators with '-', wrapped in '--'", () => {
    expect(slugForCwd("D:\\Desktop\\chats")).toBe("--D--Desktop-chats--");
    expect(slugForCwd("C:\\Games\\Mount & Blade 2 - Bannerlord")).toBe("--C--Games-Mount & Blade 2 - Bannerlord--");
  });
});

describe("normalizeTitle", () => {
  test("drops 'π >' and spinner glyphs, lower-cases, collapses whitespace", () => {
    expect(normalizeTitle("π > ⠿ Fix Login")).toBe("fix login");
    expect(normalizeTitle("⠿ Fix   Login")).toBe("fix login");
  });
});

describe("makeOmpResolver", () => {
  test("unique title match wins over a newer file", async () => {
    const resolve = makeOmpResolver(fakeIo([oldSession("Fix Login"), newSession("Refactor Auth")]));
    const res = await resolve(pane("π > ⠿ Fix Login"), 2);
    expect(res.thread).toEqual({
      id: OLD_ID,
      title: "Fix Login",
      file: pathFor(CWD, fileName(OLD_ID)),
      confidence: "title-match",
      resume: ["omp", "--resume", OLD_ID],
      lastActive: "2026-12-01T10:00:00.000Z",
    });
  });

  test("matches when one title contains the other", async () => {
    for (const [paneTitle, fileTitle] of [
      ["Fix Login", "Fix Login Bug"],
      ["Fix Login Bugfix", "Fix Login"],
    ] as const) {
      const resolve = makeOmpResolver(fakeIo([oldSession(fileTitle), newSession("Other Work")]));
      const res = await resolve(pane(paneTitle), 2);
      expect(res.thread?.id).toBe(OLD_ID);
      expect(res.thread?.confidence).toBe("title-match");
    }
  });

  test("two files with the same title: single omp pane falls back to the newest", async () => {
    const resolve = makeOmpResolver(fakeIo([oldSession("Fix Login"), newSession("Fix Login")]));
    const res = await resolve(pane("Fix Login"), 1);
    expect(res.thread?.id).toBe(NEW_ID);
    expect(res.thread?.confidence).toBe("newest-in-folder");
  });

  test("two files with the same title: several omp panes are ambiguous", async () => {
    const resolve = makeOmpResolver(fakeIo([oldSession("Fix Login"), newSession("Fix Login")]));
    const res = await resolve(pane("Fix Login"), 3);
    expect(res.thread).toBeNull();
    expect(res.note).toBe("ambiguous: 3 omp panes share this folder and no unique title match");
  });

  test("no title match: single omp pane falls back to the newest file (title may be null)", async () => {
    const resolve = makeOmpResolver(fakeIo([oldSession("Alpha Work"), newSession(null)]));
    const res = await resolve(pane("Gamma Work"), 1);
    expect(res.thread?.id).toBe(NEW_ID);
    expect(res.thread?.title).toBeNull();
    expect(res.thread?.confidence).toBe("newest-in-folder");
  });

  test("short pane titles never match, even when a file title contains them", async () => {
    const resolve = makeOmpResolver(fakeIo([oldSession("Fix Login"), newSession("Refactor Auth")]));
    const res = await resolve(pane("π > ⠿ Fix"), 2);
    expect(res.thread).toBeNull();
    expect(res.note).toBe("ambiguous: 2 omp panes share this folder and no unique title match");
  });

  test("short file titles never match a longer pane title containing them", async () => {
    const resolve = makeOmpResolver(fakeIo([oldSession("Fix"), newSession("Refactor Auth")]));
    const res = await resolve(pane("Fix Login Bug"), 2);
    expect(res.thread).toBeNull();
  });

  test("files without a uuid in the name are skipped", async () => {
    const notes = { name: "2026-12-03T10-00-00-000Z_notes.jsonl", mtimeMs: NEW_MTIME + 1000, title: "Fix Login" };
    const resolve = makeOmpResolver(fakeIo([oldSession("Fix Login"), notes]));
    const res = await resolve(pane("Fix Login"), 2);
    expect(res.thread?.id).toBe(OLD_ID);
    expect(res.thread?.confidence).toBe("title-match");
  });

  test("a folder with only uuid-less files counts as no session files", async () => {
    const resolve = makeOmpResolver(fakeIo([{ name: "notes.jsonl", mtimeMs: OLD_MTIME, title: "Fix Login" }]));
    const res = await resolve(pane("Fix Login"), 1);
    expect(res).toEqual({ thread: null, note: "no session files for this folder" });
  });

  test("no session files for this folder", async () => {
    const resolve = makeOmpResolver(fakeIo([]));
    const res = await resolve(pane("Fix Login"), 1);
    expect(res).toEqual({ thread: null, note: "no session files for this folder" });
  });

  test("sessions from another folder do not match", async () => {
    const resolve = makeOmpResolver(fakeIo([
      { cwd: OTHER_CWD, name: fileName(OLD_ID), mtimeMs: OLD_MTIME, title: "Fix Login" },
      newSession("Refactor Auth"),
    ]));
    const res = await resolve(pane("Fix Login"), 2);
    expect(res.thread).toBeNull();
  });

  test("cwd null -> no folder", async () => {
    const resolve = makeOmpResolver(fakeIo([oldSession("Fix Login")]));
    const res = await resolve(pane("Fix Login", null), 1);
    expect(res).toEqual({ thread: null, note: "no folder" });
  });
});
