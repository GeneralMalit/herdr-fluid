import { test, expect, mock } from "bun:test";
import { herdrFake } from "./herdr-fake.js";

mock.module("herdr", () => herdrFake);
const N = await import("./notes.js");

test("titles are explicit: trimmed one-line text, blank becomes Untitled", () => {
  expect(N.cleanTitle("  Plan \n next  ")).toBe("Plan   next");
  expect(N.cleanTitle("   ")).toBe("Untitled");
  expect(N.cleanTitle("")).toBe("Untitled");
  expect(N.cleanTitle(null)).toBe("Untitled");
});

test("the preview is the first non-empty body line without its heading marker", () => {
  expect(N.previewOf("\n  # Plan\nbody")).toBe("Plan");
  expect(N.previewOf("intro\nsecond")).toBe("intro");
  expect(N.previewOf("  \n \n")).toBe("");
  expect(N.previewOf("x".repeat(200))).toHaveLength(120);
});

test("a broken index reads as empty; entries without a valid id or times are dropped", () => {
  expect(N.parseIndex("{not json").notes).toEqual({});
  const raw = JSON.stringify({
    notes: { ok: { title: "T", created: 1, updated: 2 }, "../bad": { title: "x", created: 1, updated: 2 }, half: { title: "x" } },
  });
  expect(Object.keys(N.parseIndex(raw).notes)).toEqual(["ok"]);
});

test("existing index titles and spaces are kept; a missing title defaults to Untitled", () => {
  const raw = JSON.stringify({
    notes: {
      old: { title: "Stored title", created: 1, updated: 2 },
      placed: { title: "Placed", created: 3, updated: 4, space: "s1" },
      blank: { title: "  ", created: 5, updated: 6 },
    },
  });
  expect(N.parseIndex(raw).notes).toEqual({
    old: { title: "Stored title", created: 1, updated: 2 },
    placed: { title: "Placed", created: 3, updated: 4, space: "s1" },
    blank: { title: "Untitled", created: 5, updated: 6 },
  });
});

test("re-saving a note keeps its creation time and space; a new note records its space", () => {
  const index = N.parseIndex(JSON.stringify({ notes: { a: { title: "Old", created: 1, updated: 2, space: "s1" } } }));
  expect(N.withEntry(index, "a", "New", 9).notes.a).toEqual({ title: "New", created: 1, updated: 9, space: "s1" });
  expect(N.withEntry(N.parseIndex(null), "b", "Fresh", 9, "s2").notes.b).toEqual({
    title: "Fresh",
    created: 9,
    updated: 9,
    space: "s2",
  });
});

test("withoutEntry deletes only the named note", () => {
  const index = N.parseIndex(
    JSON.stringify({
      notes: {
        a: { title: "A", created: 1, updated: 2 },
        b: { title: "B", created: 3, updated: 4, space: "s1" },
      },
    }),
  );
  const next = N.withoutEntry(index, "a");
  expect(Object.keys(next.notes)).toEqual(["b"]);
  expect(Object.keys(index.notes)).toEqual(["a", "b"]);
});

test("search needs every word and lists the newest match first, carrying its space", () => {
  const notes = [
    { id: "a", title: "Milk", body: "buy milk and eggs", updated: 1 },
    { id: "b", title: "Shopping", body: "eggs\nmilk, bread", updated: 5, space: "s1" },
    { id: "c", title: "Plans", body: "eggs only", updated: 9 },
  ];
  expect(N.searchNotes(notes, "eggs milk").map((n) => n.id)).toEqual(["b", "a"]);
  expect(N.searchNotes(notes, "milk").map((n) => n.snippet)).toEqual(["milk, bread", "buy milk and eggs"]);
  expect(N.searchNotes(notes, "milk")[0].space).toBe("s1");
});

test("a note id that is not a plain name never reaches the disk", async () => {
  await expect(N.saveNote("../escape", "x", null)).rejects.toThrow("Bad note id");
  await expect(N.renameNote("../escape", "x")).rejects.toThrow("Bad note id");
  await expect(N.deleteNote("../escape")).rejects.toThrow("Bad note id");
});

test("creating, renaming, saving and deleting notes through the index and body files", async () => {
  herdrFake.files = new Map();
  try {
    await N.createNote("a", "s1");
    await new Promise((resolve) => setTimeout(resolve, 3));
    await N.createNote("b", "s1");
    expect(N.DEFAULT_TITLE).toBe("Untitled");
    let listed = await N.listNotes();
    expect(listed.map((n) => [n.id, n.title, n.space])).toEqual([
      ["b", "Untitled", "s1"],
      ["a", "Untitled", "s1"],
    ]);

    expect(await N.renameNote("a", "  First page  ")).toBe("First page");
    expect(await N.renameNote("b", "")).toBe("Untitled");
    const index = await N.loadIndex();
    expect(index.notes.a.title).toBe("First page");
    expect(index.notes.a.space).toBe("s1");
    expect(index.notes.b.title).toBe("Untitled");
    expect(index.notes.b.space).toBe("s1");

    await N.saveNote("a", "# Body\nstill first\n", "");
    expect((await N.loadNote("a", "/legacy")).title).toBe("First page");
    expect((await N.loadIndex()).notes.a.title).toBe("First page");
    expect((await N.listNotes()).find((n) => n.id === "a").preview).toBe("Body");

    await N.deleteNote("a");
    expect((await N.loadIndex()).notes.a).toBeUndefined();
    expect(herdrFake.files.has("/home/me/.herdr-fluid/notes/a.md")).toBe(false);
    listed = await N.listNotes();
    expect(listed.map((n) => n.id)).toEqual(["b"]);
    expect((await N.loadIndex()).notes.b.space).toBe("s1");
  } finally {
    herdrFake.files = null;
  }
});

test("a deleted note is not brought back by a pending save, and a corrupt index is never overwritten", async () => {
  herdrFake.files = new Map();
  try {
    await N.createNote("a");
    await N.deleteNote("a");
    await expect(N.saveNote("a", "late edit", "")).rejects.toThrow("Note was deleted");
    expect(herdrFake.files.has("/home/me/.herdr-fluid/notes/a.md")).toBe(false);
    const index = "/home/me/.herdr-fluid/notes/index.json";
    herdrFake.files.set(index, "{not json");
    await expect(N.createNote("b")).rejects.toThrow("corrupt");
    expect(herdrFake.files.get(index)).toBe("{not json");
  } finally {
    herdrFake.files = null;
  }
});

test("releasing a pane drops only a claim that still names its note", () => {
  herdrFake.setShared("fluid.notes.open", undefined);
  N.claimPane("p1", "n1");
  N.claimPane("p2", "n2");
  N.releasePane("p1", "other");
  expect(N.openPanes()).toEqual({ p1: "n1", p2: "n2" });
  N.releasePane("p1", "n1");
  expect(N.openPanes()).toEqual({ p2: "n2" });
});
