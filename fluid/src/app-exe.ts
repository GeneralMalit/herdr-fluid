import { existsSync } from "node:fs";
import { join } from "node:path";

type Env = Record<string, string | undefined>;

/** Candidate herdr executables, most preferred first: herdr-fluid's own app, then stock Herdr. */
export function appExeCandidates(local: string): [fluid: string, stock: string] {
  return [
    join(local, "Programs", "herdr-fluid", "herdr-fluid.exe"),
    join(local, "Programs", "herdr-app", "herdr-app.exe"),
  ];
}

/** Picks herdr-fluid.exe when installed, else the stock herdr-app.exe. */
export function resolveAppExe(env: Env, exists: (path: string) => boolean = existsSync): string {
  const [fluid, stock] = appExeCandidates(env.LOCALAPPDATA ?? "");
  return exists(fluid) ? fluid : stock;
}
