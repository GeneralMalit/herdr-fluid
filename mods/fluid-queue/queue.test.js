import { expect, test } from "bun:test";
import { pending, snoozeLabel } from "./queue.js";

const NOW = 1_000_000;
const agent = (address, status, seq) => ({ address, status, seq });
const addresses = (list) => list.map((a) => a.address);

const agents = [
  agent("a", "done", 1),
  agent("b", "blocked", 5),
  agent("c", "working", 2),
  agent("d", "blocked", 3),
];

test("pending lists blocked agents first, oldest change first, then finished ones", () => {
  expect(addresses(pending(agents, {}, NOW))).toEqual(["d", "b", "a"]);
});

test("done off leaves out finished agents", () => {
  expect(addresses(pending(agents, {}, NOW, { done: false }))).toEqual(["d", "b"]);
});

test("done off still hides snoozed blocked agents", () => {
  expect(addresses(pending(agents, { d: NOW + 60000 }, NOW, { done: false }))).toEqual(["b"]);
});

test("the snooze label is in minutes, or in hours on the hour", () => {
  expect(snoozeLabel(10)).toBe("snooze 10m");
  expect(snoozeLabel(30)).toBe("snooze 30m");
  expect(snoozeLabel(60)).toBe("snooze 1h");
  expect(snoozeLabel(120)).toBe("snooze 2h");
});
