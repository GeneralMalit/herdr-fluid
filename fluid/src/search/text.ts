/** Characters of context kept on each side of a match. */
const WINDOW = 40;

const escapeRegExp = (s: string): string => s.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");

/** About 80 characters around the first case-insensitive match of `query`, whitespace collapsed; null when absent. */
export function snippetAround(text: string, query: string): string | null {
  if (query === "") return null;
  const match = new RegExp(escapeRegExp(query), "i").exec(text);
  if (!match) return null;
  const rawStart = Math.max(0, match.index - WINDOW);
  const rawEnd = Math.min(text.length, match.index + match[0].length + WINDOW);
  // A boundary on the second half of a surrogate pair (an emoji, say) would cut the character in two.
  const insidePair = (i: number): boolean => text.charCodeAt(i) >= 0xdc00 && text.charCodeAt(i) <= 0xdfff;
  const start = rawStart > 0 && insidePair(rawStart) ? rawStart - 1 : rawStart;
  const end = insidePair(rawEnd) ? rawEnd + 1 : rawEnd;
  return text.slice(start, end).replace(/\s+/g, " ").trim();
}

function parseRecord(line: string): unknown {
  try {
    return JSON.parse(line);
  } catch {
    return null;
  }
}

/** The text of the user and assistant messages of an omp session (JSONL), one message per line. Tool output and thinking are left out. */
export function messageText(jsonl: string): string {
  const messages: string[] = [];
  for (const line of jsonl.split("\n")) {
    const record = parseRecord(line);
    if (typeof record !== "object" || record === null || !("type" in record) || record.type !== "message") continue;
    const message = "message" in record ? record.message : null;
    if (typeof message !== "object" || message === null || !("role" in message) || !("content" in message)) continue;
    if (message.role !== "user" && message.role !== "assistant") continue;
    if (!Array.isArray(message.content)) continue;
    const texts = message.content.flatMap((part: unknown) =>
      typeof part === "object" && part !== null && "type" in part && part.type === "text" && "text" in part && typeof part.text === "string" ? [part.text] : [],
    );
    messages.push(texts.join("\n"));
  }
  return messages.join("\n");
}
