// Pure helpers for herdr-fluid's attention rail and space colors. No herdr imports.

export const SPACE_PALETTE = ["ansi6", "ansi3", "ansi4", "ansi5", "ansi2", "ansi1"];
export const DEFAULT_SPACE_COLOR = SPACE_PALETTE[0];
export const STALE_MS = 20 * 60 * 1000;

/** Splits agents into the attention rail's groups. Each entry keeps its fields and gains
 * ageMs (since epoch ms, or null) and stale (working for longer than staleMs). */
export function classifyAgents(list, now = Date.now(), staleMs = STALE_MS) {
  const groups = { needs: [], done: [], working: [], quiet: [] };
  for (const agent of list ?? []) {
    if (!agent || typeof agent !== "object") continue;
    const since = Number.isFinite(agent.since) ? agent.since : null;
    const ageMs = since === null ? null : Math.max(0, now - since);
    const entry = { ...agent, ageMs, stale: agent.status === "working" && ageMs !== null && ageMs > staleMs };
    if (agent.status === "blocked") groups.needs.push(entry);
    else if (agent.status === "done") groups.done.push(entry);
    else if (agent.status === "working") groups.working.push(entry);
    else groups.quiet.push(entry);
  }
  // Oldest waiting first; freshest finished first; most recently changed active first.
  groups.needs.sort((a, b) => (a.since ?? Infinity) - (b.since ?? Infinity));
  groups.done.sort((a, b) => (b.since ?? 0) - (a.since ?? 0));
  groups.working.sort((a, b) => (b.seq ?? 0) - (a.seq ?? 0));
  groups.quiet.sort((a, b) => (b.seq ?? 0) - (a.seq ?? 0));
  return groups;
}

/** "12m", "3h", "2d", "<1m"; "" when nothing is known. */
export function formatAge(ms) {
  if (!Number.isFinite(ms)) return "";
  const minutes = Math.floor(Math.max(0, ms) / 60000);
  if (minutes < 1) return "<1m";
  if (minutes < 60) return `${minutes}m`;
  const hours = Math.floor(minutes / 60);
  if (hours < 24) return `${hours}h`;
  return `${Math.floor(hours / 24)}d`;
}

/** Space colors: keep valid stored ids, assign the least-used palette token to new spaces.
 * Returns { colors, changed } without mutating `stored`. */
export function assignSpaceColors(spaces, stored) {
  const colors = stored && typeof stored === "object" && !Array.isArray(stored) ? { ...stored } : {};
  const ids = new Set((spaces ?? []).map((s) => s.id));
  let changed = false;
  for (const id of Object.keys(colors)) {
    if (!ids.has(id)) {
      delete colors[id];
      changed = true;
    }
  }
  const counts = new Map(SPACE_PALETTE.map((token) => [token, 0]));
  for (const color of Object.values(colors)) {
    if (typeof color === "string" && counts.has(color)) counts.set(color, counts.get(color) + 1);
  }
  for (const space of spaces ?? []) {
    if (colors[space.id]) continue;
    let token = DEFAULT_SPACE_COLOR;
    for (const [candidate, count] of counts) {
      if (count < counts.get(token)) token = candidate;
    }
    colors[space.id] = token;
    counts.set(token, (counts.get(token) ?? 0) + 1);
    changed = true;
  }
  return { colors, changed };
}

/** A space's color token or custom #rrggbb, resolved against the theme. */
export function spaceFill(theme, token) {
  if (typeof token === "string" && /^#[0-9a-f]{6}$/i.test(token)) return token;
  return theme?.[token ?? DEFAULT_SPACE_COLOR] ?? theme?.accent ?? DEFAULT_SPACE_COLOR;
}
