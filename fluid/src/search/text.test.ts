import { describe, expect, test } from "bun:test";
import { messageText, snippetAround } from "./text";

describe("snippetAround", () => {
  test("keeps exactly 40 characters on each side of a match in the middle of a long text", () => {
    const text = `${"b".repeat(50)}XYZ${"c".repeat(50)}`;
    expect(snippetAround(text, "XYZ")).toBe(`${"b".repeat(40)}XYZ${"c".repeat(40)}`);
  });

  test("clamps the window at the start of the text", () => {
    const text = `${"x".repeat(10)}MATCH${"y".repeat(100)}`;
    expect(snippetAround(text, "match")).toBe(`${"x".repeat(10)}MATCH${"y".repeat(40)}`);
  });

  test("clamps the window at the end of the text", () => {
    const text = `${"x".repeat(100)}MATCH${"y".repeat(10)}`;
    expect(snippetAround(text, "MATCH")).toBe(`${"x".repeat(40)}MATCH${"y".repeat(10)}`);
  });

  test("drops only the characters beyond the 40-character window", () => {
    expect(snippetAround(`${"a".repeat(41)}M`, "M")).toBe(`${"a".repeat(40)}M`);
    expect(snippetAround(`${"a".repeat(40)}M`, "M")).toBe(`${"a".repeat(40)}M`);
  });

  test("collapses whitespace runs and trims the ends", () => {
    expect(snippetAround("one\t\ttwo\n\nTHREE\r\n  four", "three")).toBe("one two THREE four");
    expect(snippetAround(`${" ".repeat(50)}MATCH\n\n`, "match")).toBe("MATCH");
  });

  test("takes the 40 characters before collapsing whitespace", () => {
    const text = `${"b".repeat(20)}${" ".repeat(20)}${"b".repeat(20)}MATCH${"c".repeat(40)}`;
    expect(snippetAround(text, "MATCH")).toBe(`${"b".repeat(20)}MATCH${"c".repeat(40)}`);
  });

  test("matches case-insensitively and uses the first occurrence", () => {
    expect(snippetAround("The Quick Brown", "quick")).toBe("The Quick Brown");
    expect(snippetAround(`FOO${"a".repeat(100)}foo${"b".repeat(100)}`, "Foo")).toBe(`FOO${"a".repeat(40)}`);
  });

  test("treats the query as literal text, not as a pattern", () => {
    expect(snippetAround(`x${"-".repeat(100)}(x)`, "(x)")).toBe(`${"-".repeat(40)}(x)`);
    expect(snippetAround("cost $5", "$5")).toBe("cost $5");
  });

  test.each([
    ["a.b", "axb"],
    ["a*", "aaa"],
    [".*", "abc"],
    ["u?r", "colour"],
    ["a|b", "b"],
    ["[1]", "x1"],
    ["\\d", "42"],
    ["^p", "pop"],
    ["(x", "x"],
  ])("does not match %s as a regular expression", (query, text) => {
    expect(snippetAround(text, query)).toBeNull();
  });

  test.each([
    ["a{2}", "a{2}"],
    ["x+1", "x+1"],
    ["a\\d", "a\\d"],
  ])("finds %s as literal text", (query, text) => {
    expect(snippetAround(text, query)).toBe(text);
  });

  test("returns null for an empty query or when the query is absent", () => {
    expect(snippetAround("some text", "")).toBeNull();
    expect(snippetAround("", "")).toBeNull();
    expect(snippetAround("", "x")).toBeNull();
    expect(snippetAround("ab", "abc")).toBeNull();
    expect(snippetAround("hello world", "planet")).toBeNull();
  });

  test("never starts the snippet with half of a surrogate pair", () => {
    const emoji = "\u{1F600}".repeat(50);
    expect(snippetAround(`${emoji}xMATCH`, "MATCH")).toMatch(/^(?![\uDC00-\uDFFF])/);
  });

  test("never ends the snippet with half of a surrogate pair", () => {
    const emoji = "\u{1F600}".repeat(50);
    expect(snippetAround(`MATCHx${emoji}`, "MATCH")).toMatch(/(?<![\uD800-\uDBFF])$/);
  });
});

describe("messageText", () => {
  const messageLine = (role: string, content: unknown): string =>
    JSON.stringify({ type: "message", message: { role, content } });

  test("joins user and assistant messages with newlines", () => {
    const jsonl = [
      messageLine("user", [{ type: "text", text: "find the bug" }]),
      messageLine("assistant", [{ type: "text", text: "found it" }]),
    ].join("\n");
    expect(messageText(jsonl)).toBe("find the bug\nfound it");
  });

  test("leaves out tool results, other roles, thinking and tool calls", () => {
    const jsonl = [
      messageLine("user", [{ type: "text", text: "run it" }]),
      messageLine("toolResult", [{ type: "text", text: "exit 0 output" }]),
      messageLine("system", [{ type: "text", text: "system prompt" }]),
      messageLine("assistant", [
        { type: "thinking", thinking: "private reasoning", text: "secret" },
        { type: "toolCall", name: "bash", arguments: { command: "ls" } },
        { type: "text", text: "done" },
      ]),
    ].join("\n");
    expect(messageText(jsonl)).toBe("run it\ndone");
  });

  test("joins the text parts of one message with newlines", () => {
    const jsonl = messageLine("assistant", [
      { type: "text", text: "first" },
      { type: "toolCall", name: "read", arguments: {} },
      { type: "text", text: "second" },
    ]);
    expect(messageText(jsonl)).toBe("first\nsecond");
  });

  test("ignores unparseable, truncated and unrelated lines", () => {
    const jsonl = [
      "not json at all",
      "",
      messageLine("user", [{ type: "text", text: "kept" }]),
      '{"type":"message","message":{"role":"user","content":[{"type":"text","text":"cut',
      "null",
      '"message"',
      "42",
      "[]",
      JSON.stringify({ type: "session", id: "abc" }),
      JSON.stringify({ type: "message_end", message: { role: "assistant", content: [{ type: "text", text: "ignored" }] } }),
      JSON.stringify({ message: { role: "user", content: [{ type: "text", text: "no type" }] } }),
      JSON.stringify({ type: "message" }),
      JSON.stringify({ type: "message", message: null }),
      JSON.stringify({ type: "message", message: { content: [{ type: "text", text: "no role" }] } }),
    ].join("\n");
    expect(messageText(jsonl)).toBe("kept");
  });

  test("skips a record whose content is not an array", () => {
    const jsonl = [
      messageLine("user", [{ type: "text", text: "before" }]),
      messageLine("assistant", "a plain string"),
      messageLine("user", { type: "text", text: "not a list" }),
      messageLine("user", [{ type: "text", text: "after" }]),
    ].join("\n");
    expect(messageText(jsonl)).toBe("before\nafter");
  });

  test("returns an empty string for empty input", () => {
    expect(messageText("")).toBe("");
  });
});
