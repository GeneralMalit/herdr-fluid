import { describe, expect, test } from "bun:test";
import { notesOf, panesOf, parseSave, SAVE_FORMAT, SAVE_VERSION, validateSave, type SaveFile } from "./schema";

const valid = (): SaveFile => ({
  format: SAVE_FORMAT,
  version: SAVE_VERSION,
  name: "t",
  savedAt: "2026-12-14T00:00:00.000Z",
  source: { hcVersion: "0.1.22", session: "default" },
  spaces: [
    {
      name: "proj",
      named: true,
      folder: "C:\\proj",
      tabs: [
        {
          name: "1",
          named: false,
          root: {
            kind: "split",
            direction: "row",
            weight: 1,
            children: [
              { kind: "pane", weight: 2, name: null, cwd: "C:\\proj", shell: "pwsh.exe", running: { type: "shell" }, purpose: null },
              {
                kind: "split",
                direction: "column",
                weight: 1,
                children: [
                  {
                    kind: "pane",
                    weight: 1,
                    name: "api",
                    cwd: "C:\\proj",
                    shell: "pwsh.exe",
                    purpose: null,
                    running: {
                      type: "agent",
                      agent: "omp",
                      thread: { id: "abc", title: "t", file: null, confidence: "title-match", resume: ["omp", "--resume", "abc"], lastActive: null },
                    },
                  },
                  { kind: "pane", weight: 1, name: null, cwd: null, shell: null, running: { type: "program", command: null, processName: "bun.exe" }, purpose: null },
                ],
              },
            ],
          },
        },
      ],
    },
  ],
});

describe("validateSave", () => {
  test("accepts a nested tree with agent, program and shell panes", () => {
    expect(validateSave(valid())).toEqual([]);
  });

  test("reports each broken field with its path", () => {
    const bad: unknown = JSON.parse(
      JSON.stringify(valid())
        .replace('"direction":"row"', '"direction":"diagonal"')
        .replace('"confidence":"title-match"', '"confidence":"sure"')
        .replace('"weight":2', '"weight":0'),
    );
    const errs = validateSave(bad);
    expect(errs.some(e => e.includes("root.direction"))).toBe(true);
    expect(errs.some(e => e.includes("thread.confidence"))).toBe(true);
    expect(errs.some(e => e.includes("children[0].weight"))).toBe(true);
  });

  test("rejects a wrong format marker", () => {
    expect(validateSave({ ...valid(), format: "other" })).toContain('format: expected "herdr-fluid.save"');
  });

  test("an older save without purposes parses, and every pane reads null", () => {
    const old = withoutPurposes(valid());
    expect(validateSave(old)).toEqual([]);
    const parsed = parseSave(old);
    expect(panesOf(parsed.spaces[0]!.tabs[0]!.root).map(p => p.purpose)).toEqual([null, null, null]);
  });

  test("accepts a version 1 save written before note panes", () => {
    const old = { ...valid(), version: 1 };
    expect(validateSave(old)).toEqual([]);
    expect(parseSave(old).spaces[0]!.tabs[0]!.root.kind).toBe("split");
  });

  test("rejects an unknown future version", () => {
    expect(validateSave({ ...valid(), version: SAVE_VERSION + 1 })).toContain(`version: expected 1 or ${SAVE_VERSION}`);
  });

  test("accepts note panes and reports a bad note id", () => {
    const save = valid();
    save.spaces[0]!.tabs[0]!.root = {
      kind: "split",
      direction: "row",
      weight: 1,
      children: [
        { kind: "note", weight: 1, note: "daily.notes-1" },
        { kind: "pane", weight: 1, name: null, cwd: null, shell: null, running: { type: "shell" }, purpose: null },
      ],
    };
    expect(validateSave(save)).toEqual([]);
    expect(notesOf(parseSave(save).spaces[0]!.tabs[0]!.root).map(n => n.note)).toEqual(["daily.notes-1"]);
    expect(panesOf(parseSave(save).spaces[0]!.tabs[0]!.root)).toHaveLength(1);
    const bad = structuredClone(save) as { spaces: { tabs: { root: { children: { note?: unknown }[] } }[] }[] };
    bad.spaces[0]!.tabs[0]!.root.children[0]!.note = "bad id";
    expect(validateSave(bad)).toContain("spaces[0].tabs[0].root.children[0].note: note id required (letters, digits, . _ -)");
  });

  test("rejects a purpose that is not text", () => {
    const bad: unknown = {
      format: "herdr-fluid.save",
      version: SAVE_VERSION,
      name: "t",
      savedAt: "2026-12-14T00:00:00.000Z",
      source: { hcVersion: null, session: "default" },
      spaces: [{
        name: "proj", named: true, folder: null,
        tabs: [{ name: "1", named: false, root: { kind: "pane", weight: 1, name: null, cwd: null, shell: null, purpose: 5, running: { type: "shell" } } }],
      }],
    };
    expect(validateSave(bad)).toContain("spaces[0].tabs[0].root.purpose: string|null required");
  });
});

/** The same save as written before purposes existed: every `purpose` key gone. */
function withoutPurposes(value: unknown): unknown {
  if (Array.isArray(value)) return value.map(withoutPurposes);
  if (typeof value !== "object" || value === null) return value;
  return Object.fromEntries(Object.entries(value).filter(([key]) => key !== "purpose").map(([key, inner]) => [key, withoutPurposes(inner)]));
}

test("panesOf returns panes in reading order", () => {
  const root = valid().spaces[0].tabs[0].root;
  expect(panesOf(root).map(p => p.name)).toEqual([null, "api", null]);
});
