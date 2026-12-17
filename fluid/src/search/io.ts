import { join } from "node:path";
import { createRealIO } from "../save/io";
import type { SaverIO } from "../save/types";

export type SearchIOExtras = {
  readScreen(address: string): Promise<string>;
  readFileText(file: string, maxBytes: number): Promise<string>;
};

/** The saver's live IO plus full pane screens via `hc read` and bounded file reads for search. */
export function createSearchIO(env: Record<string, string | undefined>): SaverIO & SearchIOExtras {
  const hc = join(env.LOCALAPPDATA ?? "", "Programs", "herdr-core", "hc.exe");

  /** Up to 2000 lines of one pane's screen; rejects when hc exits non-zero. */
  async function readScreen(address: string): Promise<string> {
    const proc = Bun.spawn([hc, "read", address, "--lines", "2000"], { stdout: "pipe", stderr: "pipe", env });
    const [text, stderr, code] = await Promise.all([
      new Response(proc.stdout).text(),
      new Response(proc.stderr).text(),
      proc.exited,
    ]);
    if (code !== 0) throw new Error(`hc read ${address} exited ${code}: ${stderr.trim()}`);
    return text;
  }

  return {
    ...createRealIO(env),
    readScreen,
    readFileText: (file: string, maxBytes: number) => Bun.file(file).slice(0, maxBytes).text(),
  };
}
