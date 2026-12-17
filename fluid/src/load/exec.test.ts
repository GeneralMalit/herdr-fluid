import { describe, expect, test } from 'bun:test';
import { assertSafeTarget, executeLoad, formatPlan, resolveRefs } from './exec';
import type { ExecOptions, LoadPlan, LoadStep, RecordedPurpose } from './types';

function mkStep(id: string, command: string, args: LoadStep['args'] = {}, startsAgent = false, purpose?: string): LoadStep {
  return { id, command, args, describe: `${command} ${id}`, startsAgent, ...(purpose ? { purpose } : {}) };
}

describe('resolveRefs', () => {
  test('resolves refs nested in objects and arrays, keeping falsy values', () => {
    const resolved = resolveRefs(
      {
        tab: { $ref: 's1.tab' },
        nested: { list: [{ $ref: 's1.terminal' }, 3, { deep: { $ref: 's1.terminal' } }], zero: { $ref: 's1.zero' } },
        plain: 'x',
      },
      { s1: { tab: 'tab-1', terminal: 't-9', zero: 0 } },
    );
    expect(resolved).toEqual({
      tab: 'tab-1',
      nested: { list: ['t-9', 3, { deep: 't-9' }], zero: 0 },
      plain: 'x',
    });
  });

  test('throws naming the ref when the step or the key is missing', () => {
    expect(() => resolveRefs({ x: { $ref: 's9.tab' } }, {})).toThrow('s9.tab');
    expect(() => resolveRefs({ x: { $ref: 's1.missing' } }, { s1: { tab: 'tab-1' } })).toThrow('s1.missing');
  });
});

describe('executeLoad', () => {
  test('sleeps with delayMs exactly before startsAgent steps and threads refs through', async () => {
    const log: string[] = [];
    const seen: { command: string; args: Record<string, unknown> }[] = [];
    const results: Record<string, Record<string, unknown>> = {
      'space.new': { space: 'sp-1' },
      'tab.new': { tab: 'tab-1' },
      'pane.split': { pane: 'pane-1' },
      'terminal.open': { terminal: 't-1' },
    };
    const opts: ExecOptions = {
      delayMs: 250,
      sleep: async (ms) => { log.push(`sleep:${ms}`); },
      run: async (command, args) => {
        log.push(`run:${command}`);
        seen.push({ command, args });
        return results[command] ?? {};
      },
    };
    const plan: LoadPlan = {
      notes: [],
      steps: [
        mkStep('s1', 'space.new'),
        mkStep('s2', 'tab.new', { space: { $ref: 's1.space' } }),
        mkStep('s3', 'pane.split', { tab: { $ref: 's2.tab' } }, true),
        mkStep('s4', 'terminal.open', { pane: { $ref: 's3.pane' } }, true),
      ],
    };
    const report = await executeLoad(plan, opts);
    expect(report.ok).toBe(true);
    expect(report.failed).toBeUndefined();
    expect(report.ran.map((r) => r.id)).toEqual(['s1', 's2', 's3', 's4']);
    expect(log).toEqual([
      'run:space.new',
      'run:tab.new',
      'sleep:250',
      'run:pane.split',
      'sleep:250',
      'run:terminal.open',
    ]);
    expect(seen[1]?.args).toEqual({ space: 'sp-1' });
    expect(seen[3]?.args).toEqual({ pane: 'pane-1' });
  });

  test('stops at the failing step (3 of 5) and reports the ran list', async () => {
    const seen: string[] = [];
    let runs = 0;
    const opts: ExecOptions = {
      delayMs: 10,
      sleep: async () => {},
      run: async (command) => {
        runs += 1;
        seen.push(command);
        if (runs === 3) throw new Error('boom 3');
        return { n: runs };
      },
    };
    const plan: LoadPlan = {
      notes: [],
      steps: [mkStep('s1', 'c1'), mkStep('s2', 'c2'), mkStep('s3', 'c3'), mkStep('s4', 'c4'), mkStep('s5', 'c5')],
    };
    const report = await executeLoad(plan, opts);
    expect(report.ok).toBe(false);
    expect(report.failed).toEqual({ id: 's3', error: 'boom 3' });
    expect(report.ran.map((r) => r.id)).toEqual(['s1', 's2']);
    expect(seen).toEqual(['c1', 'c2', 'c3']);
  });

  test("records each created pane's purpose against the terminal the step returned", async () => {
    let created = 0;
    const recorded: RecordedPurpose[][] = [];
    const opts: ExecOptions = {
      delayMs: 0,
      sleep: async () => {},
      run: async () => ({ terminal: `t${++created}` }),
      recordPurposes: async (entries) => { recorded.push(entries); },
    };
    const plan: LoadPlan = {
      notes: [],
      steps: [mkStep('s1', 'space.new'), mkStep('s2', 'terminal.open', {}, false, 'fix login'), mkStep('s3', 'terminal.open')],
    };
    expect((await executeLoad(plan, opts)).ok).toBe(true);
    expect(recorded).toEqual([[{ terminal: 't2', text: 'fix login' }]]);
  });

  test('a failed load records no purposes', async () => {
    const recorded: RecordedPurpose[][] = [];
    const opts: ExecOptions = {
      delayMs: 0,
      sleep: async () => {},
      run: async (command) => {
        if (command === 'c2') throw new Error('boom');
        return { terminal: 't1' };
      },
      recordPurposes: async (entries) => { recorded.push(entries); },
    };
    const plan: LoadPlan = { notes: [], steps: [mkStep('s1', 'c1', {}, false, 'first'), mkStep('s2', 'c2')] };
    expect((await executeLoad(plan, opts)).ok).toBe(false);
    expect(recorded).toEqual([]);
  });
});

