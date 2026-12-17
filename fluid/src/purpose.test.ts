import { afterEach, beforeEach, describe, expect, test } from "bun:test";
import { mkdir, mkdtemp, readdir, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join, sep } from "node:path";
import {
  emptyStore,
  normalizePurpose,
  parseStore,
  purposeOf,
  purposePath,
  PURPOSE_MAX,
  readPurposeStore,
  serializeStore,
  setPurpose,
  setPurposes,
  updatePurpose,
  writePurposeStore,
  type PurposeStore,
} from "./purpose";

const NOW = new Date("2026-12-14T10:00:00.000Z");
const DAY = 24 * 60 * 60 * 1000;
const daysAgo = (days: number): string => new Date(NOW.getTime() - days * DAY).toISOString();
const storeWith = (terminals: Record<string, { text: string; at: string }>): PurposeStore => ({ version: 1, terminals });

describe("normalizePurpose", () => {
  test("newlines become one space and the result is trimmed", () => {
    expect(normalizePurpose("  fix\nlogin \r\n bug  ")).toBe("fix login bug");
  });

  test("cuts to 120 characters", () => {
    expect(normalizePurpose("x".repeat(300))).toHaveLength(PURPOSE_MAX);
  });

  test("cuts by code point, so an emoji is not split", () => {
    expect(normalizePurpose("😀".repeat(130))).toBe("😀".repeat(PURPOSE_MAX));
  });

  test("never keeps the space a cut lands on", () => {
    expect(normalizePurpose(`${"a".repeat(PURPOSE_MAX - 1)} b`)).toBe("a".repeat(PURPOSE_MAX - 1));
  });

  test("an empty or blank text is empty", () => {
    expect(normalizePurpose(" \n\t ")).toBe("");
  });
});

describe("setPurpose", () => {
  test("stores the normalized text with the write time", () => {
    expect(setPurpose(emptyStore(), "t2", "  fix\nlogin  ", NOW).terminals).toEqual({
      t2: { text: "fix login", at: NOW.toISOString() },
    });
  });

  test("empty text deletes the terminal", () => {
    const store = setPurpose(storeWith({ t2: { text: "fix login", at: daysAgo(1) } }), "t2", " \n ", NOW);
    expect(store.terminals).toEqual({});
  });

  test("drops entries older than 60 days and keeps the rest", () => {
    const store = setPurpose(
      storeWith({
        old: { text: "gone", at: daysAgo(61) },
        edge: { text: "kept", at: daysAgo(59) },
        undated: { text: "kept", at: "not a date" },
      }),
      "t2",
      "new",
      NOW,
    );
    expect(Object.keys(store.terminals)).toEqual(["edge", "undated", "t2"]);
  });

  test("does not mutate the store it is given", () => {
    const before = storeWith({ t1: { text: "a", at: daysAgo(1) } });
    setPurpose(before, "t1", "", NOW);
    expect(Object.keys(before.terminals)).toEqual(["t1"]);
  });
});

describe("purposeOf", () => {
  test("reads the stored text and nothing else", () => {
    const store = storeWith({ t2: { text: "fix login", at: daysAgo(1) } });
    expect(purposeOf(store, "t2")).toBe("fix login");
    expect(purposeOf(store, "t9")).toBeNull();
    expect(purposeOf(emptyStore(), "constructor")).toBeNull();
  });
});

describe("parseStore", () => {
  test("a missing, unparseable or wrongly shaped document is an empty store", () => {
    expect(parseStore("")).toEqual(emptyStore());
    expect(parseStore("{oops")).toEqual(emptyStore());
    expect(parseStore("[]")).toEqual(emptyStore());
    expect(parseStore('{"version":1}')).toEqual(emptyStore());
    expect(parseStore('{"version":1,"terminals":[]}')).toEqual(emptyStore());
  });

  test("keeps well-formed entries, normalized, and drops the rest", () => {
    const text = JSON.stringify({
      version: 7,
      terminals: {
        t1: { text: "  fix\nlogin ", at: "2026-12-14T09:00:00.000Z" },
        t2: { text: "", at: "2026-12-14T09:00:00.000Z" },
        t3: { text: "no time" },
        t4: "not an entry",
      },
    });
    expect(parseStore(text)).toEqual({
      version: 1,
      terminals: { t1: { text: "fix login", at: "2026-12-14T09:00:00.000Z" } },
    });
  });

  test("serializeStore round-trips", () => {
    const store = storeWith({ t2: { text: "fix login", at: NOW.toISOString() } });
    expect(parseStore(serializeStore(store))).toEqual(store);
  });
});

test("purposePath is .herdr-fluid/purpose.json inside the home", () => {
  expect(purposePath(join("C:", "Users", "u")).split(sep).slice(-2)).toEqual([".herdr-fluid", "purpose.json"]);
});

describe("the store file", () => {
  let dir: string;

  beforeEach(async () => {
    dir = await mkdtemp(join(tmpdir(), "herdr-fluid-purpose-"));
  });

  afterEach(async () => {
    await rm(dir, { recursive: true, force: true });
  });

  test("a missing file reads as an empty store", async () => {
    expect(await readPurposeStore(purposePath(join(dir, "absent")))).toEqual(emptyStore());
  });

  test("writing creates the folder and leaves no temp file behind", async () => {
    const file = purposePath(dir);
    const store = storeWith({ t2: { text: "fix login", at: NOW.toISOString() } });
    await writePurposeStore(file, store);
    expect(await readPurposeStore(file)).toEqual(store);
    expect(await readdir(join(dir, ".herdr-fluid"))).toEqual(["purpose.json"]);
  });

  test("updatePurpose sets one entry and returns the store as written", async () => {
    const file = purposePath(dir);
    expect(purposeOf(await updatePurpose(file, "t2", "fix login", NOW), "t2")).toBe("fix login");
    expect(purposeOf(await readPurposeStore(file), "t2")).toBe("fix login");
  });

  test("setPurposes writes several entries at once, and empty text clears one", async () => {
    const file = purposePath(dir);
    await updatePurpose(file, "t1", "first", NOW);
    const store = await setPurposes(file, [{ terminal: "t2", text: "second" }, { terminal: "t1", text: "" }], NOW);
    expect(Object.keys(store.terminals)).toEqual(["t2"]);
    expect(await readPurposeStore(file)).toEqual(store);
  });

  test("a corrupt file is replaced, not trusted", async () => {
    const file = purposePath(dir);
    await mkdir(join(dir, ".herdr-fluid"), { recursive: true });
    await writeFile(file, "{oops");
    expect(await readPurposeStore(file)).toEqual(emptyStore());
    expect(purposeOf(await updatePurpose(file, "t2", "fix login", NOW), "t2")).toBe("fix login");
  });
});
