import { join, posix } from 'node:path';
import type { ExecOptions, LoadPlan, LoadReport, RecordedPurpose, Ref } from './types';

type StepResults = Record<string, Record<string, unknown>>;

const REFUSAL = 'Refusing to run against the live Herdr:';

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === 'object' && value !== null && !Array.isArray(value);
}

function isRef(value: unknown): value is Ref {
  return isRecord(value) && typeof value.$ref === 'string';
}

function lookupRef(ref: string, results: StepResults): unknown {
  const dot = ref.indexOf('.');
  if (dot <= 0) throw new Error(`Malformed ref "${ref}": expected "<stepId>.<key>"`);
  const stepId = ref.slice(0, dot);
  const key = ref.slice(dot + 1);
  const step = Object.hasOwn(results, stepId) ? results[stepId] : undefined;
  if (step === undefined) throw new Error(`Unresolved ref "${ref}": step "${stepId}" has not run`);
  if (!Object.hasOwn(step, key)) {
    throw new Error(`Unresolved ref "${ref}": step "${stepId}" has no field "${key}"`);
  }
  return step[key];
}

function resolveValue(value: unknown, results: StepResults): unknown {
  if (isRef(value)) return lookupRef(value.$ref, results);
  if (Array.isArray(value)) return value.map((item: unknown) => resolveValue(item, results));
  if (isRecord(value)) return resolveRefs(value, results);
  return value;
}

/** Deep-replaces each `{ $ref: "<stepId>.<key>" }` with field `<key>` of that earlier step's result. */
export function resolveRefs(args: Record<string, unknown>, results: StepResults): Record<string, unknown> {
  return Object.fromEntries(
    Object.entries(args).map(([key, value]): [string, unknown] => [key, resolveValue(value, results)]),
  );
}

export async function executeLoad(plan: LoadPlan, opts: ExecOptions): Promise<LoadReport> {
  const ran: LoadReport['ran'] = [];
  const results: StepResults = {};
  /** Terminals the load created that have a saved purpose; written once at the end. */
  const purposes: RecordedPurpose[] = [];
  for (const step of plan.steps) {
    try {
      if (step.startsAgent) await opts.sleep(opts.delayMs);
      const result = await opts.run(step.command, resolveRefs(step.args, results));
      results[step.id] = result;
      ran.push({ id: step.id, command: step.command, result });
      // The terminal address exists only in the reply, which is why the purpose waits for it.
      if (step.purpose && typeof result.terminal === 'string') purposes.push({ terminal: result.terminal, text: step.purpose });
    } catch (error: unknown) {
      const message = error instanceof Error ? error.message : String(error);
      return { ok: false, ran, failed: { id: step.id, error: message } };
    }
  }
  if (purposes.length > 0) await opts.recordPurposes?.(purposes);
  return { ok: true, ran };
}

export function formatPlan(plan: LoadPlan): string {
  const lines = plan.steps.map(
    (step, index) => `${index + 1}. ${step.id} ${step.command}  ${step.describe}${step.purpose ? `  (purpose: ${step.purpose})` : ''}`,
  );
  if (plan.notes.length > 0) {
    if (lines.length > 0) lines.push('');
    lines.push('Notes:');
    for (const note of plan.notes) lines.push(`- ${note}`);
  }
  return lines.join('\n');
}

function normalizePath(path: string): string {
  const normalized = posix.normalize(path.trim().replace(/\\/g, '/'));
  const withoutTrailingSlash = normalized.length > 1 ? normalized.replace(/\/+$/, '') : normalized;
  return withoutTrailingSlash.toLowerCase();
}

export function assertSafeTarget(env: Record<string, string | undefined>, flags: { live: boolean }): void {
  if (flags.live) return;
  const home = env.HERDR_APP_HOME?.trim();
  if (!home) {
    throw new Error(`${REFUSAL} HERDR_APP_HOME is not set; point it at a scratch app home, or use the live target explicitly.`);
  }
  const userProfile = env.USERPROFILE?.trim();
  if (!userProfile) {
    throw new Error(`${REFUSAL} USERPROFILE is not set, so the live default app home cannot be ruled out.`);
  }
  const defaultHome = join(userProfile, '.config', 'herdr-app');
  if (normalizePath(home) === normalizePath(defaultHome)) {
    throw new Error(`${REFUSAL} HERDR_APP_HOME is the live default app home (${defaultHome}); use a scratch app home, or the live target explicitly.`);
  }
  const session = env.HC_SESSION?.trim();
  if (!session) {
    throw new Error(`${REFUSAL} HC_SESSION is not set; a scratch app home alone still talks to the real core.`);
  }
  if (session === 'default') {
    throw new Error(`${REFUSAL} HC_SESSION is "default", the real core session; use a scratch session, or the live target explicitly.`);
  }
}

export function makeRunner(appPath: string, env: Record<string, string | undefined>): ExecOptions['run'] {
  return async (command, args) => {
    const proc = Bun.spawn([appPath, 'do', command, JSON.stringify(args)], {
      env,
      stdin: 'ignore',
      stdout: 'pipe',
      stderr: 'pipe',
    });
    const [stdout, stderr, exitCode] = await Promise.all([
      new Response(proc.stdout).text(),
      new Response(proc.stderr).text(),
      proc.exited,
    ]);
    let parsed: unknown;
    try {
      parsed = stdout.trim().length > 0 ? (JSON.parse(stdout) as unknown) : null;
    } catch {
      throw new Error(`herdr-app ${command} returned invalid JSON (exit ${exitCode})`);
    }
    if (isRecord(parsed) && parsed.error !== undefined && parsed.error !== null) {
      throw new Error(typeof parsed.error === 'string' ? parsed.error : JSON.stringify(parsed.error));
    }
    if (exitCode !== 0) {
      const detail = stderr.trim() || stdout.trim();
      throw new Error(detail.length > 0 ? detail : `herdr-app ${command} exited with code ${exitCode}`);
    }
    if (!isRecord(parsed)) throw new Error(`herdr-app ${command} returned a non-object JSON result`);
    return parsed;
  };
}
