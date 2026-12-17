//! Native demo app: Markdown editor (left) + Markdown output (right),
//! mirroring examples/index.html from the web package.

use gpui::prelude::*;
use gpui::{
    div, px, size, App, AppContext, Bounds, Context, Entity, IntoElement, Render, SharedString,
    Subscription, Window, WindowBounds, WindowOptions,
};
use gpui_platform::application;
use notion_md_core::Payload;
use notion_md_gpui::{init, EditorOptions, EditorView, ThemeMode};

const SAMPLE: &str = "\
# Project notes

Type **bold**, *italic*, ++underline++, ==highlight==, `code`, $E=mc^2$ or [a link](https://example.com).

- [x] Ship the editor
- [ ] Try the slash menu

1. First step
2. Second step

| Feature | Status |
| :--- | ---: |
| Tables | done |
| Math | $E=mc^2$ |

> Markdown stays the source of truth.

```js
const doc = editor.getMarkdown();
```

---

![diagram](images/a.png \"Caption\")
";

struct DemoApp {
    editor: Entity<EditorView>,
    theme: ThemeMode,
    _subscription: Subscription,
}

impl DemoApp {
    fn new(cx: &mut Context<Self>) -> Self {
        let editor = cx.new(|cx| {
            EditorView::new(
                EditorOptions {
                    markdown: SAMPLE.to_string(),
                    theme: ThemeMode::Light,
                    ..Default::default()
                },
                cx,
            )
        });
        editor.update(cx, |view, _cx| {
            view.set_on_save(Some(Box::new(|payload: &Payload| {
                eprintln!(
                    "notion-md: saved {} chars of Markdown ({} chars HTML)",
                    payload.markdown.len(),
                    payload.html.len()
                );
            })));
        });
        let subscription = cx.observe(&editor, |_this, _editor, cx| cx.notify());
        DemoApp {
            editor,
            theme: ThemeMode::Light,
            _subscription: subscription,
        }
    }
}

impl Render for DemoApp {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let markdown = self.editor.read(cx).markdown_text();
        let dark = matches!(self.theme, ThemeMode::Dark);
        let bg = if dark { 0x191e2b } else { 0xf6f6f4 };
        let panel = if dark { 0x111827 } else { 0xffffff };
        let border = if dark { 0x414b60 } else { 0xdddddd };
        let text = if dark { 0xedf1fa } else { 0x192338 };
        let muted = if dark { 0xb3bdd1 } else { 0x506078 };

        div()
            .flex()
            .flex_col()
            .size_full()
            .bg(gpui::rgb(bg))
            .text_color(gpui::rgb(text))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .px(px(16.))
                    .py(px(8.))
                    .border_b_1()
                    .border_color(gpui::rgb(border))
                    .child(
                        div()
                            .text_size(px(14.))
                            .font_weight(gpui::FontWeight::BOLD)
                            .child("notion-md · native GPUI demo"),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .gap(px(8.))
                            .items_center()
                            .child(
                                div()
                                    .text_size(px(12.))
                                    .text_color(gpui::rgb(muted))
                                    .child("Ctrl+S saves · Ctrl+K link · slash menu on /"),
                            )
                            .child(
                                div()
                                    .px(px(10.))
                                    .py(px(4.))
                                    .rounded_sm()
                                    .border_1()
                                    .border_color(gpui::rgb(border))
                                    .bg(gpui::rgb(panel))
                                    .text_size(px(12.))
                                    .child(if dark { "Light theme" } else { "Dark theme" })
                                    .on_mouse_down(
                                        gpui::MouseButton::Left,
                                        cx.listener(
                                            |this, _: &gpui::MouseDownEvent, window, cx| {
                                                this.theme = match this.theme {
                                                    ThemeMode::Dark => ThemeMode::Light,
                                                    _ => ThemeMode::Dark,
                                                };
                                                let theme = this.theme;
                                                this.editor.update(cx, |view, cx| {
                                                    view.set_theme(theme);
                                                    cx.notify();
                                                });
                                                let focus = this.editor.read(cx).focus_handle();
                                                window.focus(&focus, cx);
                                                cx.notify();
                                            },
                                        ),
                                    ),
                            ),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_1()
                    .min_h(px(0.))
                    .gap(px(12.))
                    .p(px(12.))
                    .child(
                        div()
                            .flex_1()
                            .h_full()
                            .min_w(px(0.))
                            .border_1()
                            .border_color(gpui::rgb(border))
                            .rounded_md()
                            .overflow_hidden()
                            .bg(gpui::rgb(panel))
                            .child(self.editor.clone()),
                    )
                    .child(
                        div()
                            .flex_1()
                            .h_full()
                            .min_w(px(0.))
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .pb(px(6.))
                                    .text_size(px(12.))
                                    .text_color(gpui::rgb(muted))
                                    .child("Markdown out"),
                            )
                            .child(
                                div()
                                    .id("markdown-out")
                                    .flex_1()
                                    .min_h(px(0.))
                                    .overflow_y_scroll()
                                    .border_1()
                                    .border_color(gpui::rgb(border))
                                    .rounded_md()
                                    .bg(gpui::rgb(panel))
                                    .p(px(10.))
                                    .font_family("Consolas")
                                    .text_size(px(12.))
                                    .child(SharedString::from(markdown)),
                            ),
                    ),
            )
    }
}

fn main() {
    application().run(|cx: &mut App| {
        init(cx);
        let bounds = Bounds::centered(None, size(px(1240.), px(820.)), cx);
        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                ..Default::default()
            },
            |window, cx| {
                let app = cx.new(DemoApp::new);
                let focus = app.read(cx).editor.read(cx).focus_handle();
                window.focus(&focus, cx);
                app
            },
        )
        .detach_and_log_err(cx);
        cx.activate(true);
    });
}
