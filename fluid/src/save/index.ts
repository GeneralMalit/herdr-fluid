import { SAVE_FORMAT, SAVE_VERSION, validateSave, type SaveFile } from "../schema";
import { convertSpaces } from "./convert";
import { makeOmpResolver } from "./omp";
import type { SaverIO } from "./types";

/** Reads the live workspace (read-only through `io`) and returns a valid save. */
export async function captureState(opts: { name: string; io: SaverIO; now?: () => Date }): Promise<SaveFile> {
  const { io } = opts;
  const [doc, terminals, procs, hcVersion, purposes] = await Promise.all([io.docGet(), io.terminals(), io.processes(), io.hcVersion(), io.purposes()]);
  const spaces = await convertSpaces(doc.spaces, terminals, procs, makeOmpResolver(io), purposes);
  const save: SaveFile = {
    format: SAVE_FORMAT,
    version: SAVE_VERSION,
    name: opts.name,
    savedAt: (opts.now?.() ?? new Date()).toISOString(),
    source: { hcVersion, session: io.session },
    spaces,
  };
  const problems = validateSave(save);
  if (problems.length > 0) throw new Error(`captured state is invalid: ${problems.join("; ")}`);
  return save;
}
