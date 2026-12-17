// Pure follow-attention decisions for the fluid-queue mod. No imports, no runtime APIs.

// At most one automatic promotion per tab in this window.
export const COOLDOWN_MS = 10000;

// Promotions to run now. `agents` is agents(); `prevStatus` maps address -> status at the
// last tick (missing = first sight); `followed` lists followed tab ids; `lastMaster` maps
// tab -> { address, at } for the pane last made master; `focusedBlockedTabs` lists tabs whose
// focused pane is blocked. Returns the promotions and the status map for the next tick.
export function decidePromotions({ agents, prevStatus, followed, lastMaster, focusedBlockedTabs, now }) {
  const promotions = [];
  const promoted = new Set();
  const next = {};
  for (const a of agents) {
    next[a.address] = a.status;
    if (a.status !== "blocked" || !followed.includes(a.tab)) continue;
    // Only a change into blocked counts: an agent already blocked, or first seen blocked,
    // is not news.
    const before = prevStatus[a.address];
    if (before === undefined || before === "blocked") continue;
    const last = lastMaster[a.tab];
    if (last?.address === a.address) continue;
    // Not now (the user is answering that tab's focused pane, another agent just took the main
    // spot, or the cooldown): keep the old status so the change still counts on a later tick.
    if (focusedBlockedTabs.includes(a.tab) || promoted.has(a.tab) || (last && now - last.at < COOLDOWN_MS)) {
      next[a.address] = before;
      continue;
    }
    promoted.add(a.tab);
    promotions.push({ tab: a.tab, address: a.address });
  }
  return { promotions, prevStatus: next };
}
