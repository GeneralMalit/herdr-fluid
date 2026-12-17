import { test, expect } from "bun:test";
import { displayName, threadTitle } from "./naming.js";

const pane = (title, program, name = null) => ({ title, name, program });

test("an omp thread title loses its markers", () => {
  expect(threadTitle("π > ⊡ EMAIL: Explain work", "omp")).toBe("EMAIL: Explain work");
  expect(threadTitle("π>Fix tests", "omp")).toBe("Fix tests");
  expect(threadTitle("✳ Fix tests", "omp")).toBe("Fix tests");
});

test("a leading space is not part of the name", () => {
  expect(threadTitle(" Fix tests", "omp")).toBe("Fix tests");
});

test("paths, executables and the program's own name are not a title", () => {
  expect(threadTitle("C:\\Users\\me\\code", "omp")).toBe("");
  expect(threadTitle("/usr/bin/omp", "omp")).toBe("");
  expect(threadTitle("~/code/app", "omp")).toBe("");
  expect(threadTitle("omp.exe", "omp")).toBe("");
  expect(threadTitle("π > ⊡ OMP", "omp")).toBe("");
  expect(threadTitle("π > ", "omp")).toBe("");
});

test("the user name wins", () => {
  expect(displayName(pane("π > ⊡ EMAIL: Explain work", { name: "omp", agent: true }, "login bug"))).toBe("login bug");
});

test("an agent shows its thread, else its program", () => {
  expect(displayName(pane("π > ⊡ EMAIL: Explain work", { name: "omp", agent: true }))).toBe("EMAIL: Explain work");
  expect(displayName(pane("C:\\Users\\me\\code", { name: "omp", agent: true }))).toBe("omp");
});

test("a shell keeps its program name", () => {
  expect(displayName(pane("π > Fix tests", { name: "zsh", agent: false, shell: true }))).toBe("zsh");
});

test("without a program, the title, then shell", () => {
  expect(displayName(pane("nvim", undefined))).toBe("nvim");
  expect(displayName(pane("", undefined))).toBe("shell");
  expect(displayName({ pane: "p1", mod: "fluid-notepad", title: "fluid-notepad" })).toBe("Note");
});

test("threadNames off: an agent shows its program, not its thread", () => {
  expect(displayName(pane("π > ⊡ EMAIL: Explain work", { name: "omp", agent: true }), { threadNames: false })).toBe("omp");
});

test("threadNames off keeps the name the user gave", () => {
  expect(displayName(pane("π > ⊡ EMAIL: Explain work", { name: "omp", agent: true }, "login bug"), { threadNames: false })).toBe("login bug");
});
