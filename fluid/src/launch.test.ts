import { expect, test } from "bun:test";
import { launchAgent, type LaunchIO } from "./launch";
import { makeOmpResolver, slugForCwd } from "./save/omp";
import { parseGet } from "./save/parse";
import type { TerminalInfo } from "./save/types";

const ID = "0a1b2c3d-0000-4000-8000-00000000abcd";

function fakeIO(result: Record<string, unknown> = { terminal: "t9", tab: "tb1" }) {
  const calls: { command: string; args: Record<string, unknown> }[] = [];
  const labels: [string, string][] = [];
  const purposes: [string, string][] = [];
  const io: LaunchIO = {
    run: async (command, args) => { calls.push({ command, args }); return result; },
    label: async (terminal, keyValue) => { labels.push([terminal, keyValue]); },
    recordPurpose: async (terminal, text) => { purposes.push([terminal, text]); },
    newId: () => ID,
  };
  return { io, calls, labels, purposes };
}

test("omp is started under a known session id that is recorded on the terminal", async () => {
  const { io, calls, labels } = fakeIO();
  const out = await launchAgent({ argv: ["omp"], folder: "C:\\work\\a", name: "login" }, io);
  expect(calls[0]).toEqual({ command: "tab.new", args: { argv: ["omp", "--session-id", ID], folder: "C:\\work\\a", name: "login" } });
  expect(labels).toEqual([["t9", `fluid.thread=omp:${ID}`]]);
  expect(out).toEqual({ terminal: "t9", tab: "tb1", sessionId: ID });
});

test("other agents are started as given, with no id and no label", async () => {
  const { io, calls, labels } = fakeIO();
  const out = await launchAgent({ argv: ["codex", "--no-daemon"], folder: null }, io);
  expect(calls[0]?.args).toEqual({ argv: ["codex", "--no-daemon"] });
  expect(labels).toEqual([]);
  expect(out.sessionId).toBeNull();
});

test("an omp command that already names a session id is left alone", async () => {
  const { io, calls } = fakeIO();
  await launchAgent({ argv: ["C:\\bin\\omp.exe", "--session-id", "x"], folder: null }, io);
  expect(calls[0]?.args.argv).toEqual(["C:\\bin\\omp.exe", "--session-id", "x"]);
});

test("the purpose is recorded for the new terminal, after tab.new", async () => {
  const { io, calls, purposes } = fakeIO();
  await launchAgent({ argv: ["omp"], folder: "C:\\work\\a", purpose: "fix login bug" }, io);
  expect(calls.length).toBe(1);
  expect(purposes).toEqual([["t9", "fix login bug"]]);
});

test("newSpace starts a new space with the task name, labels omp and records the purpose", async () => {
  const { io, calls, labels, purposes } = fakeIO({ terminal: "t9", tab: "tb1" });
  const out = await launchAgent(
    { argv: ["omp"], folder: "C:\\work\\a", name: "fix login", purpose: "fix login", newSpace: true },
    io,
  );
  expect(calls).toEqual([{ command: "space.new", args: { argv: ["omp", "--session-id", ID], folder: "C:\\work\\a", name: "fix login" } }]);
  expect(labels).toEqual([["t9", `fluid.thread=omp:${ID}`]]);
  expect(purposes).toEqual([["t9", "fix login"]]);
  expect(out).toEqual({ terminal: "t9", tab: "tb1", sessionId: ID });
});

test("no purpose is recorded when none was asked for", async () => {
  const { io, purposes } = fakeIO();
  await launchAgent({ argv: ["omp"], folder: null }, io);
  expect(purposes).toEqual([]);
});

test("a tab.new result without a terminal is an error and nothing is labelled", async () => {
  const { io, labels } = fakeIO({ tab: "tb1" });
  await expect(launchAgent({ argv: ["omp"], folder: null }, io)).rejects.toThrow(/terminal/);
  expect(labels).toEqual([]);
});

test("a follow-up failure is reported as a warning after the terminal has started", async () => {
  const { io } = fakeIO();
  io.label = async () => { throw new Error("hc label failed"); };
  const out = await launchAgent({ argv: ["omp"], folder: null, purpose: "fix login" }, io);
  expect(out.terminal).toBe("t9");
  expect(out.warnings?.[0]).toContain("thread id");
});

test("the saver names a launcher-started thread exactly, even before its file exists", async () => {
  const terminal: TerminalInfo = { address: "t9", agent: "omp", cwd: "C:\\work\\a", title: "unrelated", shellPid: 1, paneName: null, labels: { "fluid.thread": `omp:${ID}` } };
  const noFiles = makeOmpResolver({ sessionFiles: async () => [], sessionTitle: async () => null, ompSessionsRoot: "C:\\s" });
  expect((await noFiles(terminal, 3)).thread).toMatchObject({ id: ID, confidence: "exact", resume: ["omp", "--resume", ID], file: null });

  const file = `C:\\s\\${slugForCwd("C:\\work\\a")}\\2026-12-14T00-00-00-000Z_${ID}.jsonl`;
  const withFile = makeOmpResolver({ sessionFiles: async () => [{ file, mtimeMs: 1 }], sessionTitle: async () => "A title", ompSessionsRoot: "C:\\s" });
  expect((await withFile(terminal, 3)).thread).toMatchObject({ id: ID, confidence: "exact", file, title: "A title" });
});

test("parseGet keeps string labels only", () => {
  const got = parseGet(JSON.stringify({ title: "t", foreground: { pid: 5 }, labels: { a: "x", b: 1, c: null } }));
  expect(got).toEqual({ title: "t", shellPid: 5, labels: { a: "x" } });
});
