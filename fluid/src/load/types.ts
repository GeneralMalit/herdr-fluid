// Loader contract (shared by plan.ts, exec.ts, cli.ts). Do not change from a slice.

/** A reference to a field of an EARLIER step's JSON result, e.g. {"$ref": "s3.terminal"}. Resolved by the executor. */
export interface Ref { $ref: string }
export type ArgValue = string | number | boolean | null | Ref | ArgValue[] | { [key: string]: ArgValue };

export interface LoadStep {
  /** "s1", "s2", ... unique, in execution order. */
  id: string;
  /** A Herdr app command: "space.new", "tab.new", "pane.focus", "terminal.open", "pane.split", "pane.rename". */
  command: string;
  args: Record<string, ArgValue>;
  /** One human line for the dry-run plan (no secrets). */
  describe: string;
  /** True when the step starts an agent: the executor sleeps `delayMs` first. */
  startsAgent: boolean;
  /** The saved purpose of the pane this step creates (section A); the terminal exists only after it runs. */
  purpose?: string;
}

/** A purpose to record for a terminal a load just created. */
export interface RecordedPurpose {
  terminal: string;
  text: string;
}

export interface LoadPlan {
  steps: LoadStep[];
  /** Human notes, e.g. "pane was running bun.exe (not restarted)". */
  notes: string[];
}

export interface PlanOptions {
  /** 1-based indexes of the saved spaces to load; default all. */
  spaces?: number[];
  /** Use `--restore` instead of `--resume` for omp. */
  restore?: boolean;
  /** Display title of a note id (defaults to the id). */
  noteTitle?: (id: string) => string;
}

export interface ExecOptions {
  /** Runs one `herdr-app do <command> <json>` and returns its parsed JSON output; throws on `{error}`. */
  run(command: string, args: Record<string, unknown>): Promise<Record<string, unknown>>;
  sleep(ms: number): Promise<void>;
  /** Pause before each step with startsAgent. */
  delayMs: number;
  /** Records the purposes of the terminals created, once, after the last step. Omitted by loaders that
   *  keep no purpose store (e.g. the round-trip harness). */
  recordPurposes?(entries: RecordedPurpose[]): Promise<void>;
}

export interface LoadReport {
  ok: boolean;
  ran: { id: string; command: string; result: Record<string, unknown> }[];
  failed?: { id: string; error: string };
}
