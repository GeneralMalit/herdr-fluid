# Changelog

## 1.0.0 — 2026-12-17

First packaged **herdr-fluid** release, forked from Herdr 0.1.21 (`3b155aa`).

### Highlights

- Standalone desktop app identity: `herdr-fluid.exe`, own icon, own AppUserModelID, Start menu shortcut, own window/menu labels, updates disabled and telemetry off.
- Single shipped layout (`herdr-fluid`) with folder-style sheet, sidebar inside the sheet, darker top chrome strip and no pane gaps.
- Fluid workspace shell: navigator sidebar with independently expandable spaces, nested tabs, attention panel (Needs you / Working / Done / Idle), context bar and per-pane header controls.
- Direct tab close instead of parking/archiving; closing a tab ends its terminals.
- Unified herdr-fluid Settings window with expanded Look / Panes and focus / Alerts / Window options and no upstream update or telemetry pages.
- Focused-pane dimming at 50% by default, with configurable animated fading and duration; clickable top-chrome focus handoff.
- Per-pane terminal zoom (`Ctrl +`, `Ctrl -`, `Ctrl 0`, `Ctrl` + wheel) and per-pane notepad scaling.
- Save/load workspace slots, "What are you working on?" first-run flow, curated command palette, pane/note search, attention queue and follow-attention.
- Fork-level `pane.arrange` modes: `tiled`, `columns`, `rows`, `master`, `off`; sticky master pane and automatic re-arrangement on split/close/adopt.
- Native **notion-md** Notion-style Markdown editor integrated through GPUI: multiple titled notes per space, notes library, `/` menu, formatting toolbar, live Markdown editing, to-dos, tables, code blocks, block `+` / drag-grip reorder, deletion parity, empty-block caret and scroll-anchor fixes.
- Vendored Ghostty and notion-md sources for reproducible fresh-clone builds; complete upstream attribution and license notices.
- Added Windows x64 release packaging plus `scripts/package-release.ps1`.

### Fixed since the initial fluid work

- Empty-block caret disappears at zero-width placeholder rows.
- Backspace/Delete at block boundaries and cross-block selections leave broken wrappers or fail to merge.
- Long top-level list edits jump scroll to the top due to virtual list replacement.
- Block gutter icons crop at fractional zoom due to pixel snapping; now vector paths scaling with zoom.
- Dragging a block copied a background box like a screenshot; now a lightweight text-only preview follows the pointer.
- Spaces collapsed whenever another space was selected; each space now toggles independently, with clearer indentation/hierarchy.
- Focused pane is easier to distinguish; unfocused dimming and animation are configurable.
- Legacy stock layouts are removed from the app home and hidden from the picker.
- Spaces can hold zero tabs: closing a space's last tab ends its terminals but keeps the space; use the sidebar **New tab** row, hover `+`, space context menu, or empty-space New tab button to create tabs in it.
- Release/install packaging preserves settings and removes the nested upstream git/submodule dependency for fresh builds.
