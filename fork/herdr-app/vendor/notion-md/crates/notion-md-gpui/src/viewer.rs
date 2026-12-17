//! Read-only Markdown viewer built on the same block renderer as the editor.

use gpui::{AppContext, Context, Entity, IntoElement, Render, Window};

use crate::editor::{EditorOptions, EditorView};
use crate::theme::ThemeMode;

pub struct Viewer {
    inner: Entity<EditorView>,
}

impl Viewer {
    pub fn new(markdown: String, theme: ThemeMode, cx: &mut Context<Self>) -> Viewer {
        let inner = cx.new(|cx| {
            EditorView::new(
                EditorOptions {
                    markdown,
                    rows: None,
                    editable: false,
                    theme,
                    toolbar: false,
                    slash: false,
                    tables: false,
                    review: false,
                    ..Default::default()
                },
                cx,
            )
        });
        Viewer { inner }
    }

    pub fn update(&mut self, markdown: &str, cx: &mut Context<Self>) {
        self.inner.update(cx, |view, cx| {
            view.set_markdown(markdown);
            cx.notify();
        });
        cx.notify();
    }

    pub fn set_theme(&mut self, theme: ThemeMode, cx: &mut Context<Self>) {
        self.inner.update(cx, |view, cx| {
            view.set_theme(theme);
            cx.notify();
        });
        cx.notify();
    }

    pub fn markdown(&self, cx: &gpui::App) -> String {
        self.inner.read(cx).markdown_text()
    }

    pub fn inner(&self) -> Entity<EditorView> {
        self.inner.clone()
    }
}

impl Render for Viewer {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        self.inner.clone()
    }
}
