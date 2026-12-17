// Pure attention-queue logic for the fluid-queue mod. No imports, no runtime APIs.

const rank = (status) => (status === "blocked" ? 0 : 1);

// Agents that need the user (blocked) or finished (done) and are not snoozed.
// Blocked before done, then oldest change first. Returns a new array. `done: false` leaves out
// the finished agents: only blocked ones count.
export function pending(agents, snoozed, now, { done = true } = {}) {
  return agents
    .filter((a) => (a.status === "blocked" || (done && a.status === "done")) && !(snoozed[a.address] > now))
    .sort((x, y) => rank(x.status) - rank(y.status) || x.seq - y.seq);
}

// First queued agent that is not the focused terminal, or null.
export function nextTarget(queue, focusedTerminal) {
  return queue.find((a) => a.address !== focusedTerminal) ?? null;
}

// New snooze map: unexpired entries kept, `address` snoozed for `minutes` from `now`.
export function snooze(snoozed, address, minutes, now) {
  const next = {};
  for (const key of Object.keys(snoozed)) {
    if (snoozed[key] > now) next[key] = snoozed[key];
  }
  next[address] = now + minutes * 60000;
  return next;
}

export function summary(queue) {
  let blocked = 0;
  let done = 0;
  for (const a of queue) {
    if (a.status === "blocked") blocked++;
    else if (a.status === "done") done++;
  }
  const parts = [];
  if (blocked > 0) parts.push(`${blocked} need you`);
  if (done > 0) parts.push(`${done} done`);
  return { blocked, done, text: parts.join(" \u00b7 ") };
}

// The pill's snooze button: "30m" under an hour, "1h" and "2h" on the hour.
export function snoozeLabel(minutes) {
  return minutes % 60 === 0 ? `snooze ${minutes / 60}h` : `snooze ${minutes}m`;
}

// Display name: pane name, then the thread title, then title, then program name, then address.
export function nameOf(a, _legacy, thread = "") {
  return a.pane_name || thread || a.title || a.program?.name || a.address;
}
