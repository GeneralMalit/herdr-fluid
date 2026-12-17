import type { SearchHit } from "../cli-contract";
import { makeOmpResolver } from "../save/omp";
import type { DocNode, DocSpace, ResolveOmpThread, SaverIO, TerminalInfo } from "../save/types";
import { messageText, snippetAround } from "./text";

export interface SearchIO extends Pick<SaverIO, "terminals" | "docGet" | "sessionFiles" | "sessionTitle" | "ompSessionsRoot"> {
  readScreen(address: string): Promise<string>;
  readFileText(file: string, maxBytes: number): Promise<string>;
}

type Where = SearchHit["where"];
const RANK: Record<Where, number> = { name: 0, title: 1, folder: 2, session: 3, screen: 4 };
const MAX_PER_TERMINAL = 3;
const DEFAULT_LIMIT = 30;
/** Session files and screens are only searched for queries this long: they are the slow sources. */
const DEEP_MIN_CHARS = 3;
const SESSION_BYTES = 4_000_000;

interface Place { space: string; tab: string; name: string | null }

/** Which space and tab each terminal sits in, and the name given to its pane. */
function placesOf(spaces: DocSpace[]): Map<string, Place> {
  const places = new Map<string, Place>();
  const walk = (node: DocNode, space: string, tab: string): void => {
    const address = node.content?.terminal;
    if (address) places.set(address, { space, tab, name: node.title ?? null });
    for (const child of node.children ?? []) walk(child, space, tab);
  };
  for (const space of spaces) for (const tab of space.tabs) walk(tab.root, space.name, tab.name);
  return places;
}

const sameFolder = (a: string | null, b: string | null): boolean => a !== null && b !== null && a.toLowerCase() === b.toLowerCase();

/** Searches the pane names, titles, folders, omp session text and screens. Best matches first. */
export async function searchPanes(query: string, io: SearchIO, opts: { limit?: number } = {}): Promise<SearchHit[]> {
  const q = query.trim();
  if (q === "") return [];
  const [{ spaces }, terminals] = await Promise.all([io.docGet(), io.terminals()]);
  const places = placesOf(spaces);
  const resolveOmp = makeOmpResolver(io);
  const deep = q.length >= DEEP_MIN_CHARS;
  const hits: SearchHit[] = [];

  for (const t of terminals) {
    const place = places.get(t.address);
    const found: [Where, string | null][] = [
      ["name", snippetAround(place?.name ?? "", q)],
      ["title", snippetAround(t.title ?? "", q)],
      ["folder", snippetAround(t.cwd ?? "", q)],
      ["session", deep ? await sessionSnippet(t, terminals, q, io, resolveOmp) : null],
      ["screen", deep ? await screenSnippet(t.address, q, io) : null],
    ];
    for (const [where, snippet] of found.filter((f): f is [Where, string] => f[1] !== null).slice(0, MAX_PER_TERMINAL)) {
      hits.push({ terminal: t.address, space: place?.space ?? null, tab: place?.tab ?? null, where, snippet });
    }
  }
  return hits.sort((a, b) => RANK[a.where] - RANK[b.where]).slice(0, opts.limit ?? DEFAULT_LIMIT);
}

async function sessionSnippet(
  t: TerminalInfo,
  terminals: TerminalInfo[],
  q: string,
  io: SearchIO,
  resolveOmp: ResolveOmpThread,
): Promise<string | null> {
  if (t.agent?.toLowerCase() !== "omp") return null;
  const peers = terminals.filter((o) => o.agent?.toLowerCase() === "omp" && sameFolder(o.cwd, t.cwd)).length;
  const { thread } = await resolveOmp(t, peers);
  if (!thread?.file) return null;
  return snippetAround(messageText(await io.readFileText(thread.file, SESSION_BYTES)), q);
}

async function screenSnippet(address: string, q: string, io: SearchIO): Promise<string | null> {
  try {
    return snippetAround(await io.readScreen(address), q);
  } catch {
    // A terminal that ended between listing and reading just has no screen to search.
    return null;
  }
}
