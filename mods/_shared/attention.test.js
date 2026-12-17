import { test, expect } from "bun:test";
import { assignSpaceColors, classifyAgents, formatAge, SPACE_PALETTE, spaceFill } from "./attention.js";

const now = 1_000_000_000;

test("agents split into needs, done, working and quiet with age and stale flags", () => {
  const list = [
    { address: "a", status: "idle", since: now - 1000, seq: 1 },
    { address: "b", status: "blocked", since: now - 5000, seq: 2 },
    { address: "c", status: "done", since: now - 2000, seq: 3 },
    { address: "d", status: "working", since: now - 30 * 60000, seq: 4 },
    { address: "e", status: "working", since: now - 60000, seq: 5 },
  ];
  const g = classifyAgents(list, now);
  expect(g.needs.map((a) => a.address)).toEqual(["b"]);
  expect(g.done.map((a) => a.address)).toEqual(["c"]);
  expect(g.working.map((a) => a.address)).toEqual(["e", "d"]);
  expect(g.quiet.map((a) => a.address)).toEqual(["a"]);
  expect(g.working.find((a) => a.address === "d").stale).toBe(true);
  expect(g.working.find((a) => a.address === "e").stale).toBe(false);
  expect(g.done[0].ageMs).toBe(2000);
});

test("missing since gives null age and never stale", () => {
  const g = classifyAgents([{ address: "x", status: "working" }], now);
  expect(g.working[0].ageMs).toBeNull();
  expect(g.working[0].stale).toBe(false);
});

test("ages read in minutes, hours and days", () => {
  expect(formatAge(20_000)).toBe("<1m");
  expect(formatAge(12 * 60000)).toBe("12m");
  expect(formatAge(3 * 3600000)).toBe("3h");
  expect(formatAge(2 * 86400000)).toBe("2d");
  expect(formatAge(null)).toBe("");
});

test("space colors keep stored entries, prune gone ones and reuse the least-used token", () => {
  const stored = { a: "ansi6", gone: "ansi3" };
  const { colors, changed } = assignSpaceColors([{ id: "a" }, { id: "b" }, { id: "c" }], stored);
  expect(changed).toBe(true);
  expect(colors.a).toBe("ansi6");
  expect("gone" in colors).toBe(false);
  expect(colors.b).toBe(SPACE_PALETTE[1]);
  expect(colors.c).toBe(SPACE_PALETTE[2]);
  expect("gone" in stored).toBe(true);
  expect(assignSpaceColors([{ id: "a" }, { id: "b" }, { id: "c" }], colors).changed).toBe(false);
});

test("space fill resolves palette tokens and accepts hex", () => {
  expect(spaceFill({ ansi6: "#123456" }, "ansi6")).toBe("#123456");
  expect(spaceFill({}, "#abcdef")).toBe("#abcdef");
  expect(spaceFill({ ansi6: "#123456" }, undefined)).toBe("#123456");
});
