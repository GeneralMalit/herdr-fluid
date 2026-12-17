import { describe, expect, test } from "bun:test";
import { pending, nextTarget, snooze, summary, nameOf } from "../../mods/fluid-queue/queue.js";

const NOW = 1_000_000;
const MINUTE = 60_000;

type Status = "blocked" | "done" | "working" | "idle";

function agent(address: string, status: Status, seq: number) {
  return {
    address,
    pane: `p-${address}`,
    space: "w1",
    space_name: "main",
    tab: "t1",
    tab_index: 0,
    tab_name: "dev",
    status,
    app: null,
    program: { name: "claude", key: "claude" },
    title: `task ${address}`,
    pane_name: null,
    seq,
    pinned: false,
    focused: false,
  };
}

describe("pending", () => {
  test("keeps only blocked and done agents", () => {
    const agents = [
      agent("w", "working", 1),
      agent("i", "idle", 2),
      agent("b", "blocked", 3),
      agent("d", "done", 4),
    ];
    expect(pending(agents, {}, NOW).map((a) => a.address)).toEqual(["b", "d"]);
  });

  test("returns an empty array when nothing is pending", () => {
    expect(pending([], {}, NOW)).toEqual([]);
    expect(pending([agent("w", "working", 1)], {}, NOW)).toEqual([]);
  });

  test("lists blocked before done, oldest seq first within each status", () => {
    const agents = [
      agent("d-new", "done", 8),
      agent("b-new", "blocked", 9),
      agent("d-old", "done", 2),
      agent("b-old", "blocked", 3),
    ];
    expect(pending(agents, {}, NOW).map((a) => a.address)).toEqual([
      "b-old",
      "b-new",
      "d-old",
      "d-new",
    ]);
  });

  test("excludes snoozes still running; a snooze ending exactly now is over", () => {
    const agents = [
      agent("a", "blocked", 1),
      agent("b", "blocked", 2),
      agent("c", "done", 3),
      agent("d", "done", 4),
    ];
    const snoozed = { a: NOW + 1, b: NOW, c: NOW + MINUTE };
    expect(pending(agents, snoozed, NOW).map((x) => x.address)).toEqual(["b", "d"]);
  });

  test("does not mutate the agents or the snooze map", () => {
    const agents = [agent("d", "done", 5), agent("b", "blocked", 6)];
    const snoozed = { x: NOW + 1, y: NOW - 1 };
    const snapshot = structuredClone({ agents, snoozed });
    const result = pending(agents, snoozed, NOW);
    expect(result).not.toBe(agents);
    expect(result.map((a) => a.address)).toEqual(["b", "d"]);
    expect({ agents, snoozed }).toEqual(snapshot);
  });
});

describe("nextTarget", () => {
  test("returns the first entry that is not the focused terminal", () => {
    const queue = [agent("a", "blocked", 1), agent("b", "blocked", 2), agent("c", "done", 3)];
    expect(nextTarget(queue, "a")?.address).toBe("b");
    expect(nextTarget(queue, "b")?.address).toBe("a");
  });

  test("returns the head when the focused terminal is not queued", () => {
    const queue = [agent("b", "blocked", 2), agent("c", "done", 3)];
    expect(nextTarget(queue, "x")?.address).toBe("b");
  });

  test("returns null for an empty queue", () => {
    expect(nextTarget([], "a")).toBeNull();
  });

  test("returns null when the focused terminal is the only entry", () => {
    expect(nextTarget([agent("a", "blocked", 1)], "a")).toBeNull();
  });
});

describe("snooze", () => {
  test("snoozes the address until now plus the minutes", () => {
    expect(snooze({}, "a", 5, NOW)).toEqual({ a: NOW + 5 * MINUTE });
  });

  test("keeps unexpired entries and drops expired ones", () => {
    const snoozed = { live: NOW + 1, endsNow: NOW, expired: NOW - 1 };
    expect(snooze(snoozed, "a", 1, NOW)).toEqual({ live: NOW + 1, a: NOW + MINUTE });
  });

  test("replaces an existing snooze of the same address", () => {
    expect(snooze({ a: NOW + 60 * MINUTE }, "a", 2, NOW)).toEqual({ a: NOW + 2 * MINUTE });
  });

  test("returns a new object and leaves the input unchanged", () => {
    const snoozed = { live: NOW + 1, expired: NOW - 1 };
    const snapshot = structuredClone(snoozed);
    const next = snooze(snoozed, "a", 1, NOW);
    expect(next).not.toBe(snoozed);
    expect(snoozed).toEqual(snapshot);
  });
});

describe("summary", () => {
  test("is empty for an empty queue", () => {
    expect(summary([])).toEqual({ blocked: 0, done: 0, text: "" });
  });

  test("counts blocked only", () => {
    const queue = [agent("a", "blocked", 1), agent("b", "blocked", 2)];
    expect(summary(queue)).toEqual({ blocked: 2, done: 0, text: "2 need you" });
  });

  test("counts done only", () => {
    expect(summary([agent("c", "done", 1)])).toEqual({ blocked: 0, done: 1, text: "1 done" });
  });

  test("joins blocked and done with a middle dot", () => {
    const queue = [agent("a", "blocked", 1), agent("b", "blocked", 2), agent("c", "done", 3)];
    expect(summary(queue)).toEqual({ blocked: 2, done: 1, text: "2 need you \u00b7 1 done" });
  });

  test("ignores agents that are neither blocked nor done", () => {
    expect(summary([agent("w", "working", 1)])).toEqual({ blocked: 0, done: 0, text: "" });
  });
});

describe("nameOf", () => {
  const base = agent("t4f", "blocked", 1);

  test("prefers the pane name", () => {
    expect(nameOf({ ...base, pane_name: "api", title: "Fix login" })).toBe("api");
  });

  test("prefers the pane name, then the thread title, then the title", () => {
    expect(nameOf({ ...base, pane_name: "api", title: "⌛ Fix login" }, "login flow", "Fix login")).toBe("api");
    expect(nameOf({ ...base, pane_name: null, title: "⌛ Fix login" }, "login flow", "Fix login")).toBe("Fix login");
    expect(nameOf({ ...base, pane_name: null, title: "⌛ Fix login" }, null, "Fix login")).toBe("Fix login");
  });

  test("falls back to the title when there is no pane name", () => {
    expect(nameOf({ ...base, pane_name: null, title: "Fix login" })).toBe("Fix login");
    expect(nameOf({ ...base, pane_name: "", title: "Fix login" })).toBe("Fix login");
  });

  test("falls back to the program name when the title is empty", () => {
    expect(nameOf({ ...base, pane_name: null, title: "" })).toBe("claude");
  });

  test("falls back to the address when no program is known", () => {
    expect(nameOf({ ...base, pane_name: null, title: "", program: null })).toBe("t4f");
  });
});
