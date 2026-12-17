# notion-md native Rust + GPUI rewrite

A 1:1 behavioral rewrite of the JavaScript `notion-md` editor in Rust:
pure document model, Markdown codec, commands, review mode, and a native
GPUI 0.3 editor/viewer.

## Quick start (adopters)

Depend on the facade crate `notion-md` by path. It re-exports the entire core
by default, so a host that renders Markdown itself needs exactly one dependency:

```toml
# Cargo.toml of the host crate — adjust the relative path to your checkout.
[dependencies]
notion-md = { path = "../notion-md/crates/notion-md" }
```

A GPUI host adds the `gpui` feature; the frontend is then available under
`notion_md::gpui::*` and the common items are also re-exported at the root:

```toml
[dependencies]
notion-md = { path = "../notion-md/crates/notion-md", features = ["gpui"] }
```

Minimal GPUI embedding (one focused editor, no split pane or chrome):

```rust
use gpui::prelude::*;
use gpui::{div, App, Context, Entity, IntoElement, Render, Window};
use notion_md::{init, EditorOptions, EditorView, ThemeMode};

struct Host {
    editor: Entity<EditorView>,
}

impl Render for Host {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div().size_full().child(self.editor.clone())
    }
}

fn on_app_ready(cx: &mut App) {
    notion_md::init(cx); // register key bindings once at startup
    let editor = cx.new(|cx| {
        EditorView::new(
            EditorOptions {
                markdown: "# Hello\n\nStart typing…".into(),
                theme: ThemeMode::Light,
                ..Default::default()
            },
            cx,
        )
    });
    // Store `editor` in your host entity/view; focus it with
    // `editor.read(cx).focus_handle()` inside your window setup.
}
```

Host with its own renderer (core only, no GPUI/GPU/windowing dependency):

```rust
use notion_md::{Editor, Snapshot};

let mut editor = Editor::new();
editor.load(Snapshot {
    markdown: Some("# Hello\n\nRendered by my own UI".into()),
    ..Default::default()
});
let html = editor.get_html();              // feed to your renderer
let markdown = editor.get_markdown();      // canonical source of truth
// Route edits from your UI back into the model:
//   editor.handle_text_input(from, to, text);   // input rules first
//   editor.insert_text_raw(from, to, text);    // plain insertion
//   editor.run(command_name, &json_args);
```

Commands:

```sh
cd rust

# Full demo: editor on the left, live Markdown output on the right.
cargo run -p notion-md-app

# Quick smoke demo: one focused editor, no split pane or chrome.
cargo run -p notion-md-app --bin minimal

# Stable machine-readable benchmark checkpoints (defaults: 600 / 3000 paragraphs).
cargo run --release -p notion-md-bench -- 600 3000
```

See [reports/benchmarks.md](reports/benchmarks.md) for the checkpoint fields and
how to record a run.

## Workspace layout

| Crate | What it is |
|---|---|
| `crates/notion-md-core` | Document model (UTF-16 positions like ProseMirror), Markdown parser/serializer, sanitized HTML renderer, review rows, commands, input rules, undo/redo, persisted state. No GPUI dependency. |
| `crates/notion-md-gpui` | GPUI editor surface (`EditorView`, `EditorOptions`, `Theme`, `ThemeMode`) and read-only `Viewer`. |
| `crates/notion-md` | Adoption façade: one path dependency. Re-exports the whole core with default features; `gpui` feature adds the GPUI surface (namespaced and at the root). |
| `crates/notion-md-app` | Native demo binaries: full editor + live Markdown output (`notion-md-app`), and a minimal single-editor smoke demo (`minimal`). |
| `crates/notion-md-bench` | Release-friendly benchmark harness printing stable `key=value` checkpoint lines (codec, typing, history, render model, large doc). |
| `crates/notion-md-diff` | Replays the JS oracle fixtures (`oracle/fixtures.json`) against `notion-md-core` and writes a parity report. |

## Integrating into another application

Choose the frontend based on whether the host application already has a renderer:

