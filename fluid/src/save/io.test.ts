import { afterEach, describe, expect, test } from "bun:test";
import { mkdtemp, mkdir, rm, writeFile } from "node:fs/promises";
import net from "node:net";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { createRealIO, docGetFrom, pipePath } from "./io";
import { mergeTerminals, parseAppNames, parseDocGet, parseGet, parseLs, parseProcesses, parseTitle, parseVersion } from "./parse";

const dirs: string[] = [];
afterEach(async () => { await Promise.all(dirs.splice(0).map((d) => rm(d, { recursive: true, force: true }))); });

describe("parseProcesses", () => {
  test("maps an array", () => {
    expect(parseProcesses('[{"ProcessId":10,"ParentProcessId":1,"Name":"a.exe"},{"ProcessId":11,"ParentProcessId":10,"Name":"b.exe"}]'))
      .toEqual([{ pid: 10, ppid: 1, name: "a.exe" }, { pid: 11, ppid: 10, name: "b.exe" }]);
  });
  test("maps a single bare object", () => {
    expect(parseProcesses('{"ProcessId":10,"ParentProcessId":1,"Name":"a.exe"}')).toEqual([{ pid: 10, ppid: 1, name: "a.exe" }]);
  });
});

describe("parseTitle", () => {
  test("finds the title even with a cut last line", () => {
    expect(parseTitle('{"type":"session"}\n{"type":"title","title":"proj-a chat"}\n{"type":"message","text":"cut')).toBe("proj-a chat");
  });
  test("returns null with no title record", () => {
    expect(parseTitle('{"type":"session"}\n{"type":"message"}\n')).toBeNull();
  });
});

test("parseVersion extracts the version or null", () => {
  expect(parseVersion("hc 0.1.22\n")).toBe("0.1.22");
  expect(parseVersion("something else")).toBeNull();
});

test("mergeTerminals joins hc ls, hc get and herdr-app ls; absent pane name is null", () => {
  const ls = parseLs('{"terminals":[' +
    '{"address":"t1","agent":"omp","cwd":"C:\\\\work\\\\proj-a","state":"live"},' +
    '{"address":"t2","agent":null,"cwd":null,"state":"live"},' +
    '{"address":"t3","agent":"omp","cwd":null,"state":"dead"}]}');
  const gets = [
    parseGet('{"title":"omp","foreground":{"pid":42},"labels":{"fluid.thread":"omp:abc"}}'),
    parseGet('{"title":null,"foreground":null}'),
  ];
  const names = parseAppNames('{"spaces":[{"tabs":[{"terminals":[{"terminal":"t1","name":"main pane"}]}]}]}');
  const merged = mergeTerminals(ls.map((r, i) => ({ ls: r, get: gets[i] as never })), names);
  expect(merged).toEqual([
    { address: "t1", agent: "omp", cwd: "C:\\work\\proj-a", title: "omp", shellPid: 42, labels: { "fluid.thread": "omp:abc" }, paneName: "main pane" },
    { address: "t2", agent: null, cwd: null, title: null, shellPid: null, labels: {}, paneName: null },
  ]);
});

test("parseDocGet returns spaces and throws on a JSON-RPC error", () => {
  const ok = '{"jsonrpc":"2.0","id":1,"result":{"value":{"spaces":[{"id":"s1","name":"proj-a","folder":null,"tabs":[]}]},"version":3}}';
  expect(parseDocGet(ok)).toEqual({ spaces: [{ id: "s1", name: "proj-a", folder: null, tabs: [] }] });
  expect(() => parseDocGet('{"jsonrpc":"2.0","id":1,"error":{"code":-1,"message":"nope"}}')).toThrow(/doc\.get failed/);
});

test("sessionFiles keeps only .jsonl files, [] for a missing dir; sessionTitle reads the title", async () => {
  const dir = await mkdtemp(join(tmpdir(), "herdr-fluid-io-"));
  dirs.push(dir);
  await writeFile(join(dir, "a.jsonl"), '{"type":"title","title":"proj-a chat"}\n{"type":"message","te');
  await writeFile(join(dir, "c.jsonl"), '{"type":"session"}\n');
  await writeFile(join(dir, "b.txt"), "x");
  await mkdir(join(dir, "nested.jsonl"));
  const io = createRealIO({ LOCALAPPDATA: "C:\\synthetic-appdata" });
  const files = await io.sessionFiles(dir);
  expect(files.map((f) => f.file).sort()).toEqual([join(dir, "a.jsonl"), join(dir, "c.jsonl")]);
  expect(files.every((f) => typeof f.mtimeMs === "number")).toBe(true);
  expect(await io.sessionFiles(join(dir, "missing"))).toEqual([]);
  expect(await io.sessionTitle(join(dir, "a.jsonl"))).toBe("proj-a chat");
  expect(await io.sessionTitle(join(dir, "c.jsonl"))).toBeNull();
  expect(io.session).toBe("default");
  expect(io.ompSessionsRoot.endsWith(join(".omp", "agent", "sessions"))).toBe(true);
});

test("pipePath honours HC_TERMINAL_SOCKET and builds the default pipe", () => {
  expect(pipePath({ HC_TERMINAL_SOCKET: "X:\\synthetic.sock" }, "default")).toBe("X:\\synthetic.sock");
  expect(pipePath({ USERNAME: "synthetic-user" }, "work")).toBe("\\\\.\\pipe\\herdr-core-synthetic-user-work.sock");
  // A scratch session must never read the core of the pane it is run from.
  expect(pipePath({ HC_SESSION: "scratch", HC_TERMINAL_SOCKET: "X:\\live.sock", USERNAME: "u" }, "scratch")).toBe("\\\\.\\pipe\\herdr-core-u-scratch.sock");
});

test("createRealIO throws without LOCALAPPDATA", () => {
  expect(() => createRealIO({})).toThrow(/LOCALAPPDATA/);
});

async function fakePipe(name: string, reply: string): Promise<() => Promise<void>> {
  const pipe = `\\\\.\\pipe\\herdr-fluid-${name}-${process.pid}`;
  const server = net.createServer((s) => { s.once("data", () => s.end(reply)); });
  await new Promise<void>((res, rej) => { server.once("error", rej); server.listen(pipe, res); });
  return async () => { await new Promise<void>((res) => server.close(() => res())); };
}

test("docGetFrom reads the reply line from a fake pipe server", async () => {
  const reply = '{"jsonrpc":"2.0","id":1,"result":{"value":{"spaces":[{"id":"s1","name":"proj-a","folder":null,"tabs":[]}]},"version":1}}\n';
  const close = await fakePipe("ok", reply);
  try {
    const pipe = `\\\\.\\pipe\\herdr-fluid-ok-${process.pid}`;
    expect(await docGetFrom(pipe)).toEqual({ spaces: [{ id: "s1", name: "proj-a", folder: null, tabs: [] }] });
  } finally { await close(); }
});

test("docGetFrom rejects on a JSON-RPC error reply", async () => {
  const close = await fakePipe("err", '{"jsonrpc":"2.0","id":1,"error":{"code":-1,"message":"nope"}}\n');
  try {
    const pipe = `\\\\.\\pipe\\herdr-fluid-err-${process.pid}`;
    await expect(docGetFrom(pipe)).rejects.toThrow(/doc\.get failed/);
  } finally { await close(); }
});
