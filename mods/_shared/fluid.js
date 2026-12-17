// Calls the herdr-fluid CLI (fluid/src/cli.ts) and returns its parsed JSON. scripts/install.ps1 writes
// ~/.herdr-fluid/cli.json = { "dir": "<project>\\fluid" }. Throws the CLI's error message on failure.
import { exec, readTextFile, home } from "herdr";

let cliDir = null;

export async function fluid(...args) {
  if (!cliDir) {
    const raw = await readTextFile(`${home()}/.herdr-fluid/cli.json`);
    if (!raw) throw new Error("herdr-fluid CLI not configured: run scripts/install.ps1");
    cliDir = JSON.parse(raw).dir;
  }
  const result = await exec("bun", ["run", `${cliDir}/src/cli.ts`, ...args], { timeout: 120000 });
  let out;
  try {
    out = JSON.parse(result.stdout);
  } catch {
    throw new Error((result.stderr || result.stdout || "fluid CLI failed").trim().slice(0, 200));
  }
  if (out && out.error) throw new Error(out.error);
  return out;
}
