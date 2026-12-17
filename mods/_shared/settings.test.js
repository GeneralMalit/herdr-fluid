import { test, expect, mock } from "bun:test";
import { herdrFake } from "./herdr-fake.js";

mock.module("herdr", () => herdrFake);

const { DEFAULTS, SCHEMA, normalizeSettings, withSetting, fluidSettings, setSetting, resetSettings } = await import("./settings.js");

test("missing or broken storage gives every default", () => {
  for (const raw of [undefined, null, "x", [], 5]) expect(normalizeSettings(raw)).toEqual({ ...DEFAULTS });
});

test("an invalid stored value falls back to its default; others are kept", () => {
  const s = normalizeSettings({ "queue.show": "no", "queue.snoozeMinutes": 45, "queue.done": false, "junk": 1 });
  expect(s["queue.show"]).toBe(true);
  expect(s["queue.snoozeMinutes"]).toBe(30);
  expect(s["queue.done"]).toBe(false);
  expect("junk" in s).toBe(false);
});

test("text is one trimmed line, cut to its maximum", () => {
  expect(normalizeSettings({ "chrome.appName": "  my\n  app  " })["chrome.appName"]).toBe("my app");
  expect(normalizeSettings({ "chrome.appName": "x".repeat(99) })["chrome.appName"]).toHaveLength(40);
  expect(normalizeSettings({ "chrome.appName": "   " })["chrome.appName"]).toBe("herdr-fluid");
});

test("withSetting stores only changes from the defaults", () => {
  const a = withSetting({}, "queue.show", false);
  expect(a).toEqual({ "queue.show": false });
  expect(withSetting(a, "queue.show", true)).toEqual({});
  expect(withSetting(a, "notepad.direction", "down")).toEqual({ "queue.show": false, "notepad.direction": "down" });
});

test("withSetting rejects an invalid value or an unknown key", () => {
  expect(() => withSetting({}, "queue.snoozeMinutes", 45)).toThrow();
  expect(() => withSetting({}, "nope", true)).toThrow();
});

test("setSetting and resetSettings go through the shared store", () => {
  herdrFake.store = {};
  setSetting("queue.show", false);
  expect(fluidSettings()["queue.show"]).toBe(false);
  resetSettings();
  expect(fluidSettings()).toEqual({ ...DEFAULTS });
});

test("every stored row has a valid default and a unique key", () => {
  const keys = SCHEMA.flatMap((s) => s.rows).filter((r) => r.key).map((r) => r.key);
  expect(new Set(keys).size).toBe(keys.length);
  expect(normalizeSettings(DEFAULTS)).toEqual({ ...DEFAULTS });
});