const USERPROFILE = 'C:\\Users\\tester';
const SAFE_ENV: Record<string, string | undefined> = {
  USERPROFILE,
  HERDR_APP_HOME: 'C:\\work\\herdr-scratch',
  HC_SESSION: 'scratch-1',
};

describe('assertSafeTarget', () => {
  test('accepts a scratch home with a scratch session', () => {
    expect(() => assertSafeTarget(SAFE_ENV, { live: false })).not.toThrow();
  });

  test('refuses when HERDR_APP_HOME is not set', () => {
    expect(() => assertSafeTarget({ ...SAFE_ENV, HERDR_APP_HOME: undefined }, { live: false })).toThrow('HERDR_APP_HOME');
  });

  test('refuses HERDR_APP_HOME equal to the default home despite casing, slashes, trailing slash', () => {
    const env = { ...SAFE_ENV, HERDR_APP_HOME: 'c:/users/TESTER/.config/herdr-app/' };
    expect(() => assertSafeTarget(env, { live: false })).toThrow('HERDR_APP_HOME');
  });

  test('refuses when HC_SESSION is missing or is the default session', () => {
    expect(() => assertSafeTarget({ ...SAFE_ENV, HC_SESSION: undefined }, { live: false })).toThrow('HC_SESSION');
    expect(() => assertSafeTarget({ ...SAFE_ENV, HC_SESSION: 'default' }, { live: false })).toThrow('HC_SESSION');
  });

  test('live:true bypasses all checks', () => {
    expect(() => assertSafeTarget({}, { live: true })).not.toThrow();
    expect(() => assertSafeTarget({ ...SAFE_ENV, HC_SESSION: 'default' }, { live: true })).not.toThrow();
  });
});

describe('formatPlan', () => {
  test('numbers steps and appends a Notes section only when notes exist', () => {
    const plan: LoadPlan = {
      steps: [
        { id: 's1', command: 'tab.new', args: {}, describe: 'New tab in proj-a', startsAgent: false },
        { id: 's2', command: 'terminal.open', args: {}, describe: 'Open terminal', startsAgent: true },
      ],
      notes: ['pane was running bun.exe (not restarted)'],
    };
    expect(formatPlan(plan)).toBe(
      '1. s1 tab.new  New tab in proj-a\n2. s2 terminal.open  Open terminal\n\nNotes:\n- pane was running bun.exe (not restarted)',
    );
    expect(formatPlan({ steps: plan.steps, notes: [] })).not.toContain('Notes:');
  });
});
