import { readdir, stat } from "node:fs/promises";
import net from "node:net";
import { homedir } from "node:os";
import { join } from "node:path";
import { resolveAppExe } from "../app-exe";
import { purposePath, readPurposeStore } from "../purpose";
import { mergeTerminals, parseAppNames, parseDocGet, parseGet, parseLs, parseProcesses, parseTitle, parseVersion } from "./parse";
import type { DocSpace, SaverIO, SessionFile } from "./types";

const PS_PROCS = "Get-CimInstance Win32_Process | Select-Object ProcessId,ParentProcessId,Name | ConvertTo-Json -Compress";
const DOC_GET_LINE = '{"jsonrpc":"2.0","id":1,"method":"doc.get","params":{"name":"herdr-app"}}\n';

type Env = Record<string, string | undefined>;

/**
 * The core pipe. An explicit HC_SESSION wins: HC_TERMINAL_SOCKET is inherited from the pane the command runs in
 * and would point at that pane's core, not the session being targeted. Otherwise HC_TERMINAL_SOCKET, else the default pipe.
 */
export function pipePath(env: Env, session: string): string {
  const byName = `\\\\.\\pipe\\herdr-core-${env.USERNAME}-${session}.sock`;
  return env.HC_SESSION ? byName : env.HC_TERMINAL_SOCKET || byName;
}

/** The one JSON-RPC read: send doc.get, resolve on the first reply line, reject after 8 s. */
export function docGetFrom(pipe: string): Promise<{ spaces: DocSpace[] }> {
  const { promise, resolve, reject } = Promise.withResolvers<{ spaces: DocSpace[] }>();
  const sock = net.connect({ path: pipe });
  let buf = "";
  let settled = false;
  let timer: NodeJS.Timeout;
  const done = (fn: () => void) => {
    if (settled) return;
    settled = true;
    clearTimeout(timer);
    sock.destroy();
    fn();
  };
  const fail = (e: Error) => done(() => reject(e));
  timer = setTimeout(() => fail(new Error("doc.get timed out after 8 s")), 8000);
  sock.once("error", fail);
  sock.once("close", () => fail(new Error("doc.get: pipe closed before a reply")));
  sock.once("connect", () => sock.write(DOC_GET_LINE));
  sock.on("data", (chunk: Buffer) => {
    if (settled) return;
    buf += chunk.toString("utf8");
    const nl = buf.indexOf("\n");
    if (nl < 0) return;
    let out: { spaces: DocSpace[] };
    try { out = parseDocGet(buf.slice(0, nl)); }
    catch (e) { fail(e instanceof Error ? e : new Error(String(e))); return; }
    done(() => resolve(out));
  });
  return promise;
}

async function run(exe: string, args: string[], env: Env): Promise<string> {
  const proc = Bun.spawn([exe, ...args], { stdout: "pipe", stderr: "pipe", env });
  const [stdout, stderr, code] = await Promise.all([
    new Response(proc.stdout).text(), new Response(proc.stderr).text(), proc.exited,
  ]);
  if (code !== 0) throw new Error(`${exe} ${args.join(" ")} failed (${code}): ${stderr.trim()}`);
  return stdout;
}

const isEnoent = (e: unknown): boolean => typeof e === "object" && e !== null && "code" in e && e.code === "ENOENT";

export function createRealIO(env: Env): SaverIO {
  const local = env.LOCALAPPDATA;
  if (!local) throw new Error("LOCALAPPDATA is not set");
  const hc = join(local, "Programs", "herdr-core", "hc.exe");
  const app = resolveAppExe(env);
  const session = env.HC_SESSION || "default";
  const pipe = pipePath(env, session);
  return {
    ompSessionsRoot: join(homedir(), ".omp", "agent", "sessions"),
    session,
    docGet: () => docGetFrom(pipe),
    terminals: async () => {
      const ls = parseLs(await run(hc, ["ls", "--json"], env));
      const [paneNames, gets] = await Promise.all([
        run(app, ["ls"], env).then(parseAppNames),
        Promise.all(ls.map((r) => run(hc, ["get", r.address, "--json"], env).then(parseGet))),
      ]);
      return mergeTerminals(ls.map((r, i) => {
        const get = gets[i];
        if (!get) throw new Error(`hc get missing for ${r.address}`);
        return { ls: r, get };
      }), paneNames);
    },
    processes: async () => parseProcesses(await run("powershell", ["-NoProfile", "-Command", PS_PROCS], env)),
    sessionFiles: async (dir) => {
      let entries;
      try { entries = await readdir(dir, { withFileTypes: true }); }
      catch (e) { if (isEnoent(e)) return []; throw e; }
      const files = entries.filter((e) => e.isFile() && e.name.endsWith(".jsonl"));
      return Promise.all(files.map(async (e) => {
        const file = join(dir, e.name);
        return { file, mtimeMs: (await stat(file)).mtimeMs };
      }));
    },
    sessionTitle: async (file) => parseTitle(await Bun.file(file).slice(0, 65536).text()),
    hcVersion: async () => {
      try { return parseVersion(await run(hc, ["--version"], env)); }
      catch { return null; }
    },
    purposes: () => readPurposeStore(purposePath(env.HERDR_APP_HOME || homedir())),
  };
}
