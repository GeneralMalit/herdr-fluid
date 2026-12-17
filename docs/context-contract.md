# herdr-fluid: context features contract (wave "remembers the why")

Rule for herdr-fluid: Herdr remembers the processes; herdr-fluid remembers the *why*.

Three features:
1. **Purpose per pane**: a one-line "what is this for?" stored per terminal; shown in the pane header, saved in slots, restored on load, asked by New agent.
2. **Auto-name from the thread**: an agent pane with no user name shows its thread title (cleaned terminal title) instead of the program name.
3. **Follow attention**: in a tab you opt in, the agent that turns "blocked" becomes the main (master) pane, without moving keyboard focus. Needs the fork.

## A. Purpose store (shared by CLI and mods)

File: `~/.herdr-fluid/purpose.json` (Windows: `%USERPROFILE%\.herdr-fluid\purpose.json`).

```json
{ "version": 1, "terminals": { "<terminal address>": { "text": "fix login bug", "at": "2026-12-14T10:00:00.000Z" } } }
```

- Key = the terminal address exactly as Herdr reports it (`props().terminal` in a header, `agents()[i].address`, `focused().terminal`, `tab.new` result `terminal`).
- `text`: trimmed, single line (newlines become spaces), max 120 chars (cut). Empty text = delete the key.
- `at`: ISO time of the last write. Writers drop entries whose `at` is older than 60 days.
- Missing/unparseable file = empty store. Writers rewrite the whole file.
- Mods write with `writeTextFile(path, text, expected)` (expected = the text they read, so a concurrent write fails instead of being lost; on failure re-read and retry once). The CLI writes via a temp file + rename.

## B. CLI additions (fluid/src/cli.ts, JSON on stdout as today)

- `launch ... --purpose <text>`: after `tab.new`, records the purpose for the new terminal (store A). `--name` stays supported.
- `purpose <terminal> [text]`: sets (or with no/empty text clears) a purpose; prints `{ "terminal": ..., "purpose": "..." | null }`.
- Save: every `SavePane` gains `purpose: string | null` (from store A by the pane's terminal). Save schema is version 2 (version 1 still loads); `validateSave` accepts a missing `purpose` (older saves) as null.
- Load (`--apply`): after a pane's new terminal exists, writes its saved purpose into store A for the new terminal address.

## C. Display name (feature 2), mods/_shared/naming.js

`displayName(p)` for a `panes()` entry:
1. `p.name` if set (user rename wins).
2. If `p.program?.agent` and `threadTitle(p.title)` is non-empty: that.
3. Otherwise the current rule: `(p.program?.agent || p.program?.shell) && p.program.name`, else `p.title`, else `p.program?.name`, else `"shell"`.

`threadTitle(title)`: strip a leading `π >` / `π>` prefix and any leading non-letter/digit glyphs and spaces (e.g. spinners, emoji, `⊡`, `✳`); trim; return "" if what is left is empty, equals the program name (case-insensitive), ends with `.exe`, or looks like a path (contains `\` or starts with `/` or `~`).

## D. Fork: sticky master (fork/herdr-app)

`pane.arrange {mode, tab?, master?}`:
- `master` (optional, only meaningful with `mode: "master"`): a pane id **or** a terminal address in that tab. Stored in the tab's document `rest` as `"arrange_master": "<pane id>"`.
- `mode: "master"` without `master`: stores the tab's currently focused pane as master (if any).
- `rearrange` in master mode uses the stored master if it is still a pane of the tab, else the focused pane (today's behaviour). Splits/closes no longer move the master around.
- Any other mode or `off` removes `arrange_master`.
- Unknown `master` (not a pane/terminal of that tab): command fails with an error, nothing changes.
- Never changes keyboard focus.

## E. Follow attention (mods/fluid-queue, after D)

- Palette: "Fluid: Follow attention in this tab" (runs `pane.arrange {mode:"master", tab}` and remembers the tab), "Fluid: Stop following attention" (forgets the tab; leaves the shape), "Fluid: Make this pane the main one" (`pane.arrange {mode:"master", master:<focused pane>}`).
- Every 2 s: for each agent in a followed tab whose status changed to `blocked` since the last tick, and that is not already master, run `pane.arrange {mode:"master", tab, master: <agent address>}`. At most one promotion per tab per 10 s. Skip while the focused pane in that tab is itself blocked (the user is answering it). Failures (stock Herdr without the fork) are swallowed once and turn following off with a notify.
