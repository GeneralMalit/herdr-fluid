// What a pane's header should call it (docs/context-contract.md C): the name someone
// gave it, else the thread title an agent set, else the program. Nothing here touches
// Herdr, so `bun test` runs it as is.
const PREFIX = /^π\s*>\s*/;
// A leading spinner, emoji or marker (⊡, ✳) and the spaces around it, but never a path's
// first character: "/", "\" and "~" stay so a title that is a path still reads as one.
const GLYPHS = /^[^\p{L}\p{N}\\\/~]+/u;
const EXE = /\.exe$/i;

/** True when the text is no use as a name: empty, the program itself, an executable or a path. */
function unusable(text, programName) {
  return (
    !text ||
    EXE.test(text) ||
    text.includes("\\") ||
    text.startsWith("/") ||
    text.startsWith("~") ||
    text.toLowerCase() === String(programName ?? "").toLowerCase()
  );
}

/** The thread title an agent pane can show, or "" when the title is not a name
 * (paths, executables, the program's own name, nothing left after the decorations). */
export function threadTitle(title, programName) {
  const raw = String(title ?? "").trim();
  if (unusable(raw, programName)) return "";
  const text = raw.replace(PREFIX, "").replace(GLYPHS, "").trim();
  return unusable(text, programName) ? "" : text;
}

/** A `panes()` entry's label. `threadNames: false` skips an agent's thread title: it shows the program. */
export function displayName(p, { threadNames = true } = {}) {
  if (p?.name) return p.name;
  if (p?.mod === "fluid-notepad") return "Note";
  const program = p?.program;
  if (threadNames && program?.agent) {
    const thread = threadTitle(p.title, program.name);
    if (thread) return thread;
  }
  if ((program?.agent || program?.shell) && program.name) return program.name;
  return p?.title || program?.name || "shell";
}
