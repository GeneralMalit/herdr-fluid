import { describe, expect, test } from "bun:test";
import { COOLDOWN_MS, decidePromotions } from "./follow.js";

const NOW = 1_000_000;

function agent(address, status = "working", tab = "t1") {
  return { address, tab, status };
}

function decide(over = {}) {
  return decidePromotions({
    agents: [],
    prevStatus: {},
    followed: ["t1"],
    lastMaster: {},
    focusedBlockedTabs: [],
    now: NOW,
    ...over,
  });
}

describe("decidePromotions", () => {
  test("promotes an agent that turned blocked", () => {
    const r = decide({ agents: [agent("a", "blocked")], prevStatus: { a: "working" } });
    expect(r.promotions).toEqual([{ tab: "t1", address: "a" }]);
  });

  test("records a first sighting instead of promoting it", () => {
    const r = decide({ agents: [agent("a", "blocked")] });
    expect(r.promotions).toEqual([]);
    expect(r.prevStatus).toEqual({ a: "blocked" });
  });

  test("does not promote an agent that was already blocked", () => {
    expect(decide({ agents: [agent("a", "blocked")], prevStatus: { a: "blocked" } }).promotions).toEqual([]);
  });

  test("a promotion held back by the cooldown happens once the cooldown ends", () => {
    const agents = [agent("a", "blocked")];
    const held = decide({ agents, prevStatus: { a: "working" }, lastMaster: { t1: { address: "b", at: NOW - 1000 } } });
    expect(held.promotions).toEqual([]);
    const later = decide({ agents, prevStatus: held.prevStatus, lastMaster: { t1: { address: "b", at: NOW - 1000 } }, now: NOW + COOLDOWN_MS });
    expect(later.promotions).toEqual([{ tab: "t1", address: "a" }]);
  });

  test("the second of two agents blocking together gets its turn after the first", () => {
    const agents = [agent("a", "blocked"), agent("b", "blocked")];
    const first = decide({ agents, prevStatus: { a: "working", b: "working" } });
    expect(first.promotions).toEqual([{ tab: "t1", address: "a" }]);
    const second = decide({ agents, prevStatus: first.prevStatus, lastMaster: { t1: { address: "a", at: NOW } }, now: NOW + COOLDOWN_MS });
    expect(second.promotions).toEqual([{ tab: "t1", address: "b" }]);
  });

  test("ignores tabs that are not followed", () => {
    expect(decide({ agents: [agent("a", "blocked", "t2")], prevStatus: { a: "working" } }).promotions).toEqual([]);
  });

  test("skips the agent that is already master", () => {
    const r = decide({
      agents: [agent("a", "blocked")],
      prevStatus: { a: "working" },
      lastMaster: { t1: { address: "a", at: NOW } },
    });
    expect(r.promotions).toEqual([]);
  });

  test("holds a tab for the cooldown, then allows it", () => {
    const lastMaster = { t1: { address: "b", at: NOW - COOLDOWN_MS + 1 } };
    expect(decide({ agents: [agent("a", "blocked")], prevStatus: { a: "working" }, lastMaster }).promotions).toEqual(
      [],
    );
    lastMaster.t1.at = NOW - COOLDOWN_MS;
    expect(decide({ agents: [agent("a", "blocked")], prevStatus: { a: "working" }, lastMaster }).promotions).toHaveLength(
      1,
    );
  });

  test("skips a tab whose focused pane is blocked", () => {
    const r = decide({
      agents: [agent("a", "blocked")],
      prevStatus: { a: "working" },
      focusedBlockedTabs: ["t1"],
    });
    expect(r.promotions).toEqual([]);
  });

  test("promotes at most one agent per tab per tick", () => {
    const r = decide({
      agents: [agent("a", "blocked"), agent("b", "blocked")],
      prevStatus: { a: "working", b: "working" },
    });
    expect(r.promotions).toEqual([{ tab: "t1", address: "a" }]);
  });

  test("promotes one agent in each followed tab", () => {
    const r = decide({
      agents: [agent("a", "blocked", "t1"), agent("b", "blocked", "t2")],
      prevStatus: { a: "working", b: "working" },
      followed: ["t1", "t2"],
    });
    expect(r.promotions).toEqual([
      { tab: "t1", address: "a" },
      { tab: "t2", address: "b" },
    ]);
  });

  test("records every agent and drops the ones that left", () => {
    const r = decide({
      agents: [agent("a", "idle"), agent("b", "blocked", "t2")],
      prevStatus: { a: "working", gone: "blocked" },
    });
    expect(r.prevStatus).toEqual({ a: "idle", b: "blocked" });
  });
});
