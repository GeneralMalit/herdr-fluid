import { basename } from "node:path";

export interface LaunchOptions {
  /** The program to run, e.g. ["omp"] or ["codex", "--no-daemon"] (a menu entry's `run`). */
  argv: string[];
  folder: string | null;
  name?: string;
  /** One-line "what is this for?", recorded for the new terminal (section A). */
  purpose?: string;
  /** Start a new space for the agent instead of a tab in the focused space. */
  newSpace?: boolean;
}

export interface LaunchIO {
  /** `herdr-app do <command> <args>`, parsed JSON result. */
  run(command: string, args: Record<string, unknown>): Promise<Record<string, unknown>>;
  /** `hc label <terminal> <key=value>` */
  label(terminal: string, keyValue: string): Promise<void>;
  /** Records the purpose of the terminal just created (store A). */
  recordPurpose(terminal: string, text: string): Promise<void>;
  newId(): string;
}

export interface LaunchResult {
  terminal: string;
  tab: string | null;
  /** The session id given to omp, or null for other programs. */
  sessionId: string | null;
  /** Non-fatal follow-up failures (label or purpose) after the terminal was already started. */
  warnings?: string[];
}

/** Starts an agent in a new tab. omp gets a known `--session-id`, recorded on the terminal as `fluid.thread`. */
export async function launchAgent(opts: LaunchOptions, io: LaunchIO): Promise<LaunchResult> {
  const program = basename(opts.argv[0] ?? "").toLowerCase().replace(/\.(exe|cmd)$/, "");
  const wantsId = program === "omp" && !opts.argv.includes("--session-id");
  const sessionId = wantsId ? io.newId() : null;
  const argv = sessionId ? [...opts.argv, "--session-id", sessionId] : opts.argv;

  const command = opts.newSpace ? "space.new" : "tab.new";
  const result = await io.run(command, {
    argv,
    ...(opts.folder ? { folder: opts.folder } : {}),
    ...(opts.name ? { name: opts.name } : {}),
  });
  const { terminal, tab } = result;
  if (typeof terminal !== "string") throw new Error(`${command} did not report the new terminal`);
  const warnings: string[] = [];
  if (sessionId) {
    try {
      await io.label(terminal, `fluid.thread=omp:${sessionId}`);
    } catch (e) {
      warnings.push(`Could not record the thread id: ${e instanceof Error ? e.message : String(e)}`);
    }
  }
  if (opts.purpose) {
    try {
      await io.recordPurpose(terminal, opts.purpose);
    } catch (e) {
      warnings.push(`Could not record the purpose: ${e instanceof Error ? e.message : String(e)}`);
    }
  }
  return { terminal, tab: typeof tab === "string" ? tab : null, sessionId, ...(warnings.length ? { warnings } : {}) };
}
