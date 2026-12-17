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

**herdr-fluid** is a personal fork of [Herdr](https://github.com/herdrdev/herdr-app). Herdr provides spaces, tabs, panes, and the terminal and agent engine. herdr-fluid changes the shell around that engine. It adds saved context, an attention panel, focus-aware dimming, automatic pane arrangement, and a **native Notion-style Markdown editor** that runs inside the workspace.

Use one workspace for terminals, agents, and notes. Do not move between a terminal and a separate notes window.

> Herdr tracks processes. **herdr-fluid tracks context.**

<p align="center">
  <img src="docs/assets/editor.png" alt="herdr-fluid with two omp agent panes stacked on the left and a Notion-style progress note on the right" width="96%">
</p>

<p align="center"><sub>Two omp agents work in stacked panes. A live Notion-style note tracks progress on the right. Spaces, agents, and notes stay in one workspace.</sub></p>

---

## Purpose

Agent work needs more than many terminals. You must keep a mental model of the work:

- which project is active, and what each pane does;
- which agent needs a decision, and which agent is still working;
- where the plans, notes, and decisions are while the terminals run;
- what to keep open, what to close, and what to save for later.

Terminal multiplexers focus on panes. herdr-fluid focuses on **context**. It keeps the terminal and agent engine from Herdr. It replaces the interface around that engine with a workspace that gives clear roles to focus, space, notes, and saved context.

### Core principles

1. **Context is the unit of work.** A space holds one context. A tab holds a live process. Close a tab when you no longer need its process. Save a workspace when you want to keep its context for later.
2. **Focus must be visible.** The focused pane is bright. Unfocused panes are dim. You can animate the dim change, change its duration, or turn it off.
3. **Panes must keep a useful shape.** Use tiled, columns, rows, or master arrangement. Each split, close, or new terminal keeps pane sizes balanced.
4. **Notes stay beside the work.** The Markdown editor is a native pane. You can write and edit structured notes while agents run.
5. **Unneeded steps stay out.** herdr-fluid has no self-update page, no telemetry by default, no archive tab flow, and no required purpose field.

---

## What is inside?

herdr-fluid is a standalone application. It has a small mod and CLI layer around its fork of the Herdr engine.

<p align="center">
  <img src="docs/assets/stack.svg" alt="herdr-fluid architecture: desktop shell, fluid mod layer, Bun CLI, notion-md, and the upstream Herdr engine" width="96%">
</p>

| Layer | Function | Location |
|---|---|---|
| **Desktop shell** | Window and focus behavior, pane zoom, focus dimming animation, pane arrangement, native `MarkdownEditor` host, app identity, and packaging | `fork/herdr-app/src/`, `fork/herdr-app/crates/herdr-shell/` |
| **Fluid mod layer** | Sidebar, context bar, command palette, settings, search, welcome flow, attention queue, save and load, notes library, and pane controls | `mods/fluid-*`, `mods/_shared/` |
| **herdr-fluid CLI** | Save and load slots, workspace search, note and agent thread lookup, launcher helpers, and scratch-instance tests | `fluid/` |
| **notion-md native editor** | Notion-style Markdown model, GPUI `EditorView`, block controls, selection, slash commands, tables, to-dos, and live editing | `fork/herdr-app/vendor/notion-md/` |
| **Herdr engine** | Spaces, tabs, terminal panes, `herdr-core` protocol, GPUI and Ghostty terminal rendering, and the mod runtime | `fork/herdr-app/` (fork of `herdrdev/herdr-app`) |

---

## Features

### 1. Workspace shell

- **Folder-style layout.** The sidebar sits inside the sheet. Work panes sit inside the workspace area. A dark top chrome strip has a separator rule. The rule makes the application chrome distinct from the canvas.
- **One layout: `herdr-fluid`.** Only `herdr-fluid` is installed and offered. The stock Herdr layouts (`main`, `terminals`, and `win98`) are removed. Settings and the layout picker show only `herdr-fluid`.
- **Vertical sidebar.** Spaces have color marks. Click a space to expand or collapse it. Each space opens and closes independently. Tabs sit under their space with a clear indent, hover actions, and a compact list.
- **Context bar.** The context bar replaces the stock tab strip. It shows a `space › tab` breadcrumb, tab actions, New terminal, New agent, and Notepad icons, and window controls.
- **Add tabs to a space.** Use the `+` on a hovered space row, right-click a space and select **New tab**, or use the `+` menu in the context bar. A space can have zero tabs. When you close the last tab, the space stays selected and shows an empty-workspace prompt with **New tab**.
- **Close tabs.** **Close tab** ends the tab and its terminals immediately. herdr-fluid has no park or archive tab action. To keep context for later, save the workspace.
- **Pane header controls.** Each pane header has split right, split down, zoom, and close controls. These controls are not on the global top bar.
- **Attention panel.** The sidebar groups agents as **Needs you**, **Working**, **Done**, and **Idle**. The Idle group starts folded. Each row jumps to the agent or acts on hover.
- **Focus handoff.** Click the top chrome to clear terminal pane focus and focus the window. Click a terminal pane to focus that pane. Zoom commands use the focused target.

### 2. Native Notion-style Markdown editor

herdr-fluid replaces the stock notepad with a native editor named **notion-md**. The editor is a GPUI Rust component. It runs in a pane. It does not use a webview or a separate Markdown preview window. Markdown files remain the source of truth on disk.

What you can do:

- **Write live Markdown.** Type `#` for a heading, `-` for a list, `[]` for a to-do, and `>` for a quote. Type `/` to open the block menu. The document renders in place while you edit. You do not run a render command.
- **Edit rich blocks.** Use headings, bold, italic, strikethrough, inline code, code blocks, quotes, ordered lists, unordered lists, to-dos, tables, links, images, and inline math.
- **Format a selection.** Select text to open the floating formatting toolbar.
- **Move blocks.** Each movable block has a gutter control. The gutter has a `+` control and a block grip. The grip has six dots. Drag the grip to move the block. A text-only preview follows the pointer. The block moves to the new position on release. You can move list items one at a time.
- **Delete blocks.** Backspace and Delete at a block boundary merge or lift blocks. Range deletion removes empty containers. Table deletion keeps the table structure.
- **Keep the caret visible.** The caret blinks in empty blocks. The caret stays inside the visible area after edits and navigation. Edits inside a long list do not jump the view to the top.
- **Zoom and scale.** When the notepad has focus, `Ctrl +`, `Ctrl -`, and `Ctrl 0` change the notepad zoom. The editor scales text, headings, spacing, and gutter controls together. Controls do not crop at small zoom.
- **Use multiple notes.** Each note has a title and a Markdown body. You can create multiple notes in one space. The notes library filters, opens, and deletes notes. A note is not tied to one space.
- **Store notes as files.** Notes are Markdown files under `~/.herdr-fluid/notes/`. An `index.json` file tracks the notes. Search includes notes. Workspace saves include notes.
- **Open the editor.** Left-click the Notepad icon in the context bar to start a new note in the current space and focus the title. Right-click the icon to open the notes library. Use palette commands **New note** and **Notes…**, or open an existing note pane.

The native editor is in `fork/herdr-app/vendor/notion-md/`. The fork maps `gpui` to `gpui-pre` through `vendor/gpui-compat`. It exposes `MarkdownEditorState` and `MarkdownEditor` to mods. The fixes made during integration remain in the vendored crate.

### 3. Workspace continuity

- **Save and load workspaces.** Save the current workspace to a named JSON slot under `~/.herdr-fluid/saves/`. The save includes spaces, tabs, splits, folders, running programs, agent thread IDs, and note panes. Load adds spaces, tabs, and panes. Load does not close existing work. An agent pane started from the launcher resumes its omp thread with `--resume <id>`.
- **Save and load are visible.** Use the sidebar footer icons, Settings → **Save & load**, or palette commands **Save workspace…** and **Load workspace…**.
- **First-run flow.** The **What are you working on?** prompt asks for a task and a folder. Then it starts a shell workspace or an installed agent in a new space named after the task.
- **Search every pane and note.** One search covers pane content and titles, thread text, screens, and Markdown notes.
- **Attention queue.** Jump to the next agent that needs you, snooze the oldest agent, or configure attention behavior in Settings.

### 4. Pane behavior and arrangement

- **Per-pane terminal zoom.** When a terminal pane has focus, `Ctrl +`, `Ctrl -`, and `Ctrl 0` change only that pane. The range is 0.5× to 3.0×. `Ctrl` + mouse wheel over a terminal also zooms that pane. When the window has focus, the same commands zoom the whole app.
- **Focused pane dimming.** Unfocused panes are dimmed. The default is 50%. You can change the dim level in Settings. You can also enable or disable the dim animation and set the fade duration. The default duration is 160 ms. The range is 0 to 1000 ms.
- **`pane.arrange`.** In a tab, select `tiled`, `columns`, `rows`, `master`, or `off`. The tab stores the mode. Each split, close, or new terminal re-arranges panes to keep even sizes. `master` keeps a selected pane or terminal address first across splits and closes.
- **Follow attention.** Keep an agent that turns **Needs you** as the main pane in its tab. Keyboard focus stays where you left it.

### 5. Settings window

Open Settings with the sidebar footer gear, `Ctrl+,`, the palette, or a right-click on the attention pill. Changes apply immediately. There is no Herdr update, machine, or telemetry page.

Sections:

- **Look** — layouts (only `herdr-fluid`), theme, fonts, and **Panes and focus** (dim unfocused panes, animate dimming, focus fade duration, terminal scrollbars, copy on select, clipboard writes, terminal ligatures, right-to-left text, bold weight, and minimum contrast).
- **Alerts** — notification delivery (in-app or system) and the privacy/usage toggle.
- **Panes** — per-pane behavior and header controls.
- **New agent** — launcher defaults.
- **Tab bar** — context-bar controls and optional Files and Changes buttons.
- **Notepad** — note behavior.
- **Save & load** — workspace slots.
- **Window** — window behavior.

Each fluid-specific setting has a schema entry in `mods/_shared/settings.js`. Add a row to the schema and the row appears in Settings. Fluid settings use the shared store (`shared("fluid.settings")`). The store saves only values that differ from defaults.

### 6. Visual system

- `themes/herdr-fluid.json` — dark Graphite terminal palette with a teal accent and cooler chrome.
- `themes/fluid-paper.json` — light theme.
- IBM Plex Sans is bundled in `mods/fluid-chrome/fonts/`.
- One Lucide-style icon set is in `mods/fluid-chrome/`.
- Surfaces are flat and quiet. Labels use sentence case. The workspace does not use card grids. A shared style module (`mods/_shared/style.js`) keeps mods visually consistent.

---

## Installation

### Option A — Windows x64 release package

The 1.0 release has a Windows x64 package on the GitHub Releases page.

1. Download **`herdr-fluid-1.0.0-windows-x64.zip`** from [Releases](https://github.com/GeneralMalit/herdr-fluid/releases/latest).
2. Extract the zip to a folder you want to keep. For example, use `%LOCALAPPDATA%\Programs\herdr-fluid-1.0.0`.
3. Open PowerShell in that folder as your user. Run:

   ```powershell
   .\scripts\install-app.ps1
   ```

   The script installs `herdr-fluid.exe` to `%LOCALAPPDATA%\Programs\herdr-fluid`. It creates a Start menu shortcut with herdr-fluid's own AppUserModelID. It installs the `herdr-fluid` layout, themes, and fluid mods. It also writes standalone defaults: updates off, telemetry off, and `Ctrl+,` opens fluid Settings.

4. Launch **herdr-fluid** from the Start menu. If an old build is running, quit it first. Then the new executable can load.

To uninstall, run `.\scripts\install-app.ps1 -Uninstall` from the extracted package. You can also remove `%LOCALAPPDATA%\Programs\herdr-fluid` and the Start menu shortcut. Your settings, notes, and saves stay in the app home until you delete them.

> **Herdr core:** herdr-fluid uses the `herdr-core` terminal and session backend that Herdr installs and manages. If the setup flow asks for a core, let it install one. You can also keep an existing Herdr install on the machine. You do not need to run stock Herdr to use herdr-fluid.

> **Shared home:** herdr-fluid shares `~/.config/herdr-app` with upstream Herdr on purpose. Settings, mods, and spaces can move between the two apps. Run only one of Herdr or herdr-fluid at a time. Files that belong to upstream Herdr stay in place. The herdr-fluid installer removes only the stock layout files and stock-only UI surfaces.

### Option B — Build from source

#### Windows prerequisites

- Windows x64
- Rust stable toolchain (the workspace uses Rust edition 2024)
- [Zig 0.16](https://ziglang.org/download/) (`fork/env.sh` and `scripts/build-app.ps1` can use a local `tools\zig-*` folder)
- `libclang` for `bindgen` (`tools\pylibclang\clang\native` is picked up automatically if present)
- [Bun](https://bun.sh/) for the `fluid/` CLI and tests

```powershell
git clone https://github.com/GeneralMalit/herdr-fluid.git
cd herdr-fluid

# Build and stage: fork app -> dist\herdr-fluid\herdr-fluid.exe
.\scripts\build-app.ps1

# Install to %LOCALAPPDATA%\Programs\herdr-fluid + Start menu + layouts/mods
.\scripts\install-app.ps1
```

To build only the fluid mod and layout layer against an existing Herdr home:

```powershell
.\scripts\install.ps1
```

#### macOS and Linux

The fork source keeps Herdr's cross-platform Rust and GPUI structure. The desktop shell code keeps the upstream platform modules. The 1.0 release package in this repository is for Windows. macOS and Linux builds need the upstream Herdr platform prerequisites and are not prebuilt here. See `fork/herdr-app/README.md` and `fork/herdr-app/justfile` for upstream build guidance.

#### Tests

```powershell
# From the repository root
bun test mods        # fluid mod unit tests
cd fluid; bun test   # CLI / save-load / notes tests

# Rust fork tests (set Zig + LIBCLANG_PATH first, or use fork/env.sh on bash)
cd fork\herdr-app
cargo test --release --bin herdr-app -- arrange model:: mirror:: layout:: window:: commands::
```

`fork/herdr-app` is a complete fork. The `vendor/ghostty` and `vendor/notion-md` trees are vendored. A fresh clone does not need submodule initialization.

---

## What changed from Herdr?

herdr-fluid starts from upstream **Herdr 0.1.21** (`herdrdev/herdr-app` at commit `3b155aa`). It keeps the terminal, agent, and session core. The user-facing product, packaging, and workspace logic are changed.

### Identity and standalone packaging

- Own executable `herdr-fluid.exe`, icon assets (`assets/icons/herdr-fluid.ico` and `.svg`), window title, and process AppUserModelID (`dev.herdr.fluid`).
- Own macOS menu labels and app identity when built as the fluid binary.
- Self-updates are disabled in this build. Telemetry defaults off.
- The Windows installer creates a dedicated Start menu shortcut. It also updates taskbar pins that launch `herdr-fluid.exe` to use the same AUMID.
- One shipped layout: `herdr-fluid`. `scripts/install.ps1` removes legacy stock layout files from the shared home. The app filters stock layout names from the layout list.
- The `fluid/` CLI and scripts are versioned with the app. `package.json` and the staged app identify as herdr-fluid.

### Fork source changes (`fork/herdr-app/`)

| Area | Change |
|---|---|
| `src/arrange.rs` (new) + `src/model.rs` | `pane.arrange` modes (`tiled`, `columns`, `rows`, `master`, `off`), sticky master pane, and automatic re-arrangement on split, close, or new terminal |
| `src/terminal.rs` | Per-pane zoom (0.5× to 3.0×) with Ctrl +/-/0 and Ctrl+wheel, zoom-aware cell metrics, padding, glyph shaping, and painting |
| `src/settings.rs` | Unfocused pane dim override (`unfocused_dim`), focus dim animation toggle (`unfocused_dim_animate`), duration (`unfocused_dim_animation_ms`), and extra terminal and focus options |
| `src/window.rs` | Focus routing for zoom, animated pane dim interpolation, pane header controls and focus-aware chrome, stock layout filtering, and native app settings integration |
| `src/main.rs`, `src/setup.rs`, `src/macos.rs`, `src/update.rs` | herdr-fluid executable identity, AUMID, window IDs and titles, menu labels, and disabled updates |
| `src/commands.rs`, `src/mirror.rs` | `pane.arrange` command and synced document state |
| `defaults/frame/palette/main.js` | Curated herdr-fluid command palette with a **Fluid** group. Stock Herdr update and worktree commands are removed. |
| `crates/herdr-shell/src/entities.rs`, `spec.rs`, `materialize/...`, `engine/quickjs/...` | Retained `MarkdownEditorState` and `MarkdownEditor` entities and the QuickJS binding for the native editor |
| `vendor/gpui-compat/` | Maps `gpui 0.3.0` to the fork's `gpui-pre` for notion-md |
| `vendor/notion-md/` | Vendored notion-md Rust crates (MIT) integrated as the native notepad editor |
| `vendor/ghostty/` | Vendored Ghostty source pinned by upstream. The fork builds without submodule setup. |
| `assets/icons/herdr-fluid.*`, `build.rs` | Fluid icon packaging and Windows resource metadata |

### Fluid mod and CLI layer (repository root)

- `layouts/herdr-fluid.json` — folder-style sheet layout, dark chrome strip, sidebar inside the sheet, and no pane gaps.
- `mods/fluid-*` — sidebar, context bar, welcome flow, launcher, search, save and load, settings, attention queue, pane header, notepad and notes library, and command palette entries.
- `mods/_shared/*` — shared style helpers, attention and naming logic, tabs, picklists, settings schema, notes helpers, and tests.
- `fluid/` — Bun and TypeScript CLI and tested logic for saves, loads, notes, search, launch, and scratch-instance tests.
- `themes/` — herdr-fluid dark and light themes, bundled IBM Plex Sans fonts, and icon set.

### Notion-style Markdown editor changes

The native editor is vendored from `notion-md`. These fixes remain in the vendored crate:

- Markdown headings use semibold type. Paragraph padding replaces margin-based spacing, so rows do not collide.
- Task items use painted rounded checkboxes instead of Unicode glyphs. Checked and unchecked rows align in one column.
- Top-level and nested list indentation is normalized. Lists align with headings and paragraphs.
- Block gutter controls (`+` and drag grip) scale with editor zoom and draw as vector paths. Device-pixel snapping does not crop them.
- Drag the grip to reorder a block. A lightweight text-only preview follows the pointer. You can reorder list items one at a time.
- Block deletion and range deletion follow ProseMirror base-keymap behavior: boundary merge, empty-container cleanup, table-aware deletion, and emoji and grapheme-safe inline deletion.
- Caret geometry works in empty blocks (zero-width placeholder rows). The caret stays visible and blinks.
- Editing inside a long top-level list keeps the scroll anchor. The view does not jump to the top.
- The note title and body share one reading column. A space can hold multiple titled notes.

### Kept compatible with Herdr on purpose

- Shared app home (`~/.config/herdr-app`), `herdr-core` backend, settings keys, mod runtime, GPUI and QuickJS stack, and upstream file paths used by tests and tools.
- Upstream README, license, source headers, and `THIRD-PARTY-NOTICES` remain under `fork/herdr-app/` for clear attribution.

---

## Configuration and data locations

| Item | Location |
|---|---|
| App home (settings, layouts, themes, mods) | `~/.config/herdr-app` (override with `HERDR_APP_HOME`) |
| Fluid settings values | `shared.json` under `shared("fluid.settings")`; defaults are in `mods/_shared/settings.js` |
| Themes | `themes/herdr-fluid.json`, `themes/fluid-paper.json` |
| Layouts | `layouts/herdr-fluid.json` |
| Notes | `~/.herdr-fluid/notes/` + `index.json` |
| Workspace saves | `~/.herdr-fluid/saves/*.json` |
| Fluid CLI home pointer | `~/.herdr-fluid/cli.json` |
| Fluid surface settings | `mods/_shared/settings.js` (the schema drives the Settings window) |

### Useful CLI commands

From `fluid/`:

```powershell
bun run src/cli.ts slots
bun run src/cli.ts save <name>
bun run src/cli.ts load <name> [--apply] [--spaces 1,3] [--restore]
bun run src/cli.ts search <query>
bun run src/cli.ts launch --argv-json '["omp"]' [--folder D:\x] [--name x] [--new-space]
```

The app control CLI (run from `herdr-fluid.exe` or the upstream-compatible `herdr-app` binary) provides `ls`, `status`, `commands`, `do <command>`, and `shot [file.png]`. `load --apply` against a live instance needs explicit `--live` or a scratch instance (`HERDR_APP_HOME` and `HC_SESSION` both set to scratch values). See `docs/context-contract.md` for the context-feature contract and `fluid/scripts/scratch.ps1` for isolated test instances.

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

- **Herdr** — herdr-fluid is a fork of [herdrdev/herdr-app](https://github.com/herdrdev/herdr-app), licensed under Apache-2.0. The fork is based on Herdr 0.1.21 (`3b155aa`). Herdr's terminal and agent core, GPUI shell, mod runtime, and design are the foundation of this app. Upstream license and third-party notices are in `fork/herdr-app/LICENSE`, `fork/herdr-app/THIRD-PARTY-NOTICES`, and `fork/herdr-app/licenses/`.
- **herdr-fluid changes** — released under the Apache License 2.0. See [LICENSE](LICENSE) and [NOTICE](NOTICE).
- **notion-md** — the native Rust and GPUI Markdown editor and renderer under `fork/herdr-app/vendor/notion-md/` is MIT-licensed per its Cargo manifests.
- **Ghostty** — terminal source under `fork/herdr-app/vendor/ghostty/` uses its own license. Other third-party crates are in [THIRD-PARTY-NOTICES](THIRD-PARTY-NOTICES).

Issues and improvements for the fork are welcome in this repository. For the upstream terminal and agent engine, check and credit [Herdr](https://github.com/herdrdev/herdr-app).
