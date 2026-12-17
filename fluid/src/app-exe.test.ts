import { describe, expect, test } from "bun:test";
import { appExeCandidates, resolveAppExe } from "./app-exe";

const LOCAL = "C:\\Users\\tester\\AppData\\Local";

describe("resolveAppExe", () => {
  test("prefers herdr-fluid.exe when the herdr-fluid install exists", () => {
    const seen: string[] = [];
    const got = resolveAppExe({ LOCALAPPDATA: LOCAL }, (path) => {
      seen.push(path);
      return path.includes("herdr-fluid");
    });
    expect(got).toBe(appExeCandidates(LOCAL)[0]);
    expect(got).toContain("herdr-fluid.exe");
    expect(seen[0]).toBe(got);
  });

  test("falls back to stock herdr-app.exe when only the stock install exists", () => {
    const got = resolveAppExe({ LOCALAPPDATA: LOCAL }, (path) => path.endsWith("herdr-app.exe"));
    expect(got).toBe(appExeCandidates(LOCAL)[1]);
    expect(got).toContain("herdr-app.exe");
  });

  test("falls back to the stock path when neither install exists", () => {
    expect(resolveAppExe({ LOCALAPPDATA: LOCAL }, () => false)).toBe(appExeCandidates(LOCAL)[1]);
  });
});
