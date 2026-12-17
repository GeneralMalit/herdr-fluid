//! `MarkdownEditor` — the frame around a retained Notion-style Markdown editor.
//!
//! The editor draws itself: its `EditorView` is the whole surface. This frame
//! gives it the script's refinement and children, and keeps the editor's
//! colours in step with the herdr theme the window is drawn with.

use std::rc::Rc;

use gpui::{
    AnyElement, App, IntoElement as _, ParentElement as _, Refineable as _, StyleRefinement,
    Styled as _, div,
};
use notion_md::gpui::Theme;

use crate::{
    engine::ShellRuntime,
    entities::EntityHandle,
    materialize::{Behavior, Children, warn_unhonoured_a11y},
};

pub(in crate::materialize) fn markdown_editor(
    runtime: &Rc<ShellRuntime>,
    handle: EntityHandle,
    refinement: StyleRefinement,
    behavior: Behavior,
    children: Children,
    cx: &mut App,
) -> AnyElement {
    warn_unhonoured_a11y(&behavior, "MarkdownEditor", &[]);
    let Some(state) = runtime.entities().markdown_editor(handle) else {
        tracing::error!("markdown editor handle {handle} is no longer live");
        return div().into_any_element();
    };

    let palette = herdr_palette(cx);
    if state.read(cx).palette() != Some(palette) {
        state.update(cx, |editor, cx| editor.set_palette(Some(palette), cx));
    }

    // Typography matches the notion-md demo: GPUI's system UI face and its default line
    // height (phi). The window root sets the shell's UI font, which would otherwise be
    // inherited here.
    let mut frame = div()
        .flex()
        .flex_col()
        .w_full()
        .h_full()
        .min_h_0()
        .font_family(".SystemUIFont")
        .line_height(gpui::phi());
    frame.style().refine(&refinement);
    frame.extend(children);
    frame.child(state).into_any_element()
}

/// The editor's colours, taken from the herdr theme the shell draws with now.
///
/// Notion's light or dark base is chosen by the background's lightness; the
/// colours the shell draws then replace the base's, so the editor reads as part
/// of the window rather than a page set into it.
fn herdr_palette(cx: &App) -> Theme {
    let colors = &gpui_base::Theme::global(cx).tokens.colors;
    let mut theme = if colors.background.l < 0.5 {
        Theme::dark()
    } else {
        Theme::light()
    };
    theme.bg = colors.background;
    theme.text = colors.foreground;
    theme.muted = colors.muted_foreground;
    theme.border = colors.border;
    theme.selection = colors.selection;
    theme.accent = colors.primary;
    theme.on_accent = colors.primary_foreground;
    theme.ui_bg = colors.surface;
    theme.ui_field = colors.input;
    theme.ui_fg = colors.surface_foreground;
    theme.ui_muted = colors.muted_foreground;
    theme.ui_border = colors.border;
    theme.ui_hover = colors.accent;
    theme.ui_active = colors.secondary;
    theme.ui_active_fg = colors.secondary_foreground;
    theme.ui_red = colors.destructive;
    theme
}
