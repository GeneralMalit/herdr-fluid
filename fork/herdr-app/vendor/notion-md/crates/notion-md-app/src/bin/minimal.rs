//! Smallest useful GPUI embedding: one focused Markdown editor, no split pane,
//! no Markdown preview, no chrome. Quick smoke test for the native frontend.
//!
//! Run with: cargo run -p notion-md-app --bin minimal

use gpui::prelude::*;
use gpui::{
    div, px, size, App, Bounds, Context, Entity, IntoElement, Render, Window, WindowBounds,
    WindowOptions,
};
use gpui_platform::application;
use notion_md_gpui::{init, EditorOptions, EditorView, ThemeMode};

const SAMPLE: &str = "\
# Hello from notion-md

Select text to open the floating formatting menu: H1 / H2 / H3, B / I / U,
Colour, Highlight. Shortcuts follow Notion: Ctrl+B/I/U, Ctrl+Shift+S
(strikethrough), Ctrl+E (inline code), Ctrl+Shift+1/2/3 (headings),
Ctrl+Shift+4/5/6/8 (to-do, bulleted, numbered, code block).
Markdown prefixes `# `, `## `, `### ` or `/` open blocks as you type.

- **bold**, *italic*, `code`, $E=mc^2$
- [a link](https://example.com)
";

struct MinimalApp {
    editor: Entity<EditorView>,
}

impl MinimalApp {
    fn new(cx: &mut Context<Self>) -> Self {
        let editor = cx.new(|cx| {
            EditorView::new(
                EditorOptions {
                    markdown: SAMPLE.to_string(),
                    theme: ThemeMode::Light,
                    toolbar: true,
                    ..Default::default()
                },
                cx,
            )
        });
        MinimalApp { editor }
    }
}

impl Render for MinimalApp {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div().size_full().child(self.editor.clone())
    }
}

fn main() {
    application().run(|cx: &mut App| {
        init(cx);
        let bounds = Bounds::centered(None, size(px(900.), px(640.)), cx);
        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                ..Default::default()
            },
            |window, cx| {
                let app = cx.new(MinimalApp::new);
                let focus = app.read(cx).editor.read(cx).focus_handle();
                window.focus(&focus, cx);
                app
            },
        )
        .detach_and_log_err(cx);
        cx.activate(true);
    });
}