- **Host has no renderer/UI toolkit of its own:** use `notion-md-gpui`
  (`EditorView` / `Viewer`) as the native frontend. It provides the complete
  GPUI UI, including text layout, input, IME, toolbar, slash menu, tables and
  review chrome. X11, Wayland, Windows and macOS are supported through GPUI's
  platform backends.
- **Host already has its own renderer or UI stack:** depend on `notion-md-core`
  only and render the editor/viewer with the host's own UI layer. Do not embed
  GPUI; that would pull in a second GPU context, windowing baseline and font
  stack. `notion-md-core` has no GPUI, GPU or windowing dependency, so the host
  pays only for the document model, commands and serialization.
- **Host is GPUI-based:** embed `EditorView` / `Viewer` directly. The GPU,
  window and font baseline is already paid by the host, so the editor adds only
  its document, history and render-model allocations.

The GPUI demo binary is a standalone example, not a requirement for embedded
use. Its process footprint includes the D3D11 driver/window baseline (about
65 MB working set on Windows with an NVIDIA driver), which the host does not
pay again when it already owns a GPUI/GPU UI stack. For memory-sensitive
non-GPUI hosts, use the core-only path described above.

## Run / verify

```sh
cd rust

# Core + render-model tests
cargo test -p notion-md-core -p notion-md-gpui

# Differential measurement against the JS implementation
cargo run -p notion-md-diff -- ../oracle/fixtures.json reports/diff-report.md

# Native demo (window opens and editor is focused): editor + live Markdown output
cargo run -p notion-md-app

# Quick smoke demo: one focused editor, no split pane or chrome
cargo run -p notion-md-app --bin minimal

# Stable benchmark checkpoints (defaults: 600 and 3000 paragraphs); redirect to a log
cargo run --release -p notion-md-bench -- 600 3000 | tee reports/bench-latest.txt
```

Regenerate the JS oracle fixtures from the original implementation:

```sh
node oracle/generate.mjs
```

## How the JS API maps to Rust

| JS (`src/core.mjs`, `src/index.mjs`) | Rust (`notion_md_core`) |
|---|---|
| `markdownToDoc` / `markdownFromDoc` / `htmlFromDoc` / `renderMarkdown` | same function names in snake_case (`markdown_to_doc`, `markdown_from_doc`, `html_from_doc`, `render_markdown`) |
| `rowsToDoc(rows)`, `Row {kind, markdown}` | `rows_to_doc`, `rows::Row` |
| `selectionInfo(view)` | `Editor::selection_info() -> SelectionInfo` |
| `runCommand(view, name, arg)` / `COMMANDS` | `run_command(&mut editor, name, &Value)` / `Editor::run(name, &Value)`; commands take the same JSON-ish args as JS |
| `createEditor({mount, onEdit, onSelect})` | `Editor` + `Editor::with_callbacks(on_edit, on_select)`, `load(Snapshot)`, `payload()`, `appearance()`, `destroy()` |
| DOM events / plugins | `Editor::handle_text_input(from, to, text)`, `Editor::handle_key_down(key, Modifiers)`, `insert_text_raw`, `paste_text`, `delete_range_editable`, `copy_selection_text`, `cut_selection_text` |
| `mountEditor` options | `notion_md_gpui::EditorOptions { markdown, rows, editable, theme, toolbar, slash, tables, review }` |
| `mountViewer` | `notion_md_gpui::Viewer` |
| Toolbar / slash / table / review UI | implemented in `notion-md-gpui` (`EditorView`), using `slash::ITEMS` / `slash::visible_items` from core |
| `--nm-*` theme tokens | `notion_md_gpui::Theme` / `ThemeMode` |

Positions in commands, `Selection`, `SelectionInfo` and persisted state are
UTF-16 code units, matching ProseMirror in JavaScript, so oracle fixtures and
selection ranges transfer unchanged.

## Known differences

See `reports/parity-report.md` for the measured results and the list of
intentional differences (KaTeX MathML fallback, persisted-state JSON shape,
docked GPUI chrome instead of floating overlays, image placeholders, …).
