# herdr-fluid

<p>
  <img src="docs/assets/banner-1.0.svg" alt="herdr-fluid 1.0 — a fluid workspace for terminals, agents, and notes" width="100%">
</p>

<p>
  <img src="https://img.shields.io/badge/version-1.0.0-7cc7bb?style=flat-square" alt="version 1.0.0">
  <img src="https://img.shields.io/badge/Rust-2024-f26522?style=flat-square&logo=rust&logoColor=white" alt="Rust 2024">
  <img src="https://img.shields.io/badge/GPUI-native-7cc7bb?style=flat-square" alt="GPUI">
  <img src="https://img.shields.io/badge/QuickJS-mods-2f6f65?style=flat-square" alt="QuickJS mods">
  <img src="https://img.shields.io/badge/Bun-CLI-f9f1e6?style=flat-square&logo=bun&logoColor=black" alt="Bun CLI">
  <img src="https://img.shields.io/badge/license-Apache--2.0-4c6ef5?style=flat-square" alt="Apache-2.0">
  <a href="https://github.com/herdrdev/herdr-app"><img src="https://img.shields.io/badge/fork%20of-Herdr%200.1.21-8f9aa3?style=flat-square" alt="Fork of Herdr 0.1.21"></a>
</p>

**herdr-fluid** is a personal fork of [Herdr](https://github.com/herdrdev/herdr-app): a desktop workspace for terminals, coding agents, and the context you build around them. Herdr gives you spaces, tabs and panes; herdr-fluid adds a workspace that remembers the *why* — saveable context, a navigator that shows what needs you, focus-aware visual hierarchy, auto-arranging panes, and a **native Notion-style Markdown editor** built into the workspace so your notes live beside the work instead of in another window.

> Herdr remembers the processes. **herdr-fluid remembers the why.**

<p align="center">
  <img src="docs/assets/editor.png" alt="herdr-fluid with two omp agent panes stacked on the left and a Notion-style progress note on the right" width="96%">
</p>

<p align="center"><sub>Two omp agents working in stacked panes while a live Notion-style note tracks progress on the right — spaces, agents, and notes in one workspace.</sub></p>

---

## Why herdr-fluid?

Working with agents is not just about running more terminals. It is about keeping a mental map:

- which project is active, and what each pane is actually for;
- which agent needs a decision, and which one is still working;
- where the notes, plans and decisions live while the terminals run;
- what to keep open now, what to close for good, and what to save for later.

Terminal multiplexers optimize for *panes*. herdr-fluid optimizes for **context**. It keeps the low-level power of Herdr's terminal and agent engine, but replaces the shell around it with a visual workspace that is intentionally opinionated about focus, space, notes, and saved context.

### Core principles

1. **Context is the unit of work, not the tab.** Spaces are pieces of context. Tabs are live processes you close when they leave your head; saved workspaces are things you deliberately keep for later.
2. **The visual hierarchy should match attention.** The active pane is bright and focused; other panes dim with an optional animated fade. The sidebar separates spaces, tabs and agents at a glance.
3. **The workspace should be fluid.** Panes can arrange themselves as a grid, columns, rows, or a sticky master layout; splits and closes keep the shape instead of producing thinner and thinner slices.
4. **Notes belong where you work.** A native Notion-style Markdown editor lets you write and edit structured notes in the workspace while agents run beside them.
5. **Nothing should get in the way of the work.** No configuration maze, no stock-update nags, no telemetry, no archive-vs-close ceremony, and no panes dedicated to filling in "purpose" metadata.

---

## What is inside?

herdr-fluid is a complete standalone application with a small mod and CLI layer around its fork of the Herdr engine.

<p align="center">
  <img src="docs/assets/stack.svg" alt="herdr-fluid architecture: desktop shell, fluid mod layer, Bun CLI, notion-md, and the upstream Herdr engine" width="96%">
</p>

| Layer | What it does | Where |
|---|---|---|
| **Desktop shell** | Window and focus behavior, pane zoom, focus-dimming animation, pane arrangement, native `MarkdownEditor` hosting, app identity and packaging | `fork/herdr-app/src/`, `fork/herdr-app/crates/herdr-shell/` |
| **Fluid mod layer** | Sidebar, context bar, command palette, settings, search, welcome flow, attention queue, saves/loads, notes library, pane controls | `mods/fluid-*`, `mods/_shared/` |
| **herdr-fluid CLI** | Save/load slots, workspace search, notes and agent-thread lookup, launcher helpers, scratch-instance testing | `fluid/` |
| **notion-md native editor** | Notion-style Markdown model, GPUI `EditorView`, block controls, selection, slash commands, tables, to-dos and live editing | `fork/herdr-app/vendor/notion-md/` |
| **Herdr engine** | Spaces, tabs, terminal panes, `herdr-core` protocol, GPUI/ghostty terminal rendering and the mod runtime | `fork/herdr-app/` (fork of `herdrdev/herdr-app`) |

---

## Feature tour

### 1. The workspace shell

- **Folder-style layout.** The sidebar lives inside the sheet; work panes sit inside the workspace area. A darker top chrome strip with a separating rule gives the application chrome a clear identity separate from the canvas.
- **One layout: `herdr-fluid`.** The stock Herdr layouts (`main`, `terminals`, `win98`) are not installed or offered. Settings and the layout picker show only herdr-fluid.
- **Vertical navigator sidebar.** Spaces are color-marked; clicking a space expands or collapses it independently of every other space. Tabs appear nested under their space with clear hierarchy, hover actions and a compact list.
- **Context bar.** Replaces the stock tab strip with a space › tab breadcrumb, current tab actions, New terminal / New agent / Notepad icons and window controls.
- **Tabs in any space.** Use the **New tab** row under an open space, the `+` on a hovered space row, right-click a space → **New tab**, or the context-bar `+` menu to add a tab to any space. Spaces can hold zero tabs: closing the last tab leaves the space selected with an empty-workspace New tab prompt.
- **Close, don't archive.** Closing a tab directly ends the tab and its terminals. There is no "park"/archive tab flow in the way — if you want to keep context, save the workspace; if you want it gone, close it.
- **Per-pane header controls.** Split right, split down, zoom and close sit on the top-right of each pane header instead of being duplicated on the global top bar.
- **Attention panel.** The sidebar groups agents into **Needs you**, **Working**, **Done**, and **Idle** (idle folds by default), with jump-to-agent and hover actions.
- **Clickable focus handoff.** Clicking the top chrome clears terminal pane focus and focuses the window; clicking a terminal focuses that pane again. Zoom commands follow whichever is focused.

### 2. A native Notion-style Markdown editor (the centerpiece)

Herdr's stock notepad is a plain text box. herdr-fluid replaces it with **notion-md**: a native GPUI Rust editor and renderer with a Notion-style editing model, built directly into the workspace.

This is not a separate Markdown preview window and it is not a browser webview. The editor is a first-class pane in herdr-fluid, and Markdown remains the source of truth on disk.

What you can do:

- **Write live Markdown.** Type `#` for headings, `-` for lists, `[]` for to-dos, `>` for quotes, or use the `/` block menu. The document re-renders in place while you edit — no manual render step.
- **Edit rich blocks.** Headings, bold/italic/strikethrough, inline code, code blocks, quotes, ordered and unordered lists, to-dos, tables, links, images and inline math.
- **Format from a selection.** Select text to open the floating formatting toolbar.
- **Move blocks like Notion.** Every movable block (including individual list items) has a gutter with a **`+`** control and a **block grip**. Drag the grip to reorder the block; a lightweight text-only preview follows the pointer, and the block lands in its new position on release.
- **Backspace/Delete like an editor.** Block-boundary deletion merges and lifts blocks instead of leaving broken empty wrappers; selection deletion cleans up emptied containers; tables keep their structure.
- **Stay visible at every zoom.** Block controls scale with the editor zoom instead of cropping or staying fixed-size, and the caret remains visible in empty blocks.
- **Titles and multiple notes.** Each note is a page with a user-set title and a Markdown body. You can create as many notes per space as you want; the notes library lets you filter, open and delete them. Titles and bodies are independent of any one space, so a note can be opened wherever you need it.
- **Notes are files.** Notes are stored as Markdown under `~/.herdr-fluid/notes/` with an `index.json`, and are searchable and included in workspace saves.

Open the editor from the **Notepad** icon in the context bar (left-click starts a new note in the current space and focuses its title; right-click opens the notes library), from the palette (**New note**, **Notes…**), or by opening any existing note pane.

The native editor lives in `fork/herdr-app/vendor/notion-md/` (the `notion-md` Rust crate + GPUI front end). The fork patches `gpui` to the same `gpui-pre` engine through `vendor/gpui-compat` and exposes `MarkdownEditorState` / `MarkdownEditor` to herdr-fluid mods. Visual and editing fixes made while integrating it remain part of that vendored crate, so the notion-md project gets the same improvements.

### 3. Workspace continuity

- **Save workspace / Load workspace.** Save the current workspace (spaces, tabs, splits, folders, running programs, agent thread ids and note panes) to a named JSON slot under `~/.herdr-fluid/saves/`. Loading adds spaces, tabs and panes; it never closes existing work. Agent panes started from the launcher resume their omp thread with `--resume <id>`.
- **Save and load are visible.** Use the sidebar footer icons, Settings → **Save & load**, or palette commands **Save workspace…** / **Load workspace…**.
- **First-run flow.** "What are you working on?" asks for a task and folder, then starts a shell workspace or an installed agent in a new space named after the task.
- **Search every pane and note.** One search reaches pane content and titles, thread text, screens, and Markdown notes.
- **Attention queue.** Jump to the next agent that needs you, snooze the oldest, or configure the attention behavior from Settings.

### 4. Pane behavior and auto-arrange

- **Per-pane terminal zoom.** When a terminal pane has focus, `Ctrl +`, `Ctrl -`, and `Ctrl 0` change only that pane's zoom (0.5×–3.0×). `Ctrl` + mouse wheel over a terminal also zooms that pane. With the window focused instead of a pane, the same commands zoom the whole app.
- **Focused pane dimming.** Unfocused panes are dimmed (50% by default) so the active pane is immediately clear. Dimming can be animated with a configurable fade duration (160 ms default, 0–1000 ms) and disabled entirely in Settings.
- **`pane.arrange`.** In a tab, choose `tiled`, `columns`, `rows`, `master`, or `off`. The mode is stored with the tab, and every split, close and adopted terminal re-arranges to keep even sizes. `master` keeps a chosen pane (or terminal address) first across splits and closes.
- **Follow attention.** Keep an agent that turns **Needs you** as the main pane in its tab; keyboard focus stays where you left it.

### 5. One unified Settings window

Open Settings with the gear in the sidebar footer, `Ctrl+,`, the palette, or right-clicking the attention pill. Changes apply immediately. There is no Herdr update, machine, or telemetry page.

Sections include:

- **Look** — layouts (only `herdr-fluid`), theme, fonts, **Panes and focus** (dim unfocused panes, animate dimming, focus fade duration, terminal scrollbars, copy on select, clipboard writes, terminal ligatures, right-to-left text, bold weight, minimum contrast).
- **Alerts** — notification delivery (in-app or system) and privacy/usage toggle.
- **Panes** — per-pane behavior and header controls.
- **New agent** — launcher defaults.
- **Tab bar** — context-bar controls and optional Files/Changes buttons.
- **Notepad** — notes behavior.
- **Save & load** — workspace slots.
- **Window** — window behavior.

Every fluid-specific setting has a schema entry in `mods/_shared/settings.js`, so adding a row to the schema makes it appear in Settings automatically. Fluid settings live in the shared store (`shared("fluid.settings")`) and store only values that differ from defaults.

### 6. Visual system

- `themes/herdr-fluid.json` — dark Graphite-inspired terminal palette with a teal accent and cooler chrome.
- `themes/fluid-paper.json` — light variant.
- IBM Plex Sans bundled in `mods/fluid-chrome/fonts/`.
- One Lucide-style icon set under `mods/fluid-chrome/`.
- Flat, quiet surfaces: sentence-case labels, no card grids in the workspace, and a shared style module (`mods/_shared/style.js`) so mods stay visually consistent.

---

## Installation

### Option A — Windows x64 release package

The 1.0 release ships a Windows x64 package on the GitHub Releases page:

1. Download **`herdr-fluid-1.0.0-windows-x64.zip`** from [Releases](https://github.com/GeneralMalit/herdr-fluid/releases/latest).
2. Extract the zip to a folder you want to keep, for example `%LOCALAPPDATA%\Programs\herdr-fluid-1.0.0`.
3. Open PowerShell in that folder as your user and run:

   ```powershell
   .\scripts\install-app.ps1
   ```

   This installs `herdr-fluid.exe` to `%LOCALAPPDATA%\Programs\herdr-fluid`, creates a Start menu shortcut pinned to herdr-fluid's own AppUserModelID, installs the `herdr-fluid` layout, themes and fluid mods, and writes standalone defaults (updates off, telemetry off, `Ctrl+,` opens fluid Settings).

4. Launch **herdr-fluid** from the Start menu. If you are upgrading from a running old build, quit the old window first so the new executable loads.

*Uninstall:* run `.\scripts\install-app.ps1 -Uninstall` from the extracted package, or remove `%LOCALAPPDATA%\Programs\herdr-fluid` and the Start menu shortcut. Your settings, notes and saves stay in the app home until you delete them.

> **Herdr core:** herdr-fluid uses the same `herdr-core` terminal/session backend that Herdr installs and manages. If the app's setup flow asks for a core, let it install one (or keep an existing Herdr install on the machine). You do not need to run stock Herdr to use herdr-fluid.

> **Shared home:** herdr-fluid intentionally shares `~/.config/herdr-app` with upstream Herdr so settings, mods and spaces can carry over. Run only one of Herdr / herdr-fluid at a time. Files that belong to upstream Herdr are left in place; only the stock layout files and stock-only UI surfaces are hidden/removed by herdr-fluid's installer.

### Option B — Build from source

#### Windows prerequisites

- Windows x64
- Rust stable toolchain (the workspace uses Rust edition 2024)
- [Zig 0.16](https://ziglang.org/download/) (the fork's `fork/env.sh` / `scripts/build-app.ps1` can use a local `tools\zig-*` folder)
- `libclang` for `bindgen` (again, `tools\pylibclang\clang\native` is picked up automatically if present)
- [Bun](https://bun.sh/) for the `fluid/` CLI and tests

```powershell
git clone https://github.com/GeneralMalit/herdr-fluid.git
cd herdr-fluid

# Build and stage: fork app -> dist\herdr-fluid\herdr-fluid.exe
.\scripts\build-app.ps1

# Install to %LOCALAPPDATA%\Programs\herdr-fluid + Start menu + layouts/mods
.\scripts\install-app.ps1
```

To build only the fluid mod/layout layer against an existing Herdr home:

```powershell
.\scripts\install.ps1
```

#### macOS / Linux

The fork source inherits Herdr's cross-platform Rust/GPUI structure and the desktop shell code retains the upstream platform modules. The 1.0 release artifact in this repository is packaged for Windows; macOS/Linux builds require the upstream Herdr platform prerequisites and are not prebuilt here. Upstream build guidance is in `fork/herdr-app/README.md` and `fork/herdr-app/justfile`.

#### Tests

```powershell
# From the repository root
bun test mods        # fluid mod unit tests
cd fluid; bun test   # CLI / save-load / notes tests

# Rust fork tests (set Zig + LIBCLANG_PATH first, or use fork/env.sh on bash)
cd fork\herdr-app
cargo test --release --bin herdr-app -- arrange model:: mirror:: layout:: window:: commands::
```

The `fork/herdr-app` source is a complete fork: its `vendor/ghostty` and `vendor/notion-md` trees are vendored so a fresh clone does not need submodule initialization.

---

## What changed from Herdr?

herdr-fluid starts from upstream **Herdr 0.1.21** (`herdrdev/herdr-app` at commit `3b155aa`) and keeps its terminal/agent/session core. The user-facing product, packaging and workspace logic are changed substantially.

### Identity and standalone packaging

- Own executable `herdr-fluid.exe`, own icon assets (`assets/icons/herdr-fluid.ico` / `.svg`), own window title and process AppUserModelID (`dev.herdr.fluid`).
- Own macOS menu labels and app identity when built as the fluid binary.
- Upstream self-updates are disabled in this build; telemetry defaults off.
- Installer for Windows creates a dedicated Start menu shortcut and updates taskbar pins that launch `herdr-fluid.exe` to the same AUMID.
- One shipped layout only: `herdr-fluid`. Legacy stock layout files are removed from the shared home by `scripts/install.ps1`; the app filters stock layout names from the layout list.
- `fluid/` CLI and scripts are versioned with the app; `package.json` and the staged app identify as herdr-fluid.

### Fork source changes (`fork/herdr-app/`)

| Area | Change |
|---|---|
| `src/arrange.rs` (new) + `src/model.rs` | `pane.arrange` modes (`tiled`, `columns`, `rows`, `master`, `off`), sticky master pane, automatic re-arrangement on split/close/adopt |
| `src/terminal.rs` | Per-pane zoom (0.5×–3.0×) with Ctrl +/-/0 and Ctrl+wheel, zoom-aware cell metrics, padding, glyph shaping and painting |
| `src/settings.rs` | Unfocused pane dim override (`unfocused_dim`), focus dim animation toggle (`unfocused_dim_animate`) and duration (`unfocused_dim_animation_ms`), extra terminal/focus options |
| `src/window.rs` | Focus routing for zoom, animated pane dim interpolation, pane header controls and focus-aware chrome, stock layout filtering, native app settings integration |
| `src/main.rs`, `src/setup.rs`, `src/macos.rs`, `src/update.rs` | herdr-fluid executable identity, AUMID/window IDs/titles, menu labels, updates disabled |
| `src/commands.rs`, `src/mirror.rs` | `pane.arrange` command and synced document state |
| `defaults/frame/palette/main.js` | Curated herdr-fluid command palette with a **Fluid** group and no stock Herdr update/worktree machine noise |
| `crates/herdr-shell/src/entities.rs`, `spec.rs`, `materialize/...`, `engine/quickjs/...` | Retained `MarkdownEditorState` / `MarkdownEditor` entities and QuickJS binding for the native editor |
| `vendor/gpui-compat/` | Maps `gpui 0.3.0` to the fork's `gpui-pre` for notion-md |
| `vendor/notion-md/` | Vendored notion-md Rust crates (MIT) integrated as the native notepad editor |
| `vendor/ghostty/` | Vendored Ghostty source pinned by upstream, so the fork is buildable without submodule setup |
| `assets/icons/herdr-fluid.*`, `build.rs` | Fluid icon packaging and Windows resource metadata |

### Fluid mod and CLI layer (repository root)

- `layouts/herdr-fluid.json` — folder-style sheet layout, darker chrome strip, sidebar inside the sheet, no pane gaps.
- `mods/fluid-*` — sidebar, context bar, welcome flow, launcher, search, save/load, settings, attention queue, pane header, notepad/notes library, command palette entries.
- `mods/_shared/*` — shared style helpers, attention/naming logic, tabs, picklists, settings schema, notes helpers and tests.
- `fluid/` — Bun/TypeScript CLI and tested logic for saves/loads, notes, search, launch and scratch-instance tests.
- `themes/` — herdr-fluid dark and light themes; bundled IBM Plex Sans fonts and icon set.

### Notion-style Markdown editor changes

The native editor is vendored from `notion-md` and improved during integration. Fixes remain in the vendored crate:

- Markdown headings use semibold typography with paragraph padding instead of margin-based spacing so rows do not collide.
- Task items use painted rounded checkboxes instead of Unicode glyphs; checked and unchecked rows align in one column.
- Nested/top-level list indentation is normalized so lists align with headings and paragraphs.
- Block gutter controls (`+` and drag grip) scale with editor zoom and draw as vector paths (no device-pixel snapping/cropping).
- Blocks can be reordered by dragging the grip, with a lightweight text-only preview following the pointer; list items can be reordered individually.
- Block deletion and range deletion match ProseMirror's base-keymap behavior: boundary merging, empty-container cleanup, table-aware deletion, and emoji/grapheme-safe inline deletion.
- Caret geometry works inside empty blocks (zero-width placeholder rows) so the caret remains visible and blinks.
- Editing inside a long top-level list preserves the scroll anchor instead of jumping back to the top.
- Note title and body share the same reading column, and notes support multiple titled pages per space.

### Kept intentionally compatible with Herdr

- Shared app home (`~/.config/herdr-app`), `herdr-core` backend, settings keys, mod runtime, GPUI/QuickJS stack, and upstream file paths used by tests and tooling.
- Upstream README, license, source headers and `THIRD-PARTY-NOTICES` are preserved under `fork/herdr-app/` to keep attribution clear.

---

## Configuration and data locations

| Thing | Location |
|---|---|
| App home (settings, layouts, themes, mods) | `~/.config/herdr-app` (override with `HERDR_APP_HOME`) |
| Fluid settings values | `shared.json` under `shared("fluid.settings")`; defaults live in `mods/_shared/settings.js` |
| Themes | `themes/herdr-fluid.json`, `themes/fluid-paper.json` |
| Layouts | `layouts/herdr-fluid.json` |
| Notes | `~/.herdr-fluid/notes/` + `index.json` |
| Workspace saves | `~/.herdr-fluid/saves/*.json` |
| Fluid CLI home pointer | `~/.herdr-fluid/cli.json` |
| Fluid surface settings | `mods/_shared/settings.js` (schema drives the Settings window) |

### Useful CLI commands

From `fluid/`:

```powershell
bun run src/cli.ts slots
bun run src/cli.ts save <name>
bun run src/cli.ts load <name> [--apply] [--spaces 1,3] [--restore]
bun run src/cli.ts search <query>
bun run src/cli.ts launch --argv-json '["omp"]' [--folder D:\x] [--name x] [--new-space]
```

The app's control CLI (run from `herdr-fluid.exe` or the upstream-compatible `herdr-app` binary) exposes `ls`, `status`, `commands`, `do <command>`, and `shot [file.png]`. `load --apply` against a live instance requires explicit `--live` or a scratch instance (`HERDR_APP_HOME` and `HC_SESSION` both set to scratch values). See `docs/context-contract.md` for the context-feature contract and `fluid/scripts/scratch.ps1` for isolated test instances.

---

## Repository layout

```text
herdr-fluid/
├─ layouts/
│  └─ herdr-fluid.json            # the only shipped layout
├─ themes/
│  ├─ herdr-fluid.json            # dark theme
│  └─ fluid-paper.json            # light theme
├─ mods/
│  ├─ _shared/                    # style, settings schema, attention, naming, notes helpers
│  └─ fluid-*/                    # chrome, sidebar, tabs, pane, settings, save, load, search, ...
├─ fluid/                         # Bun/TypeScript CLI, tests and scratch scripts
├─ scripts/                       # Windows build / install / release packaging
├─ docs/
│  ├─ context-contract.md
│  └─ assets/                     # README banner, architecture diagram, screenshots
├─ fork/
│  └─ herdr-app/                  # upstream Herdr 0.1.21 fork source
│     ├─ src/                     # arrange, terminal zoom, focus dim, app identity, window
│     ├─ crates/herdr-shell/      # QuickJS mod runtime + MarkdownEditor entity
│     ├─ vendor/
│     │  ├─ notion-md/            # vendored notion-md Rust crates
│     │  ├─ gpui-compat/          # gpui 0.3.0 -> gpui-pre adapter
│     │  └─ ghostty/              # vendored Ghostty source
│     └─ defaults/                # embedded defaults/frame/mods/icons
├─ LICENSE                        # Apache-2.0 (fork + upstream Herdr)
├─ NOTICE                         # upstream Herdr attribution
├─ THIRD-PARTY-NOTICES            # upstream third-party bundle
└─ README.md
```

---

## License and credits

- **Herdr** — this project is a fork of [herdrdev/herdr-app](https://github.com/herdrdev/herdr-app), licensed under Apache-2.0. The fork is based on Herdr 0.1.21 (`3b155aa`). Herdr's terminal/agent core, GPUI shell, mod runtime and design are the foundation of this app. Upstream license and third-party notices are preserved in `fork/herdr-app/LICENSE`, `fork/herdr-app/THIRD-PARTY-NOTICES` and `fork/herdr-app/licenses/`.
- **herdr-fluid changes** — released under the Apache License 2.0; see [LICENSE](LICENSE) and [NOTICE](NOTICE).
- **notion-md** — the native Rust/GPUI Markdown editor and renderer vendored under `fork/herdr-app/vendor/notion-md/` is MIT-licensed per its Cargo manifests.
- **Ghostty** — terminal source vendored under `fork/herdr-app/vendor/ghostty/` under its own license; other third-party crates are listed in [THIRD-PARTY-NOTICES](THIRD-PARTY-NOTICES).

Issues and improvements for the fork are welcome in this repository. For the upstream terminal/agent engine, please also credit and check [Herdr](https://github.com/herdrdev/herdr-app).

---

## 1.0 roadmap status

- [x] Own identity, icon, installer, Windows package, single `herdr-fluid` layout and standalone defaults.
- [x] Folder layout with sidebar inside the sheet; darker top chrome strip; no pane gaps.
- [x] Vertical navigator sidebar, independently expandable spaces, tabs nested under spaces, attention panel.
- [x] Context bar, per-pane header controls, direct tab close (no archive/park flow).
- [x] Unified herdr-fluid Settings window with configurable Look, Panes and focus, alerts, tab bar, notepad, save/load and window options.
- [x] Focus-aware pane dimming with configurable easing duration and animated transitions.
- [x] Per-pane terminal zoom and per-pane notepad scaling.
- [x] Save/load workspace slots, first-run "What are you working on?", curated palette, global search and notes search.
- [x] Auto-arrange modes (`pane.arrange`), sticky master, follow-attention.
- [x] Native notion-md Notion-style Markdown editor, multiple titled notes per space, block handles/reorder, editing parity fixes and scroll-anchor preservation.
- [ ] Future: richer digest/history surfaces, live task objects, shelf drag/arrange improvements, additional platform packages.
